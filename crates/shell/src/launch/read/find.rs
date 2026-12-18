//! Reads `find`: the places it searches, and what its filters can match.
//!
//! The programs its `-exec` runs for each file found are added by the driver,
//! in `add/program_steps.rs`.

use std::cell::RefCell;
use std::collections::HashMap;

mod search;

use crate::unit::{option_start, Arg};
use crate::Shell;
use search::{git_inside, FolderReach, Search};

/// The tests of `find` whose next argument is a pattern, a number or a
/// type.
pub(crate) const FIND_VALUED: [&str; 28] = [
    "-name",
    "-iname",
    "-path",
    "-ipath",
    "-wholename",
    "-iwholename",
    "-lname",
    "-ilname",
    "-regex",
    "-iregex",
    "-type",
    "-xtype",
    "-newer",
    "-mtime",
    "-mmin",
    "-atime",
    "-amin",
    "-ctime",
    "-cmin",
    "-size",
    "-perm",
    "-user",
    "-group",
    "-maxdepth",
    "-mindepth",
    "-links",
    "-samefile",
    "-regextype",
];

/// Whether a dynamic `find` argument may be a test or an action.
///
/// The argument is in the expression, after the places it searches. It is
/// not the value of a test or an action that takes one (`-name "$p"`), nor a
/// word of the command an `-exec` runs. It may be `-delete`.
pub(crate) fn find_unread_primary(args: &[Arg]) -> bool {
    /// Actions and tests beside [`FIND_VALUED`] that take one value.
    const ALSO_VALUED: [&str; 10] = [
        "-printf", "-fprint", "-fprint0", "-fls", "-inum", "-uid", "-gid", "-fstype", "-used",
        "-context",
    ];
    let at = options_end(args);
    let after_starts = args
        .get(at..)
        .unwrap_or_default()
        .iter()
        .position(starts_expression);
    let Some(first) = after_starts else {
        return false;
    };
    let mut iter = args[at + first..].iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            None => return true,
            Some(text) if FIND_VALUED.contains(&text) || ALSO_VALUED.contains(&text) => {
                iter.next();
            }
            Some("-fprintf") => {
                iter.next();
                iter.next();
            }
            Some("-exec" | "-execdir" | "-ok" | "-okdir") => {
                for word in iter.by_ref() {
                    if matches!(word.known(), Some(";" | "+")) {
                        break;
                    }
                }
            }
            Some(text) if text.starts_with("-newer") => {
                iter.next();
            }
            Some(_) => {}
        }
    }
    false
}

/// Returns the files `find` writes with its own actions:
///
/// - the value of `-fprint`, `-fprint0` and `-fls`
/// - the first of `-fprintf`'s two values: the file, then the format, which may
///   hold any text
///
/// They are read as [`find_unread_primary`] walks the expression. So a test's
/// value and the words an `-exec` runs are not taken for one.
pub(crate) fn find_outputs(args: &[Arg]) -> Vec<&Arg> {
    const ALSO_VALUED: [&str; 7] = [
        "-printf", "-inum", "-uid", "-gid", "-fstype", "-used", "-context",
    ];
    let mut outputs = Vec::new();
    let mut iter = expression(args).iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("-fprint" | "-fprint0" | "-fls") => outputs.extend(iter.next()),
            Some("-fprintf") => {
                outputs.extend(iter.next());
                iter.next();
            }
            Some(text) if FIND_VALUED.contains(&text) || ALSO_VALUED.contains(&text) => {
                iter.next();
            }
            Some("-exec" | "-execdir" | "-ok" | "-okdir") => {
                for word in iter.by_ref() {
                    if matches!(word.known(), Some(";" | "+")) {
                        break;
                    }
                }
            }
            Some(text) if text.starts_with("-newer") => {
                iter.next();
            }
            _ => {}
        }
    }
    outputs
}

/// Whether an argument of `find` starts its expression.
///
/// The expression comes after the places it searches. It starts with a test, an
/// action, `(` or `!`. That may be written, or be dynamic and start with `-`
/// (`"-$A"`, see [`option_start`]).
fn starts_expression(arg: &Arg) -> bool {
    match arg.known() {
        Some(text) => text.starts_with('-') || text == "(" || text == "!",
        None => option_start(arg, Shell::Posix).is_some(),
    }
}

