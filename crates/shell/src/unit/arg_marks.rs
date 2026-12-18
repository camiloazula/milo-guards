//! What the walk marks on each of a unit's arguments, beyond its text.

/// The marks the walk set on one argument of a unit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ArgMark {
    /// The argument reads as an assignment but is not written as one.
    ///
    /// The assignment is `NAME=value`. Examples are `'X'=v`, `"X"=v`, `X\=v`
    /// and `{X,Y}=v`.
    ///
    /// The shell takes such a word for the program, not for an assignment.
    /// A `time` written quoted or escaped (`'time'`, `\time`) is marked too:
    /// it is the program, not the shell's word.
    pub(crate) lookalike: bool,
    /// For a `Stop-Process`, the argument holds a `Get-Process` listing.
    ///
    /// The listing rules judge those (`-Id (Get-Process node).Id`).
    pub(crate) listed: bool,
    /// The argument goes on the comma list of the one before it.
    ///
    /// This is for a PowerShell unit the walk reads. In `Set-Content a,b x`, it
    /// is `b`.
    ///
    /// A cmdlet is handed the items of a list as one argument, which the
    /// words alone cannot show: see [`crate::unit::Unit::list`].
    pub(crate) joined: bool,
}

/// The marks of a unit's arguments, one [`ArgMark`] per argument.
///
/// Each kind of mark is set where the words are read, in step with the
/// unit's `args` then. A kind the walk did not set covers no argument. A
/// kind set before `args` changed no longer counts (see
/// [`crate::unit::Unit::lookalike`] and [`crate::unit::Unit::list`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ArgMarks {
    /// The marks, as long as the longest kind set.
    ///
    /// An argument past the arguments a kind was set for does not have that
    /// mark.
    each: Vec<ArgMark>,
    /// How many arguments the lookalike marks were set for.
    lookalikes: usize,
    /// How many arguments the listing marks were set for.
    listed: usize,
    /// How many arguments the comma-list marks were set for.
    joined: usize,
}

impl ArgMarks {
    /// Marks with only the lookalikes set, one for each argument.
    pub(crate) fn of_lookalikes(lookalikes: Vec<bool>) -> Self {
        Self::default().with_lookalikes(lookalikes)
    }

    /// Returns the marks of the argument at `at`; no mark past the last one set.
    pub(crate) fn at(&self, at: usize) -> ArgMark {
        self.each.get(at).copied().unwrap_or_default()
    }

    /// Returns the marks from the argument at `from` on.
    pub(crate) fn from(&self, from: usize) -> &[ArgMark] {
        self.each.get(from..).unwrap_or_default()
    }

    /// Returns how many arguments the lookalike marks were set for.
    pub(crate) fn lookalikes_set(&self) -> usize {
        self.lookalikes
    }

    /// Returns how many arguments the comma-list marks were set for.
    pub(crate) fn joined_set(&self) -> usize {
        self.joined
    }

    /// Returns the lookalike mark of each argument it was set for.
    pub(crate) fn lookalikes(&self) -> Vec<bool> {
        self.kind(self.lookalikes, |mark| mark.lookalike)
    }

    /// Returns these marks with the lookalikes set to `lookalikes`.
    pub(crate) fn with_lookalikes(&self, lookalikes: Vec<bool>) -> Self {
        let mut marks = self.clone();
        marks.set_lookalikes(lookalikes);
        marks
    }

    /// Sets the lookalike mark of each argument, in order.
    pub(crate) fn set_lookalikes(&mut self, lookalikes: Vec<bool>) {
        self.set(&lookalikes, |mark| &mut mark.lookalike);
        self.lookalikes = lookalikes.len();
        self.trim();
    }

    /// Sets the listing mark of each argument, in order.
    pub(crate) fn set_listed(&mut self, listed: Vec<bool>) {
        self.set(&listed, |mark| &mut mark.listed);
        self.listed = listed.len();
        self.trim();
    }

    /// Sets the comma-list mark of each argument, in order.
    pub(crate) fn set_joined(&mut self, joined: Vec<bool>) {
        self.set(&joined, |mark| &mut mark.joined);
        self.joined = joined.len();
        self.trim();
    }

    /// Returns the marks of one kind, for the `count` arguments it was set for.
    fn kind(&self, count: usize, mark: fn(&ArgMark) -> bool) -> Vec<bool> {
        self.each.iter().take(count).map(mark).collect()
    }

    /// Puts `values` in the marks of one kind, and clears that kind past them.
    fn set(&mut self, values: &[bool], mark: fn(&mut ArgMark) -> &mut bool) {
        if self.each.len() < values.len() {
            self.each.resize(values.len(), ArgMark::default());
        }
        for (at, each) in self.each.iter_mut().enumerate() {
            *mark(each) = values.get(at).copied().unwrap_or(false);
        }
    }

    /// Drops the marks past the longest kind set.
    ///
    /// So two units with the same marks compare equal.
    fn trim(&mut self) {
        let longest = self.lookalikes.max(self.listed).max(self.joined);
        self.each.truncate(longest);
    }
}
