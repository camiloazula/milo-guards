//! Whether a pattern over a whole path can reach what `.git` holds.

use super::catch_all;
use super::git::{
    git_names, hex_shapes, matches_short_git, GIT_ENTRIES, GIT_FOLDER_NAME, HEX, PROTECTED,
};
use super::matching::{matches, run_at};
use super::tokens::{tokens, Token};
use crate::resolve::windows_name;
use crate::Flavour;

/// How many parts below `.git` [`path_can_reach_git_entry`] reads: the
/// deepest of git's own paths that matter, `logs/refs/remotes/origin/main`,
/// has five.
pub(super) const GIT_DEPTH: usize = 6;

/// The characters [`path_can_reach_git_entry`] looks up in a table made for
/// each pattern; any other character of the folder's path is asked of the
/// token itself.
pub(super) const TABLE_SIZE: usize = 128;

/// Whether the POSIX pattern `pattern`, matched against a whole path as
/// `find -path` matches one, where a `*` and a `?` take a `/` too, can match
/// a path below the folder `git` (the path of a repository's `.git` as the
/// search spells it, `./.git`). It can when it matches one made of the names
/// of what `.git` holds (see [`can_match_git_entry`]), up to six of them:
/// `*/HEAD`, `./.git/*` and `*/refs/*` can, `*/__pycache__/*`, `*.o` and
/// `./src/*` cannot. It also can when the pattern spells the `.git` part of
/// the path with plain characters and goes on past it: such a pattern names
/// a path inside `.git` whatever follows (`./.git/x`,
/// `*/.git/refs/heads/my-branch`), while one that reaches it by a wildcard
/// (`*/x`) is held to git's own names. With `fold`, the path compares
/// without case (`-ipath`).
///
/// The work is at most [`path_reach_work`] of the pattern and `git`.
#[must_use]
pub fn path_can_reach_git_entry(pattern: &str, git: &str, fold: bool) -> bool {
    let prefix: Vec<char> = git.chars().collect();
    // The part of the path before its last name, `.git`.
    let head = git
        .strip_suffix(GIT_FOLDER_NAME)
        .filter(|head| head.is_empty() || head.ends_with('/'))
        .map(|head| head.chars().count());
    let names: Vec<Vec<char>> = git_names().map(|name| name.chars().collect()).collect();
    let shapes = hex_shapes(false);
    let hex_slot: Vec<char> = HEX.chars().collect();
    readings(pattern).iter().any(|&zsh| {
        let tokens = tokens(pattern, Flavour::Posix, zsh);
        let optional = vec![false; tokens.len()];
        let end = tokens.len();
        // Whether each token takes each character below `TABLE_SIZE`, and any
        // hex digit, asked once for the pattern rather than at each step.
        let table: Vec<[bool; TABLE_SIZE]> = tokens
            .iter()
            .map(|token| {
                let mut row = [false; TABLE_SIZE];
                for (code, slot) in (0_u8..).zip(row.iter_mut()) {
                    *slot = token.takes(char::from(code), fold);
                }
                row
            })
            .collect();
        let hex: Vec<bool> = tokens
            .iter()
            .map(|token| hex_slot.iter().any(|c| token.takes(*c, fold)))
            .collect();
        let takes = |c: char, at: usize| match usize::try_from(u32::from(c)) {
            Ok(code) if code < TABLE_SIZE => table[at][code],
            _ => tokens[at].takes(c, fold),
        };
        let slash =
            |states: Vec<bool>| run_at(&tokens, &optional, states, 1, |_, at| takes('/', at));
        let mut start = vec![false; end + 1];
        start[0] = true;
        let mut states = match head {
            Some(head) => {
                let before = run_at(&tokens, &optional, start, head, |position, at| {
                    takes(prefix[position], at)
                });
                if spells_git_and_goes_on(&tokens, &optional, &before, fold, &takes) {
                    return true;
                }
                run_at(
                    &tokens,
                    &optional,
                    before,
                    prefix.len() - head,
                    |position, at| takes(prefix[head + position], at),
                )
            }
            None => run_at(&tokens, &optional, start, prefix.len(), |position, at| {
                takes(prefix[position], at)
            }),
        };
        states = slash(states);
        // The positions already read from, so that each is read once.
        let mut seen = states.clone();
        for _ in 0..GIT_DEPTH {
            if !states.contains(&true) {
                return false;
            }
            // What one part of the path, a name or a shape, leaves.
            let mut after = vec![false; end + 1];
            let mut add = |reached: Vec<bool>| {
                for (into, live) in after.iter_mut().zip(reached) {
                    *into |= live;
                }
            };
            for name in &names {
                add(run_at(
                    &tokens,
                    &optional,
                    states.clone(),
                    name.len(),
                    |position, at| takes(name[position], at),
                ));
            }
            for shape in &shapes {
                add(run_at(
                    &tokens,
                    &optional,
                    states.clone(),
                    shape.len(),
                    |position, at| match shape[position].as_slice() {
                        [c] => takes(*c, at),
                        _ => hex[at],
                    },
                ));
            }
            if after[end] {
                return true;
            }
            let next = slash(after);
            states = next
                .iter()
                .zip(&seen)
                .map(|(live, old)| *live && !old)
                .collect();
            for (old, live) in seen.iter_mut().zip(&next) {
                *old |= live;
            }
        }
        false
    })
}

