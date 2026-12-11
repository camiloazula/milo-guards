//! What `zip` and `unzip` are asked to do: the archive, the members and the files `-m` removes.

use super::{git_reached, long_option, may_be_switch, Recursion};
use crate::path::within;
use crate::unit::{could_be, may_be_option, may_split, Arg};
use crate::Shell;

/// The folder `unzip` unpacks into: `-d dir` (`-ddir`, in a bundle such as
/// `-od dir`), or the working directory. Listing, testing and unpacking to
/// the screen write nothing.
pub(super) fn unzip(args: &[Arg]) -> Option<Vec<Arg>> {
    let mut folders = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        let Some(letters) = text.strip_prefix('-').filter(|letters| !letters.is_empty()) else {
            continue;
        };
        for (at, letter) in letters.char_indices() {
            match letter {
                'd' | 'P' => {
                    let rest = &letters[at + 1..];
                    let value = if rest.is_empty() {
                        iter.next().cloned()
                    } else {
                        Some(Arg::Known(rest.to_string()))
                    };
                    if letter == 'd' {
                        folders.extend(value);
                    }
                    break;
                }
                'l' | 'v' | 't' | 'Z' | 'p' | 'c' | 'z' => return None,
                _ => {}
            }
        }
    }
    if folders.is_empty() {
        folders.push(Arg::Known(".".to_string()));
    }
    Some(folders)
}

/// What the arguments of `zip` after the archive's name stand for, while
/// they are read.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ZipList {
    /// Files that stay out (`-x`, `--exclude`).
    Exclude,
    /// Patterns that choose among the files (`-i`, `--include`).
    Include,
}

/// The long options of `zip` that take a value in the next argument.
const ZIP_LONG_VALUES: &[&str] = &[
    "temp-path",
    "suffixes",
    "from-date",
    "before-date",
    "output-file",
    "password",
    "split-size",
    "compression-method",
    "unzip-command",
    "dot-size",
    "logfile-path",
    "unicode",
];

/// What a `zip` line does, as far as its arguments show.
pub(super) struct Zip {
    /// Whether `-m` (`--move`) asks it to delete what it adds.
    pub(super) moves: bool,
    /// Whether an argument only known when it runs may be `-m` (see
    /// [`may_be_option`]).
    pub(super) unread: bool,
    /// The files it adds: see [`zip`].
    pub(super) members: Vec<Arg>,
    /// Whether it matches its names in every folder below the working
    /// directory: every name with `-R` (`--recurse-patterns`), a pattern with
    /// `-r` (`--recurse-paths`); or an argument only known when it runs may
    /// ask it to.
    pub(super) recurses: Recursion,
    /// The commands `-TT` (`--unzip-command`) gives it to test the archive.
    pub(super) commands: Vec<Arg>,
    /// The archives it writes: its first operand, and the one `-O`
    /// (`--output-file`) names; none when it only shows what an archive
    /// holds (`-sf`, `--show-files`).
    pub(super) written: Vec<Arg>,
}

impl Zip {
    /// The files `-m` deletes after adding them, and whether only an
    /// argument that may be it does.
    pub(super) fn removed(self, shell: Shell) -> (Vec<Arg>, bool) {
        if self.moves || self.unread {
            let mut members = self.members;
            let git = git_reached(&members, self.recurses, shell, false);
            members.extend(git);
            (members, !self.moves)
        } else {
            (Vec::new(), false)
        }
    }
}

