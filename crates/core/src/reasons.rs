//! The reasons, and the ways out, that the shell guard and the script guard
//! say in the same words.
//!
//! For the guards' own use: not covered by semver, and a caller should not
//! compare a reason with these. They are sentence parts, not a list of
//! answers.
//!
//! The script guard judges the code a shell line would give an interpreter,
//! with the shell guard's rule names and reasons. So a caller sees one
//! answer for `python3 -c '...'` and for the same code handed to the script
//! guard.
//! Each guard takes the words from here, so the two cannot drift apart.
//!
//! A reason is a few plain words a permission prompt can show, after a verb
//! that fits (`runs code the guard does not read`). A way out (`instead`) has
//! the same voice, and starts with a verb that tells what to do.

/// Why code the guard reads in part is `unknown`.
pub const UNREAD_FULLY: &str = "runs code the guard does not read fully";

/// Why code the reader does not follow is `unknown`.
pub const UNREAD: &str = "runs code the guard does not read";

/// Why a program started with an environment the code sets is `unknown`.
pub const ENVIRONED: &str = "starts a program with an environment set in the code";

/// Why a read of a file is `unknown`: the path is only known when the code
/// runs, or in part, or cannot be placed.
pub const PARTIAL: &str = "opens a file whose path is only known when the code runs";

/// Why a read of a path is `unknown` when the path cannot be followed.
///
/// That is when it goes through more links than any system follows, or a
/// link the caller could not read. It is also when it goes past the work one
/// call may spend.
pub const LOST: &str = "reads a path only known when it runs";

/// Why a path handed to a call the reader does not know is `unknown`.
pub const HANDED: &str = "gives a path to a call the guard does not read";

/// Why a path that counts from a directory only known when the code runs is
/// `unknown`.
pub const UNPLACED_READ: &str = "opens a file from a directory only known when the code runs";

/// Why a program started with a word only known when the code runs, or known
/// in part, is `unknown`.
pub const UNKNOWN_WORD: &str = "runs a program with an argument only known when the code runs";

/// Why a program or a script run from a directory only known when the code
/// runs is `unknown`.
pub const UNPLACED_RUN: &str = "runs from a directory only known when the code runs";

/// What the reason of a finding judged from a directory the code was in
/// before a move that may have failed ends with.
pub const MOVED_OFF: &str = " if a cd before it failed or did not run";

/// What a delete beyond the workspace may do instead.
pub const DELETE_INSIDE: &str = "delete inside the workspace, or ask the user";

/// What code that runs code it downloads may do instead.
pub const DOWNLOAD_FIRST: &str = "download the code to a file and read it first";

/// Why code that runs code it downloads is risky.
pub const RUNS_DOWNLOADED: &str = "runs code it downloads";

/// Why code that loads code from a file beyond the workspace is `unknown`.
pub const LOADS_OUTSIDE: &str = "loads code from outside the workspace";

/// Why a script only known when it runs is `unknown`.
pub const UNSEEN_SCRIPT: &str = "runs a script only known when it runs";

/// Why a program only known when it runs is `unknown`.
pub const UNSEEN_PROGRAM: &str = "runs a program only known when it runs";

/// Why a line or code too long to read is `unreadable`.
pub const TOO_LONG: &str = "is too long to read";

/// Why a line or code that takes more work than the guard spends is
/// `unreadable`.
pub const TAKES_TOO_LONG: &str = "takes too long to read";

/// Why a line or code nested past what the guard reads is `unreadable`.
pub const TOO_DEEP: &str = "nests too deeply to read";

/// Why a write over a disk device wipes it.
pub const WRITES_OVER_DISK: &str = "writes over a disk";

/// What a change of the owner of a path says, before the path's words.
pub const CHANGES_OWNER: &str = "changes the owner of";

/// What a change of the mode of a path says, before the path's words.
pub const CHANGES_PERMISSIONS: &str = "changes permissions of";

/// Why a mode that lets everyone change a path is risky.
pub const EVERYONE_CHANGES: &str = "lets everyone change it";

/// The words of a raw disk, as a reason follows a verb with them.
pub const A_DISK_AND_ITS_KEYS: &str = "a disk, and every key on it";