/// Returns the paths a `find` acts on, for each folder it searches.
///
/// - The folder passed on whole, when its expression may act on `.git` there as
///   a folder, or on an entry no name or path pattern picks out. Whole means
///   the folder itself and what it holds (see [`crate::path::WHOLE`]).
/// - Else an entry inside it. Also `.git` itself, when the expression may act
///   on `.git` as a file or on one of the entries it holds (`-name HEAD`,
///   `-name '*.pack'`). A name search finds those at any depth (see
///   [`search`]).
pub(crate) fn find_targets(args: &[Arg]) -> Vec<Arg> {
    let starts = find_starts(args);
    let search = Search::read(expression(args));
    let reach = search.reach_all(&starts);
    let mut targets = Vec::new();
    for (start, reach) in starts.into_iter().zip(reach) {
        match (start, reach) {
            (Arg::Known(text), FolderReach::Whole) => {
                targets.push(Arg::Known(crate::path::whole_of(&text)));
            }
            (start, FolderReach::Whole) => targets.push(start),
            (Arg::Known(text), FolderReach::Inside { git }) => {
                targets.push(Arg::Known(crate::path::found_in(&text)));
                if git {
                    targets.push(Arg::Known(git_inside(&text)));
                }
            }
            (other, FolderReach::Inside { .. }) => targets.push(other),
        }
    }
    targets
}

/// Whether `find` with `args` may act on a file called `name` at any depth.
///
/// The file is below a folder it searches. This is judged by the name tests of
/// its expression alone. An expression that cannot be read may act on any. Each
/// name is walked once.
pub(crate) fn find_may_act_on(args: &[Arg]) -> impl Fn(&str) -> bool {
    let search = Search::read(expression(args));
    let asked: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
    move |name| {
        if let Some(&answer) = asked.borrow().get(name) {
            return answer;
        }
        let answer = search.may_act_on_named(name);
        asked.borrow_mut().insert(name.to_string(), answer);
        answer
    }
}

/// Returns the places `find` searches.
///
/// They are its arguments before the first test or action, after its own
/// options (`-H`, `-L`, `-P`, `-D …`, `-O…`). It is `.` when there are none.
pub(crate) fn find_starts(args: &[Arg]) -> Vec<Arg> {
    let at = options_end(args);
    let starts: Vec<Arg> = args
        .get(at..)
        .unwrap_or_default()
        .iter()
        .take_while(|arg| !starts_expression(arg))
        .cloned()
        .collect();
    if starts.is_empty() {
        vec![Arg::Known(".".to_string())]
    } else {
        starts
    }
}

/// Returns where `find`'s own options (`-H`, `-L`, `-P`, `-D …`, `-O…`) end.
fn options_end(args: &[Arg]) -> usize {
    let mut at = 0;
    while let Some(text) = args.get(at).and_then(Arg::known) {
        match text {
            "-H" | "-L" | "-P" => at += 1,
            "-D" | "-O" => at += 2,
            text if text.starts_with("-O") && text.len() > 2 => at += 1,
            _ => break,
        }
    }
    at
}

/// Whether `find` follows a link among the places it searches.
///
/// It does when the last of its own `-H`, `-L` and `-P` is `-H` or `-L`. It
/// also does when its expression holds `-follow`, or a dynamic argument, which
/// may be either.
pub(in crate::launch) fn follows_starts(args: &[Arg]) -> bool {
    let options = &args[..options_end(args).min(args.len())];
    let last = options.iter().rev().find_map(|arg| match arg.known() {
        Some("-H" | "-L") => Some(true),
        Some("-P") => Some(false),
        _ => None,
    });
    last.unwrap_or(false)
        || expression(args)
            .iter()
            .any(|arg| matches!(arg.known(), Some("-follow") | None))
}

/// Returns `find`'s expression: its arguments after the places it searches.
fn expression(args: &[Arg]) -> &[Arg] {
    let at = options_end(args).min(args.len());
    let rest = &args[at..];
    let first = rest
        .iter()
        .position(starts_expression)
        .unwrap_or(rest.len());
    &rest[first..]
}
