//! A small reading of the regular expressions `pkill` and `killall -r` take.
//!
//! They use POSIX extended syntax. The reading is enough to answer two
//! questions about one:
//! - does every match of it hold a letter or digit it spells out;
//! - can it match a given name.
//!
//! Anything it does not know exactly is taken as matching more. `.`, a set
//! and an escape are any one character, and a quantifier is a run of them.
//! So an answer of "no" is always right, and "yes" may be too many.

/// The deepest nesting of groups read; deeper cannot be read.
const MAX_NESTING: usize = 32;

/// A regular expression as the guard reads it.
enum Re {
    Char(char),
    /// Matches `.`, an escape, or what is only known to be one character.
    Any,
    Set(Box<Set>),
    /// Matches `^`, only at the start of the name.
    Start,
    /// Matches `$`, only at its end.
    End,
    Seq(Vec<Re>),
    Alt(Vec<Re>),
    /// Matches `x*`.
    Star(Box<Re>),
    /// Matches `x+`.
    Plus(Box<Re>),
    /// Matches `x?`.
    Opt(Box<Re>),
}

/// A `[…]` set.
#[derive(Default)]
struct Set {
    negated: bool,
    /// Something in it that is not read exactly, so it matches any character.
    ///
    /// Examples are a collating element, an escape and a range written
    /// backwards.
    unknown: bool,
    chars: Vec<char>,
    ranges: Vec<(char, char)>,
    classes: Vec<Class>,
}

/// Whether a character is in a class.
type Class = fn(&char) -> bool;

/// Names `[:alpha:]` and the other character classes.
const CLASSES: [(&str, Class); 12] = [
    ("alpha", char::is_ascii_alphabetic),
    ("digit", char::is_ascii_digit),
    ("alnum", char::is_ascii_alphanumeric),
    ("upper", char::is_ascii_uppercase),
    ("lower", char::is_ascii_lowercase),
    ("space", |c| c.is_ascii_whitespace() || *c == '\x0b'),
    ("blank", |c| matches!(c, ' ' | '\t')),
    ("punct", char::is_ascii_punctuation),
    ("print", |c| c.is_ascii_graphic() || *c == ' '),
    ("graph", char::is_ascii_graphic),
    ("cntrl", char::is_ascii_control),
    ("xdigit", char::is_ascii_hexdigit),
];

impl Set {
    fn matches(&self, c: char, ignore_case: bool) -> bool {
        if self.unknown {
            return true;
        }
        let holds = |c: char| {
            self.chars.contains(&c)
                || self.ranges.iter().any(|&(low, high)| low <= c && c <= high)
                || self.classes.iter().any(|class| class(&c))
        };
        let found = holds(c)
            || (ignore_case && (holds(c.to_ascii_lowercase()) || holds(c.to_ascii_uppercase())));
        found != self.negated
    }
}

/// What a `/` in an expression is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slash {
    /// It ends a folder.
    ///
    /// What comes before it in a branch is the folder of a command line's
    /// program. The program starts where it ends (`/sbin/init`).
    EndsFolder,
    /// A plain character.
    Plain,
}

struct RegexParser<'a> {
    chars: &'a [char],
    at: usize,
    slash: Slash,
}

/// Returns the expression, when it can be read all the way.
fn parse(pattern: &str, slash: Slash) -> Option<Re> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut parser = RegexParser {
        chars: &chars,
        at: 0,
        slash,
    };
    let re = parser.alternation(0)?;
    (parser.at == chars.len()).then_some(re)
}

