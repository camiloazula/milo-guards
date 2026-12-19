//! Whether one pattern part matches one name, under the POSIX, PowerShell and cmd rules.

use super::git::NameShape;
use super::tokens::{cases, tokens, tokens_in, Brackets, DosWildcards, Token};
use super::{Case, Dotglob};
use crate::Flavour;

/// Whether the cmd pattern `pattern` can match one of `names`.
///
/// It is also tried without its trailing dots and spaces, which are not part
/// of a name. `dos` says whether cmd's own `<`, `>` and `"` are read as
/// wildcards.
pub(super) fn can_match_cmd<'a>(
    pattern: &str,
    names: impl Iterator<Item = &'a &'a str> + Clone,
    shapes: &[NameShape],
    dos: DosWildcards,
) -> bool {
    let trimmed = pattern.trim_end_matches(['.', ' ']);
    [pattern, trimmed].iter().any(|pattern| {
        if pattern.is_empty() {
            return false;
        }
        let (tokens, optional) = cmd_tokens(pattern, dos);
        names
            .clone()
            .any(|name| matches_cmd(&tokens, &optional, name))
            || shapes.iter().any(|shape| {
                matches_by(&tokens, &optional, shape.len(), &|at, token| {
                    shape[at].iter().any(|c| token.takes(*c, Case::Folded))
                })
            })
    })
}

/// Returns the tokens of a cmd pattern, and which of them can match nothing.
///
/// These can match nothing:
///
/// - a `?` in a run at the end or just before a `.`;
/// - a `.` followed by `*` or `?`: cmd's DOS dot, which can match nothing at
///   the end of a name. Any such dot is taken to, to err to Risky;
/// - cmd's own `>` and `"`, anywhere.
pub(super) fn cmd_tokens(pattern: &str, dos: DosWildcards) -> (Vec<Token>, Vec<bool>) {
    let tokens = tokens_in(pattern, Flavour::Windows, Brackets::Bash, dos);
    let mut optional: Vec<bool> = tokens
        .iter()
        .map(|token| matches!(token, Token::DosAny | Token::DosDot))
        .collect();
    let wild = |token: &Token| matches!(token, Token::Star | Token::Any | Token::DosAny);
    // The tail of wildcards at the end, and the dot before it.
    let tail = tokens
        .iter()
        .rposition(|token| !wild(token))
        .map_or(0, |at| at + 1);
    optional[tail..].fill(true);
    if tail > 0 && tokens[tail - 1] == Token::Literal('.') {
        optional[tail - 1] = true;
    }
    for (at, token) in tokens.iter().enumerate() {
        if *token == Token::Literal('.') {
            if matches!(tokens.get(at + 1), Some(Token::Star | Token::Any)) {
                optional[at] = true;
            }
            let run = tokens[..at]
                .iter()
                .rev()
                .take_while(|token| matches!(token, Token::Any | Token::DosAny))
                .count();
            optional[at - run..at].fill(true);
        }
    }
    (tokens, optional)
}

/// Whether the cmd pattern given as `tokens` matches `name`.
///
/// See [`cmd_tokens`]. It matches with no case, and with the leading dot open
/// to wildcards.
pub(super) fn matches_cmd(tokens: &[Token], optional: &[bool], name: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    matches_by(tokens, optional, name.len(), &|at, token| {
        token.takes(name[at], Case::Folded)
    })
}

/// Whether `tokens` can match a name of `len` characters.
///
/// The closure `takes(position, token)` says whether the token (not a `*`)
/// takes the character at `position`. A token marked in `optional` can also
/// match nothing. The name is read position by position. So a position that
/// can be any of several characters is asked once.
pub(super) fn matches_by(
    tokens: &[Token],
    optional: &[bool],
    len: usize,
    takes: &dyn Fn(usize, &Token) -> bool,
) -> bool {
    let mut start = vec![false; tokens.len() + 1];
    start[0] = true;
    run(tokens, optional, start, len, takes)[tokens.len()]
}

/// Returns the token positions `tokens` can stand at after reading `len`
/// characters.
///
/// See [`matches_by`]. It starts from the positions marked in `states`.
pub(super) fn run(
    tokens: &[Token],
    optional: &[bool],
    marks: Vec<bool>,
    len: usize,
    takes: &dyn Fn(usize, &Token) -> bool,
) -> Vec<bool> {
    run_at(tokens, optional, marks, len, |position, state| {
        takes(position, &tokens[state])
    })
}

/// Runs the pattern as [`run`] does, visiting only the live positions.
///
/// The closure `takes(position, state)` says whether the token at index
/// `state` (not a `*`) takes the character at `position`. Only the positions
/// that are live are visited. So a long pattern of which little is live costs
/// little for each character.
pub(super) fn run_at(
    tokens: &[Token],
    optional: &[bool],
    mut marks: Vec<bool>,
    len: usize,
    takes: impl Fn(usize, usize) -> bool,
) -> Vec<bool> {
    let mut live: Vec<usize> = (0..marks.len()).filter(|state| marks[*state]).collect();
    settle(tokens, optional, &mut marks, &mut live);
    let mut next_marks = vec![false; marks.len()];
    let mut next_live = Vec::new();
    for position in 0..len {
        for &state in &live {
            let Some(token) = tokens.get(state) else {
                continue;
            };
            let to = if *token == Token::Star {
                state
            } else if takes(position, state) {
                state + 1
            } else {
                continue;
            };
            if !next_marks[to] {
                next_marks[to] = true;
                next_live.push(to);
            }
        }
        settle(tokens, optional, &mut next_marks, &mut next_live);
        for &state in &live {
            marks[state] = false;
        }
        std::mem::swap(&mut marks, &mut next_marks);
        std::mem::swap(&mut live, &mut next_live);
        next_live.clear();
    }
    marks
}

