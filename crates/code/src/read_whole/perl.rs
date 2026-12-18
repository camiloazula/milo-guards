//! The subset of Perl that is read whole.
//!
//! It is written as a small recursive descent over the text, not over the
//! grammar's tree.
//!
//! Perl's lexer decides three things from the tokens before it. It decides
//! whether `/` divides or starts a pattern, whether `<` is less-than or a
//! glob, and whether `{` is a block or a hash. No grammar reproduces that. So the
//! subset is what one pass over the bytes accepts. The pass keeps the same
//! state as the parser: whether a term or an operator comes next. Everything
//! it does not name is outside the subset. The caller has already parsed the
//! code with the grammar and found no error. So what this accepts is also
//! code the reader found the acts of.
//!
//! In the subset:
//!
//! - text: ASCII only, with no control character but a line feed and a tab.
//!   It has no `#!` line, no `__END__` or `__DATA__`, and no line that starts
//!   with `=` and a letter (a document);
//! - statements: an expression, `my` of `$x`, `@a`, `%h` or a list of them
//!   with or without `=`, `if`/`elsif`/`else` and `unless` with blocks,
//!   and the modifiers `if` and `unless`;
//! - values:
//!   - numbers, strings in `'…'`;
//!   - strings in `"…"` with the escapes `\n \t \r \0 \\ \" \$ \@ \e \a`, and
//!     the names of what the code declared (`$x`, `${x}`, `@a`). A name may
//!     not be followed by `[ { - : '`;
//!   - parenthesised lists, `=>` after a plain word;
//!   - `$a[…]` and `$h{…}` of declared names;
//! - operators: arithmetic, `.`, `x` before a number, comparison, logical,
//!   `?:`, assignment and `op=` to what `my` declared. A `/` comes only after
//!   a number, a `$name` or `)`;
//! - calls, with the name called and never taken as a value:
//!   - `print`, `printf`, `say`, `sprintf`, `length`, `uc`, `lc`, `ucfirst`,
//!     `lcfirst`, `join`, `reverse`;
//!   - `abs`, `int`, `sqrt`, `sin`, `cos`, `atan2`, `exp`, `log`, `hex`,
//!     `oct`, `ord`, `chr`;
//!   - `index`, `rindex`, `substr`, `scalar`, `defined`, `time`;
//!   - `push`/`pop`/`shift`/`unshift` and `sort` on a declared array;
//!   - `keys`/`values` of a declared hash, `exists`/`delete` of an element
//!     of one.
//!
//! Not in it:
//! - loops, `sub`, `package`, `use`, `require`, `do`, `eval`;
//! - `local`, `our`, `return`, `die`, `exit`, labels;
//! - quote-like operators, patterns, `=~`, here-documents, backticks, `<…>`;
//! - file tests, `->`, `\`, `&name`, `*name`, `$$x` and `${ … }`;
//! - a name nothing declared, so no `%ENV`, `@ARGV`, `$_` or punctuation
//!   variable;
//! - a bareword that is not a call on the list, a hash key, or
//!   `STDOUT`/`STDERR` after `print`.

use std::collections::HashMap;

use crate::parse_budget::MAX_TREE_DEPTH;

/// Whether `code` is in the subset.
pub(super) fn accepts(code: &str) -> bool {
    if !code.is_ascii() || code.starts_with("#!") || code.contains("__END__") {
        return false;
    }
    if code.contains("__DATA__") || starts_a_document(code) {
        return false;
    }
    let mut parser = Parser {
        s: code.as_bytes(),
        i: 0,
        declared: HashMap::new(),
        log: Vec::new(),
        pending: Vec::new(),
        depth: 0,
        statements: 0,
        previous: Previous::Other,
        assignable: false,
    };
    parser.statements(Scope::Code).is_some() && parser.statements > 0
}