impl RegexParser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    /// Returns the branches up to a `)` or the end.
    fn alternation(&mut self, depth: usize) -> Option<Re> {
        if depth > MAX_NESTING {
            return None;
        }
        let first = self.branch(depth)?;
        if self.peek() != Some('|') {
            return Some(first);
        }
        let mut branches = vec![first];
        while self.peek() == Some('|') {
            self.at += 1;
            branches.push(self.branch(depth)?);
        }
        Some(Re::Alt(branches))
    }

    /// Returns one branch: a sequence of atoms with their quantifiers.
    fn branch(&mut self, depth: usize) -> Option<Re> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            self.at += 1;
            let atom = match c {
                // An anchor takes a quantifier too (`^*x`, `$?x`), which .NET
                // accepts and reads as an anchor that may be absent.
                '^' => {
                    let anchor = self.quantified(Re::Start);
                    items.push(anchor);
                    continue;
                }
                '$' => {
                    let anchor = self.quantified(Re::End);
                    items.push(anchor);
                    continue;
                }
                '/' if self.slash == Slash::EndsFolder => {
                    items.clear();
                    items.push(Re::Start);
                    continue;
                }
                '\\' => {
                    let escaped = self.peek()?;
                    self.at += 1;
                    escape(escaped)
                }
                '[' => Re::Set(Box::new(self.set()?)),
                '(' => {
                    let inner = self.alternation(depth + 1)?;
                    if self.peek() != Some(')') {
                        return None;
                    }
                    self.at += 1;
                    inner
                }
                // A quantifier with nothing before it is not read exactly.
                '.' | '*' | '+' | '?' => Re::Any,
                c => Re::Char(c),
            };
            items.push(self.quantified(atom));
        }
        Some(Re::Seq(items))
    }

    /// Returns a `[…]` set.
    ///
    /// Its `]` may be its first character, and it may hold `[:alpha:]`.
    ///
    /// The `[` is read.
    fn set(&mut self) -> Option<Set> {
        let mut set = Set::default();
        if self.peek() == Some('^') {
            set.negated = true;
            self.at += 1;
        }
        if self.peek() == Some(']') {
            set.chars.push(']');
            self.at += 1;
        }
        loop {
            let c = self.peek()?;
            self.at += 1;
            match c {
                ']' => return Some(set),
                '[' if matches!(self.peek(), Some(':' | '.' | '=')) => {
                    let kind = self.peek()?;
                    self.at += 1;
                    let start = self.at;
                    loop {
                        let c = self.peek()?;
                        self.at += 1;
                        if c == kind && self.peek() == Some(']') {
                            break;
                        }
                    }
                    let name: String = self.chars[start..self.at - 1].iter().collect();
                    self.at += 1;
                    let class = CLASSES.iter().find(|(known, _)| *known == name);
                    match class {
                        Some((_, class)) if kind == ':' => set.classes.push(*class),
                        _ => set.unknown = true,
                    }
                }
                '\\' => set.unknown = true,
                c => {
                    let end = self
                        .chars
                        .get(self.at + 1)
                        .copied()
                        .filter(|end| self.peek() == Some('-') && *end != ']');
                    match end {
                        Some(end) if c <= end => {
                            set.ranges.push((c, end));
                            self.at += 2;
                        }
                        Some(_) => {
                            set.unknown = true;
                            self.at += 2;
                        }
                        None => set.chars.push(c),
                    }
                }
            }
        }
    }

    /// Returns the quantifiers after an atom, as the atom they make.
    ///
    /// `*`, `?` and `{0,…}` let it match nothing. All but `?` and `{0}`/`{1}`
    /// let it repeat.
    fn quantified(&mut self, atom: Re) -> Re {
        let (mut optional, mut repeats) = (false, false);
        loop {
            match self.peek() {
                Some('*') => {
                    optional = true;
                    repeats = true;
                    self.at += 1;
                }
                Some('?') => {
                    optional = true;
                    self.at += 1;
                }
                Some('+') => {
                    repeats = true;
                    self.at += 1;
                }
                Some('{') => {
                    // `{2}`, `{0,3}`: digits and commas up to a `}`. Only those
                    // are scanned, so a run of `{` is read in linear time.
                    let width = self.chars[self.at + 1..]
                        .iter()
                        .take_while(|c| c.is_ascii_digit() || **c == ',')
                        .count();
                    if width == 0 || self.chars.get(self.at + 1 + width) != Some(&'}') {
                        break;
                    }
                    let bound: String = self.chars[self.at + 1..self.at + 1 + width]
                        .iter()
                        .collect();
                    let (least, most) = match bound.split_once(',') {
                        Some((least, most)) => (least, Some(most)),
                        None => (bound.as_str(), None),
                    };
                    optional |= least.chars().all(|c| c == '0');
                    repeats |= match most {
                        None => !at_most_one(least),
                        Some("") => true,
                        Some(most) => !at_most_one(most),
                    };
                    self.at += width + 2;
                }
                _ => break,
            }
        }
        match (optional, repeats) {
            (false, false) => atom,
            (true, false) => Re::Opt(Box::new(atom)),
            (false, true) => Re::Plus(Box::new(atom)),
            (true, true) => Re::Star(Box::new(atom)),
        }
    }
}

/// Returns whether a bound written in digits is 0 or 1.
fn at_most_one(digits: &str) -> bool {
    let digits = digits.trim_start_matches('0');
    digits.is_empty() || digits == "1"
}

