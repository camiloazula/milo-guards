//! Whether a pattern over a whole path can reach what `.git` holds.

use super::git::{
    git_names, hex_shapes, matches_short_git, NameShape, ShortNames, GIT_ENTRIES, GIT_FOLDER_NAME,
    HEX, PROTECTED,
};
use super::matching::{matches, run_at};
use super::tokens::{tokens, Brackets, Token};
use super::{catch_all, Case};
use crate::resolve::{windows_name, WhichPart};
use crate::Flavour;

/// How many parts below `.git` [`path_can_reach_git_entry`] reads.
///
/// The deepest of git's own paths that matter, `logs/refs/remotes/origin/main`,
/// has five.
pub(super) const GIT_DEPTH: usize = 6;

/// The characters [`path_can_reach_git_entry`] looks up in a per-pattern table.
///
/// Any other character of the folder's path is asked of the token itself.
pub(super) const TABLE_SIZE: usize = 128;

/// Whether the POSIX pattern `pattern` can match a path below the folder
/// `git`.
///
/// The pattern is matched against a whole path as `find -path` matches one,
/// where a `*` and a `?` take a `/` too. Here `git` is the path of a
/// repository's `.git` as the search spells it, `./.git`. The pattern can
/// match in two ways:
///
/// - It matches a path made of the names of what `.git` holds, up to six of
///   them (see [`can_match_git_entry`](super::can_match_git_entry)). So
///   `*/HEAD`, `./.git/*` and `*/refs/*` can, and `*/__pycache__/*`, `*.o`
///   and `./src/*` cannot.
/// - It spells the `.git` part of the path with plain characters and goes on
///   past it. Such a pattern names a path inside `.git` whatever follows
///   (`./.git/x`, `*/.git/refs/heads/my-branch`). One that reaches it by a
///   wildcard (`*/x`) is held to git's own names.
///
/// With `fold`, the path compares without case (`-ipath`).
///
/// The work is at most [`path_reach_work`] of the pattern and `git`.
#[must_use]
pub fn path_can_reach_git_entry(pattern: &str, git: &str, fold: bool) -> bool {
    let git = GitFolder::of(git);
    let names = GitPaths::new();
    readings(pattern).iter().any(|&brackets| {
        PatternReading::of(pattern, brackets, fold.into()).reaches_git_entry(&git, &names)
    })
}

/// The path of a repository's `.git` as a search spells it.
struct GitFolder {
    prefix: Vec<char>,
    /// The length of the path before its last name, `.git`.
    ///
    /// It is none when the path does not end in it.
    head: Option<usize>,
}

impl GitFolder {
    fn of(git: &str) -> Self {
        Self {
            prefix: git.chars().collect(),
            head: git
                .strip_suffix(GIT_FOLDER_NAME)
                .filter(|head| head.is_empty() || head.ends_with('/'))
                .map(|head| head.chars().count()),
        }
    }
}

/// The names and the shapes of what `.git` holds, below its top level.
struct GitPaths {
    names: Vec<Vec<char>>,
    shapes: Vec<NameShape>,
}

impl GitPaths {
    fn new() -> Self {
        Self {
            names: git_names().map(|name| name.chars().collect()).collect(),
            shapes: hex_shapes(ShortNames::Without),
        }
    }
}

/// A POSIX pattern read one way, bash's or zsh's.
///
/// What each of its tokens takes is asked once rather than at each step.
struct PatternReading {
    tokens: Vec<Token>,
    optional: Vec<bool>,
    /// Whether each token takes each character below `TABLE_SIZE`.
    table: Vec<[bool; TABLE_SIZE]>,
    /// Whether each token takes any hex digit.
    hex: Vec<bool>,
    case: Case,
}

impl PatternReading {
    fn of(pattern: &str, brackets: Brackets, case: Case) -> Self {
        let tokens = tokens(pattern, Flavour::Posix, brackets);
        let table = tokens
            .iter()
            .map(|token| {
                let mut row = [false; TABLE_SIZE];
                for (code, slot) in (0_u8..).zip(row.iter_mut()) {
                    *slot = token.takes(char::from(code), case);
                }
                row
            })
            .collect();
        let hex_slot: Vec<char> = HEX.chars().collect();
        let hex = tokens
            .iter()
            .map(|token| hex_slot.iter().any(|c| token.takes(*c, case)))
            .collect();
        Self {
            optional: vec![false; tokens.len()],
            tokens,
            table,
            hex,
            case,
        }
    }

