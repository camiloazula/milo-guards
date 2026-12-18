//! What a POSIX shell's trimming expansions make of a value the line gives `x`.
//!
//! The expansions are `${x%p}`, `${x%%p}`, `${x#p}`, `${x##p}`, `${x/p/w}`,
//! `${x//p/w}`, `${x/#p/w}` and `${x/%p/w}`. Each takes what the pattern
//! matches at the value's end or start off, or puts `w` in its place. A
//! value of the line spelled out through one of them
//! (`X=~/.ssh/id_rsa.pub; cat ${X%.pub}`) is the path it comes to, as `$X`
//! is.
//!
//! Only a pattern and a word written out plainly are read: `*`, `?`, a
//! bracket expression of characters and ranges, and any other character as
//! itself. What the operator makes is not known when they hold any of
//! these, or take more work than [`MOST_WORK`]:
//! - a quote, a backslash or an expansion;
//! - a parenthesis (an extended pattern);
//! - a character class (`[[:alpha:]]`).
//!
//! The caller then reads the use as dynamic.

/// The most steps matching one value against one pattern may take.
///
/// Past it, what the operator makes is not known. A path is short. A pattern
/// that is a literal, or one `*` and a literal, takes a few steps for each
/// place in it.
const MOST_WORK: usize = 1 << 14;

/// One `${name<op>pattern}` or `${name<op>pattern/word}`, as [`trimmed`]
/// reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Trimmed<'a> {
    /// The variable it names.
    pub(crate) name: &'a str,
    op: Op,
    pattern: &'a str,
    /// What is put in place of what the pattern matches, for `/`.
    with: &'a str,
}

/// What the operator does with what its pattern matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    /// Marks `%` and `%%`, which take the shortest, or longest, match off the
    /// end.
    Suffix { longest: bool },
    /// Marks `#` and `##`, which take the shortest, or longest, match off the
    /// start.
    Prefix { longest: bool },
    /// Marks `/`, `//`, `/#` and `/%`, which put the word in place of a match.
    ///
    /// The match is the longest one, the first one or each one. It is anywhere,
    /// or only at the start or the end.
    Replace { all: bool, anchor: Anchor },
}

/// Where a match of `/` must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Anchor {
    Anywhere,
    Start,
    End,
}

/// Returns what `text`, one `${…}` written whole, is when it trims a variable's value.
///
/// It trims when it names a variable and takes a pattern off its value or
/// puts a word in place of one. `None` for any other, and for:
/// - a length (`${#x}`);
/// - an indirection (`${!x}`);
/// - a special parameter or a positional one (`${1%x}`);
/// - an element of an array (`${a[0]%x}`).
pub(crate) fn trimmed(text: &str) -> Option<Trimmed<'_>> {
    let inner = text.strip_prefix("${")?.strip_suffix('}')?;
    let end = inner
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(inner.len());
    let (name, rest) = inner.split_at(end);
    if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        return None;
    }
    let (op, rest) = if let Some(rest) = rest.strip_prefix("%%") {
        (Op::Suffix { longest: true }, rest)
    } else if let Some(rest) = rest.strip_prefix('%') {
        (Op::Suffix { longest: false }, rest)
    } else if let Some(rest) = rest.strip_prefix("##") {
        (Op::Prefix { longest: true }, rest)
    } else if let Some(rest) = rest.strip_prefix('#') {
        (Op::Prefix { longest: false }, rest)
    } else {
        let rest = rest.strip_prefix('/')?;
        let (all, anchor, rest) = if let Some(rest) = rest.strip_prefix('/') {
            (true, Anchor::Anywhere, rest)
        } else if let Some(rest) = rest.strip_prefix('#') {
            (false, Anchor::Start, rest)
        } else if let Some(rest) = rest.strip_prefix('%') {
            (false, Anchor::End, rest)
        } else {
            (false, Anchor::Anywhere, rest)
        };
        let (pattern, with) = rest.split_once('/').unwrap_or((rest, ""));
        return Some(Trimmed {
            name,
            op: Op::Replace { all, anchor },
            pattern,
            with,
        });
    };
    Some(Trimmed {
        name,
        op,
        pattern: rest,
        with: "",
    })
}

/// The end of a value a pattern is matched at.
#[derive(Clone, Copy)]
enum End {
    /// Its start, from which `#` and `##` trim.
    Prefix,
    /// Its end, from which `%` and `%%` trim.
    Suffix,
}