/// Returns what `\x` stands for.
///
/// It is usually one character (`\w`, `\.`). But `\b` and `\<` may match no
/// character at all, and `\1` repeats an earlier group.
fn escape(escaped: char) -> Re {
    match escaped {
        'b' | 'B' | '<' | '>' | '`' | '\'' => Re::Opt(Box::new(Re::Any)),
        '1'..='9' => Re::Star(Box::new(Re::Any)),
        _ => Re::Any,
    }
}

/// Returns whether a .NET pattern holds something the POSIX reading would take for text.
///
/// The pattern is a PowerShell `-match` pattern. Such a pattern is not read
/// at all. It holds one of these:
/// - A group that starts with `(?`: a lookaround, an option, a comment, a
///   named group, a conditional.
/// - An escape that is a letter or digit other than `\d \D \w \W \s \S \b
///   \B` (`\x6f`, `\157`, `\cO`, `o`, `\p{L}`, `\k<n>`).
/// - A backslash inside a bracket expression. .NET reads it as an escape, so
///   `[\]o]` is the set `]` and `o`, where POSIX closes the set at the first
///   `]`.
/// - A `[` inside one. `[:`, `[.` and `[=` are a plain `[` to .NET, which
///   closes the set at the next `]`, and `[a-z-[0]]` is a subtraction.
/// - A character that is not ASCII. .NET ignores case by the current
///   culture, so `İ` and `ſ` can stand for `i` and `s`.
pub(super) fn dotnet_only(pattern: &str) -> bool {
    if pattern.contains("(?") || !pattern.is_ascii() {
        return true;
    }
    let mut chars = pattern.chars().peekable();
    let mut in_set = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if in_set => return true,
            '\\' => match chars.next() {
                Some(escaped)
                    if escaped.is_alphanumeric()
                        && !matches!(escaped, 'd' | 'D' | 'w' | 'W' | 's' | 'S' | 'b' | 'B') =>
                {
                    return true;
                }
                _ => {}
            },
            // A `[` inside a set. `[:`, `[.` and `[=` are a literal `[` in
            // .NET, which closes the set at the next `]`. POSIX reads a class
            // or a collating element up to `:]`, `.]` or `=]`. And `-[` is a
            // subtraction (`[a-z-[0]]`).
            '[' if in_set => return true,
            '[' => {
                in_set = true;
                // A `]` first in the set, after a `^` or not, is a member.
                chars.next_if_eq(&'^');
                chars.next_if_eq(&']');
            }
            ']' => in_set = false,
            _ => {}
        }
    }
    false
}

/// Returns whether every match of a regular expression holds a spelled-out letter or digit.
///
/// The expression must spell out that letter or digit. One that does not
/// matches every process: `.`, `.*`, `^`, the empty one, `a*`, `(a|)`. What
/// cannot be taken as a regular expression counts as not needing one.
pub(super) fn needs_literal(pattern: &str) -> bool {
    parse(pattern, Slash::Plain).is_some_and(|re| needs(&re))
}

fn needs(re: &Re) -> bool {
    match re {
        Re::Char(c) => c.is_alphanumeric(),
        Re::Seq(items) => items.iter().any(needs),
        Re::Alt(branches) => branches.iter().all(needs),
        Re::Plus(inner) => needs(inner),
        Re::Any | Re::Set(_) | Re::Start | Re::End | Re::Star(_) | Re::Opt(_) => false,
    }
}

/// One instruction of the expression, run as a machine.
///
/// The machine follows every way the expression can match at once.
enum Inst<'a> {
    Char(char),
    Any,
    Set(&'a Set),
    Start,
    End,
    Split(usize, usize),
    Jump(usize),
    Match,
}

fn compile<'a>(re: &'a Re, program: &mut Vec<Inst<'a>>) {
    match re {
        Re::Char(c) => program.push(Inst::Char(*c)),
        Re::Any => program.push(Inst::Any),
        Re::Set(set) => program.push(Inst::Set(set)),
        Re::Start => program.push(Inst::Start),
        Re::End => program.push(Inst::End),
        Re::Seq(items) => {
            for item in items {
                compile(item, program);
            }
        }
        Re::Alt(branches) => {
            let mut jumps = Vec::new();
            for (at, branch) in branches.iter().enumerate() {
                if at + 1 == branches.len() {
                    compile(branch, program);
                    continue;
                }
                let split = program.len();
                program.push(Inst::Split(split + 1, 0));
                compile(branch, program);
                jumps.push(program.len());
                program.push(Inst::Jump(0));
                program[split] = Inst::Split(split + 1, program.len());
            }
            let end = program.len();
            for jump in jumps {
                program[jump] = Inst::Jump(end);
            }
        }
        Re::Star(inner) => {
            let split = program.len();
            program.push(Inst::Split(split + 1, 0));
            compile(inner, program);
            program.push(Inst::Jump(split));
            program[split] = Inst::Split(split + 1, program.len());
        }
        Re::Plus(inner) => {
            let start = program.len();
            compile(inner, program);
            program.push(Inst::Split(start, program.len() + 1));
        }
        Re::Opt(inner) => {
            let split = program.len();
            program.push(Inst::Split(split + 1, 0));
            compile(inner, program);
            program[split] = Inst::Split(split + 1, program.len());
        }
    }
}

