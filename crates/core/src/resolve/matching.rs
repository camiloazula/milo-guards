//! Matching names and patterns.
//!
//! It covers case and canonical folding, a pattern part against a name, and a
//! whole pattern against the names of a path.

use super::windows::{short_form, short_name};
use super::Flavour;
use crate::canonical;
use crate::spelling::glob;
use crate::spelling::glob::Dotglob;

/// Whether a spelled name is the protected `name`.
///
/// A spelled name is the protected name when it is any of:
///
/// - the same without case, on every host. Some file systems on POSIX hosts
///   ignore case, and what a protected path is spelled as is the caller's to
///   say;
/// - canonically the same (see [`same_canonical`]);
/// - on Windows, its 8.3 short name.
pub(super) fn same_name(spelled: &str, name: &str, windows: bool) -> bool {
    same_fold(spelled, name)
        || same_canonical(spelled, name)
        || (windows && spelled.contains('~') && short_name(spelled, name))
}

/// Whether two names, not both ASCII, are canonically the same without case.
///
/// They are when equal once decomposed ([`canonical::decomposed`]), by
/// [`fold`]. APFS and HFS+ open `café` spelled with one `é` or with `e` and a
/// combining accent as one file. HFS+ keeps the second on disk. Names that
/// differ in their marks stay apart. A place is never judged the workspace by
/// it: [`Loc::holds`] compares the workspace as spelled. Only
/// [`Resolver::workspace_of`], which folds case as well, reads either spelling
/// as the workspace's.
pub(super) fn same_canonical(a: &str, b: &str) -> bool {
    !(a.is_ascii() && b.is_ascii()) && {
        let (a, b) = (canonical::decomposed(a), canonical::decomposed(b));
        a.iter().map(|&c| fold(c)).eq(b.iter().map(|&c| fold(c)))
    }
}

/// The most parts of one pattern that are read as `.` and `..`.
///
/// Each makes three readings, so more would be too many to read.
pub(crate) const MOST_CLIMBING: usize = 4;

/// Returns the other readings of a POSIX pattern with parts that can match
/// `..`.
///
/// Take a part that starts with a literal dot and matches `..`: `.*`, `.?`,
/// `.[.]`, `.[!a]`. It stands for `.` and `..` as well as the names it
/// picks, in an old shell that matches them (bash 3.2, dash). Bash 5 and
/// zsh do not, and the guard cannot know which runs the line. Each reading
/// puts `.` or `..` for such a part; there is none when no part can.
/// PowerShell and cmd wildcards are not read this way.
pub(super) fn climbing(text: &str, flavour: Flavour) -> Vec<String> {
    if flavour != Flavour::Posix || !text.contains('.') || !glob::has_wildcard(text) {
        return Vec::new();
    }
    let parts: Vec<&str> = text.split('/').collect();
    let can: Vec<usize> = parts
        .iter()
        .enumerate()
        .filter(|(_, part)| {
            part.starts_with('.')
                && glob::has_wildcard(part)
                && glob::matches_dotglob(part, "..", Flavour::Posix, Dotglob::Off)
        })
        .map(|(at, _)| at)
        .take(MOST_CLIMBING)
        .collect();
    if can.is_empty() {
        return Vec::new();
    }
    // Each such part is its own name (0), `.` (1) or `..` (2); all names is
    // the text itself.
    let total = 3_usize.pow(u32::try_from(can.len()).unwrap_or(0));
    (1..total)
        .map(|mut choice| {
            let mut read = parts.clone();
            for &at in &can {
                read[at] = match choice % 3 {
                    1 => ".",
                    2 => "..",
                    _ => read[at],
                };
                choice /= 3;
            }
            read.join("/")
        })
        .collect()
}

/// Folds `c` as the widest reading of "the same without case" folds it.
///
/// The widest reading takes the one character its upper case is, then the one
/// its lower case is. So these fold to one letter:
/// - the long s `ſ` is an `s`;
/// - the Kelvin sign `K` is a `k`;
/// - the Ångström sign `Å` is an `å`;
/// - the Ohm sign `Ω` is an `ω`;
/// - the capital sharp s `ẞ` is a `ß`.
///
/// A character whose case is more than one stays itself.
///
/// APFS folds this far. NTFS does not: its table maps `ſ` up and leaves
/// the signs alone. So this is used only where matching too much fails
/// closed: the home directory, the sensitive places, protected paths and
/// `.git`. It is never used for the workspace or a temporary folder, where
/// it would make another folder the agent's own.
pub(super) fn fold(c: char) -> char {
    let upper = single(c.to_uppercase()).unwrap_or(c);
    single(upper.to_lowercase()).unwrap_or(upper)
}

