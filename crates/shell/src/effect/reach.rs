//! Where the reads of a line land, for [`super::Reach`].
//!
//! A line reads:
//!
//! - what its file operands name;
//! - the source of each `<` redirect;
//! - the folder a lister lists;
//! - the working folder, when a reader with no file operand reads it
//!   without being told (`ls`, `rg TODO`, `git status`).
//!
//! The module `effect` already places each of the first two to judge them.
//! So saying where they land costs nothing more. The rest is read here.
//!
//! `Reach` is about reading what is not the project's. A read is `Beyond`
//! when its place is beyond the workspace: the home folder, a system folder,
//! or another folder of the disk. A read is `Beyond` too when it is a secret
//! ([`Sensitivity::Secret`]: a key, a credential), even inside the
//! workspace. The repository's own history, a startup file and the caller's
//! protected paths stay `Workspace` when they are inside it. Protecting them
//! is about writes. What cannot be placed is `Beyond`, never the workspace.
//!
//! Some readers go below the folders they name: a recursive search, or a
//! listing of every name. Such a reader reaches whatever is below them, so
//! it is deep. A deep read of a folder that holds a secret is `Beyond`. A
//! reader is shallow only when its table entry marks it so for the flags it is
//! given. Anything recursive or unknown is deep. A wildcard is judged by
//! what it can pick.

use milo_guards_core::spelling::{glob, verbatim};
use milo_guards_core::Sensitivity;

use super::operands::{takes_no_paths, Context, Opened};
use super::paths::Landed;
use super::RawEffect;
use crate::arg::{shape, FlagShape};
use crate::path::{self, PathReads, Place};
use crate::unit::{moves_to, Arg, Unit};
use crate::Shell;

mod flags;

use self::flags::{only_listed, DU, FD, FIND, GREP, LS, RG};

/// How a unit reads the places it names.
///
/// It tells whether its wildcards match a leading dot, whether it goes below the
/// folders it names, and how it walks them.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Manner {
    pub(super) dotglob: bool,
    pub(super) deep: bool,
    pub(super) walk: FolderWalk,
    /// Whether a deep read opens what it finds through the links it meets.
    ///
    /// Then a folder holds what the links the caller names below it land on.
    pub(super) follows: bool,
}

impl Manner {
    /// Returns the same unit, reading only what a place names and nothing below it.
    pub(super) fn shallow(self) -> Self {
        Self {
            deep: false,
            walk: FolderWalk::No,
            follows: false,
            ..self
        }
    }
}

/// How a unit walks the folders it names, for the paths a line reads.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum FolderWalk {
    /// It does not walk the folders it names.
    ///
    /// It opens only what it names, or goes into a folder (`cd`) and reads
    /// nothing below it.
    #[default]
    No,
    /// It walks them and does not open what it finds through symbolic links.
    Stays,
    /// It walks them and opens what it finds through symbolic links.
    Follows,
}

/// Returns how `unit`, a reader known as `key`, reads.
pub(super) fn how(unit: &Unit, key: &str, paths: bool) -> Manner {
    let deep = deep(unit, key);
    let walk = match () {
        () if !deep || moves_to(unit).is_some() => FolderWalk::No,
        // How a walk treats links is only asked for by the paths.
        () if !paths => FolderWalk::No,
        () if follows_links(unit, key) => FolderWalk::Follows,
        () => FolderWalk::Stays,
    };
    Manner {
        dotglob: unit.standing.dotglob,
        deep,
        walk,
        follows: deep && follows_links(unit, key),
    }
}

/// How a path read was written, once joined to where the line runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PathForm {
    /// The folder a `cd` moved to, with a relative operand after it.
    JoinedToFolder,
    /// A path the line wrote out whole: absolute, or from `~`.
    Whole,
}