/// How an expression is compared with a name.
#[derive(Clone, Copy)]
pub(super) struct Comparison {
    /// The expression must match all of the name, not a part of it.
    pub(super) exact: bool,
    /// A letter matches in either case.
    pub(super) ignore_case: bool,
}

/// The kind of expression read: how it treats a `/`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Syntax {
    /// A POSIX expression, where a `/` ends a folder.
    ///
    /// A command line's program starts where its folder ends.
    Posix,
    /// A .NET expression, such as PowerShell's `-match`.
    ///
    /// A process name is never a path there, so a `/` is a plain character.
    DotNet,
}

/// How far a match may reach.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MatchReach {
    /// The name is all that is searched.
    Name,
    /// The name is only the start of a command line.
    ///
    /// A match that began in it and can go on into a space and what follows
    /// counts.
    CommandLine,
}

/// Returns which of `tables` hold a name the regular expression can match.
///
/// It is searched for in the name, or must match all of it when `exact`. The
/// expression is read once for every table. An expression that cannot be read
/// counts as matching. A `/` in it ends a folder, as a command line's program
/// starts where its folder does. The exception is .NET's expression (`dotnet`):
/// a process name there is never a path, so a `/` is a plain character.
pub(super) fn matches_any<const N: usize>(
    pattern: &str,
    tables: [&[&str]; N],
    comparison: Comparison,
    syntax: Syntax,
) -> [bool; N] {
    let slash = if syntax == Syntax::Posix {
        Slash::EndsFolder
    } else {
        Slash::Plain
    };
    let Some(re) = parse(pattern, slash) else {
        return [true; N];
    };
    search(&re, tables, comparison, MatchReach::Name)
}

/// Returns which of `tables` hold a command line the regular expression can match.
///
/// The expression is searched for in a whole command line, as `pkill -f`
/// does. Each table lists programs, by their paths with the arguments they
/// usually start with. They are given arguments that are not known. So a
/// match that began in the path and can go on into a space and the arguments
/// counts. A `/` is a plain character here, since the program is not what
/// the expression is compared with. An expression that cannot be read counts
/// as matching.
pub(super) fn matches_command_line<const N: usize>(
    pattern: &str,
    tables: [&[&str]; N],
    comparison: Comparison,
) -> [bool; N] {
    let Some(re) = parse(pattern, Slash::Plain) else {
        return [true; N];
    };
    search(&re, tables, comparison, MatchReach::CommandLine)
}

/// Returns which of `tables` hold a name the expression can match.
///
/// Names are compared as `comparison` says, and reach as far as `reach` says
/// (see `run`). The expression is compiled once. The machine's sets are kept
/// from one name to the next.
fn search<const N: usize>(
    re: &Re,
    tables: [&[&str]; N],
    comparison: Comparison,
    reach: MatchReach,
) -> [bool; N] {
    let mut program = Vec::new();
    compile(re, &mut program);
    program.push(Inst::Match);
    let ignore_case = comparison.ignore_case;
    let open = reach == MatchReach::CommandLine;
    // A name without a character every match holds is not matched, so the
    // machine is not run over it; an open match may find it past the name.
    let wanted = if open { None } else { required(re) };
    let lacks = |name: &str| {
        wanted.is_some_and(|wanted| {
            !name
                .chars()
                .any(|c| c == wanted || (ignore_case && c.eq_ignore_ascii_case(&wanted)))
        })
    };
    let mut scratch = Scratch {
        seen: vec![0; program.len()],
        generation: 0,
        name: Vec::new(),
        entering: Vec::new(),
        threads: Vec::new(),
        stack: Vec::new(),
    };
    tables.map(|names| {
        names.iter().any(|name| {
            if lacks(name) {
                return false;
            }
            scratch.name.clear();
            scratch.name.extend(name.chars());
            run(&program, comparison, reach, &mut scratch)
        })
    })
}

