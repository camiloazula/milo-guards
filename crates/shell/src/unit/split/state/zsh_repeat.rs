//! What the walk sets aside of zsh's `repeat` bodies.

/// The `repeat` bodies, `do` lists and waits a script read in the middle
/// of them sets aside (see [`ZshRepeat::take_repeats`]).
pub(crate) struct Repeats {
    pub(in crate::unit::split) repeating: Vec<Repeating>,
    pub(in crate::unit::split) dos: usize,
    pub(in crate::unit::split) waits: Vec<(usize, usize)>,
}

/// A zsh `repeat` whose body the walk is reading as a loop's.
///
/// See [`Split::begin_repeat`]. It holds:
/// - how many groups and `do` lists were open before it. It closes when
///   they are all that is open again.
/// - where its start is among [`Bodies::began`];
/// - whether it may close: the command that starts it has been read, and a
///   short body has left its chain;
/// - whether it is short: `repeat N` and a command, not a group or a list
///   after `do`. It repeats the chain of `&&`, `||` and `|` that command
///   starts.
#[derive(Debug)]
pub(crate) struct Repeating {
    pub(in crate::unit::split) groups: usize,
    pub(in crate::unit::split) dos: usize,
    pub(in crate::unit::split) body: usize,
    pub(in crate::unit::split) read: bool,
    pub(in crate::unit::split) short: bool,
}

/// What the walk keeps of zsh's `repeat` bodies and the groups and lists the
/// grammar did not see.
#[derive(Debug, Default)]
pub(crate) struct ZshRepeat {
    /// How many groups the grammar did not see a command's first word open.
    ///
    /// Examples are `coproc { ls; }`, `coproc NAME { { ls; }; }`,
    /// `time { ls; }`, `! { ls; }` and zsh's `repeat 3 { ls; }`. The grammar
    /// has no `coproc` or `repeat`, and reads no group after `time` or `!`.
    /// So it reads each `{` as a word, and each `}` that closes one as a
    /// command of its own. The walk takes such a `}` off as it closes one,
    /// and runs nothing for it.
    pub(crate) open_groups: usize,
    /// How many lists a zsh `repeat N do` opened that the grammar did not see.
    ///
    /// The grammar reads `do` as a word, and the `done` that closes the list
    /// as a command of its own. The walk takes that `done` off as it closes
    /// one, and runs nothing for it.
    pub(crate) open_dos: usize,
    /// Each zsh `repeat` whose body the walk is reading (see
    /// [`Split::begin_repeat`]).
    pub(in crate::unit) repeating: Vec<Repeating>,
    /// The short `repeat` bodies that end with a chain or a statement.
    ///
    /// The chain is the one of `&&`, `||` and `|` their last command is in.
    /// The statement is one the walk reads as a body. Each entry is the node
    /// id of that chain or statement, and where the body is among
    /// `repeating` (see [`Split::left`]).
    pub(in crate::unit) waits: Vec<(usize, usize)>,
    /// Set by a zsh `repeat N` whose count ends its command.
    ///
    /// Examples are `repeat 3; do …; done`, and `repeat 3` with a group on
    /// the line after it. The walk reads the statement after it as its body.
    pub(crate) bare_count: bool,
    /// Set when the walk reads a statement that starts with `do` as the list
    /// of a `repeat N` before it.
    ///
    /// An example is `repeat 3; do …; done`. That `do` runs the command after
    /// it.
    pub(crate) do_next: bool,
}

impl ZshRepeat {
    /// Note where the `repeat` body at `at` ends (see `Split::begin_repeat`).
    ///
    /// It ends with the statement whose node id is `node`, when the walk
    /// leaves it (see `Split::left`). When `node` is `None`, it may close as
    /// soon as its groups and lists do.
    pub(crate) fn repeat_until(&mut self, at: usize, node: Option<usize>) {
        match node {
            Some(node) => self.waits.push((node, at)),
            None => {
                if let Some(repeating) = self.repeating.get_mut(at) {
                    repeating.read = true;
                }
            }
        }
    }

    /// How many `repeat` bodies are open, for `Split::end_repeats`.
    pub(crate) fn repeats_open(&self) -> usize {
        self.repeating.len()
    }

    /// Note that the walk took off a `done` that closes a list a `repeat`
    /// opened; the body closes once its command is read.
    pub(crate) fn close_do(&mut self) {
        self.open_dos = self.open_dos.saturating_sub(1);
    }

    /// Set aside the `repeat` bodies and `do` lists open, for a script read
    /// in the middle of them: a body closes in the script it opens in.
    pub(crate) fn take_repeats(&mut self) -> Repeats {
        Repeats {
            repeating: std::mem::take(&mut self.repeating),
            dos: std::mem::take(&mut self.open_dos),
            waits: std::mem::take(&mut self.waits),
        }
    }
}

/// What the body of a zsh `repeat` is, as the command after its count starts it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepeatBody {
    /// A group (`repeat 3 { … }`), which is also what `repeat 3` alone opens
    /// when a group follows it.
    Group,
    /// A list after `do` (`repeat 3 do …; done`).
    Do,
    /// The command after the count and the chain of `&&`, `||` and `|` it
    /// starts, which opens neither (`repeat 3 rm -rf build && cd /`).
    Short,
}
