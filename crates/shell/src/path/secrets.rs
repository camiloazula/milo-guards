//! Whether a path reaches a secret.
//!
//! The secret is a named file, a system file or one a pick may find.

use std::borrow::Cow;

use milo_guards_core::reasons::A_DISK_AND_ITS_KEYS;
use milo_guards_core::spelling::glob;
use milo_guards_core::{Place, Sensitivity, Spelling};

use super::{
    brace_list, device, flavour, in_temp, in_unknown_folders, plain_relative,
    share_on_unknown_server, start, without_streams, Clear, Hold, PathStart, ShellResolver,
    DOTGLOB_ON, SYSTEM_SECRETS,
};
use crate::arg::Arg;
use crate::Shell;

impl ShellResolver {
    /// Returns what reading `arg`, written from `dir`, exposes when it is a secret.
    ///
    /// A secret is a key or a credential, and the answer is the words for it
    /// (`your SSH keys`). These are secrets, and the file guard gives the
    /// same answers for a read of the same path:
    ///
    /// - a place core marks as holding one;
    /// - a disk, as its bytes hold every key on it;
    /// - in a POSIX shell, what the kernel serves (`/proc/self/environ`,
    ///   `/dev/mem`).
    ///
    /// The answer is `None` for anything else, a dynamic path included.
    pub(crate) fn secret(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        dotglob: bool,
    ) -> Option<Cow<'static, str>> {
        // A share of a dynamic server may be this machine's disk (see
        // `share_on_unknown_server`). On a Windows machine, the path after it
        // is read as that drive's.
        if shell != Shell::Posix || self.cwd_drive.is_some() {
            if let Some(path) = share_on_unknown_server(arg, shell) {
                return self.secret(None, &path, shell, dotglob);
            }
        }
        let (joined, shell) = self.read_from(dir, arg, shell);
        // Most words are a name in the workspace, which is no secret, unless
        // the caller named one there: then it is only looked up among those.
        if let Some(text) = arg
            .known()
            .filter(|text| dir.is_none() && plain_relative(text, shell))
        {
            match self.clear {
                Clear::Yes => return None,
                // A POSIX name is read so exactly as the full lookup reads
                // it. A Windows one may end a part in a dot or a space, or
                // name a stream. Only the full lookup reads those for the
                // file they name.
                Clear::ButNamed if shell == Shell::Posix => {
                    return self.named_plain(text, shell, dotglob)
                }
                Clear::ButNamed | Clear::No => {}
            }
        }
        // From a dynamic folder, a name may be one in the home directory, which
        // that folder may be. It may also be one the caller named, wherever it
        // is.
        let windows = shell != Shell::Posix || self.cwd_drive.is_some();
        let folder = dir.map(|dir| self.slashed(dir, shell));
        let name = self.slashed(arg, shell);
        for home in in_unknown_folders(folder.as_deref(), &name, shell, windows) {
            if let Some(words) = self.secret(None, &home, shell, dotglob) {
                return Some(words);
            }
            if let Some(words) = self.system_secret_from_unknown_folder(&home, shell) {
                return Some(words);
            }
        }
        if let Some(words) = self.named_from_unknown_folder(dir, arg, shell, dotglob) {
            return Some(words);
        }
        self.secret_of_path(joined.known()?, shell, dotglob)
    }

    /// Returns the secret `text` names, as [`Self::secret`] gives.
    ///
    /// The path is already joined to where the line runs. It is read by the
    /// place core gives it, then by what a pattern in it picks, then by what
    /// the kernel serves.
    fn secret_of_path(&self, text: &str, shell: Shell, dotglob: bool) -> Option<Cow<'static, str>> {
        let mut place = self.place_of(text, shell, dotglob, Hold::Whole);
        // A path protected as it is spelled is the key core knows it to be,
        // before any stream is taken off it. The paths
        // `FileSystem::C:\Users\me\.ssh\id_rsa` and `C:..\..\.ssh\id_rsa`
        // hold a `:` that is no stream's.
        if matches!(place, Place::Protected(_)) {
            if let Some(words) = self.named_secret_of(text, shell) {
                return Some(words);
            }
        }
        // Some Windows names the spelling does not settle: a stream, or a
        // part with a trailing space. Such a name is read for the file it is
        // a name of. PowerShell takes `id_rsa::$DATA` for a provider's path,
        // which is outside.
        let mut file = None;
        if matches!(place, Place::Unknown | Place::Outside | Place::Protected(_))
            && shell != Shell::Posix
        {
            if let Some(named) = without_streams(text) {
                place = self.place_of(&named, shell, dotglob, Hold::Whole);
                file = Some(named);
            }
        }
        match place {
            Place::Sensitive(words, Sensitivity::Secret) => return Some(words),
            Place::Disk => return Some(Cow::Borrowed(A_DISK_AND_ITS_KEYS)),
            // A path the caller named both protected and secret is
            // protected to core; a read of it reads the secret.
            Place::Protected(_) => {
                if let Some(words) = self.named_secret_of(file.as_deref().unwrap_or(text), shell) {
                    return Some(words);
                }
            }
            Place::Sensitive(_, Sensitivity::Startup | Sensitivity::History)
            | Place::Inside
            | Place::Temp { .. }
            | Place::Null
            | Place::Session(_)
            | Place::Workspace { .. }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Registry
            | Place::Outside
            | Place::Unknown => {}
        }
        self.picks(text, shell, dotglob).or_else(|| {
            // What the kernel serves is not in the workspace, a temporary
            // folder or the home directory. So it is only looked for in the
            // places that are none of them. To core, `/dev/fd/3` is the null
            // device, and a path in another case is outside.
            if matches!(place, Place::Top(_) | Place::Outside | Place::Null) {
                self.kernel_served(text, shell)
            } else {
                None
            }
        })
    }

    /// Returns the caller's words for a secret it named that `arg` is or is under.
    ///
    /// The path `arg` is written from `dir`, and its place may be any. It is
    /// read literally, a wildcard being a character of the name (see
    /// [`milo_guards_core::Resolver::named_secret`]). The answer is `None` for
    /// a path the caller named no secret at, and for a dynamic one.
    pub(crate) fn named_secret(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
    ) -> Option<Cow<'static, str>> {
        if !self.named {
            return None;
        }
        let (arg, shell) = self.read_from(dir, arg, shell);
        self.named_secret_of(arg.known()?, shell)
    }

    /// Returns the secret the caller named that `text` is or can pick.
    ///
    /// The path `text` is a plain relative path (see [`plain_relative`]) from
    /// the working folder. This is the one place such a path can find a
    /// secret where the workspace holds no other.
    pub(super) fn named_plain(
        &self,
        text: &str,
        shell: Shell,
        dotglob: bool,
    ) -> Option<Cow<'static, str>> {
        self.named_secret_of(text, shell).or_else(|| {
            glob::has_wildcard(text)
                .then(|| {
                    self.core
                        .picks_secret(Spelling::Plain(text), flavour(shell), dotglob)
                })
                .flatten()
        })
    }

    /// Returns the secret the caller named that `arg` can name from an unknown folder.
    ///
    /// The path `arg` is relative, written from `dir`, a dynamic folder. It may
    /// name the secret wherever that folder is (see
    /// [`milo_guards_core::Resolver::named_secret_in_unknown_folder`]). After
    /// `cd "$(git rev-parse --show-toplevel)"`, `.env` may be the
    /// workspace's `.env`. The answer is `None` when `dir` is known or where
    /// the line began, and when no secret is named.
    pub(crate) fn named_from_unknown_folder(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        dotglob: bool,
    ) -> Option<Cow<'static, str>> {
        if !self.named || dir?.known().is_some() || brace_list(arg.known()?) {
            return None;
        }
        let arg = self.slashed(arg, shell);
        let text = arg.known()?;
        self.core
            .named_secret_in_unknown_folder(text, flavour(shell), dotglob)
    }

    /// Returns the key or credential the system keeps that `home` can name.
    ///
    /// The path `home` is in the home directory
    /// (`~\Windows\System32\config\SAM`, from [`below_unknown_folder`]). It
    /// may name the secret below the root of the disk. It may also name it
    /// below a dynamic folder on the way to it. The names of
    /// `home` must start with the secret's own names from some such folder
    /// down. They may be all of them, or two or more of the last
    /// (`System32\config\SAM` for `C:\Windows`). One name, `config`, is every
    /// folder of that name.
    ///
    /// The secrets are [`SYSTEM_SECRETS`]. The words are core's for the place
    /// each is on this machine. A name is matched as a pattern may pick it,
    /// without case in a Windows flavour. Windows' trailing dots and spaces
    /// are dropped.
    pub(crate) fn system_secret_below_unknown_folder(
        &self,
        home: &str,
        shell: Shell,
    ) -> Option<Cow<'static, str>> {
        self.system_secret_named(home, shell)
            .map(|(_, words)| words)
    }

    /// Returns the path, from the disk's root, of a system secret `home` can name.
    ///
    /// The secret is a key or credential the system keeps (see
    /// [`Self::system_secret_below_unknown_folder`]). For a POSIX word, the
    /// path is `/etc/shadow` for `~/etc/shadow` and for `~/src/etc/shadow`.
    /// The word is read as that path. Otherwise, a name a line writes after a
    /// dynamic folder is read as a name in the folder the line is in. The
    /// answer is `None` in any other shell.
    pub(crate) fn system_secret_rooted(&self, home: &str, shell: Shell) -> Option<String> {
        if shell != Shell::Posix {
            return None;
        }
        self.system_secret_named(home, shell).map(|(path, _)| path)
    }

    /// Returns the disk-root path and the words of the system secret `home` can name.
    ///
    /// See [`Self::system_secret_below_unknown_folder`].
    pub(super) fn system_secret_named(
        &self,
        home: &str,
        shell: Shell,
    ) -> Option<(String, Cow<'static, str>)> {
        let windows = shell != Shell::Posix;
        let separators: &[char] = if windows { &['/', '\\'] } else { &['/'] };
        let names: Vec<&str> = home
            .strip_prefix('~')?
            .split(separators)
            .map(|name| {
                if windows {
                    name.trim_end_matches(['.', ' '])
                } else {
                    name
                }
            })
            .filter(|name| !name.is_empty())
            .collect();
        let spells =
            |part: &&str, name: &&str| glob::matches(part, name, flavour(shell), DOTGLOB_ON);
        // A POSIX system keeps what is below `/etc` below `/private/etc` too.
        let private = ["private"];
        SYSTEM_SECRETS
            .iter()
            .flat_map(|secret| {
                let spelled: Vec<&str> = secret.to_vec();
                let under: Vec<&str> = private.iter().chain(secret.iter()).copied().collect();
                [spelled, under]
            })
            .find_map(|secret| {
                let starts = (0..secret.len())
                    .filter(|from| *from == 0 || secret.len() - from >= 2)
                    .any(|from| {
                        let own = &secret[from..];
                        names.len() >= own.len() && names.iter().zip(own).all(|(n, o)| spells(o, n))
                    });
                let words = starts
                    .then(|| self.system_secret_words(&secret, shell))
                    .flatten()?;
                Some((format!("/{}", secret.join("/")), words))
            })
    }

    /// Returns the key or credential the system keeps that `home` can name.
    ///
    /// The path `home` is one of the paths [`in_unknown_folders`] reads a name
    /// as, after a `cd` to a dynamic folder. It is read the
    /// way a word that spells the folder and then the name is read (see
    /// [`Self::system_secret_below_unknown_folder`]).
    pub(crate) fn system_secret_from_unknown_folder(
        &self,
        home: &Arg,
        shell: Shell,
    ) -> Option<Cow<'static, str>> {
        self.system_secret_below_unknown_folder(home.known()?, shell)
    }

    /// Returns the words core has for the system secret at `parts` on this machine.
    ///
    /// The path `parts` starts from the root of the disk.
    ///
    /// It is `None` when the machine keeps no such secret there, such as the
    /// Windows ones on a POSIX machine.
    pub(super) fn system_secret_words(
        &self,
        parts: &[&str],
        shell: Shell,
    ) -> Option<Cow<'static, str>> {
        let (separator, drives): (char, &[&str]) = if shell == Shell::Posix {
            ('/', &[""])
        } else {
            ('\\', &["", "C:"])
        };
        let path = format!("{separator}{}", parts.join(&separator.to_string()));
        // The guard spells this path, not the line: it is read with every
        // name, ones that start with a dot among them.
        let dotglob = true;
        drives.iter().find_map(|drive| {
            let spelled = Arg::Known(format!("{drive}{path}"));
            self.secret(None, &spelled, shell, dotglob)
        })
    }

    /// Returns the key or credential a pattern `arg`, written from `dir`, can pick.
    ///
    /// This is for a sender handed a pattern. A secret the caller named counts
    /// among them (see [`milo_guards_core::Resolver::picks_secret`]).
    pub(crate) fn picks_secret(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        dotglob: bool,
    ) -> Option<Cow<'static, str>> {
        let (arg, shell) = self.read_from(dir, arg, shell);
        self.picks(arg.known()?, shell, dotglob)
    }

    pub(super) fn named_secret_of(&self, text: &str, shell: Shell) -> Option<Cow<'static, str>> {
        let (text, shell) = self.respelled(text, shell);
        let text = &*text;
        if !self.named
            || brace_list(text)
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
                    .then(|| self.named_secret_of(rest, shell))
                    .flatten();
            }
        }
        let flavour = flavour(shell);
        let ask = |spelling| self.core.named_secret(spelling, flavour);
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

    /// Returns the key or credential a pattern can pick (`~/.s*/id_rsa`): see
    /// [`milo_guards_core::Resolver::picks_secret`].
    pub(super) fn picks(
        &self,
        text: &str,
        shell: Shell,
        dotglob: bool,
    ) -> Option<Cow<'static, str>> {
        let (text, shell) = self.respelled(text, shell);
        let text = &*text;
        if !glob::has_wildcard(text) || brace_list(text) {
            return None;
        }
        let flavour = flavour(shell);
        // `FileSystem::C:\x*` is the provider's own path.
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider
                    .eq_ignore_ascii_case("filesystem")
                    .then(|| self.picks(rest, shell, dotglob))
                    .flatten();
            }
        }
        if self.made_drive(text, shell).is_some() {
            return None;
        }
        let temp;
        let spelling = match start(text, shell) {
            PathStart::Plain => Spelling::Plain(text),
            PathStart::Home(rest) => Spelling::Home(rest),
            PathStart::Temp(rest) => {
                temp = in_temp(rest);
                Spelling::Home(&temp)
            }
            PathStart::DriveRelative(letter, rest) => {
                Spelling::Plain(self.on_cwd_drive(letter, rest)?)
            }
            PathStart::Provider(..) | PathStart::Unknown => return None,
        };
        self.core.picks_secret(spelling, flavour, dotglob)
    }
}
