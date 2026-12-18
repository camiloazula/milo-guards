//! What a `find` expression can do below each folder it searches.
//!
//! The places are of four kinds. One is the repository's `.git` as a folder.
//! Another is `.git` as the file or link it is in a linked worktree or a
//! submodule. A third is an entry `.git` holds (`HEAD`, `config`, a pack). The
//! last is an ordinary entry, one no name or path pattern of the expression
//! picks out.
//!
//! The expression is read as `find` reads it: tests and actions joined by `-a`,
//! `-o`, `,`, `!` and brackets. Each test is asked of each place, and answers
//! true, false, or not known.
//!
//! An action that may run on `.git` as a folder, or on an ordinary entry, hands
//! on the whole folder searched. One that may run on `.git` as a file, or on an
//! entry inside it, hands on `.git`.
//!
//! A `-prune` sure to run on `.git` as a folder keeps the search out of it. It
//! does not when the search goes depth first: `-depth`, `-d`, or `-delete`,
//! which turns it on. GNU find then refuses the line. BSD and macOS find
//! descend into the pruned folder all the same.
//!
//! An expression that cannot be read is taken to reach everything. So is one
//! that holds a word that may split into more when it runs.
//!
//! The same expression is also walked for a file known by its name alone. This
//! tells whether the search may act on a protected file of that name (see
//! [`Search::may_act_on_named`]).

use std::collections::BTreeMap;

use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;

use crate::path::WILDCARD_MATCHES_DOT;
use crate::unit::{may_split, Arg, Certainty};
use crate::Shell;
use expression_parser::FindParser;

mod expression_parser;

/// How deep brackets and negations may nest before the expression is not read.
///
/// Such an expression is taken to reach everything.
const MAX_NESTING: usize = 64;

/// The most bytes read of name patterns, and of path patterns, per expression.
///
/// Each pattern is asked of every name `.git` holds. Past this, the expression
/// is not read.
const MAX_PATTERN_BYTES: usize = 4096;

/// The most work the tests that depend on the folder searched may take.
///
/// Work is counted in the steps [`glob::path_reach_work`] counts. For each
/// distinct folder, each way the search spells its `.git` and each path
/// pattern, it is the pattern's tokens times the names it is asked of. Each
/// node of the expression adds [`NODE_WORK`], as it is walked again for
/// each folder. Past this, the expression is not read. It keeps the worst
/// line to tens of milliseconds.
const MAX_PATH_WORK: usize = 1 << 23;

/// The work of walking one node of the expression for one place.
///
/// It is counted in the steps of [`MAX_PATH_WORK`].
const NODE_WORK: usize = 8;

/// A test's answer for one place: true, false, or not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tri {
    False,
    Maybe,
    True,
}

impl Tri {
    fn not(self) -> Self {
        match self {
            Self::False => Self::True,
            Self::Maybe => Self::Maybe,
            Self::True => Self::False,
        }
    }

    /// Returns the answer of a test asked of several spellings of one place.
    fn all(answers: impl Iterator<Item = Self>) -> Self {
        let (mut any_true, mut any_false) = (false, false);
        for answer in answers {
            match answer {
                Self::True => any_true = true,
                Self::False => any_false = true,
                Self::Maybe => return Self::Maybe,
            }
        }
        match (any_true, any_false) {
            (true, false) => Self::True,
            (false, true) => Self::False,
            _ => Self::Maybe,
        }
    }
}

/// The places asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchTarget {
    /// Marks `.git` directly inside the folder searched, as a folder.
    GitFolder,
    /// The same `.git` as a file or a link, with nothing below it.
    ///
    /// A linked worktree or a submodule has it so.
    GitFile,
    /// An entry `.git` holds, at any depth below it.
    Entry,
    /// An ordinary entry: a name and a path that no name or path pattern
    /// matches.
    ///
    /// The exception is a pattern that matches every one.
    Other,
}

/// Every place, in the order of a [`Node::Fixed`]'s answers.
const PLACES: usize = 4;

