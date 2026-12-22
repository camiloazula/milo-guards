//! What the tables share.
//!
//! They share:
//! - the directories commands run with;
//! - a check that names every wrong row at once, and one that a row breaks one
//!   rule and not another;
//! - the makers of the paths a reads-only line lists;
//! - the checks of `tests/timing/`, which alone reads the clock, for the times
//!   it holds;
//! - in [`cases`], the runner of the case files in `tests/cases`;
//! - in [`inline`], the builder of nested inline code;
//! - in [`lines`], the long lines both a test of an answer and a timed test
//!   build;
//! - in [`misplaced`], the check that the ranges `locate` gives agree with
//!   `judge` and with the line.

#![allow(dead_code, unreachable_pub, unused_imports)]

pub mod cases;
pub mod inline;
pub mod lines;

use std::path::PathBuf;
use std::time::Duration;

use milo_guards_core::testing;
pub use milo_guards_core::testing::{macos, posix, windows};
use milo_guards_shell::{
    effect, effect_paths, explain, judge, locate, Covers, Effect, How, Located, Paths, Reach,
    ReadPath, Rule, Shell,
};

/// The format characters of Unicode 17.0 (category `Cf`), which the tree
/// escapes.
///
/// The library's own test lists the ones it must hold without reading this
/// table.
const FORMAT: [(char, char); 21] = [
    ('\u{00ad}', '\u{00ad}'),
    ('\u{0600}', '\u{0605}'),
    ('\u{061c}', '\u{061c}'),
    ('\u{06dd}', '\u{06dd}'),
    ('\u{070f}', '\u{070f}'),
    ('\u{0890}', '\u{0891}'),
    ('\u{08e2}', '\u{08e2}'),
    ('\u{180e}', '\u{180e}'),
    ('\u{200b}', '\u{200f}'),
    ('\u{202a}', '\u{202e}'),
    ('\u{2060}', '\u{2064}'),
    ('\u{2066}', '\u{206f}'),
    ('\u{feff}', '\u{feff}'),
    ('\u{fff9}', '\u{fffb}'),
    ('\u{110bd}', '\u{110bd}'),
    ('\u{110cd}', '\u{110cd}'),
    ('\u{13430}', '\u{1343f}'),
    ('\u{1bca0}', '\u{1bca3}'),
    ('\u{1d173}', '\u{1d17a}'),
    ('\u{e0001}', '\u{e0001}'),
    ('\u{e0020}', '\u{e007f}'),
];

/// Returns a text as the tree prints it.
///
/// A control character, a line or paragraph separator and a format character
/// are written as escapes.
pub fn as_printed(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            if c.is_control()
                || matches!(c, '\u{2028}' | '\u{2029}')
                || FORMAT.iter().any(|&(from, to)| (from..=to).contains(&c))
            {
                c.escape_debug().collect::<Vec<_>>()
            } else {
                vec![c]
            }
        })
        .collect()
}

/// Runs the shell guard's `judge`, holding the line's `effect` and `explain` to
/// agree.
///
/// See [`disagreements`].
///
/// The tests of a finding's target and of what a line nested too deep gives
/// judge their lines through this. So each line they name goes through both
/// too, as every case of a case file does.
pub fn judge_agreeing(command: &str, shell: Shell, paths: &Paths) -> milo_guards_shell::Assessment {
    let wrong = disagreements(shell, paths, [command]);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    judge(command, shell, paths)
}

/// Returns the rules a line breaks, in order.
pub fn rules(command: &str, shell: Shell, paths: &Paths) -> Vec<Rule> {
    testing::rules(command, |line| judge(line, shell, paths))
}

/// Checks that every `safe` line is safe and every `risky` line breaks its
/// rule.
///
/// The rows that do not are named together. Every row also goes through
/// [`effect`], whose answer must agree with `judge`'s: see [`disagreements`].
pub fn check(shell: Shell, paths: &Paths, safe: &[&str], risky: &[(&str, Rule)]) {
    let rows = safe
        .iter()
        .copied()
        .chain(risky.iter().map(|(line, _)| *line));
    let wrong = disagreements(shell, paths, rows);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    testing::check(safe, risky, |line| judge(line, shell, paths));
}