    /// Whether the token at `at` takes `c`.
    fn takes(&self, c: char, at: usize) -> bool {
        match usize::try_from(u32::from(c)) {
            Ok(code) if code < TABLE_SIZE => self.table[at][code],
            _ => self.tokens[at].takes(c, self.case),
        }
    }

    /// Returns the positions live after `len` characters, `char_at(position)`
    /// each, from those live in `states`.
    fn run(&self, states: Vec<bool>, len: usize, char_at: impl Fn(usize) -> char) -> Vec<bool> {
        run_at(&self.tokens, &self.optional, states, len, |position, at| {
            self.takes(char_at(position), at)
        })
    }

    /// Returns the positions live after one `/`.
    fn slash(&self, states: Vec<bool>) -> Vec<bool> {
        run_at(&self.tokens, &self.optional, states, 1, |_, at| {
            self.takes('/', at)
        })
    }

    /// Whether the pattern can reach what `.git` holds below the folder `git`.
    ///
    /// It can when it matches a path made of the names of what `.git` holds
    /// there, or spells `.git` and goes on past it.
    fn reaches_git_entry(&self, git: &GitFolder, paths: &GitPaths) -> bool {
        let mut start = vec![false; self.tokens.len() + 1];
        start[0] = true;
        let states = match git.head {
            Some(head) => {
                let before = self.run(start, head, |position| git.prefix[position]);
                if spells_git_and_goes_on(
                    &self.tokens,
                    &self.optional,
                    &before,
                    self.case,
                    &|c, at| self.takes(c, at),
                ) {
                    return true;
                }
                self.run(before, git.prefix.len() - head, |position| {
                    git.prefix[head + position]
                })
            }
            None => self.run(start, git.prefix.len(), |position| git.prefix[position]),
        };
        self.reaches_through_names(self.slash(states), paths)
    }

