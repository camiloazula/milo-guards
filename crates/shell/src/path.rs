//! Where a path argument resolves, by its spelling alone, for a given shell.
//!
//! The path model itself is [`milo_guards_core::Resolver`], which takes a
//! path spelled out as text. What is left here is what only a shell's syntax
//! gives a path a meaning for:
//! - `~` and `~user`;
//! - PowerShell's provider paths (`HKLM:\Software`, `FileSystem::C:\x`);
//! - PowerShell's `$null`;
//! - brace lists;
//! - a `cd` that moved the line.

use std::borrow::Cow;
use std::collections::HashMap;

use milo_guards_core::spelling::glob;
use milo_guards_core::{Flavour, Paths, Spelling};

pub(crate) use milo_guards_core::{Place, SessionKind, TopKind};

use crate::arg::Arg;
use crate::Shell;

mod devices;
mod folders;
mod names;
mod places;
mod protected;
mod resolving;
mod secrets;
mod shares;
mod within;

pub(crate) use self::devices::{
    brace_expansion, brace_list, descriptor, empty_device, null_device, sequence, Access,
};
use self::devices::{device, device_in_any_folder, is_device};
pub(crate) use self::folders::{below_unknown_folder, emptied, user_homes, with_holes};
use self::folders::{below_unknown_folder_then, SYSTEM_SECRETS};
pub(crate) use self::names::{
    climb, extension, found_below, found_in, pattern_folder, whole_folder, whole_of, FOUND, WHOLE,
};
use self::names::{marked_folder, spelled_flavour};
pub(crate) use self::protected::Replaces;
pub(crate) use self::shares::{
    directory_drive, drive_of, mounts_windows, on_admin_share, share_on_unknown_server,
};
use self::shares::{starts_with_admin_share, starts_with_device_prefix, starts_with_drive, Linked};
pub(crate) use self::within::{listed, within, ListingShape};

/// Where and how a unit's paths are read.
///
/// It holds the folder an earlier `cd` moved to, and whether the unit's
/// wildcards match hidden names.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Scope<'a> {
    pub(crate) dir: Option<&'a Arg>,
    pub(crate) hidden: bool,
}

/// The `hidden` argument of core's `glob::matches` that lets a wildcard match a leading dot.
///
/// PowerShell, cmd and `find` match a leading dot so.
pub(crate) const WILDCARD_MATCHES_DOT: bool = true;

/// The `hidden` argument of core's `glob::matches` for the POSIX rule.
///
/// Under it only a literal `.` at the start of a pattern matches a leading dot.
pub(crate) const WILDCARD_SKIPS_DOT: bool = false;

/// How `shell` spells paths: a POSIX shell's are POSIX ones, the others'
/// are Windows ones.
fn flavour(shell: Shell) -> Flavour {
    if shell == Shell::Posix {
        Flavour::Posix
    } else {
        Flavour::Windows
    }
}

/// Registry hives as PowerShell names its drives.
const REGISTRY: [&str; 6] = ["hklm", "hkcu", "hkcr", "hku", "hkcc", "registry"];