/// Returns the lines of `rows` the three readers disagree on.
///
/// Those are the lines `judge` finds risky yet `effect` calls reads-only, and
/// the lines `explain` gets wrong.
///
/// Risky here means for anything but running as root or reading a key. Such
/// risks are a delete, an overwrite, a disk wipe, a discard of git work, a
/// script the guard does not read, and so on. There must be none: a line the
/// guard flags is not one that only reads.
///
/// The command `sudo cat` is `Elevated` and reads only. The command
/// `cat ~/.ssh/id_rsa` is `ReadSecret` and reads only. So neither alone counts.
///
/// It also gives the lines whose `explain` does not give `judge`'s findings and
/// assessment, or whose tree does not show every finding.
pub fn disagreements<'a>(
    shell: Shell,
    paths: &Paths,
    rows: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    rows.into_iter()
        .flat_map(|line| {
            let assessment = judge(line, shell, paths);
            let flagged: Vec<Rule> = assessment
                .findings()
                .iter()
                .map(|finding| finding.rule)
                .filter(|rule| !matches!(rule, Rule::Elevated | Rule::ReadSecret))
                .collect();
            let reads = (!flagged.is_empty()
                && matches!(effect(line, shell, paths), Effect::ReadsOnly(_)))
            .then(|| format!("reads only, but judge finds {flagged:?}: {line}"));
            let explanation = explain(line, shell, paths);
            let tree = explanation.to_string();
            let unshown = assessment
                .findings()
                .iter()
                .any(|finding| !tree.contains(&as_printed(&finding.reason)));
            let explained = (explanation.assessment() != assessment
                || explanation.findings() != assessment.findings()
                || unshown)
                .then(|| format!("explain and judge disagree: {line}"));
            reads
                .into_iter()
                .chain(explained)
                .chain(path_disagreement(shell, paths, line))
                .chain(misplaced(shell, paths, line))
        })
        .collect()
}

/// Returns what is wrong with the ranges [`locate`] gives `line`.
///
/// Every case of every case file, every row of every table and the random lines
/// go through this.
///
/// - The findings are `judge`'s, in the same order.
/// - Every range is inside the line and on its character boundaries, and
///   is empty only when the line is.
/// - A range that covers the line covers all of it.
/// - A range that covers the finding's target reads as the target (see
///   [`reads_as`]), and only a finding with a target has one.
pub fn misplaced(shell: Shell, paths: &Paths, line: &str) -> Vec<String> {
    let located = locate(line, shell, paths);
    let assessment = judge(line, shell, paths);
    let mut wrong = Vec::new();
    let found: Vec<_> = located.iter().map(|at| at.finding.clone()).collect();
    if found != assessment.findings() {
        wrong.push(format!("locate and judge disagree: {line:?}"));
    }
    for at in &located {
        if let Some(why) = misplaced_one(shell, paths, line, at) {
            wrong.push(format!(
                "{why}: {:?} at {:?} in {line:?}",
                at.finding, at.range
            ));
        }
    }
    wrong
}

/// Returns what is wrong with the range of one finding of `line` (see
/// [`misplaced`]).
fn misplaced_one(shell: Shell, paths: &Paths, line: &str, at: &Located) -> Option<String> {
    let range = at.range.clone();
    let Some(text) = line.get(range.clone()) else {
        return Some("a range outside the line or off its characters".to_string());
    };
    if range.is_empty() && !line.is_empty() {
        return Some("an empty range".to_string());
    }
    match at.covers {
        Covers::Line if range != (0..line.len()) => {
            Some("a line range that is not the line".to_string())
        }
        Covers::Target => match at.finding.target.as_deref() {
            None => Some("a target range without a target".to_string()),
            Some(target) if !reads_as(text, target, shell, paths) => {
                Some(format!("a target range that does not read as {target:?}"))
            }
            Some(_) => None,
        },
        _ => None,
    }
}

