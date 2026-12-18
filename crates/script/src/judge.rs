//! Judges what the reader found in the code.
//!
//! Each act is judged against core's path model, with the shell guard's rule
//! names and reasons for the same act. The reader says what the code does;
//! nothing here knows a language.

use milo_guards_core::reasons::{
    A_DISK_AND_ITS_KEYS, CHANGES_OWNER, CHANGES_PERMISSIONS, DELETE_INSIDE, DOWNLOAD_FIRST,
    ENVIRONED, EVERYONE_CHANGES, HANDED, LOADS_OUTSIDE, LOST, MOVED_OFF, PARTIAL, RUNS_DOWNLOADED,
    TAKES_TOO_LONG, TOO_DEEP, TOO_LONG, UNKNOWN_WORD, UNPLACED_READ, UNPLACED_RUN, UNREAD,
    UNREAD_FULLY, UNSEEN_PROGRAM, UNSEEN_SCRIPT, WRITES_OVER_DISK,
};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashSet;

use milo_guards_code::{self as reader, Act, Arg, Language, Understanding};
use milo_guards_core::spelling::glob;
use milo_guards_core::{Flavour, Paths, Place, Resolver, Sensitivity, Spelling, TopKind};

use crate::{Finding, Rule, MAX_LEN};

mod acts;
mod command;
mod directories;
mod secrets;

use self::acts::after;

#[cfg(test)]
use self::command::{cmd_word, posix_word, WordAt};
#[cfg(test)]
use self::directories::without_streams;

/// How deep code may run code (`exec("…")` inside `exec("…")`).
pub(crate) const MAX_DEPTH: usize = reader::MAX_DEPTH;

/// The most bytes of code read for one piece of code, nested code included.
///
/// Nested code read again counts again. The bound is a few times the longest
/// code, which plain code never nears. Code a name holds may be run many times
/// over, and each run is read. So this bounds the work whatever the code does.
pub(crate) const MAX_NESTED_READ: usize = 4 * MAX_LEN;

/// The most places code is judged from: past it, from none known.
pub(crate) const MAX_PLACES: usize = 12;

/// The most folders kept that a failed move may have left the code in.
///
/// The shell guard keeps them for a `cd` the same way. Past it, the code may be
/// anywhere: one dynamic folder.
pub(crate) const MAX_ELSEWHERE: usize = 8;

/// The longest path a directory and a name are joined into.
///
/// It is what the longest systems' own path limit allows. A longer path is
/// dynamic, never a known one.
pub(crate) const MAX_JOINED: usize = 4096;

/// The most bytes of paths joined to judge one act.
///
/// The count covers every place and every folder the act is judged from.
///
/// Past it, the act is judged from a dynamic directory. So the work for an act
/// is bounded however long the directories are.
pub(crate) const MAX_ACT_BYTES: usize = 4 * MAX_JOINED;

/// The characters cmd reads as its own in a line it runs.
///
/// They are an operator, a group, an escape, a variable and a quote.
const CMD_SPECIAL: [char; 10] = ['&', '|', '<', '>', '(', ')', '^', '%', '!', '"'];

/// Why a read of a file on another machine's share is `unknown`.
const SHARE_READ: &str = "opens a file on a network share";

/// Why a program the guard cannot write as a command line is `unknown`.
///
/// The line would be for the machine's shell.
const UNWRITTEN: &str = "starts a program the guard cannot write as a command line";

/// Why a program the code may give input to is `unknown`.
const GIVEN_INPUT: &str = "gives a program input the guard does not show";

/// How a dynamic word is written in a POSIX command line.
///
/// The line is the target of a [`Rule::RunProgram`] finding.
const UNKNOWN_POSIX: &str = "\"$UNKNOWN\"";

/// The name of what a move or a link of a folder's contents (`.`) lands.
///
/// The contents are read with the folder.
const CONTENTS: &str = "\u{0}contents";

/// The words a POSIX shell reads as its own in a command's place.
///
/// A program's name must not be written as one of them.
const POSIX_RESERVED: [&str; 22] = [
    "!", "{", "}", "[[", "]]", "case", "coproc", "do", "done", "elif", "else", "esac", "fi", "for",
    "function", "if", "in", "select", "then", "time", "until", "while",
];

