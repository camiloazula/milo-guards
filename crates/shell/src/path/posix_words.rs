//! Which shell's spelling a POSIX word is read in on a Windows machine.
//!
//! A POSIX word reaches Git Bash's own programs and Windows' programs. The
//! guard cannot know which one `PATH` gives. So a word that Windows reads
//! otherwise is read both ways, and every finding of each is kept.

use std::borrow::Cow;

use milo_guards_core::Flavour;

use super::shares::{
    share_parts, starts_with_admin_share, starts_with_device_prefix, starts_with_drive,
};
use super::{directory_drive, drive_of, within, ShellResolver, FOUND, WHOLE};
use crate::arg::Arg;
use crate::Shell;

/// How a resolver reads the POSIX words that Windows reads otherwise.
///
/// The words are those of [`windows_spelled`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PosixWords {
    /// As the POSIX shell spells them.
    AsPosix,
    /// As Windows reads them, on a Windows machine.
    AsWindows,
}

/// What the working folder of a Windows machine is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WindowsFolder {
    /// A drive.
    ///
    /// Both readings take a word that starts with a drive as Windows' own.
    Drive,
    /// A share.
    ///
    /// Such a word is also read as written, as a name in the share.
    Share,
}

impl WindowsFolder {
    /// Returns what `cwd`, a working folder, is on, on a Windows machine.
    ///
    /// A drive says so on its own. Two separators do not: `//srv/x` is also a
    /// POSIX folder. So a share counts only when `machine`, core's flavour of
    /// the home, is Windows'. It is `None` on any other machine.
    pub(super) fn of(cwd: &str, machine: Flavour) -> Option<Self> {
        if directory_drive(cwd).is_some() {
            return Some(Self::Drive);
        }
        // `.` and `?` are no server: `//./x` is a device, `//?/x` a long path.
        let share = share_parts(cwd)
            .is_some_and(|parts| !matches!(parts.host, "" | "." | "?") && !parts.share.is_empty());
        (share && machine == Flavour::Windows).then_some(Self::Share)
    }
}