impl SearchTarget {
    fn index(self) -> usize {
        match self {
            Self::GitFolder => 0,
            Self::GitFile => 1,
            Self::Entry => 2,
            Self::Other => 3,
        }
    }
}

/// What a walk of the expression asks about.
///
/// It is one of the places below the folder searched, or a file at any depth
/// below it by its name alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Subject<'a> {
    At(SearchTarget),
    /// A file with this name, its path and kind not known.
    Named(&'a str),
}

/// One part of the expression.
#[derive(Debug)]
enum Node {
    /// A test whose answer does not depend on the folder searched.
    ///
    /// It holds an answer for each place, in the order of
    /// [`SearchTarget::index`]. A file by its name gets the answer of an
    /// ordinary entry.
    Fixed([Tri; PLACES]),
    /// A `-name` test or one of its kin, which holds:
    ///
    /// - the answer for each place (as [`Node::Fixed`])
    /// - the pattern as written, and as `find`'s matching reads it
    /// - whether it compares without case (`-iname`)
    /// - whether it tests what a link points to (`-lname`)
    Name {
        answers: [Tri; PLACES],
        raw: String,
        read: String,
        fold: bool,
        link: bool,
    },
    /// Holds `-path` and its kin: the pattern, as written and as read.
    ///
    /// The pattern as `find`'s matching reads it is `None` when it is not read.
    /// It also says whether it compares without case.
    Path {
        raw: Option<String>,
        read: Option<String>,
        fold: bool,
    },
    /// An action that hands on or deletes what it is run on, and its answer.
    HandOn(Tri),
    /// Marks `-prune`.
    Prune,
    Not(usize),
    All(Vec<usize>),
    Any(Vec<usize>),
    Each(Vec<usize>),
}

/// What one walk of the expression found.
#[derive(Debug, Default)]
struct ExpressionFound {
    /// An action that hands on may run.
    hands_on: bool,
    /// A `-prune` is sure to run.
    prunes: bool,
}

/// What a search does with the places below one folder it searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FolderReach {
    /// It may act on `.git` as a folder, or on an ordinary entry.
    ///
    /// The folder is taken whole.
    Whole,
    /// It acts on files inside the folder.
    ///
    /// When `git` is set, it also acts on `.git`, as a file or on its entries.
    Inside { git: bool },
}

/// A `find` expression, read.
#[derive(Debug)]
pub(super) struct Search {
    nodes: Vec<Node>,
    root: Option<usize>,
    /// Whether every folder searched is taken whole.
    ///
    /// Every folder is taken whole when the expression could not be read, or
    /// holds no test of a name or a path.
    whole: bool,
    /// It goes depth first, so a `-prune` keeps nothing out.
    depth_first: bool,
    /// Whether it has an action that hands on.
    ///
    /// Without one, `find` prints what the whole expression is true for.
    acts: bool,
    /// Its path patterns, as `find`'s matching reads them.
    paths: Vec<String>,
}

impl Search {
    /// Reads `expression`, `find`'s arguments after the folders it searches.
    pub(super) fn read(expression: &[Arg]) -> Self {
        let mut parser = FindParser {
            args: expression,
            at: 0,
            nodes: Vec::new(),
            nesting: 0,
            depth_first: false,
            acts: false,
            filters: false,
            name_bytes: 0,
            path_bytes: 0,
            paths: Vec::new(),
        };
        let root = if expression.is_empty() {
            Ok(None)
        } else {
            parser.comma().map(Some)
        };
        // A word that may split when it runs may be any number of tests,
        // actions and operators, a `;` that ends an `-exec` among them.
        let split = expression.iter().any(|arg| may_split(arg, Shell::Posix));
        let read = root.is_ok() && parser.at == expression.len() && !split;
        Self {
            whole: !read || !parser.filters,
            root: root.ok().flatten(),
            depth_first: parser.depth_first,
            acts: parser.acts,
            paths: parser.paths,
            nodes: parser.nodes,
        }
    }