/// What a path starts from, once the shell's own syntax is read.
enum PathStart<'a> {
    /// The path as written: absolute, or from the working directory.
    Plain,
    /// The part below `~`.
    Home(&'a str),
    /// A PowerShell drive that is not a disk, and the path on it.
    ///
    /// An example is `HKLM:`. The drive's name is lower case.
    Provider(String, &'a str),
    /// PowerShell's `Temp:` drive, the user's temporary folder, and the path on
    /// it.
    ///
    /// The drive is a drive of the file system since PowerShell 7.4.
    Temp(&'a str),
    /// A path on a disk's drive with no separator after the colon.
    ///
    /// Examples are `C:x` and `C:*`. The path starts from that drive's own
    /// working directory. The variant holds the drive letter, and the path
    /// after it.
    DriveRelative(char, &'a str),
    /// Another user's home (`~user`): the spelling does not say which folder
    /// it is (see [`user_homes`]).
    Unknown,
}

/// What is done with a `..` when a path is made absolute.
#[derive(Clone, Copy)]
enum Dots {
    /// Applied by spelling, as the guard judges a path.
    Applied,
    /// Left where it was written, for a caller that looks at the disk.
    Kept,
}

/// The `name:` a path starts with, and what follows it.
///
/// The name is a disk's drive letter (`C:`). In PowerShell it is any drive:
/// `HKLM:`, `Env:`, or a drive made with `New-PSDrive` (`my_drive:`,
/// `my-drive:`). A PowerShell drive's name may hold any character but
/// `: / \ . ~` and a wildcard. So `x.txt:stream` is a file's stream, not a
/// drive.
///
/// It is read before anything else, since a wildcard after it (`HKCU:*`) does
/// not change what it names. A name that starts with `$` is no drive the line
/// has not made (see [`named`]). A variable, `$env:X`, is dynamic. What is left
/// in single quotes is the text of a file name, not a variable.
fn qualifier(text: &str, shell: Shell) -> Option<(&str, &str)> {
    named(text, shell).filter(|(name, _)| !name.starts_with('$'))
}

/// [`qualifier`], and a drive named with a `$` too, which `New-PSDrive` may
/// have made.
fn named(text: &str, shell: Shell) -> Option<(&str, &str)> {
    if shell == Shell::Posix {
        return None;
    }
    let (name, rest) = text.split_once(':')?;
    let named = if shell == Shell::PowerShell {
        !name.is_empty()
            && !name.contains(['/', '\\', '.', '~'])
            && !name.contains(flavour(shell).separators())
            && !glob::has_wildcard(name)
    } else {
        is_letter(name)
    };
    named.then_some((name, rest))
}

/// Whether `name` is one ASCII letter: a disk's drive letter.
fn is_letter(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next().is_none()
}

/// Read what `text` starts from.
///
/// The drive is read first; then a first part holding a wildcard is a pattern,
/// not a `~`, so it is left as written.
fn start(text: &str, shell: Shell) -> PathStart<'_> {
    let separators = flavour(shell).separators();
    if let Some((name, rest)) = qualifier(text, shell) {
        if name.eq_ignore_ascii_case("temp") {
            return PathStart::Temp(rest);
        }
        if !is_letter(name) {
            return PathStart::Provider(name.to_ascii_lowercase(), rest);
        }
        let letter = name.chars().next().unwrap_or_default();
        // `C:` alone is the drive's working directory.
        if rest.is_empty() {
            return PathStart::DriveRelative(letter, ".");
        }
        if !rest.starts_with(separators) {
            return PathStart::DriveRelative(letter, rest);
        }
        return PathStart::Plain;
    }
    let first = text.split(separators).next().unwrap_or_default();
    if glob::has_wildcard(first) {
        return PathStart::Plain;
    }
    if let Some(rest) = text.strip_prefix('~') {
        // `~:x` is the home folder and a colon. A variable that names it,
        // glued to a stream (PowerShell's `${HOME}:x`), is the home folder's.
        // In a line of any shell it is read there, not as another user's.
        return if rest.is_empty() || rest.starts_with(separators) || rest.starts_with(':') {
            PathStart::Home(rest)
        } else {
            PathStart::Unknown
        };
    }
    PathStart::Plain
}

/// Whether a name after a `~` is a bash directory stack entry, not a user.
///
/// Examples are `~-`, the previous folder, `~+2` and `~-2`.
fn stack_name(name: &str) -> bool {
    name == "-"
        || name
            .strip_prefix(['+', '-'])
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// A word that starts with a directory stack entry, with a `~` for the entry.
///
/// The entry is a `~` and a sign or a number. It is a dynamic folder, and the
/// home directory is one it may be. It is `None` for any other word.
pub(crate) fn stack_home(text: &str) -> Option<String> {
    let user = text.strip_prefix('~')?;
    let (name, _) = user.split_once('/').unwrap_or((user, ""));
    let entry = stack_name(name) || (!name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()));
    entry.then(|| format!("~{}", &user[name.len()..]))
}

/// The most names taken from the end of a path below an unknown folder.
///
/// The folder is dynamic. Each tail is tried as a path in
/// the home directory. A path of a key or a credential is never deeper than
/// that below the home directory.
const MOST_TAIL: usize = 8;

/// A path on PowerShell's `Temp:` drive, as the part of it below home.
///
/// The drive is the user's temporary folder, as `$env:TEMP` is.
fn in_temp(rest: &str) -> String {
    format!("\\AppData\\Local\\Temp\\{rest}")
}

/// What a PowerShell provider holds when it is the session's own.
///
/// The answer also gives the words for it.
///
/// The provider is named by its own name (`Environment`,
/// `Microsoft.PowerShell.Core\Variable`) or a drive of it (`env`,
/// `variable`, lower case). It holds the session's environment or its
/// variables.
fn session(name: &str) -> Option<Place> {
    match name {
        "env" | "environment" => Some(Place::Session(SessionKind::Environment)),
        "variable" => Some(Place::Session(SessionKind::Variables)),
        _ => None,
    }
}

/// A drive the line makes with `New-PSDrive`.
///
/// It holds the drive's name, lower case, when it is written out. It also holds
/// whether its provider is the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MadeDrive {
    /// The drive's name; `None` when it is dynamic.
    pub(crate) name: Option<String>,
    /// Whether the provider is the registry, written out.
    pub(crate) registry: bool,
}

/// Judges path arguments against the caller's directories.
///
/// Named apart from [`milo_guards_core::Resolver`], which it wraps.
pub(crate) struct ShellResolver {
    core: milo_guards_core::Resolver,
    /// Whether a plain relative path (see [`plain_relative`]) is the agent's
    /// own.
    ///
    /// It is when the working directory is in a workspace that holds no key.
    clear: Clear,
    /// Whether the caller names any secret (`Paths::secrets`) or protects any
    /// path.
    ///
    /// Only then is a path looked up among the named secrets, and among
    /// core's own under a protected path (see
    /// [`ShellResolver::named_secret`]).
    named: bool,
    /// Whether the caller names a link (`Paths::links`).
    ///
    /// It also says whether the caller names one with a wildcard or a brace in
    /// its name.
    linked: Linked,
    /// The drive the working directory is on, upper case.
    ///
    /// It is `None` when the working directory is on no drive.
    cwd_drive: Option<char>,
    /// Whether the caller names the root of Git Bash or Cygwin as a drive
    /// mount.
    ///
    /// See [`mounts_windows`].
    mounted: bool,
    /// The directories, kept for `effect` only (see [`ShellResolver::keep`]).
    paths: Option<Paths>,
    /// The drives the line makes with `New-PSDrive`, by lower-case name.
    ///
    /// Each holds whether every drive of that name is a registry one.
    made: HashMap<String, bool>,
    /// Whether the line makes a drive whose name is dynamic.
    made_unknown: bool,
    /// The places already found for the line (see [`ShellResolver::place_spelled`]).
    placed: std::cell::RefCell<HashMap<PlacedKey, Place>>,
}

/// Whether a plain relative path (see [`plain_relative`]) from the working
/// directory can be a secret.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Clear {
    /// No: the working directory is in a workspace that holds no key.
    Yes,
    /// Only a path the caller named counts.
    ///
    /// The workspace holds no key of core's own. So such a path is only looked
    /// up among the named ones (see [`ShellResolver::secret`]).
    ButNamed,
    /// It may be any.
    No,
}

