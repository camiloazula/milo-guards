//! The strings each name is set to, and what reading a name gives.

use std::collections::{HashMap, HashSet};

use crate::arg::Arg;
use crate::source::{shorten, under};
use crate::{parse_budget, Act};

/// The longest string worked out from names the code sets.
///
/// A longer one is no string the reader knows. A name may be set to a string
/// built from itself, or from another name that was (`a = a + a`, repeated).
/// That doubles the string with each line. Without a limit, a few hundred
/// bytes of code would take seconds and gigabytes. The limit applies only
/// where a name is put back as its strings, which is where that growth comes
/// from. A path is not longer than this.
pub(crate) const MAX_STRING: usize = 4 * 1024;

/// The most bytes of strings noted for all names together.
///
/// Past it, the name that went over is dropped, not read as any string. It is a
/// few times the longest code the budget was measured to. So the strings a line
/// writes out are all noted.
pub(crate) const MAX_NOTED: usize = 4 * parse_budget::MEASURED_LEN;

/// The most paths one piece of code reads out of names.
///
/// Past it, the read is of code the reader does not follow. A name read with
/// every string it holds is that many reads, and so is every use of it.
pub(crate) const MAX_EXPANDED: usize = 1024;

/// The strings the code sets one name to.
#[derive(Debug, Default)]
pub(crate) struct Noted {
    pub(super) strings: Vec<String>,
    pub(super) seen: HashSet<String>,
    /// Folders the name stands for a path somewhere below
    /// (`for p in Path(d).glob('*')`).
    pub(super) folders: Vec<String>,
    /// Whether the name was set to more than the reader keeps.
    ///
    /// It then stands for a string it does not know.
    pub(super) dropped: bool,
}

/// What a name is read as.
#[derive(Debug)]
pub(crate) enum Holds {
    /// The code sets it to no string the reader knows.
    Nothing,
    /// Exactly one string.
    One(String),
    /// A path under a folder.
    Below(String),
    /// Strings that were dropped, or too many to give one: no string.
    Lost,
}

/// The paths a read of a name may be.
#[derive(Debug)]
pub(crate) enum Expansion {
    /// The name is none the reader noted a string for.
    Nothing,
    /// Every path it may be.
    Paths(Vec<Arg>),
    /// Some it does not know.
    Lost,
}

/// The paths that a bound made into dynamic words.
///
/// They are the strings a name holds past the paths read out of names
/// ([`MAX_EXPANDED`]), or the words of a call past the bounds of its lists.
/// They are kept as paths handed to a call the reader does not know
/// ([`Act::Opaque`]). The reading is not understood either way. But a key
/// among them is judged as `cat PATH` is, not lost. Each path is kept once for
/// a reading, and all of them hold at most [`MAX_NOTED`] bytes. So a name read
/// thousands of times past the bound is not thousands of acts.
#[derive(Debug, Default)]
pub(crate) struct Collapsed {
    /// The paths kept.
    pub(super) kept: HashSet<KeptPath>,
    /// The names whose strings were kept.
    pub(super) names: HashSet<String>,
    pub(super) bytes: usize,
}

/// The strings each name is set to in the code, as the reader knows them.
///
/// They are for the reads of files. Every string is kept, up to a number of
/// bytes in all. A name that went over it, or was set to a string longer than
/// [`MAX_STRING`], is dropped. A read of it is code the reader does not follow.
#[derive(Debug, Default)]
pub(crate) struct Constants {
    pub(super) names: HashMap<String, Noted>,
    pub(super) bytes: usize,
    pub(super) expanded: usize,
    /// Evaluations made in all, one per choice of string for each many-string
    /// name.
    ///
    /// A choice picks one string for each name that holds more than one.
    pub(super) evaluations: usize,
    /// The names holding more than one string that the value being worked out
    /// used.
    ///
    /// They are in the order it met them. Each comes with the string it is
    /// read as in this evaluation.
    pub(super) multi: Vec<String>,
    pub(super) picks: HashMap<String, usize>,
    /// Set when what was just worked out used a dropped or cut string.
    ///
    /// The string was dropped, or was cut at [`MAX_STRING`]. A read of it is
    /// then not read in full.
    pub(crate) lost: bool,
    /// The names bound in a way the reader does not work out whole.
    ///
    /// Such a name is set to a value it cannot give, unpacked, looped over, a
    /// parameter, `del`eted, or bound by nested code. Whatever strings it noted
    /// for one, the name may stand for another. So a read of it is a path that
    /// is not fully known.
    pub(super) unresolved: HashSet<String>,
    /// The names a value was worked out from in this round.
    ///
    /// One marked unresolved after that makes the round stale.
    pub(super) consulted: HashSet<String>,
    /// Whether a name used in this round was marked unresolved afterwards.
    ///
    /// That makes the value worked out from it stale.
    pub(super) changed: bool,
    /// Set when every name is unresolved.
    ///
    /// This happens when the rounds did not settle, or nested code binds names
    /// the reader cannot list.
    pub(super) all_unresolved: bool,
}

