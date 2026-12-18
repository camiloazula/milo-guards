//! Expanding the variables a unit's text names into the values the line
//! gave them.

use crate::unit::{Arg, Binding, Unit};
use crate::variable_values::Splits;
use crate::words::expansions::{expansions, Expansion};
use crate::Shell;

// A `for` loop over words written out.

/// Returns the units that a loop's body held, for each of the `bindings` around it.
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
        let words = chosen_words(enclosing, &chosen);
        let args = substituted_args(unit, &words, ifs)?;
        let again = sets.len() > 1 && made.contains(&args);
        if sets.len() > 1 && !again {
            made.push(args.clone());
        }
        if !again {
            copies.push(copy_with(unit, args));
        }
        // The next combination, as an odometer, then the next value of `IFS`.
        if !next_combination(&mut chosen, enclosing) {
            set += 1;
            if set >= sets.len() {
                return Some(copies);
            }
        }
    }
}

/// Returns a copy of `unit` with the arguments `args`.
///
/// A value with blanks, expanded unquoted, is more words: the words of the
/// unit are then no longer in step with its arguments.
fn copy_with(unit: &Unit, args: Vec<Arg>) -> Unit {
    let split = args.len() != unit.args.len();
    Unit {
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
    }
}

/// Steps `chosen` on to the next combination of the words of `enclosing`.
///
/// It steps as an odometer does. It returns `false` when it has gone round to
/// the first again.
fn next_combination(chosen: &mut [usize], enclosing: &[&Binding]) -> bool {
    for (place, digit) in chosen.iter_mut().enumerate() {
        *digit += 1;
        if enclosing
            .get(place)
            .is_some_and(|binding| *digit < binding.words.len())
        {
            return true;
        }
        *digit = 0;
    }
    false
}

/// Returns the values of `IFS` each combination is read split at.
///
/// They are the default, then each the line sets, one after the other.
fn ifs_values<'a>(enclosing: &[&'a Binding]) -> Vec<Option<&'a str>> {
    let mut sets: Vec<Option<&str>> = vec![None];
    for text in enclosing.iter().flat_map(|binding| &binding.ifs.texts) {
        if !sets.contains(&Some(text.as_str())) {
            sets.push(Some(text.as_str()));
        }
    }
    sets
}

/// A loop's variable and the word it holds in one combination.
#[derive(Clone, Copy)]
struct LoopWord<'a> {
    /// The variable's name.
    variable: &'a str,
    /// The word it holds.
    word: &'a str,
}

/// Returns each loop's variable, with the word `chosen` picks for it.
fn chosen_words<'a>(enclosing: &[&'a Binding], chosen: &[usize]) -> Vec<LoopWord<'a>> {
    enclosing
        .iter()
        .zip(chosen)
        .filter_map(|(binding, &word)| {
            Some(LoopWord {
                variable: binding.variable.as_str(),
                word: binding.words.get(word)?.as_str(),
            })
        })
        .collect()
}

/// Whether a word expanded outside quotes is split at its blanks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Splitting {
    /// It is, as a POSIX shell splits it at the characters of `IFS`.
    AtIfs,
    /// It is not, as in PowerShell and cmd.
    Never,
}

