//! What the reader of inline code found, in the shell's own terms.
//!
//! A delete is `rm -rf PATH`, and a move is `mv`. A command line is a script
//! `sh -c` reads, and a literal argument list is a unit. The code itself is
//! read by `milo-guards-code`. Nothing here knows a language.

use milo_guards_code::{self as reader, Act, Budget, Language};
use milo_guards_core::reasons::{
    ENVIRONED, HANDED, LOADS_OUTSIDE, PARTIAL, TOO_DEEP, UNKNOWN_WORD, UNPLACED_READ, UNPLACED_RUN,
    UNREAD,
};

use super::{shorten, Code};
use crate::finding_message::Message;
use crate::launch;
use crate::unit::{self, Arg, Split, Unit};
use crate::{Finding, Rule, Shell};

/// Returns a value of the code as the shell's rules take an argument.
fn arg(value: reader::Arg) -> Arg {
    match value {
        reader::Arg::Known(text) => Arg::Known(text),
        reader::Arg::Unknown(text) => Arg::Unknown(text),
        // A path somewhere in a folder reads as a word with an expansion at
        // its end: `'/home/me/.ssh/id_' + n` as `~/.ssh/$n` is.
        reader::Arg::Below { folder, source } => Arg::Template {
            text: format!("{folder}{}", crate::arg::OPAQUE),
            source: source.into(),
            runs: false,
        },
    }
}

/// Returns the work the reader may do for the line.
///
/// Every reading of its code, and of the code inside that code, draws from
/// the one budget. The budget is made for the line's length at its first
/// reading. So nesting does not multiply the work.
fn budget<'s>(split: &'s mut Split, code: &str) -> &'s Budget {
    split.inline_budget(code.len())
}

/// Reads `pieces` of code in `language` and adds what they do to the split.
///
/// The code runs `depth` levels deep, from the directory the interpreter is
/// told to work in.
pub(crate) fn apply_all(
    split: &mut Split,
    unit: usize,
    language: Language,
    code: &Code,
    depth: usize,
) {
    let outer = split.dir_snapshot();
    start_code(split, code, depth);
    let pieces = decoded_pieces(split, code);
    for (at, piece) in pieces.iter().enumerate() {
        // What each piece does is placed at the word it is in.
        let source = code.sources.get(at).copied().unwrap_or_default();
        split.launch(unit, source);
        match piece {
            Arg::Known(text) => apply(split, language, text, depth, CodeStart::Placed),
            other => split.problem(
                Rule::Unknown,
                "runs code only known when it runs",
                Some(other.text()),
            ),
        }
    }
    let read = whole_reading(split, language, code, &pieces);
    // What the code as a whole comes to is placed at its first piece.
    split.launch(unit, code.sources.first().copied().unwrap_or_default());
    match read {
        WholeReading::No => split.unread_code(pieces.first().map_or("", Arg::text)),
        // JRuby reads the settings of the folder it runs in the same way.
        // Python code looks in the folder it runs in first, for an import,
        // a traceback or a codec. So it is only read whole there when that
        // folder is the workspace's. That is judged with the directories.
        WholeReading::LoadsFromFolder => split.imports(pieces.first().map_or("", Arg::text)),
        WholeReading::Yes => split.reads_later(pieces.first().map_or("", Arg::text)),
    }
    split.restore_dir(outer);
}

/// Notes what the interpreter is told before its code.
///
/// That is the directory it runs in, which the split moves to, and code it
/// reads from its input.
fn start_code(split: &mut Split, code: &Code, depth: usize) {
    match &code.dir {
        Some(dir @ Arg::Known(_)) => run(split, "cd", vec![flag("--"), dir.clone()], depth),
        Some(other) => split.problem(
            Rule::Unknown,
            "runs code from a directory only known when it runs",
            Some(other.text()),
        ),
        None => {}
    }
    if code.input {
        split.problem(
            Rule::Unknown,
            "reads code from its input after its own",
            None,
        );
    }
}

