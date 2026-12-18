//! What the path model's tests share: the runner of its case files.
//!
//! It reads them with the format every guard shares
//! (`milo_guards_testkit::cases`).

#[path = "runner.rs"]
pub mod cases;

/// Names for the `bool` arguments of core's public functions.
#[allow(
    dead_code,
    reason = "the `cases` binary holds this module too, and uses none of these"
)]
pub(crate) mod flags {
    /// The `hidden` argument that lets a wildcard match a leading dot.
    pub(crate) const DOTGLOB_ON: bool = true;

    /// The `hidden` argument for the POSIX rule on a leading dot.
    ///
    /// Under it only a literal `.` at the start of a pattern matches one.
    pub(crate) const DOTGLOB_OFF: bool = false;

    /// The `deep` argument that reads only what a path names.
    pub(crate) const SHALLOW: bool = false;
}