/// How [`ShellResolver::locate`] reads a path.
///
/// It reads it as one of:
/// - a path written into. A folder that only holds a protected path is not
///   a write of it.
/// - a path it holds;
/// - that, with the names of file a search there may act on (see
///   [`ShellResolver::place_picked`]).
#[derive(Clone, Copy)]
enum LocateMode<'a> {
    Into,
    Holding,
    Picked(&'a dyn Fn(&str) -> bool),
    /// As `Holding`, but of the name itself.
    ///
    /// A path that ends at a link the caller named is the link, not what it
    /// points to (`rm`, `mv`).
    Name,
}

/// A spelling asked for at a place, with how it was asked.
///
/// It is the key of what [`ShellResolver::place_spelled`] keeps.
#[derive(Debug, PartialEq, Eq, Hash)]
struct PlacedKey {
    text: String,
    shell: Shell,
    hidden: bool,
    holding: Hold,
}

/// How a place is asked for (see [`LocateMode`]).
///
/// It is asked for as the item and what it holds, as what is written into it,
/// or as the name itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Hold {
    Whole,
    Into,
    Name,
}

/// The most places [`ShellResolver::place_spelled`] keeps for a line.
///
/// It is also the longest spelling it keeps one for. Past either, a path is
/// placed again each time, as before.
const MOST_PLACED: usize = 4_096;
const LONGEST_PLACED: usize = 1_024;

/// What a read of a path reaches.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathReads {
    /// The files a pattern picks, or the one the path names.
    Pattern,
    /// A folder and everything below it.
    Folder,
}