/// Whether a line of `code` starts with `=` and a letter.
///
/// Perl reads the text up to a `=cut` line as a document, wherever it is.
fn starts_a_document(code: &str) -> bool {
    let bytes = code.as_bytes();
    bytes
        .iter()
        .enumerate()
        .filter(|(at, byte)| **byte == b'=' && (*at == 0 || bytes[*at - 1] == b'\n'))
        .any(|(at, _)| bytes.get(at + 1).is_some_and(u8::is_ascii_alphabetic))
}

/// The calls on the list, whose arguments need only be terms.
///
/// `push`, `pop`, `shift`, `unshift`, `sort`, `keys`, `values`, `exists` and
/// `delete` must also be given a declared name.
const CALLS: [&str; 33] = [
    "print", "printf", "say", "sprintf", "length", "uc", "lc", "ucfirst", "lcfirst", "join",
    "reverse", "abs", "int", "sqrt", "sin", "cos", "atan2", "exp", "log", "hex", "oct", "ord",
    "chr", "index", "rindex", "substr", "scalar", "defined", "push", "unshift", "pop", "shift",
    "sort",
];

/// The names of what Perl gives a meaning to, which `my` may not declare.
const SPECIAL: [&str; 9] = [
    "ENV", "INC", "SIG", "ARGV", "ARGVOUT", "STDIN", "STDOUT", "STDERR", "_",
];

/// Words that start a quote-like operator or a special token.
///
/// They are no key of a hash either.
const QUOTE_LIKE: [&str; 10] = ["q", "qq", "qw", "qx", "qr", "m", "s", "tr", "y", "format"];

