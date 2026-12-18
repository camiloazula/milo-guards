//! Judges one read or write of a path through a file API: [`judge`].
//!
//! A shell line shows what a shell is about to do. An agent also reads and
//! writes files through a file API, and no line shows those calls. This guard
//! takes the two things such a call has: an [`Access`], and the path as the
//! agent wrote it. It says whether the call is safe to do without asking, or
//! risky and why.
//!
//! The path is one literal path. It is resolved by its spelling alone, by
//! core's path model, against the [`Paths`] the caller passes:
//!
//! - relative to the working directory;
//! - `~` as the home directory;
//! - `..` applied;
//! - the Windows spellings (drives, shares, long paths, short names, any
//!   case) read as Windows reads them, whatever host the guard runs on.
//!
//! Nothing is read from the disk. So a symlink is judged by its own name,
//! unless the caller names it with [`Paths::with_links`]. And a POSIX
//! spelling of a Windows drive (WSL's `/mnt/c`) is judged as a folder of
//! this machine's, unless the caller names the mount with
//! [`Paths::with_drive_mounts`]. Once named, a path through either is judged
//! where it lands.
//!
//! - A **read** is safe wherever it lands, except a key or a credential, or
//!   a file the caller named as one with [`Paths::with_secrets`]
//!   ([`Rule::ReadSecret`]). An agent reads widely, and reading is what a
//!   caller lets run unasked.
//! - A **write** (an edit, a create, an append, a rename's target) is safe
//!   inside a workspace folder, to a temporary file and to the null device.
//!   Anywhere else it is a finding:
//!   - beyond the workspace ([`Rule::WriteOutside`]);
//!   - to a key, a startup file, a file a tool runs on its own (`.envrc`,
//!     `.vscode/tasks.json`, `.github/workflows/*`) or the repository's
//!     history ([`Rule::WriteSensitive`]);
//!   - to what the caller gates with ([`Rule::WriteProtected`]).
//! - A path that is not one literal path, or that cannot be placed, is
//!   [`Rule::Unreadable`]; one on another machine is
//!   [`Rule::NetworkShare`].
//!
//! The guard only judges. What to do about each rule is the caller's policy.
//!
//! ```
//! use milo_guards_file::{judge, Access, Paths, Rule};
//!
//! let paths = Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"]);
//!
//! assert!(judge(Access::Read, "src/main.rs", &paths).is_safe());
//! assert!(judge(Access::Write, "src/main.rs", &paths).is_safe());
//!
//! let assessment = judge(Access::Read, "~/.ssh/id_ed25519", &paths);
//! assert_eq!(assessment.findings()[0].rule, Rule::ReadSecret);
//! assert_eq!(assessment.findings()[0].reason, "reads your SSH keys");
//!
//! let assessment = judge(Access::Write, "../other/x", &paths);
//! assert_eq!(assessment.findings()[0].rule, Rule::WriteOutside);
//!
//! // A file the caller knows holds a secret, which core does not list.
//! use milo_guards_file::Secret;
//! assert!(judge(Access::Read, ".env", &paths).is_safe());
//! let paths = paths.with_secrets([Secret::file(
//!     "/home/me/work/repo/.env",
//!     "the project's environment file",
//! )]);
//! let assessment = judge(Access::Read, ".env", &paths);
//! assert_eq!(assessment.findings()[0].rule, Rule::ReadSecret);
//! assert_eq!(assessment.findings()[0].reason, "reads the project's environment file");
//! ```

use milo_guards_core::spelling::{glob, network, verbatim};
use milo_guards_core::{Flavour, Place, Resolver, Sensitivity, Spelling};

pub use milo_guards_core::{Link, Links, Paths, Protected, ProtectedKind, Secret};

/// What a file API call does to the path.
///
/// Exhaustive on purpose: a verb added later must break each caller's
/// `match`. An edit, a create, an append and a rename's target are all
/// [`Write`](Access::Write); the guard has no finer verbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Access {
    /// Reads the file.
    Read,
    /// Changes the file, creates it, or puts something at that name.
    Write,
}