/// Returns the pieces of `code`.
///
/// Code in an ANSI-C word is the text it decodes to, where the shell decodes
/// it.
fn decoded_pieces(split: &Split, code: &Code) -> Vec<Arg> {
    let ansi = split.reads_ansi_c_words();
    code.pieces
        .iter()
        .map(
            |piece| match crate::words::brace_expansion::ansi_word(piece) {
                Some(text) if ansi => Arg::Known(text),
                _ => piece.clone(),
            },
        )
        .collect()
}

/// Whether inline code is read whole, and whether it may load what its folder holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WholeReading {
    /// The code is not read whole.
    No,
    /// The code is read whole and loads nothing from its folder.
    Yes,
    /// The code is read whole and may load what its folder holds.
    ///
    /// What the folder holds is an import, or the folder's settings.
    LoadsFromFolder,
}

/// Whether `pieces` of code in `language` are read whole, and what they may load.
///
/// Nothing found is only safe for code read whole. It must be written
/// whole on the line, with no option and no environment around the
/// interpreter. Nothing in it may be outside the subset (see
/// `milo_guards_code::understand`).
fn whole_reading(
    split: &mut Split,
    language: Language,
    code: &Code,
    pieces: &[Arg],
) -> WholeReading {
    match pieces {
        [Arg::Known(text)] if code.plain && !split.environment_set() => {
            let understood = if code.python2 {
                budget(split, text).understand_python2(text)
            } else {
                budget(split, text).understand(language, text)
            };
            match understood {
                reader::Understanding::NotUnderstood => WholeReading::No,
                reader::Understanding::Understood { imports } if imports || code.folder_config => {
                    WholeReading::LoadsFromFolder
                }
                reader::Understanding::Understood { .. } => WholeReading::Yes,
            }
        }
        _ => WholeReading::No,
    }
}

/// Reads code an interpreter takes from its input, and adds what it does.
///
/// What it does is added to the split.
///
/// The input is a here-document or here-string, run `depth` levels deep.
/// What it finds is kept. But code that is not written whole on the line is
/// never read whole, so a line it finds nothing in is `unknown`. Python reads
/// its input as bytes. It honours a coding declaration in the first two
/// lines, which may decode them to other text than the reader sees. Such
/// code is not read.
pub(crate) fn apply_input(split: &mut Split, language: Language, code: &str, depth: usize) {
    split.unread_code(code);
    if language == Language::Python && reader::declares_other_encoding(code) {
        split.problem(Rule::Unknown, UNREAD, Some(&shorten(code)));
    }
    apply(split, language, code, depth, CodeStart::Placed);
}

/// Whether inline code starts in a directory the reader can place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CodeStart {
    /// Where the line is, or a folder the code names.
    Placed,
    /// A dynamic directory, after a `chdir` the reader cannot place.
    Unplaced,
}

/// Reads `code` in `language` and adds what it does to the split.
///
/// The code runs `depth` levels deep.
///
/// The `start` says whether the code starts in a dynamic directory. Then it is
/// a piece of nested code run after a `chdir` the reader cannot place.
fn apply(split: &mut Split, language: Language, code: &str, depth: usize, start: CodeStart) {
    if !unit::within_limits(split, code, depth) {
        return;
    }
    if split.tree_levels_above() > unit::MAX_LEVELS_ABOVE_CODE {
        split.problem(Rule::Unreadable, TOO_DEEP, None);
        return;
    }
    // What the code does is placed at the word that holds it.
    split.enter_located_code();
    read_code(split, language, code, depth, start);
    split.leave_located_code();
}

/// Reads the code as [`apply`] does, once the code is let be read.
fn read_code(split: &mut Split, language: Language, code: &str, depth: usize, start: CodeStart) {
    let reading = budget(split, code).read(language, code);
    if reading.deep {
        split.problem(Rule::Unreadable, TOO_DEEP, None);
    }
    // A `chdir` in the code moves its own process, not the line.
    let outer = split.dir_snapshot();
    let places = places(budget(split, code), &reading.acts, depth);
    if places.len() == 1 {
        for act in reading.acts {
            perform(split, act, depth, start);
        }
    } else {
        // The code can be in any of these places when it runs an act:
        //
        // - a function is defined before the `chdir` and called after it;
        // - a loop's second pass follows the first pass's `chdir`;
        // - an action registered for later runs when the code ends.
        //
        // So each act is judged from each place, and from nowhere known
        // where that cannot be told.
        for act in reading.acts {
            if matches!(act, Act::Chdir(_)) {
                // Only where it goes is read here; the places hold the rest.
                perform(split, act, depth, start);
                split.restore_dir(outer.clone());
                continue;
            }
            for place in &places {
                for dir in place {
                    run(split, "cd", vec![flag("--"), dir.clone()], depth);
                }
                let start = after(start, place);
                perform(split, act.clone(), depth, start);
                split.restore_dir(outer.clone());
            }
        }
    }
    split.restore_dir(outer);
}

