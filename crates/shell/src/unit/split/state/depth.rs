//! How deep the walk is inside what may not run, runs again or runs apart, and
//! the levels of the tree it reads.
//!
//! The walkers go in and out of a kind of place in pairs: `enter_branches(n)`
//! before they read it, `leave_branches(n)` after. The rest only reads.

use crate::unit::MAX_TREE_DEPTH;

/// How deep the walk is inside what may not run, runs again or runs apart, and
/// the levels of the tree it reads.
#[derive(Debug, Default)]
pub(crate) struct Depth {
    /// How deep the line is inside something that may not run, or runs in
    /// a process of its own.
    ///
    /// That is the right side of `&&` and `||`, a branch, a loop, a function
    /// body, or a background command.
    pub(in crate::unit) branches: usize,
    /// How many of [`Depth::branches`] are an `if true; then …; fi`.
    ///
    /// See `Walker::always_taken`. It still counts as a branch for everything
    /// else. It is left out only for whether a `cd` in it may not have run.
    pub(in crate::unit) always_taken: usize,
    /// How many of [`Depth::branches`] are the right side of `&&` or `||` in a list.
    ///
    /// See `Split::link_start`. A `cd` there is left out of whether it may
    /// not have run. The list says that for itself, once, when that side
    /// ends.
    pub(in crate::unit) links: usize,
    /// How deep the line is inside a function body or a loop, whose
    /// commands may run after the line has turned the option on.
    pub(in crate::unit) bodies: usize,
    /// How deep the line is inside a loop or a function body, whose
    /// commands run again with other values.
    pub(in crate::unit) repeats: usize,
    /// How deep the line is inside a script handed to a shell with piped input.
    ///
    /// The shell's input is a file or what a pipe gives
    /// (`type x.py | cmd /c python`, `cmd /c python < x.py`). What the script
    /// runs is handed that input.
    pub(in crate::unit) inherits_input: usize,
    /// How deep the line is inside a place whose function definitions do not
    /// reach the rest of the line.
    ///
    /// Such a place is a subshell, a substitution, a pipeline stage, or a
    /// script in a process of its own.
    pub(in crate::unit) subshell: usize,
    /// The tree levels of the scripts above the one being read.
    ///
    /// Each script a script starts is read with its own levels from 0. The
    /// line's budget ([`MAX_TREE_DEPTH`]) is for all of them together, as
    /// the stack that reads them is one.
    pub(in crate::unit) tree_base: usize,
    /// The level, in its own script, of the node being read: what a script
    /// it starts adds to [`Depth::tree_base`].
    pub(in crate::unit) tree_level: usize,
    /// How deep the line is inside a statement or declaration that may fail.
    ///
    /// The line reads it as run, but the statement may not run, or the
    /// declaration may not set what it is given. Causes are:
    /// - a redirect that may fail (a file the shell may not open);
    /// - `local` outside a function;
    /// - an option the guard does not know.
    ///
    /// A value it gives a variable is not surely what the variable holds
    /// after it.
    pub(in crate::unit) failing: usize,
    /// How deep the line is inside `find … -exec find … -exec …`: each
    /// level is read once for every place the one outside it searches.
    pub(in crate::unit) find_exec: usize,
}

impl Depth {
    /// Whether what the line does here is surely done, for the rest of the line.
    ///
    /// It is not when it is on the right side of `&&` or `||`. Nor is it in a
    /// branch, a loop, a function body, a subshell or a command of its own. A
    /// value it sets here takes the place of the ones before it. Any other is
    /// one more the variable may hold. A declaration that may fail is not sure
    /// either. Nor is a statement whose redirect may fail (see
    /// [`Depth::failing`]). The variable then holds what it did.
    pub(crate) fn sure(&self) -> bool {
        self.branches == 0
            && self.subshell == 0
            && self.bodies == 0
            && self.repeats == 0
            && self.failing == 0
    }

    /// Go `count` levels deeper into places that may not run: a side of `&&` or `||`, a branch, a loop, a function body or a background command.
    pub(crate) fn enter_branches(&mut self, count: usize) {
        self.branches += count;
    }

