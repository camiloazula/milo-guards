//! Which arguments of a reader are places it opens, for [`super::of`].
//!
//! It also says whether the guard can name each place. A reader of a dynamic
//! place may read a network device or a share, so it is not reads-only. But
//! only what the program opens as a file is a place. A pattern, a count or an
//! author is not one (`grep "$P" .`, `head -n "$N" x`). Each reader's table
//! entry says which arguments are places.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};

use super::paths::Landed;
use super::reach::{self, Manner};
use super::{git, git_subcommand, OptionKind};
use crate::path::{Access, Place, Scope, ShellResolver};
use crate::unit::{Arg, Stage, Unit};
use crate::Shell;

mod listed_paths;
mod specs;

use self::listed_paths::path_args;
pub(crate) use self::listed_paths::path_places;
pub(super) use self::listed_paths::Opened;
use self::specs::{
    none, OperandSpec, ARCHIVE, AWK, BASE64, BAT, CMP, CUT, DF, DIFF, DU, EXPAND, FD, FILE, FOLD,
    GPG, GREP, HEAD, HEXDUMP, LESS, LS, NL, NONE, OD, PASTE, REALPATH, RG, SED, SORT, STAT,
    STRINGS, TAC, TAIL, TAR, UNIQ, WC, XXD, ZIP,
};
use crate::arg::{dashed, shape, FlagShape};
use crate::words::expansions::expansions;

/// What judging a unit needs besides the unit.
pub(super) struct Context<'a> {
    pub(super) resolver: &'a ShellResolver,
    /// The first unit at each pipeline stage, for what a stage is handed.
    pub(super) producers: HashMap<(usize, usize), &'a Unit>,
    /// Whether a read of the line landed beyond the workspace so far, for
    /// [`super::Reach`].
    pub(super) beyond: Cell<bool>,
    /// Whether a read was lost on its way.
    ///
    /// It is lost through more links than are followed, a link that cannot
    /// be read or placed, or past the work the line may spend. Then the
    /// line's effect is not known, and no read is beyond for it.
    pub(super) lost: Cell<bool>,
    /// Where each read landed, as written, when the caller asks for the paths.
    ///
    /// It is `None` otherwise, so that `effect` pays nothing for them.
    pub(super) landed: Option<RefCell<Vec<Landed>>>,
    /// The pipeline stages whose listing a later stage hands to a name opener.
    ///
    /// Each is kept as (pipeline, index). The opener is a program that opens
    /// the names.
    pub(super) followed: RefCell<BTreeSet<(usize, usize)>>,
    /// The stage of the unit being read.
    pub(super) stage: Cell<Option<Stage>>,
    /// Whether the line keeps the physical path as its working directory
    /// (`cd -P`) somewhere.
    ///
    /// A `cd` of it may follow links before it applies a `..`. The flag is
    /// the line's and not each `cd`'s, so a read is listed both ways.
    pub(super) physical: bool,
    /// The folder the unit being read runs in, as written.
    ///
    /// It is where a `cd` moved the line.
    pub(super) dir: RefCell<Option<String>>,
    /// Whether the unit being read is a `cd`, whose target's `..` the shell
    /// applies itself.
    ///
    /// Bash and zsh fall back to the physical path when the folded folder does
    /// not exist. So a target is also listed as kept.
    pub(super) cd_target: Cell<bool>,
    /// What [`place_kind`] answered for each place read so far.
    ///
    /// A unit is read from each folder a `cd` before it may have left the
    /// line in. A folder stays one of those for the units after it, so the
    /// same place is asked for again.
    pub(super) placed: RefCell<HashMap<PlaceKey, (OptionKind, Option<Place>)>>,
    /// Where each folder a `cd` goes into lands, asked once for the same
    /// reason.
    pub(super) entered: RefCell<HashMap<PlaceKey, Place>>,
}