/// The most rounds of noting strings.
///
/// One more is only needed when a name is found to be unresolved after a value
/// was worked out from it. Each round marks one more name, so past this every
/// name is taken as unresolved.
pub(crate) const MAX_ROUNDS: usize = 6;

/// The most times values are worked out again for choices of strings.
///
/// One bound is for one value, and one is for all values of a piece of code.
pub(crate) const MAX_CHOICES: usize = 256;

pub(crate) const MAX_EVALUATIONS: usize = 64 * 1024;

/// A path [`Collapsed`] kept: a whole path, or a folder a path is below.
#[derive(Debug, PartialEq, Eq, Hash)]
pub(super) enum KeptPath {
    /// A path known whole.
    File(String),
    /// A folder a path is somewhere below.
    Folder(String),
}

impl KeptPath {
    /// Returns the text of the path or folder.
    fn text(&self) -> &str {
        match self {
            Self::File(text) | Self::Folder(text) => text,
        }
    }
}

impl Collapsed {
    /// Keeps `path` as an [`Act::Opaque`] of `acts`.
    ///
    /// A bound made `path` a dynamic word. It is not kept when it was kept
    /// already, when it is dynamic itself, or when it is past the bytes all
    /// paths may hold.
    pub(crate) fn keep(&mut self, acts: &mut Vec<Act>, path: Arg) {
        let key = match &path {
            Arg::Known(text) => KeptPath::File(text.clone()),
            Arg::Below { folder, .. } => KeptPath::Folder(folder.clone()),
            Arg::Unknown(_) => return,
        };
        let bytes = self.bytes + key.text().len();
        if bytes > MAX_NOTED || !self.kept.insert(key) {
            return;
        }
        self.bytes = bytes;
        acts.push(Act::Opaque(path));
    }

    /// Keeps each path `name` holds once a read of it goes past
    /// [`MAX_EXPANDED`].
    ///
    /// It keeps them the first time (see [`Constants::noted`]).
    pub(crate) fn keep_name(&mut self, acts: &mut Vec<Act>, constants: &Constants, name: &str) {
        if self.bytes >= MAX_NOTED || !self.names.insert(name.to_string()) {
            return;
        }
        for path in constants.noted(name, name) {
            self.keep(acts, path);
        }
    }
}

impl Constants {
    /// Notes `value` as a string `name` is set to.
    pub(crate) fn note(&mut self, name: &str, value: String) {
        let noted = self.names.entry(name.to_string()).or_default();
        if noted.dropped || noted.seen.contains(&value) {
            return;
        }
        if value.len() > MAX_STRING || self.bytes + 2 * value.len() > MAX_NOTED {
            self.drop_name(name);
            return;
        }
        self.bytes += 2 * value.len();
        noted.seen.insert(value.clone());
        noted.strings.push(value);
    }

    /// Notes that `name` stands for a path somewhere under `folder`.
    pub(crate) fn note_folder(&mut self, name: &str, folder: String) {
        let noted = self.names.entry(name.to_string()).or_default();
        if noted.dropped || noted.folders.contains(&folder) {
            return;
        }
        if folder.len() > MAX_STRING || self.bytes + folder.len() > MAX_NOTED {
            self.drop_name(name);
            return;
        }
        self.bytes += folder.len();
        noted.folders.push(folder);
    }

    /// Whether `text`, a string being built, is longer than [`MAX_STRING`].
    ///
    /// Names are put back as their strings while it is built (`on`). A longer
    /// one is no string the reader knows. It is asked at each step of a loop
    /// that builds one. So a join of thousands of long names is never built.
    pub(crate) fn over(&mut self, on: bool, text: &str) -> bool {
        let over = on && text.len() > MAX_STRING;
        self.lost |= over;
        over
    }

