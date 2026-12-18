//! The startup files and the protected folders a path may hold.

use std::borrow::Cow;

use milo_guards_core::Spelling;

use super::{brace_list, device, flavour, in_temp, start, within, PathStart, ShellResolver};
use crate::arg::Arg;
use crate::Shell;

/// What a write to a path replaces.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Replaces {
    /// The file the path names.
    Itself,
    /// What a recursive copy to it can replace.
    ///
    /// The folders that hold a file a tool runs on its own count too.
    Below,
}

impl ShellResolver {
    /// Returns the words for `arg` when it is a file a tool runs itself.
    ///
    /// The file is in a workspace folder at any depth (`.envrc`,
    /// `.github/workflows/ci.yml`). With `Replaces::Below`, it is one a
    /// recursive copy to `arg` can replace. So a folder that holds one counts
    /// too (`.github`). The answer is `None` for any other path. It is `None`
    /// too for one the shell reads another way: a brace list, a device, a
    /// registry or other provider path.
    pub(crate) fn startup(
        &self,
        arg: &Arg,
        shell: Shell,
        dotglob: bool,
        replaces: Replaces,
    ) -> Option<Cow<'static, str>> {
        let text = arg.known()?;
        self.startup_of(text, self.spelling_shell(text, shell), dotglob, replaces)
    }

    pub(super) fn startup_of(
        &self,
        text: &str,
        shell: Shell,
        dotglob: bool,
        replaces: Replaces,
    ) -> Option<Cow<'static, str>> {
        if brace_list(text)
            || device(text, shell).is_some()
            || self.made_drive(text, shell).is_some()
        {
            return None;
        }
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider
                    .eq_ignore_ascii_case("filesystem")
                    .then(|| self.startup_of(rest, shell, dotglob, replaces))
                    .flatten();
            }
        }
        let flavour = flavour(shell);
        let ask = |spelling| {
            if replaces == Replaces::Below {
                self.core.startup_below(spelling, flavour, dotglob)
            } else {
                self.core.startup(spelling, flavour, dotglob)
            }
        };
        match start(text, shell) {
            PathStart::Plain => ask(Spelling::Plain(text)),
            PathStart::Home(rest) => ask(Spelling::Home(rest)),
            PathStart::Temp(rest) => ask(Spelling::Home(&in_temp(rest))),
            PathStart::DriveRelative(letter, rest) => {
                ask(Spelling::Plain(self.on_cwd_drive(letter, rest)?))
            }
            PathStart::Provider(..) | PathStart::Unknown => None,
        }
    }

    /// Returns the caller's words for a protected path a program can reach in `arg`.
    ///
    /// The program picks the files it changes in the folder `arg` itself: a
    /// search, a patch, an archive or a recursive copy. It runs from `dir`.
    /// The protected path is one the folder is, is under or holds, whatever
    /// else the folder is (see `ShellResolver::holds_protected`).
    ///
    /// The answer is `None` for a dynamic folder. It is `None` too for one the
    /// shell reads another way: a brace list, a device, a registry or other
    /// provider path. That folder's own place tells what it is.
    pub(crate) fn holds_protected(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        dotglob: bool,
    ) -> Option<Cow<'static, str>> {
        let shell = self.spelling_shell_of(dir, arg, shell);
        self.holds_protected_of(within(dir, arg, shell).known()?, shell, dotglob)
    }

    /// Returns the words of a protected path a program can reach in a dynamic
    /// folder.
    ///
    /// The program changes files in that folder (see
    /// `ShellResolver::any_protected`).
    pub(crate) fn any_protected(&self) -> Option<Cow<'static, str>> {
        self.core.any_protected()
    }

    /// Returns the workspace folder that holds `arg`, run from `dir`, or is it.
    ///
    /// The folder is the top of the work tree git works at from there (see
    /// `ShellResolver::workspace_of`). The answer is `None` when it is in none,
    /// or is dynamic.
    pub(crate) fn workspace_of(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> Option<Arg> {
        let shell = self.spelling_shell_of(dir, arg, shell);
        let absolute = self.absolute(within(dir, arg, shell).known()?, shell)?;
        let text = absolute.to_string_lossy();
        let top = self
            .core
            .workspace_of(Spelling::Plain(&text), flavour(shell))?;
        Some(Arg::Known(top.to_string_lossy().into_owned()))
    }

    /// Whether `arg`, run from `dir`, is the config of a workspace's own
    /// repository.
    ///
    /// An example is `/home/me/work/repo/.git/config`. `git config --file`
    /// writes it as `--local` does.
    pub(crate) fn workspace_git_config(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> bool {
        let Some(top) = self.workspace_of(dir, arg, shell) else {
            return false;
        };
        let config = Arg::Known(".git/config".to_string());
        let shell = self.spelling_shell_of(dir, arg, shell);
        let own = within(Some(&top), &config, shell);
        match (within(dir, arg, shell).known(), own.known()) {
            (Some(text), Some(own)) => {
                let path = self.absolute(text, shell);
                path.is_some() && path == self.absolute(own, shell)
            }
            _ => false,
        }
    }

    pub(super) fn holds_protected_of(
        &self,
        text: &str,
        shell: Shell,
        dotglob: bool,
    ) -> Option<Cow<'static, str>> {
        self.holds_protected_picked(text, self.spelling_shell(text, shell), dotglob, None)
    }

    /// Tells whether a search's pick holds a protected path, as
    /// [`Self::holds_protected_of`] does.
    ///
    /// `picks` is as for [`place_picked`](Self::place_picked).
    pub(super) fn holds_protected_picked(
        &self,
        text: &str,
        shell: Shell,
        dotglob: bool,
        picks: Option<&dyn Fn(&str) -> bool>,
    ) -> Option<Cow<'static, str>> {
        if brace_list(text)
            || device(text, shell).is_some()
            || self.made_drive(text, shell).is_some()
        {
            return None;
        }
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider
                    .eq_ignore_ascii_case("filesystem")
                    .then(|| self.holds_protected_picked(rest, shell, dotglob, picks))
                    .flatten();
            }
        }
        let flavour = flavour(shell);
        let ask = |spelling| match picks {
            Some(picks) => self
                .core
                .holds_protected_picked(spelling, flavour, dotglob, picks),
            None => self.core.holds_protected(spelling, flavour, dotglob),
        };
        match start(text, shell) {
            PathStart::Plain => ask(Spelling::Plain(text)),
            PathStart::Home(rest) => ask(Spelling::Home(rest)),
            PathStart::Temp(rest) => ask(Spelling::Home(&in_temp(rest))),
            PathStart::DriveRelative(letter, rest) => {
                ask(Spelling::Plain(self.on_cwd_drive(letter, rest)?))
            }
            PathStart::Provider(..) | PathStart::Unknown => None,
        }
    }
}