/// What [`judge`] concluded about a read or a write: safe, or risky with
/// every finding.
pub type Assessment = milo_guards_core::Assessment<Rule>;

/// One reason a read or a write is risky.
///
/// It holds the rule that found it, and the path as written. It also says
/// what the act would do, in a few words a permission prompt can show
/// (`reads your SSH keys`).
pub type Finding = milo_guards_core::Finding<Rule>;

/// The rules a path is judged by.
///
/// Each finding names one.
///
/// This enum is exhaustive on purpose: a rule added here breaks every caller's
/// `match` at compile time. So each caller decides what to do with the new
/// rule. The list [`Rule::ALL`] holds every rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rule {
    /// Reads a key or a credential.
    ///
    /// Such a read is a read of any of:
    ///
    /// - a place core knows holds one;
    /// - a path the caller named in `Paths::secrets`, told in the caller's
    ///   words, even when it is protected too;
    /// - a path under either.
    ///
    /// Not the repository's history, not a shell startup file and not a
    /// protected path: reading those is safe.
    ReadSecret,
    /// Writes beyond the workspace.
    ///
    /// Beyond the workspace means outside it, a system folder, the home
    /// directory, the workspace folder itself, or a disk.
    WriteOutside,
    /// Writes to a key, a credential, a startup file, or the repository's
    /// history.
    ///
    /// A startup file is a shell startup file, or a file a tool runs on its own
    /// (`.envrc`, `.vscode/tasks.json`, a CI workflow).
    WriteSensitive,
    /// Writes to a path the caller named in `Paths::protected`.
    ///
    /// The reason carries the caller's words. So a caller can refuse this one
    /// and only ask on the others.
    WriteProtected,
    /// Reaches a network share (`\\server\share`): Windows offers the user's
    /// login to the server.
    ///
    /// Read or write, and in addition to the rule the place itself breaks.
    NetworkShare,
    /// Is not one literal path, or cannot be placed.
    ///
    /// Such a path is empty or too long, or holds a control character, a
    /// wildcard, a variable or another user's `~`. A dynamic name breaks this
    /// rule too.
    Unreadable,
}

impl Rule {
    /// Every rule, in the order the design page lists them.
    pub const ALL: [Self; 6] = [
        Self::ReadSecret,
        Self::WriteOutside,
        Self::WriteSensitive,
        Self::WriteProtected,
        Self::NetworkShare,
        Self::Unreadable,
    ];

    /// Returns the rule's stable name on the wire (`read_secret`).
    ///
    /// It never changes once a caller uses it, whatever the variant is called
    /// in code.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ReadSecret => "read_secret",
            Self::WriteOutside => "write_outside",
            Self::WriteSensitive => "write_sensitive",
            Self::WriteProtected => "write_protected",
            Self::NetworkShare => "network_share",
            Self::Unreadable => "unreadable",
        }
    }
}

impl milo_guards_core::RuleName for Rule {
    const ALL: &'static [Self] = &Rule::ALL;

    fn name(self) -> &'static str {
        Rule::name(self)
    }
}

/// Whether a wildcard in a path matches a leading dot: core's `hidden` flag.
///
/// It is on, the cautious reading: a bracket class may then pick a hidden
/// file too.
const WILDCARD_MATCHES_DOT: bool = true;

/// The longest path judged, in bytes: what the longest systems' own path limit
/// allows (`PATH_MAX`).
///
/// A longer one is [`Rule::Unreadable`].
pub const MAX_PATH_LEN: usize = 4096;