/// Whether `text`, the range of a finding of `shell`, reads as `target`.
///
/// It does when its bytes are the target: a word with nothing to read in it, or
/// a part of the line the guard passed on as it is. It also does when the guard
/// reads the text as one word, as it reads every word, and reads it as that one
/// word and nothing else.
///
/// The word is read by `explain` in two ways:
/// - as the argument of a program that does nothing with it (`:`,
///   `Write-Output`, a program cmd hands its line to);
/// - as a line of its own, for a program or a wrapper.
///
/// It is read in the line's shell and in the other two. A word of a script
/// the line runs (`pwsh -c '…'`) is read in that script's shell.
pub fn reads_as(text: &str, target: &str, shell: Shell, paths: &Paths) -> bool {
    if text == target {
        return true;
    }
    let shells = [shell, Shell::Posix, Shell::PowerShell, Shell::Cmd];
    shells.iter().any(|&shell| {
        let fronts: &[&str] = match shell {
            Shell::Posix => &[": ", ""],
            Shell::PowerShell => &["Write-Output ", ""],
            _ => &["x ", "echo ", ""],
        };
        fronts.iter().any(|front| {
            let read = explain(&format!("{front}{text}"), shell, paths);
            // One word, read as the target: the program alone, or the one
            // argument. A word with a brace list in it is read twice, as
            // written and as the words it makes, a second unit of the same
            // program.
            let program = read.units.first().map(|unit| unit.program.as_str());
            (read.units.len() == 1
                || read.units.len() == 2
                    && program == read.units.get(1).map(|unit| unit.program.as_str()))
                && read.units.first().is_some_and(|unit| {
                    if front.is_empty() {
                        unit.args.is_empty()
                            && (unit.program == target
                                || unit.wrappers.first().is_some_and(|w| w == target))
                    } else {
                        unit.args.len() == 1 && unit.args[0].written == target
                    }
                })
        })
    })
}

/// Whether `effect_paths` of `line` disagrees with `effect`.
///
/// The paths must be `Some` exactly when the line is reads-only. When its reach
/// is the workspace, every path must be inside a workspace folder or a
/// temporary folder by its spelling. Every row of every table goes through this
/// too.
pub fn path_disagreement(shell: Shell, paths: &Paths, line: &str) -> Option<String> {
    let effect = effect(line, shell, paths);
    let listed = effect_paths(line, shell, paths);
    let reads = matches!(effect, Effect::ReadsOnly(_));
    if listed.is_some() != reads {
        return Some(format!(
            "paths are {listed:?} but effect is {effect:?}: {line}"
        ));
    }
    if let Some(unordered) = listed.as_deref().and_then(unordered) {
        return Some(format!("{unordered}: {line}"));
    }
    if effect != Effect::ReadsOnly(Reach::Workspace) {
        return None;
    }
    // The paths are spelled as the machine spells them: the Windows way on
    // a Windows machine, in a POSIX shell there too (Git Bash). A folder that
    // starts with two separators is listed as a share is spelled.
    let cwd = paths.cwd.to_string_lossy();
    let windows = shell != Shell::Posix
        || cwd.as_bytes().get(1) == Some(&b':')
        || cwd.starts_with("//")
        || cwd.starts_with(r"\\");
    listed?
        .iter()
        .map(|read| read.path.to_string_lossy().into_owned())
        .find(|path| !stays(path, paths, windows))
        .map(|path| format!("reads only in the workspace, but lists {path}: {line}"))
}