    /// Returns what the search does below each of `starts`.
    pub(super) fn reach_all(&self, starts: &[Arg]) -> Vec<FolderReach> {
        if self.whole {
            return vec![FolderReach::Whole; starts.len()];
        }
        // Without a path test, read or not, all folders answer the same.
        if !self
            .nodes
            .iter()
            .any(|node| matches!(node, Node::Path { .. }))
        {
            return vec![self.reach(None); starts.len()];
        }
        // Each distinct folder is read once, and the work of all of them is
        // counted before any is.
        let mut folders: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for start in starts.iter().filter_map(Arg::known) {
            folders.entry(start).or_insert_with(|| git_spellings(start));
        }
        let walks = self
            .nodes
            .len()
            .saturating_mul(PLACES)
            .saturating_mul(NODE_WORK);
        let mut work = walks;
        for spellings in folders.values() {
            work = work.saturating_add(walks);
            for spelling in spellings {
                for pattern in &self.paths {
                    work = work.saturating_add(glob::path_reach_work(pattern, spelling));
                }
            }
        }
        if work > MAX_PATH_WORK {
            return vec![FolderReach::Whole; starts.len()];
        }
        let reached: BTreeMap<&str, FolderReach> = folders
            .iter()
            .map(|(start, spellings)| (*start, self.reach(Some(spellings))))
            .collect();
        let unknown = self.reach(None);
        starts
            .iter()
            .map(|start| {
                start
                    .known()
                    .and_then(|text| reached.get(text).copied())
                    .unwrap_or(unknown)
            })
            .collect()
    }

    /// Whether the search may act on a file named `name` below a folder it searches.
    ///
    /// The file may be at any depth, whatever its path and kind. Only its name
    /// tests can say it does not. The file may be stored with its name in any
    /// case, as a file system that ignores case finds it (see
    /// [`named_answer`]). A name that is not ASCII may be stored in another
    /// form, so only an ASCII one is read.
    pub(super) fn may_act_on_named(&self, name: &str) -> bool {
        if self.whole || !name.is_ascii() {
            return true;
        }
        self.walk(Subject::Named(name), None).hands_on
    }

    /// Returns what the search does below a folder whose `.git` is spelled as
    /// `git` says.
    ///
    /// `git` is `None` when the folder is dynamic, or no test asks.
    fn reach(&self, git: Option<&[String]>) -> FolderReach {
        let folder = self.walk(Subject::At(SearchTarget::GitFolder), git);
        if folder.hands_on || self.walk(Subject::At(SearchTarget::Other), git).hands_on {
            return FolderReach::Whole;
        }
        let file = self.walk(Subject::At(SearchTarget::GitFile), git).hands_on;
        if folder.prunes && !self.depth_first {
            return FolderReach::Inside { git: file };
        }
        FolderReach::Inside {
            git: file || self.walk(Subject::At(SearchTarget::Entry), git).hands_on,
        }
    }

    /// Walks the expression for `place`, below a folder.
    ///
    /// The folder's `.git` is spelled in each of `git`.
    fn walk(&self, place: Subject<'_>, git: Option<&[String]>) -> ExpressionFound {
        let mut walk = ExpressionFound::default();
        let Some(root) = self.root else {
            walk.hands_on = true;
            return walk;
        };
        let answer = self.eval(root, place, git, Certainty::Sure, &mut walk);
        if !self.acts && answer != Tri::False {
            walk.hands_on = true;
        }
        walk
    }

