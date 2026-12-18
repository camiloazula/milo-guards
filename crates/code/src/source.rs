//! Where an act's path comes from.
//!
//! This covers the ancestors of a node, the text a path is read from and the
//! parts it is built of.

use tree_sitter::Node;

use crate::arg::Arg;
use crate::parse_budget::Budget;

/// A node above the one a [`walk`] is at, and the field it fills.
///
/// The field is the one it fills in its own parent.
#[derive(Clone, Copy)]
pub(crate) struct Ancestor<'t> {
    pub(crate) node: Node<'t>,
    pub(crate) field: Option<&'static str>,
}

/// Visits every node under `root`, in the order the code reads.
///
/// The walk has no recursion, so a deep tree cannot overflow the stack. The
/// callback `visit` is given the node, the field it fills in its parent, and
/// the nodes above it (the root first). So no reader asks the tree for a
/// node's parent, which walks it from the top. The callback returns whether to
/// go on. The walk stops where `budget` is spent.
pub(crate) fn walk<'t>(
    budget: &Budget,
    root: Node<'t>,
    mut visit: impl FnMut(Node<'t>, Option<&'static str>, &[Ancestor<'t>]) -> bool,
) {
    let mut cursor = root.walk();
    let mut above: Vec<Ancestor<'t>> = Vec::new();
    loop {
        // Each node visited is a unit of the reader's own work.
        if !budget.walk(1) {
            return;
        }
        let node = cursor.node();
        let field = cursor.field_name();
        if !visit(node, field, &above) {
            return;
        }
        if cursor.goto_first_child() {
            above.push(Ancestor { node, field });
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
            above.pop();
        }
    }
}

/// Returns a piece of code short enough to show in a prompt.
///
/// The piece is its first line, cut.
pub(crate) fn shorten(code: &str) -> String {
    let line = code.lines().next().unwrap_or_default().trim();
    let mut short: String = line.chars().take(60).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    short
}

/// Returns a path as a caller's rules take it.
///
/// The path is its text when the code gives it, and what it is made of when it
/// is dynamic.
pub(crate) fn path(value: Option<String>, code: &str) -> Arg {
    match value {
        Some(text) => Arg::Known(text),
        None => Arg::Unknown(shorten(code)),
    }
}

/// A string the code gives, as far as the reader knows it.
///
/// It holds the text up to the first dynamic part, and whether that was all of
/// it. A concatenation, a join and a template keep the start they know
/// (`'/home/me/.ssh/' + name`). A shell word with `$name` in it does the same.
#[derive(Debug, Default)]
pub(crate) struct Parts {
    pub(crate) text: String,
    pub(crate) whole: bool,
}

/// Returns the place a string names when the code hands it to a call.
///
/// Only a string that is a path names a place. It is an absolute path, one in
/// the home folder, or one that goes up from where the code runs. It may also
/// be a `file:` URL, whose path is the place, and which is dynamic if it holds
/// an escape. A bare name is the workspace's own, and the rest of the strings
/// are words.
pub(crate) fn named_path(text: &str) -> Option<Arg> {
    if text.contains('\n') {
        return None;
    }
    if text.is_char_boundary(5) && text[..5].eq_ignore_ascii_case("file:") {
        let rest = &text[5..];
        let rest = match rest.strip_prefix("//") {
            Some(after) => after.find('/').map_or("", |at| &after[at..]),
            None => rest,
        };
        return Some(if rest.is_empty() || rest.contains('%') {
            Arg::Unknown(shorten(text))
        } else {
            Arg::Known(rest.to_string())
        });
    }
    (text.starts_with(['/', '~']) || text == ".." || text.starts_with("../"))
        .then(|| Arg::Known(text.to_string()))
}

/// Returns a read of a path that starts as `known` says and ends dynamic.
///
/// It is the folder the path is under, with the rest left open:
/// `'/home/me/.ssh/id_' + n` is a file in `/home/me/.ssh/`. `None` when no
/// folder is known.
pub(crate) fn under(known: &str, code: &str) -> Option<Arg> {
    let end = known.rfind('/')? + 1;
    Some(Arg::Below {
        folder: known[..end].to_string(),
        source: shorten(code),
    })
}

/// Returns a path read from the start of `parts`.
///
/// It is the path's text when whole, and the folder it is under when only the
/// start is known. Otherwise it is a dynamic path.
pub(crate) fn read_path(parts: Parts, code: &str) -> Arg {
    if parts.whole {
        Arg::Known(parts.text)
    } else {
        under(&parts.text, code).unwrap_or_else(|| Arg::Unknown(shorten(code)))
    }
}

impl Parts {
    pub(crate) fn whole(text: String) -> Self {
        Self { text, whole: true }
    }

    pub(crate) fn partial(text: String) -> Self {
        Self { text, whole: false }
    }

    /// Returns parts of which nothing is known.
    pub(crate) fn unknown() -> Self {
        Self::default()
    }

    /// Returns the text when it is the whole string.
    pub(crate) fn value(self) -> Option<String> {
        self.whole.then_some(self.text)
    }
}