/// What judging a piece of code came to.
///
/// It holds the findings, and the counts the guard's own tests hold the work
/// to.
#[derive(Debug, Default)]
#[cfg_attr(
    not(feature = "__testing"),
    allow(dead_code, reason = "only the guard's own tests read the counts")
)]
pub(crate) struct Outcome {
    /// Every finding, in the order the code makes them, each once.
    pub(crate) findings: Vec<Finding>,
    /// How many times an act was judged.
    ///
    /// An act is judged from each place, and from each folder a move that may
    /// have failed left the code in.
    pub(crate) judged: usize,
    /// How many moves the places the code is judged from were built of.
    ///
    /// The count is what the list of places costs, in all.
    pub(crate) place_moves: usize,
    /// How many bytes of paths were joined, in all.
    pub(crate) joined_bytes: usize,
    /// What the readings of the code did, within the one budget they share.
    #[cfg(feature = "__testing")]
    pub(crate) reader: Option<milo_guards_code::testing::Work>,
}

/// Judges `code`.
#[cfg(feature = "__testing")]
pub(crate) fn judge(language: Language, code: &str, paths: &Paths) -> Outcome {
    judge_within(language, code, paths, reader::Budget::new(code.len())).0
}

/// Judges `code` within `budget`, and give the budget back.
///
/// The code may be judged again on other paths (the paths as spelled). That
/// reading starts from what the budget kept, and draws from the same work.
pub(crate) fn judge_within(
    language: Language,
    code: &str,
    paths: &Paths,
    budget: reader::Budget,
) -> (Outcome, reader::Budget) {
    if code.len() > MAX_LEN {
        let outcome = Outcome {
            findings: vec![finding(Rule::Unreadable, TOO_LONG, None)],
            ..Outcome::default()
        };
        return (outcome, budget);
    }
    // Without the `ruby` or `perl` feature the reader reads no Ruby or Perl:
    // the code is not read, which is no code that does not parse.
    if (language == Language::Ruby && !cfg!(feature = "ruby"))
        || (language == Language::Perl && !cfg!(feature = "perl"))
    {
        let outcome = Outcome {
            findings: vec![finding(Rule::Unknown, UNREAD, shown(code))],
            ..Outcome::default()
        };
        return (outcome, budget);
    }
    let mut judge = Judge::within(paths, budget);
    let parses = judge.budget.parses(language, code);
    // Code the reader stops on, past the work its grammar may do for it, is
    // not code that does not parse. It is not read at all. So nothing is
    // found in it, and it is not read again.
    let stopped = !parses && judge.budget.is_spent();
    if stopped {
        let why = reader::refusal(language, code).unwrap_or(TAKES_TOO_LONG);
        judge.add(Rule::Unreadable, why, shown(code));
    } else if !parses {
        judge.add(Rule::Unreadable, "does not parse", shown(code));
    }
    // Python honours a coding declaration when it reads code from a file or
    // its input, which may decode it to other text than the reader sees.
    if language == Language::Python && reader::declares_other_encoding(code) {
        judge.add(Rule::Unknown, UNREAD, shown(code));
    }
    if !stopped {
        let syntax = if parses {
            Syntax::Parses
        } else {
            Syntax::Broken
        };
        judge.apply(language, code, 0, Cwd::Known, syntax);
        // Code the guard did not read whole is `unknown`, unless a finding
        // of its own already asks (a delete, a key, something it does not
        // read). A program is not such a finding: what the program does is
        // the shell guard's to say, and code that starts one is never read
        // whole.
        let asks = judge.findings.iter().any(|f| f.rule != Rule::RunProgram);
        if !asks && !judge.read_whole(language, code) {
            judge.add(Rule::Unknown, UNREAD_FULLY, shown(code));
        }
        // Code the reader stopped on further in (the code it runs, read
        // again at each depth) is not read in full either.
        if judge.budget.is_spent() && !judge.findings.iter().any(|f| f.rule == Rule::Unreadable) {
            judge.add(Rule::Unreadable, TAKES_TOO_LONG, shown(code));
        }
    }
    let mut seen = HashSet::new();
    let findings = std::mem::take(&mut judge.findings)
        .into_iter()
        .filter(|found| seen.insert(found.clone()))
        .collect();
    let outcome = Outcome {
        findings,
        judged: judge.judged,
        place_moves: judge.place_moves,
        joined_bytes: judge.joined_bytes.get(),
        #[cfg(feature = "__testing")]
        reader: Some(milo_guards_code::testing::spent(&judge.budget)),
    };
    (outcome, judge.budget)
}

