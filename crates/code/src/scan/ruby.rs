//! The scan of Ruby code before its parse (see [`ruby`]), behind the
//! crate's `ruby` feature.

use super::{host_ruby, name_byte, opening, Next, Scanned};

mod heredoc;
mod names;
mod raw;
mod state;
#[cfg(test)]
mod tests;

use self::heredoc::heredoc_end;
use self::heredoc::heredoc_ended;
use self::heredoc::heredoc_word_line;
use self::heredoc::restart_heredoc;
use self::heredoc::ruby_heredoc;
use self::heredoc::End;
use self::names::last_name_ends_past_ascii;
use self::names::name_ends_past_ascii;
use self::names::ruby_escape;
use self::names::ruby_name_end;
pub(crate) use self::names::ruby_space;
use self::names::utf8_len;
use self::names::RUBY_OPERATOR_NAME;
use self::raw::raw_depth;
pub(crate) use self::raw::ruby_raw;
pub(crate) use self::raw::ruby_refusal;
pub(crate) use self::raw::Raw;
use self::state::Conditionals;
use self::state::Lit;
use self::state::Rb;
use self::state::RubyScan;

/// The most Ruby literals (strings, symbols, regular expressions, command
/// strings, `%` literals) open at once, one inside a `#{…}` field of the
/// other, before the code is not read. tree-sitter-ruby's scanner keeps
/// them in a state of 1 KB, five bytes each: past some 200 of them it keeps
/// none, and reads what follows as code. Real code opens three or four.
pub(crate) const MAX_RUBY_LITERALS: usize = 64;

/// How deep a Ruby `%` literal may nest its own delimiter (`%q(((…)))`)
/// before the code is not read: tree-sitter-ruby's scanner keeps the count
/// in a byte, which comes back to nothing past 255.
pub(crate) const MAX_RUBY_NESTING: usize = 200;

/// The longest word a Ruby heredoc may end at (`<<~WORD`) before the code
/// is not read: tree-sitter-ruby's scanner keeps its length in a byte, and
/// one longer than it holds makes it fail an assertion, which aborts the
/// process. Real code ends heredocs at a word of a few letters.
pub(crate) const MAX_HEREDOC_WORD: usize = 64;

/// The most Ruby heredocs open at once (started and not ended) before the
/// code is not read: their words share the scanner's 1 KB of state with the
/// literals.
pub(crate) const MAX_HEREDOCS: usize = 8;

/// The Ruby keywords after which code reads an operand (a `/` starts a
/// regular expression, `<<WORD` a heredoc), and a line's `if`, `while`, …
/// opens a block rather than ending a statement.
const RUBY_OPERAND_KEYWORDS: [&[u8]; 24] = [
    b"alias", b"undef", b"and", b"begin", b"case", b"class", b"def", b"do", b"else", b"elsif",
    b"ensure", b"for", b"if", b"in", b"module", b"not", b"or", b"rescue", b"return", b"then",
    b"unless", b"until", b"when", b"while",
];

/// The Ruby keywords that open a block an `end` closes, wherever they stand.
const RUBY_BLOCKS: [&[u8]; 6] = [b"begin", b"case", b"class", b"def", b"module", b"do"];

/// The Ruby keywords that open a block an `end` closes at the start of an
/// expression, and end a statement after one (`x if y`); `while`, `until`
/// and `for` take a `do` of their own.
const RUBY_HEADED: [&[u8]; 5] = [b"if", b"unless", b"while", b"until", b"for"];

/// The most `#{` Ruby code may hold, anywhere in its text: a literal opens
/// inside another only in a `#{…}` of it, so the scanner of tree-sitter-ruby
/// keeps at most one more literal than this at once, five bytes each of the
/// 1,024 its state is serialized in, however the context reads.
pub(crate) const MAX_RUBY_INTERPOLATIONS: usize = 150;

