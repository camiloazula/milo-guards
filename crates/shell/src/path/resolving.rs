//! Resolving a path text against the working folder into the path it names.

use std::path::PathBuf;

use milo_guards_core::Spelling;

use super::{
    brace_list, device, flavour, in_temp, is_device, start, within, Dots, Linked, PathStart,
    ShellResolver,
};
use crate::arg::Arg;
use crate::Shell;

impl ShellResolver {
    /// Returns the absolute path `text` names, by its spelling.
    ///
    /// The path `text` is already joined to where an earlier `cd` moved. Its
    /// `~` and `..` are applied, and the working folder goes in front of a
    /// relative one. Nothing is read from the disk. The answer is `None` for
    /// what is not a place on a disk:
    ///
    /// - a device;
    /// - a PowerShell drive that is not a disk (`HKLM:`, `Env:`);
    /// - a path on another drive's own working folder;
    /// - what cannot be spelled out (`~user`).
    pub(crate) fn absolute(&self, text: &str, shell: Shell) -> Option<PathBuf> {
        self.absolute_with(text, shell, Dots::Applied)
    }

    /// Returns the absolute path the system opens for `text`.
    ///
    /// It is as [`absolute`](Self::absolute), but every `..` stays where it was
    /// written. The system applies it after the link before it (core's
    /// `ShellResolver::opened`).
    pub(crate) fn opened_path(&self, text: &str, shell: Shell) -> Option<PathBuf> {
        self.absolute_with(text, shell, Dots::Kept)
    }

    /// Returns the absolute path for `text`, with each `..` handled as `dots` sets.
    pub(super) fn absolute_with(&self, text: &str, shell: Shell, dots: Dots) -> Option<PathBuf> {
        let (text, shell) = self.respelled(text, shell);
        let text = &*text;
        if brace_list(text)
            || device(text, shell).is_some()
            || self.made_drive(text, shell).is_some()
        {
            return None;
        }
        let flavour = flavour(shell);
        let make = |spelling| match dots {
            Dots::Applied => self.core.absolute(spelling, flavour),
            Dots::Kept => self.core.opened(spelling, flavour),
        };
        // `FileSystem::C:\x` is the provider's own path to `C:\x`.
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider
                    .eq_ignore_ascii_case("filesystem")
                    .then(|| self.absolute_with(rest, shell, dots))
                    .flatten();
            }
        }
        match start(text, shell) {
            PathStart::Plain => make(Spelling::Plain(text)),
            PathStart::Home(rest) => make(Spelling::Home(rest)),
            PathStart::Temp(rest) => make(Spelling::Home(&in_temp(rest))),
            // cmd's working folder for that drive is not shown.
            PathStart::DriveRelative(..) if shell == Shell::Cmd => None,
            PathStart::DriveRelative(letter, rest) => self
                .on_cwd_drive(letter, rest)
                .and_then(|rest| make(Spelling::Plain(rest))),
            PathStart::Provider(..) | PathStart::Unknown => None,
        }
    }

    /// Whether `arg`, written from `dir`, is a file that cannot be placed.
    ///
    /// Such a file is not a device. It is unknown by itself, or by where `dir`
    /// moved to.
    pub(crate) fn unplaced(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> bool {
        let (joined, shell) = self.read_from(dir, arg, shell);
        if is_device(arg, shell) {
            return false;
        }
        joined.is_unknown()
    }

    /// Whether a link the caller names has a wildcard or a brace in its name.
    ///
    /// A word that spells one is then that name.
    pub(crate) fn wild_links(&self) -> bool {
        self.linked == Linked::Wild
    }

    /// Whether `arg`, written from `dir`, is lost on its way.
    ///
    /// It is lost when it goes through more links than any system follows. It
    /// is lost too through a link the caller could not read or the guard
    /// could not place, or past the work a line may spend (see
    /// [`milo_guards_core::Resolver::lost`]). A read of it is not one of a
    /// place the line shows.
    pub(crate) fn lost(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> bool {
        if self.linked == Linked::None {
            return false;
        }
        let arg = within(dir, arg, shell);
        let Some(text) = arg.known() else {
            return false;
        };
        if brace_list(text)
            || device(text, shell).is_some()
            || self.made_drive(text, shell).is_some()
        {
            return false;
        }
        let flavour = flavour(shell);
        match start(text, shell) {
            PathStart::Plain => self.core.lost(Spelling::Plain(text), flavour),
            PathStart::Home(rest) => self.core.lost(Spelling::Home(rest), flavour),
            PathStart::Temp(rest) => self.core.lost(Spelling::Home(&in_temp(rest)), flavour),
            PathStart::DriveRelative(letter, rest) => self
                .on_cwd_drive(letter, rest)
                .is_some_and(|rest| self.core.lost(Spelling::Plain(rest), flavour)),
            PathStart::Provider(..) | PathStart::Unknown => false,
        }
    }

    /// Whether `arg`, written from `dir`, names a place on another machine.
    ///
    /// Such a place is a UNC path (`\\server\share`, `//server/share`,
    /// `\\?\UNC\server\share`) in PowerShell or cmd. Reading it contacts the
    /// server, which is offered the user's credentials. It is one too in a
    /// POSIX word that is read as cmd reads it (see `ShellResolver::read_from`).
    ///
    /// The spelling is read by core's `spelling::network`.
    pub(crate) fn network(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> bool {
        let (joined, read) = self.read_from(dir, arg, shell);
        let shell = self.share_shell(arg, shell, read);
        let arg = joined;
        if shell == Shell::Posix {
            return false;
        }
        let Some(mut text) = arg.known() else {
            return false;
        };
        // `FileSystem::\\server\share`
        if shell == Shell::PowerShell {
            if let Some((provider, rest)) = text.split_once("::") {
                let provider = provider.rsplit('\\').next().unwrap_or(provider);
                if provider.eq_ignore_ascii_case("filesystem") {
                    text = rest;
                }
            }
        }
        milo_guards_core::spelling::network(text, flavour(shell))
            || (self.linked != Linked::None && self.lands_on_share(text, shell))
    }

    /// Whether a link the caller named takes `text` to another machine.
    pub(super) fn lands_on_share(&self, text: &str, shell: Shell) -> bool {
        let flavour = flavour(shell);
        match start(text, shell) {
            PathStart::Plain => self.core.lands_on_share(Spelling::Plain(text), flavour),
            PathStart::Home(rest) => self.core.lands_on_share(Spelling::Home(rest), flavour),
            _ => false,
        }
    }
}
