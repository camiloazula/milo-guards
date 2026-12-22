//! Which shell's spelling a POSIX word is read in on a Windows machine.
//!
//! A POSIX word reaches Git Bash's own programs and Windows' programs. The
//! guard cannot know which one `PATH` gives. So a word that Windows reads
//! otherwise is read both ways, and every finding of each is kept.

use std::borrow::Cow;

use super::shares::{starts_with_admin_share, starts_with_device_prefix, starts_with_drive};
use super::{drive_of, within, ShellResolver, FOUND, WHOLE};
use crate::arg::Arg;
use crate::Shell;

/// How a resolver reads the POSIX words that Windows reads otherwise.
///
/// The words are those of [`windows_spelled`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PosixWords {
    /// As the POSIX shell spells them.
    AsPosix,
    /// As Windows reads them, on a machine whose working folder is on a drive.
    AsWindows,
}

/// What a POSIX word read as Windows reads it names.
enum WindowsPath {
    /// The path the word spells.
    AsSpelled,
    /// Another spelling of the path, which the resolver places.
    Respelled(String),
    /// No drive: a path from one `/` that no mount takes to one.
    NoDrive,
}

impl ShellResolver {
    /// Makes the resolver read POSIX words as Windows reads them.
    ///
    /// This is the second reading of a line on a Windows machine. It changes
    /// nothing on any other machine.
    pub(crate) fn read_as_windows(&mut self) {
        self.placed.get_mut().clear();
        self.posix_words = PosixWords::AsWindows;
    }

    /// Whether this resolver reads POSIX words as Windows reads them.
    pub(crate) fn reads_as_windows(&self) -> bool {
        self.posix_words == PosixWords::AsWindows
    }

    /// Whether reading the line as Windows does may find something else.
    ///
    /// It may once a path asked for was a POSIX word that Windows reads
    /// otherwise. Ask after the line is judged.
    pub(crate) fn windows_reads_otherwise(&self) -> bool {
        self.saw_windows_spelled.get()
    }

    /// Whether the working folder is on a drive, as on a Windows machine.
    pub(crate) fn on_drive(&self) -> bool {
        self.cwd_drive.is_some()
    }

    /// Returns the shell whose spelling `text` is read in.
    ///
    /// On a Windows machine, with the working folder on a drive, some
    /// POSIX words are the Windows path:
    /// - a word that starts with a drive and a separator (`C:/Users/me`,
    ///   `C:\Users\me`);
    /// - a word that starts with the prefix of the device namespace or of a
    ///   long path (a disk, a volume, a share);
    /// - in the Windows reading only, any other word that
    ///   [`windows_spelled`] names.
    ///
    /// Git Bash, MSYS2 and Cygwin open the first two so, and pass them on so
    /// to a Windows program. Such a word is read as cmd reads a path, since it
    /// is one of Windows'. Any other text is read as `shell` reads it.
    fn spelling_shell(&self, text: &str, shell: Shell) -> Shell {
        if shell != Shell::Posix || self.cwd_drive.is_none() {
            return shell;
        }
        if starts_with_drive(text)
            || starts_with_admin_share(text)
            || starts_with_device_prefix(text)
        {
            return Shell::Cmd;
        }
        if !windows_spelled(text) {
            return shell;
        }
        self.saw_windows_spelled.set(true);
        if self.reads_as_windows() {
            Shell::Cmd
        } else {
            shell
        }
    }

    /// Returns the shell whose spelling `arg`, written from `dir`, is read in.
    ///
    /// See [`spelling_shell`](Self::spelling_shell). It is the path's own
    /// shell. For a relative path it is the folder's, which the path is joined
    /// to.
    fn spelling_shell_of(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> Shell {
        let Some(text) = arg.known() else {
            return shell;
        };
        let own = self.spelling_shell(text, shell);
        if own != shell || text.starts_with(['/', '~']) {
            return own;
        }
        dir.and_then(Arg::known)
            .map_or(shell, |dir| self.spelling_shell(dir, shell))
    }

    /// Returns `text` as the path it is read as, and the shell that reads it.
    ///
    /// The text is a path already joined to where the line runs. See
    /// [`windows_path`](Self::windows_path) for a word read as Windows reads
    /// it. One that reaches no drive is left as POSIX reads it.
    pub(super) fn respelled<'a>(&self, text: &'a str, shell: Shell) -> (Cow<'a, str>, Shell) {
        let read = self.spelling_shell(text, shell);
        if read == shell {
            return (Cow::Borrowed(text), read);
        }
        match self.windows_path(text) {
            WindowsPath::AsSpelled => (Cow::Borrowed(text), read),
            WindowsPath::Respelled(path) => (Cow::Owned(path), read),
            WindowsPath::NoDrive => (Cow::Borrowed(text), shell),
        }
    }

