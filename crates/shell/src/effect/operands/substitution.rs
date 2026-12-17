//! Expanding the variables a unit's text names into the values the line
//! gave them.

use crate::unit::{Arg, Binding, Unit};
use crate::variable_values::Splits;
use crate::Shell;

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

/// The expansions in `source`, outside single quotes and not escaped.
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
                    quoted: double,
                    written: None,
                };
                match chars.get(at).copied() {
                    Some('{') => {
                        let name = word(at + 1);
                        let length = name.chars().count();
                        if !name.is_empty() && chars.get(at + 1 + length) == Some(&'}') {
                            at += length + 2;
                            found.push(Expansion {
                                written: Some(format!("${{{name}}}")),
                                name: Some(name),
                                quoted: double,
                            });
                        } else if let Some(end) = defaulted_end(&chars, at - 1, double) {
                            // `${x:-word}` is named as it is written, to
                            // read as the values the line gives its word.
                            let written: String =
                                chars.get(at - 1..end).unwrap_or_default().iter().collect();
                            at = end;
                            found.push(Expansion {
                                name: Some(written.clone()),
                                written: Some(written),
                                quoted: double,
                            });
                        } else {
                            found.push(other);
                        }
                    }
                    Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                        let name = word(at);
                        at += name.chars().count();
                        found.push(Expansion {
                            written: Some(format!("${name}")),
                            name: Some(name),
                            quoted: double,
                        });
                    }
                    Some('(' | '\'' | '"') => found.push(other),
                    Some(c) if c.is_ascii_digit() || "@*#?$!-".contains(c) => {
                        at += 1;
                        found.push(other);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    found
}

/// Where the `${name<op>word}` whose `$` is at `start` in `chars` ends.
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
    at += 1;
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

/// `part`, a piece of `text`, as the word was written.
///
/// The `text` is the text a word is read from. Each expansion in it stands as
/// the placeholder [`crate::posix::OPAQUE`]. Each placeholder in `part`
/// becomes the expansion of `source` it stands for. The answer is the whole
/// `source` when they cannot be told apart, as in a word a value of the line
/// was put into.
pub(crate) fn as_written(part: &str, text: &str, source: &str) -> String {
    let opaque = crate::posix::OPAQUE;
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

// A `for` loop over words written out.

/// The units that a loop's body held, for each of the `bindings` around it.
///
/// Every combination of the words is put in place of the variables. Each
/// combination gives a copy of the unit, as if the body were written out.
/// The answer is `None` when nothing the unit has refers to a variable. It
/// is `None` too when there are too many combinations to read.
pub(crate) fn substituted(unit: &Unit, enclosing: &[&Binding]) -> Option<Vec<Unit>> {
    /// The most combinations of words read for one unit.
    const LIMIT: usize = 64;
    if enclosing.is_empty() || enclosing.len() > 3 {
        return None;
    }
    let combinations = enclosing
        .iter()
        .try_fold(1_usize, |count, binding| {
            count.checked_mul(binding.words.len())
        })
        .filter(|count| *count <= LIMIT)?;
    // The values of `IFS` each combination is read split at: the default, then
    // each the line sets, one after the other.
    let sets = ifs_values(enclosing);
    let mut set = 0;
    // The words of each copy, to leave out one that a value of `IFS` splits
    // as an earlier did.
    let mut made: Vec<Vec<Arg>> = Vec::new();
    let mut copies = Vec::with_capacity(combinations);
    let mut chosen = vec![0_usize; enclosing.len()];
    loop {
        let ifs = sets.get(set).copied().flatten();
        let pairs = chosen_pairs(enclosing, &chosen);
        let args = substituted_args(unit, &pairs, ifs)?;
        // A value with blanks, expanded unquoted, is more words: the words
        // of the unit are no longer in step with its arguments.
        let split = args.len() != unit.args.len();
        let again = sets.len() > 1 && made.contains(&args);
        if sets.len() > 1 && !again {
            made.push(args.clone());
        }
        if !again {
            copies.push(Unit {
                args,
                arg_marks: if split {
                    unit.arg_marks.with_lookalikes(Vec::new())
                } else {
                    unit.arg_marks.clone()
                },
                words: if split {
                    crate::located::Worded::default()
                } else {
                    unit.words.clone()
                },
                ..unit.clone()
            });
        }
        // The next combination, as an odometer, then the next value of `IFS`.
        let mut place = 0;
        loop {
            let Some(digit) = chosen.get_mut(place) else {
                set += 1;
                if set < sets.len() {
                    break;
                }
                return Some(copies);
            };
            *digit += 1;
            if enclosing
                .get(place)
                .is_some_and(|binding| *digit < binding.words.len())
            {
                break;
            }
            *digit = 0;
            place += 1;
        }
    }
}

/// The values of `IFS` each combination is read split at: the default, then
/// each the line sets, one after the other.
fn ifs_values<'a>(enclosing: &[&'a Binding]) -> Vec<Option<&'a str>> {
    let mut sets: Vec<Option<&str>> = vec![None];
    for text in enclosing.iter().flat_map(|binding| &binding.ifs.texts) {
        if !sets.contains(&Some(text.as_str())) {
            sets.push(Some(text.as_str()));
        }
    }
    sets
}