    /// Come back out of `count` levels of what [`Self::enter_branches`] went into.
    pub(crate) fn leave_branches(&mut self, count: usize) {
        self.branches -= count;
    }

    /// Go `count` levels deeper into branches that are an `if true; then …; fi`.
    pub(crate) fn enter_always_taken(&mut self, count: usize) {
        self.always_taken += count;
    }

    /// Come back out of `count` levels of what [`Self::enter_always_taken`] went into.
    pub(crate) fn leave_always_taken(&mut self, count: usize) {
        self.always_taken -= count;
    }

    /// Go `count` levels deeper into function bodies or loops, whose commands may run after the line turned an option on.
    pub(crate) fn enter_bodies(&mut self, count: usize) {
        self.bodies += count;
    }

    /// Come back out of `count` levels of what [`Self::enter_bodies`] went into.
    pub(crate) fn leave_bodies(&mut self, count: usize) {
        self.bodies -= count;
    }

    /// Go `count` levels deeper into loops or function bodies, whose commands run again with other values.
    pub(crate) fn enter_repeats(&mut self, count: usize) {
        self.repeats += count;
    }

    /// Come back out of `count` levels of what [`Self::enter_repeats`] went into.
    pub(crate) fn leave_repeats(&mut self, count: usize) {
        self.repeats -= count;
    }

    /// Go `count` levels deeper into scripts handed to a shell with piped input.
    pub(crate) fn enter_piped_input(&mut self, count: usize) {
        self.inherits_input += count;
    }

    /// Come back out of `count` levels of what [`Self::enter_piped_input`] went into.
    pub(crate) fn leave_piped_input(&mut self, count: usize) {
        self.inherits_input -= count;
    }

    /// Go `count` levels deeper into places whose function definitions do not reach the rest of the line.
    pub(crate) fn enter_subshells(&mut self, count: usize) {
        self.subshell += count;
    }

    /// Come back out of `count` levels of what [`Self::enter_subshells`] went into.
    pub(crate) fn leave_subshells(&mut self, count: usize) {
        self.subshell -= count;
    }

    /// Go `count` levels deeper into statements or declarations that may fail.
    pub(crate) fn enter_failing(&mut self, count: usize) {
        self.failing += count;
    }

    /// Come back out of `count` levels of what [`Self::enter_failing`] went into.
    pub(crate) fn leave_failing(&mut self, count: usize) {
        self.failing -= count;
    }

    /// Go `count` levels deeper into levels of `find … -exec find …`.
    pub(crate) fn enter_find_execs(&mut self, count: usize) {
        self.find_exec += count;
    }

    /// Come back out of `count` levels of what [`Self::enter_find_execs`] went into.
    pub(crate) fn leave_find_execs(&mut self, count: usize) {
        self.find_exec -= count;
    }

    /// Whether the line is in no branch, loop or subshell: what it does here
    /// it does once, in this shell, and it replaces what came before.
    pub(crate) fn runs_once_here(&self) -> bool {
        self.branches == 0 && self.repeats == 0 && self.subshell == 0
    }

    /// Whether the line is inside a script handed to a shell with piped input.
    pub(crate) fn inherits_input(&self) -> bool {
        self.inherits_input > 0
    }

    /// How many levels of `find … -exec find …` the line is inside.
    pub(crate) fn find_execs(&self) -> usize {
        self.find_exec
    }

    /// Whether a node at `level` of its own script is past the line's budget
    /// of tree levels, counted with the levels of the scripts above it.
    pub(crate) fn too_deep_at(&self, level: usize) -> bool {
        level + self.tree_base > MAX_TREE_DEPTH
    }

    /// The tree levels above the node being read, in every script.
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code asks")
    )]
    pub(crate) fn levels_above(&self) -> usize {
        self.tree_base + self.tree_level
    }

    /// Note that the node being read is at `level` of its own script, and
    /// give back the level it replaces, for [`Self::back_to_tree_level`].
    pub(crate) fn enter_tree_level(&mut self, level: usize) -> usize {
        std::mem::replace(&mut self.tree_level, level)
    }

    /// Go back to `level`, the level [`Self::enter_tree_level`] gave back.
    pub(crate) fn back_to_tree_level(&mut self, level: usize) {
        self.tree_level = level;
    }
}