/// Returns a character every match of the expression holds, if one is spelled out.
///
/// It must be spelled out on the way every match takes. It is the first such
/// of a sequence, the one of a run, or the one all branches of an alternation
/// share.
fn required(re: &Re) -> Option<char> {
    match re {
        Re::Char(c) => Some(*c),
        Re::Seq(items) => items.iter().find_map(required),
        Re::Plus(inner) => required(inner),
        Re::Alt(branches) => {
            let mut each = branches.iter().map(required);
            let first = each.next()??;
            each.all(|c| c == Some(first)).then_some(first)
        }
        Re::Any | Re::Set(_) | Re::Start | Re::End | Re::Star(_) | Re::Opt(_) => None,
    }
}

/// What a run of the machine works in, kept from one name to the next.
///
/// So a run allocates nothing once the first has grown it. It holds:
/// - the name's characters;
/// - the generation each instruction was last reached in;
/// - the positions entered before the next character;
/// - the positions it can be at;
/// - the positions still to follow.
struct Scratch {
    seen: Vec<u32>,
    generation: u32,
    name: Vec<char>,
    entering: Vec<usize>,
    threads: Vec<usize>,
    stack: Vec<usize>,
}

/// Runs the program over `scratch.name`.
///
/// It takes time proportional to the program's size times the name's length.
/// The positions it can be at after each character are kept as a set, never
/// followed one by one. With [`MatchReach::CommandLine`], the name is only the
/// start of what is searched. A match that began in it and can go on into a
/// space and what follows counts.
fn run(
    program: &[Inst<'_>],
    comparison: Comparison,
    reach: MatchReach,
    scratch: &mut Scratch,
) -> bool {
    let Comparison { exact, ignore_case } = comparison;
    let open = reach == MatchReach::CommandLine;
    scratch.entering.clear();
    scratch.stack.clear();
    let len = scratch.name.len();
    for at in 0..=len {
        let going = scratch.step(program, at, exact);
        let threads = &scratch.threads;
        // A match that began in the name and goes on past it: a command line
        // is the name, a space, and arguments that are not known.
        if open
            && at == len
            && threads[..going]
                .iter()
                .any(|&pc| takes(program, pc, ' ', ignore_case))
        {
            return true;
        }
        if (!exact || at == len) && threads.iter().any(|&pc| matches!(program[pc], Inst::Match)) {
            return true;
        }
        let Some(&c) = scratch.name.get(at) else {
            return false;
        };
        let Scratch {
            entering, threads, ..
        } = scratch;
        entering.clear();
        entering.extend(
            threads
                .iter()
                .filter(|&&pc| takes(program, pc, c, ignore_case))
                .map(|&pc| pc + 1),
        );
    }
    false
}

impl Scratch {
    /// Puts in `threads` the positions the program can be at, at character `at`.
    ///
    /// They are the positions before it reads the character there.
    ///
    /// They are what each position it entered at leads to. A search starts
    /// anywhere, and an exact match only at the start. Gives how many of
    /// `threads` come from the positions it entered at; the rest started here.
    fn step(&mut self, program: &[Inst<'_>], at: usize, exact: bool) -> usize {
        let Self {
            seen,
            generation,
            name,
            entering,
            threads,
            stack,
        } = self;
        let carried = entering.len();
        if at == 0 || !exact {
            entering.push(0);
        }
        *generation += 1;
        threads.clear();
        let mut going = 0;
        for (index, &start) in entering.iter().enumerate() {
            if index == carried {
                going = threads.len();
            }
            stack.push(start);
            while let Some(pc) = stack.pop() {
                if seen[pc] == *generation {
                    continue;
                }
                seen[pc] = *generation;
                match program[pc] {
                    Inst::Jump(to) => stack.push(to),
                    Inst::Split(first, second) => {
                        stack.push(second);
                        stack.push(first);
                    }
                    Inst::Start => {
                        if at == 0 {
                            stack.push(pc + 1);
                        }
                    }
                    Inst::End => {
                        if at == name.len() {
                            stack.push(pc + 1);
                        }
                    }
                    _ => threads.push(pc),
                }
            }
        }
        if carried == entering.len() {
            going = threads.len();
        }
        going
    }
}

/// Returns whether the instruction at `pc` reads the character `c`.
fn takes(program: &[Inst<'_>], pc: usize, c: char, ignore_case: bool) -> bool {
    match program[pc] {
        Inst::Char(wanted) => wanted == c || (ignore_case && wanted.eq_ignore_ascii_case(&c)),
        Inst::Any => true,
        Inst::Set(set) => set.matches(c, ignore_case),
        _ => false,
    }
}