    /// Returns `arg` seen from `dir`, and the shell that reads it.
    ///
    /// It is [`within`] in the shell the path is read in, with the path
    /// [`respelled`](Self::respelled).
    pub(super) fn read_from<'a>(
        &self,
        dir: Option<&Arg>,
        arg: &'a Arg,
        shell: Shell,
    ) -> (Cow<'a, Arg>, Shell) {
        // Most words have no folder to join, and need no copy.
        let join = |read| match dir {
            Some(_) => Cow::Owned(within(dir, arg, read)),
            None => Cow::Borrowed(arg),
        };
        let read = self.spelling_shell_of(dir, arg, shell);
        let joined = join(read);
        if read == shell {
            return (joined, read);
        }
        match joined.known().map(|text| self.windows_path(text)) {
            None | Some(WindowsPath::AsSpelled) => (joined, read),
            Some(WindowsPath::Respelled(path)) => (Cow::Owned(Arg::Known(path)), read),
            Some(WindowsPath::NoDrive) => (join(shell), shell),
        }
    }

    /// Returns the shell that says whether `arg`, as written, is a share.
    ///
    /// It is `read`, the shell the path is read in. But on a Windows machine
    /// a POSIX word written with two `/` (`//host/share`) is a share to
    /// Windows' programs and to Git Bash's. So the Windows reading reads it
    /// as cmd does.
    pub(super) fn share_shell(&self, arg: &Arg, shell: Shell, read: Shell) -> Shell {
        // A search of `/` marks what it finds with a name after `//`, which is
        // no server's.
        let server = |text: &str| {
            text.strip_prefix("//")
                .is_some_and(|rest| !rest.starts_with(FOUND) && !rest.starts_with(WHOLE))
        };
        let share = shell == Shell::Posix && self.on_drive() && arg.known().is_some_and(server);
        if !share {
            return read;
        }
        self.saw_windows_spelled.set(true);
        if self.reads_as_windows() {
            Shell::Cmd
        } else {
            read
        }
    }

    /// Returns what `text`, a word read as Windows reads it, names.
    ///
    /// Two spellings are respelled:
    ///
    /// - the NT prefix `\??\`, as a long path's `\\?\`;
    /// - a path from one `/`, as the drive's through a mount (`/c/x` is
    ///   `C:/x`).
    fn windows_path(&self, text: &str) -> WindowsPath {
        if let Some(rest) = text.strip_prefix(r"\??\") {
            return WindowsPath::Respelled(format!(r"\\?\{rest}"));
        }
        if !from_one_separator(text) {
            return WindowsPath::AsSpelled;
        }
        self.on_mounted_drive(text)
            .map_or(WindowsPath::NoDrive, WindowsPath::Respelled)
    }

    /// Returns the drive's path a mount of the caller's makes `text`.
    ///
    /// An example is `C:/x` for `/c/x` with `/` named, and for
    /// `/cygdrive/c/x` with `/cygdrive`.
    fn on_mounted_drive(&self, text: &str) -> Option<String> {
        self.mounts.iter().find_map(|mount| {
            let rest = text.strip_prefix(mount.as_str())?.strip_prefix('/')?;
            let mut chars = rest.chars();
            let letter = chars.next().filter(char::is_ascii_alphabetic)?;
            let tail = chars.as_str();
            if !(tail.is_empty() || tail.starts_with(['/', '\\'])) {
                return None;
            }
            let tail = if tail.is_empty() { "/" } else { tail };
            Some(format!("{}:{tail}", letter.to_ascii_uppercase()))
        })
    }
}

/// Whether `text` starts with one `/`, and not with two separators.
fn from_one_separator(text: &str) -> bool {
    text.strip_prefix('/')
        .is_some_and(|rest| !rest.starts_with(['/', '\\']))
}

/// Whether Windows may read the POSIX word `text` as another path.
///
/// It may when the word:
/// - starts with a drive, with or without a separator (`C:x`);
/// - holds a `\` (`..\x`);
/// - has a part that ends in a dot or a space (`.git.`), or has the shape of
///   a short name (`GIT~1`);
/// - has a part that names a stream (`x::$DATA`).
///
/// The parts `.` and `..` are read the same by both. A word that starts with
/// two `/` is read by [`ShellResolver::share_shell`] instead: a `cd /` joins
/// a name so, which no line wrote as a share.
fn windows_spelled(text: &str) -> bool {
    if drive_of(text).is_some() || text.contains('\\') {
        return true;
    }
    let url = text.contains("://");
    text.split('/').any(|part| {
        !matches!(part, "" | "." | "..")
            && (part.ends_with(['.', ' ']) || short_name_shaped(part) || !url && names_stream(part))
    })
}

/// Whether `part` holds a `:` with a name before it and after it.
///
/// Such a part names a stream of a file or a folder. A part that starts or
/// ends at its `:` names none, as in git's `:(top)` or a list's `lib:`.
fn names_stream(part: &str) -> bool {
    part.find(':')
        .is_some_and(|colon| colon > 0 && colon + 1 < part.len())
}

/// Whether `part` holds a `~` and a digit after its first character.
///
/// An 8.3 short name does (`GIT~1`, `SETTIN~1.YAM`).
fn short_name_shaped(part: &str) -> bool {
    part.as_bytes()
        .windows(2)
        .skip(1)
        .any(|pair| pair[0] == b'~' && pair[1].is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::windows_spelled;

    #[test]
    fn a_word_windows_reads_otherwise_is_told_by_its_shape() {
        for text in [
            "C:x",
            "D:",
            r"a\b",
            "x.",
            "a /b",
            "a/b...",
            "x:y",
            ".git::$DATA",
            "GIT~1",
            "a/b~2.txt",
            "...",
        ] {
            assert!(windows_spelled(text), "{text}");
        }
        for text in [
            "a/b",
            ".",
            "..",
            "./x/../y",
            "/c/x",
            "//h/s",
            "~",
            "~1",
            "~bob/x",
            "a~",
            "a~b",
            ".git",
            ":(top)x",
            ":/x",
            "lib:/x",
            "http://h:80/x",
        ] {
            assert!(!windows_spelled(text), "{text}");
        }
    }
}
