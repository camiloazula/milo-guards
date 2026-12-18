//! The kernel's own paths and the repository's, and every location a path names.

use super::matching::same_fold;
use super::tables::{DEV_READABLE, PROC_READABLE};
use super::windows::{known_when_run, short_git, without_stream};
use super::{respell, Flavour, Loc, Resolver, Root, Spelling};

impl Resolver {
    /// Returns every location `path` names (see
    /// [`locations`](Self::locations)).
    ///
    /// It is empty when the path is dynamic (see [`place`](Self::place)).
    pub(super) fn resolved(&self, path: Spelling<'_>, flavour: Flavour) -> Vec<Loc> {
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        let streamless = without_stream(path, flavour);
        let path = streamless
            .as_deref()
            .map_or(path, |text| respell(path, text));
        if self.elsewhere(path, flavour) || known_when_run(path, flavour) {
            return Vec::new();
        }
        self.locations(path, flavour)
            .into_iter()
            .flatten()
            .collect()
    }

    /// Returns the words of what the kernel serves that `path` is, on a POSIX
    /// machine.
    ///
    /// - A device under `/dev` that is not one of the few safe to read. The
    ///   safe ones are `null`, `zero`, `random`, `urandom`, `tty`, the
    ///   standard streams `stdin`, `stdout`, `stderr`, and descriptors 0 to 2.
    /// - Anything under `/proc` that is not one of the machine's own facts
    ///   (`cpuinfo`, `meminfo`, ...). Such files hold a process's environment,
    ///   memory and command line, and its `root` and `cwd`, which lead to any
    ///   file.
    ///
    /// Names compare without case, since a Mac does not; `None` for any other
    /// path and on Windows.
    ///
    /// A guard that lets reads through uses it to refuse these: they are
    /// files only by name, and what they hold is the agent's own keys.
    #[must_use]
    pub fn kernel(&self, path: Spelling<'_>, flavour: Flavour) -> Option<&'static str> {
        if flavour != Flavour::Posix {
            return None;
        }
        self.resolved(path, flavour).iter().find_map(kernel_at)
    }

    /// Whether `path` is in a git repository's own folder, at any depth.
    ///
    /// The folder is any `.git`, not only the workspace's
    /// (`vendor/x/.git/hooks/pre-commit`). It is `Some(words)` with what a
    /// reason calls it. A hook is a program git runs later, so it is named for
    /// that. Anything else in `.git` is the repository's history. Names read as
    /// for the workspace's own `.git`: without case and, on Windows, by short
    /// name.
    #[must_use]
    pub fn git(&self, path: Spelling<'_>, flavour: Flavour) -> Option<&'static str> {
        let windows = flavour == Flavour::Windows;
        self.resolved(path, flavour)
            .iter()
            .find_map(|loc| git_at(loc, windows))
    }
}

/// Returns what [`Resolver::kernel`] says of one location.
pub(super) fn kernel_at(loc: &Loc) -> Option<&'static str> {
    if !matches!(loc.root, Root::Unix) {
        return None;
    }
    let names: Vec<&str> = loc.parts.iter().map(String::as_str).collect();
    let is = |name: &str, other: &str| name.eq_ignore_ascii_case(other);
    match names.as_slice() {
        [dev, rest @ ..] if is(dev, "dev") => {
            let readable = match rest {
                [name] => DEV_READABLE.iter().any(|ok| is(name, ok)),
                [fd, number] => is(fd, "fd") && matches!(*number, "0" | "1" | "2"),
                _ => false,
            };
            (!readable).then_some("a device file")
        }
        [proc, rest @ ..] if is(proc, "proc") => {
            let readable = matches!(rest, [name] if PROC_READABLE.iter().any(|ok| is(name, ok)));
            (!readable).then_some("the kernel's process files")
        }
        _ => None,
    }
}

/// Returns what [`Resolver::git`] says of one location.
pub(super) fn git_at(loc: &Loc, windows: bool) -> Option<&'static str> {
    let at = loc
        .parts
        .iter()
        .position(|part| same_fold(part, ".git") || (windows && short_git(part)))?;
    let hooks = loc
        .parts
        .get(at + 1)
        .is_some_and(|part| same_fold(part, "hooks"));
    Some(if hooks {
        "a git hook, which runs code"
    } else {
        "the repository's history"
    })
}