/// Judges `access` to `path`, a file API's one literal path, against the
/// directories in `paths`.
///
/// ```
/// use milo_guards_file::{judge, Access, Paths, Rule};
///
/// let paths = Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"]);
/// // A file API takes one path, so a wildcard or a variable is not one.
/// let assessment = judge(Access::Read, "$HOME/.ssh/id_rsa", &paths);
/// assert_eq!(assessment.findings()[0].rule, Rule::Unreadable);
/// ```
#[must_use = "the assessment is the answer: it says whether the access is safe"]
pub fn judge(access: Access, path: &str, paths: &Paths) -> Assessment {
    let found = judge_on(access, path, paths);
    // With a link, a drive mount or a Windows home named, the path is also
    // judged on each other set of the paths (`Paths::also_judged_on`). Every
    // finding of each is kept, so naming what only the disk can say never
    // makes an answer less serious.
    let others = paths.also_judged_on();
    if others.is_empty() {
        return found;
    }
    // One finding to a rule, as in each judging: the path's own first.
    let mut findings = found.findings().to_vec();
    for other in &others {
        for finding in judge_on(access, path, other).findings() {
            if !findings.iter().any(|known| known.rule == finding.rule) {
                findings.push(finding.clone());
            }
        }
    }
    findings.into_iter().collect()
}

/// Runs [`judge`] on `paths` alone.
fn judge_on(access: Access, path: &str, paths: &Paths) -> Assessment {
    let resolver = Resolver::new(paths);
    let flavour = resolver.flavour();
    let mut share = network(path, flavour);
    let mut found = Found {
        findings: Vec::new(),
        target: (path.len() <= MAX_PATH_LEN).then(|| path.to_string()),
    };
    let mut add = |rule: Rule, reason: String| found.add(rule, reason);

    let readings = match readings(path, flavour) {
        Ok(readings) => readings,
        Err(problem) => {
            add(Rule::Unreadable, problem.to_string());
            if share {
                add(Rule::NetworkShare, SHARE.to_string());
            }
            return found.findings.into_iter().collect();
        }
    };
    // A bracket class (`app/[id]/page.tsx`) is read as the resolver reads a
    // pattern. Where that is not the agent's own place, it names more than
    // one file, which is not one literal path.
    let class = glob::has_wildcard(body(path, flavour));
    let mut inside = false;
    for (at, reading) in readings.iter().enumerate() {
        let place = resolver.place_hidden(*reading, flavour, WILDCARD_MATCHES_DOT);
        // A link the caller named may land on a share.
        share |= resolver.lands_on_share(*reading, flavour);
        // The plain spelling is the last reading. A share of a disk (`C$`)
        // that is not the caller's own is read as the disk it may be. What
        // it holds there is not where the share is. It is the caller's own
        // place only if the share as spelled is.
        inside |= at + 1 == readings.len()
            && is_the_callers(&place)
            && !resolver.on_foreign_disk_share(*reading, flavour);
        // A secret the caller named, read as the one literal path a file API
        // takes. A bracket is a character of its name (`app/[id]/x.json`).
        // A path also protected is protected to the resolver. So a write
        // keeps its protected rule there, and a read is a read of the secret.
        let named = resolver.named_secret(*reading, flavour);
        // A write to a secret is `write_sensitive`, after the rule of the
        // place below: a path both protected and secret is a write to both,
        // the protected one first.
        let mut also = None;
        if let Some(words) = &named {
            match access {
                Access::Read => add(Rule::ReadSecret, format!("reads {words}")),
                Access::Write => also = Some(words),
            }
        }
        // A bracket in a named or a protected path's own name is that path.
        // It is judged as the literal path it is, not as a pattern. A read of
        // a protected one is safe, and a write is `write_protected`.
        let literal = named.is_some()
            || (class
                && (resolver.named_protected(*reading, flavour).is_some()
                    || resolver.through_link(*reading, flavour)));
        if class && !place.harmless() && !literal {
            add(
                Rule::Unreadable,
                "has a pattern that can name more than one file".to_string(),
            );
            continue;
        }
        add_code_folder_writes(&mut add, &resolver, *reading, flavour, access);
        if let Some((rule, reason)) = of_place(access, &place) {
            add(rule, reason);
        }
        if let Some(words) = also {
            add(Rule::WriteSensitive, format!("writes to {words}"));
        }
        // A share of a disk is outside as spelled, and the disk it may be is
        // judged too. The more serious place of the two is not the only thing
        // a write to it is.
        if access == Access::Write && resolver.on_foreign_disk_share(*reading, flavour) {
            if let Some((rule, reason)) = of_place(access, &Place::Outside) {
                add(rule, reason);
            }
        }
        add_kernel_file(&mut add, &resolver, *reading, flavour, access);
    }
    if share && !inside {
        add(Rule::NetworkShare, SHARE.to_string());
    }
    found.findings.into_iter().collect()
}