/// Returns the one character `chars` yields; `None` for none or several.
pub(super) fn single(mut chars: impl Iterator<Item = char>) -> Option<char> {
    let only = chars.next()?;
    chars.next().is_none().then_some(only)
}

/// Whether two names are the same without case, by [`fold`].
pub(super) fn same_fold(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || (!(a.is_ascii() && b.is_ascii()) && a.chars().map(fold).eq(b.chars().map(fold)))
}

/// Whether a pattern part can pick `name`.
///
/// The name is that of a protected path or of a secret the caller named.
///
/// It picks it as [`pattern_matches`] does, or as the name itself, spelled
/// out. A shell that finds no match for a pattern hands it on as written.
/// So `cat app/[id]/x.json` opens `app/[id]/x.json` when `[id]` matches no
/// `i` or `d`. A word the line quotes, escapes or gives a literal path
/// parameter is that name too. So a bracket or a star there may be a
/// character of the name. Matching it too fails closed.
pub(super) fn named_matches(
    part: &str,
    name: &str,
    flavour: Flavour,
    dotglob: Dotglob,
    windows: bool,
) -> bool {
    pattern_matches(part, name, flavour, dotglob, windows)
        // A name with a wildcard character in it can be a pattern part
        // spelled out that the pattern does not match. A name that is not
        // all ASCII can be the same name by a fold the pattern does not make
        // (`ſ` for `s`, the Kelvin sign for `k`). Any other is read as
        // the pattern reads it already.
        || ((has_wild_character(name) || !(part.is_ascii() && name.is_ascii()))
            && same_name(part, name, windows))
}

/// Whether a name holds a character a pattern reads as a wildcard.
pub(super) fn has_wild_character(name: &str) -> bool {
    name.bytes()
        .any(|byte| matches!(byte, b'*' | b'?' | b'[' | b']' | b'`'))
}

/// Whether a pattern part can pick `name`, or on Windows its short name,
/// without case.
pub(super) fn pattern_matches(
    part: &str,
    name: &str,
    flavour: Flavour,
    dotglob: Dotglob,
    windows: bool,
) -> bool {
    if !could_pick(part, name, windows) {
        return false;
    }
    let fold = |part: &str, name: &str| {
        if is_plain_pattern(part) && name.is_ascii() {
            return plain_matches(part.as_bytes(), name.as_bytes(), dotglob);
        }
        glob::matches_dotglob(part, name, flavour, dotglob)
            || glob::matches_dotglob(&part.to_lowercase(), &name.to_lowercase(), flavour, dotglob)
    };
    // A pattern and a name that are not both ASCII are matched as well with
    // the marks of both dropped, as APFS and HFS+ read them. The disk may
    // keep either canonical spelling. So `caf?` and `caf[é]` pick `café`
    // both ways (see [`same_canonical`]). Every caller fails closed on a
    // match too many.
    fold(part, name)
        || (!(part.is_ascii() && name.is_ascii())
            && fold(
                &canonical::without_marks(part),
                &canonical::without_marks(name),
            ))
        || (windows && short_form(name).is_some_and(|short| fold(part, &short)))
}

/// Whether a pattern part may pick `name` (see [`pattern_matches`]).
///
/// The test is cheaper than matching, and never says no where matching says
/// yes. A pattern is matched against every protected path, startup file and
/// secret below its folder. A line can hold thousands of patterns, each its
/// own. PowerShell's `sc *a0 x;.\b;sc *a1 x;.\b;…` to the length limit took
/// half a second.
///
/// Take every letter and digit of the part before its first `[` (a class)
/// and first backtick (which makes the next character itself on Windows).
/// Each is a literal of every reading of it, as written and in lower case. A
/// literal takes one character of the name. An ASCII name holds no other
/// character that such a literal takes without case. Its short name holds
/// none but the name's own, `~`, `1` and `.`. So a name without one of them,
/// in any case, is not picked. A name that is not ASCII is matched, as
/// a character of it may be one of these without case (the Kelvin sign is a
/// `k`).
pub(super) fn could_pick(part: &str, name: &str, windows: bool) -> bool {
    !name.is_ascii()
        || part
            .bytes()
            .take_while(|byte| !matches!(byte, b'[' | b'`'))
            .filter(u8::is_ascii_alphanumeric)
            .all(|needed| {
                (windows && needed == b'1')
                    || name.bytes().any(|byte| byte.eq_ignore_ascii_case(&needed))
            })
}