/// Each loop's variable, with the word `chosen` picks for it.
fn chosen_pairs<'a>(enclosing: &[&'a Binding], chosen: &[usize]) -> Vec<(&'a str, &'a str)> {
    enclosing
        .iter()
        .zip(chosen)
        .filter_map(|(binding, &word)| {
            Some((binding.variable.as_str(), binding.words.get(word)?.as_str()))
        })
        .collect()
}

/// The arguments of `unit` with each variable of `pairs` put in, split at
/// `ifs`; `None` when no argument refers to one.
fn substituted_args(unit: &Unit, pairs: &[(&str, &str)], ifs: Option<&str>) -> Option<Vec<Arg>> {
    let mut changed = false;
    let posix = unit.shell == Shell::Posix;
    let args: Vec<Arg> = unit
        .args
        .iter()
        .flat_map(|arg| {
            substitute(arg, pairs, posix, ifs).map_or_else(
                || vec![arg.clone()],
                |words| {
                    changed = true;
                    words
                },
            )
        })
        .collect();
    if !changed {
        return None;
    }
    Some(args)
}

/// The most words `arg` comes to when the variables in `group` are replaced.
///
/// Each place gets one of the variable's values. The count is the word
/// itself when it is read as written. For each expansion outside quotes, it
/// adds the words its longest value splits into.
pub(crate) fn most_words(arg: &Arg, group: &[Binding], posix: bool) -> usize {
    let source: &str = match arg {
        Arg::Unknown(source) => source,
        Arg::Template { source, .. } => source,
        Arg::Known(_) | Arg::Input | Arg::Null => return 1,
    };
    let mut words = 1_usize;
    for expansion in expansions(source) {
        let Some(binding) = expansion
            .name
            .as_deref()
            .and_then(|name| group.iter().find(|binding| binding.variable == name))
        else {
            continue;
        };
        if posix && !expansion.quoted {
            let longest = binding
                .words
                .iter()
                .map(|value| binding.ifs.most_fields(value))
                .max()
                .unwrap_or(1);
            words = words.saturating_add(longest.saturating_sub(1));
        }
    }
    words
}

