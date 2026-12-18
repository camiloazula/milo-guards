//! PowerShell's location stacks, as the line leaves them.

use crate::unit::cd_target::Dir;

/// PowerShell's location stacks as the line leaves them.
///
/// `Push-Location` saves where the line is on a stack. `Pop-Location` goes
/// back to the last folder saved there.
///
/// Only a step the line is certain to take, in order, is kept. A step may
/// not run, or may run again, when it is in one of these:
/// - a branch, a loop or a function body;
/// - the right side of `&&` or `||`;
/// - an action that runs later;
/// - a command behind a wrapper.
///
/// After such a step every stack holds what is dynamic. A stack the line did
/// not fill held what the session had before the line, which the line does not
/// show.
#[derive(Debug, Clone, Default)]
pub(crate) struct LocationStacks {
    /// Each stack the line saved a folder on, by name in lower case.
    ///
    /// Each comes with the folders saved, the last on top.
    pub(in crate::unit::split) by_name: Vec<(String, Vec<Saved>)>,
    /// The stack `Push-Location` and `Pop-Location` use when not given one,
    /// which `Set-Location -StackName` picks.
    pub(in crate::unit::split) default: Stack,
    /// Whether a step the line may or may not have taken came before.
    ///
    /// No stack can be read then.
    pub(in crate::unit::split) lost: bool,
}

/// The stack the location cmdlets use when not given one.
#[derive(Debug, Clone, Default)]
pub(crate) enum Stack {
    /// The session's own, named `default`.
    #[default]
    Session,
    /// One the line picked, by name in lower case.
    Named(String),
    /// One that is dynamic.
    Unknown,
}

/// Where the line was when `Push-Location` saved it, which a `Pop-Location`
/// goes back to.
#[derive(Debug, Clone)]
pub(crate) struct Saved {
    pub(in crate::unit::split) dir: Dir,
    pub(in crate::unit::split) dir_code: bool,
    pub(in crate::unit::split) elsewhere: Vec<Dir>,
    pub(in crate::unit::split) stayed: Vec<Dir>,
}