impl Trimmed<'_> {
    /// Returns what the operator makes of `value`, the variable's value.
    ///
    /// It is `None` when that is not known (see the module's page).
    pub(crate) fn apply(&self, value: &str) -> Option<String> {
        let unread = |text: &str| text.contains(['\'', '"', '\\', '$', '`', '(', ')', '{', '}']);
        if unread(self.pattern) || unread(self.with) {
            return None;
        }
        let pattern = parse(self.pattern)?;
        let text: Vec<char> = value.chars().collect();
        let mut work = MOST_WORK;
        let mut found = |from: usize, to: usize| -> Option<bool> {
            matches(&pattern, text.get(from..to)?, &mut work)
        };
        let len = text.len();
        let with: Vec<char> = self.with.chars().collect();
        // The first place, in the order a match is looked for, where the
        // pattern matches from or to it; `Some(None)` for none.
        let mut first = |places: Vec<usize>, end: End| -> Option<Option<usize>> {
            for at in places {
                let (from, to) = match end {
                    End::Suffix => (at, len),
                    End::Prefix => (0, at),
                };
                if found(from, to)? {
                    return Some(Some(at));
                }
            }
            Some(None)
        };
        match self.op {
            Op::Suffix { longest } => {
                let mut places: Vec<usize> = (0..=len).collect();
                if !longest {
                    places.reverse();
                }
                Some(match first(places, End::Suffix)? {
                    Some(from) => text[..from].iter().collect(),
                    None => value.to_string(),
                })
            }
            Op::Prefix { longest } => {
                let mut places: Vec<usize> = (0..=len).collect();
                if longest {
                    places.reverse();
                }
                Some(match first(places, End::Prefix)? {
                    Some(to) => text[to..].iter().collect(),
                    None => value.to_string(),
                })
            }
            // An empty pattern matches nothing: the value is as it is.
            Op::Replace { .. } if self.pattern.is_empty() => Some(value.to_string()),
            Op::Replace { all, anchor } => replace_matches(&text, &with, all, anchor, &mut found),
        }
    }
}

/// One part of a pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PatternPart {
    Char(char),
    /// Matches one character, as `?` does.
    One,
    /// Matches any characters, as `*` does.
    Any,
    /// Matches a set of characters, as `[…]` does.
    Set {
        /// The ranges it holds, low and high.
        ranges: Vec<(char, char)>,
        /// Whether it is negated (`[!…]`, `[^…]`).
        negated: bool,
    },
}

/// Returns the parts of `pattern`.
///
/// It is `None` for a character class (`[[:alpha:]]`), an equivalence class or
/// a collating symbol, which are not read. A `[` that is not closed is the
/// character itself.
fn parse(pattern: &str) -> Option<Vec<PatternPart>> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut parts = Vec::with_capacity(chars.len());
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        at += 1;
        match c {
            '?' => parts.push(PatternPart::One),
            '*' => {
                if parts.last() != Some(&PatternPart::Any) {
                    parts.push(PatternPart::Any);
                }
            }
            '[' => match set(&chars, at) {
                TrimBracket::Closed(part, next) => {
                    parts.push(part);
                    at = next;
                }
                TrimBracket::Open => parts.push(PatternPart::Char('[')),
                TrimBracket::Unread => return None,
            },
            other => parts.push(PatternPart::Char(other)),
        }
    }
    Some(parts)
}

/// A bracket expression, as [`set`] reads it.
enum TrimBracket {
    /// Closed: the set, and where after it the pattern goes on.
    Closed(PatternPart, usize),
    /// Not closed: the `[` is the character itself.
    Open,
    /// It holds a class, an equivalence class or a collating symbol.
    Unread,
}

/// Returns the bracket expression whose `[` is just before `at`.
fn set(chars: &[char], mut at: usize) -> TrimBracket {
    let negated = matches!(chars.get(at), Some('!' | '^'));
    if negated {
        at += 1;
    }
    let mut ranges = Vec::new();
    let mut first = true;
    loop {
        let Some(&c) = chars.get(at) else {
            return TrimBracket::Open;
        };
        if c == ']' && !first {
            return TrimBracket::Closed(PatternPart::Set { ranges, negated }, at + 1);
        }
        if c == '[' && matches!(chars.get(at + 1), Some(':' | '.' | '=')) {
            return TrimBracket::Unread;
        }
        first = false;
        match (chars.get(at + 1), chars.get(at + 2)) {
            (Some('-'), Some(&high)) if high != ']' => {
                ranges.push((c, high));
                at += 3;
            }
            _ => {
                ranges.push((c, c));
                at += 1;
            }
        }
    }
}

