//! A pattern part read into tokens: literals, wildcards and classes.

use super::Case;
use crate::Flavour;

/// One step of a pattern part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Token {
    Star,
    Any,
    /// cmd's `>`: any one character, or nothing.
    DosAny,
    /// cmd's `"`: a dot, or nothing.
    DosDot,
    Literal(char),
    Class {
        negated: bool,
        /// Inclusive ranges; a single character is a range of one.
        ranges: Vec<(char, char)>,
        /// POSIX classes written as `[:alpha:]` inside the brackets.
        named: Vec<Named>,
    },
}

/// A POSIX character class, `[:alpha:]` inside a bracket expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Named {
    Alpha,
    Digit,
    Alnum,
    Upper,
    Lower,
    Punct,
    Space,
    Blank,
    Cntrl,
    Print,
    Graph,
    Xdigit,
}

impl Named {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "alpha" => Self::Alpha,
            "digit" => Self::Digit,
            "alnum" => Self::Alnum,
            "upper" => Self::Upper,
            "lower" => Self::Lower,
            "punct" => Self::Punct,
            "space" => Self::Space,
            "blank" => Self::Blank,
            "cntrl" => Self::Cntrl,
            "print" => Self::Print,
            "graph" => Self::Graph,
            "xdigit" => Self::Xdigit,
            _ => return None,
        })
    }

    /// Whether `c` is in the class.
    ///
    /// A character outside ASCII is read by what Unicode says. A locale may
    /// read it more widely. Names in a protected folder are ASCII, so that is
    /// the side that matters.
    pub(super) fn holds(self, c: char) -> bool {
        match self {
            Self::Alpha => c.is_alphabetic(),
            Self::Digit => c.is_ascii_digit(),
            Self::Alnum => c.is_alphanumeric(),
            Self::Upper => c.is_uppercase(),
            Self::Lower => c.is_lowercase(),
            Self::Punct => {
                if c.is_ascii() {
                    c.is_ascii_punctuation()
                } else {
                    !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control()
                }
            }
            Self::Space => c.is_whitespace(),
            Self::Blank => matches!(c, ' ' | '\t'),
            Self::Cntrl => c.is_control(),
            Self::Print => !c.is_control(),
            Self::Graph => !c.is_control() && !c.is_whitespace(),
            Self::Xdigit => c.is_ascii_hexdigit(),
        }
    }
}

/// Returns `c` in the two cases a Windows name compares by.
///
/// The two are its first lower and upper case character. An ASCII character's
/// are its ASCII ones. They are found without the tables of every character,
/// which a pattern matched against many names asks for at each character.
pub(super) fn cases(c: char) -> (char, char) {
    if c.is_ascii() {
        return (c.to_ascii_lowercase(), c.to_ascii_uppercase());
    }
    (
        c.to_lowercase().next().unwrap_or(c),
        c.to_uppercase().next().unwrap_or(c),
    )
}

impl Token {
    /// Whether the token (not a `*`) takes the one character `c`.
    pub(super) fn takes(&self, c: char, case: Case) -> bool {
        let fold = case.is_folded();
        // The cases of `c`, worked out once and not for each member.
        let (lower, upper) = cases(c);
        let same = |a: char| {
            a == c
                || (fold && {
                    let (a_lower, a_upper) = cases(a);
                    a_lower == lower || a_upper == upper
                })
        };
        match self {
            Self::Star => false,
            Self::Any | Self::DosAny => true,
            Self::DosDot => c == '.',
            Self::Literal(literal) => same(*literal),
            Self::Class {
                negated,
                ranges,
                named,
            } => {
                let within = |c: char, low: char, high: char| low <= c && c <= high;
                let inside = ranges.iter().any(|&(low, high)| {
                    within(c, low, high)
                        || (fold
                            && (within(lower, low, high)
                                || within(upper, low, high)
                                // A lone member compares like a literal.
                                || (low == high && same(low))))
                }) || named.iter().any(|class| class.holds(c));
                inside != *negated
            }
        }
    }
}

