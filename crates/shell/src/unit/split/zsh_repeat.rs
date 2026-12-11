//! What the walk sets aside of zsh's `repeat` bodies.

/// The `repeat` bodies, `do` lists and waits a script read in the middle
/// of them sets aside (see [`Split::take_repeats`]).
pub(crate) struct Repeats {
    pub(super) repeating: Vec<Repeating>,
    pub(super) dos: usize,
    pub(super) waits: Vec<(usize, usize)>,
}

/// A zsh `repeat` whose body the walk is reading as a loop's (see
/// [`Split::begin_repeat`]): how many groups and `do` lists were open
/// before it, which it closes when they are all that is open again, where
/// its start is among [`Split::bodies_began`], whether it may close (the
/// command that starts it has been read, and a short body has left its
/// chain), and whether it is short: `repeat N` and a command, which repeats
/// the chain of `&&`, `||` and `|` that command starts, not a group or a
/// list after `do`.
#[derive(Debug)]
pub(crate) struct Repeating {
    pub(super) groups: usize,
    pub(super) dos: usize,
    pub(super) body: usize,
    pub(super) read: bool,
    pub(super) short: bool,
}