/// Returns where `target` lands, a folder that a `cd` from `scope`'s folder goes into.
///
/// It is asked once for each (see [`Context::entered`]).
pub(super) fn entered(
    context: &Context<'_>,
    shell: Shell,
    scope: Scope<'_>,
    target: &Arg,
) -> Place {
    let key = PlaceKey {
        shell,
        dir: scope.dir.cloned(),
        arg: target.clone(),
        hidden: scope.hidden,
    };
    if let Some(place) = context.entered.borrow().get(&key) {
        return place.clone();
    }
    let place = if target
        .known()
        .is_some_and(|text| context.resolver.other_home(text, shell))
    {
        Place::Unknown
    } else {
        context.resolver.place(scope, target, shell, Access::Item)
    };
    context.entered.borrow_mut().insert(key, place.clone());
    place
}

/// Names a place [`place_kind`] reads, to ask for it once.
#[derive(PartialEq, Eq, Hash)]
pub(super) struct PlaceKey {
    /// The shell that reads the argument.
    shell: Shell,
    /// The folder the argument is written from, when it is known.
    dir: Option<Arg>,
    /// The argument.
    arg: Arg,
    /// Whether a wildcard in it matches names that start with a dot.
    hidden: bool,
}

/// Whether reading `arg`, written from `dir`, reads a nameable place on this
/// machine.
///
/// It is not one when the place is:
///
/// - dynamic;
/// - bash's `/dev/tcp/HOST/PORT` or `/dev/udp/HOST/PORT`;
/// - on Windows, a UNC path (`\\server\share`, `//server/share`,
///   `\\?\UNC\server\share`).
///
/// Reading those contacts the network, and a share is offered the user's
/// credentials.
pub(super) fn place_effect(
    context: &Context<'_>,
    shell: Shell,
    dir: Option<&Arg>,
    arg: &Arg,
    how: Manner,
) -> OptionKind {
    let scope = Scope {
        dir,
        hidden: how.hidden,
    };
    let (kind, place) = placed(context, shell, scope, arg);
    if let Some(place) = place {
        context.land(shell, dir, arg, place, how);
    }
    kind
}

/// Returns what [`place_kind`] gives, asked once for each place (see
/// [`Context::placed`]).
fn placed(
    context: &Context<'_>,
    shell: Shell,
    scope: Scope<'_>,
    arg: &Arg,
) -> (OptionKind, Option<Place>) {
    let key = PlaceKey {
        shell,
        dir: scope.dir.cloned(),
        arg: arg.clone(),
        hidden: scope.hidden,
    };
    if let Some(found) = context.placed.borrow().get(&key) {
        return found.clone();
    }
    let found = place_kind(context.resolver, shell, scope, arg);
    context.placed.borrow_mut().insert(key, found.clone());
    found
}

/// Returns what [`place_effect`] gives, without saying where the read lands.
///
/// It gives the answer, and the place when the argument was read that far.
pub(super) fn place_kind(
    resolver: &ShellResolver,
    shell: Shell,
    scope: Scope<'_>,
    arg: &Arg,
) -> (OptionKind, Option<Place>) {
    // PowerShell's `$null` is the null device, which holds nothing.
    if matches!(arg, Arg::Null) {
        return (OptionKind::Reads, Some(Place::Null));
    }
    let Some(text) = arg.known() else {
        return (OptionKind::Unknown, None);
    };
    // PowerShell expands a variable inside a bare token (`--contents=$p`),
    // which its parse reads as written (`2>$null` is the null device).
    if (shell == Shell::PowerShell
        && text.contains('$')
        && !text.to_ascii_lowercase().ends_with("$null"))
        || (shell == Shell::Posix && names_network_device(text))
        || resolver.network(scope.dir, arg, shell)
    {
        return (OptionKind::Unknown, None);
    }
    let place = resolver.place(scope, arg, shell, Access::Item);
    if matches!(place, Place::Unknown) || resolver.other_home(text, shell) {
        (OptionKind::Unknown, Some(Place::Unknown))
    } else {
        (OptionKind::Reads, Some(place))
    }
}

