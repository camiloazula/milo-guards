//! What the walk sets aside of zsh's `repeat` bodies.

use crate::unit::Split;

/// The open `repeat` bodies, `do` lists and waits, set aside for a script.
///
/// A script read in the middle of them sets them aside (see
/// [`ZshRepeat::take_repeats`]).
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

/// What the walk keeps of zsh's `repeat` bodies.
///
/// It also keeps the groups and lists the grammar did not see.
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
    pub(in crate::unit) open_groups: usize,
    /// How many lists a zsh `repeat N do` opened that the grammar did not see.
    ///
    /// The grammar reads `do` as a word, and the `done` that closes the list
    /// as a command of its own. The walk takes that `done` off as it closes
    /// one, and runs nothing for it.
    pub(in crate::unit) open_dos: usize,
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
    pub(in crate::unit) bare_count: bool,
    /// Set when the walk reads a `do` statement as the list of a `repeat N`.
    ///
    /// The statement starts with `do`, and the `repeat N` is before it.
    ///
    /// An example is `repeat 3; do …; done`. That `do` runs the command after
    /// it.
    pub(in crate::unit) do_next: bool,
}

impl ZshRepeat {
    /// Notes `count` more groups a command's first word opened that the
    /// grammar did not see.
    pub(in crate::unit) fn note_open_groups(&mut self, count: usize) {
        self.open_groups += count;
    }

    /// Whether a group the grammar did not see is open.
    pub(in crate::unit) fn has_open_groups(&self) -> bool {
        self.open_groups > 0
    }

    /// Notes that the walk took off a `}` that closes a group.
    ///
    /// The grammar did not see that group.
    pub(in crate::unit) fn close_group(&mut self) {
        self.open_groups -= 1;
    }

    /// Whether a list a `repeat N do` opened is open.
    pub(in crate::unit) fn has_open_dos(&self) -> bool {
        self.open_dos > 0
    }

    /// Notes, when `bare` is true, that a `repeat N` ends its command.
    ///
    /// Then the statement after it is its body.
    pub(in crate::unit) fn note_bare_count(&mut self, bare: bool) {
        self.bare_count |= bare;
    }

    /// Whether the command just read was a `repeat N` that ends its command.
    ///
    /// The flag is off after.
    pub(in crate::unit) fn take_bare_count(&mut self) -> bool {
        std::mem::take(&mut self.bare_count)
    }

    /// Notes that the next `do` statement is the list of the `repeat N` before
    /// it.
    pub(in crate::unit) fn expect_do(&mut self) {
        self.do_next = true;
    }

    /// Notes that no `do` is expected: a command was read.
    pub(in crate::unit) fn expect_no_do(&mut self) {
        self.do_next = false;
    }

    /// Whether a `do` was expected; it is not after.
    pub(in crate::unit) fn take_expected_do(&mut self) -> bool {
        std::mem::take(&mut self.do_next)
    }

    /// Notes where the `repeat` body at `at` ends (see `Split::begin_repeat`).
    ///
    /// It ends with the statement whose node id is `node`, when the walk
    /// leaves it (see `Split::left`). When `node` is `None`, it may close as
    /// soon as its groups and lists do.
    pub(in crate::unit) fn repeat_until(&mut self, at: usize, node: Option<usize>) {
        match node {
            Some(node) => self.waits.push((node, at)),
            None => {
                if let Some(repeating) = self.repeating.get_mut(at) {
                    repeating.read = true;
                }
            }
        }
    }

    /// Returns how many `repeat` bodies are open, for `Split::end_repeats`.
    pub(in crate::unit) fn repeats_open(&self) -> usize {
        self.repeating.len()
    }

    /// Notes that the walk took off a `done` that closes a `repeat` list.
    ///
    /// The body closes once its command is read.
    pub(in crate::unit) fn close_do(&mut self) {
        self.open_dos = self.open_dos.saturating_sub(1);
    }

    /// Sets aside the open `repeat` bodies and `do` lists, for a script.
    ///
    /// The script is read in the middle of them. A body closes in the script it
    /// opens in.
    pub(in crate::unit) fn take_repeats(&mut self) -> Repeats {
        Repeats {
            repeating: std::mem::take(&mut self.repeating),
            dos: std::mem::take(&mut self.open_dos),
            waits: std::mem::take(&mut self.waits),
        }
    }
}

/// What the body of a zsh `repeat` is.
///
/// The command after its count starts it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepeatBody {
    /// A group (`repeat 3 { … }`).
    ///
    /// It is also what `repeat 3` alone opens when a group follows it.
    Group,
    /// A list after `do` (`repeat 3 do …; done`).
    Do,
    /// The command after the count and the chain it starts.
    ///
    /// The chain is of `&&`, `||` and `|`. It opens neither a group nor a list
    /// (`repeat 3 rm -rf build && cd /`).
    Short,
}

/// What the rest of the crate may read and change of the group `zsh_repeat`.
impl Split {
    /// Notes that the walk took off a `done` that closes a `repeat` list.
    pub(crate) fn close_do(&mut self) {
        self.zsh_repeat.close_do();
    }

    /// Notes that the walk took off a `}` the grammar did not see open.
    pub(crate) fn close_group(&mut self) {
        self.zsh_repeat.close_group();
    }

    /// Notes that the next statement starting with `do` is a `repeat N` list.
    pub(crate) fn expect_do(&mut self) {
        self.zsh_repeat.expect_do();
    }

    /// Notes that no `do` is expected: a command was read.
    pub(crate) fn expect_no_do(&mut self) {
        self.zsh_repeat.expect_no_do();
    }

    /// Whether a list a `repeat N do` opened is open.
    pub(crate) fn has_open_dos(&self) -> bool {
        self.zsh_repeat.has_open_dos()
    }

    /// Whether a group the grammar did not see is open.
    pub(crate) fn has_open_groups(&self) -> bool {
        self.zsh_repeat.has_open_groups()
    }

    /// Notes, when `bare`, that a `repeat N` ends its command.
    pub(crate) fn note_bare_count(&mut self, bare: bool) {
        self.zsh_repeat.note_bare_count(bare);
    }

    /// Notes `count` more groups a first word opened that the grammar did not see.
    pub(crate) fn note_open_groups(&mut self, count: usize) {
        self.zsh_repeat.note_open_groups(count);
    }

    /// Notes where the `repeat` body at `at` ends (see `Split::begin_repeat`).
    pub(crate) fn repeat_until(&mut self, at: usize, node: Option<usize>) {
        self.zsh_repeat.repeat_until(at, node);
    }

    /// Returns how many `repeat` bodies are open, for `Split::end_repeats`.
    pub(crate) fn repeats_open(&self) -> usize {
        self.zsh_repeat.repeats_open()
    }

    /// Whether the command just read was a bare `repeat N`; clears the flag.
    pub(crate) fn take_bare_count(&mut self) -> bool {
        self.zsh_repeat.take_bare_count()
    }

    /// Whether a `do` was expected; it is not after.
    pub(crate) fn take_expected_do(&mut self) -> bool {
        self.zsh_repeat.take_expected_do()
    }
}
