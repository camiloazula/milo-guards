//! The expansions in a word as written: `$name`, `${name}`, `${x:-y}`, a
//! command substitution, a backtick.
//!
//! The walk reads them to find the variables a word names. The rules read
//! them to show a word as it was written.

/// An expansion in the spelling of an argument.
pub(crate) struct Expansion {
    /// The variable, for `$name` and `${name}`; `None` for anything else
    /// (`$(…)`, `${x:-y}`, a backtick, `$1`).
    pub(crate) name: Option<String>,
    /// Whether it stands inside double quotes.
    pub(crate) quoted: bool,
    /// How it is written, for `$name` and `${name}`.
    pub(crate) written: Option<String>,
}

/// Returns the expansions in `source`, outside single quotes and not escaped.
pub(crate) fn expansions(source: &str) -> Vec<Expansion> {
    let chars: Vec<char> = source.chars().collect();
    let (mut single, mut double) = (false, false);
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        at += 1;
        if single {
            single = c != '\'';
            continue;
        }
        match c {
            '\\' => at += 1,
            '\'' if !double => single = true,
            '"' => double = !double,
            '`' => found.push(Expansion {
                name: None,
                quoted: double,
                written: None,
            }),
            '$' => {
                let (expansion, end) = dollar(&chars, at, double);
                found.extend(expansion);
                at = end;
            }
            _ => {}
        }
    }
    found
}

/// Returns the expansion whose `$` is just before `at` in `chars`.
///
/// `quoted` says it stands inside double quotes. It also gives where reading
/// goes on after it.
fn dollar(chars: &[char], at: usize, quoted: bool) -> (Option<Expansion>, usize) {
    let word = |from: usize| -> String {
        chars
            .get(from..)
            .unwrap_or_default()
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
            .collect()
    };
    let other = Expansion {
        name: None,
        quoted,
        written: None,
    };
    match chars.get(at).copied() {
        Some('{') => {
            let name = word(at + 1);
            let length = name.chars().count();
            if !name.is_empty() && chars.get(at + 1 + length) == Some(&'}') {
                let named = Expansion {
                    written: Some(format!("${{{name}}}")),
                    name: Some(name),
                    quoted,
                };
                (Some(named), at + length + 2)
            } else if let Some(end) = defaulted_end(chars, at - 1, quoted) {
                // `${x:-word}` is named as it is written, to read as the
                // values the line gives its word.
                let written: String = chars.get(at - 1..end).unwrap_or_default().iter().collect();
                let named = Expansion {
                    name: Some(written.clone()),
                    written: Some(written),
                    quoted,
                };
                (Some(named), end)
            } else {
                (Some(other), at)
            }
        }
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {
            let name = word(at);
            let end = at + name.chars().count();
            let named = Expansion {
                written: Some(format!("${name}")),
                name: Some(name),
                quoted,
            };
            (Some(named), end)
        }
        Some('(' | '\'' | '"') => (Some(other), at),
        Some(c) if c.is_ascii_digit() || "@*#?$!-".contains(c) => (Some(other), at + 1),
        _ => (None, at),
    }
}

/// Returns where the `${name<op>word}` whose `$` is at `start` in `chars` ends.
///
/// The end is after its `}`. It is found for these operators:
///
/// - the six that give the word as a value (`:-`, `-`, `:=`, `=`, `:+`,
///   `+`);
/// - the two that give the variable's own (`:?`, `?`);
/// - those that take a pattern off it or put a word in place of one (`%`,
///   `#`, `/`, doubled or not, read by [`crate::words::parameter_trimming`]).
///
/// The answer is `None` for any other `${…}`. It is `None` too for a word
/// the guard does not take apart by its text. That is a word with a command
/// substitution or a backtick in it. It is also a word with a quote inside
/// double quotes, where what a quote means depends on how the shell reads
/// the word.
pub(super) fn defaulted_end(chars: &[char], start: usize, double: bool) -> Option<usize> {
    word_end(chars, operator_end(chars, start)?, double)
}

/// Returns where the word of a `${name<op>word}` starts.
///
/// The `$` is at `start` in `chars`. The word starts after its operator, one
/// that [`defaulted_end`] reads.
fn operator_end(chars: &[char], start: usize) -> Option<usize> {
    let mut at = start + 2;
    if !chars
        .get(at)
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_')
    {
        return None;
    }
    while chars
        .get(at)
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
    {
        at += 1;
    }
    let colon = chars.get(at) == Some(&':');
    if colon {
        at += 1;
    }
    if !chars.get(at).is_some_and(|c| {
        matches!(c, '-' | '=' | '+' | '?') || !colon && matches!(c, '%' | '#' | '/')
    }) {
        return None;
    }
    Some(at + 1)
}

/// Returns where a `${…}`'s word that starts at `at` in `chars` ends.
///
/// It ends after the `}` that closes it (see [`defaulted_end`]).
fn word_end(chars: &[char], at: usize, double: bool) -> Option<usize> {
    let mut at = at;
    let mut depth = 1_usize;
    while let Some(&c) = chars.get(at) {
        at += 1;
        match c {
            '\\' => at += 1,
            '`' => return None,
            '\'' | '"' if double => return None,
            '\'' => {
                while chars.get(at) != Some(&'\'') {
                    chars.get(at)?;
                    at += 1;
                }
                at += 1;
            }
            '"' => {
                loop {
                    match chars.get(at)? {
                        '"' => break,
                        '\\' => at += 1,
                        '`' => return None,
                        '$' if chars.get(at + 1) == Some(&'(') => return None,
                        _ => {}
                    }
                    at += 1;
                }
                at += 1;
            }
            '$' if chars.get(at) == Some(&'(') => return None,
            '$' if chars.get(at) == Some(&'{') => {
                depth += 1;
                at += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

/// Returns `part`, a piece of `text`, as the word was written.
///
/// The `text` is the text a word is read from. Each expansion in it stands as
/// the placeholder [`crate::arg::OPAQUE`]. Each placeholder in `part`
/// becomes the expansion of `source` it stands for. The answer is the whole
/// `source` when they cannot be told apart, as in a word a value of the line
/// was put into.
pub(crate) fn as_written(part: &str, text: &str, source: &str) -> String {
    let opaque = crate::arg::OPAQUE;
    if !part.contains(opaque) {
        return part.to_string();
    }
    let found = expansions(source);
    let written = (found.len() == text.matches(opaque).count())
        .then(|| {
            let before = text.get(..text.find(part)?)?.matches(opaque).count();
            let own = found.get(before..before + part.matches(opaque).count())?;
            let mut out = String::new();
            let mut pieces = part.split(opaque);
            out.push_str(pieces.next()?);
            for (expansion, piece) in own.iter().zip(pieces) {
                out.push_str(expansion.written.as_deref()?);
                out.push_str(piece);
            }
            Some(out)
        })
        .flatten();
    written.unwrap_or_else(|| source.to_string())
}