/// What the last operand was, which decides what `/` is.
#[derive(Clone, Copy, PartialEq)]
enum Previous {
    Number,
    Scalar,
    Close,
    Other,
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    /// How many names of each sigil and name are declared in the scopes open.
    declared: HashMap<(u8, &'a str), u32>,
    /// The declarations in the order made, to drop at the end of a block.
    log: Vec<(u8, &'a str)>,
    /// The names a `my` statement declares once it ends.
    pending: Vec<(u8, &'a str)>,
    depth: usize,
    statements: usize,
    previous: Previous,
    /// Whether the last operand is something an assignment may set.
    assignable: bool,
}

type Done = Option<()>;

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn at(&self, offset: usize) -> Option<u8> {
        self.s.get(self.i + offset).copied()
    }

    /// Skips white space (a space, a tab, a line feed) and comments.
    fn blank(&mut self) {
        while let Some(byte) = self.peek() {
            match byte {
                b' ' | b'\t' | b'\n' => self.i += 1,
                b'#' => {
                    while self.peek().is_some_and(|byte| byte != b'\n') {
                        self.i += 1;
                    }
                }
                _ => break,
            }
        }
    }

    /// Returns the position after white space only, from `from`.
    ///
    /// There, whether a bareword is followed by `=>` or `}` is told without
    /// comments.
    fn after_space(&self, from: usize) -> usize {
        let mut at = from;
        while self
            .s
            .get(at)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n'))
        {
            at += 1;
        }
        at
    }

    fn enter(&mut self) -> Done {
        self.depth += 1;
        (self.depth <= MAX_TREE_DEPTH).then_some(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Returns the word at `at`: letters, digits and `_`, not starting with a
    /// digit.
    ///
    /// The answer is `None` when the next byte is `'` or `::`, which join a
    /// name to a package.
    fn word_at(&self, at: usize) -> Option<&'a str> {
        let rest = self.s.get(at..)?;
        let first = *rest.first()?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        let length = rest
            .iter()
            .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
            .count();
        let after = rest.get(length..).unwrap_or_default();
        if after.first() == Some(&b'\'') || after.starts_with(b"::") {
            return None;
        }
        std::str::from_utf8(rest.get(..length)?).ok()
    }

    fn word(&self) -> Option<&'a str> {
        self.word_at(self.i)
    }

    fn is_declared(&self, sigil: u8, name: &str) -> bool {
        self.declared
            .get(&(sigil, name))
            .is_some_and(|count| *count > 0)
    }

    fn declare(&mut self, sigil: u8, name: &'a str) {
        *self.declared.entry((sigil, name)).or_insert(0) += 1;
        self.log.push((sigil, name));
    }

    // Statements.

    /// Reads statements up to the end of the code, or up to a block's `}`.
    fn statements(&mut self, scope: Scope) -> Done {
        loop {
            self.blank();
            match self.peek() {
                None => return (scope == Scope::Code).then_some(()),
                Some(b'}') => return (scope == Scope::Block).then_some(()),
                _ => self.statement(scope)?,
            }
        }
    }

    fn statement(&mut self, scope: Scope) -> Done {
        self.enter()?;
        let done = self.statement_inner(scope);
        self.leave();
        done
    }

    fn statement_inner(&mut self, scope: Scope) -> Done {
        if self.peek() == Some(b';') {
            self.i += 1;
            return Some(());
        }
        self.statements += 1;
        match self.word() {
            Some("if" | "unless") => return self.conditional(),
            Some("my") => {
                self.i += 2;
                self.declaration()?;
            }
            _ => self.expression()?,
        }
        // A statement modifier.
        self.blank();
        if let Some(word @ ("if" | "unless")) = self.word() {
            self.i += word.len();
            self.expression()?;
        }
        self.blank();
        for (sigil, name) in std::mem::take(&mut self.pending) {
            self.declare(sigil, name);
        }
        match self.peek() {
            Some(b';') => {
                self.i += 1;
                Some(())
            }
            None => Some(()),
            Some(b'}') if scope == Scope::Block => Some(()),
            _ => None,
        }
    }

    /// Reads `if (…) {…} elsif (…) {…} else {…}`, and the same with `unless`.
    fn conditional(&mut self) -> Done {
        let word = self.word()?;
        self.i += word.len();
        self.condition()?;
        self.block()?;
        loop {
            self.blank();
            match self.word() {
                Some("elsif") => {
                    self.i += 5;
                    self.condition()?;
                    self.block()?;
                }
                Some("else") => {
                    self.i += 4;
                    return self.block();
                }
                _ => return Some(()),
            }
        }
    }

    fn condition(&mut self) -> Done {
        self.blank();
        if self.peek() != Some(b'(') {
            return None;
        }
        self.i += 1;
        self.expression()?;
        self.blank();
        if self.peek() != Some(b')') {
            return None;
        }
        self.i += 1;
        Some(())
    }

    fn block(&mut self) -> Done {
        self.blank();
        if self.peek() != Some(b'{') {
            return None;
        }
        self.i += 1;
        self.enter()?;
        let mark = self.log.len();
        self.statements(Scope::Block)?;
        self.leave();
        // Names declared in the block are out of scope past it.
        while self.log.len() > mark {
            if let Some(key) = self.log.pop() {
                if let Some(count) = self.declared.get_mut(&key) {
                    *count -= 1;
                }
            }
        }
        self.blank();
        if self.peek() != Some(b'}') {
            return None;
        }
        self.i += 1;
        Some(())
    }

    /// Reads what follows `my`: a variable or a list of them, and `= …`.
    fn declaration(&mut self) -> Done {
        self.blank();
        if self.peek() == Some(b'(') {
            self.i += 1;
            loop {
                self.blank();
                self.declared_variable()?;
                self.blank();
                match self.peek()? {
                    b',' => {
                        self.i += 1;
                        self.blank();
                        if self.peek() == Some(b')') {
                            self.i += 1;
                            break;
                        }
                    }
                    b')' => {
                        self.i += 1;
                        break;
                    }
                    _ => return None,
                }
            }
        } else {
            self.declared_variable()?;
        }
        self.blank();
        if self.peek() == Some(b'=') && !matches!(self.at(1), Some(b'=' | b'~' | b'>')) {
            self.i += 1;
            self.expression()?;
        }
        Some(())
    }

    /// Reads `$x`, `@a` or `%h` in a `my`, which declares it once the statement ends.
    fn declared_variable(&mut self) -> Done {
        let sigil = self.peek().filter(|b| matches!(b, b'$' | b'@' | b'%'))?;
        self.i += 1;
        let name = self.word()?;
        if SPECIAL.contains(&name) {
            return None;
        }
        self.i += name.len();
        self.pending.push((sigil, name));
        Some(())
    }

    // Expressions.

    /// Reads operands and the operators between them, up to where no operator
    /// follows.
    fn expression(&mut self) -> Done {
        self.enter()?;
        let done = self.expression_inner();
        self.leave();
        done
    }

    fn expression_inner(&mut self) -> Done {
        loop {
            self.operand()?;
            self.blank();
            match self.operator()? {
                // No operator: the expression ends here.
                Step::End => return Some(()),
                Step::Operand => {}
                // A comma that ends the list.
                Step::Comma => {
                    self.blank();
                    if matches!(self.peek(), None | Some(b')' | b']' | b'}' | b';')) {
                        return Some(());
                    }
                }
            }
        }
    }

    /// Reads the operator at the cursor, or returns `Step::End` when there is
    /// none.
    fn operator(&mut self) -> Option<Step> {
        let Some(byte) = self.peek() else {
            return Some(Step::End);
        };
        let next = self.at(1);
        let third = self.at(2);
        // The longest operator that starts here.
        let Operator { length, sets, step } = match (byte, next, third) {
            (b',', _, _) => plain(1, Step::Comma),
            (b'=', Some(b'>'), _) => plain(2, Step::Comma),
            (b'=' | b'!', Some(b'~'), _) => return None,
            (b'=', Some(b'='), _) => plain(2, Step::Operand),
            (b'=', _, _) => assignment(1),
            (b'!', Some(b'='), _) => plain(2, Step::Operand),
            (b'*', Some(b'*'), Some(b'=')) => assignment(3),
            (b'|', Some(b'|'), Some(b'=')) | (b'&', Some(b'&'), Some(b'=')) => assignment(3),
            (b'*', Some(b'*'), _) | (b'|', Some(b'|'), _) | (b'&', Some(b'&'), _) => {
                plain(2, Step::Operand)
            }
            (b'+' | b'-' | b'*' | b'%' | b'.', Some(b'='), _) => assignment(2),
            (b'/', Some(b'='), _) => assignment(2),
            (b'<', Some(b'='), Some(b'>')) => plain(3, Step::Operand),
            (b'<' | b'>', Some(b'='), _) => plain(2, Step::Operand),
            (b'<', Some(b'<'), _) | (b'>', Some(b'>'), _) | (b'/', Some(b'/'), _) => return None,
            (b'<' | b'>' | b'*' | b'%' | b'/', _, _) => plain(1, Step::Operand),
            (b'+', Some(b'+'), _) | (b'-', Some(b'-' | b'>'), _) => return None,
            (b'+' | b'-', _, _) => plain(1, Step::Operand),
            (b'.', Some(b'.'), _) => return None,
            (b'.', Some(digit), _) if digit.is_ascii_digit() => return None,
            (b'.', _, _) => plain(1, Step::Operand),
            (b'?', _, _) => plain(1, Step::Operand),
            (b':', Some(b':'), _) => return None,
            (b':', _, _) => plain(1, Step::Operand),
            (b'a'..=b'z', _, _) => return self.word_operator(),
            _ => return Some(Step::End),
        };
        let at = self.i;
        if byte == b'/'
            && !matches!(
                self.previous,
                Previous::Number | Previous::Scalar | Previous::Close
            )
        {
            return None;
        }
        if sets && !self.assignable {
            return None;
        }
        // `print $fh -1` prints to the handle `$fh`, and `print $fh /2 …/`
        // matches a pattern. After a scalar and white space, Perl may read the
        // scalar as a handle. It may then read an operator that no white space
        // follows as the start of a term (`/…/`, `?…?`, `<…>`, `%h`, `*g`,
        // `-1`). So the text after it may be code the reader takes for a
        // string.
        if self.previous == Previous::Scalar
            && at > 0
            && matches!(self.s.get(at - 1), Some(b' ' | b'\t' | b'\n'))
            && next.is_some_and(|next| !matches!(next, b' ' | b'\t' | b'\n'))
            // `+=`, `-=`, `.=`, `==`, `!=` and `>=` start no term.
            && !(next == Some(b'=') && matches!(byte, b'+' | b'-' | b'.' | b'=' | b'!' | b'>'))
        {
            return None;
        }
        self.i += length;
        Some(step)
    }

    /// Reads a word operator, or a word that ends the expression.
    ///
    /// The operators are `x`, `eq`, `ne`, `lt`, `gt`, `le`, `ge`, `cmp`, `and`
    /// and `or`. The ending words are `if` and `unless`.
    fn word_operator(&mut self) -> Option<Step> {
        let word = self.word()?;
        match word {
            "x" => {
                // Only before a number, and not `x=`.
                let after = self.after_space(self.i + 1);
                if self.s.get(after).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                    Some(Step::Operand)
                } else {
                    None
                }
            }
            "eq" | "ne" | "lt" | "gt" | "le" | "ge" | "cmp" | "and" | "or" => {
                self.i += word.len();
                Some(Step::Operand)
            }
            "if" | "unless" => Some(Step::End),
            _ => None,
        }
    }

    /// Reads one operand, with what comes before it and the subscripts after
    /// it.
    ///
    /// What comes before it may be a sign, `!`, or a call's name.
    fn operand(&mut self) -> Done {
        self.enter()?;
        self.blank();
        let done = self.operand_inner();
        self.leave();
        done
    }

    fn operand_inner(&mut self) -> Done {
        self.assignable = false;
        let byte = self.peek()?;
        match byte {
            b'0'..=b'9' => self.number(),
            b'\'' => {
                self.single()?;
                self.previous = Previous::Other;
                Some(())
            }
            b'"' => {
                self.double()?;
                self.previous = Previous::Other;
                Some(())
            }
            b'$' => self.scalar(),
            b'@' => self.aggregate(b'@'),
            b'%' => self.aggregate(b'%'),
            b'(' => {
                self.i += 1;
                self.blank();
                if self.peek() != Some(b')') {
                    self.expression()?;
                    self.blank();
                }
                if self.peek() != Some(b')') {
                    return None;
                }
                self.i += 1;
                self.previous = Previous::Close;
                self.assignable = false;
                Some(())
            }
            b'-' | b'+' => {
                // A sign before a number, a variable or a group; before a
                // word it may be a file test or a string.
                self.i += 1;
                let after = self.after_space(self.i);
                if !self
                    .s
                    .get(after)
                    .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'$' | b'('))
                {
                    return None;
                }
                self.operand()
            }
            b'!' => {
                if matches!(self.at(1), Some(b'~' | b'=')) {
                    return None;
                }
                self.i += 1;
                self.operand()
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => self.bareword(),
            _ => None,
        }
    }