/// Whether `pattern` matches all of `text`.
///
/// It takes back one `*` at a time, and each step is counted against `work`. It
/// is `None` past that.
fn matches(pattern: &[PatternPart], text: &[char], work: &mut usize) -> Option<bool> {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        *work = work.checked_sub(1)?;
        let one = match pattern.get(p) {
            Some(PatternPart::Char(c)) => Some(*c == text[t]),
            Some(PatternPart::One) => Some(true),
            Some(PatternPart::Set { ranges, negated }) => Some(
                ranges
                    .iter()
                    .any(|(low, high)| (*low..=*high).contains(&text[t]))
                    != *negated,
            ),
            Some(PatternPart::Any) => {
                star = Some((p, t));
                p += 1;
                continue;
            }
            None => None,
        };
        if one == Some(true) {
            p += 1;
            t += 1;
        } else if let Some((at, from)) = star {
            p = at + 1;
            t = from + 1;
            star = Some((at, from + 1));
        } else {
            return Some(false);
        }
    }
    Some(pattern[p..].iter().all(|part| *part == PatternPart::Any))
}

/// Returns the text `text` with what the pattern matches replaced by `with`.
///
/// It replaces the first match, or `all`, where `anchor` lets one start. The
/// `found` test tells whether the pattern matches between two places. It is
/// `None` past the work allowed.
fn replace_matches(
    text: &[char],
    with: &[char],
    all: bool,
    anchor: Anchor,
    found: &mut dyn FnMut(usize, usize) -> Option<bool>,
) -> Option<String> {
    let len = text.len();
    let mut out: Vec<char> = Vec::with_capacity(len);
    let mut from = 0;
    let mut replaced = false;
    while from <= len {
        let starts_here = anchor != Anchor::Start || from == 0;
        let mut longest = None;
        if starts_here && (all || !replaced) {
            let ends: Vec<usize> = match anchor {
                Anchor::End => vec![len],
                _ => (from..=len).rev().collect(),
            };
            for to in ends {
                // `//` goes past an empty match, as bash does.
                if all && to == from {
                    continue;
                }
                if found(from, to)? {
                    longest = Some(to);
                    break;
                }
            }
        }
        if longest.is_some() {
            out.extend(with);
            replaced = true;
        }
        if let Some(to) = longest.filter(|to| *to > from) {
            from = to;
        } else {
            out.extend(text.get(from));
            from += 1;
        }
        if replaced && !all {
            out.extend(text.get(from..).unwrap_or_default());
            break;
        }
    }
    Some(out.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::trimmed;

    fn apply(expansion: &str, value: &str) -> Option<String> {
        trimmed(expansion)?.apply(value)
    }

    #[test]
    fn each_operator_makes_what_bash_makes() {
        for (expansion, value, made) in [
            ("${x%.pub}", "/a/id_rsa.pub", "/a/id_rsa"),
            ("${x%.pub}", "/a/id_rsa", "/a/id_rsa"),
            ("${x%/*}", "/a/b/c", "/a/b"),
            ("${x%%/*}", "a/b/c", "a"),
            ("${x#*/}", "a/b/c", "b/c"),
            ("${x##*/}", "a/b/c", "c"),
            ("${x#a}", "abc", "bc"),
            ("${x%?}", "abc", "ab"),
            ("${x%[bc]}", "abc", "ab"),
            ("${x%[!c]}", "abc", "abc"),
            ("${x%[a-c]}", "abc", "ab"),
            ("${x/a/b}", "aXa", "bXa"),
            ("${x//a/b}", "aXa", "bXb"),
            ("${x//a}", "aXa", "X"),
            ("${x/#a/b}", "aXa", "bXa"),
            ("${x/#X/b}", "aXa", "aXa"),
            ("${x/%a/b}", "aXa", "aXb"),
            ("${x/X*/}", "aXa", "a"),
            ("${x/*/z}", "abc", "z"),
            ("${x//*/z}", "abc", "z"),
            ("${x/}", "abc", "abc"),
            ("${x/[/z}", "a[b", "azb"),
            ("${x/.pub}", "k.pub", "k"),
        ] {
            assert_eq!(
                apply(expansion, value).as_deref(),
                Some(made),
                "{expansion} of {value}"
            );
        }
    }

    #[test]
    fn a_pattern_it_does_not_read_is_not_known() {
        for expansion in [
            "${x%\".pub\"}",
            "${x%\\.pub}",
            "${x%$y}",
            "${x%@(a|b)}",
            "${x%[[:alpha:]]}",
            "${x/a/$y}",
        ] {
            assert_eq!(apply(expansion, "abc"), None, "{expansion}");
        }
    }

    #[test]
    fn only_a_named_variable_is_read() {
        for text in [
            "${#x}",
            "${!x%a}",
            "${1%a}",
            "${a[0]%a}",
            "${x:-a}",
            "${x}",
            "$x",
        ] {
            assert!(trimmed(text).is_none(), "{text}");
        }
    }

    #[test]
    fn matching_stops_past_its_work() {
        let value = "a".repeat(4096);
        assert_eq!(apply("${x//*b/c}", &value), None);
        assert_eq!(apply("${x%b}", &value).as_deref(), Some(value.as_str()));
    }
}