/// Marks every position reached from a live one by skipping empty tokens.
///
/// It also adds them to `live`. An empty token can match nothing: a `*`, or one
/// marked in `optional`.
pub(super) fn settle(
    tokens: &[Token],
    optional: &[bool],
    marks: &mut [bool],
    live: &mut Vec<usize>,
) {
    let mut next = 0;
    while let Some(&from) = live.get(next) {
        next += 1;
        let mut at = from;
        while at < tokens.len() && (tokens[at] == Token::Star || optional[at]) && !marks[at + 1] {
            marks[at + 1] = true;
            live.push(at + 1);
            at += 1;
        }
    }
}

/// Whether the pattern part `pattern` matches the file name `name`.
///
/// `*` is any run of characters, `?` is one character, and `[...]` is one
/// character of a class (`a-z` is a range; a `]` first in the class is
/// itself). A `[` with no `]` after it is just a `[`. A part never holds a
/// separator, so neither does a name.
///
/// `flavour` says how the pattern is read and how names compare:
/// - `Posix`: `[!x]` and `[^x]` are any other character, and names compare
///   with case.
/// - `Windows`: PowerShell has no negation, so `!` and `^` are members of the
///   class. A backtick makes the next character itself (`` `* `` is a star).
///   Names compare without case, by the Unicode lower and upper case of each
///   character, so that `ı` and `İ` count as an `i`.
///
/// `hidden` is the dotglob setting: whether a wildcard can match a name's
/// leading dot, as PowerShell and cmd wildcards do. When it is `false`, the
/// POSIX rule holds: a name that starts with `.` is matched only by a pattern
/// that starts with a literal `.`.
#[must_use]
pub fn matches(pattern: &str, name: &str, flavour: Flavour, hidden: bool) -> bool {
    matches_case(pattern, name, flavour, hidden.into(), Case::Sensitive)
}

/// Answers [`matches()`] with the leading-dot rule given as a [`Dotglob`].
pub(crate) fn matches_dotglob(
    pattern: &str,
    name: &str,
    flavour: Flavour,
    dotglob: Dotglob,
) -> bool {
    matches_case(pattern, name, flavour, dotglob, Case::Sensitive)
}

/// Answers [`matches()`] with names compared without case on POSIX too.
///
/// This is how `find -iname` and `-ipath` compare them.
///
/// `hidden` is the dotglob setting, as for [`matches()`].
#[must_use]
pub fn matches_ignoring_case(pattern: &str, name: &str, flavour: Flavour, hidden: bool) -> bool {
    matches_case(pattern, name, flavour, hidden.into(), Case::Folded)
}

/// Answers [`matches()`] on POSIX, for a name that may be stored in other cases.
///
/// It says whether the pattern, compared with case, matches the name with
/// any of its characters in its lower or upper case. A file system that
/// ignores case may hold it so. A character is taken when the pattern takes
/// it, its lower case or its upper case, each read with case. So
/// `[!R]ules.md` matches `rules.md`, which a fold of both would refuse. On
/// Windows names compare without case, as in [`matches()`].
///
/// `hidden` is the dotglob setting, as for [`matches()`].
#[must_use]
pub fn matches_in_any_case(pattern: &str, name: &str, flavour: Flavour, hidden: bool) -> bool {
    if flavour == Flavour::Windows {
        return matches_case(pattern, name, flavour, hidden.into(), Case::Folded);
    }
    let name: Vec<char> = name.chars().collect();
    Brackets::BOTH.iter().any(|&brackets| {
        let tokens = tokens(pattern, flavour, brackets);
        matches_tokens(&tokens, &name, hidden.into(), |token, c| {
            let (lower, upper) = cases(c);
            let takes = |c: char| token.takes(c, Case::Sensitive);
            takes(c) || takes(lower) || takes(upper)
        })
    })
}

/// Answers [`matches()`] with names compared without case by `case` or on Windows.
pub(super) fn matches_case(
    pattern: &str,
    name: &str,
    flavour: Flavour,
    dotglob: Dotglob,
    case: Case,
) -> bool {
    let case = case.on(flavour);
    // `[.x.]` and `[=x=]` are elements in bash and plain members in zsh, and
    // a pattern on POSIX may be read by either: it matches when either
    // reading of it does.
    let name: Vec<char> = name.chars().collect();
    let readings: &[Brackets] = if case.is_folded() {
        &[Brackets::Bash]
    } else {
        &Brackets::BOTH
    };
    readings.iter().any(|&brackets| {
        let tokens = tokens(pattern, flavour, brackets);
        matches_tokens(&tokens, &name, dotglob, |token, c| token.takes(c, case))
    })
}

/// Whether the `tokens` of a pattern match the file name `name`.
///
/// The closure `takes` says whether a token (not a `*`) takes a character.
pub(super) fn matches_tokens(
    tokens: &[Token],
    name: &[char],
    dotglob: Dotglob,
    takes: impl Fn(&Token, char) -> bool,
) -> bool {
    if !dotglob.is_on()
        && name.first() == Some(&'.')
        && tokens.first() != Some(&Token::Literal('.'))
    {
        return false;
    }
    let (mut at, mut on) = (0, 0);
    // Where the last `*` was and the name position it has taken up to.
    let mut star: Option<(usize, usize)> = None;
    while on < name.len() {
        match tokens.get(at) {
            Some(Token::Star) => {
                star = Some((at, on));
                at += 1;
            }
            Some(token) if takes(token, name[on]) => {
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
    tokens[at..].iter().all(|token| *token == Token::Star)
}