/// The most bytes the heredocs a Ruby text may start take in the scanner's
/// state, anywhere in it, each counted as the scanner writes it, four bytes
/// and its word: every `<<` and a word or a quoted word after it counts,
/// whether Ruby reads a heredoc there or not.
///
/// The scanner writes its state, when the parser asks for it, as a count of
/// literals, five bytes for each, a count of heredocs, and four bytes and the
/// word for each, into 1,024 bytes (`serialize` in `src/scanner.c`). It
/// gives up, writing nothing (the state is then lost, which is no harm but
/// a wrong reading of code with an error), when the literals alone take
/// 1,023 bytes or more (205 of them), and, before writing a heredoc, when
/// `size + 2 + word >= 1024`, though it then writes `4 + word` bytes: past
/// the buffer when `size + word` is 1,021, and the parser's
/// check of what it was given (`length <= 1024`) fails. With `L` literals
/// and heredocs of `H` bytes in all the state is `2 + 5L + H` bytes, so it
/// is written whole, and within 1,021 bytes, whatever the order, when
/// `2 + 5L + H <= 1,021` ([`MAX_RUBY_STATE`]): the first heredoc is written
/// at `size = 1 + 5L` with `size + 4 + word <= 2 + 5L + H <= 1,021`, so
/// `size + 2 + word < 1,024` always, and no byte is written past 1,021.
/// `H` is counted in the raw text, whatever its context, so it is never
/// less than the heredocs the scanner holds. `L`, the literals the scanner
/// holds, is at most the bytes that start one (`"`, `'`, a backtick, `/`
/// and `%`) in the text, [`MAX_RUBY_STATE`] being checked against that count
/// whenever the text starts a heredoc. It is that count and not the nesting
/// of `#{…}` (see [`MAX_RUBY_INTERPOLATIONS`]) that bounds the literals,
/// because where the parser has met an error it takes every token for valid,
/// and the scanner reads no literal's content but starts a literal at every
/// such byte: they are never closed. Without a heredoc `L` needs no bound,
/// for the state is then written whole (up to 204 literals) or not at all.
pub(crate) const MAX_RUBY_HEREDOC_BYTES: usize = 256;

/// The bytes of the scanner's state a text may take, as [`MAX_RUBY_HEREDOC_BYTES`]
/// has it: 1,024 less the three bytes the check and the writes of a heredoc
/// need past it.
pub(crate) const MAX_RUBY_STATE: usize = 1021;

