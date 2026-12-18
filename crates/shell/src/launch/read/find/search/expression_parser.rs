//! The parser that reads a `find` expression into the nodes a search walks.
//!
//! It reads tests and actions joined by `-a`, `-o`, `,`, `!` and brackets, as
//! `find` does. An expression it cannot read is an [`UnreadExpression`].

use super::{fnmatch, matches_every, matching, Node, Tri, MAX_NESTING, MAX_PATTERN_BYTES, PLACES};
use crate::unit::Arg;
use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;

/// Reads a `find` expression into [`Node`]s.
pub(super) struct FindParser<'a> {
    pub(super) args: &'a [Arg],
    pub(super) at: usize,
    pub(super) nodes: Vec<Node>,
    pub(super) nesting: usize,
    pub(super) depth_first: bool,
    pub(super) acts: bool,
    /// A test of a name or a path was read.
    pub(super) filters: bool,
    pub(super) name_bytes: usize,
    pub(super) path_bytes: usize,
    /// The path patterns read, as `find`'s matching reads them.
    pub(super) paths: Vec<String>,
}

/// The expression could not be read.
#[derive(Debug)]
pub(super) struct UnreadExpression;

/// Tests and options whose next argument is their value.
///
/// The name, path and type tests are not among them.
const VALUED: [&str; 27] = [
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
    "-links",
    "-samefile",
    "-inum",
    "-uid",
    "-gid",
    "-fstype",
    "-used",
    "-context",
    "-regex",
    "-iregex",
    "-xtype",
    "-anewer",
    "-cnewer",
    "-files0-from",
    "-Bmin",
    "-Btime",
];

/// Options, which are always true, and the ones of them that take a value.
const OPTIONS: [&str; 11] = [
    "-xdev",
    "-mount",
    "-follow",
    "-noleaf",
    "-daystart",
    "-warn",
    "-nowarn",
    "-ignore_readdir_race",
    "-noignore_readdir_race",
    "-x",
    "-true",
];

/// Options that take a value, and are always true.
const VALUED_OPTIONS: [&str; 3] = ["-maxdepth", "-mindepth", "-regextype"];

/// Tests that take no value and pass nothing on.
///
/// The tests read on their own are not among them.
const TESTS: [&str; 12] = [
    "-empty",
    "-readable",
    "-writable",
    "-executable",
    "-nouser",
    "-nogroup",
    "-quit",
    "-acl",
    "-xattr",
    "-sparse",
    "-s",
    "-E",
];