/// What a reader does with the links it meets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Links {
    /// It reads them as they are.
    Kept,
    /// It opens what they point to.
    Followed,
}

impl ShellResolver {
    /// Whether the paths describe a Windows machine.
    ///
    /// There a list of folders is split at `;`, whatever the shell of the line.
    pub(crate) fn windows_machine(&self) -> bool {
        self.core.flavour() == Flavour::Windows
    }

    /// What follows `~name` in `text`, when `name` is the caller's own user.
    ///
    /// The caller gave that user's home directory.
    ///
    /// So `~me/work` is `~/work`, and the answer is `/work`. It is `None` for
    /// any other word, another user's home directory included.
    pub(crate) fn own_home<'a>(&self, text: &'a str, shell: Shell) -> Option<&'a str> {
        let user = text.strip_prefix('~')?;
        let (name, _) = user.split_once('/').unwrap_or((user, ""));
        (shell == Shell::Posix
            && user_homes(text, Flavour::Posix).is_some()
            && self.core.is_own_name(name))
        .then(|| &user[name.len()..])
    }

    /// Whether `text` is another user's home directory in a POSIX shell.
    ///
    /// Examples are `~user` and `~user/x`; the caller's own, `~me`, is the
    /// home directory. The classifier reads it as each place it may be (see
    /// home directory. The classifier reads it as each place it may be (see
    /// [`user_homes`]). But a place the line reads is not one that can be
    /// spelled out as a path. So what only reads it is still dynamic. What
    /// writes it may write a disk (`dd of=~user/x`), since a system may keep a
    /// user's home in `/dev`.
    pub(crate) fn other_home(&self, text: &str, shell: Shell) -> bool {
        shell == Shell::Posix
            && matches!(start(text, shell), PathStart::Unknown)
            && user_homes(text, Flavour::Posix).is_some()
            && self.own_home(text, shell).is_none()
    }

    pub(crate) fn new(paths: &Paths) -> Self {
        let core = milo_guards_core::Resolver::new(paths);
        Self {
            clear: if core.cwd_is_clear() {
                Clear::Yes
            } else if core.cwd_is_clear_but_for_named() {
                Clear::ButNamed
            } else {
                Clear::No
            },
            named: !paths.secrets.is_empty() || !paths.protected.is_empty(),
            linked: if core.wild_links() {
                Linked::Wild
            } else if paths.links.is_empty() {
                Linked::None
            } else {
                Linked::Named
            },
            core,
            cwd_drive: directory_drive(&paths.cwd.to_string_lossy()),
            mounted: mounts_windows(paths),
            paths: None,
            made: HashMap::new(),
            made_unknown: false,
            placed: std::cell::RefCell::new(HashMap::new()),
        }
    }

    /// Whether the caller names the root of Git Bash or Cygwin as a drive
    /// mount.
    ///
    /// Such a root only exists on Windows.
    pub(crate) fn mounted(&self) -> bool {
        self.mounted
    }

    /// Adds the drives the line makes with `New-PSDrive`.
    ///
    /// Every path on such a drive is then read as that drive's provider (see
    /// [`ShellResolver::made_drive`]).
    pub(crate) fn add_made_drives(&mut self, made: &[MadeDrive]) {
        self.placed.get_mut().clear();
        for drive in made {
            match &drive.name {
                Some(name) => {
                    let registry = self.made.entry(name.clone()).or_insert(true);
                    *registry &= drive.registry;
                }
                None => self.made_unknown = true,
            }
        }
    }

    /// Where a PowerShell path on a drive the line makes lands.
    ///
    /// It lands in the registry for a registry drive. For any other drive it is
    /// dynamic, since a file system drive's root is not followed. Once the line
    /// makes a drive whose name is dynamic, every path on a drive is dynamic, a
    /// disk's included. It is `None` for a path on no such drive.
    fn made_drive(&self, text: &str, shell: Shell) -> Option<Place> {
        if shell != Shell::PowerShell || (self.made.is_empty() && !self.made_unknown) {
            return None;
        }
        let (name, _) = named(text, shell)?;
        if self.made_unknown {
            return Some(Place::Unknown);
        }
        self.made.get(&name.to_ascii_lowercase()).map(|&registry| {
            if registry {
                Place::Registry
            } else {
                Place::Unknown
            }
        })
    }

    /// Keeps the workspace folders, which only `effect` asks for.
    ///
    /// It asks whether a path is inside a workspace folder whatever else it is.
    /// It also asks for the workspace folders themselves. `judge` does not keep
    /// them.
    pub(crate) fn keep_workspace_folders(&mut self, paths: &Paths) {
        self.paths = Some(paths.clone());
    }

    /// The workspace folders, as spelled, when kept.
    pub(crate) fn workspaces(&self) -> Vec<String> {
        self.paths.as_ref().map_or_else(Vec::new, |paths| {
            paths
                .workspaces
                .iter()
                .map(|folder| folder.to_string_lossy().into_owned())
                .collect()
        })
    }

    /// Whether `arg` is a path inside a workspace folder, or the folder itself.
    ///
    /// `arg` is already joined to where an earlier `cd` moved. This holds
    /// however else it is judged. A protected path or a startup file in the
    /// workspace is inside it, which the place of either does not say.
    ///
    /// It is judged by the spelling alone, as the paths are: by their keys,
    /// which are the same for every spelling of one file. A pattern is
    /// judged by the folder it starts in. `false` for what cannot be read
    /// that far.
    pub(crate) fn inside_workspace(&self, arg: &Arg, shell: Shell) -> bool {
        let (Some(text), Some(paths)) = (arg.known(), self.paths.as_ref()) else {
            return false;
        };
        let shell = self.reading(text, shell);
        if brace_list(text) {
            return false;
        }
        if self.made_drive(text, shell).is_some() {
            return false;
        }
        let flavour = flavour(shell);
        let folder = pattern_folder(text);
        let temp;
        let spelling = match start(&folder, shell) {
            PathStart::Plain => Spelling::Plain(&folder),
            PathStart::Home(rest) => Spelling::Home(rest),
            PathStart::Temp(rest) => {
                temp = in_temp(rest);
                Spelling::Home(&temp)
            }
            _ => return false,
        };
        let Some(key) = self.core.key(spelling, flavour) else {
            return false;
        };
        paths.workspaces.iter().any(|workspace| {
            // A workspace folder is read as the caller spelled it: a
            // Windows path is one in a POSIX shell too (Git Bash on a
            // Windows machine), as the places are.
            let text = workspace.to_string_lossy();
            self.core
                .key(Spelling::Plain(&text), spelled_flavour(&text, flavour))
                .is_some_and(|folder| {
                    key == folder
                        || key.starts_with(&folder)
                            && (folder.ends_with('|') || key[folder.len()..].starts_with('/'))
                })
        })
    }

    /// Whether reading `arg` can reach a secret that its place does not say.
    ///
    /// The path `arg` is joined to where an earlier `cd` moved. It is read as
    /// a pattern the shell expands. When `reads` says a folder, it is read as
    /// a folder with everything below it. What cannot be spelled out can
    /// reach one.
    pub(crate) fn reaches_secret(
        &self,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
        reads: PathReads,
    ) -> bool {
        let deep = reads == PathReads::Folder;
        let Some(text) = arg.known() else {
            return true;
        };
        let shell = self.reading(text, shell);
        if brace_list(text) {
            return true;
        }
        if device(text, shell).is_some() {
            return false;
        }
        if let Some(place) = self.made_drive(text, shell) {
            return place == Place::Unknown;
        }
        let flavour = flavour(shell);
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                let provider = qualifier.rsplit('\\').next().unwrap_or(qualifier);
                return provider.eq_ignore_ascii_case("filesystem")
                    && self.reaches_secret(&Arg::Known(rest.to_string()), shell, hidden, reads);
            }
        }
        match start(text, shell) {
            PathStart::Plain => {
                self.core
                    .reaches_secret(Spelling::Plain(text), flavour, hidden, deep)
            }
            PathStart::Home(rest) => {
                self.core
                    .reaches_secret(Spelling::Home(rest), flavour, hidden, deep)
            }
            PathStart::Temp(rest) => {
                self.core
                    .reaches_secret(Spelling::Home(&in_temp(rest)), flavour, hidden, deep)
            }
            PathStart::Provider(..) => false,
            PathStart::DriveRelative(letter, rest) => {
                self.on_cwd_drive(letter, rest).is_some_and(|rest| {
                    self.core
                        .reaches_secret(Spelling::Plain(rest), flavour, hidden, deep)
                })
            }
            PathStart::Unknown => true,
        }
    }

    /// The shell whose spelling `text` is read in.
    ///
    /// On a Windows machine, with the working directory on a drive, some
    /// POSIX words are the Windows path:
    /// - a word that starts with a drive and a separator (`C:/Users/me`,
    ///   `C:\Users\me`);
    /// - a word that starts with the prefix of the device namespace or of a
    ///   long path (a disk, a volume, a share).
    ///
    /// Git Bash, MSYS2 and Cygwin open it so, and hand it on so to a Windows
    /// program. It is read as cmd reads a path, since it is one of Windows'.
    /// Any other text is read as `shell` reads it.
    fn reading(&self, text: &str, shell: Shell) -> Shell {
        if shell == Shell::Posix
            && self.cwd_drive.is_some()
            && (starts_with_drive(text)
                || starts_with_admin_share(text)
                || starts_with_device_prefix(text))
        {
            Shell::Cmd
        } else {
            shell
        }
    }

    /// The shell whose spelling `arg`, written from `dir`, is read in.
    ///
    /// See [`reading`](Self::reading). It is the path's own shell. For a
    /// relative path it is the folder's, which the path is joined to.
    fn reading_of(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> Shell {
        let Some(text) = arg.known() else {
            return shell;
        };
        let own = self.reading(text, shell);
        if own != shell || text.starts_with(['/', '~']) {
            return own;
        }
        dir.and_then(Arg::known)
            .map_or(shell, |dir| self.reading(dir, shell))
    }

    /// The path `rest` names on `letter`'s drive, from the working directory.
    ///
    /// This works only when the working directory is on that drive.
    ///
    /// It is `None` on any other drive, whose own working directory is not
    /// known.
    fn on_cwd_drive<'a>(&self, letter: char, rest: &'a str) -> Option<&'a str> {
        (self.cwd_drive == Some(letter.to_ascii_uppercase())).then_some(rest)
    }

    /// A key for the single file `arg` names from `dir`.
    ///
    /// It is `None` when `arg` is not one definite file: a device, a wildcard,
    /// a brace list, or unknown.
    pub(crate) fn file_key(&self, dir: Option<&Arg>, arg: &Arg, shell: Shell) -> Option<String> {
        let shell = self.reading_of(dir, arg, shell);
        // A device is the same in any folder: read it before the join.
        if is_device(arg, shell) {
            return None;
        }
        let arg = within(dir, arg, shell);
        let text = arg.known()?;
        if brace_list(text)
            || device(text, shell).is_some()
            || glob::has_wildcard(text)
            || self.made_drive(text, shell).is_some()
        {
            return None;
        }
        let flavour = flavour(shell);
        match start(text, shell) {
            PathStart::Plain => self.core.key(Spelling::Plain(text), flavour),
            PathStart::Home(rest) => self.core.key(Spelling::Home(rest), flavour),
            PathStart::Temp(rest) => self.core.key(Spelling::Home(&in_temp(rest)), flavour),
            PathStart::Provider(name, rest) => {
                let parts = milo_guards_core::spelling::parts(rest, flavour).join("/");
                Some(format!("{name}:|{}", parts.to_ascii_lowercase()))
            }
            PathStart::DriveRelative(letter, rest) => {
                if let Some(rest) = self.on_cwd_drive(letter, rest) {
                    return self.core.key(Spelling::Plain(rest), flavour);
                }
                let parts = milo_guards_core::spelling::parts(rest, flavour).join("/");
                let letter = letter.to_ascii_uppercase();
                Some(format!("{letter}:~|{}", parts.to_ascii_lowercase()))
            }
            PathStart::Unknown => None,
        }
    }

    /// The words for a place that holds keys without being one.
    ///
    /// Such a place is the home directory, a folder holding it, or the root of
    /// the disk. Reading a folder all the way down reads what is in it.
    pub(crate) fn holder(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
        links: Links,
    ) -> Option<Cow<'static, str>> {
        let shell = self.reading_of(dir, arg, shell);
        // A plain name holds no home directory, named secrets or not.
        if dir.is_none()
            && self.clear != Clear::No
            && arg.known().is_some_and(|text| plain_relative(text, shell))
        {
            return None;
        }
        let arg = within(dir, arg, shell);
        let text = arg.known()?;
        let holds = |place: Place| {
            matches!(place, Place::Home { .. } | Place::Top(TopKind::DiskRoot))
                .then(|| place.into_words())
        };
        if let Some(words) = holds(self.place_of(text, shell, hidden, Hold::Whole)) {
            return Some(words);
        }
        // A folder that holds a link the caller named holds what the link
        // lands on, for a reader that follows the links it meets.
        if links == Links::Followed {
            let linked = self.linked_of(text, shell);
            if linked.is_some() {
                return linked;
            }
        }
        // A POSIX pattern part that can match `..` (`.*`) may be the parent:
        // each reading core gives is asked, as `place` asks them all.
        if shell != Shell::Posix || !glob::has_wildcard(text) || brace_list(text) {
            return None;
        }
        let spelling = match start(text, shell) {
            PathStart::Plain => Spelling::Plain(text),
            PathStart::Home(rest) => Spelling::Home(rest),
            _ => return None,
        };
        self.core
            .places(spelling, Flavour::Posix, hidden)
            .into_iter()
            .find_map(holds)
    }

    /// The words for where a named link at or below `arg` lands.
    ///
    /// The link is one the caller named, and `arg` is written from `dir`. This
    /// is for a tool that follows the links it meets (see
    /// [`milo_guards_core::Resolver::linked_holder`]).
    pub(crate) fn linked(
        &self,
        dir: Option<&Arg>,
        arg: &Arg,
        shell: Shell,
    ) -> Option<Cow<'static, str>> {
        if self.linked == Linked::None {
            return None;
        }
        let arg = within(dir, arg, shell);
        self.linked_of(arg.known()?, shell)
    }

    fn linked_of(&self, text: &str, shell: Shell) -> Option<Cow<'static, str>> {
        if self.linked == Linked::None || brace_list(text) {
            return None;
        }
        match start(text, shell) {
            PathStart::Plain => self
                .core
                .linked_holder(Spelling::Plain(text), flavour(shell)),
            PathStart::Home(rest) => self
                .core
                .linked_holder(Spelling::Home(rest), flavour(shell)),
            _ => None,
        }
    }

    /// What the kernel serves that `text` names, in a POSIX shell: see
    /// [`milo_guards_core::Resolver::kernel`].
    fn kernel(&self, text: &str, shell: Shell) -> Option<Cow<'static, str>> {
        if shell != Shell::Posix || brace_list(text) {
            return None;
        }
        let spelling = match start(text, shell) {
            PathStart::Plain => Spelling::Plain(text),
            PathStart::Home(rest) => Spelling::Home(rest),
            _ => return None,
        };
        self.core
            .kernel(spelling, Flavour::Posix)
            .map(Cow::Borrowed)
    }
}