impl PathForm {
    /// Returns the form [`PathForm::JoinedToFolder`] when `joined`, else
    /// [`PathForm::Whole`].
    fn joined_if(joined: bool) -> Self {
        if joined {
            Self::JoinedToFolder
        } else {
            Self::Whole
        }
    }
}

impl Context<'_> {
    /// Records a read of `arg`, written from `dir`, that lands at `place`.
    pub(super) fn land(
        &self,
        shell: Shell,
        dir: Option<&Arg>,
        arg: &Arg,
        place: Place,
        how: Manner,
    ) {
        let from = path::within(dir, arg, shell);
        // The text is the operand's own, or the folder it was joined to in
        // front of a relative one.
        let form = PathForm::joined_if(from != *arg);
        self.record(shell, &from, form, place, how);
    }

    /// Records a read of `from` that lands at `place`.
    ///
    /// The path `from` is already joined to where the line runs. Its `form`
    /// tells whether `from` is the folder a `cd` moved to with a relative
    /// operand after it, or a path the line wrote out whole.
    fn record(&self, shell: Shell, from: &Arg, form: PathForm, place: Place, how: Manner) {
        // Once a read is beyond the workspace the answer is settled, unless
        // the paths are asked for: those are every read, so each is kept.
        if self.beyond.get() && self.landed.is_none() {
            return;
        }
        // Some reads the guard could not finish placing: too many links, a link
        // it cannot place, or past the work the line may spend. Such a read is
        // of a dynamic place, so it is neither beyond nor known.
        if place == Place::Unknown && self.resolver.lost(None, from, shell) {
            self.lost.set(true);
            return;
        }
        if let (Some(landed), Some(text)) = (&self.landed, from.known()) {
            let (text, glob) = folder_read(text, shell);
            for folded in self.foldings(&text, form, shell) {
                landed.borrow_mut().push(Landed {
                    text: text.clone(),
                    folded,
                    glob: glob.clone(),
                    walk: how.walk,
                    shell,
                    stage: self.stage.get(),
                });
            }
        }
        let pattern = from.known().is_some_and(glob::has_wildcard);
        let beyond = self.place_beyond(place, from, shell, pattern)
            || self.reaches_secret_within(shell, from, pattern, how);
        // Past the work the line may spend, a pattern or a deep read may
        // reach anything: not beyond, not known.
        if beyond && self.resolver.lost(None, from, shell) {
            self.lost.set(true);
            return;
        }
        if beyond {
            self.beyond.set(true);
            if self.landed.is_none() {
                return;
            }
        }
        // A part like `.*` picks `..` too, in the shells whose patterns match
        // it: the folder above is read.
        if let Some(above) = from.known().and_then(|text| path::climb(text, shell)) {
            self.land_arg(shell, &Arg::Known(above), form, how.shallow());
        }
    }

    /// Whether what `from` reaches past its own place may be a secret.
    ///
    /// What it reaches is a link it follows, what a pattern can pick, or what a
    /// deep read goes below. The flag `pattern` tells whether `from` holds a
    /// wildcard.
    fn reaches_secret_within(&self, shell: Shell, from: &Arg, pattern: bool, how: Manner) -> bool {
        // What a pattern can pick, and what a deep read goes below, may be a
        // secret that the place of the folder does not say.
        (how.follows && self.resolver.linked(None, from, shell).is_some())
            || ((how.deep || pattern)
                && self
                    .resolver
                    .reaches_secret(
                    from,
                    shell,
                    how.dotglob,
                    if how.deep {
                        PathReads::Folder
                    } else {
                        PathReads::Pattern
                    },
                ))
            // A PowerShell or cmd wildcard is the program's own: with a recursion it
            // is a filter on every folder below the one it starts in.
            || (how.deep
                && pattern
                && shell != Shell::Posix
                && self.resolver.reaches_secret(
                    &Arg::Known(path::pattern_folder(from.text())),
                    shell,
                    how.dotglob,
                    PathReads::Folder,
                ))
    }

    /// Whether a read of `from` that lands at `place` is beyond the workspace.
    ///
    /// It is judged by the place alone. `pattern` says `from` has a wildcard.
    fn place_beyond(&self, place: Place, from: &Arg, shell: Shell, pattern: bool) -> bool {
        match place {
            Place::Inside
            | Place::Temp { exact: false }
            | Place::Null
            | Place::Workspace { exact: true } => false,
            Place::Sensitive(_, Sensitivity::Secret) => true,
            // The repository's history, a startup file and a protected path
            // are the workspace's own only when they are inside it. A
            // protected path the caller also named a secret is a secret.
            //
            // A pattern is placed by the most serious name it can pick,
            // which says nothing of the others. One that can pick a hidden
            // name is the repository's history (`*/.git`). So a pattern is
            // inside only when the folder it starts in is. For example,
            // `~/work/*/.env` starts in `~/work` and picks every project
            // there.
            // The history of a path written out is the workspace's own
            // `.git`, which is inside it.
            Place::Sensitive(_, Sensitivity::History) => {
                pattern && !self.resolver.inside_workspace(from, shell)
            }
            Place::Sensitive(_, Sensitivity::Startup) => {
                !self.resolver.inside_workspace(from, shell)
            }
            Place::Protected(_) => {
                !self.resolver.inside_workspace(from, shell)
                    || self.resolver.named_secret(None, from, shell).is_some()
            }
            Place::Temp { exact: true }
            | Place::Workspace { exact: false }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Session(_)
            | Place::Registry
            | Place::Disk
            | Place::Outside
            | Place::Unknown => true,
        }
    }

    /// Returns how many leading bytes of `text` the shell has already applied the
    /// `..` of.
    ///
    /// The path `text` is joined to where the line runs. There is one answer
    /// for each way the shell can have gone. A `cd` applies its own `..` by
    /// spelling: `cd src/..` is the folder `src` is in. So the folder the
    /// line moved to, and a `cd` target as a whole, are folded. Only a
    /// relative operand joined to that folder starts with it. A program
    /// opens a path the line wrote out whole (absolute, or `~`) from its
    /// first part, whatever it spells like the folder. A program opens the
    /// rest too, and gets a `..` after the link before it.
    ///
    /// A line that keeps the physical path (`cd -P`, `set -P`) may keep it
    /// for one `cd` and not another. The flag is the line's, and the last of
    /// `-L` and `-P` decides each `cd`. So which `cd` is physical is not told
    /// here. Such a line has the kept way (a `0`) as well as the folded one,
    /// and a caller checks both.
    ///
    /// Bash and zsh also fall back to the path as written when the folded
    /// folder does not exist. They check the folder before every `..` that
    /// follows a part. With `link -> /etc` and no `etc` beside it,
    /// `cd link/../etc/..` goes to `/`, not to the folded `<cwd>`. So a part
    /// after a `..` that climbed out of a part, anywhere in the folder, gives
    /// a second way. That way is the text with every `..` kept (a `0`). Both
    /// are returned for a caller to check. A folder with no part after such
    /// a `..` (`cd link/..`, `cd src/../..`) has one way.
    fn foldings(&self, text: &str, form: PathForm, shell: Shell) -> Vec<usize> {
        let (folded, second_way) = if self.cd_target.get() {
            (text.len(), dots_before_a_part(text, shell))
        } else {
            let dir = self.dir.borrow();
            match dir.as_deref().filter(|dir| {
                form == PathForm::JoinedToFolder
                    && text
                        .strip_prefix(dir)
                        // A pattern in the folder reduces to the folder itself,
                        // with nothing after it.
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            }) {
                Some(dir) => (dir.len(), dots_before_a_part(dir, shell)),
                None => (0, false),
            }
        };
        if (second_way || self.physical) && folded != 0 {
            vec![folded, 0]
        } else {
            vec![folded]
        }
    }

    /// Records a read of the text `text`, written from where `unit` runs.
    fn land_text(&self, unit: &Unit, text: &str, how: Manner) -> RawEffect {
        let from = path::within(
            unit.dir.as_deref(),
            &Arg::Known(text.to_string()),
            unit.shell,
        );
        let form = PathForm::joined_if(from.known() != Some(text));
        self.land_arg(unit.shell, &from, form, how)
    }

    /// Records a read of `from`, a path already joined to where the line runs.
    ///
    /// The `form` is as in [`record`](Self::record). It records the place the
    /// path lands, or `Unknown` when that cannot be said.
    fn land_arg(&self, shell: Shell, from: &Arg, form: PathForm, how: Manner) -> RawEffect {
        let mut place = self.resolver.place_joined(from, shell, how.dotglob);
        // Another user's home is read as the places it may be. But it is not
        // one that can be named as a path, so it stays dynamic.
        if from
            .known()
            .is_some_and(|text| self.resolver.other_home(text, shell))
        {
            place = Place::Unknown;
        }
        self.record(shell, from, form, place.clone(), how);
        if matches!(place, Place::Unknown) {
            RawEffect::Unknown
        } else {
            RawEffect::Reads
        }
    }
}