/// Whether nested code, run `depth` levels deep, may change the directory.
///
/// Nested code is like `exec("…")` or `eval("…")`. It may change the directory
/// when it is read, with its own language and at any depth, and holds a
/// `chdir`. Code the reader cannot follow may too. So may code that is too long
/// or too deep to read.
fn changes_directory(budget: &Budget, language: Language, code: &str, depth: usize) -> bool {
    if depth > unit::MAX_DEPTH || code.len() > unit::MAX_LEN {
        return true;
    }
    let reading = budget.read(language, code);
    reading.deep
        || reading.acts.iter().any(|act| match act {
            Act::Chdir(_) | Act::Unread(_) => true,
            Act::Code(language, text) => changes_directory(budget, *language, text, depth + 1),
            _ => false,
        })
}

/// The most places code is judged from: past it, from none known.
const MAX_PLACES: usize = 12;

/// Returns where the code may be when it runs an act.
///
/// Each place is the `cd`s that lead there from where the code starts. When
/// the code never changes directory, it is just the start: one place, no
/// `cd`s. Else the places are the start, each `chdir`'s target, and the
/// places the `chdir`s lead to one after another as they are written. A
/// target that is an absolute folder is where the code is. One below where
/// it was (`sub`) is another folder below the start. So those places hold
/// wherever the code can be.
///
/// The code may be anywhere in these cases:
///
/// - the targets mix the two;
/// - one target goes up (`..`) or is dynamic;
/// - a nested piece of code holds a `chdir` (read, not searched for, at any
///   depth) or cannot be read.
///
/// Then a relative path is dynamic. The count is known before any place is
/// built, so many `chdir`s cost no more than their number.
fn places(budget: &Budget, acts: &[Act], depth: usize) -> Vec<Vec<Arg>> {
    let mut targets = Vec::new();
    let mut nested = NestedChdir::Never;
    for act in acts {
        match act {
            Act::Chdir(target) => targets.push(arg(target.clone())),
            Act::Code(language, text) if changes_directory(budget, *language, text, depth + 1) => {
                nested = NestedChdir::Maybe;
            }
            _ => {}
        }
    }
    placed(&targets, nested)
}

/// Whether nested code may change the directory the code is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NestedChdir {
    /// No nested piece of code changes directory.
    Never,
    /// A nested piece of code holds a `chdir`, or cannot be read.
    Maybe,
}

/// Returns the places of [`places`], for the code's `chdir` targets.
///
/// They also depend on whether `nested` code may change directory.
fn placed(targets: &[Arg], nested: NestedChdir) -> Vec<Vec<Arg>> {
    if targets.is_empty() && nested == NestedChdir::Never {
        return vec![Vec::new()];
    }
    let (mut absolute, mut below) = (false, false);
    let mut unknown = nested == NestedChdir::Maybe;
    for target in targets {
        match target.known() {
            Some(dir) if dir.starts_with(['/', '~']) => absolute = true,
            Some(dir) if !dir.split('/').any(|part| part == "..") => below = true,
            _ => unknown = true,
        }
    }
    // The start, each target, and each run of targets from the first, which
    // is one fewer than the targets. They are counted before any is built,
    // as each run holds the targets before it. So many `chdir`s cost no more
    // than their number, and not the square of it. With no target the code
    // is `unknown` here, from nested code that may change directory.
    let count = 2 * targets.len();
    if unknown || (absolute && below) || count > MAX_PLACES {
        return vec![Vec::new(), vec![Arg::Unknown("a directory".to_string())]];
    }
    let mut places = vec![Vec::new()];
    for (at, target) in targets.iter().enumerate() {
        places.push(vec![target.clone()]);
        built(1);
        if at > 0 {
            places.push(targets[..=at].to_vec());
            built(at + 1);
        }
    }
    places
}