/// Whether, from the positions marked in `before`, `tokens` spell `.git`
/// with plain characters and then can match a `/` and something after it.
pub(super) fn spells_git_and_goes_on(
    tokens: &[Token],
    optional: &[bool],
    before: &[bool],
    fold: bool,
    takes: &impl Fn(char, usize) -> bool,
) -> bool {
    let name: Vec<char> = GIT_FOLDER_NAME.chars().collect();
    let mut spelled = vec![false; tokens.len() + 1];
    for (from, _) in before.iter().enumerate().filter(|(_, live)| **live) {
        let plain = tokens.get(from..from + name.len()).is_some_and(|run| {
            run.iter()
                .zip(&name)
                .all(|(token, c)| matches!(token, Token::Literal(_)) && token.takes(*c, fold))
        });
        if plain {
            spelled[from + name.len()] = true;
        }
    }
    if !spelled.contains(&true) {
        return false;
    }
    let after = run_at(tokens, optional, spelled, 1, |_, at| takes('/', at));
    // A token left to read takes something: the path goes on below `.git`.
    after[..tokens.len()].contains(&true)
}

/// The work [`path_can_reach_git_entry`] may take for `pattern` and `git`,
/// in steps of one token and one character: for each reading of the
/// pattern, each of its tokens may be live for each character of `git`, of
/// `.git`'s names and of the shapes of its objects, at each of six levels.
/// A guard that asks it of many folders can bound the work by this.
#[must_use]
pub fn path_reach_work(pattern: &str, git: &str) -> usize {
    let names: usize = git_names().map(|name| name.len() + 1).sum();
    let shapes: usize = hex_shapes(false).iter().map(|shape| shape.len() + 1).sum();
    let tokens = pattern.chars().count() + 1;
    let per_token =
        TABLE_SIZE + git.len() + 2 * (GIT_FOLDER_NAME.len() + 1) + GIT_DEPTH * (names + shapes + 1);
    readings(pattern)
        .len()
        .saturating_mul(tokens)
        .saturating_mul(per_token)
}

/// The readings of a POSIX pattern: bash's and, when it holds a bracket,
/// zsh's, which differ only there (see [`matches()`]).
pub(super) fn readings(pattern: &str) -> &'static [bool] {
    if pattern.contains('[') {
        &[false, true]
    } else {
        &[false]
    }
}

/// Whether the pattern, whose first part is directly inside a repository's
/// folder, can reach `.git`'s own entries: `parts` are the pattern's parts
/// from its first wildcard part on, to the end of the path. That part must
/// match `.git`. If it is the last part it takes `.git` itself, unless it is
/// a catch-all as written (the whole folder is judged then). Otherwise the next part
/// must match one of `.git`'s own entries (`*\objects` does, `*\bin` does
/// not). A pattern that still holds a `..` is taken to reach it.
///
/// On `Windows` each part is also read as Windows names it: the last part
/// loses every trailing dot and space and a part before it one trailing dot,
/// so `*git.` and `'*git '` are `*git`; the pattern as written is tried too.
/// A part also reaches `.git` when it can match its 8.3 short name, which
/// drops the dot: `GIT~N`, or `GI`, four hex digits and `~N` (`GIT~?`, `*~1`);
/// but only for a pattern that holds a literal `~`, so `*2024*`, `git*`
/// and `*1` are not short names (PowerShell matches none, and `cmd` skips a
/// folder a wildcard matches). A part that only trimming makes a catch-all (`*.` is `*`) is
/// not the whole folder, which the caller judges for a catch-all as written:
/// it matches `.git`, so it reaches it.
///
/// On POSIX a first part of `**` or `***` also stands for no folder, so the
/// parts after it are tried as the pattern's own.
///
/// `hidden` is the same as for [`matches()`].
#[must_use]
pub fn reaches_git(parts: &[&str], flavour: Flavour, hidden: bool) -> bool {
    let windows = flavour == Flavour::Windows;
    // The part as written, and as Windows names it.
    let read = |at: usize| {
        let part = parts[at];
        let named = if windows {
            windows_name(part, at + 1 == parts.len())
        } else {
            part
        };
        [part, named]
    };
    // `short` is set for the first part only: it is read against `.git`
    // itself, so its short name counts. The part after is read against
    // `.git`'s own entries, which have no short name here.
    let reaches = |at: usize, names: &[&str], short: bool| {
        let [written, named] = read(at);
        // The trimmed form only when trimming changed something.
        let forms = [Some(written), (named != written).then_some(named)];
        forms.iter().flatten().any(|pattern| {
            names
                .iter()
                .any(|name| matches(pattern, name, flavour, hidden))
                || (short && windows && matches_short_git(pattern, flavour))
        })
    };
    // On POSIX `**/` and `***/` (bash with `globstar`, zsh) match no folder
    // at all too, so what follows is read against the folder itself:
    // `**/*git` reaches `.git` where `*git` does.
    if !windows
        && parts.len() > 1
        && matches!(parts[0], "**" | "***")
        && reaches_git(&parts[1..], flavour, hidden)
    {
        return true;
    }
    if parts.is_empty() || !reaches(0, &PROTECTED, true) {
        return false;
    }
    match parts.get(1) {
        // A catch-all as written is the whole folder, judged by its caller;
        // one that only trimming makes (`*.` is `*`) is not, since the
        // resolver read the pattern as written.
        None => !catch_all(read(0)[0], flavour),
        Some(&"..") => true,
        Some(_) => reaches(1, &GIT_ENTRIES, false),
    }
}