/// Whether a POSIX `text` has a part following a `..` that climbed out of one.
///
/// The part may be anywhere in it, and may or may not still be there at the
/// end. Examples are `link/../etc`, `link/../etc/..`, `a/../b/..` and
/// `/a/b/../c`. Texts without one are `link/..`, `src/../..` and `../x`.
///
/// The shell applies a `..` by spelling. But bash and zsh check the folder
/// before every `..` that follows a part. They go to the path as written
/// when that check fails. So `cd a/../nonexist/..` fails in them, although
/// the folded folder exists. Only a part after such a `..` can fail to
/// exist. The folder before it is a leading part of the text, which exists
/// when the text does. A `..` with no part before it climbs from the folder
/// the line is in, which is known.
fn dots_before_a_part(text: &str, shell: Shell) -> bool {
    if shell != Shell::Posix {
        return false;
    }
    // The parts that remain, and whether a part has come after a `..` that
    // climbed out of one.
    let mut kept = 0usize;
    let mut dotted = false;
    for name in text.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                if kept > 0 {
                    kept -= 1;
                    dotted = true;
                }
            }
            _ => {
                if dotted {
                    return true;
                }
                kept += 1;
            }
        }
    }
    false
}

/// Returns the place a read of `text` opens on disk, and a pattern's rest.
///
/// For a path it is the path itself. For a pattern it is the fixed folder the
/// pattern expands in (`src` for `src/*.rs`, `.` when no folder is written).
/// The rest of the pattern below it (`*.rs`) follows, since the names it
/// picks are the disk's.
fn folder_read(text: &str, shell: Shell) -> (String, Option<String>) {
    // What comes before the path proper is not part of the pattern: a long
    // path's `\\?\` holds a `?`, and PowerShell's `FileSystem::` a colon.
    let mut skip = 0;
    while let Some(len) = verbatim(&text[skip..])
        .map(|rest| text.len() - skip - rest.len())
        .or_else(|| {
            let (provider, _) = text[skip..]
                .split_once("::")
                .filter(|_| shell == Shell::PowerShell)?;
            Some(provider.len() + 2)
        })
    {
        skip += len;
    }
    let (prefix, body) = text.split_at(skip);
    if !glob::has_wildcard(body) {
        return (text.to_string(), None);
    }
    let folder = path::pattern_folder(body);
    let drive = shell != Shell::Posix
        && body.len() > 2
        && body.as_bytes()[0].is_ascii_alphabetic()
        && body.as_bytes()[1] == b':';
    let folder = match body[if drive { 2 } else { 0 }..].chars().next() {
        // `C:\*` expands in `C:\`, not in the drive's own working folder.
        Some(separator @ ('/' | '\\')) if drive && folder.len() == 2 => {
            format!("{folder}{separator}")
        }
        // `C:*` is the working folder of the drive.
        _ if drive && folder == "." => body[..2].to_string(),
        _ => folder,
    };
    // The rest is what is written after the folder, as written. When no
    // folder is written the folder is `.`, which is not in the text: a
    // leading dot is part of the pattern (`.a*/x`, `.*`).
    let separators = flavour_separators(shell);
    let rest = match body.strip_prefix(folder.as_str()) {
        Some(rest)
            if rest.is_empty()
                || rest.starts_with(separators)
                || folder.ends_with(separators)
                || folder.ends_with(':') =>
        {
            rest
        }
        _ => body,
    };
    let rest = rest.trim_start_matches(separators);
    (format!("{prefix}{folder}"), Some(rest.to_string()))
}