/// Whether `text` names one of bash's network devices.
pub(super) fn names_network_device(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("/dev/tcp/") || lower.contains("/dev/udp/")
}

/// Whether each place a reader's path arguments name is one the guard can name.
///
/// A reader reads the places its path arguments name. A glob is a pattern over
/// known folders and stays known. A dynamic path (`cat $f`) does not. A name of
/// the network anywhere in the arguments is not reading. What a pipeline hands
/// the unit counts when the stages before it list known places.
pub(super) fn operands(unit: &Unit, key: &str, context: &Context<'_>) -> OptionKind {
    let mut effect = OptionKind::Reads;
    // A value inside an argument (`--exclude-from=\\evil\s\x`, `-O//evil/s/x`,
    // `/f:\\evil\x`) is checked for the spelling of a network device or a
    // share, like a whole argument, whatever option it belongs to.
    for text in unit.args.iter().filter_map(Arg::known) {
        let network = values(text).any(|value| {
            (unit.shell == Shell::Posix && names_network_device(value))
                || context.resolver.network(
                    unit.dir.as_deref(),
                    &Arg::Known(value.to_string()),
                    unit.shell,
                )
        });
        if network {
            effect = OptionKind::Unknown;
        }
    }
    let opened = path_args(unit, key);
    let how = reach::how(unit, key, context.landed.is_some());
    // A folder `-C` names is judged like a place; where it lands is the
    // repository's, which the folders chained together make.
    for dir in &opened.dirs {
        let scope = Scope {
            dir: unit.dir.as_deref(),
            hidden: unit.standing.hidden,
        };
        if placed(context, unit.shell, scope, dir).0 == OptionKind::Unknown {
            effect = OptionKind::Unknown;
        }
    }
    for arg in &opened.places {
        let own = match arg.as_ref() {
            // What a listing hands on is read where it was listed, which is
            // judged there.
            Arg::Input if fed_by_listing(unit, context, Handed::Names) => OptionKind::Reads,
            Arg::Input => OptionKind::Unknown,
            known => place_effect(context, unit.shell, unit.dir.as_deref(), known, how),
        };
        if own == OptionKind::Unknown {
            effect = OptionKind::Unknown;
        }
    }
    // A cmdlet that takes a path from the pipeline, by value or by property
    // name, reads whatever an earlier stage hands it. That is a path only
    // when that stage lists known places.
    if unit.shell == Shell::PowerShell && binds_pipeline(key) {
        let takes = if matches!(key, "select-string" | "sls") {
            Handed::NamesOrText
        } else {
            Handed::Names
        };
        let handed = unit.stage.is_some_and(|stage| stage.index > 0);
        if handed && !fed_by_listing(unit, context, takes) {
            effect = OptionKind::Unknown;
        }
    }
    // Where it reads without being told, and what its operands reach that
    // the table does not call a place.
    if reach::reads(unit, key, &opened, how, context) == OptionKind::Unknown {
        effect = OptionKind::Unknown;
    }
    effect
}

/// Returns an argument, and the values inside it.
///
/// The values are what follows the first `=` or `:`, and what is attached to a
/// short option (`-Ovalue`).
fn values(text: &str) -> impl Iterator<Item = &str> {
    let attached = text
        .strip_prefix('-')
        .filter(|rest| !rest.starts_with('-'))
        .and_then(|rest| rest.get(1..))
        .filter(|rest| !rest.is_empty());
    [
        Some(text),
        text.split_once('=').map(|(_, value)| value),
        text.split_once(':').map(|(_, value)| value),
        attached,
    ]
    .into_iter()
    .flatten()
}