/// Which end of a copy a word names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyEnd {
    /// What is copied.
    Source,
    /// Where it goes.
    Destination,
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

    /// Whether the working folder is a Windows machine's, on a drive or a share.
    pub(crate) fn in_windows_folder(&self) -> bool {
        self.folder.is_some()
    }

    /// Whether this reading takes a Windows machine's word as Windows does.
    ///
    /// Such a word starts with a drive, or names a place below a dynamic
    /// folder. With the working folder on a drive, both readings take it so.
    /// On a share only the second does, so the line keeps what it finds as
    /// written. Asking on a share makes the line be read both ways.
    pub(super) fn takes_as_windows(&self) -> bool {
        match self.folder {
            None => false,
            Some(WindowsFolder::Drive) => true,
            Some(WindowsFolder::Share) => {
                self.saw_windows_spelled.set(true);
                self.reads_as_windows()
            }
        }
    }

    /// Returns `dir`, the folder `cd`s built, as Windows reads it.
    ///
    /// A `cd` to a Windows path after another `cd` leaves it in the middle of
    /// the folder (`src/C:/x`), since a POSIX shell joins it as a name.
    /// Windows starts again at the last such part:
    ///
    /// - a drive or a rooted name (`src/C:/x`, `src/D:`, `src/\x`);
    /// - a drive and a relative name (`src/C:x`). The working folder's drive
    ///   reads it from the folder before it. Another drive reads it from its
    ///   own folder.
    ///
    /// Only the Windows reading takes it so.
    fn restarted<'a>(&self, dir: &'a Arg) -> Cow<'a, Arg> {
        let Some(text) = dir.known().filter(|_| self.in_windows_folder()) else {
            return Cow::Borrowed(dir);
        };
        let Some(at) = last_restart(text) else {
            return Cow::Borrowed(dir);
        };
        self.saw_windows_spelled.set(true);
        if !self.reads_as_windows() {
            return Cow::Borrowed(dir);
        }
        let mut folder = text.to_string();
        let mut at = Some(at);
        while let Some(start) = at {
            let (before, rest) = folder.split_at(start);
            let below = drive_of(rest)
                .filter(|&letter| self.cwd_drive == Some(letter))
                .and_then(|_| rest.get(2..))
                .filter(|name| !name.is_empty() && !name.starts_with(['/', '\\']));
            let Some(name) = below else {
                folder = rest.to_string();
                break;
            };
            folder = format!("{before}{name}");
            at = last_restart(&folder);
        }
        Cow::Owned(Arg::Known(folder))
    }

    /// Returns [`within`] for a folder `cd`s built, and a path joined to it.
    ///
    /// The Windows reading takes the folder as Windows does (see
    /// [`restarted`](Self::restarted)). It takes the joined path so too when
    /// `arg` is a Windows path of its own (`git -C C:/x`).
    pub(crate) fn within(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> Arg {
        if dir.is_none() {
            return within(dir, arg, shell);
        }
        let dir = dir.map(|dir| self.restarted(dir));
        let joined = within(dir.as_deref(), arg, shell);
        let own = |text: &str| drive_of(text).is_some() || text.starts_with('\\');
        if !arg.known().is_some_and(own) {
            return joined;
        }
        match self.restarted(&joined) {
            Cow::Borrowed(_) => joined,
            Cow::Owned(restarted) => restarted,
        }
    }

    /// Returns `arg`, a word below a dynamic folder, with each `\` as `/`.
    ///
    /// On a Windows machine a `\` after a variable separates names too
    /// (`"$USERPROFILE\.ssh"`). Only the Windows reading takes it so. A known
    /// word stays as it is, for the resolver to read.
    pub(crate) fn slashed<'a>(&self, arg: &'a Arg, shell: Shell) -> Cow<'a, Arg> {
        let dynamic = match arg {
            Arg::Unknown(text) | Arg::Template { text, .. } => text,
            Arg::Known(_) | Arg::Input | Arg::Null => return Cow::Borrowed(arg),
        };
        if !dynamic.contains('\\') || shell != Shell::Posix || !self.in_windows_folder() {
            return Cow::Borrowed(arg);
        }
        self.saw_windows_spelled.set(true);
        if !self.reads_as_windows() {
            return Cow::Borrowed(arg);
        }
        let mut slashed = arg.clone();
        if let Arg::Unknown(text) | Arg::Template { text, .. } = &mut slashed {
            *text = text.replace('\\', "/");
        }
        Cow::Owned(slashed)
    }

    /// Returns the shell that says whether `arg`, a copy's `end`, is a drive.
    ///
    /// A POSIX program reads `C:x` as the host `C`, and Windows' own `scp` as
    /// a drive. So the Windows reading takes a drive as cmd does:
    ///
    /// - a source with any letter, so what it holds is read here;
    /// - a destination on the working folder's drive only, or with that folder
    ///   on a share, on the home's. Another letter may be a host, and the copy
    ///   then sends what it takes.
    pub(crate) fn drive_shell(&self, arg: &Arg, shell: Shell, end: CopyEnd) -> Shell {
        let drive = arg
            .known()
            .filter(|text| !text.contains("://"))
            .and_then(drive_of);
        let here = match end {
            CopyEnd::Source => drive.is_some(),
            CopyEnd::Destination => drive.is_some() && drive == self.copy_drive,
        };
        if shell != Shell::Posix || !self.in_windows_folder() || !here {
            return shell;
        }
        self.saw_windows_spelled.set(true);
        if self.reads_as_windows() {
            Shell::Cmd
        } else {
            shell
        }
    }

    /// Returns the shell whose spelling `text` is read in.
    ///
    /// On a Windows machine some POSIX words are the Windows path:
    /// - a word that starts with a drive and a separator (`C:/Users/me`,
    ///   `C:\Users\me`);
    /// - a word that starts with the prefix of the device namespace or of a
    ///   long path (a disk, a volume, a share);
    /// - in the Windows reading only, any other word that
    ///   [`windows_spelled`] names.
    ///
    /// Git Bash, MSYS2 and Cygwin open the first two so, and pass them on so
    /// to a Windows program. Such a word is read as cmd reads a path, since it
    /// is one of Windows'. With the working folder on a share, only the Windows
    /// reading takes it so (see
    /// [`takes_as_windows`](Self::takes_as_windows)). Any other text is read as
    /// `shell` reads it.
    fn spelling_shell(&self, text: &str, shell: Shell) -> Shell {
        if shell != Shell::Posix || !self.in_windows_folder() {
            return shell;
        }
        if starts_with_drive(text)
            || starts_with_admin_share(text)
            || starts_with_device_prefix(text)
        {
            return if self.takes_as_windows() {
                Shell::Cmd
            } else {
                shell
            };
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
    pub(crate) fn respelled<'a>(&self, text: &'a str, shell: Shell) -> (Cow<'a, str>, Shell) {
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
        // A Windows program on a POSIX line is judged as cmd's, and its folder
        // is still one the line's `cd`s built.
        let restarted = dir.map(|dir| self.restarted(dir));
        let dir = restarted.as_deref();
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
        // A share needs a server's name: `//` and `///x` name none. A search of
        // `/` marks what it finds with a name after `//`, which is no server's.
        let server = |text: &str| {
            text.strip_prefix("//").is_some_and(|rest| {
                !rest.is_empty()
                    && !rest.starts_with('/')
                    && !rest.starts_with(FOUND)
                    && !rest.starts_with(WHOLE)
            })
        };
        let share =
            shell == Shell::Posix && self.in_windows_folder() && arg.known().is_some_and(server);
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
    ///   `C:/x`). Empty and `.` parts before the drive change nothing
    ///   (`///c/x`, `/./c/x`).
    fn windows_path(&self, text: &str) -> WindowsPath {
        if let Some(rest) = text.strip_prefix(r"\??\") {
            return WindowsPath::Respelled(format!(r"\\?\{rest}"));
        }
        let Some(rooted) = rooted_at_slash(text) else {
            return WindowsPath::AsSpelled;
        };
        self.on_mounted_drive(&rooted)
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

/// Returns `text`, a path from the root, without its empty and `.` parts.
///
/// The path starts with one `/`, or with three or more. It is `None` for any
/// other: two separators name a share or a device.
fn rooted_at_slash(text: &str) -> Option<String> {
    let rest = text.strip_prefix('/')?;
    if rest.starts_with('\\') || rest.starts_with('/') && !rest.starts_with("//") {
        return None;
    }
    let mut rooted = String::with_capacity(text.len());
    for part in rest.split('/').filter(|part| !matches!(*part, "" | ".")) {
        rooted.push('/');
        rooted.push_str(part);
    }
    if rooted.is_empty() || text.ends_with('/') {
        rooted.push('/');
    }
    Some(rooted)
}

/// Returns where the last part that Windows starts again at begins in `text`.
///
/// Such a part follows a `/` and starts with a drive or a `\`.
fn last_restart(text: &str) -> Option<usize> {
    text.rmatch_indices('/')
        .map(|(slash, _)| slash + 1)
        .find(|&at| {
            text.get(at..)
                .is_some_and(|rest| drive_of(rest).is_some() || rest.starts_with('\\'))
        })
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
///
/// A `:` names no stream in:
///
/// - a URL with no `..` part (`http://h:80/x`);
/// - the remote that starts a word (`git@host:x`, `[::1]:/x`);
/// - a character class (`log[[:digit:]]*`).
fn windows_spelled(text: &str) -> bool {
    if drive_of(text).is_some() || text.contains('\\') {
        return true;
    }
    // A `..` part climbs out of a URL's scheme as out of any name.
    let url = text.contains("://") && text.split('/').all(|part| part != "..");
    text.split('/').enumerate().any(|(at, part)| {
        !matches!(part, "" | "." | "..")
            && (part.ends_with(['.', ' '])
                || short_name_shaped(part)
                || !(url || at == 0 && names_host(part)) && names_stream(part))
    })
}

/// Whether `part`, the first of a word, names another machine.
///
/// It does as `user@host:path` and as an address in brackets (`[::1]:path`).
fn names_host(part: &str) -> bool {
    let user_at_host = part.split_once(':').is_some_and(|(before, _)| {
        before
            .split_once('@')
            .is_some_and(|(user, host)| !user.is_empty() && !host.is_empty())
    });
    user_at_host || part.starts_with('[') && part.contains("]:")
}

/// Whether `part` holds a `:` with a name before it and after it.
///
/// Such a part names a stream of a file or a folder. A part that starts or
/// ends at its `:` names none, as in git's `:(top)` or a list's `lib:`. A
/// character class in brackets holds no stream's `:` (`[[:digit:]]`).
fn names_stream(part: &str) -> bool {
    let part = without_classes(part);
    part.find(':')
        .is_some_and(|colon| colon > 0 && colon + 1 < part.len())
}

/// Returns `part` without the character classes its brackets hold.
///
/// A class is `[:name:]` after a `[` that is still open.
fn without_classes(part: &str) -> Cow<'_, str> {
    if !part.contains("[:") {
        return Cow::Borrowed(part);
    }
    let mut left = String::with_capacity(part.len());
    let mut open = false;
    let mut rest = part;
    while let Some(c) = rest.chars().next() {
        let class = rest.strip_prefix("[:").and_then(|after| {
            let (name, after) = after.split_once(":]")?;
            name.bytes()
                .all(|b| b.is_ascii_lowercase())
                .then_some(after)
        });
        match class {
            Some(after) if open => rest = after,
            _ => {
                open = c == '[' || open && c != ']';
                left.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    Cow::Owned(left)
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
    use milo_guards_core::Flavour;

    use super::{windows_spelled, WindowsFolder};

    #[test]
    fn a_folder_is_a_windows_machines_by_a_drive_or_by_a_share_and_home() {
        let windows = |cwd| WindowsFolder::of(cwd, Flavour::Windows);
        for cwd in [r"C:\x", "c:/x", r"\\?\C:\x", "//?/C:/x"] {
            assert_eq!(windows(cwd), Some(WindowsFolder::Drive), "{cwd}");
        }
        for cwd in [r"\\h\s", "//h/s/x", r"\\?\UNC\h\s", "//?/unc/h/s"] {
            assert_eq!(windows(cwd), Some(WindowsFolder::Share), "{cwd}");
            assert_eq!(WindowsFolder::of(cwd, Flavour::Posix), None, "{cwd}");
        }
        for cwd in ["/x", "//", "//h", "///h/s", "//./h/s", "//?/h/s", "x"] {
            assert_eq!(windows(cwd), None, "{cwd}");
        }
    }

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
            "x://../a:b",
            "[:ads:]x",
            "@:x",
            "a/u@h:x",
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
            "git@h:x/y.git",
            "[::1]:/tmp",
            "log[[:digit:]]*.txt",
            "*[![:space:]]*",
        ] {
            assert!(!windows_spelled(text), "{text}");
        }
    }
}