impl FindParser<'_> {
    fn push(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn peek(&self) -> Option<&str> {
        self.args.get(self.at).and_then(Arg::known)
    }

    /// Returns the next argument, as the value of the test before it.
    fn value(&mut self) -> Result<&Arg, UnreadExpression> {
        let value = self.args.get(self.at).ok_or(UnreadExpression)?;
        self.at += 1;
        Ok(value)
    }

    /// Parses parts joined by `,`.
    pub(super) fn comma(&mut self) -> Result<usize, UnreadExpression> {
        let mut parts = vec![self.or()?];
        while self.peek() == Some(",") {
            self.at += 1;
            parts.push(self.or()?);
        }
        Ok(if parts.len() == 1 {
            parts[0]
        } else {
            self.push(Node::Each(parts))
        })
    }

    /// Parses parts joined by `-o`.
    fn or(&mut self) -> Result<usize, UnreadExpression> {
        let mut parts = vec![self.and()?];
        while matches!(self.peek(), Some("-o" | "-or")) {
            self.at += 1;
            parts.push(self.and()?);
        }
        Ok(if parts.len() == 1 {
            parts[0]
        } else {
            self.push(Node::Any(parts))
        })
    }

    /// Parses parts joined by `-a`, or set side by side.
    fn and(&mut self) -> Result<usize, UnreadExpression> {
        let mut parts = vec![self.unary()?];
        loop {
            match self.peek() {
                Some("-a" | "-and") => {
                    self.at += 1;
                    parts.push(self.unary()?);
                }
                Some("-o" | "-or" | "," | ")") => break,
                _ if self.at >= self.args.len() => break,
                _ => parts.push(self.unary()?),
            }
        }
        Ok(if parts.len() == 1 {
            parts[0]
        } else {
            self.push(Node::All(parts))
        })
    }

    /// Returns a primary, a bracket, or either after any number of `!`.
    fn unary(&mut self) -> Result<usize, UnreadExpression> {
        let mut negations = 0_usize;
        while matches!(self.peek(), Some("!" | "-not")) {
            self.at += 1;
            negations += 1;
        }
        let inner = if self.peek() == Some("(") {
            self.at += 1;
            self.nesting += 1;
            if self.nesting > MAX_NESTING {
                return Err(UnreadExpression);
            }
            let inner = self.comma()?;
            self.nesting -= 1;
            if self.peek() != Some(")") {
                return Err(UnreadExpression);
            }
            self.at += 1;
            inner
        } else {
            self.primary()?
        };
        Ok(if negations % 2 == 1 {
            self.push(Node::Not(inner))
        } else {
            inner
        })
    }

    /// Returns a test, an action or an option.
    fn primary(&mut self) -> Result<usize, UnreadExpression> {
        let text = self.peek().ok_or(UnreadExpression)?.to_string();
        self.at += 1;
        let node = match text.as_str() {
            "-name" | "-iname" | "-lname" | "-ilname" => self.name_primary(&text)?,
            "-path" | "-ipath" | "-wholename" | "-iwholename" => self.path_primary(&text)?,
            "-type" => match self.value()?.known() {
                Some(kinds) => type_test(kinds),
                None => Node::Fixed([Tri::Maybe; PLACES]),
            },
            "-false" => Node::Fixed([Tri::False; PLACES]),
            "-depth" | "-d" => {
                self.depth_first = true;
                Node::Fixed([Tri::True; PLACES])
            }
            "-delete" | "-exec" | "-execdir" | "-ok" | "-okdir" | "-print" | "-print0" | "-ls"
            | "-printf" | "-fprint" | "-fprint0" | "-fls" | "-fprintf" => self.action(&text)?,
            "-prune" => Node::Prune,
            text if OPTIONS.contains(&text) => Node::Fixed([Tri::True; PLACES]),
            text if VALUED_OPTIONS.contains(&text) => {
                self.value()?;
                Node::Fixed([Tri::True; PLACES])
            }
            text if VALUED.contains(&text) || text.starts_with("-newer") => {
                self.value()?;
                Node::Fixed([Tri::Maybe; PLACES])
            }
            text if TESTS.contains(&text) => Node::Fixed([Tri::Maybe; PLACES]),
            // Any other primary may be an action that passes on what it is run
            // on, as NetBSD's `-printx` does. It is not counted as one, so the
            // `-print` `find` adds when there is none is still read.
            text if text.starts_with('-') && text.len() > 1 => Node::HandOn(Tri::Maybe),
            _ => return Err(UnreadExpression),
        };
        Ok(self.push(node))
    }

    /// Returns an action, `text`, with the words it takes.
    fn action(&mut self, text: &str) -> Result<Node, UnreadExpression> {
        Ok(match text {
            "-delete" => {
                self.depth_first = true;
                self.acts = true;
                Node::HandOn(Tri::Maybe)
            }
            "-print" | "-print0" | "-ls" => {
                self.acts = true;
                Node::HandOn(Tri::True)
            }
            "-printf" | "-fprint" | "-fprint0" | "-fls" => {
                self.value()?;
                self.acts = true;
                Node::HandOn(Tri::True)
            }
            "-fprintf" => {
                self.value()?;
                self.value()?;
                self.acts = true;
                Node::HandOn(Tri::True)
            }
            // `-exec`, `-execdir`, `-ok` and `-okdir`, with their command up
            // to a `;` or a `+`.
            _ => {
                while let Some(word) = self.args.get(self.at) {
                    self.at += 1;
                    if matches!(word.known(), Some(";" | "+")) {
                        break;
                    }
                }
                self.acts = true;
                Node::HandOn(Tri::Maybe)
            }
        })
    }

    /// Returns a test of a name, `text` (`-name`, `-iname`, `-lname`, `-ilname`),
    /// with its pattern.
    fn name_primary(&mut self, text: &str) -> Result<Node, UnreadExpression> {
        self.filters = true;
        let fold = text.starts_with("-i");
        Ok(match self.value()?.known().map(str::to_string) {
            Some(raw) => {
                self.name_bytes += raw.len();
                if self.name_bytes > MAX_PATTERN_BYTES {
                    return Err(UnreadExpression);
                }
                name_test(
                    &raw,
                    fold,
                    if text.ends_with("lname") {
                        Tested::Link
                    } else {
                        Tested::Name
                    },
                )
            }
            None => Node::Fixed([Tri::Maybe; PLACES]),
        })
    }

    /// Returns a test of a whole path, `text` (`-path`, `-ipath`, `-wholename`,
    /// `-iwholename`), with its pattern.
    fn path_primary(&mut self, text: &str) -> Result<Node, UnreadExpression> {
        self.filters = true;
        let fold = text.starts_with("-i");
        let raw = self.value()?.known().map(str::to_string);
        self.path_bytes += raw.as_ref().map_or(1, String::len).max(1);
        if self.path_bytes > MAX_PATTERN_BYTES {
            return Err(UnreadExpression);
        }
        let read = raw.as_deref().and_then(fnmatch);
        if let Some(read) = &read {
            self.paths.push(read.clone());
        }
        Ok(Node::Path { raw, read, fold })
    }
}