/// Whether `key` is a PowerShell cmdlet whose path parameters take pipeline input.
pub(crate) fn binds_pipeline(key: &str) -> bool {
    matches!(
        key,
        "get-childitem"
            | "get-item"
            | "test-path"
            | "resolve-path"
            | "get-content"
            | "cat"
            | "gc"
            | "type"
            | "select-string"
            | "sls"
    )
}

/// Programs that print or test their arguments and open none of them.
pub(super) fn takes_no_paths(shell: Shell, key: &str) -> bool {
    match shell {
        Shell::Posix => matches!(
            key,
            "echo"
                | "printf"
                | "true"
                | "false"
                | "test"
                | "["
                | "basename"
                | "dirname"
                | "which"
                | "pwd"
                | "pushd"
        ),
        Shell::PowerShell => matches!(
            key,
            "write-output"
                | "write-host"
                | "echo"
                | "where-object"
                | "select-object"
                | "sort-object"
                | "measure-object"
                | "get-location"
                | "pwd"
        ),
        Shell::Cmd => matches!(key, "echo" | "cd" | "chdir"),
    }
}

// What a pipeline hands on.

/// Whether the unit's output is the names of what is in known places.
///
/// Those units are `ls`, `fd`, `dir`, `Get-ChildItem`, `git ls-files`, and a
/// `find` that prints only what it finds. A `find` with `-printf` or `-exec`
/// prints any text.
pub(crate) fn lists(unit: &Unit) -> bool {
    let Some(key) = unit.key() else {
        return false;
    };
    match key.as_str() {
        "ls" | "fd" | "dir" | "get-childitem" => true,
        "find" => !unit.args.iter().filter_map(Arg::known).any(|text| {
            matches!(
                text,
                "-printf" | "-fprintf" | "-exec" | "-execdir" | "-ok" | "-okdir"
            )
        }),
        "git" => git_subcommand(&unit.args) == Some("ls-files"),
        _ => false,
    }
}

/// Whether the unit only selects, orders or shows part of what it is handed.
///
/// Then what it hands on is still what the stage before it listed. It reads
/// no file of its own.
pub(crate) fn passes(unit: &Unit) -> bool {
    let Some(key) = unit.key() else {
        return false;
    };
    match unit.shell {
        Shell::Posix => {
            matches!(
                key.as_str(),
                "head" | "tail" | "sort" | "grep" | "egrep" | "fgrep"
            ) && path_args(unit, &key).places.is_empty()
        }
        Shell::PowerShell => match key.as_str() {
            "where-object" | "sort-object" => true,
            // `-Property` and a first argument can make up the objects.
            "select-object" => unit.args.iter().all(|arg| {
                arg.known().is_some_and(|text| {
                    let name = text.trim_start_matches('-').to_ascii_lowercase();
                    (text.starts_with('-')
                        && matches!(
                            name.as_str(),
                            "first" | "last" | "skip" | "skiplast" | "unique" | "index" | "wait"
                        ))
                        || text.chars().all(|c| c.is_ascii_digit())
                })
            }),
            _ => false,
        },
        Shell::Cmd => false,
    }
}

/// What a program reads of what the stage before it hands it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Handed {
    /// Names of files, which it opens.
    Names,
    /// Names, or strings and search results, which it searches
    /// (`Select-String`).
    NamesOrText,
}

/// Whether what the stage before `unit` hands it is names from a listing.
///
/// The names may pass through any stage that only passes them on. With
/// [`Handed::NamesOrText`], strings and search results count as well. That is
/// for a cmdlet that searches them rather than opens them.
///
/// It also notes the stage that lists, in `context.followed`, for the paths.
fn fed_by_listing(unit: &Unit, context: &Context<'_>, handed: Handed) -> bool {
    let mut at = unit.stage;
    while let Some(stage) = at.filter(|stage| stage.index > 0) {
        let Some(producer) = context
            .producers
            .get(&(stage.pipeline, stage.index - 1))
            .copied()
        else {
            return false;
        };
        if lists(producer) {
            // The names are opened by the stage that is handed them, so the
            // folder that was listed is read through whatever is in it.
            let lister = (stage.pipeline, stage.index - 1);
            context.followed.borrow_mut().insert(lister);
            return true;
        }
        if handed == Handed::NamesOrText
            && producer.key().is_some_and(|key| {
                matches!(
                    key.as_str(),
                    "get-content" | "cat" | "gc" | "type" | "select-string" | "sls"
                )
            })
        {
            return true;
        }
        if !passes(producer) {
            return false;
        }
        at = producer.stage;
    }
    false
}