/// The home directory names that `arg`, written from an unknown `dir`, may be.
///
/// `arg` is a plain relative name (see [`plain_relative`]), one that climbs
/// with `..` included. `dir` is a dynamic folder, and may be in the home
/// directory:
/// - after a `cd` the guard cannot follow, a name may be in the home directory;
/// - after a `cd` to a folder below a dynamic part, a name may be in the folder
///   of that name below the home directory.
///
/// The folder and `arg` are read as the one word that spells them, each
/// tail of its names a path (see [`below_unknown_folder`]). The folder may
/// be the root of the disk, or the one that holds the home directory. Then
/// `arg` reaches it by its tails, as `cat "$X"/me/.ssh/id_rsa` does.
///
/// Nothing when `dir` is known or where the line began, or `arg` is not such
/// a name. cmd has no `~`. But the guard spells `%USERPROFILE%` so, and reads
/// cmd's names so too.
pub(crate) fn in_unknown_folders(
    dir: Option<&Arg>,
    arg: &Arg,
    shell: Shell,
    windows: bool,
) -> Vec<Arg> {
    let Some(dir) = dir.filter(|dir| dir.known().is_none()) else {
        return Vec::new();
    };
    // A name that climbs (`../me/.ssh/id_rsa`, `a/../me/.ssh/id_rsa`) is
    // read by the tails of the names around the `..`, so it is plain when
    // the names it keeps are.
    let kept = |text: &str| {
        let kept: Vec<&str> = text
            .split(['/', '\\'])
            .filter(|part| *part != "..")
            .collect();
        plain_relative(&kept.join("/"), shell)
    };
    let Some(text) = arg.known().filter(|text| kept(text)) else {
        return Vec::new();
    };
    let sep = if shell == Shell::Posix { '/' } else { '\\' };
    let mut tails = below_unknown_folder_then(dir, Some(text), shell, windows);
    // A folder that names no dynamic part is any folder.
    if tails.is_empty() {
        let any = Arg::Template {
            text: crate::arg::OPAQUE.to_string(),
            source: Box::default(),
            runs: false,
        };
        tails = below_unknown_folder_then(&any, Some(text), shell, windows);
    }
    std::iter::once(format!("~{sep}{text}"))
        .chain(tails)
        .map(Arg::Known)
        .collect()
}