/// Returns the characters that separate the parts of a path for `shell`.
fn flavour_separators(shell: Shell) -> &'static [char] {
    if shell == Shell::Posix {
        &['/']
    } else {
        &['/', '\\']
    }
}

/// Returns what `unit`, a reader of its operands, also reads.
///
/// - The working folder, when nothing tells it where to look.
/// - The repository, for `git`.
/// - What its arguments name that the table does not call a place.
///
/// The answer is `Unknown` when the working folder itself is not known,
/// after a `cd` the guard cannot follow.
pub(super) fn reads(
    unit: &Unit,
    key: &str,
    opened: &Opened<'_>,
    how: Manner,
    context: &Context<'_>,
) -> RawEffect {
    // A `cd` reads its target, which `judge_unit` placed.
    if moves_to(unit).is_some() {
        return RawEffect::Reads;
    }
    let mut kind = RawEffect::Reads;
    if key == "git" {
        // `git -C a -C b` reads the repository at `a/b`: each folder is
        // relative to the one before it, and an absolute one starts over.
        let mut here = path::within(
            unit.dir.as_deref(),
            &Arg::Known(".".to_string()),
            unit.shell,
        );
        // Still the folder a `cd` moved to, until an absolute one starts over.
        let mut joined = unit.dir.is_some();
        for next in &opened.dirs {
            let after = path::within(Some(&here), next, unit.shell);
            joined &= after != **next;
            here = after;
        }
        kind = context.land_arg(unit.shell, &here, PathForm::joined_if(joined), how);
        git_paths(unit, opened, how, context);
    } else if implicit(unit, key, opened) {
        let dot = Arg::Known(".".to_string());
        let here = path::within(unit.dir.as_deref(), &dot, unit.shell);
        kind = context.land_arg(
            unit.shell,
            &here,
            PathForm::joined_if(unit.dir.is_some()),
            how,
        );
    }
    // `df` with no operand reports every disk that is mounted.
    if unit.shell == Shell::Posix && key == "df" && opened.operands == 0 {
        context.beyond.set(true);
    }
    let shallow = how.shallow();
    // `echo ~/.ssh/*` opens nothing, but the shell lists the folder.
    if unit.shell == Shell::Posix && takes_no_paths(unit.shell, key) {
        for text in unit.args.iter().filter_map(Arg::known) {
            if glob::has_wildcard(text) {
                context.land_text(unit, text, shallow);
            }
        }
    }
    // `find -newer FILE` reads the file's time.
    if unit.shell == Shell::Posix && key == "find" {
        let mut args = unit.args.iter().filter_map(Arg::known);
        while let Some(text) = args.next() {
            if text.starts_with("-newer") || matches!(text, "-anewer" | "-cnewer" | "-samefile") {
                if let Some(file) = args.next() {
                    context.land_text(unit, file, shallow);
                }
            }
        }
    }
    kind
}