/// How a POSIX bracket is read.
///
/// A pattern on POSIX may be read by bash or by zsh, which differ only there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Brackets {
    /// As bash reads it: `[=a=]` and `[.a.]` are elements.
    Bash,
    /// As zsh reads it: `[.` and `[=` are plain members.
    Zsh,
}

impl Brackets {
    /// Both readings, bash's first.
    pub(super) const BOTH: [Self; 2] = [Self::Bash, Self::Zsh];
}

/// Whether cmd's own wildcards `<`, `>` and `"` are read as wildcards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DosWildcards {
    /// They are, as the file system's own matching reads them.
    Read,
    /// They are plain characters, as PowerShell's own matching reads them.
    Plain,
}

/// Returns the tokens of `pattern`, with a POSIX bracket read as `brackets`
/// says.
pub(super) fn tokens(pattern: &str, flavour: Flavour, brackets: Brackets) -> Vec<Token> {
    tokens_in(pattern, flavour, brackets, DosWildcards::Plain)
}

/// Returns the tokens of `pattern`, read as [`tokens`] does.
///
/// With [`DosWildcards::Read`], it also reads cmd's own wildcards, which the
/// file system's matching reads and PowerShell's own does not:
///
/// - `<` is a `*` that stops at the last dot, taken here as a `*`;
/// - `>` is a `?` that can match nothing;
/// - `"` is a `.` that can match nothing.
pub(super) fn tokens_in(
    pattern: &str,
    flavour: Flavour,
    brackets: Brackets,
    dos_wildcards: DosWildcards,
) -> Vec<Token> {
    let windows = flavour == Flavour::Windows;
    let dos = dos_wildcards == DosWildcards::Read;
    let chars: Vec<char> = pattern.chars().collect();
    // A `[` after the last `]` has nothing to close it: it is a plain `[`.
    // Finding that once keeps a long run of `[` linear.
    let last_close = chars.iter().rposition(|c| *c == ']');
    // A bracket whose only `]`s sit inside `[:a:]`-style elements has a last
    // close and still no end. The places a failed scan stepped on are marked
    // here, so the next `[` stops at the first one. From there it can only
    // fail the same way, and no place is stepped on twice.
    let mut dead = vec![false; chars.len()];
    let mut out = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        at += 1;
        match c {
            '`' if windows && at < chars.len() => {
                out.push(Token::Literal(chars[at]));
                at += 1;
            }
            _ if c == '*' || (dos && c == '<') => {
                // `**` is `*`.
                if out.last() != Some(&Token::Star) {
                    out.push(Token::Star);
                }
            }
            '?' => out.push(Token::Any),
            '>' if dos => out.push(Token::DosAny),
            '"' if dos => out.push(Token::DosDot),
            '[' if last_close.is_some_and(|close| at <= close) => {
                match class(&chars[at..], windows, brackets, &mut dead[at..]) {
                    Some((token, used)) => {
                        out.push(token);
                        at += used;
                    }
                    None => out.push(Token::Literal('[')),
                }
            }
            _ => out.push(Token::Literal(c)),
        }
    }
    out
}