/// Returns a test of a name: `-name`, `-iname`, and `-lname`, `-ilname`, read alike.
///
/// The link tests are read alike, since a link may be named anything. For
/// `.git`, the test tells whether the pattern matches its name. For an entry
/// inside it, it tells whether it can match one of the names `.git` holds. The
/// flag `tested` tells whether it tests what a link points to. A file asked
/// about by its name alone may be what a link points to.
fn name_test(raw: &str, fold: bool, tested: Tested) -> Node {
    let Some(read) = fnmatch(raw) else {
        return Node::Fixed([Tri::Maybe; PLACES]);
    };
    let on_git = matching(raw, &read, ".git", fold);
    let reaches = if fold {
        glob::can_match_git_entry_ignoring_case(&read)
    } else {
        glob::can_match_git_entry(&read, Flavour::Posix)
    };
    let on_entry = if reaches { Tri::Maybe } else { Tri::False };
    let on_other = if matches_every(raw) {
        Tri::True
    } else {
        Tri::False
    };
    Node::Name {
        answers: [on_git, on_git, on_entry, on_other],
        raw: raw.to_string(),
        read,
        fold,
        link: tested == Tested::Link,
    }
}

/// What a test of a name is run on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tested {
    /// The name of the entry (`-name`, `-iname`).
    Name,
    /// What a link points to (`-lname`, `-ilname`).
    Link,
}

/// Returns a `-type` test of the kinds in `kinds`.
///
/// GNU find takes a list, `-type f,d`.
///
/// In a repository's own checkout, `.git` is a folder. In a linked worktree or
/// a submodule it is a file, or a link.
fn type_test(kinds: &str) -> Node {
    let on_folder = if kinds.contains('d') {
        Tri::True
    } else {
        Tri::False
    };
    let on_file = match (kinds.contains('f'), kinds.contains('l')) {
        (true, true) => Tri::True,
        (false, false) => Tri::False,
        _ => Tri::Maybe,
    };
    Node::Fixed([on_folder, on_file, Tri::Maybe, Tri::Maybe])
}