/// Notes what `git` reads in its revisions and pathspecs: paths in the work tree.
///
/// Some are relative to the repository's root, not to the working folder
/// (`:/x`, `:(top)x`, `:x`, `REV:x`). The guard does not know where the root
/// is. So they are judged from the working folder and from each workspace
/// folder, and a read beyond either wins.
fn git_paths(unit: &Unit, opened: &Opened<'_>, how: Manner, context: &Context<'_>) {
    let shallow = how.shallow();
    let operands = opened.pathspecs.iter().copied();
    let places = opened.places.iter().map(AsRef::<Arg>::as_ref);
    for spec in operands.chain(places) {
        let Some(text) = spec.known() else {
            continue;
        };
        let GitPath { path, from_root } = git_path(text);
        context.land_text(unit, path, shallow);
        if from_root {
            for folder in context.resolver.workspaces() {
                let in_folder = Arg::Known(format!("{folder}/{path}"));
                context.land_arg(unit.shell, &in_folder, PathForm::Whole, shallow);
            }
        }
    }
}

/// A path a `git` operand names, and whether it starts at the repository's root.
struct GitPath<'a> {
    /// The path, with any pathspec magic or revision taken off.
    path: &'a str,
    /// Whether the path starts at the repository's root.
    from_root: bool,
}

