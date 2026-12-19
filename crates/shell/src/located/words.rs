//! The words of a unit and where each is in the line.
//!
//! It also holds the sources that a launched script comes from.

use std::ops::Range;
use std::rc::Rc;

use super::Map;
use crate::unit::Arg;
use crate::Covers;

/// A word the walk read for a program, an argument or a redirect's file.
#[derive(Debug, Clone)]
pub(crate) struct Spot {
    /// Where the word is in the line.
    ///
    /// It is the word as written. When the text holding the word is located only
    /// as a whole, it is the part that holds the word.
    pub(crate) range: Range<usize>,
    /// Whether `range` is the word as written.
    ///
    /// Then reading it as the guard does gives `reading`. It is so when all
    /// of these hold:
    ///
    /// - its two ends land where they are;
    /// - it is one word, not a word that holds several the guard read apart;
    /// - its text was read in full by its grammar.
    pub(crate) whole: bool,
    /// Where `reading` starts in the line, when the word's value is its own
    /// bytes there.
    ///
    /// The value is its own bytes, byte for byte, for a plain word or one in
    /// quotes with no escape in it. A script read from it then lands byte
    /// for byte too.
    pub(crate) value: Option<usize>,
    /// What the guard read the word as.
    ///
    /// It is the word's value, or its source text when the value is dynamic
    /// (see [`Arg::text`]).
    pub(crate) read_as: String,
}

/// The words a unit was read from, by their index in [`FindingRanges::spots`].
///
/// They are its program's word, and each argument's, in step with
/// [`Unit::args`] (`crate::unit::Unit`). The walk that reads a command sets
/// them. Taking a wrapper off keeps the words of what is left (see
/// [`crate::launch`]'s `inner`). Any other change to the arguments leaves
/// them out of step. So may an argument that no longer reads as its word.
/// Then the word is not taken for it (see [`Words::of`]).
#[derive(Debug, Clone, Default)]
pub(crate) struct Words {
    pub(crate) program: Option<usize>,
    pub(crate) args: Vec<Option<usize>>,
}

/// A value that takes no part in what the thing that holds it is.
///
/// Any two are equal. A unit holds where it was read from. A launch holds
/// the arguments a script was made of. Two the same but for those are the
/// same. So the walk, which compares them, reads the line the same way
/// whether or not it keeps them.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Uncompared<T>(pub(crate) T);

impl<T> PartialEq for Uncompared<T> {
    /// Returns `true` always: the value is no part of what is compared.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The [`Words`] of a unit, kept with it.
///
/// It takes no part in what the unit is (see [`LinePart`]).
pub(crate) type Worded = Uncompared<Option<Rc<Words>>>;

impl Worded {
    /// Returns the words of the unit a wrapper runs.
    ///
    /// That unit is what is left when the first `start` arguments come off. The
    /// one at `start` is the program.
    pub(crate) fn after(&self, start: usize) -> Self {
        Self(self.0.as_deref().map(|words| {
            Rc::new(Words {
                program: words.args.get(start).copied().flatten(),
                args: words.args.get(start + 1..).unwrap_or_default().to_vec(),
            })
        }))
    }
}

impl Worded {
    /// Adds one more argument at the end, with no word of its own.
    pub(crate) fn push(&mut self, word: Option<usize>) {
        if let Some(words) = self.0.as_mut() {
            Rc::make_mut(words).args.push(word);
        }
    }

    /// Returns the words of a unit read from `program` and `args`.
    pub(crate) fn new(program: Option<usize>, args: Vec<Option<usize>>) -> Self {
        Self(Some(Rc::new(Words { program, args })))
    }
}

impl Words {
    /// Returns the spot of the argument at `at` of a unit whose arguments are `args`.
    ///
    /// It is found when the unit's words are in step with them, and the word
    /// still reads as the argument.
    pub(super) fn of(&self, args: &[Arg], at: usize, spots: &[Spot]) -> Option<usize> {
        if self.args.len() != args.len() {
            return None;
        }
        let spot = (*self.args.get(at)?)?;
        (spots.get(spot)?.read_as == args.get(at)?.text()).then_some(spot)
    }
}

/// The kind of part of the line that a unit, redirect or finding is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WordKind {
    /// The line itself, no command of it.
    Line,
    /// A command, or the text of a script that holds it.
    Part,
}