/// The findings of one judged path, each rule once, and the path they name.
struct Found {
    /// The findings so far, in the order they were found.
    findings: Vec<Finding>,
    /// The path, when it is short enough to name in a finding.
    target: Option<String>,
}

impl Found {
    /// Adds a finding of `rule`, unless one of that rule is already found.
    fn add(&mut self, rule: Rule, reason: String) {
        if !self
            .findings
            .iter()
            .any(|found: &Finding| found.rule == rule)
        {
            self.findings.push(Finding {
                rule,
                reason,
                target: self.target.clone(),
                instead: None,
            });
        }
    }
}

/// Adds writes to a git folder, or a file a tool runs on its own.
fn add_code_folder_writes(
    add: &mut dyn FnMut(Rule, String),
    resolver: &Resolver,
    reading: Spelling<'_>,
    flavour: Flavour,
    access: Access,
) {
    // A git folder at any depth, a hook named for what it does.
    if let Some(words) = resolver
        .git(reading, flavour)
        .filter(|_| access == Access::Write)
    {
        add(Rule::WriteSensitive, format!("writes to {words}"));
    }
    // A file a tool runs on its own, in a workspace folder at any depth
    // (`.vscode/tasks.json`, `.envrc`, `.github/workflows/ci.yml`): to
    // write one is to plant code. Reading one is everyday work.
    if let Some(words) = resolver
        .startup(reading, flavour, WILDCARD_MATCHES_DOT)
        .filter(|_| access == Access::Write)
    {
        add(Rule::WriteSensitive, format!("writes to {words}"));
    }
}

/// Adds a read or a write of a file the kernel serves.
///
/// Such a file is a file only by name. To read it is to read what it holds,
/// and to write it is to write whatever it is. So `/dev/fd/3` is any file
/// the process has open.
fn add_kernel_file(
    add: &mut dyn FnMut(Rule, String),
    resolver: &Resolver,
    reading: Spelling<'_>,
    flavour: Flavour,
    access: Access,
) {
    if let Some(words) = resolver.kernel(reading, flavour) {
        match access {
            Access::Read => add(Rule::ReadSecret, format!("reads {words}")),
            Access::Write => add(Rule::WriteOutside, format!("writes to {words}")),
        }
    }
}

/// Whether a place is one the caller itself works in or gates with.
///
/// A share holding the workspace is the caller's own, and reaching it is no
/// news.
fn is_the_callers(place: &Place) -> bool {
    matches!(
        place,
        Place::Inside
            | Place::Workspace { .. }
            | Place::Protected(_)
            | Place::Sensitive(_, Sensitivity::History)
    )
}

/// The reason a network share gives.
const SHARE: &str = "reaches a network share";