/// Whether the folder the code is in is known.
///
/// It is dynamic after a move to a folder known only at run time. A relative
/// path counted from a dynamic folder is dynamic too. So is a program or a
/// command run from there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cwd {
    /// The folder is known: where the code started, or a folder it moved to.
    Known,
    /// The folder is known only at run time.
    Dynamic,
}

/// Whether the code being read parses.
///
/// The reader reports code that does not parse as its first act. That act is
/// already a finding, so it is not judged again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Syntax {
    /// The code parses.
    Parses,
    /// The code does not parse.
    Broken,
}

/// Whether a wildcard in the code's paths matches a leading dot.
///
/// This is the `hidden` flag core's resolver takes. The code's wildcards
/// follow the POSIX rule, as a shell without `dotglob` does: they do not.
const WILDCARD_MATCHES_DOT: bool = false;

/// How a command line starts when the code runs it from where it is.
enum Moved {
    /// From where the code started: as it is.
    Here,
    /// From another directory: with this move in front.
    By(String),
    /// From a directory the machine's shell cannot be told to move to.
    Unwritten,
}

/// A directory the code is in.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Dir {
    /// Where it starts: the working directory of the `Paths`.
    Start,
    /// A directory the code moved to, as the code spells it.
    ///
    /// It is absolute, in the home directory, or from where the code started.
    At(String),
    /// A dynamic directory.
    Unknown,
}

/// Where the code is: its directory, and where failed moves may have left it.
///
/// A `chdir` raises an error, which the code may catch and go on. The
/// directories are kept as the shell guard keeps them for a `cd`: at most
/// [`MAX_ELSEWHERE`]. Past that the code is `adrift`, in a dynamic folder.
#[derive(Debug, Clone)]
struct Here {
    dir: Dir,
    stayed: Vec<Dir>,
    adrift: bool,
}

struct Judge {
    /// The work the reader may do for the code.
    ///
    /// Every reading of it, and of the code inside it, draws from the one
    /// budget. So nesting does not multiply the work.
    budget: reader::Budget,
    resolver: Resolver,
    flavour: Flavour,
    here: Here,
    findings: Vec<Finding>,
    /// The bytes of nested code read so far (see [`MAX_NESTED_READ`]).
    nested: usize,
    /// What the write of the act being judged found where the code is.
    ///
    /// It holds what the write found from each place the code is judged from.
    ///
    /// A write is a redirect to the shell guard. What a redirect finds from
    /// one place the code may be in is what it finds from a folder a move
    /// that may have failed left it in.
    written: Vec<Finding>,
    /// The bytes of paths joined for the act being judged (see
    /// [`MAX_ACT_BYTES`]), and in all.
    act_bytes: Cell<usize>,
    joined_bytes: Cell<usize>,
    /// Whether the code hands a shell a list of words, on a Windows machine.
    ///
    /// Windows joins such a list into the line (see `gives_shell_a_list`).
    listed_shell: bool,
    judged: usize,
    place_moves: usize,
}

fn finding(rule: Rule, reason: impl Into<String>, target: Option<String>) -> Finding {
    Finding {
        rule,
        reason: reason.into(),
        target,
        instead: None,
    }
}

/// Returns a piece of code short enough to show in a prompt.
///
/// The piece is its first line, cut.
///
/// The answer is `None` for code with nothing on its first line.
fn shown(code: &str) -> Option<String> {
    let line = code.lines().next().unwrap_or_default().trim();
    let mut short: String = line.chars().take(60).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    (!short.is_empty()).then_some(short)
}

impl Judge {
    #[cfg(test)]
    fn new(paths: &Paths, len: usize) -> Self {
        Self::within(paths, reader::Budget::new(len))
    }

