//! Adding a command's unit, and each other reading of it.
//!
//! A command may read in more than one way. zsh's `extendedglob` may read a
//! word as a pattern. A brace list makes other words (`{a,b}`). The variables
//! it uses may hold known values. Each reading is added as a unit of its own.

use tree_sitter::Node;

use super::msys_words::MsysWords;
use super::CommandParts;
use crate::launch;
use crate::posix::arguments::{Arguments, ZshReading};
use crate::posix::command_scope::UnitReading;
use crate::posix::words::{spelled_arguments, SpelledArguments};
use crate::posix::Walker;
use crate::unit::{self, Arg, Unit};
use crate::words::extended_glob::{self, ExtglobMeaning};
use crate::Shell;

impl Walker<'_> {
    /// Add the unit that `parts` make, with its readings by zsh and by the
    /// brace lists.
    pub(super) fn add_command(&mut self, parts: CommandParts) {
        let CommandParts {
            program,
            program_word,
            plain_time,
            stage,
            arguments,
            lost,
            stdin,
            startup,
        } = parts;
        let Arguments {
            mut args,
            mut words,
            readings,
            alts,
            lookalikes,
            ..
        } = arguments;
        let mut msys = MsysWords::new(self.split.platform.on_windows());
        msys.fix(&mut args);
        // The command read with the words the shell makes of its brace lists
        // in place of them, kept apart from the command as written.
        let looks = lookalike_marks(args.len(), &lookalikes);
        let spelled_args = (!alts.is_empty() || lost.alts.iter().any(Option::is_some))
            .then(|| spelled_arguments(&args, &words, &looks, lost.before, &alts, &lost.alts))
            .map(|mut spelled| {
                msys.fix(&mut spelled.args);
                spelled
            });
        self.split.platform.note_slashed(msys.slashed);
        let mut unit = Unit::new(Shell::Posix, program, args, stage);
        unit.arg_marks.set_lookalikes(looks);
        unit.form.plain_time = plain_time;
        if self.split.placing.is_some() {
            // The arguments the grammar left out of the tree (a `-`) have
            // no word of their own.
            words.resize(unit.args.len(), None);
            unit.words = crate::located::Worded::new(program_word, words);
        }
        unit.stdin = stdin;
        unit.startup = startup;
        let spelled = spelled_args
            .filter(|spelled| spelled.args != unit.args)
            .map(|spelled| self.spelled_unit(&unit, spelled, program_word));
        let valued = self.split.valued_units(&unit);
        // Kept out of `add_readings` when there are none: its frame is not
        // added to the deepest walk of a nested line.
        if readings.is_empty() {
            self.add_written(unit);
            self.add_spelled(spelled);
        } else {
            self.add_readings(unit, readings, spelled);
        }
        for copy in valued {
            self.add_valued(copy);
        }
    }

    /// `unit` read with the words the shell makes of its brace lists,
    /// `spelled`, in place of its own. `program_word` is the word of its
    /// program.
    fn spelled_unit(
        &self,
        unit: &Unit,
        mut spelled: SpelledArguments,
        program_word: Option<usize>,
    ) -> Unit {
        let mut other = unit.clone();
        other.args = spelled.args;
        other.arg_marks.set_lookalikes(spelled.looks);
        if self.split.placing.is_some() {
            spelled.spots.resize(other.args.len(), None);
            other.words = crate::located::Worded::new(program_word, spelled.spots);
        }
        other
    }

    /// Add `unit`, and the readings of it that zsh's `extendedglob` makes.
    ///
    /// With the option on, zsh may read some words another way (`readings`).
    /// The unit with those words is a second reading. A word that reads as two
    /// patterns makes a third. In bash `setopt` fails, so bash reads the words
    /// as written. So each reading is judged. The `spelled` unit is the
    /// reading with the words of the brace lists, if there is one.
    ///
    /// A `cd` is not read twice. The second reading would start where the first
    /// went, so its words are only known when it runs.
    fn add_readings(&mut self, mut unit: Unit, readings: Vec<ZshReading>, spelled: Option<Unit>) {
        let moves = std::iter::once(&unit.program)
            .chain(&unit.args)
            .filter_map(Arg::known)
            .any(|word| {
                matches!(
                    unit::key(word, Shell::Posix).as_str(),
                    "cd" | "chdir" | "pushd" | "popd"
                )
            });
        if moves {
            for reading in readings {
                if let Some(arg) = unit.args.get_mut(reading.at) {
                    *arg = Arg::Unknown(arg.text().to_string());
                }
            }
            self.add_written(unit);
            self.add_spelled(spelled);
            return;
        }
        // One unit with the first reading of each word, and one more with the
        // second where a word has two (`x#.git`).
        let mut others = vec![unit.clone()];
        for reading in readings {
            let at = reading.at;
            for (one, arg) in reading.words.into_iter().enumerate() {
                if one == others.len() {
                    others.push(others[0].clone());
                }
                if let Some(slot) = others.get_mut(one).and_then(|other| other.args.get_mut(at)) {
                    *slot = arg;
                }
            }
        }
        self.with_reading(UnitReading::AsWritten, |walker| {
            launch::add_either(walker.split, unit, others, walker.depth);
        });
        self.add_spelled(spelled);
    }

    /// Add `unit`, a command as the line writes it.
    ///
    /// It is not a reading of the words a brace list makes, whatever it is
    /// added inside.
    fn add_written(&mut self, unit: Unit) {
        self.with_reading(UnitReading::AsWritten, |walker| {
            launch::add(walker.split, unit, walker.depth);
        });
    }

    /// Add `unit`, a command read with the values of its variables (see
    /// [`Split::valued_units`](crate::unit::Split::valued_units)).
    ///
    /// It is read as a brace-list reading is: what it would change twice is
    /// left out.
    fn add_valued(&mut self, unit: Unit) {
        let valued = self.split.readings.enter_valued();
        self.with_reading(UnitReading::Spelled, |walker| {
            launch::add(walker.split, unit, walker.depth);
        });
        self.split.readings.back_to_valued(valued);
    }

    /// Add `unit`, the command read with the words its brace lists make, if
    /// there is one.
    ///
    /// A program that changes how the shell reads the rest of the line is not
    /// read so (see `keeps_its_words` in `launch/read/commands.rs`).
    fn add_spelled(&mut self, unit: Option<Unit>) {
        let Some(unit) = unit else {
            return;
        };
        self.with_reading(UnitReading::Spelled, |walker| {
            launch::add(walker.split, unit, walker.depth);
        });
    }

    /// What zsh reads the word at `node` as with `extendedglob` on, when that
    /// differs from the word as written.
    ///
    /// The answer is a plain pattern, two patterns that share its names, or a
    /// place only known when it runs (see [`extended_glob::reading`]). It is
    /// `None` while the option is off, and for a word the option does not
    /// change.
    pub(in crate::posix) fn zsh_reading(&self, node: Node<'_>) -> Option<Vec<Arg>> {
        if !self.split.extended_glob() {
            return None;
        }
        let mut chars = Vec::new();
        let mut unknown_value = false;
        self.word_chars(node, &mut chars, &mut unknown_value)?;
        let reading = extended_glob::reading(&chars)?;
        let unknown = || vec![Arg::Unknown(unit::text(&node, self.source).to_string())];
        if unknown_value {
            return Some(unknown());
        }
        let known =
            |text: &String| !(text.starts_with('~') && self.split.variables.reassigned("HOME"));
        Some(match reading {
            ExtglobMeaning::Pattern(text) if known(&text) => vec![Arg::Known(text)],
            ExtglobMeaning::Either(hidden, rest) if known(&hidden) && known(&rest) => {
                vec![Arg::Known(hidden), Arg::Known(rest)]
            }
            _ => unknown(),
        })
    }
}

/// Which of `len` arguments are marked as holding a lookalike character:
/// those at `lookalikes`.
fn lookalike_marks(len: usize, lookalikes: &[usize]) -> Vec<bool> {
    let mut looks = vec![false; len];
    for at in lookalikes {
        if let Some(look) = looks.get_mut(*at) {
            *look = true;
        }
    }
    looks
}