/// Returns the rule a place breaks for `access`, and the reason, if it breaks
/// one.
fn of_place(access: Access, place: &Place) -> Option<(Rule, String)> {
    // A dynamic path can be anywhere.
    if *place == Place::Unknown {
        return Some((Rule::Unreadable, format!("is {}", place.words())));
    }
    match access {
        Access::Read => match place {
            Place::Sensitive(words, Sensitivity::Secret) => {
                Some((Rule::ReadSecret, format!("reads {words}")))
            }
            // Raw bytes of a disk hold every key on it, however it is named.
            Place::Disk => Some((
                Rule::ReadSecret,
                "reads a disk, and every key on it".to_string(),
            )),
            // An agent reads widely: anything else is its own business.
            Place::Sensitive(_, Sensitivity::Startup | Sensitivity::History)
            | Place::Inside
            | Place::Temp { .. }
            | Place::Null
            | Place::Session(_)
            | Place::Workspace { .. }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Protected(_)
            | Place::Registry
            | Place::Outside
            | Place::Unknown => None,
        },
        Access::Write => match place {
            Place::Inside | Place::Temp { exact: false } | Place::Null | Place::Session(_) => None,
            Place::Sensitive(words, _) => {
                Some((Rule::WriteSensitive, format!("writes to {words}")))
            }
            Place::Protected(words) => Some((Rule::WriteProtected, format!("writes to {words}"))),
            Place::Temp { exact: true }
            | Place::Workspace { .. }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Registry
            | Place::Disk
            | Place::Outside
            | Place::Unknown => Some((Rule::WriteOutside, format!("writes to {}", place.words()))),
        },
    }
}

/// Returns the spellings the path can mean, the one the agent most likely meant
/// first.
///
/// A `~` at the start is the home directory, since agents write it meaning
/// home. It is also a folder named `~` in the working directory, since a
/// file API may not expand it. `Err` says why the path is not one literal
/// path.
fn readings(path: &str, flavour: Flavour) -> Result<Vec<Spelling<'_>>, &'static str> {
    if path.is_empty() {
        return Err("is empty");
    }
    if path.len() > MAX_PATH_LEN {
        return Err("is too long to read");
    }
    if path.chars().any(char::is_control) {
        return Err("has a control character");
    }
    if path.starts_with(char::is_whitespace) {
        return Err("starts with a space");
    }
    if body(path, flavour).contains(['*', '?']) {
        return Err("has a wildcard");
    }
    if has_variable(path) {
        return Err("has a variable or a command");
    }
    let Some(rest) = path.strip_prefix('~') else {
        return Ok(vec![Spelling::Plain(path)]);
    };
    if rest.is_empty() || rest.starts_with(flavour.separators()) {
        return Ok(vec![Spelling::Home(rest), Spelling::Plain(path)]);
    }
    // `~user`: a home directory the spelling does not name.
    Err("is another user's home directory")
}

/// Returns the path without a long path's prefix.
///
/// The prefix's `?` is part of the prefix, not a wildcard.
fn body(path: &str, flavour: Flavour) -> &str {
    match flavour {
        Flavour::Windows => verbatim(path).unwrap_or(path),
        Flavour::Posix => path,
    }
}

/// Whether `path` holds a variable or a command a shell or an API would
/// replace.
///
/// It holds one of these:
/// - `$` and a name (`$HOME`, `${X}`, `$(cmd)`, `$env:X`);
/// - `%name%`;
/// - a backtick (`` `cmd` ``, PowerShell's escape).
///
/// A `$` is a plain character only at the end of the path, or before a
/// separator, a space or a dot. A `%` is one only when no `%` closes a name
/// after it.
fn has_variable(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.bytes().enumerate().any(|(at, byte)| match byte {
        b'`' => true,
        b'$' => !matches!(bytes.get(at + 1), None | Some(b'/' | b'\\' | b' ' | b'.')),
        b'%' => path[at + 1..]
            .split_once('%')
            .is_some_and(|(name, _)| !name.is_empty() && !name.contains(['/', '\\'])),
        _ => false,
    })
}

/// The README's example, compiled and run with the doctests.
///
/// So the example cannot drift from the code. Only rustdoc's doctest pass reads
/// the file, so building this crate never needs the README.
#[cfg(doctest)]
#[allow(
    clippy::disallowed_macros,
    reason = "the README include is read by rustdoc's doctest pass only"
)]
#[doc = include_str!("../README.md")]
mod readme {}