/// What `zip` is asked to do. Its members are the operands after the
/// archive's name, and the names it reads from its input (`-@`). The
/// patterns that follow a bare `-x` stay, up to a lone `@`; those that
/// follow a bare `-i` only choose among the files under each operand, and
/// stand in for them when none is given. With no operand and no pattern,
/// `-u`, `-f` and `-FS` take the files the archive lists, which are under
/// the working directory (`*`). `-xpat` and `--exclude=pat` are one value
/// and open no list. An argument that only a run can show, inside a list,
/// may end it (it may start with `-` or be `@`), so the list is closed
/// after it. The value of an option that may split into words when it runs
/// is a member too (see [`may_split`]).
#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
pub(super) fn zip(args: &[Arg], shell: Shell) -> Zip {
    let unread = may_be_option(args, shell, |start| {
        could_be(start, Some('m'), Some("move"))
    });
    let mut recurses = if may_be_option(args, shell, |start| {
        could_be(start, Some('R'), Some("recurse-patterns"))
    }) {
        Recursion::Every
    } else if may_be_option(args, shell, |start| {
        could_be(start, Some('r'), Some("recurse-paths"))
    }) {
        Recursion::Patterns
    } else {
        Recursion::None
    };
    let mut moves = false;
    let mut split = Vec::new();
    let mut from_input = false;
    // `-u`, `-f` or `-FS`: the archive's own entries, with no names given.
    let mut listed = false;
    let mut positional = Vec::new();
    let mut included = Vec::new();
    let mut commands = Vec::new();
    let mut outputs = Vec::new();
    let mut shows = false;
    let mut list = None;
    let mut options_done = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let option = arg
            .known()
            .filter(|text| !options_done && text.starts_with('-') && text.len() > 1);
        let Some(text) = option else {
            // A lone `@` ends a list and is no operand.
            if list.is_some() && arg.known() == Some("@") {
                list = None;
                continue;
            }
            match list {
                Some(ZipList::Exclude) => {}
                Some(ZipList::Include) => included.push(arg.clone()),
                None => positional.push(arg.clone()),
            }
            // An argument only known when it runs may start with `-` or be
            // a lone `@`, which end the list: the names after it are
            // operands again.
            if list.is_some() && may_be_switch(arg) {
                list = None;
            }
            continue;
        };
        list = None;
        if text == "--" {
            options_done = true;
            continue;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            let is = |full: &str| long_option(name, full, 3);
            if is("move") {
                moves = true;
            } else if is("recurse-patterns") {
                recurses = Recursion::Every;
            } else if is("recurse-paths") {
                recurses = recurses.max(Recursion::Patterns);
            } else if is("names-stdin") {
                from_input = true;
            } else if is("update") || is("freshen") || is("filesync") {
                listed = true;
            } else if is("exclude") {
                // `--exclude=pat` is the one pattern; a list starts only
                // when nothing is attached.
                list = attached.is_none().then_some(ZipList::Exclude);
            } else if is("include") {
                list = attached.is_none().then_some(ZipList::Include);
            } else if is("unzip-command") {
                commands.extend(match attached {
                    Some(command) => Some(Arg::Known(command.to_string())),
                    None => iter.next().cloned(),
                });
            } else if is("output-file") {
                outputs.extend(match attached {
                    Some(archive) => Some(Arg::Known(archive.to_string())),
                    None => iter.next().cloned(),
                });
            } else if is("show-files") {
                shows = true;
            } else if attached.is_none() && ZIP_LONG_VALUES.iter().any(|full| is(full)) {
                split.extend(iter.next().filter(|value| may_split(value, shell)).cloned());
            }
            continue;
        }
        let letters = &text[1..];
        shows |= letters == "sf";
        let mut before = None;
        for (at, letter) in letters.char_indices() {
            let rest = &letters[at + letter.len_utf8()..];
            // `-db`, `-sb`, `-ws` and `-li` are flags, not letters with a
            // value or a list.
            let flag = matches!(
                (before, letter),
                (Some('d' | 's'), 'b') | (Some('w'), 's') | (Some('l'), 'i')
            );
            let after_f = before == Some('F');
            before = Some(letter);
            if flag {
                continue;
            }
            // A value stands in the next argument when nothing follows the
            // option's name, and is the rest of this one when something does;
            // either way it ends the bundle.
            let mut separate = false;
            let mut inside = false;
            match letter {
                'm' => moves = true,
                'R' => recurses = Recursion::Every,
                'r' => recurses = recurses.max(Recursion::Patterns),
                '@' => from_input = true,
                'u' | 'f' => listed = true,
                'S' if after_f => listed = true,
                // Bare, they open a list; with something after the letter
                // (`-xpat`, `-x=pat`) that is the one value, and it ends the
                // bundle.
                'x' | 'i' => {
                    list = rest.is_empty().then_some(if letter == 'x' {
                        ZipList::Exclude
                    } else {
                        ZipList::Include
                    });
                    inside = !rest.is_empty();
                }
                'b' | 'O' | 'P' | 'Z' => separate = rest.is_empty(),
                // `-t date` and `-tt date`.
                't' => separate = rest.is_empty() || rest == "t",
                // `-TT command`, `-TTcommand` and `-TT=command`: the
                // command that tests the archive.
                'T' => {
                    separate = rest == "T";
                    inside = rest.starts_with('T') && !separate;
                    if inside {
                        let command = &rest[1..];
                        let command = command.strip_prefix('=').unwrap_or(command);
                        commands.push(Arg::Known(command.to_string()));
                    }
                }
                // `-s size` and `-s100m` (`-sf` and its kin are flags).
                's' => {
                    separate = rest.is_empty();
                    inside = rest.starts_with(|c: char| c.is_ascii_digit());
                }
                // `-n suffixes` and `-n.mp3` (`-nw` is a flag).
                'n' => {
                    separate = rest.is_empty();
                    inside = !rest.is_empty() && !rest.starts_with('w');
                }
                // `-UN warn`, `-UN=warn` and `-UNwarn`: the Unicode option,
                // whose value is a word that ends in a letter that is an
                // option of its own.
                'U' => {
                    if let Some(after) = rest.strip_prefix('N') {
                        separate = after.is_empty();
                        inside = !after.is_empty();
                    }
                }
                // `-ds size` and `-ds10m`, `-lf file` and `-lfout`.
                'd' | 'l' => {
                    let name = if letter == 'd' { 's' } else { 'f' };
                    if let Some(after) = rest.strip_prefix(name) {
                        separate = after.is_empty();
                        inside = !after.is_empty();
                    }
                }
                _ => {}
            }
            if separate {
                let value = iter.next();
                split.extend(value.filter(|value| may_split(value, shell)).cloned());
                match letter {
                    'T' => commands.extend(value.cloned()),
                    'O' => outputs.extend(value.cloned()),
                    _ => {}
                }
            } else if letter == 'O' {
                outputs.push(Arg::Known(rest.to_string()));
            }
            if separate || inside || matches!(letter, 'b' | 'O' | 'P' | 'Z' | 't') {
                break;
            }
        }
    }
    // The archive it writes is its first operand, unless it only shows one.
    let mut written: Vec<Arg> = positional.first().cloned().into_iter().collect();
    written.extend(outputs);
    if shows {
        written.clear();
    }
    // The first operand is the archive, unless it is not known which it is.
    let skip = usize::from(
        positional
            .first()
            .is_some_and(|first| first.known().is_some()),
    );
    let operands: Vec<Arg> = positional.split_off(skip.min(positional.len()));
    let mut members = if operands.is_empty() {
        included
    } else if included.is_empty() || !pairs_fit(&operands, &included) {
        // Past the bound each operand stands for all it holds, which is no
        // less than the patterns pick under it.
        operands
    } else {
        // Each pattern picks files under each operand.
        operands
            .iter()
            .flat_map(|operand| {
                included
                    .iter()
                    .map(move |pattern| within(Some(operand), pattern, shell))
            })
            .collect()
    };
    if members.is_empty() && listed && !from_input {
        members.push(Arg::Known("*".to_string()));
    }
    if from_input {
        members.push(Arg::Unknown("<names read from input>".to_string()));
    }
    members.extend(split);
    Zip {
        moves,
        unread,
        members,
        recurses,
        commands,
        written,
    }
}

