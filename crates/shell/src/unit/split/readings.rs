//! Which reading of a command the units being added are: as written, with its
//! brace lists spelled out, or with the values of variables.

use std::collections::HashSet;

/// Which reading of a command the units being added are: as written, with its
/// brace lists spelled out, or with the values of variables.
#[derive(Debug, Default)]
pub(crate) struct Readings {
    /// Whether the units being added are the reading of a command with the
    /// words the shell makes of its brace lists, besides the one as the line
    /// writes it.
    pub(crate) spelled: bool,
    /// Whether the units being added are the reading of a command with the
    /// values the line gives the variables it expands in place of them,
    /// besides the one as the line writes it (and a spelled one too): what
    /// changes the line or a variable is not read twice, and says nothing.
    pub(crate) valued: bool,
    /// Whether the other folder the line may be in, since the last `cd` it
    /// made, is only the one the command as written leads to: a reading with
    /// a value of a `cd` that has no other reason to leave the line where it
    /// was.
    pub(in crate::unit) valued_other: bool,
    /// The units the line may be in another folder for, only because of that
    /// (see [`Readings::valued_other`]), by their place in `units`: a finding
    /// from there does not say a `cd` failed or did not run.
    pub(crate) valued_others: HashSet<usize>,
}
