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
    /// Whether the units being added are a reading of a command with values.
    ///
    /// In that reading, the values the line gives the variables stand in
    /// place of them. It is besides the reading as the line writes it, and a
    /// spelled one too. What changes the line or a variable is not read
    /// twice, and says nothing.
    pub(crate) valued: bool,
    /// Whether the line's other folder comes only from the command as written.
    ///
    /// The other folder is the one the line may be in since its last `cd`.
    /// It counts when only the command as written leads to it. Then a
    /// reading with a value of a `cd` has no other reason to leave the line
    /// where it was.
    pub(in crate::unit) valued_other: bool,
    /// The units the line may be in another folder for, by their place in
    /// `units`.
    ///
    /// They are there only because the command as written leads to that
    /// folder (see [`Readings::valued_other`]). A finding from there does not
    /// say a `cd` failed or did not run.
    pub(crate) valued_others: HashSet<usize>,
}