/// The bytes that reading `arg` once for each of `readings` copies comes to.
///
/// The variables in `group` are replaced by their values. The count is the
/// text of the word in each copy, and a value in each copy that expands it.
/// The values of a variable are read in turn, so each is in a share of the
/// copies.
pub(crate) fn most_bytes(arg: &Arg, group: &[Binding], readings: usize) -> usize {
    let source: &str = match arg {
        Arg::Known(text) => text,
        Arg::Unknown(source) => source,
        Arg::Template { source, .. } => source,
        Arg::Input | Arg::Null => return 0,
    };
    let mut bytes = source.len().saturating_mul(readings);
    for expansion in expansions(source) {
        let Some(binding) = expansion
            .name
            .as_deref()
            .and_then(|name| group.iter().find(|binding| binding.variable == name))
        else {
            continue;
        };
        let values: usize = binding.words.iter().map(String::len).sum();
        let share = readings / binding.words.len().max(1);
        bytes = bytes.saturating_add(values.saturating_mul(share));
    }
    bytes
}

/// `arg` with the loop variables in `pairs` replaced by their words.
///
/// The rest is its text. It is `None` when it holds none of them, or an
/// expansion that is no variable. An expansion of another variable stays
/// one, only known when it runs. So the word is a template (`-T$Y/…` once
/// `$X` is `-T`). In a POSIX shell (`posix`), a word with blanks in it,
/// expanded outside quotes, is split at them. It becomes the words the shell
/// makes of it, so the word is more than one, or none. A word is split at
/// the characters of `ifs`. For `None` that is a space, a tab and a newline.
pub(super) fn substitute(
    arg: &Arg,
    pairs: &[(&str, &str)],
    posix: bool,
    ifs: Option<&str>,
) -> Option<Vec<Arg>> {
    let splits = |c: char| Splits::splits_at(ifs, c);
    let word = |name: &str| {
        pairs
            .iter()
            .find(|(variable, _)| *variable == name)
            .map(|(_, word)| *word)
    };
    match arg {
        Arg::Unknown(source) => {
            let found = expansions(source);
            let [only] = found.as_slice() else {
                return None;
            };
            let name = only.name.as_deref()?;
            let alone = only.written.as_deref() == Some(source.as_str());
            let word = word(name).filter(|_| alone)?;
            Some(if posix && word.contains(splits) {
                word.split(splits)
                    .filter(|part| !part.is_empty())
                    .map(|part| Arg::Known(part.to_string()))
                    .collect()
            } else {
                vec![Arg::Known(word.to_string())]
            })
        }
        Arg::Template { text, source, runs } => {
            let found = expansions(source);
            let pieces: Vec<&str> = text.split(crate::posix::OPAQUE).collect();
            if found.is_empty() || pieces.len() != found.len() + 1 {
                return None;
            }
            // The words the text makes, the first of them the one being
            // written. An expansion of a variable that is not one of `pairs`
            // stays one, only known when it runs.
            let mut made: Vec<String> = vec![String::new()];
            let mut split = false;
            let mut put = false;
            for (piece, expansion) in pieces.iter().zip(&found) {
                made.last_mut()?.push_str(piece);
                let Some(value) = word(expansion.name.as_deref()?) else {
                    made.last_mut()?.push_str(crate::posix::OPAQUE);
                    continue;
                };
                put = true;
                if posix && !expansion.quoted && value.contains(splits) {
                    split = true;
                    for (at, part) in value.split(splits).enumerate() {
                        if at > 0 {
                            made.push(String::new());
                        }
                        made.last_mut()?.push_str(part);
                    }
                } else {
                    made.last_mut()?.push_str(value);
                }
            }
            if !put {
                return None;
            }
            made.last_mut()?.push_str(pieces.last()?);
            if split {
                made.retain(|word| !word.is_empty());
            }
            // A word that still holds an expansion is a template, the word as
            // it was written its source.
            Some(
                made.into_iter()
                    .map(|text| {
                        if text.contains(crate::posix::OPAQUE) {
                            Arg::Template {
                                text,
                                source: source.clone(),
                                runs: *runs,
                            }
                        } else {
                            Arg::Known(text)
                        }
                    })
                    .collect(),
            )
        }
        Arg::Known(_) | Arg::Input | Arg::Null => None,
    }
}