/// Returns the class that starts just after a `[`, and how many characters it
/// takes.
///
/// It takes up to its `]`. It is `None` when no `]` closes it. On Windows `!`
/// and `^` first in it are members, and a backtick makes the next character a
/// member.
///
/// On POSIX `[:alpha:]` inside the brackets is a class of its own. The forms
/// `[=a=]` and `[.a.]` are an equivalence class and a collating symbol. The
/// first is read. The others are not read exactly, and neither is an unknown
/// class name or a range that starts or ends on one. Then the bracket takes
/// any character. zsh has no `[=a=]` or `[.a.]`. Read as zsh reads them
/// ([`Brackets::Zsh`]) they are not elements: `[` and `.` or `=` are plain
/// members, and the first `]` closes the bracket.
///
/// `dead` is as long as `chars`. A place past the first that a scan stepped
/// on is marked in it. What follows such a place does not depend on where
/// the scan began. So a scan that comes to a marked place is one that
/// failed, and fails at once. A scan that closes leaves marks only before the next
/// bracket starts. This keeps a run of brackets that never close linear.
pub(super) fn class(
    chars: &[char],
    windows: bool,
    brackets: Brackets,
    dead: &mut [bool],
) -> Option<(Token, usize)> {
    let negated = !windows && matches!(chars.first(), Some('!' | '^'));
    let mut at = usize::from(negated);
    let mut members = Members::default();
    let mut first = true;
    loop {
        let here = at;
        // The first step reads a `]` as a member, so it is not the same step
        // for a scan that began elsewhere: only the later ones are marked.
        if !first {
            if *dead.get(here)? {
                return None;
            }
            dead[here] = true;
        }
        let mut low = *chars.get(at)?;
        at += 1;
        if low == ']' && !first {
            return Some((members.token(negated), at));
        }
        if windows && low == '`' {
            low = *chars.get(at)?;
            at += 1;
        }
        first = false;
        if !windows {
            if let Some(end) = members.element(chars, here, brackets) {
                at = end;
                continue;
            }
        }
        if chars.get(at) == Some(&'-') && chars.get(at + 1).is_some_and(|next| *next != ']') {
            // A range that ends on one is not read either.
            if !windows {
                if let Some(element) = element(chars, at + 1, brackets) {
                    members.any = true;
                    at = element.end;
                    continue;
                }
            }
            members.ranges.push((low, chars[at + 1]));
            at += 2;
        } else {
            members.ranges.push((low, low));
        }
    }
}

/// What a bracket holds, as [`class`] reads it.
#[derive(Default)]
struct Members {
    /// Inclusive ranges; a single character is a range of one.
    ranges: Vec<(char, char)>,
    /// POSIX classes written as `[:alpha:]`.
    named: Vec<Named>,
    /// Whether it holds something not read exactly, so it takes any
    /// character.
    any: bool,
}

impl Members {
    /// Reads the POSIX element that starts at `here`, if one does.
    ///
    /// It gives the place after it.
    fn element(&mut self, chars: &[char], here: usize, brackets: Brackets) -> Option<usize> {
        let BracketElement { kind, inner, end } = element(chars, here, brackets)?;
        let name: String = inner.iter().collect();
        match (kind, Named::from_name(&name)) {
            (':', Some(class)) => self.named.push(class),
            _ => self.any = true,
        }
        // A range that starts on it is not read.
        if chars.get(end) == Some(&'-') && chars.get(end + 1).is_some_and(|c| *c != ']') {
            self.any = true;
        }
        Some(end)
    }

    /// Returns the token of the bracket, once it closes.
    fn token(self, negated: bool) -> Token {
        if self.any {
            Token::Any
        } else {
            Token::Class {
                negated,
                ranges: self.ranges,
                named: self.named,
            }
        }
    }
}

/// A POSIX element inside a bracket: `[:alpha:]`, `[=a=]` or `[.a.]`.
pub(super) struct BracketElement<'c> {
    /// The kind: `:`, `=` or `.`.
    pub(super) kind: char,
    /// What it holds, between the two kind marks.
    pub(super) inner: &'c [char],
    /// Where it ends: just after its `]`.
    pub(super) end: usize,
}

/// Returns the POSIX bracket element that starts at `at`, if one does.
///
/// What it holds has no bracket in it, so `[:[:]` is no element and its `]`
/// stays the class's own. Read as zsh reads it, only `[:a:]` is one.
pub(super) fn element(chars: &[char], at: usize, brackets: Brackets) -> Option<BracketElement<'_>> {
    if chars.get(at) != Some(&'[') {
        return None;
    }
    let kind = *chars
        .get(at + 1)
        .filter(|c| **c == ':' || (brackets == Brackets::Bash && matches!(c, '=' | '.')))?;
    let start = at + 2;
    // A name is short; looking only that far keeps a long run of `[:` linear.
    let limit = (start + 16).min(chars.len().saturating_sub(1));
    let close = (start..limit).find(|&j| chars[j] == kind && chars[j + 1] == ']')?;
    let inner = &chars[start..close];
    (!inner.iter().any(|c| matches!(c, '[' | ']'))).then_some(BracketElement {
        kind,
        inner,
        end: close + 2,
    })
}