thread_local! {
    /// The targets the places [`placed`] built hold, in all, for its test.
    #[cfg(test)]
    static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Notes that a place of `targets` targets was built.
///
/// The note serves the test of [`placed`] only, and nothing outside it.
fn built(targets: usize) {
    #[cfg(test)]
    BUILT.with(|built| built.set(built.get() + targets));
    #[cfg(not(test))]
    let _ = targets;
}

/// Adds what one act does to the split.
///
/// The act is added as the shell command that does the same.
///
/// The `start` says whether the code is in a dynamic directory. A path that
/// counts from there is dynamic too. So is a program or script run from there.
/// So each is `unknown`. A delete or a write is judged as the shell judges one
/// from such a place. A path of its own that is absolute or in the home
/// directory is judged as it is anywhere.
fn perform(split: &mut Split, act: Act, depth: usize, start: CodeStart) {
    match act {
        Act::Remove(path) => run(split, "rm", vec![flag("-rf"), flag("--"), arg(path)], depth),
        Act::Write(path) => split.write(Shell::Posix, arg(path)),
        Act::Read(path) => read_file(split, arg(path), depth, start),
        Act::ReadTree(path) => read_tree(split, arg(path), depth, start),
        Act::Opaque(path) => opened(
            split,
            "cat",
            vec![flag("--")],
            arg(path),
            Some(HANDED),
            depth,
        ),
        Act::Move { from, to } => run(split, "mv", vec![flag("--"), arg(from), arg(to)], depth),
        Act::Link { target, link } => {
            run(
                split,
                "ln",
                vec![flag("-s"), flag("--"), arg(target), arg(link)],
                depth,
            );
        }
        Act::Chmod { path, mode } => {
            run(
                split,
                "chmod",
                vec![flag("--"), arg(mode), arg(path)],
                depth,
            );
        }
        Act::Chown(path) => run(
            split,
            "chown",
            vec![flag("--"), Arg::Known("user".to_string()), arg(path)],
            depth,
        ),
        Act::Chdir(path) => run(split, "cd", vec![flag("--"), arg(path)], depth),
        Act::In(dir, acts) => in_directory(split, arg(dir), acts, depth, start),
        Act::Script(script) => run_script(split, arg(script), depth, start),
        Act::Program(words) => run_program(split, words, depth, start),
        Act::Code(language, text) => apply(split, language, &text, depth + 1, start),
        Act::Unread(code) => split.problem(Rule::Unknown, UNREAD, Some(&code)),
        Act::Downloaded(code) => {
            split.problem(Rule::RunDownloaded, Message::downloaded_code(), Some(&code));
            split.problem(Rule::Unknown, UNREAD, Some(&code));
        }
        Act::Loads(code) => split.problem(Rule::Unknown, LOADS_OUTSIDE, Some(&code)),
        Act::Environment => {}
        Act::Started(acts) => {
            split.problem(Rule::Unknown, ENVIRONED, None);
            for act in acts {
                perform(split, act, depth, start);
            }
        }
    }
}

/// Adds the read of the file `path` as `cat` does it.
fn read_file(split: &mut Split, path: Arg, depth: usize, start: CodeStart) {
    let doubt = read_doubt(&path, start);
    if let Some(literal) = literal_tilde(&path) {
        opened(split, "cat", vec![flag("--")], literal, None, depth);
    }
    opened(split, "cat", vec![flag("--")], path, doubt, depth);
}

/// Adds the read of every file under `path` as `grep -r` does it.
fn read_tree(split: &mut Split, path: Arg, depth: usize, start: CodeStart) {
    let doubt = read_doubt(&path, start);
    let args = vec![flag("-r"), flag("--"), Arg::Known("x".to_string())];
    if let Some(literal) = literal_tilde(&path) {
        opened(split, "grep", args.clone(), literal, None, depth);
    }
    opened(split, "grep", args, path, doubt, depth);
}

/// Adds the acts that run in the directory `dir`.
///
/// They are added as a `cd` to it and back.
fn in_directory(split: &mut Split, dir: Arg, acts: Vec<Act>, depth: usize, start: CodeStart) {
    let outer = split.dir_snapshot();
    let start = after(start, std::slice::from_ref(&dir));
    run(split, "cd", vec![flag("--"), dir], depth);
    for act in acts {
        perform(split, act, depth, start);
    }
    split.restore_dir(outer);
}

/// Adds the run of `script` by a shell, as `sh -c` does it.
fn run_script(split: &mut Split, script: Arg, depth: usize, start: CodeStart) {
    if start == CodeStart::Unplaced {
        split.problem(Rule::Unknown, UNPLACED_RUN, Some(script.text()));
    }
    run(split, "sh", vec![flag("-c"), script], depth);
}

/// Adds the start of a program with its arguments, `words`.
fn run_program(split: &mut Split, words: Vec<reader::Arg>, depth: usize, start: CodeStart) {
    let mut words: Vec<Arg> = words.into_iter().map(arg).collect();
    if words.is_empty() {
        return;
    }
    if start == CodeStart::Unplaced {
        let shown = words.iter().map(Arg::text).collect::<Vec<_>>().join(" ");
        split.problem(Rule::Unknown, UNPLACED_RUN, Some(&shown));
    }
    let program = words.remove(0);
    // A dynamic word, or one known in part, is a word the guard cannot judge.
    // The line is `unknown`, unless the unit finds a key in the part that is
    // known.
    let finding = words
        .iter()
        .find(|word| word.known().is_none())
        .map(|word| Finding {
            rule: Rule::Unknown,
            reason: UNKNOWN_WORD.to_string(),
            target: Some(word.text().to_string()),
            instead: None,
        });
    let name = program.known().map(str::to_string);
    let before = split.next_unit();
    launch::add(split, Unit::new(Shell::Posix, program, words, None), depth);
    if let Some(finding) = finding {
        let unit = split.units().get(before..).and_then(|added| {
            added
                .iter()
                .position(|unit| unit.key().is_some() && unit.key() == name)
        });
        match unit {
            Some(at) => {
                split.note_loose_read(before + at, finding);
            }
            None => split.add_finding(finding),
        }
    }
}

/// Whether the code is still in an unknown directory after the `cd`s of
/// `dirs`.
///
/// The start was in one ([`CodeStart::Unplaced`]) or was not.
///
/// - An absolute folder places it.
/// - One below where it was, or above it (`..`), keeps it where it was.
/// - A dynamic one leaves it unplaced.
fn after(start: CodeStart, dirs: &[Arg]) -> CodeStart {
    dirs.iter().fold(start, |state, dir| match dir.known() {
        Some(text) if text.starts_with(['/', '~']) => CodeStart::Placed,
        Some(_) => state,
        None => CodeStart::Unplaced,
    })
}

/// Returns the working-folder file that a `~` path the code reads also names.
///
/// Python and JavaScript do not expand a `~`, so `open('~/x')` opens `./~/x`.
/// The path is read as the home directory's too (`os.path.expanduser` gives the
/// same text), so each is judged.
fn literal_tilde(path: &Arg) -> Option<Arg> {
    let text = path.known().filter(|text| text.starts_with('~'))?;
    Some(Arg::Known(format!("./{text}")))
}

/// Returns why a read of `path` is `unknown`, if it is.
///
/// The path may be dynamic, or known in part. Or it counts from a dynamic
/// folder ([`CodeStart::Unplaced`]). A path of the home directory, or an
/// absolute one, is the same wherever the code is. So is a key it names, which
/// the unit finds and says as `read_secret`.
fn read_doubt(path: &Arg, start: CodeStart) -> Option<&'static str> {
    match path.known() {
        None => Some(PARTIAL),
        Some(text) if start == CodeStart::Unplaced && !text.starts_with(['/', '~']) => {
            Some(UNPLACED_READ)
        }
        Some(_) => None,
    }
}