    /// Returns the answer of the node `at` for `place`.
    ///
    /// It notes in `walk` what the node may run. `reached` says whether the
    /// node is sure to be reached.
    fn eval(
        &self,
        at: usize,
        place: Subject<'_>,
        git: Option<&[String]>,
        reached: Certainty,
        walk: &mut ExpressionFound,
    ) -> Tri {
        let sure = reached.is_sure();
        match &self.nodes[at] {
            Node::Fixed(answers) => match place {
                Subject::At(place) => answers[place.index()],
                Subject::Named(_) => answers[SearchTarget::Other.index()],
            },
            Node::Name {
                answers,
                raw,
                read,
                fold,
                link,
            } => match place {
                Subject::At(place) => answers[place.index()],
                // A link may point anywhere.
                Subject::Named(_) if *link => Tri::Maybe,
                Subject::Named(name) => named_answer(raw, read, name, *fold),
            },
            Node::Path { raw, read, fold } => match (place, git, raw, read) {
                (Subject::At(place), Some(git), Some(raw), Some(read)) => {
                    path_answer(place, raw, read, *fold, git)
                }
                _ => Tri::Maybe,
            },
            Node::HandOn(answer) => {
                walk.hands_on = true;
                *answer
            }
            Node::Prune => {
                walk.prunes |= sure && place == Subject::At(SearchTarget::GitFolder);
                Tri::True
            }
            Node::Not(inner) => self.eval(*inner, place, git, reached, walk).not(),
            Node::All(parts) => self.all(parts, place, git, reached, walk),
            Node::Any(parts) => self.any(parts, place, git, reached, walk),
            Node::Each(parts) => {
                let mut answer = Tri::True;
                for part in parts {
                    answer = self.eval(*part, place, git, reached, walk);
                }
                answer
            }
        }
    }

    /// Returns the answer of the nodes `parts`, all of which hold.
    ///
    /// Each is reached only while those before it hold (see [`Self::eval`]).
    fn all(
        &self,
        parts: &[usize],
        place: Subject<'_>,
        git: Option<&[String]>,
        reached: Certainty,
        walk: &mut ExpressionFound,
    ) -> Tri {
        let mut answer = Tri::True;
        for part in parts {
            let part_reached = Certainty::of(reached.is_sure() && answer == Tri::True);
            let got = self.eval(*part, place, git, part_reached, walk);
            answer = match (answer, got) {
                (_, Tri::False) => Tri::False,
                (Tri::True, Tri::True) => Tri::True,
                _ => Tri::Maybe,
            };
            if answer == Tri::False {
                break;
            }
        }
        answer
    }

    /// Returns the answer of the nodes `parts`, any of which holds.
    ///
    /// Each is reached only while those before it do not (see [`Self::eval`]).
    fn any(
        &self,
        parts: &[usize],
        place: Subject<'_>,
        git: Option<&[String]>,
        reached: Certainty,
        walk: &mut ExpressionFound,
    ) -> Tri {
        let mut answer = Tri::False;
        for part in parts {
            let part_reached = Certainty::of(reached.is_sure() && answer == Tri::False);
            let got = self.eval(*part, place, git, part_reached, walk);
            answer = match (answer, got) {
                (_, Tri::True) => Tri::True,
                (Tri::False, Tri::False) => Tri::False,
                _ => Tri::Maybe,
            };
            if answer == Tri::True {
                break;
            }
        }
        answer
    }
}

/// Returns the ways a search of `start` spells the path of `.git` inside it.
///
/// GNU find drops the trailing `/` of a folder (`./` gives `./.git`). BSD and
/// macOS find keep it (`.//.git`).
fn git_spellings(start: &str) -> Vec<String> {
    let trimmed = start.trim_end_matches('/');
    let mut spellings = vec![format!("{trimmed}/.git")];
    if start.ends_with('/') {
        for spelling in [format!("{start}/.git"), format!("{start}.git")] {
            if !spellings.contains(&spelling) {
                spellings.push(spelling);
            }
        }
    }
    spellings
}

/// Returns the path of the `.git` folder inside `start`.
pub(super) fn git_inside(start: &str) -> String {
    format!("{}/.git", start.trim_end_matches('/'))
}