/// Returns where `list`, an `effect_paths` answer, is out of order or repeats a
/// path.
///
/// A path repeats when its text does.
///
/// A path is read as the system it is spelled for reads it, not as the tests'
/// host does. A Windows path, with a drive or a `\` first, is split at `\` and
/// `/`. Any other is split at `/` alone. Empty parts and `.` are left out, then
/// the path is read. So the list is the same on every host.
fn unordered(list: &[ReadPath]) -> Option<String> {
    fn key(read: &ReadPath) -> (bool, Vec<String>, How) {
        let text = read.path.to_string_lossy();
        let windows = matches!(text.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
            || text.starts_with('\\');
        let separators: &[char] = if windows { &['\\', '/'] } else { &['/'] };
        let parts = text
            .split(separators)
            .filter(|part| !part.is_empty() && *part != ".")
            .map(str::to_string)
            .collect();
        (windows, parts, read.how.clone())
    }
    list.windows(2)
        .find(|pair| key(&pair[0]) >= key(&pair[1]))
        .map(|pair| {
            format!(
                "paths not in order or listed twice: {:?} then {:?}",
                pair[0], pair[1]
            )
        })
}

/// Whether `path` is inside a workspace folder or a temporary folder, as
/// spelled.
///
/// The macOS names for the root volume are dropped first.
fn stays(path: &str, paths: &Paths, windows: bool) -> bool {
    let key = |text: &str| {
        let text = if windows {
            text.replace('\\', "/").to_ascii_lowercase()
        } else {
            text.to_string()
        };
        let mut text = text.as_str();
        // A long path's share is the share.
        if let Some(share) = text.strip_prefix("//?/unc").filter(|_| windows) {
            text = share;
        }
        for link in [
            "/system/volumes/data",
            "/volumes/macintosh hd - data",
            "/volumes/macintosh hd",
        ] {
            if !windows && text.to_ascii_lowercase().starts_with(link) {
                text = &text[link.len()..];
            }
        }
        // `effect` judges by spelling, so the `..` the list keeps are applied
        // here, as the guard's own verdict applies them.
        let mut parts: Vec<&str> = Vec::new();
        for part in text.split('/').filter(|part| !part.is_empty()) {
            if part == ".." {
                parts.pop();
            } else {
                parts.push(part);
            }
        }
        format!("/{}", parts.join("/"))
            .trim_end_matches('/')
            .to_string()
    };
    let inside = |path: &str, folder: &str| {
        let (path, folder) = (key(path), key(folder));
        path == folder || path.starts_with(&format!("{folder}/"))
    };
    let home = paths.home.to_string_lossy().into_owned();
    let temporary: Vec<String> = if windows {
        vec![
            format!("{home}\\AppData\\Local\\Temp"),
            "C:\\Windows\\Temp".to_string(),
        ]
    } else {
        [
            "/tmp",
            "/private/tmp",
            "/var/tmp",
            "/private/var/tmp",
            "/var/folders",
            "/private/var/folders",
        ]
        .map(String::from)
        .to_vec()
    };
    paths
        .workspaces
        .iter()
        .map(|folder| folder.to_string_lossy().into_owned())
        .chain(temporary)
        .any(|folder| inside(path, &folder))
}

/// Checks that every `lines` row breaks `has` and does not break `lacks`.
///
/// The rows that do not are named together.
pub fn only(shell: Shell, paths: &Paths, has: Rule, lacks: Rule, lines: &[&str]) {
    let wrong: Vec<String> = lines
        .iter()
        .filter_map(|line| {
            let found = rules(line, shell, paths);
            (!found.contains(&has) || found.contains(&lacks))
                .then(|| format!("expected {has:?} without {lacks:?}: {line}\n    got {found:?}"))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} rows wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Checks that the `effect` of each `lines` row is `expected`.
///
/// The rows that are not are named together.
pub fn check_effect(shell: Shell, paths: &Paths, expected: Effect, lines: &[&str]) {
    let wrong: Vec<String> = lines
        .iter()
        .flat_map(|line| {
            let got = effect(line, shell, paths);
            let wrong = (got != expected)
                .then(|| format!("expected {expected:?}: {line}\n    got {got:?}"));
            wrong
                .into_iter()
                .chain(path_disagreement(shell, paths, line))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} rows wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Checks that `effect_paths` of each row's line is the row's list.
///
/// It must also agree with `effect` (see [`path_disagreement`]). The rows that
/// do not are named together.
pub fn lists(shell: Shell, paths: &Paths, rows: &[(&str, Vec<ReadPath>)]) {
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|(line, want)| {
            let got = effect_paths(line, shell, paths);
            let disagree = path_disagreement(shell, paths, line);
            (got.as_ref() != Some(want) || disagree.is_some())
                .then(|| format!("{line}\n    want {want:?}\n    got  {got:?}\n    {disagree:?}"))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} rows wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Returns a path read as it is.
pub fn exact(path: &str) -> ReadPath {
    ReadPath {
        path: PathBuf::from(path),
        how: How::Exact,
    }
}

/// Returns a pattern: the folder it expands in, and the rest.
pub fn glob(path: &str, rest: &str) -> ReadPath {
    ReadPath {
        path: PathBuf::from(path),
        how: How::Glob(rest.to_string()),
    }
}

/// Returns a walk of the folder at `path` that never opens what links lead to.
pub fn walk(path: &str) -> ReadPath {
    ReadPath {
        path: PathBuf::from(path),
        how: How::Tree {
            follows_links: false,
        },
    }
}

/// Returns a walk of the folder at `path` that opens what links lead to.
pub fn walk_through_links(path: &str) -> ReadPath {
    ReadPath {
        path: PathBuf::from(path),
        how: How::Tree {
            follows_links: true,
        },
    }
}

/// Returns the reason of the first finding of `rule` that `judge` gives `line`.
pub fn reason(line: &str, shell: Shell, paths: &Paths, rule: Rule) -> Option<String> {
    judge(line, shell, paths)
        .findings()
        .iter()
        .find(|finding| finding.rule == rule)
        .map(|finding| finding.reason.clone())
}

/// Checks that a line a quarter the size takes about a quarter of the time.
///
/// A line read in quadratic time takes sixteen times as long instead. The time
/// of a line is taken by `took`, and `line` makes the line of a size. The two
/// are compared with each other. So a slow or busy machine, which slows both,
/// does not fail it.
///
/// The longer line taking less than half the time of the shorter fails too.
/// Then the guard stops reading at a count between the two sizes. Two sizes
/// cannot show how it grows below that, so the shape is held to
/// [`assert_within`] instead. The `assert_linear` in `tests/timing/` gives it
/// the time `judge` takes.
pub fn assert_linear_by(
    what: &str,
    took: impl Fn(&str) -> Duration,
    line: impl Fn(usize) -> String,
) {
    let held = linear_by(what, took, line);
    assert!(held.is_ok(), "{}", held.err().unwrap_or_default());
}

/// Runs [`assert_linear_by`], but returns what is wrong instead of failing.
///
/// So a table of rows names every row that is.
pub fn linear_by(
    what: &str,
    took: impl Fn(&str) -> Duration,
    line: impl Fn(usize) -> String,
) -> Result<(), String> {
    let floor = Duration::from_millis(5);
    let mut last = (Duration::ZERO, Duration::ZERO);
    let linear = (0..3).any(|_| {
        let small = took(&line(16 * 1024));
        let big = took(&line(64 * 1024));
        last = (small, big);
        let capped = small > floor && big * 2 < small;
        big <= 10 * small.max(floor) && !capped
    });
    let ratio = last.1.as_secs_f64() / last.0.max(floor).as_secs_f64();
    report(
        &format!("64 KB {ratio:.1} times 16 KB, of 10: {what}"),
        ratio / 10.0,
    );
    if linear {
        Ok(())
    } else {
        Err(format!(
            "{what}: 16 KB took {:?}, 64 KB took {:?}; a longer line much quicker \
             is read only to a count, for `assert_within`",
            last.0, last.1
        ))
    }
}

/// The sizes, in KB, at which [`assert_within`] holds a stage that feeds many
/// clients.
///
/// They are finer around 16 to 24 KB, where the count is reached.
pub const STAGE_SIZES: [usize; 9] = [4, 8, 12, 16, 20, 24, 32, 48, 64];

/// Checks that each size of a shape is held to `bound`.
///
/// The guard reads such a shape only to a count, past which it stops.
///
/// Two sizes cannot show how the time grows below the count. So the line of
/// each of `sizes`, in KB, up to and past the count, is held to `bound`. The
/// bound is set wide enough for a machine several times slower. A line over the
/// bound is timed again, up to three times in all, and the quickest counts. So
/// a `took` of one run is enough. Run only in an optimized build.
pub fn assert_within(
    what: &str,
    bound: Duration,
    sizes: &[usize],
    took: impl Fn(&str) -> Duration,
    line: impl Fn(usize) -> String,
) {
    let held = within(what, bound, sizes, took, line);
    assert!(held.is_ok(), "{}", held.err().unwrap_or_default());
}

/// Runs [`assert_within`], but returns what is wrong instead of failing.
///
/// It names the first size over the bound. So a table of rows names every row
/// that is.
pub fn within(
    what: &str,
    bound: Duration,
    sizes: &[usize],
    took: impl Fn(&str) -> Duration,
    line: impl Fn(usize) -> String,
) -> Result<(), String> {
    let mut slowest = (Duration::ZERO, 0);
    for size in sizes {
        let line = line(size * 1024);
        if line.len() > 64 * 1024 {
            return Err(format!(
                "{what}: {} bytes, past the length limit",
                line.len()
            ));
        }
        let mut quickest = Duration::MAX;
        for _ in 0..3 {
            quickest = quickest.min(took(&line));
            if quickest < bound {
                break;
            }
        }
        slowest = slowest.max((quickest, *size));
        if quickest >= bound {
            break;
        }
    }
    let (time, size) = slowest;
    if under(&format!("{what}, at {size} KB"), time, bound) {
        Ok(())
    } else {
        Err(format!("{what}: {size} KB took {time:?}"))
    }
}

/// The sizes, in KB, at which [`steady_by`] holds how a shape's time grows.
///
/// The guard reads such a shape only to a count.
///
/// Each size is paired with the line four times as long. So the pairs run from
/// 1 KB against 4 KB to 16 KB against the length limit.
pub const STEADY_SIZES: [usize; 5] = [1, 2, 4, 8, 16];

/// Checks that each pair of sizes of a shape is held to a ratio.
///
/// The guard reads such a shape only to a count, past which it stops.
///
/// Two sizes cannot show how its time grows below the count. A fixed bound
/// measures the machine. On GitHub's runner one such row went past one, and
/// others come within half of it on a runner a few times slower.
///
/// So at each of `sizes`, in KB, below and past the count, the line four times
/// as long takes at most ten times as long. The function `took` times each.
/// Linear below the count, it takes four times as long. Flat past it, it takes
/// as long. A quadratic read takes sixteen times as long.
///
/// A time under 5 ms counts as 5 ms, so a fast machine's noise is no ratio. A
/// slow or busy machine slows both lines of a pair alike, so its speed cancels
/// out. A pair over the ratio is timed again, up to three times in all, and the
/// lowest ratio counts. So a `took` of one run is enough.
pub fn steady_by(
    what: &str,
    sizes: &[usize],
    took: impl Fn(&str) -> Duration,
    line: impl Fn(usize) -> String,
) -> Result<(), String> {
    let floor = Duration::from_millis(5);
    // The pair that grew most: its ratio, its size, and the times of both.
    let mut worst = (0.0, 0, Duration::ZERO, Duration::ZERO);
    for &size in sizes {
        let (short, long) = (line(size * 1024), line(4 * size * 1024));
        if long.len() > 64 * 1024 {
            return Err(format!(
                "{what}: {} bytes, past the length limit",
                long.len()
            ));
        }
        let mut lowest = (f64::MAX, Duration::ZERO, Duration::ZERO);
        for _ in 0..3 {
            let (a, b) = (took(&short), took(&long));
            let ratio = b.as_secs_f64() / a.max(floor).as_secs_f64();
            if ratio < lowest.0 {
                lowest = (ratio, a, b);
            }
            if lowest.0 <= 10.0 {
                break;
            }
        }
        if lowest.0 > worst.0 {
            worst = (lowest.0, size, lowest.1, lowest.2);
        }
        if lowest.0 > 10.0 {
            break;
        }
    }
    let (ratio, size, a, b) = worst;
    report(
        &format!("{} KB {ratio:.1} times {size} KB, of 10: {what}", 4 * size),
        ratio / 10.0,
    );
    if ratio <= 10.0 {
        Ok(())
    } else {
        Err(format!(
            "{what}: {size} KB took {a:?}, {} KB took {b:?}, {ratio:.1} times",
            4 * size
        ))
    }
}

/// Returns the first 40 characters of `line`, to name a row by.
pub fn head(line: &str) -> String {
    line.chars().take(40).collect()
}

/// Whether `took` is under `bound`, saying on standard output how near it
/// came ([`report`]).
pub fn under(what: &str, took: Duration, bound: Duration) -> bool {
    report(
        &format!("{took:.1?} of {bound:?}: {what}"),
        took.as_secs_f64() / bound.as_secs_f64(),
    );
    took < bound
}

/// Prints how near a timed row came to its bound, `share` of it.
///
/// The line reads `timing: 41.0% <the row>`. The `just timing` recipe shows
/// what each passing test printed (`--show-output`). So the timing job's log
/// holds every row's time on the runner, not only a failing row's. The margin a
/// row has there is read from it. A row within half of its bound is held to how
/// its time grows, or to a count, instead (docs/maintainers.md).
#[allow(
    clippy::disallowed_macros,
    reason = "a timing test prints each row's time, for the timing job's log"
)]
pub fn report(what: &str, share: f64) {
    println!("timing: {:5.1}% {what}", share * 100.0);
}

/// What makes a line of about a size, for [`assert_linear_by`].
pub type Maker<'a> = &'a dyn Fn(usize) -> String;

/// Returns `part` repeated to fill `size` bytes, less `slack` for what is
/// around it.
pub fn filled(part: &str, size: usize, slack: usize) -> String {
    part.repeat((size - slack) / part.len())
}

/// Scales `count`, the count of a line of 64 KB, to a line of `size`.
///
/// It is for [`assert_linear_by`].
///
/// A row is written at the length limit, and the same row a quarter as long.
pub fn at(count: usize, size: usize) -> usize {
    count * size / (64 * 1024)
}