/// Returns the path a `git` operand names (see [`GitPath`]).
///
/// These are relative to the root:
/// - `:/x`, `:(top)x` and every magic pathspec;
/// - `:x` and `:0:x`, the index;
/// - `REV:x`, unless `x` starts with `./` or `../`.
fn git_path(text: &str) -> GitPath<'_> {
    let relative = |rest: &str| {
        ["./", "../", ".\\", "..\\"]
            .iter()
            .any(|prefix| rest.starts_with(prefix))
    };
    if let Some(body) = text.strip_prefix(':') {
        // A pathspec with magic, or from the root (`:/x`), is the root's
        // whatever follows. `:x` and `:0:x` name a path in the index, from the
        // root unless it starts `./`.
        let (rest, from_root) = if let Some(magic) = body.strip_prefix('(') {
            (magic.split_once(')').map_or(body, |(_, rest)| rest), true)
        } else if let Some(rest) = body.strip_prefix(['/', '!', '^']) {
            (rest, true)
        } else {
            let rest = match body.split_once(':') {
                Some((stage, rest))
                    if !stage.is_empty() && stage.bytes().all(|b| b.is_ascii_digit()) =>
                {
                    rest
                }
                _ => body,
            };
            (rest, !relative(rest))
        };
        return GitPath {
            path: rest,
            from_root,
        };
    }
    match text.split_once(':') {
        // `C:\x` is a path.
        Some((drive, rest))
            if drive.len() == 1
                && drive.bytes().all(|b| b.is_ascii_alphabetic())
                && rest.starts_with(['/', '\\']) =>
        {
            GitPath {
                path: text,
                from_root: false,
            }
        }
        Some((_, rest)) => GitPath {
            path: rest,
            from_root: !relative(rest),
        },
        None => GitPath {
            path: text,
            from_root: false,
        },
    }
}

/// Whether the reader reads the working folder without being told to.
///
/// Every reader that is not known to read only its operands or its input
/// does, when it is given no operand to read.
fn implicit(unit: &Unit, key: &str, opened: &Opened<'_>) -> bool {
    if takes_no_paths(unit.shell, key) {
        return false;
    }
    let bare = opened.operands == 0;
    match unit.shell {
        Shell::Posix => match key {
            "cat" | "head" | "tail" | "wc" | "stat" | "realpath" | "diff" | "sort" | "file"
            | "less" | "df" => false,
            "grep" | "egrep" | "fgrep" => bare && grep_recursive(&unit.args),
            _ => bare,
        },
        Shell::PowerShell => match key {
            "get-content" | "cat" | "gc" | "type" | "select-string" | "sls" | "get-item"
            | "test-path" | "resolve-path" => false,
            _ => bare,
        },
        Shell::Cmd => match key {
            "type" | "findstr" => false,
            _ => bare,
        },
    }
}