    fn number(&mut self) -> Done {
        let digits = |parser: &Self, from: usize| {
            parser.s.get(from..).map_or(0, |rest| {
                rest.iter().take_while(|b| b.is_ascii_digit()).count()
            })
        };
        let whole = digits(self, self.i);
        // `010` is octal, `09` is an error, `0x1f` and `0b1` are not read.
        if whole > 1 && self.peek() == Some(b'0') {
            return None;
        }
        self.i += whole;
        if self.peek() == Some(b'.') {
            let fraction = digits(self, self.i + 1);
            if fraction == 0 {
                return None;
            }
            self.i += 1 + fraction;
            if self.peek() == Some(b'.') {
                return None;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(self.at(1), Some(b'+' | b'-')));
            let exponent = digits(self, self.i + 1 + sign);
            if exponent > 0 {
                self.i += 1 + sign + exponent;
            }
        }
        // A letter, a digit or `_` right after is a form not read.
        if self
            .peek()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return None;
        }
        self.previous = Previous::Number;
        Some(())
    }

    fn single(&mut self) -> Done {
        self.i += 1;
        loop {
            match self.peek()? {
                b'\'' => {
                    self.i += 1;
                    return Some(());
                }
                b'\\' if matches!(self.at(1), Some(b'\\' | b'\'')) => self.i += 2,
                _ => self.i += 1,
            }
        }
    }

    fn double(&mut self) -> Done {
        self.i += 1;
        loop {
            match self.peek()? {
                b'"' => {
                    self.i += 1;
                    return Some(());
                }
                b'\\' => {
                    let escaped = self.at(1)?;
                    if !matches!(
                        escaped,
                        b'n' | b't' | b'r' | b'0' | b'\\' | b'"' | b'$' | b'@' | b'e' | b'a'
                    ) || (escaped == b'0' && self.at(2).is_some_and(|b| b.is_ascii_digit()))
                    {
                        return None;
                    }
                    self.i += 2;
                }
                sigil @ (b'$' | b'@') => {
                    self.i += 1;
                    let braced = sigil == b'$' && self.peek() == Some(b'{');
                    if braced {
                        self.i += 1;
                    }
                    let name = self.word()?;
                    self.i += name.len();
                    if braced {
                        if self.peek() != Some(b'}') {
                            return None;
                        }
                        self.i += 1;
                    }
                    if !self.is_declared(sigil, name)
                        || matches!(self.peek(), Some(b'[' | b'{' | b'-' | b':' | b'\''))
                    {
                        return None;
                    }
                }
                _ => self.i += 1,
            }
        }
    }

    /// Reads `$name`, `$name[…]` or `$name{…}`.
    fn scalar(&mut self) -> Done {
        self.i += 1;
        let name = self.word()?;
        self.i += name.len();
        if let Some(open @ (b'[' | b'{')) = self.peek() {
            let (sigil, close) = if open == b'[' {
                (b'@', b']')
            } else {
                (b'%', b'}')
            };
            if !self.is_declared(sigil, name) {
                return None;
            }
            self.i += 1;
            self.subscript(close)?;
            self.previous = Previous::Other;
        } else {
            if !self.is_declared(b'$', name) {
                return None;
            }
            self.previous = Previous::Scalar;
        }
        self.assignable = true;
        Some(())
    }

    /// Reads what is in `[…]` or `{…}` after a name, up to `close`.
    ///
    /// For a hash, whose subscript `close`s with `}`, a plain word is the key.
    fn subscript(&mut self, close: u8) -> Done {
        self.blank();
        if close == b'}' {
            if let Some(word) = self.word() {
                let after = self.after_space(self.i + word.len());
                if self.s.get(after) == Some(&close) {
                    if QUOTE_LIKE.contains(&word) || word.starts_with("__") {
                        return None;
                    }
                    self.i = after + 1;
                    return Some(());
                }
            }
        }
        self.expression()?;
        self.blank();
        if self.peek() != Some(close) {
            return None;
        }
        self.i += 1;
        Some(())
    }

    /// Reads `@a` or `%h` of a declared name, not subscripted.
    fn aggregate(&mut self, sigil: u8) -> Done {
        self.i += 1;
        let name = self.word()?;
        self.i += name.len();
        if !self.is_declared(sigil, name) || matches!(self.peek(), Some(b'[' | b'{')) {
            return None;
        }
        self.previous = Previous::Other;
        self.assignable = true;
        Some(())
    }

    /// Whether the cursor is at a name declared with `sigil`.
    fn declared_next(&self, sigil: u8) -> bool {
        self.peek() == Some(sigil)
            && self
                .word_at(self.i + 1)
                .is_some_and(|name| self.is_declared(sigil, name))
    }

    /// Whether the cursor is at `$name{` of a declared hash.
    fn element_next(&self) -> bool {
        self.peek() == Some(b'$')
            && self.word_at(self.i + 1).is_some_and(|name| {
                self.s.get(self.i + 1 + name.len()) == Some(&b'{') && self.is_declared(b'%', name)
            })
    }

    /// Reads a word in a term's place: a listed call, or a key before `=>`.
    fn bareword(&mut self) -> Done {
        let word = self.word()?;
        let after = self.after_space(self.i + word.len());
        if self
            .s
            .get(after..)
            .is_some_and(|rest| rest.starts_with(b"=>"))
        {
            if QUOTE_LIKE.contains(&word) || word.starts_with("__") {
                return None;
            }
            self.i += word.len();
            self.previous = Previous::Other;
            return Some(());
        }
        self.i += word.len();
        if word == "time" {
            return self.time_call();
        }
        if !(CALLS.contains(&word) || matches!(word, "keys" | "values" | "exists" | "delete")) {
            return None;
        }
        self.listed_call(word)
    }

    /// Reads what follows the word `time`: no arguments, or `()`.
    fn time_call(&mut self) -> Done {
        self.blank();
        if self.peek() == Some(b'(') {
            self.i += 1;
            self.blank();
            if self.peek() != Some(b')') {
                return None;
            }
            self.i += 1;
        }
        self.previous = Previous::Other;
        Some(())
    }

    /// Reads the arguments of a call on the list, past its name `word`.
    ///
    /// They may be with or without parentheses, with a first argument of the
    /// kind it takes.
    fn listed_call(&mut self, word: &str) -> Done {
        self.blank();
        let parenthesised = self.peek() == Some(b'(');
        if parenthesised {
            self.i += 1;
            self.blank();
        }
        if matches!(word, "print" | "printf" | "say") {
            self.handle()?;
        }
        let first = match word {
            "push" | "unshift" | "pop" | "shift" | "sort" => self.declared_next(b'@'),
            "keys" | "values" => self.declared_next(b'%'),
            "exists" | "delete" => self.element_next(),
            _ => true,
        };
        if !first {
            return None;
        }
        if !parenthesised {
            return self.operand();
        }
        self.expression()?;
        self.blank();
        if self.peek() != Some(b')') {
            return None;
        }
        self.i += 1;
        self.previous = Previous::Close;
        self.assignable = false;
        Some(())
    }

    /// Reads `STDOUT` or `STDERR` right after `print`, which a term follows.
    fn handle(&mut self) -> Done {
        let Some(word) = self.word() else {
            return Some(());
        };
        let after = self.after_space(self.i + word.len());
        // A word and `=>` is a key, but after `print` it may be taken for a
        // handle: left to the code that is not read whole.
        if self
            .s
            .get(after..)
            .is_some_and(|rest| rest.starts_with(b"=>"))
        {
            return None;
        }
        if !matches!(word, "STDOUT" | "STDERR") {
            return Some(());
        }
        if matches!(self.s.get(after), None | Some(b',' | b')' | b';' | b'}')) {
            return None;
        }
        self.i += word.len();
        Some(())
    }
}

/// An operator the reader knows.
struct Operator {
    /// How many bytes it is.
    length: usize,
    /// Whether it sets its left side (`=`, `+=`).
    sets: bool,
    /// What follows it.
    step: Step,
}

/// Reads an operator `length` bytes long that sets nothing, with `step` after
/// it.
const fn plain(length: usize, step: Step) -> Operator {
    Operator {
        length,
        sets: false,
        step,
    }
}

/// Reads an operator `length` bytes long that sets its left side.
///
/// An operand follows it.
const fn assignment(length: usize) -> Operator {
    Operator {
        length,
        sets: true,
        step: Step::Operand,
    }
}

/// Where a run of statements is: the whole code, or a block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// The whole code, which ends at its end.
    Code,
    /// A block, which ends at its `}`.
    Block,
}

/// What an operator is followed by.
enum Step {
    /// The expression ends: no operator.
    End,
    /// An operand follows.
    Operand,
    /// A comma or `=>`, after which the list may end.
    Comma,
}