    fn within(paths: &Paths, budget: reader::Budget) -> Self {
        let resolver = Resolver::new(paths);
        let flavour = resolver.flavour();
        Self {
            budget,
            resolver,
            flavour,
            here: Here {
                dir: Dir::Start,
                stayed: Vec::new(),
                adrift: false,
            },
            findings: Vec::new(),
            nested: 0,
            written: Vec::new(),
            act_bytes: Cell::new(0),
            joined_bytes: Cell::new(0),
            listed_shell: false,
            judged: 0,
            place_moves: 0,
        }
    }

    fn add(&mut self, rule: Rule, reason: impl Into<String>, target: Option<String>) {
        self.findings.push(finding(rule, reason, target));
    }

    fn add_about(&mut self, rule: Rule, reason: impl Into<String>, arg: &Arg) {
        self.add(rule, reason, Some(arg.text().to_string()));
    }

    /// Whether `code` is read whole.
    ///
    /// It must be understood. Python looks first in the folder it runs in for
    /// what it imports. So Python code must also run from the workspace's own
    /// folder.
    fn read_whole(&self, language: Language, code: &str) -> bool {
        match self.budget.understand(language, code) {
            Understanding::NotUnderstood => false,
            Understanding::Understood { imports: false } => true,
            Understanding::Understood { imports: true } => matches!(
                self.resolver.place(Spelling::Plain("."), self.flavour),
                Place::Inside | Place::Workspace { exact: true }
            ),
        }
    }

    /// Reads `code` in `language`, run `depth` levels deep, and judge what it
    /// does.
    ///
    /// The value `cwd` says whether the folder the code starts in is known.
    /// The value `syntax` says whether the code parses.
    fn apply(&mut self, language: Language, code: &str, depth: usize, cwd: Cwd, syntax: Syntax) {
        if depth > MAX_DEPTH {
            self.add(
                Rule::Unreadable,
                "runs code inside code too deeply to read",
                None,
            );
            return;
        }
        if code.len() > MAX_LEN {
            self.add(Rule::Unreadable, TOO_LONG, None);
            return;
        }
        if depth > 0 {
            self.nested += code.len() + 1;
            if self.nested > MAX_NESTED_READ {
                self.add(
                    Rule::Unreadable,
                    "runs too much code inside code to read",
                    None,
                );
                return;
            }
        }
        let reading = self.budget.read(language, code);
        if reading.deep {
            self.add(Rule::Unreadable, TOO_DEEP, None);
        }
        let mut acts = reading.acts;
        if syntax == Syntax::Broken && matches!(acts.first(), Some(Act::Unread(_))) {
            acts.remove(0);
        }
        // Whether this code, at any depth, may hand a shell a list of words.
        // Windows joins those into the line. Then none of its programs is one
        // the guard can write as a line there.
        let listed = self.listed_shell;
        self.listed_shell |= self.windows() && self.budget.gives_shell_a_list(language, code);
        let before = self.findings.len();
        // A `chdir` in the code moves its own process; what runs the code
        // stays where it was.
        let outer = self.here.clone();
        let written = std::mem::take(&mut self.written);
        let places = self.places(&acts, depth);
        if places.len() == 1 {
            for act in acts {
                self.written.clear();
                self.act_bytes.set(0);
                self.perform(act, depth, cwd);
            }
        } else {
            // The code can be in any of these places when it makes an act:
            // - a function is defined before the `chdir` and called after it;
            // - a loop's second pass follows the first pass's `chdir`;
            // - an action registered for later runs when the code ends.
            // So each act is judged from each place, and from nowhere known
            // where that cannot be told.
            for act in acts {
                if matches!(act, Act::Chdir(_)) {
                    continue;
                }
                self.written.clear();
                self.act_bytes.set(0);
                for place in &places {
                    for dir in place {
                        self.cd(dir);
                    }
                    let cwd = after(cwd, place);
                    self.perform(act.clone(), depth, cwd);
                    self.here = outer.clone();
                }
            }
        }
        self.here = outer;
        self.written = written;
        self.listed_shell = listed;
        // A program this code starts may be given input the code writes
        // (`input=`, `stdin`), which no target shows.
        let programs = self.findings[before..]
            .iter()
            .any(|found| found.rule == Rule::RunProgram);
        if programs && self.budget.gives_input(language, code) {
            self.add(Rule::Unknown, GIVEN_INPUT, None);
        }
    }