/// Whether a pattern part is ASCII with no class and no backtick.
///
/// Every character of such a part is a `*`, a `?` or itself, in every flavour
/// and reading. The function [`plain_matches`] reads it.
pub(super) fn is_plain_pattern(part: &str) -> bool {
    part.is_ascii() && !part.contains(['[', '`'])
}

/// Answers [`pattern_matches`] for a part [`is_plain_pattern`] and an ASCII name.
///
/// It builds no pattern tokens and no name in lower case for each name. The two
/// readings of such a part, as written and in lower case, pick a name the same
/// without case in ASCII. This function matches that way. `dotglob` is the `hidden` flag of
/// [`glob::matches`]: without it a name that starts with `.` is picked only by
/// a part that starts with one.
pub(super) fn plain_matches(part: &[u8], name: &[u8], dotglob: Dotglob) -> bool {
    if !dotglob.is_on() && name.first() == Some(&b'.') && part.first() != Some(&b'.') {
        return false;
    }
    let (mut at, mut on) = (0, 0);
    // Where the last `*` was and the name position it has taken up to.
    let mut star: Option<(usize, usize)> = None;
    while on < name.len() {
        match part.get(at) {
            Some(b'*') => {
                star = Some((at, on));
                at += 1;
            }
            Some(&byte) if byte == b'?' || byte.eq_ignore_ascii_case(&name[on]) => {
                at += 1;
                on += 1;
            }
            _ => match star {
                Some((from, taken)) => {
                    star = Some((from, taken + 1));
                    at = from + 1;
                    on = taken + 1;
                }
                None => return false,
            },
        }
    }
    part[at..].iter().all(|byte| *byte == b'*')
}

/// Whether a pattern part is nothing but two or more stars.
pub(super) fn is_globstar(part: &str) -> bool {
    part.len() >= 2 && part.bytes().all(|b| b == b'*')
}

/// How far a pattern must go into the names it is matched against, for
/// [`picks`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// To the last name.
    AllNames,
    /// To the last name, or to a folder above it.
    ///
    /// A pattern that ends first picks the folder that holds the rest.
    OrAFolderAbove,
}

/// Whether the pattern parts `tail` pick the names `names` in order.
///
/// A part that is nothing but two or more stars may stand for any number of
/// names that a `*` could match, as in a shell with `globstar`. When it is
/// the last, it stands for all the rest of them, and the last name itself
/// too. `reach` says how far the pattern must go.
/// The pattern going on past the last name is below it, which counts only
/// when the last name is a folder (`last_is_folder`).
pub(super) fn picks(
    tail: &[&str],
    names: &[String],
    reach: Reach,
    last_is_folder: bool,
    matches: &dyn Fn(&str, &str) -> bool,
) -> bool {
    picks_from_each(tail, names, reach, last_is_folder, matches)[0]
}

/// Answers [`picks`] for every part the pattern may start at.
///
/// Entry `i` says whether the parts `tail[i..]` pick `names`. The table is
/// built from the end. So asking it of every start costs no more than asking
/// it of the first. A call of [`picks`] for each start took time in the
/// square of the pattern's length.
pub(super) fn picks_from_each(
    tail: &[&str],
    names: &[String],
    reach_to: Reach,
    last_is_folder: bool,
    matches: &dyn Fn(&str, &str) -> bool,
) -> Vec<bool> {
    // `reach[j]`: parts `i..` pick names `j..`, built from the end.
    let mut reach = vec![false; names.len() + 1];
    let mut starts = vec![false; tail.len() + 1];
    // Whether the parts `i..` are all globstars, kept as `i` comes down, so
    // no row reads the rest of the pattern again.
    let mut globstars = true;
    for i in (0..=tail.len()).rev() {
        globstars &= tail.get(i).is_none_or(|part| is_globstar(part));
        let mut row = vec![false; names.len() + 1];
        for j in (0..=names.len()).rev() {
            row[j] = if j == names.len() {
                // Every name reached: more of the pattern goes below the
                // last one, which only a folder has.
                last_is_folder || globstars
            } else if i == tail.len() {
                reach_to == Reach::OrAFolderAbove
            } else if is_globstar(tail[i]) {
                // As many names as it takes, the last one included: a name
                // the stars take is what a part after them goes below.
                i + 1 == tail.len()
                    || reach[j]
                    || (matches("*", &names[j]) && row.get(j + 1).copied().unwrap_or(false))
            } else {
                matches(tail[i], &names[j]) && reach.get(j + 1).copied().unwrap_or(false)
            };
        }
        starts[i] = row[0];
        reach = row;
    }
    starts
}