/// The most pairs of an operand and a pattern of `zip -i` judged one by
/// one, and the most bytes they come to: each pair is a path, so a line of
/// many of both would make a number of paths that grows as their product.
const ZIP_PAIRS_LIMIT: usize = 1024;

const ZIP_PAIRS_BYTES: usize = 256 * 1024;

/// Whether every operand can be joined to every pattern within
/// [`ZIP_PAIRS_LIMIT`] and [`ZIP_PAIRS_BYTES`].
fn pairs_fit(operands: &[Arg], patterns: &[Arg]) -> bool {
    let bytes = |args: &[Arg]| args.iter().map(|arg| arg.text().len()).sum::<usize>();
    let pairs = operands.len().saturating_mul(patterns.len());
    let joined = bytes(operands)
        .saturating_mul(patterns.len())
        .saturating_add(bytes(patterns).saturating_mul(operands.len()));
    pairs <= ZIP_PAIRS_LIMIT && joined <= ZIP_PAIRS_BYTES
}

/// What can be read of the start of an argument, as far as it is text: the
/// value of one that is known, and the text as written of one only known
/// when it runs (`-p"$PASS"` starts with `-p`).
pub(super) fn readable(arg: &Arg) -> &str {
    match arg {
        Arg::Known(text) | Arg::Unknown(text) | Arg::Template { text, .. } => text,
        Arg::Input | Arg::Null => "",
    }
}