/// Returns the arguments of `unit` with each loop word of `words` put in.
///
/// They are split at `ifs`. It is `None` when no argument refers to a loop
/// word.
fn substituted_args(unit: &Unit, words: &[LoopWord<'_>], ifs: Option<&str>) -> Option<Vec<Arg>> {
    let mut changed = false;
    let splitting = if unit.shell == Shell::Posix {
        Splitting::AtIfs
    } else {
        Splitting::Never
    };
    let args: Vec<Arg> = unit
        .args
        .iter()
        .flat_map(|arg| {
            substitute(arg, words, splitting, ifs).map_or_else(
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

/// Returns the most words `arg` comes to when the variables in `group` are replaced.
///
/// Each place gets one of the variable's values. The count is the word
/// itself when it is taken as written. For each expansion outside quotes, it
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

/// Returns the bytes that reading `arg` once for each of `readings` copies comes to.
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

/// Returns `arg` with the loop variables in `words` replaced by their words.
///
/// The rest is its text. It is `None` when it holds none of them, or an
/// expansion that is no variable. An expansion of another variable stays one,
/// and is dynamic. So the word is a template (`-T$Y/…` once `$X` is `-T`). In a
/// POSIX shell ([`Splitting::AtIfs`]), a word with blanks in it, expanded
/// outside quotes, is split at them. It becomes the words the shell makes of
/// it, so the word is more than one, or none. A word is split at the characters
/// of `ifs`. For `None` that is a space, a tab and a newline.
fn substitute(
    arg: &Arg,
    words: &[LoopWord<'_>],
    splitting: Splitting,
    ifs: Option<&str>,
) -> Option<Vec<Arg>> {
    let substitution = Substitution {
        words,
        splitting,
        ifs,
    };
    match arg {
        Arg::Unknown(source) => substitution.alone(source),
        Arg::Template { text, source, runs } => substitution.template(text, source, *runs),
        Arg::Known(_) | Arg::Input | Arg::Null => None,
    }
}

/// The loop words a word is read with, and how it is split (see [`substitute`]).
struct Substitution<'w, 'a> {
    words: &'w [LoopWord<'a>],
    splitting: Splitting,
    ifs: Option<&'w str>,
}

impl Substitution<'_, '_> {
    /// Whether `c` is a character a word is split at.
    fn splits(&self, c: char) -> bool {
        Splits::splits_at(self.ifs, c)
    }

    /// Returns the word the loop variable `name` holds, when it is one.
    fn word(&self, name: &str) -> Option<&str> {
        self.words
            .iter()
            .find(|loop_word| loop_word.variable == name)
            .map(|loop_word| loop_word.word)
    }

    /// Returns a word that is one expansion and nothing else, written `source`.
    fn alone(&self, source: &str) -> Option<Vec<Arg>> {
        let found = expansions(source);
        let [only] = found.as_slice() else {
            return None;
        };
        let name = only.name.as_deref()?;
        let alone = only.written.as_deref() == Some(source);
        let word = self.word(name).filter(|_| alone)?;
        let splits = |c: char| self.splits(c);
        Some(
            if self.splitting == Splitting::AtIfs && word.contains(splits) {
                word.split(splits)
                    .filter(|part| !part.is_empty())
                    .map(|part| Arg::Known(part.to_string()))
                    .collect()
            } else {
                vec![Arg::Known(word.to_string())]
            },
        )
    }

    /// Returns a template `text` written `source`, with the loop words put in its
    /// expansions.
    fn template(&self, text: &str, source: &str, runs: bool) -> Option<Vec<Arg>> {
        let found = expansions(source);
        let pieces: Vec<&str> = text.split(crate::arg::OPAQUE).collect();
        if found.is_empty() || pieces.len() != found.len() + 1 {
            return None;
        }
        let made = self.made_words(&pieces, &found)?;
        // A word that still holds an expansion is a template, the word as
        // it was written its source.
        Some(
            made.into_iter()
                .map(|text| {
                    if text.contains(crate::arg::OPAQUE) {
                        Arg::Template {
                            text,
                            source: source.into(),
                            runs,
                        }
                    } else {
                        Arg::Known(text)
                    }
                })
                .collect(),
        )
    }

    /// Returns the words the text of `pieces` makes, between the expansions `found`.
    ///
    /// It is `None` when no expansion is of a loop variable.
    fn made_words(&self, pieces: &[&str], found: &[Expansion]) -> Option<Vec<String>> {
        let splits = |c: char| self.splits(c);
        // The words the text makes, the first of them the one being
        // written. An expansion of a variable that is not a loop's stays
        // one, and is dynamic.
        let mut made: Vec<String> = vec![String::new()];
        let mut split = false;
        let mut put = false;
        for (piece, expansion) in pieces.iter().zip(found) {
            made.last_mut()?.push_str(piece);
            let Some(value) = self.word(expansion.name.as_deref()?) else {
                made.last_mut()?.push_str(crate::arg::OPAQUE);
                continue;
            };
            put = true;
            if self.splitting == Splitting::AtIfs && !expansion.quoted && value.contains(splits) {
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
        Some(made)
    }
}