/// The part of the line something was read in.
#[derive(Debug, Clone)]
pub(crate) struct Here {
    pub(crate) range: Range<usize>,
    pub(crate) kind: WordKind,
    /// For a finding of the split, where its target is in the text being read.
    ///
    /// This is set when the target is a part of that text, the `Some(text)` of
    /// the source a grammar read. It is found by where it is in memory. It
    /// holds the range, and what that range covers: the target when it is the
    /// line's bytes there, else a part of the line.
    pub(crate) target_range: Option<(Range<usize>, Covers)>,
}

/// Where a unit or a redirect was read, when the line is read for ranges.
///
/// It takes no part in what the unit is. Two units the same but for where
/// they are written are the same. So the walk, which compares units, reads
/// the line the same way whether or not it keeps them.
pub(crate) type LinePart = Uncompared<Option<Rc<Here>>>;

/// A text the walk is reading, and where it is in the line.
#[derive(Debug)]
pub(super) struct Text {
    /// Where its bytes are in memory: an address compared, never read.
    ///
    /// It tells a part of it handed back as a script of its own (cmd's
    /// `set X=1 && del y`), or as a finding's target.
    pub(super) address: usize,
    pub(super) len: usize,
    pub(super) map: Map,
    /// Whether its grammar could not read it in full.
    ///
    /// Where a word of it ends is then the grammar's guess. So no range is
    /// taken for the word as written.
    pub(super) broken: bool,
}

/// Which arguments of the unit that runs it a script was made of.
///
/// The script may be a piece of code too. The launcher that made it says
/// (see `crate::launch`). It is one of:
///
/// - one argument, from where in its value the script starts (the whole
///   value, or what follows `--eval=`);
/// - a run of arguments joined by a space (`eval rm -rf ~`).
///
/// The arguments are told by where they are in memory, never by what they
/// read as. It takes no part in what a launch is.
pub(crate) type Source = Uncompared<Option<Cut>>;

/// How a script is cut out of the arguments of the unit that runs it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Cut {
    /// One argument, told by its address, from the byte `byte` of its value.
    Arg { address: usize, byte: usize },
    /// A run of `count` arguments, told by the address of the first.
    Join { first: usize, count: usize },
}

/// Returns where `arg` is in memory.
pub(super) fn address(arg: &Arg) -> usize {
    std::ptr::from_ref(arg) as usize
}

impl Source {
    /// A script made of no argument it can be told by.
    pub(crate) const NONE: Self = Self(None);

    /// Returns a script that is the value of `arg`, an argument of the unit.
    pub(crate) fn arg(arg: &Arg) -> Self {
        Self(Some(Cut::Arg {
            address: address(arg),
            byte: 0,
        }))
    }

    /// Returns a script that is `part`, a part of the value of `arg`.
    ///
    /// An example is what follows `--eval=`. The part is found by where it is
    /// in memory. It is none when `part` is not part of the value.
    pub(crate) fn part(arg: &Arg, part: &str) -> Self {
        let Some(value) = arg.known() else {
            return Self::NONE;
        };
        let offset = (part.as_ptr() as usize).checked_sub(value.as_ptr() as usize);
        match offset.filter(|offset| offset + part.len() <= value.len()) {
            Some(byte) => Self(Some(Cut::Arg {
                address: address(arg),
                byte,
            })),
            None => Self::NONE,
        }
    }

    /// Returns a script that is `args`, arguments of the unit, joined by a space.
    pub(crate) fn joined(args: &[Arg]) -> Self {
        match args.first() {
            Some(first) => Self(Some(Cut::Join {
                first: address(first),
                count: args.len(),
            })),
            None => Self::NONE,
        }
    }

    /// Returns the index in `args` of the argument at the address `address`.
    pub(super) fn index(address: usize, args: &[Arg]) -> Option<usize> {
        let start = self::address(args.first()?);
        let offset = address.checked_sub(start)?;
        let size = size_of::<Arg>();
        (offset.is_multiple_of(size) && offset / size < args.len()).then_some(offset / size)
    }
}