fn flag(text: &str) -> Arg {
    Arg::Known(text.to_string())
}

/// Adds the unit `program args… path`, which opens the file the code names.
///
/// Only a path the code gives whole is a path the guard knows. A dynamic one,
/// or one known in part, is a read of a file the guard cannot name. Then the
/// line is `unknown` for the `doubt` it carries. The exception is when the part
/// of the path it does know already lies in a place that holds a key. The unit
/// finds that and says so (`read_secret`). Deletes and writes fail closed the
/// same way.
fn opened(
    split: &mut Split,
    program: &str,
    mut args: Vec<Arg>,
    path: Arg,
    doubt: Option<&str>,
    depth: usize,
) {
    let shown = path.text().to_string();
    args.push(path);
    let before = split.next_unit();
    run(split, program, args, depth);
    let Some(reason) = doubt else {
        return;
    };
    let finding = Finding {
        rule: Rule::Unknown,
        reason: reason.to_string(),
        target: Some(shown),
        instead: None,
    };
    let unit = split.units().get(before..).and_then(|added| {
        added
            .iter()
            .position(|unit| unit.key().as_deref() == Some(program))
    });
    match unit {
        Some(at) => {
            split.note_loose_read(before + at, finding);
        }
        // The program was not added as itself: nothing says what the file is.
        None => split.add_finding(finding),
    }
}