/// Whether any argument asks for what `letters` or `longs` mean.
///
/// The `letters` are short flags, in a bundle. The `longs` are long options,
/// matched by any prefix of the name, as GNU programs read them. A dynamic
/// argument could ask for them.
fn asks(args: &[Arg], letters: &str, longs: &[&str]) -> bool {
    args.iter().any(|arg| {
        let Some(FlagShape {
            head,
            dynamic_tail: tail,
        }) = shape(arg)
        else {
            return true;
        };
        if let Some(long) = head.strip_prefix("--") {
            let name = long
                .split('=')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            return (tail && long.is_empty())
                || (!name.is_empty() && longs.iter().any(|full| full.starts_with(&name)))
                || (tail && !long.contains('='));
        }
        match head.strip_prefix('-') {
            Some(bundle) => tail || bundle.chars().any(|letter| letters.contains(letter)),
            None => head.is_empty() && tail,
        }
    })
}

/// Whether a `grep` is given a flag that makes it search folders.
///
/// The flags are `-r`, `-R`, `-d`, `--recursive` and `--directories`, by any
/// prefix of the name.
fn grep_recursive(args: &[Arg]) -> bool {
    asks(
        args,
        "rRd",
        &["recursive", "dereference-recursive", "directories"],
    )
}

/// Whether a PowerShell parameter list asks for `-Recurse` or `-Depth`.
///
/// Any prefix of the name counts (`-r`, `-Rec`), as PowerShell reads it.
fn powershell_recursive(args: &[Arg]) -> bool {
    args.iter().any(|arg| match arg.known() {
        None => true,
        Some(text) => text.strip_prefix('-').is_some_and(|name| {
            let name = name
                .split(':')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            !name.is_empty() && ("recurse".starts_with(&name) || "depth".starts_with(&name))
        }),
    })
}

/// Whether a cmd switch list asks for `/s`, every folder below.
fn cmd_recursive(args: &[Arg]) -> bool {
    args.iter().any(|arg| match arg.known() {
        None => true,
        Some(text) => text.strip_prefix(['/', '-']).is_some_and(|body| {
            body.split(':')
                .next()
                .is_some_and(|names| names.to_ascii_lowercase().contains('s'))
        }),
    })
}

/// Whether the reader goes below the folders it names.
///
/// It is shallow only when the table marks it so for the flags it is given. The
/// shallow readers are `cat` and the readers of files, `ls` and `diff`, a PowerShell listing
/// without recursion, and `grep` with no recursive flag. Everything else is
/// deep, a reader added later included.
fn deep(unit: &Unit, key: &str) -> bool {
    if takes_no_paths(unit.shell, key) {
        return false;
    }
    let args = unit.args.as_slice();
    match unit.shell {
        Shell::Posix => match key {
            "cat" | "head" | "tail" | "wc" | "stat" | "realpath" | "sort" | "file" | "less"
            | "df" => false,
            "ls" => asks(args, "R", &["recursive"]),
            "diff" => asks(args, "rR", &["recursive"]),
            "grep" | "egrep" | "fgrep" => grep_recursive(args),
            _ => true,
        },
        Shell::PowerShell => match key {
            "get-content" | "cat" | "gc" | "type" | "select-string" | "sls" | "get-item"
            | "test-path" | "resolve-path" => false,
            "get-childitem" => powershell_recursive(args),
            _ => true,
        },
        Shell::Cmd => match key {
            "type" => false,
            "dir" | "findstr" => cmd_recursive(args),
            _ => true,
        },
    }
}