    /// Whether nested code, run `depth` levels deep, may change the directory.
    ///
    /// It may when it holds a `chdir`, at any depth. Code the reader cannot
    /// follow may too, and so may code that is too long, too deep or too much
    /// to read.
    fn changes_directory(&mut self, language: Language, code: &str, depth: usize) -> bool {
        self.nested += code.len() + 1;
        if depth > MAX_DEPTH || code.len() > MAX_LEN || self.nested > MAX_NESTED_READ {
            return true;
        }
        let reading = self.budget.read(language, code);
        reading.deep
            || reading.acts.iter().any(|act| match act {
                Act::Chdir(_) | Act::Unread(_) => true,
                Act::Code(language, text) => self.changes_directory(*language, text, depth + 1),
                _ => false,
            })
    }

    /// Returns where the code may be when it makes an act.
    ///
    /// Each place is the moves that lead there from where it starts. It is
    /// just the start (one place, no moves) when the code never changes
    /// directory. Else it is the start, each `chdir`'s target, and the places
    /// the `chdir`s lead to one after another as they are written. A target
    /// that is an absolute folder is where the code is. One below where it
    /// was (`sub`) is another folder below the start. So those places hold
    /// wherever the code can be.
    ///
    /// The code may be anywhere, and a relative path is dynamic, when any of
    /// these holds:
    ///
    /// - the targets mix the two;
    /// - one goes up (`..`) or is dynamic;
    /// - nested code holds a `chdir` or cannot be read;
    /// - there are more places than [`MAX_PLACES`].
    ///
    /// The count is known before any place is built, so many `chdir`s cost no
    /// more than their number.
    fn places(&mut self, acts: &[Act], depth: usize) -> Vec<Vec<Arg>> {
        let mut targets = Vec::new();
        let mut hidden = false;
        for act in acts {
            match act {
                Act::Chdir(target) => targets.push(target),
                Act::Code(language, text) => {
                    hidden |= self.changes_directory(*language, text, depth + 1);
                }
                _ => {}
            }
        }
        if targets.is_empty() && !hidden {
            return vec![Vec::new()];
        }
        let (mut absolute, mut below, mut unknown) = (false, false, hidden);
        for target in &targets {
            match target.known() {
                Some(dir) if dir.starts_with(['/', '~']) => absolute = true,
                Some(dir) if !dir.split('/').any(|part| part == "..") => below = true,
                _ => unknown = true,
            }
        }
        // The start, each target, and each run of targets from the first.
        let count = 1 + 2 * targets.len() - 1;
        if unknown || (absolute && below) || count > MAX_PLACES {
            self.place_moves += 1;
            return vec![Vec::new(), vec![Arg::Unknown("a directory".to_string())]];
        }
        let mut places = vec![Vec::new()];
        for (at, target) in targets.iter().enumerate() {
            places.push(vec![(*target).clone()]);
            self.place_moves += 1;
            if at > 0 {
                places.push(
                    targets[..=at]
                        .iter()
                        .map(|target| (*target).clone())
                        .collect(),
                );
                self.place_moves += at + 1;
            }
        }
        places
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posix() -> Paths {
        Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"])
    }

    #[test]
    fn a_word_is_quoted_where_a_posix_shell_would_split_expand_or_keep_it() {
        for (text, at, spelled) in [
            ("git", WordAt::Program, "git"),
            ("--force", WordAt::Argument, "--force"),
            ("~/x", WordAt::Argument, "~/x"),
            ("*.log", WordAt::Argument, "*.log"),
            ("a b", WordAt::Argument, "'a b'"),
            ("it's", WordAt::Argument, "'it'\\''s'"),
            ("$HOME", WordAt::Argument, "'$HOME'"),
            ("#x", WordAt::Argument, "'#x'"),
            ("", WordAt::Argument, "''"),
            ("a;b", WordAt::Argument, "'a;b'"),
            ("{", WordAt::Program, "'{'"),
            ("}", WordAt::Argument, "'}'"),
            ("if", WordAt::Program, "'if'"),
            ("!", WordAt::Program, "'!'"),
            ("A=1", WordAt::Program, "'A=1'"),
            ("A=1", WordAt::Argument, "A=1"),
        ] {
            assert_eq!(posix_word(text, at), spelled, "{text:?}");
        }
    }

    #[test]
    fn a_word_is_quoted_for_cmd_or_cannot_be_written() {
        for (text, at, spelled) in [
            ("rm", WordAt::Program, Some("rm")),
            (r"C:\Users\me", WordAt::Argument, Some(r"C:\Users\me")),
            ("a b", WordAt::Argument, Some("\"a b\"")),
            ("a&b", WordAt::Argument, Some("\"a&b\"")),
            ("a,b", WordAt::Argument, Some("\"a,b\"")),
            ("if", WordAt::Program, Some("\"if\"")),
            ("if", WordAt::Argument, Some("if")),
            ("@x", WordAt::Program, Some("\"@x\"")),
            ("", WordAt::Argument, Some("\"\"")),
            ("%PATH%", WordAt::Argument, None),
            ("a\"b", WordAt::Argument, None),
            ("a b\\", WordAt::Argument, None),
            ("a\nb", WordAt::Argument, None),
        ] {
            assert_eq!(cmd_word(text, at).as_deref(), spelled, "{text:?}");
        }
    }

    #[test]
    fn a_windows_name_is_read_without_its_streams() {
        assert_eq!(
            without_streams(r"C:\Users\me\.ssh\id_rsa::$DATA").as_deref(),
            Some(r"C:\Users\me\.ssh\id_rsa")
        );
        assert_eq!(
            without_streams(r"C:\Users\me\.ssh \id_rsa").as_deref(),
            Some(r"C:\Users\me\.ssh\id_rsa")
        );
        assert_eq!(without_streams(r"C:\Users\me\x"), None);
    }

    #[test]
    fn code_is_shown_by_its_first_line_cut() {
        assert_eq!(shown("print(1)\nprint(2)").as_deref(), Some("print(1)"));
        assert_eq!(shown(""), None);
        assert_eq!(shown("\nx"), None);
        let long = "x".repeat(100);
        assert_eq!(shown(&long).map(|s| s.chars().count()), Some(61));
    }

    #[test]
    fn the_guard_holds_code_to_the_readers_limits() {
        assert_eq!(MAX_LEN, reader::MAX_LEN);
        assert_eq!(MAX_DEPTH, reader::MAX_DEPTH);
    }

    #[test]
    fn code_run_past_the_depth_is_unreadable() {
        let mut judge = Judge::new(&posix(), MAX_LEN);
        judge.apply(
            Language::Python,
            "import shutil; shutil.rmtree('/home/me')",
            MAX_DEPTH + 1,
            Cwd::Known,
            Syntax::Parses,
        );
        assert_eq!(judge.findings.len(), 1, "{:?}", judge.findings);
        assert_eq!(judge.findings[0].rule, Rule::Unreadable);
        assert_eq!(
            judge.findings[0].reason,
            "runs code inside code too deeply to read"
        );
        // At the depth it is read.
        let mut judge = Judge::new(&posix(), MAX_LEN);
        judge.apply(
            Language::Python,
            "import shutil; shutil.rmtree('/home/me')",
            MAX_DEPTH,
            Cwd::Known,
            Syntax::Parses,
        );
        assert_eq!(judge.findings[0].rule, Rule::Delete);
    }

    #[test]
    fn nested_code_past_the_budget_is_unreadable() {
        let code = "import shutil; shutil.rmtree('/home/me')";
        let mut judge = Judge::new(&posix(), MAX_LEN);
        judge.nested = MAX_NESTED_READ - code.len();
        judge.apply(Language::Python, code, 1, Cwd::Known, Syntax::Parses);
        assert_eq!(judge.findings.len(), 1, "{:?}", judge.findings);
        assert_eq!(
            judge.findings[0].reason,
            "runs too much code inside code to read"
        );
        // Within it, it is read; the code at the top is not counted.
        let mut judge = Judge::new(&posix(), MAX_LEN);
        judge.nested = MAX_NESTED_READ - code.len() - 1;
        judge.apply(Language::Python, code, 1, Cwd::Known, Syntax::Parses);
        assert_eq!(judge.findings[0].rule, Rule::Delete);
        let mut judge = Judge::new(&posix(), MAX_LEN);
        judge.nested = MAX_NESTED_READ;
        judge.apply(Language::Python, code, 0, Cwd::Known, Syntax::Parses);
        assert_eq!(judge.findings[0].rule, Rule::Delete);
    }
}