// The path arguments of each reader.

/// Returns the places a program opens to show or pass on what is in them.
///
/// This is for the programs that [`path_args`] does not know, because
/// `effect` does not call them reads-only. The answer is `None` for any
/// other program. The pager `more` and the compressors only read what they
/// are given. The programs `awk`, `sed` and `tar` take their program or
/// their archive first.
pub(crate) fn extra_paths<'a>(unit: &'a Unit, key: &str) -> Option<Vec<Cow<'a, Arg>>> {
    let args = unit.args.as_slice();
    let spec: &OperandSpec = match (unit.shell, key) {
        (Shell::Posix, "tac") => &TAC,
        (Shell::Posix, "rev" | "more" | "most" | "comm") => &NONE,
        (Shell::Posix, "nl") => &NL,
        (Shell::Posix, "fold") => &FOLD,
        (Shell::Posix, "paste") => &PASTE,
        (Shell::Posix, "cut") => &CUT,
        (Shell::Posix, "expand" | "unexpand") => &EXPAND,
        (Shell::Posix, "uniq") => &UNIQ,
        (Shell::Posix, "cmp") => &CMP,
        (Shell::Posix, "od") => &OD,
        (Shell::Posix, "xxd") => &XXD,
        (Shell::Posix, "hexdump" | "hd") => &HEXDUMP,
        (Shell::Posix, "strings") => &STRINGS,
        (Shell::Posix, "base64" | "base32" | "basenc") => &BASE64,
        (Shell::Posix, "bat" | "batcat") => &BAT,
        (Shell::Posix, "awk" | "gawk" | "mawk" | "nawk") => &AWK,
        (Shell::Posix, "sed" | "gsed") => &SED,
        (Shell::Posix, "tar") => {
            // Old style: `tar cf out.tar dir` has its options in the first
            // word, with no dash.
            let old = args
                .first()
                .and_then(Arg::known)
                .is_some_and(|first| !first.starts_with('-'));
            return Some(paths_of(args.get(usize::from(old)..)?, &TAR).places);
        }
        (
            Shell::Posix,
            "gzip" | "gunzip" | "zcat" | "gzcat" | "bzip2" | "bunzip2" | "bzcat" | "xz" | "unxz"
            | "xzcat" | "zstd" | "unzstd" | "zstdcat" | "lz4" | "brotli",
        ) => &ARCHIVE,
        (Shell::Posix, "zip") => &ZIP,
        (Shell::Posix, "7z" | "7za" | "7zz") => &NONE,
        (Shell::Posix, "gpg" | "gpg2") => &GPG,
        _ => return None,
    };
    Some(paths_of(args, spec).places)
}

/// Returns the places `openssl` reads, by the options that name them.
///
/// They are the file after `-in`, `-inkey`, `-key`, `-keyfile`, `-cert`,
/// `-certfile`, `-CAfile` and `-passin file:`. Its options have one dash.
pub(crate) fn openssl_paths(args: &[Arg]) -> Vec<Cow<'_, Arg>> {
    let mut paths = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("-in" | "-inkey" | "-key" | "-keyfile" | "-cert" | "-certfile" | "-CAfile") => {
                paths.extend(iter.next().map(Cow::Borrowed));
            }
            Some("-passin" | "-passout") => {
                if let Some(next) = iter.next() {
                    match next.known().map(|text| text.strip_prefix("file:")) {
                        Some(Some(file)) => paths.push(Cow::Owned(Arg::Known(file.to_string()))),
                        Some(None) => {}
                        None => paths.push(Cow::Borrowed(next)),
                    }
                }
            }
            _ => {}
        }
    }
    paths
}