/// Whether `cp` with `args` follows the links it is given.
///
/// It does when the last of its flags that says is `-L`, `-H` or
/// `--dereference`. A lower-case `-r` follows them on macOS and the BSDs,
/// where GNU's does not. On FreeBSD 13 and later it follows them even after
/// `-P`. So `-r` is read as following, the cautious side, unless a `-P` or
/// `--no-dereference` comes after it. A dynamic word may be any of them.
fn cp_follows(args: &[Arg]) -> bool {
    let mut follows = false;
    for arg in args {
        let Some(text) = arg.known() else {
            return true;
        };
        if text == "--" {
            break;
        }
        match text.strip_prefix("--") {
            Some(name) => match name.split('=').next().unwrap_or_default() {
                "dereference" => follows = true,
                "no-dereference" => follows = false,
                _ => {}
            },
            None if text.starts_with('-') => {
                for flag in text[1..].chars() {
                    match flag {
                        'L' | 'H' | 'r' => follows = true,
                        'P' => follows = false,
                        _ => {}
                    }
                }
            }
            None => {}
        }
    }
    follows
}

/// Whether a word of `args` is the flag `short` or one of the `long` flags.
///
/// The short flag may be alone or in a bundle (`-RL`). A dynamic word may be
/// one.
pub(super) fn flagged(args: &[Arg], short: char, long: &[&str]) -> bool {
    args.iter().any(|arg| match arg.known() {
        None => true,
        Some(text) => match text.strip_prefix("--") {
            Some(name) => long.contains(&name.split('=').next().unwrap_or_default()),
            None => text.starts_with('-') && text.len() > 1 && text[1..].contains(short),
        },
    })
}

/// Whether the reader opens what it finds through symbolic links.
///
/// This is about what it finds when it goes below the folders it names. It
/// does not follow links only when it is on this list of walkers that stay
/// out of them. Every flag it is given must also be one that walker's own
/// list says does not change that:
///
/// - `ls -R` and `du` (not `-L`, `-H`, `--dereference`);
/// - `grep -r` (not `-R`, `-S`);
/// - `rg` and `fd` (not `-L`, `--follow`);
/// - `find` (not `-L`, `-follow`, `-xtype`, and no `-exec` or `-ok`, which
///   open the names it finds);
/// - `git`, which reads the index and the objects and takes a link as a link
///   (not `--no-index`).
///
/// Any other flag, an abbreviation of one included, is taken to follow them.
/// So is any other reader, a reader added later and everything in
/// PowerShell and cmd included. The flags `find -H` and `grep -O` follow
/// only the folder named on the command line, which is the root. So they
/// stay on the list. The copiers and packers each say by their own flags
/// (see the comment below).
pub(super) fn follows_links(unit: &Unit, key: &str) -> bool {
    if unit.shell != Shell::Posix {
        return true;
    }
    let args = unit.args.as_slice();
    let flags = match key {
        "ls" => &LS,
        "du" => &DU,
        "grep" | "egrep" | "fgrep" => &GREP,
        "rg" => &RG,
        "fd" => &FD,
        "find" => &FIND,
        "git" => {
            return args
                .iter()
                .any(|arg| arg.known().is_none_or(|text| text == "--no-index"));
        }
        // Each copies or packs the links it meets as links, unless a flag
        // says to follow them:
        //
        // - `tar -h`;
        // - `cp -L`;
        // - `rsync -L`, and `-k`, `-K` for links to folders, and
        //   `--copy-unsafe-links` for those that leave it;
        // - `zip` without `-y`, as it follows them unless told not to.
        "tar" | "gtar" | "bsdtar" => return flagged(args, 'h', &["dereference"]),
        "cp" => return cp_follows(args),
        "rsync" => {
            return flagged(args, 'L', &["copy-links", "copy-unsafe-links"])
                || flagged(args, 'k', &["copy-dirlinks"])
                || flagged(args, 'K', &["keep-dirlinks"])
        }
        "zip" => return !flagged(args, 'y', &["symlinks"]),
        _ => return true,
    };
    !only_listed(args, flags)
}