    /// Drops `name`, which is set to something the reader cannot hold.
    ///
    /// It then stands for no string, whatever else it is set to.
    pub(crate) fn drop_name(&mut self, name: &str) {
        let noted = self.names.entry(name.to_string()).or_default();
        let freed: usize = noted
            .strings
            .iter()
            .map(|text| 2 * text.len())
            .sum::<usize>()
            + noted.folders.iter().map(String::len).sum::<usize>();
        self.bytes = self.bytes.saturating_sub(freed);
        *noted = Noted {
            dropped: true,
            ..Noted::default()
        };
    }

    /// Returns what `name` is, where a string is wanted from it.
    ///
    /// A string is wanted from an operand of a `+`, a join, or a template. It
    /// sets [`Self::lost`] when the name holds strings the reader does not
    /// give.
    pub(crate) fn holds(&mut self, name: &str) -> Holds {
        // A name that may be another string than the ones noted is no value
        // any path worked out from it is read as.
        if self.all_unresolved || self.unresolved.contains(name) {
            self.lost = true;
        } else {
            self.consulted.insert(name.to_string());
        }
        let Some(noted) = self.names.get(name) else {
            return Holds::Nothing;
        };
        if let Some(string) = self.picks.get(name).and_then(|at| noted.strings.get(*at)) {
            return Holds::One(string.clone());
        }
        if noted.dropped {
            self.lost = true;
            return Holds::Lost;
        }
        match (noted.strings.as_slice(), noted.folders.as_slice()) {
            ([one], []) => Holds::One(one.clone()),
            ([], [folder]) => Holds::Below(folder.clone()),
            ([], []) => Holds::Nothing,
            // More than one string: the value is worked out again for each,
            // by [`Self::advance`]; for now it is none.
            ([_, _, ..], []) => {
                if !self.multi.iter().any(|met| met == name) {
                    self.multi.push(name.to_string());
                }
                Holds::Nothing
            }
            _ => {
                self.lost = true;
                Holds::Lost
            }
        }
    }

    /// Marks `name` as bound in a way the reader does not work out whole.
    ///
    /// When a value was already worked out from it in this round, that value is
    /// stale and the round is made again.
    pub(crate) fn mark(&mut self, name: &str) {
        if self.unresolved.insert(name.to_string()) && self.consulted.contains(name) {
            self.changed = true;
        }
    }

    /// Marks every name as unresolved.
    ///
    /// This happens when nested code binds names that cannot be listed, or the
    /// rounds did not settle.
    pub(crate) fn mark_all_unresolved(&mut self) {
        self.all_unresolved = true;
    }

    /// Whether the last round used a name that was marked unresolved after it.
    ///
    /// The round worked a value out from that name.
    pub(crate) fn stale(&self) -> bool {
        self.changed
    }

    /// Notes the strings again from nothing, keeping what is unresolved.
    pub(crate) fn start_round(&mut self) {
        self.names.clear();
        self.bytes = 0;
        self.evaluations = 0;
        self.consulted.clear();
        self.changed = false;
        self.lost = false;
        self.begin();
    }

    /// Starts working a value out.
    ///
    /// No name that holds more than one string is read as any of them yet.
    pub(crate) fn begin(&mut self) {
        self.multi.clear();
        self.picks.clear();
    }

    /// Whether the last evaluation met an unchosen name of several strings.
    ///
    /// The name holds more than one string, and was not read as one of them.
    /// Its result is not a value.
    pub(crate) fn pending(&self) -> bool {
        self.multi.iter().any(|name| !self.picks.contains_key(name))
    }

    /// Moves to the next choice of strings for the names holding several.
    ///
    /// The last name moves first.
    ///
    /// It is `false` when every choice has been made. It is `false` too when
    /// there are more than [`MAX_CHOICES`] of them, or the piece of code has
    /// asked for [`MAX_EVALUATIONS`]; that sets [`Self::lost`].
    pub(crate) fn advance(&mut self) -> bool {
        if self.multi.is_empty() {
            return false;
        }
        self.evaluations += 1;
        if self.evaluations > MAX_EVALUATIONS {
            self.lost = true;
            return false;
        }
        // A name met for the first time is read as its first string, and
        // the same choice is worked out again.
        let mut met = false;
        for name in &self.multi {
            if !self.picks.contains_key(name) {
                self.picks.insert(name.clone(), 0);
                met = true;
            }
        }
        if met {
            return true;
        }
        let total: usize = self
            .multi
            .iter()
            .map(|name| self.names.get(name).map_or(1, |noted| noted.strings.len()))
            .fold(1, usize::saturating_mul);
        if total > MAX_CHOICES {
            self.lost = true;
            return false;
        }
        for name in self.multi.iter().rev() {
            let count = self.names.get(name).map_or(1, |noted| noted.strings.len());
            let at = self.picks.get(name).copied().unwrap_or(0);
            if at + 1 < count {
                self.picks.insert(name.clone(), at + 1);
                return true;
            }
            self.picks.insert(name.clone(), 0);
        }
        false
    }