/// Whether a path is only a name or a few, from the working directory.
///
/// It holds plain characters: no `..`, no `~`, no drive, no variable, no root.
/// In a workspace that holds no key it lands in the workspace.
fn plain_relative(text: &str, shell: Shell) -> bool {
    !text.is_empty()
        && !text.starts_with(['/', '\\'])
        && text.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'_' | b'-'
                        | b'.'
                        | b'/'
                        | b'\\'
                        | b' '
                        | b'+'
                        | b','
                        | b'*'
                        | b'?'
                        | b'['
                        | b']'
                )
        })
        && text.split(['/', '\\']).all(|part| part != "..")
        // A POSIX pattern part that can match `..` (`.*`, `.?`) climbs in an
        // old shell.
        && (shell != Shell::Posix
            || text.split('/').all(|part| {
                !(part.starts_with('.')
                    && glob::has_wildcard(part)
                    && glob::matches(part, "..", Flavour::Posix, WILDCARD_SKIPS_DOT))
            }))
}

/// A Windows path with what makes its name unreadable taken off each part.
///
/// That is a stream (`id_rsa::$DATA`, `id_rsa:x`, `.ssh::$INDEX_ALLOCATION`),
/// and the dots and spaces Windows drops from the end of a name. A drive's
/// own colon stays. It is `None` when nothing is taken off.
fn without_streams(text: &str) -> Option<String> {
    let mut changed = false;
    let parts: Vec<&str> = text
        .split(['/', '\\'])
        .map(|part| {
            let drive = part.len() == 2 && part.ends_with(':');
            let name = if drive {
                part
            } else {
                part.split(':').next().unwrap_or(part)
            };
            let name = if matches!(name, "." | "..") {
                name
            } else {
                name.trim_end_matches([' ', '.'])
            };
            changed |= name.len() != part.len();
            name
        })
        .collect();
    // The separators are put back as `\`, which Windows reads as it reads `/`.
    changed.then(|| parts.join("\\"))
}