/// Returns what the operands of a `git` command name that it reads.
///
/// It is what [`path_args`] gives, without the folder `-C` names, which git
/// only looks in.
pub(crate) fn git_reads(args: &[Arg]) -> Vec<Cow<'_, Arg>> {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("-C") => at += 2,
            Some("--no-pager" | "-P" | "--no-optional-locks") => at += 1,
            _ => break,
        }
    }
    let Some(subcommand) = args.get(at).and_then(Arg::known) else {
        return Vec::new();
    };
    let rest = args.get(at + 1..).unwrap_or_default();
    git::read_only_args(subcommand, rest)
        .into_iter()
        .flat_map(|reading| reading.paths)
        .collect()
}

/// Returns the arguments of a program that are places.
///
/// They are its operands, and the values of the options that take a file.
/// A valued option may take something that is not a place, or a pattern.
/// That value is left out when it is known or its expansions are quoted. An
/// unquoted one could split into more arguments, options among them, and
/// counts as an operand.
fn paths_of<'a>(args: &'a [Arg], spec: &OperandSpec) -> Opened<'a> {
    let mut paths: Vec<Cow<'a, Arg>> = Vec::new();
    let mut operands: Vec<&Arg> = Vec::new();
    let mut given = false;
    let mut options = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let flag =
            shape(arg).filter(|flag| options && flag.head.starts_with('-') && flag.head.len() > 1);
        let Some(FlagShape {
            head,
            dynamic_tail: tail,
        }) = flag
        else {
            operands.push(arg);
            continue;
        };
        if head == "--" && !tail {
            options = false;
            continue;
        }
        if head.starts_with("--") {
            match long_option_paths(arg, head, tail, spec, &mut iter, &mut paths) {
                Some(found) => given |= found,
                // `--name$x`: the name itself is not known.
                None => operands.push(arg),
            }
            continue;
        }
        given |= bundle_paths(arg, head, tail, spec, &mut iter, &mut paths);
    }
    if spec.pattern && !given && !operands.is_empty() {
        let pattern = operands.remove(0);
        if !inert(pattern) {
            paths.push(Cow::Borrowed(pattern));
        }
    }
    let count = operands.len();
    paths.extend(operands.into_iter().map(Cow::Borrowed));
    Opened {
        places: paths,
        operands: count,
        ..Opened::default()
    }
}

/// Returns a known text as an argument that is a place.
fn known_place<'a>(text: &str) -> Cow<'a, Arg> {
    Cow::Owned(Arg::Known(text.to_string()))
}

/// Adds the places the long option `arg` names.
///
/// `head` is the option's name, which starts `--`. Its value is taken from
/// `iter` when it is not attached.
///
/// Gives whether it is an option that gives the pattern, or `None` when
/// its name is not known (`--name$x`), so it counts as an operand.
fn long_option_paths<'a>(
    arg: &'a Arg,
    head: &str,
    tail: bool,
    spec: &OperandSpec,
    iter: &mut std::slice::Iter<'a, Arg>,
    paths: &mut Vec<Cow<'a, Arg>>,
) -> Option<bool> {
    let long = head.strip_prefix("--").unwrap_or(head);
    let (name, value) = long
        .split_once('=')
        .map_or((long, None), |(name, value)| (name, Some(value)));
    if tail && value.is_none() {
        return None;
    }
    let given = spec.given_longs.contains(&name);
    if spec.list_longs.contains(&name) {
        paths.push(Cow::Owned(Arg::Unknown(head.to_string())));
        if value.is_none() {
            iter.next();
        }
    } else if spec.file_longs.contains(&name) {
        match value {
            // An unknown value is the argument itself; a known one
            // is judged as the place it is.
            Some(_) if tail => paths.push(Cow::Borrowed(arg)),
            Some(value) => paths.push(known_place(value)),
            None => paths.extend(taken(iter.next(), NextWordValue::File)),
        }
    } else if value.is_some() {
        if tail && !inert(arg) {
            paths.push(Cow::Borrowed(arg));
        }
    } else if spec.valued_longs.contains(&name) {
        paths.extend(taken(iter.next(), NextWordValue::Other));
    }
    Some(given)
}