    /// Whether the pattern can match a path made of the names in `paths`.
    ///
    /// The path has up to [`GIT_DEPTH`] of the names and shapes in `paths`. The
    /// match starts from the positions live in `states`.
    fn reaches_through_names(&self, mut states: Vec<bool>, paths: &GitPaths) -> bool {
        let end = self.tokens.len();
        // The positions already read from, so that each is read once.
        let mut seen = states.clone();
        for _ in 0..GIT_DEPTH {
            if !states.contains(&true) {
                return false;
            }
            let after = self.after_one_part(&states, paths);
            if after[end] {
                return true;
            }
            let next = self.slash(after);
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
    }

    /// Returns what one part of the path, a name or a shape, leaves live.
    ///
    /// The live positions before it are `states`.
    fn after_one_part(&self, states: &[bool], paths: &GitPaths) -> Vec<bool> {
        let mut after = vec![false; self.tokens.len() + 1];
        let mut add = |reached: Vec<bool>| {
            for (into, live) in after.iter_mut().zip(reached) {
                *into |= live;
            }
        };
        for name in &paths.names {
            add(self.run(states.to_vec(), name.len(), |position| name[position]));
        }
        for shape in &paths.shapes {
            add(run_at(
                &self.tokens,
                &self.optional,
                states.to_vec(),
                shape.len(),
                |position, at| match shape[position].as_slice() {
                    [c] => self.takes(*c, at),
                    _ => self.hex[at],
                },
            ));
        }
        after
    }
}

/// Whether `tokens` spell `.git` and can then match a `/` and more.
///
/// They start from the positions marked in `before`. They spell `.git` with
/// plain characters, then can match a `/` and something after it.
pub(super) fn spells_git_and_goes_on(
    tokens: &[Token],
    optional: &[bool],
    before: &[bool],
    case: Case,
    takes: &impl Fn(char, usize) -> bool,
) -> bool {
    let name: Vec<char> = GIT_FOLDER_NAME.chars().collect();
    let mut spelled = vec![false; tokens.len() + 1];
    for (from, _) in before.iter().enumerate().filter(|(_, live)| **live) {
        let plain = tokens.get(from..from + name.len()).is_some_and(|run| {
            run.iter()
                .zip(&name)
                .all(|(token, c)| matches!(token, Token::Literal(_)) && token.takes(*c, case))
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

/// Returns the work [`path_can_reach_git_entry`] may take for `pattern` and
/// `git`.
///
/// It is counted in steps of one token and one character.
///
/// Take each reading of the pattern. Each of its tokens may be live for each
/// character of `git`, of `.git`'s names and of the shapes of its objects,
/// at each of six levels.
/// A guard that asks it of many folders can bound the work by this.
#[must_use]
pub fn path_reach_work(pattern: &str, git: &str) -> usize {
    let names: usize = git_names().map(|name| name.len() + 1).sum();
    let shapes: usize = hex_shapes(ShortNames::Without)
        .iter()
        .map(|shape| shape.len() + 1)
        .sum();
    let tokens = pattern.chars().count() + 1;
    let per_token =
        TABLE_SIZE + git.len() + 2 * (GIT_FOLDER_NAME.len() + 1) + GIT_DEPTH * (names + shapes + 1);
    readings(pattern)
        .len()
        .saturating_mul(tokens)
        .saturating_mul(per_token)
}

/// Returns the readings of a POSIX pattern: bash's, and zsh's for a bracket.
///
/// They differ only at a bracket (see [`matches()`]).
pub(super) fn readings(pattern: &str) -> &'static [Brackets] {
    if pattern.contains('[') {
        &Brackets::BOTH
    } else {
        &[Brackets::Bash]
    }
}

/// Whether a pattern directly inside a repository's folder can reach `.git`'s
/// entries.
///
/// The pattern's first part is directly inside the repository's folder.
///
/// `parts` are the pattern's parts from its first wildcard part on, to the
/// end of the path. That part must match `.git`. If it is the last part it
/// takes `.git` itself, unless it is a catch-all as written; the whole
/// folder is judged then. Otherwise the next part must match one of
/// `.git`'s own entries (`*\objects` does, `*\bin` does not). A pattern that
/// still holds a `..` is taken to reach it.
///
/// On `Windows` each part is also read as Windows names it. The last part
/// loses every trailing dot and space, and a part before it one trailing
/// dot. So `*git.` and `'*git '` are `*git`; the pattern as written is tried
/// too.
///
/// A part also reaches `.git` when it can match its 8.3 short name, which
/// drops the dot: `GIT~N`, or `GI`, four hex digits and `~N` (`GIT~?`,
/// `*~1`). That holds only for a pattern that holds a literal `~`. So
/// `*2024*`, `git*` and `*1` are not short names. PowerShell matches none,
/// and `cmd` skips a folder a wildcard matches.
///
/// A part that only trimming makes a catch-all (`*.` is `*`) is not the
/// whole folder, which the caller judges for a catch-all as written. It
/// matches `.git`, so it reaches it.
///
/// On POSIX a first part of `**` or `***` also stands for no folder, so the
/// parts after it are tried as the pattern's own.
///
/// `hidden` is the dotglob setting, as for [`matches()`].
#[must_use]
pub fn reaches_git(parts: &[&str], flavour: Flavour, hidden: bool) -> bool {
    let windows = flavour == Flavour::Windows;
    // The part as written, and as Windows names it.
    let read = |at: usize| {
        let part = parts[at];
        let named = if windows {
            windows_name(part, WhichPart::of_index(at, parts.len()))
        } else {
            part
        };
        [part, named]
    };
    // Short names count for the first part only: it is read against `.git`
    // itself, so its short name counts. The part after is read against
    // `.git`'s own entries, which have no short name here.
    let reaches = |at: usize, names: &[&str], short: ShortNames| {
        let [written, named] = read(at);
        // The trimmed form only when trimming changed something.
        let forms = [Some(written), (named != written).then_some(named)];
        forms.iter().flatten().any(|pattern| {
            names
                .iter()
                .any(|name| matches(pattern, name, flavour, hidden))
                || (short == ShortNames::With && windows && matches_short_git(pattern, flavour))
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
    if parts.is_empty() || !reaches(0, &PROTECTED, ShortNames::With) {
        return false;
    }
    match parts.get(1) {
        // A catch-all as written is the whole folder, judged by its caller;
        // one that only trimming makes (`*.` is `*`) is not, since the
        // resolver read the pattern as written.
        None => !catch_all(read(0)[0], flavour),
        Some(&"..") => true,
        Some(_) => reaches(1, &GIT_ENTRIES, ShortNames::Without),
    }
}