    /// Counts `count` more paths read out of names.
    ///
    /// It is `false` when that is more than a piece of code may read
    /// ([`MAX_EXPANDED`]). Then they are not counted.
    pub(crate) fn spend(&mut self, count: usize) -> bool {
        if self.expanded + count > MAX_EXPANDED {
            return false;
        }
        self.expanded += count;
        true
    }

    /// Returns the paths the code sets `name` to, as noted, without counting
    /// them as read.
    ///
    /// Such paths are what [`Collapsed`] keeps once a read of the name is past
    /// [`MAX_EXPANDED`]. A name that was dropped has none.
    pub(crate) fn noted(&self, name: &str, code: &str) -> Vec<Arg> {
        let Some(noted) = self.names.get(name).filter(|noted| !noted.dropped) else {
            return Vec::new();
        };
        let strings = noted.strings.iter().map(|text| Arg::Known(text.clone()));
        let folders = noted
            .folders
            .iter()
            .filter_map(|folder| under(folder, code));
        strings.chain(folders).collect()
    }

    /// Returns every path a read of `name` may be, when the code sets strings.
    pub(crate) fn paths(&mut self, name: &str, code: &str) -> Expansion {
        let Some(noted) = self.names.get(name) else {
            return Expansion::Nothing;
        };
        if noted.dropped {
            return Expansion::Lost;
        }
        let count = noted.strings.len() + noted.folders.len();
        if count == 0 {
            return Expansion::Nothing;
        }
        // Bound another way as well: the name may be a path not known at all,
        // besides the ones noted.
        let unresolved = self.all_unresolved || self.unresolved.contains(name);
        let count = count + usize::from(unresolved);
        if self.expanded + count > MAX_EXPANDED {
            return Expansion::Lost;
        }
        self.expanded += count;
        let Some(noted) = self.names.get(name) else {
            return Expansion::Nothing;
        };
        let strings = noted.strings.iter().map(|text| Arg::Known(text.clone()));
        let folders = noted
            .folders
            .iter()
            .filter_map(|folder| under(folder, code));
        let mut paths: Vec<Arg> = strings.chain(folders).collect();
        if unresolved {
            paths.push(Arg::Unknown(shorten(code)));
        }
        Expansion::Paths(paths)
    }
}

/// The names some code binds, as the readers' `bindings` list them.
#[derive(Default)]
pub(crate) struct Bindings {
    /// Every name the code binds.
    pub(crate) all: Vec<String>,
    /// Those of them that are loose.
    ///
    /// A loose name is not set to a string the reader can work out whole.
    pub(crate) loose: Vec<String>,
    /// Whether the code nests too deeply to list them all, or may bind any
    /// name.
    pub(crate) too_deep: bool,
}

impl Bindings {
    /// Notes the names one binding sets.
    ///
    /// All of them are bound. They are loose unless the reader reads what they
    /// are set to (`read`) and the code is not run by other code.
    pub(crate) fn record(&mut self, names: Vec<String>, scope: CodeScope, read: bool) {
        self.all.extend(names.iter().cloned());
        if scope == CodeScope::Nested || !read {
            self.loose.extend(names);
        }
    }

    /// Adds the names bound by code that this code runs in its own names.
    pub(crate) fn extend(&mut self, nested: Self) {
        self.all.extend(nested.all);
        self.loose.extend(nested.loose);
        self.too_deep |= nested.too_deep;
    }
}

/// Where the code whose names are listed runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodeScope {
    /// It is the code given to the reader.
    Top,
    /// A string that `exec` or `eval` runs in the names of the code around it.
    ///
    /// Every name it binds is loose.
    Nested,
}
