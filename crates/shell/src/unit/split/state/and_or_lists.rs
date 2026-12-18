//! The lists of commands joined by `&&` or `||`.
//!
//! It also holds what they leave for the commands after them.

use crate::unit::cd_target::Dir;
use crate::unit::Split;

/// A list of commands joined by `&&` or `||` being read, from
/// [`Split::list_start`] to [`Split::list_end`].
#[derive(Debug)]
pub(crate) struct List {
    /// How many `cd`s this shell had run when the list began.
    pub(in crate::unit::split) moves: usize,
    /// Every folder the line may have been in when the list began.
    pub(in crate::unit::split) places: Vec<Dir>,
    /// The chain of the list this one is in, given back when this one ends.
    ///
    /// It is `None` when this list is the left side of the one being read,
    /// whose chain it is part of.
    pub(in crate::unit::split) outer: Option<Chain>,
}

/// The right side of `&&` or `||` in a list, from [`Split::link_start`] to
/// [`Split::link_end`].
#[derive(Debug)]
pub(crate) struct Link {
    /// How many `cd`s this shell had run when it began.
    pub(in crate::unit::split) moves: usize,
    /// Every folder the line may have been in when it began.
    pub(in crate::unit::split) places: Vec<Dir>,
    /// Whether the left side ends with a plain `cd` that may have failed (see
    /// [`Locations::stayed`]).
    ///
    /// When this side does not run, that `cd` failed. The line is then where
    /// it stayed, not where it went.
    pub(in crate::unit::split) after_cd: bool,
}

/// What a list joined by `&&` or `||` leaves for the commands after it.
///
/// Its left sides that are lists themselves are included.
#[derive(Debug, Default)]
pub(crate) struct Chain {
    /// The folders the list may have stopped in.
    ///
    /// These are where the line was before each right side that moved it,
    /// which may not have run, and where the list began. A command later in
    /// the list runs only when the ones before it let it. So only a command
    /// after the list may be in one of them, until an `||` (see `Split::or`).
    pub(in crate::unit::split) stops: Vec<Dir>,
    /// The same for a plain `cd` that may have failed (see
    /// [`Locations::stayed`]).
    ///
    /// It holds the folders the line stayed in. They are kept from the right
    /// side of the `&&` after it, which runs only when it ran.
    pub(in crate::unit::split) stayed: Vec<Dir>,
    /// Whether the list has an `||`.
    ///
    /// A command after an `||` runs when a side before it failed. It also
    /// runs when the left of the `||` ran without the ones between. So from
    /// then on, each folder the list may have stopped in is one the rest of
    /// it may run in too.
    pub(in crate::unit::split) or: bool,
}

/// The list of commands joined by `&&` or `||` being read.
#[derive(Debug, Default)]
pub(crate) struct Lists {
    /// The list of commands joined by `&&` or `||` being read (see
    /// [`Chain`]).
    pub(in crate::unit) chain: Chain,
    /// Whether the next list read is the left side of the one being read.
    ///
    /// Such a list is part of its chain.
    ///
    /// So `a && b && c` is `(a && b) && c`.
    pub(in crate::unit) joins: bool,
}

impl Lists {
    /// Records whether the next list read is a list itself.
    ///
    /// That list is the left side of the one being read (`a && b && c` is
    /// `(a && b) && c`). It is then part of the same chain, whose commands
    /// it runs first.
    pub(in crate::unit) fn list_head(&mut self, head: bool) {
        self.joins = head;
    }

    /// Notes that the next list read is not a list itself.
    ///
    /// It does what [`Self::list_head`] would do with `false`.
    pub(in crate::unit) fn no_list_head(&mut self) {
        self.joins = false;
    }
}

/// What the rest of the crate may read and change of the group `lists`.
impl Split {
    /// Notes that the next list read is not a list itself.
    pub(crate) fn no_list_head(&mut self) {
        self.lists.no_list_head();
    }

    /// Records whether the next list read is a list itself.
    pub(crate) fn set_list_head(&mut self, head: bool) {
        self.lists.list_head(head);
    }
}