/// What a scan of Ruby `code` finds.
///
/// Its depth counts the brackets of code left open, the blocks a keyword
/// opens to its `end` (`begin`, `do`, `def`, `class`, `module`, `case`, and
/// `if`, `unless`, `while`, `until` and `for` where they start an
/// expression, not where they end a statement), each literal, `#{…}` field
/// and heredoc body. Strings, symbols, regular expressions, command strings,
/// `%` literals, heredocs, character literals (`?(`) and comments are read
/// as tree-sitter-ruby reads them, its heredoc's end too.
///
/// Its marks are the limits of the grammar's scanner the code goes past,
/// past which the grammar reads other code than Ruby does or aborts: more
/// than [`MAX_RUBY_LITERALS`] literals open at once, a `%` literal that
/// nests its delimiter past [`MAX_RUBY_NESTING`], a heredoc word past
/// [`MAX_HEREDOC_WORD`] or not in ASCII (which the scanner cuts to bytes
/// and never finds again), and more than [`MAX_HEREDOCS`] heredocs open at
/// once.
///
/// Where the scan cannot tell what the text is (a `/`, `%`, `?`, `:` or
/// `<<` after a name and a space with no space after it, which may divide
/// or start a literal; a heredoc started in another's body; a line that
/// starts with a heredoc's word and goes on), it only counts more: to the
/// end of the line every opener counts and no closer closes, and to the end
/// of the code if the rest of that line may start a literal or a heredoc's
/// body is to come. There, each `#{` counts as a literal and each bracket
/// and `<` as a nesting of a `%` literal's delimiter.
#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
pub(crate) fn ruby(code: &str) -> Scanned {
    let text = code.as_bytes();
    // What the raw text alone shows past the grammar's scanner, whatever the
    // context, refuses the code before the scan reads any context.
    if ruby_raw(text).is_some() {
        return Scanned {
            marks: 1,
            ..Scanned::default()
        };
    }
    let mut scan = RubyScan::default();
    let mut at = 0;
    let mut line_start = true;
    // Whether the last line that held a token left a statement open (a
    // `.` or an operator ends it, `x = 1 +`), and whether this line holds
    // one: `__END__` ends the code only after a statement is done.
    let mut continues = false;
    let mut line_tokens = false;
    // Whether the last word was `def` (a method's name follows, which may
    // be an operator) or `class` (`class << self`), and whether a `.`, `&.`
    // or `::` came last (a member's name is no keyword).
    let mut after_def = false;
    let mut after_class = false;
    let mut member = false;
    // Whether the last word was `return`, after which `if` ends the
    // statement (`return if x`).
    let mut returned = false;
    // Whether the last token was a symbol: an operator's symbol after it is
    // one too (`alias :a :<<`).
    let mut symbol_last = false;
    // How many names an `alias` (two) or an `undef` (one) still waits for,
    // and whether a `defined?` still waits for its operand: a line that
    // ends there goes on, and a backtick or `<` where a name is due may be
    // the operator's name the grammar reads (`` alias `a ``, `alias <<A`).
    let mut names = 0_usize;
    let mut defined_wait = false;
    // Whether a `..` came last, and whether the last name came right after
    // one: after `.. x` the grammar reads a `/`, a `%` or a `<<` as an
    // operator where the scan reads the start of a literal.
    let mut after_range = false;
    // Where the last name past ASCII that a `!` or a `:` ends starts, read
    // when first needed.
    let mut late: Option<Option<usize>> = None;
    let mut range_name = false;
    // Where the next literal's opener or line feed is after the last symbol
    // of an operator.
    let mut next_mark = 0_usize;
    // In doubt, the openers a `%` literal's delimiter may be, and the
    // heredocs this line may start.
    let mut doubtful_openers = 0;
    let mut doubtful_heredocs = 0;
    while at < text.len() && !scan.refused() {
        let byte = text[at];
        if scan.unsure {
            // Where the scan is unsure what the text is, every character
            // past ASCII may be one the scanner asks of.
            scan.classed += usize::from(byte >= 0xc0 || matches!(byte, 0x1c..=0x1f));
            if byte == b'\n' {
                doubtful_heredocs = 0;
            }
            if byte == b'\n' && !scan.unsure_to_end {
                continues = true;
                scan.unsure = false;
                scan.next = Next::Operand;
                scan.command = false;
                line_start = true;
                at += 1;
                continue;
            }
            match byte {
                b'(' | b'[' | b'{' | b'<' => {
                    if byte != b'<' {
                        scan.push(Rb::Bracket(byte));
                    } else if text.get(at + 1) == Some(&b'<') {
                        // A heredoc's word the scanner cannot hold is
                        // refused here too.
                        match ruby_heredoc(text, at) {
                            Some(Err(())) => scan.marks += 1,
                            Some(Ok(_)) => {
                                // The heredocs a line starts are open at once.
                                doubtful_heredocs += 1;
                                if doubtful_heredocs > MAX_HEREDOCS {
                                    scan.marks += 1;
                                }
                            }
                            None => {}
                        }
                    }
                    doubtful_openers += 1;
                    if doubtful_openers > MAX_RUBY_NESTING {
                        scan.marks += 1;
                    }
                }
                b'#' if text.get(at + 1) == Some(&b'{') => {
                    scan.push(Rb::Field);
                    scan.literals += 1;
                    if scan.literals > MAX_RUBY_LITERALS {
                        scan.marks += 1;
                    }
                    at += 1;
                }
                byte if name_byte(byte) => {
                    let end = ruby_name_end(text, at);
                    let word = &text[at..end];
                    scan.classed += word.iter().skip(1).filter(|&&b| b >= 0xc0).count();
                    if RUBY_BLOCKS.contains(&word) || RUBY_HEADED.contains(&word) {
                        scan.push(Rb::Block { head: false });
                    }
                    at = end;
                    continue;
                }
                _ => {}
            }
            at += 1;
            continue;
        }
        match scan.top() {
            Some(Rb::Text {
                close,
                open,
                interp,
                nest,
                kind,
            }) => {
                // The scanner looks for the delimiters first, so a literal
                // whose delimiter is a backslash or a `#` ends at it
                // (`%q\a\`, `%#a#{`), and no escape or field starts there.
                let delimiter = byte == close;
                if byte == b'\\' && !delimiter {
                    at += 1 + text.get(at + 1).map_or(0, |&b| utf8_len(b));
                    continue;
                }
                if interp && byte == b'#' && !delimiter && text.get(at + 1) == Some(&b'{') {
                    scan.push(Rb::Field);
                    scan.next = Next::Operand;
                    scan.command = false;
                    at += 2;
                    continue;
                }
                if interp && byte == b'#' && !delimiter {
                    scan.classed += host_ruby::interpolated(text, at);
                }
                if kind == Lit::Words && (byte >= 0xc0 || matches!(byte, 0x1c..=0x1f)) {
                    scan.classed += usize::from(host_ruby::blank_at(code, at));
                }
                if open != 0 && byte == open {
                    if nest + 1 > MAX_RUBY_NESTING {
                        scan.marks += 1;
                    }
                    scan.set_top(Rb::Text {
                        close,
                        open,
                        interp,
                        nest: nest + 1,
                        kind,
                    });
                } else if byte == close {
                    if nest > 0 {
                        scan.set_top(Rb::Text {
                            close,
                            open,
                            interp,
                            nest: nest - 1,
                            kind,
                        });
                    } else {
                        scan.pop();
                        at += 1;
                        if kind == Lit::Regex {
                            scan.classed += host_ruby::after_regex(text, at);
                        }
                        if close == b'/' {
                            // A regular expression's flags.
                            while at < text.len() && text[at].is_ascii_lowercase() {
                                at += 1;
                            }
                        }
                        scan.next = Next::Operator;
                        scan.command = false;
                        continue;
                    }
                } else if byte == b'\n' && !scan.pending.is_empty() {
                    // A heredoc's body starts at the end of a line that
                    // holds it inside a literal.
                    scan.doubt(text, at);
                    scan.unsure_to_end = true;
                    continue;
                }
                at += 1;
                continue;
            }
            Some(Rb::Heredoc(index, start)) => {
                let Some(heredoc) = scan.heredocs.get(index) else {
                    break;
                };
                let interp = heredoc.interp;
                let word = heredoc.word.clone();
                if start {
                    // A line of the body: its end is read where the line
                    // starts, past spaces and tabs for `<<-` and `<<~`.
                    let mut from = at;
                    while from < text.len() && matches!(text[from], b' ' | b'\t') {
                        from += 1;
                    }
                    let ends = if from > at && !heredoc.indent {
                        End::Not
                    } else {
                        heredoc_end(text, from, &heredoc.word)
                    };
                    match ends {
                        End::Ends(end) => {
                            scan.pop();
                            at = end;
                            heredoc_ended(&mut scan);
                        }
                        End::Unsure => {
                            scan.doubt(text, at);
                            scan.unsure_to_end = true;
                        }
                        End::Not => scan.set_top(Rb::Heredoc(index, false)),
                    }
                    continue;
                }
                match byte {
                    b'\n' => {
                        scan.set_top(Rb::Heredoc(index, true));
                        at += 1;
                    }
                    // The grammar reads the heredoc's end after a carriage return
                    // as after a line feed; Ruby, only after the line feed.
                    b'\r' if text.get(at + 1) != Some(&b'\n') => {
                        scan.doubt(text, at);
                        scan.unsure_to_end = true;
                    }
                    b'\\' if interp => {
                        // An escape, as the grammar reads it; it reads the
                        // heredoc's end again after it.
                        if let Some(len) = ruby_escape(text, at) {
                            at += len;
                            restart_heredoc(&mut scan, text, &mut at);
                        } else {
                            scan.doubt(text, at);
                            scan.unsure_to_end = true;
                        }
                    }
                    b'#' if interp && text.get(at + 1) == Some(&b'{') => {
                        scan.push(Rb::Field);
                        scan.next = Next::Operand;
                        scan.command = false;
                        at += 2;
                    }
                    b'#' if interp && matches!(text.get(at + 1), Some(b'@' | b'$')) => {
                        scan.classed += host_ruby::interpolated(text, at);
                        // The grammar reads the heredoc's end again after the
                        // variable: it may end it only where the rest of the
                        // line is its word.
                        if heredoc_word_line(&mut scan, text, at, &word) {
                            scan.doubt(text, at);
                            scan.unsure_to_end = true;
                        } else {
                            at += 1;
                        }
                    }
                    _ => at += 1,
                }
                continue;
            }
            _ => {}
        }
        // Code.
        if line_start {
            line_start = false;
            if text[at..].starts_with(b"=begin") && text.get(at + 6).is_none_or(|&b| ruby_space(b))
            {
                // A comment to a line that starts with `=end`.
                let mut from = at;
                loop {
                    let Some(found) = text[from..].iter().position(|&b| b == b'\n') else {
                        at = text.len();
                        break;
                    };
                    from += found + 1;
                    if text[from..].starts_with(b"=end")
                        && text.get(from + 4).is_none_or(|&b| ruby_space(b))
                    {
                        at = text[from..]
                            .iter()
                            .position(|&b| b == b'\n')
                            .map_or(text.len(), |end| from + end);
                        break;
                    }
                }
                continue;
            }
            // `__END__` alone on its line, as Ruby ends the code there, and the
            // grammar only at the top level (not inside a bracket, a block or a
            // field, where it is a name).
            let rest = text.get(at + 7..).unwrap_or_default();
            if scan.frames.is_empty()
                && !continues
                && text[at..].starts_with(b"__END__")
                && (rest.is_empty() || rest.starts_with(b"\n") || rest.starts_with(b"\r\n"))
            {
                break;
            }
        }
        scan.classed += host_ruby::in_code(code, at);
        match byte {
            b'\n' => {
                if let Some(Rb::Block { head: true }) = scan.top() {
                    scan.set_top(Rb::Block { head: false });
                }
                at += 1;
                line_start = true;
                returned = false;
                if std::mem::take(&mut line_tokens) {
                    continues = scan.next == Next::Operand
                        || member
                        || names > 0
                        || defined_wait
                        || scan.conditionals.open > 0;
                }
                if scan.next != Next::Operand {
                    // A statement ended: no conditional is open.
                    scan.conditionals = Conditionals::default();
                }
                scan.next = Next::Operand;
                scan.command = false;
                if !scan.pending.is_empty() {
                    // The bodies of the heredocs the line started, one
                    // after the other, the first on top.
                    if scan
                        .frames
                        .iter()
                        .any(|frame| matches!(frame, Rb::Heredoc(..)))
                    {
                        scan.doubt(text, at);
                        scan.unsure_to_end = true;
                        continue;
                    }
                    let mut pending = std::mem::take(&mut scan.pending);
                    let first = pending.remove(0);
                    scan.queue = pending;
                    scan.push(Rb::Heredoc(first, true));
                }
                continue;
            }
            b'\r' if !scan.pending.is_empty() && text.get(at + 1) != Some(&b'\n') => {
                // The grammar starts a heredoc's body after a carriage return.
                scan.doubt(text, at);
                scan.unsure_to_end = true;
                continue;
            }
            b' ' | b'\t' | b'\r' | 0x0b | 0x0c => {
                if scan.command {
                    scan.next = Next::Either;
                }
                at += 1;
                continue;
            }
            b'\\' if matches!(text.get(at + 1), Some(b'\n')) => {
                at += 2;
                continue;
            }
            b'#' => {
                while at < text.len() && text[at] != b'\n' {
                    at += 1;
                }
                continue;
            }
            _ => {}
        }
        line_tokens = true;
        let was_command = scan.command;
        scan.command = false;
        let was_return = std::mem::take(&mut returned);
        let was_symbol = std::mem::take(&mut symbol_last);
        let naming = names > 0;
        names = names.saturating_sub(1);
        defined_wait = false;
        let was_range = std::mem::take(&mut after_range);
        // A method's name, which may be an operator (`def <=>`, `` def `
        // ``).
        if after_def && !name_byte(byte) && RUBY_OPERATOR_NAME.contains(&byte) {
            after_def = false;
            let first = at;
            while at < text.len() && RUBY_OPERATOR_NAME.contains(&text[at]) {
                if at > first {
                    scan.classed += host_ruby::in_code(code, at);
                }
                at += 1;
            }
            scan.next = Next::Operand;
            continue;
        }
        if name_byte(byte) || byte == b'@' || (byte == b'$' && text.get(at + 1).is_some()) {
            let start = at;
            range_name = was_range;
            if byte == b'$' {
                // A global, `$"` and `$'` among them.
                at += 1;
                if text.get(at) == Some(&b'-') {
                    at += 1;
                }
                if text.get(at).is_some_and(|&b| name_byte(b)) {
                    at = ruby_name_end(text, at);
                    scan.classed += host_ruby::word(text, start, at);
                } else {
                    at += text.get(at).map_or(0, |&b| utf8_len(b));
                }
                scan.next = Next::Operator;
                scan.command = true;
                member = false;
                after_def = false;
                continue;
            }
            while at < text.len() && text[at] == b'@' {
                at += 1;
            }
            at = ruby_name_end(text, at);
            scan.classed += host_ruby::word(text, start, at);
            let word = &text[start..at];
            let digit = byte.is_ascii_digit();
            if digit {
                // A number, its fraction and exponent with it.
                while at + 1 < text.len() && text[at] == b'.' && text[at + 1].is_ascii_digit() {
                    at = ruby_name_end(text, at + 1);
                }
                scan.next = Next::Operator;
                member = false;
                after_def = false;
                continue;
            }
            // `empty?`, `save!`: a method's name, but `x != y`; a `?` before
            // what may start a literal is a name's or a conditional's.
            match text.get(at) {
                Some(b'!') if !matches!(text.get(at + 1), Some(b'=' | b'~')) => at += 1,
                Some(b'?') => match text.get(at + 1) {
                    None => at += 1,
                    Some(&b)
                        if b.is_ascii_whitespace() || name_byte(b) || b")]},;.(:{".contains(&b) =>
                    {
                        at += 1;
                    }
                    Some(_) => {
                        scan.doubt(text, at);
                        continue;
                    }
                },
                _ => {}
            }
            // A label (`key: value`) is no keyword.
            let label = text.get(at) == Some(&b':') && text.get(at + 1) != Some(&b':');
            let keyword = !member && !after_def && !label && byte != b'@';
            let was_def = after_def;
            member = false;
            after_def = false;
            after_class = false;
            if label {
                at += 1;
                scan.next = Next::Operand;
                continue;
            }
            if !keyword {
                // A method's name after `def` may be `self.name`.
                if was_def && text.get(at) == Some(&b'.') {
                    at += 1;
                    after_def = true;
                    continue;
                }
                scan.next = Next::Operator;
                scan.command = true;
                continue;
            }
            if word == b"end" {
                if let Some(Rb::Block { .. }) = scan.top() {
                    scan.pop();
                }
                scan.next = Next::Operator;
                continue;
            }
            if word == b"do" {
                match scan.top() {
                    Some(Rb::Block { head: true }) => scan.set_top(Rb::Block { head: false }),
                    _ => scan.push(Rb::Block { head: false }),
                }
            } else if RUBY_BLOCKS.contains(&word) {
                scan.push(Rb::Block { head: false });
            } else if RUBY_HEADED.contains(&word) && scan.next == Next::Operand && !was_return {
                let head = matches!(word, b"while" | b"until" | b"for");
                scan.push(Rb::Block { head });
            }
            match word {
                b"alias" => names = 2,
                b"undef" => names = 1,
                _ => {}
            }
            defined_wait = word == b"defined" && at > 0 && text[at - 1] == b'?';
            after_def = word == b"def";
            after_class = word == b"class";
            returned = word == b"return";
            if RUBY_OPERAND_KEYWORDS.contains(&word) {
                scan.next = Next::Operand;
            } else if matches!(
                word,
                b"self" | b"nil" | b"true" | b"false" | b"__FILE__" | b"__LINE__" | b"__dir__"
            ) {
                scan.next = Next::Operator;
            } else {
                scan.next = Next::Operator;
                scan.command = true;
            }
            continue;
        }
        let after = text.get(at + 1).copied();
        // What may start a literal after a name and a space, with no space
        // after it, may be its argument or an operator.
        let either = scan.next == Next::Either && was_command;
        let spaced_after = after.is_none_or(|b| b.is_ascii_whitespace() || b == b'=');
        let was_member = std::mem::take(&mut member);
        let class = std::mem::take(&mut after_class);
        let range_named = std::mem::take(&mut range_name);
        after_def = false;
        match byte {
            // Where an `alias` or an `undef` waits for a name, the grammar reads
            // a backtick or a `<` as the operator's name, where the scan reads
            // the start of a string or a heredoc.
            b'`' | b'<' if naming => {
                scan.doubt(text, at);
                continue;
            }
            // After `.. x` the grammar reads the `/`, the `%` or the `<<` as an
            // operator, where it reads a name and a space and a `/` as a
            // literal elsewhere.
            b'/' | b'%' if range_named && either && !spaced_after => {
                scan.doubt(text, at);
                continue;
            }
            b'<' if range_named && after == Some(b'<') && was_command => {
                scan.doubt(text, at);
                continue;
            }
            // After a name and a space, a `/` or a `%` with no space after it
            // is a literal's start to the scan, and may divide or take a modulo:
            // then a name past ASCII that a `!` or a `:` ends, in what the scan
            // reads as the literal's text, is code the scanner asks of the host
            // about (`p %x(é!)`). It is unsure when the rest of the code holds
            // one, to its end, as a literal may go on to there.
            b'/' | b'%'
                if either
                    && !spaced_after
                    && (*late.get_or_insert_with(|| last_name_ends_past_ascii(text)))
                        .is_some_and(|last| last >= at) =>
            {
                scan.doubt(text, at);
                scan.unsure_to_end = true;
                continue;
            }
            // A method's name after a `.`, `&.` or `::`: a call to the backtick
            // method, which takes an argument as any other.
            b'`' if was_member => {
                scan.next = Next::Operator;
                scan.command = true;
            }
            // A `%` and a literal's kind and delimiter right after a name, with
            // no space: a modulo of the name by a call, or the argument of a
            // call the grammar reads, and the scan cannot tell which.
            b'%' if was_command
                && scan.next == Next::Operator
                && after.is_some_and(|b| b"qQwWiIsrx".contains(&b))
                && text
                    .get(at + 2)
                    .is_some_and(|b| b.is_ascii_punctuation() && *b != b'=') =>
            {
                scan.doubt(text, at);
                continue;
            }
            b'"' | b'`' => {
                scan.push(Rb::Text {
                    close: byte,
                    open: 0,
                    interp: true,
                    nest: 0,
                    kind: Lit::Plain,
                });
            }
            b'\'' => scan.push(Rb::Text {
                close: byte,
                open: 0,
                interp: false,
                nest: 0,
                kind: Lit::Plain,
            }),
            // After a name and a space, the grammar reads a `/` or a `%` with no
            // space after it as a literal's start, as Ruby reads a call's
            // argument (`p /a/`): where Ruby reads a division of a local
            // (`x = 1; x /2`) the grammar reads more as literal than Ruby does,
            // and this scan reads it as the grammar does.
            b'/' | b'%' if scan.conditionals.colon && either && !spaced_after => {
                scan.doubt(text, at);
                continue;
            }
            b'<' if scan.conditionals.colon && after == Some(b'<') && !class && was_command => {
                scan.doubt(text, at);
                continue;
            }
            b'/' if scan.next == Next::Operand || (either && !spaced_after) => {
                scan.push(Rb::Text {
                    close: b'/',
                    open: 0,
                    interp: true,
                    nest: 0,
                    kind: Lit::Regex,
                });
            }
            b'%' if scan.next == Next::Operand || (either && !spaced_after) => {
                let mut kind = after;
                let mut delimiter_at = at + 1;
                if kind.is_some_and(|b| b"qQwWiIsrx".contains(&b)) {
                    delimiter_at += 1;
                } else {
                    kind = None;
                }
                let Some(delimiter) = text.get(delimiter_at).copied() else {
                    at += 1;
                    continue;
                };
                if delimiter.is_ascii_whitespace() || delimiter == b'=' {
                    scan.doubt(text, at);
                    scan.unsure_to_end = true;
                    continue;
                }
                if delimiter.is_ascii_alphanumeric() || delimiter >= 0x80 {
                    // No literal: an operator (or an error).
                    scan.next = Next::Operand;
                    at += 1;
                    continue;
                }
                let (open, close) = match delimiter {
                    b'(' => (b'(', b')'),
                    b'[' => (b'[', b']'),
                    b'{' => (b'{', b'}'),
                    b'<' => (b'<', b'>'),
                    other => (0, other),
                };
                let interp = !kind.is_some_and(|b| b"qwis".contains(&b));
                let kind = match kind {
                    Some(b'w' | b'W' | b'i' | b'I') => Lit::Words,
                    Some(b'r') => Lit::Regex,
                    _ => Lit::Plain,
                };
                scan.push(Rb::Text {
                    close,
                    open,
                    interp,
                    nest: 0,
                    kind,
                });
                at = delimiter_at + 1;
                continue;
            }
            b'?' if scan.next == Next::Operand || (either && !spaced_after) => {
                if either || after.is_none_or(|b| b.is_ascii_whitespace()) {
                    if either {
                        scan.doubt(text, at);
                        continue;
                    }
                    scan.next = Next::Operand;
                    at += 1;
                    continue;
                }
                // A character literal: `?a`, `?(`, `?\n`.
                let mut end = at + 1;
                if after == Some(b'\\') {
                    let escaped = text.get(end + 1).copied();
                    if escaped.is_none_or(|b| b"uxCMc".contains(&b) || b.is_ascii_digit()) {
                        scan.doubt(text, at);
                        continue;
                    }
                    end += 1;
                }
                end += text.get(end).map_or(0, |&b| utf8_len(b));
                if text.get(end).is_some_and(|&b| name_byte(b)) {
                    scan.doubt(text, at);
                    continue;
                }
                at = end;
                scan.next = Next::Operator;
                continue;
            }
            // After a value, as a string or a number or a `)`, no symbol starts: the
            // grammar reads the colon of a conditional (`a ? (b) :c`) or of a key
            // that is a string (`{"a":c}`), and what follows is code.
            b':' if scan.next == Next::Operator
                && !was_symbol
                && after.is_some_and(|b| b != b':' && !b.is_ascii_whitespace()) =>
            {
                scan.conditionals.colon |= scan.conditionals.open > 0;
                scan.conditionals.open = scan.conditionals.open.saturating_sub(1);
                scan.next = Next::Operand;
            }
            // After a name and a space (`a ? b :c`), or a symbol with a
            // conditional open (`a ? :b :c`), the colon may be a conditional's
            // or begin a symbol, and the grammar reads the first: what follows
            // is code, or a symbol's name.
            b':' if scan.next != Next::Operand
                && scan.conditionals.open > 0
                && after.is_some_and(|b| b != b':' && !b.is_ascii_whitespace()) =>
            {
                scan.conditionals.open = scan.conditionals.open.saturating_sub(1);
                scan.doubt(text, at);
                continue;
            }
            b':' if after == Some(b':') => {
                at += 2;
                member = true;
                scan.next = Next::Operator;
                continue;
            }
            b':' if matches!(after, Some(b'"' | b'\'')) => {
                scan.push(Rb::Text {
                    close: after.unwrap_or(b'"'),
                    open: 0,
                    interp: after == Some(b'"'),
                    nest: 0,
                    kind: Lit::Plain,
                });
                at += 2;
                continue;
            }
            // A symbol right after a symbol (`:s:é!`), or after a name in a
            // hash's braces (`{x.y :é!`), where the grammar reads what follows
            // the colon as a name, whose end the scanner asks of the host.
            b':' if after.is_some_and(name_byte)
                && ((was_symbol && at > 0 && !text[at - 1].is_ascii_whitespace())
                    || (scan.next != Next::Operand
                        && scan.top() == Some(Rb::Bracket(b'{'))
                        && name_ends_past_ascii(text, at + 1))) =>
            {
                scan.doubt(text, at);
                continue;
            }
            b':' if after.is_some_and(name_byte) => {
                // A symbol.
                at = ruby_name_end(text, at + 1);
                if matches!(text.get(at), Some(b'?' | b'!' | b'=')) {
                    at += 1;
                }
                scan.next = Next::Operator;
                symbol_last = true;
                continue;
            }
            b':' if after.is_some_and(|b| RUBY_OPERATOR_NAME.contains(&b)) => {
                // After a symbol (`alias :a :<<`) it is another, and after a name
                // and a space (`wont_be :<, 1`) the grammar reads it as a
                // call's argument.
                let run = text[at + 1..]
                    .iter()
                    .take_while(|b| RUBY_OPERATOR_NAME.contains(b))
                    .count();
                // A symbol's operator ends at a space or a closer; after a name
                // and a space, anything else after it may be the colon of a
                // conditional and a literal or an operator the grammar reads.
                let ends = text
                    .get(at + 1 + run)
                    .is_none_or(|b| b.is_ascii_whitespace() || b",)]};.".contains(b));
                // Not a name the grammar knows (`:<</`, `:%x`) it may read as
                // the operator's name and more, wherever the symbol stands.
                let valid = [
                    "+", "-", "*", "/", "%", "**", "==", "!=", "=~", "!~", "===", "<=>", "<", "<=",
                    ">", ">=", "<<", ">>", "&", "|", "^", "~", "!", "[]", "[]=", "+@", "-@", "~@",
                    "!@", "`",
                ]
                .iter()
                .any(|name| name.as_bytes() == &text[at + 1..at + 1 + run]);
                // Whether the rest of the line holds a literal's opener, found
                // once for the line and its symbols, so a line of many is
                // read in linear time.
                let from = at + 1 + run;
                if next_mark < from {
                    next_mark = text[from..]
                        .iter()
                        .position(|&b| b == b'\n' || b"\"'`%/\\?:<".contains(&b))
                        .map_or(text.len(), |found| from + found);
                }
                let literal = text.get(next_mark).is_some_and(|&b| b != b'\n');
                if !ends && (!valid || literal || (scan.next != Next::Operand && !was_symbol)) {
                    scan.doubt(text, at);
                    continue;
                }
                // The symbol of an operator: `:/`, `:<=>`, `:[]=`.
                at += 1;
                while at < text.len() && RUBY_OPERATOR_NAME.contains(&text[at]) {
                    scan.classed += host_ruby::in_code(code, at);
                    at += 1;
                }
                scan.next = Next::Operator;
                symbol_last = true;
                continue;
            }
            // After a name, spaced or not, the grammar reads `<<WORD` as a
            // heredoc (`x<<A`), after a value as a shift (`1<<A`).
            b'<' if after == Some(b'<')
                && !class
                && (scan.next == Next::Operand || was_command) =>
            {
                match ruby_heredoc(text, at) {
                    Some(Err(())) => {
                        scan.marks += 1;
                        continue;
                    }
                    Some(Ok((heredoc, end))) => {
                        let open = scan
                            .frames
                            .iter()
                            .filter(|frame| matches!(frame, Rb::Heredoc(..)))
                            .count();
                        if open > 0 {
                            // A heredoc started in another's body.
                            scan.doubt(text, at);
                            scan.unsure_to_end = true;
                            continue;
                        }
                        scan.heredocs.push(heredoc);
                        scan.pending.push(scan.heredocs.len() - 1);
                        if scan.pending.len() > MAX_HEREDOCS {
                            scan.marks += 1;
                        }
                        at = end;
                        scan.next = Next::Operator;
                        continue;
                    }
                    None => {
                        at += 2;
                        scan.next = Next::Operand;
                        continue;
                    }
                }
            }
            b'(' | b'[' | b'{' => {
                scan.push(Rb::Bracket(byte));
                scan.next = Next::Operand;
            }
            b')' | b']' => {
                if scan.top() == Some(Rb::Bracket(opening(byte))) {
                    scan.pop();
                }
                scan.next = Next::Operator;
            }
            b'}' => {
                match scan.top() {
                    Some(Rb::Field) => {
                        scan.pop();
                        at += 1;
                        if let Some(Rb::Heredoc(..)) = scan.top() {
                            // The grammar reads the heredoc's end again
                            // where the field ends.
                            restart_heredoc(&mut scan, text, &mut at);
                        }
                        continue;
                    }
                    Some(Rb::Bracket(b'{')) => scan.pop(),
                    _ => {}
                }
                scan.next = Next::Operator;
                scan.command = true;
            }
            b';' => {
                if let Some(Rb::Block { head: true }) = scan.top() {
                    scan.set_top(Rb::Block { head: false });
                }
                scan.conditionals = Conditionals::default();
                scan.next = Next::Operand;
            }
            b'.' if after == Some(b'.') => {
                after_range = true;
                at += 2;
                if text.get(at) == Some(&b'.') {
                    at += 1;
                }
                scan.next = Next::Operand;
                continue;
            }
            b'.' => {
                member = true;
                scan.next = Next::Operator;
            }
            b'&' if after == Some(b'.') => {
                member = true;
                at += 2;
                scan.next = Next::Operator;
                continue;
            }
            b'?' => {
                scan.conditionals.open += 1;
                scan.next = Next::Operand;
            }
            b':' => {
                scan.conditionals.colon |= scan.conditionals.open > 0;
                scan.conditionals.open = scan.conditionals.open.saturating_sub(1);
                scan.next = Next::Operand;
            }
            _ => scan.next = Next::Operand,
        }
        at += 1;
    }
    Scanned {
        depth: scan.most,
        marks: scan.marks,
        classed: scan.classed,
        raw_depth: raw_depth(text),
        ..Scanned::default()
    }
}