/// Adds the places a bundle of short options `arg` names.
///
/// `head` is the bundle. A value is taken from `iter` when it is not attached.
/// It gives whether one of them gives the pattern.
fn bundle_paths<'a>(
    arg: &'a Arg,
    head: &str,
    tail: bool,
    spec: &OperandSpec,
    iter: &mut std::slice::Iter<'a, Arg>,
    paths: &mut Vec<Cow<'a, Arg>>,
) -> bool {
    let mut given = false;
    let bundle = &head[1..];
    for (at, letter) in bundle.char_indices() {
        let rest = &bundle[at + letter.len_utf8()..];
        let attached = !rest.is_empty() || tail;
        given |= spec.given.contains(letter);
        if spec.lists.contains(letter) {
            paths.push(Cow::Owned(Arg::Unknown(head.to_string())));
            if !attached {
                iter.next();
            }
            break;
        }
        if spec.files.contains(letter) {
            if tail {
                paths.push(Cow::Borrowed(arg));
            } else if attached {
                paths.push(known_place(rest));
            } else {
                paths.extend(taken(iter.next(), NextWordValue::File));
            }
            break;
        }
        if spec.valued.contains(letter) {
            if attached {
                if tail && !inert(arg) {
                    paths.push(Cow::Borrowed(arg));
                }
            } else {
                paths.extend(taken(iter.next(), NextWordValue::Other));
            }
            break;
        }
    }
    given
}

/// Returns a PowerShell bare word with its quotes taken off as PowerShell takes them.
///
/// So `--contents="\\evil\s"` reaches the program as `--contents=\\evil\s`. A
/// doubled quote inside quotes of its kind is one. A backtick escapes the next
/// character. A word whose quotes do not close is left as written.
pub(super) fn unquoted(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None | Some('"'), '`') => value.extend(chars.next()),
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), c) if c == open => {
                if chars.peek() == Some(&open) {
                    value.push(open);
                    chars.next();
                } else {
                    quote = None;
                }
            }
            (_, c) => value.push(c),
        }
    }
    if quote.is_some() {
        text.to_string()
    } else {
        value
    }
}

/// Returns what an option takes from the next word, as a place to judge.
///
/// It takes nothing when the word is data that is known or quoted, unless
/// it is the value of an option that names a file ([`NextWordValue::File`]).
/// It takes an unreadable place when the word starts with `-`.
fn taken(next: Option<&Arg>, value_of: NextWordValue) -> Option<Cow<'_, Arg>> {
    let value = next?;
    if dashed(value) {
        return Some(Cow::Owned(Arg::Unknown(value.text().to_string())));
    }
    (value_of == NextWordValue::File || !inert(value)).then_some(Cow::Borrowed(value))
}

/// What the value an option takes from the next word is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NextWordValue {
    /// The name of a file it reads.
    File,
    /// Anything else, which is a place only when it is not plain data.
    Other,
}

/// Whether the value of `arg` is only data.
///
/// It is when it is known, or when every expansion is inside double quotes,
/// where it stays one word.
pub(super) fn inert(arg: &Arg) -> bool {
    match arg {
        Arg::Known(_) => true,
        Arg::Template { source, .. } => expansions(source).iter().all(|found| found.quoted),
        Arg::Unknown(_) | Arg::Input | Arg::Null => false,
    }
}