#[cfg(test)]
mod tests {
    use super::names::{extension, last_name};
    use super::*;

    #[test]
    fn a_last_name_is_read_by_the_rules_of_the_shell_given() {
        for (text, posix, windows) in [
            ("a/b.py", Some("b.py"), Some("b.py")),
            (r"a\b.py", Some(r"a\b.py"), Some("b.py")),
            ("C:.py", Some("C:.py"), Some(".py")),
            ("C:x.py", Some("C:x.py"), Some("x.py")),
            ("src/", Some("src"), Some("src")),
            (r"src\", Some(r"src\"), Some("src")),
            ("a/..", None, None),
            ("/", None, None),
            ("C:", Some("C:"), None),
        ] {
            assert_eq!(last_name(text, Shell::Posix), posix, "{text}");
            assert_eq!(last_name(text, Shell::PowerShell), windows, "{text}");
            assert_eq!(last_name(text, Shell::Cmd), windows, "{text}");
        }
    }

    #[test]
    fn an_extension_is_read_as_std_reads_one_whatever_the_host() {
        for (text, posix, windows) in [
            ("build.ts", Some("ts"), Some("ts")),
            ("a/b.tar.gz", Some("gz"), Some("gz")),
            (".bashrc", None, None),
            ("x/.bashrc", None, None),
            (".x.rb", Some("rb"), Some("rb")),
            ("foo.", Some(""), Some("")),
            (".", None, None),
            ("noext", None, None),
            ("C:.py", Some("py"), None),
            (r"a.d\b", Some(r"d\b"), None),
            (r"C:\x\s.PY", Some("PY"), Some("PY")),
        ] {
            assert_eq!(extension(text, Shell::Posix), posix, "{text}");
            assert_eq!(extension(text, Shell::PowerShell), windows, "{text}");
        }
    }
}