/// Returns the answer of a `-path` test for `place`, below a folder.
///
/// The folder's `.git` is spelled in each of `git`.
fn path_answer(place: SearchTarget, raw: &str, read: &str, fold: bool, git: &[String]) -> Tri {
    match place {
        SearchTarget::GitFolder | SearchTarget::GitFile => {
            Tri::all(git.iter().map(|path| matching(raw, read, path, fold)))
        }
        SearchTarget::Entry => {
            // `PREFIX*` takes every path below `.git` when `PREFIX` matches
            // the path of `.git`, or of `.git` and a `/`.
            let every = exact(raw)
                && raw.strip_suffix('*').is_some_and(|head| {
                    git.iter().all(|path| {
                        matches(head, path, fold) || matches(head, &format!("{path}/"), fold)
                    })
                });
            if every {
                Tri::True
            } else if git
                .iter()
                .any(|path| glob::path_can_reach_git_entry(read, path, fold))
            {
                Tri::Maybe
            } else {
                Tri::False
            }
        }
        SearchTarget::Other => {
            if matches_every(raw) {
                return Tri::True;
            }
            // `PREFIX*` takes every path below the folder when `PREFIX`
            // matches the folder, or the folder and a `/` (`./*`, `.*`).
            let head = raw.trim_end_matches('*');
            if !exact(raw) || head.len() == raw.len() {
                return Tri::False;
            }
            Tri::all(git.iter().map(|path| {
                let folder = path.strip_suffix(".git").unwrap_or(path);
                let every = matches(head, folder, fold)
                    || matches(head, folder.trim_end_matches('/'), fold);
                if every {
                    Tri::True
                } else {
                    Tri::False
                }
            }))
        }
    }
}

/// Whether a pattern read exactly matches every name, and every path.
///
/// Such a pattern is made of `*`, with at most one `?` among them.
fn matches_every(raw: &str) -> bool {
    !raw.is_empty() && raw.chars().all(|c| matches!(c, '*' | '?')) && raw.matches('?').count() <= 1
}

/// Whether a pattern is read exactly.
///
/// A pattern is read exactly when it holds no bracket and no backslash. Those
/// are read only as widely as needed for the answer never to be wrongly
/// `false`.
fn exact(raw: &str) -> bool {
    !raw.contains(['[', '\\'])
}

/// Whether `read` matches `subject` as `find` matches a name or a path.
///
/// A wildcard matches a leading dot. With `fold`, case does not count.
fn matches(read: &str, subject: &str, fold: bool) -> bool {
    if fold {
        glob::matches_ignoring_case(read, subject, Flavour::Posix, WILDCARD_MATCHES_DOT)
    } else {
        glob::matches(read, subject, Flavour::Posix, WILDCARD_MATCHES_DOT)
    }
}

/// Returns the answer of a pattern for one name or path.
///
/// It is sure when the pattern is read exactly.
fn matching(raw: &str, read: &str, subject: &str, fold: bool) -> Tri {
    if !matches(read, subject, fold) {
        Tri::False
    } else if exact(raw) {
        Tri::True
    } else {
        Tri::Maybe
    }
}

/// Returns the answer of a name test for a file known by its name alone.
///
/// A file system that ignores case may store the file in any case. The
/// `-iname` test compares without case, as `find` does, and is sure when it
/// is read exactly. The `-name` test compares with case. It may match when
/// it takes some case of each of the name's characters
/// ([`glob::matches_in_any_case`]: `[!R]ules.md` takes `rules.md`). It is
/// never sure, since the file may be stored in a case it does not take
/// (`! -name RULES.MD` may delete `rules.md`).
fn named_answer(raw: &str, read: &str, name: &str, fold: bool) -> Tri {
    if fold {
        matching(raw, read, name, fold)
    } else if glob::matches_in_any_case(read, name, Flavour::Posix, WILDCARD_MATCHES_DOT) {
        Tri::Maybe
    } else {
        Tri::False
    }
}

/// Returns a pattern as `find`'s matching (`fnmatch`) reads it.
///
/// A backslash makes the next character itself. So `\*` is a star, and `\H` is
/// `H`. A backslash before a backslash is read as any character, wider than it
/// is. It is `None` for a pattern with a backslash and a bracket. There the
/// backslash escapes inside the bracket too, and the pattern is not read.
fn fnmatch(text: &str) -> Option<String> {
    if !text.contains('\\') {
        return Some(text.to_string());
    }
    if text.contains('[') {
        return None;
    }
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some(next @ ('*' | '?')) => {
                out.push('[');
                out.push(next);
                out.push(']');
            }
            Some('\\') => out.push('?'),
            Some(next) => out.push(next),
            None => out.push('\\'),
        }
    }
    Some(out)
}