/// Adds the unit `program args…`, as if the line had run it.
fn run(split: &mut Split, program: &str, args: Vec<Arg>, depth: usize) {
    launch::add(
        split,
        Unit::new(Shell::Posix, flag(program), args, None),
        depth,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the targets the places of `count` `chdir`s to `target` hold, built.
    fn built_for(count: usize, target: &str) -> (usize, usize) {
        BUILT.with(|built| built.set(0));
        let targets = vec![Arg::Known(target.to_string()); count];
        let places = placed(&targets, NestedChdir::Never);
        (places.len(), BUILT.with(std::cell::Cell::get))
    }

    /// Checks that the places of many `chdir`s are counted before they are built.
    ///
    /// Each run of targets holds those before it. So building them all would
    /// take the square of the `chdir`s in memory. Six are twelve places,
    /// the most there may be. They hold 1 + 3 + 4 + 5 + 6 + 7 = 26 targets in
    /// all. A seventh is more, so none is built, whatever the count.
    #[test]
    fn many_chdirs_build_no_place_past_the_limit() {
        assert_eq!(built_for(1, "/a"), (2, 1));
        assert_eq!(built_for(3, "a"), (6, 1 + 3 + 4));
        assert_eq!(built_for(6, "/a"), (MAX_PLACES, 26));
        for count in [7, 8, 100, 5_000] {
            assert_eq!(built_for(count, "/a"), (2, 0), "{count} chdirs");
        }
        // Dynamic targets, or targets that mix absolute folders and folders
        // below, are the same two places, none built.
        assert_eq!(built_for(5, ".."), (2, 0));
        BUILT.with(|built| built.set(0));
        let mixed = [Arg::Known("/a".to_string()), Arg::Known("b".to_string())];
        assert_eq!(placed(&mixed, NestedChdir::Never).len(), 2);
        assert_eq!(BUILT.with(std::cell::Cell::get), 0);
    }

    /// Checks that the reader holds code to the shell's limits, and shows code the same.
    ///
    /// It holds code to the limits the shell holds a line to, and its length
    /// to the same one. It shows the start of code the way the shell does.
    /// There are two copies, one in each crate, because the shell shows it
    /// with or without the reader.
    #[test]
    fn the_reader_and_the_shell_agree_on_the_limits_and_on_the_start_of_code() {
        assert_eq!(reader::MAX_DEPTH, unit::MAX_DEPTH);
        assert_eq!(reader::MAX_TREE_DEPTH, unit::MAX_TREE_DEPTH);
        const { assert!(reader::MAX_LEN <= unit::MAX_LEN) };
        for code in [
            "if (",
            "  if ( second line\nthird",
            &format!("if ( {}", "x".repeat(200)),
            &format!("if ( {}\nmore", "é".repeat(80)),
            "if (\u{3000}",
        ] {
            let acts = reader::read(Language::JavaScript, code).acts;
            let [Act::Unread(shown)] = acts.as_slice() else {
                panic!("{code:?}: {acts:?}");
            };
            assert_eq!(*shown, shorten(code), "{code:?}");
        }
    }
}
