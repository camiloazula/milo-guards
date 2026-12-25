//! The lists of a line (`a && b || c`) and the redirects on them.
//!
//! The grammar holds those redirects on a list's last command. This module also
//! has the cursor the walk steps through a list with.

use tree_sitter::Node;

use super::{PosixWalker, Tail};
use crate::posix::node_kinds;
use crate::unit::{self, Stage};

/// Returns the command a redirect after `node` belongs to.
///
/// This is for when `node` is a list, a pipeline or a negated command. The
/// grammar puts the redirect on the whole of it, and the shell on the last
/// command (`a && b < f` redirects `b`). The answer is `None` when `node` is
/// not one of those, or ends in something else than a plain command.
pub(super) fn last_simple(node: Node<'_>) -> Option<Node<'_>> {
    if !matches!(
        node.kind(),
        node_kinds::LIST | node_kinds::PIPELINE | node_kinds::NEGATED_COMMAND
    ) {
        return None;
    }
    let mut last = node;
    while matches!(
        last.kind(),
        node_kinds::LIST | node_kinds::PIPELINE | node_kinds::NEGATED_COMMAND
    ) {
        let mut cursor = last.walk();
        last = last
            .named_children(&mut cursor)
            .filter(|child| child.kind() != node_kinds::COMMENT)
            .last()?;
    }
    (last.kind() == node_kinds::COMMAND).then_some(last)
}

/// Whether the last command of `node` is on the right side of `&&` or `||`.
pub(super) fn ends_on_right_side(node: Node<'_>) -> bool {
    let mut last = Some(node);
    while let Some(chain) = last.filter(|node| {
        matches!(
            node.kind(),
            node_kinds::PIPELINE | node_kinds::NEGATED_COMMAND
        )
    }) {
        let mut cursor = chain.walk();
        last = chain
            .named_children(&mut cursor)
            .filter(|child| child.kind() != node_kinds::COMMENT)
            .last();
    }
    last.is_some_and(|node| node.kind() == node_kinds::LIST)
}

/// Whether `node` is a plain word, or holds only plain words.
///
/// A redirect's descriptor is allowed among the plain words.
///
/// Then nothing in it runs when the shell expands it: no substitution,
/// expansion or here-document. A command and a redirect are plain when each
/// of their parts is.
pub(super) fn plain(node: Node<'_>) -> bool {
    let kind = node.kind();
    // A word holds no part; a number may (`1$(x)`), and is then not plain.
    let parts = matches!(
        kind,
        node_kinds::COMMAND
            | node_kinds::COMMAND_NAME
            | node_kinds::FILE_REDIRECT
            | node_kinds::HERESTRING_REDIRECT
    );
    if !parts
        && !matches!(
            kind,
            node_kinds::WORD
                | node_kinds::RAW_STRING
                | node_kinds::NUMBER
                | node_kinds::FILE_DESCRIPTOR
        )
    {
        return false;
    }
    let mut cursor = node.walk();
    let plain = node
        .named_children(&mut cursor)
        .all(|part| parts && plain(part));
    plain
}

/// Whether `node`, the left side of a list, is part of the same list.
///
/// It is part of it when it is:
/// - a list of its own (`a && b && c` is `(a && b) && c`);
/// - a list a redirect on its last command wraps (`a && b > log && c` is `(a &&
///   b > log) && c`, the redirect on `b`);
/// - a pipeline whose first stage is such a list (`a && b 2>&1 | c && d`, see
///   [`PosixWalker::unstaged`]).
///
/// Its commands are then part of the same list, whose body is walked first.
fn heads_list(node: Node<'_>) -> bool {
    match node.kind() {
        node_kinds::LIST => true,
        node_kinds::REDIRECTED_STATEMENT => redirected_list(node).is_some(),
        node_kinds::PIPELINE => first_named(node).and_then(redirected_list).is_some(),
        _ => false,
    }
}

/// Returns the list a redirect on its last command wraps, when `node` is one.
pub(super) fn redirected_list(node: Node<'_>) -> Option<Node<'_>> {
    (node.kind() == node_kinds::REDIRECTED_STATEMENT)
        .then(|| node.child_by_field_name("body"))
        .flatten()
        .filter(|body| body.kind() == node_kinds::LIST)
}

/// Returns the first named child of `node` that is not a comment.
pub(super) fn first_named(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    let first = node
        .named_children(&mut cursor)
        .find(|child| child.kind() != node_kinds::COMMENT);
    first
}

/// Returns the last named child of `node` that is not a comment.
fn last_child(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    let last = node
        .named_children(&mut cursor)
        .filter(|child| child.kind() != node_kinds::COMMENT)
        .last();
    last
}

/// Whether a redirect the grammar holds on a statement is on the list's last
/// command.
///
/// The statement's last command is the last command of the list `node`. So
/// `a || b 2> e` is `a || (b 2> e)`.
fn redirected_last(node: Node<'_>) -> bool {
    let mut node = node;
    while let Some(parent) = node.parent() {
        match parent.kind() {
            node_kinds::REDIRECTED_STATEMENT => {
                return parent
                    .child_by_field_name("body")
                    .is_some_and(|body| body.id() == node.id());
            }
            node_kinds::LIST if last_child(parent).is_some_and(|last| last.id() == node.id()) => {
                node = parent;
            }
            _ => return false,
        }
    }
    false
}

/// Whether `node` holds a negated command anywhere.
///
/// Examples are `! cd a`, `{ ! cd a; }` and `cd a && ! cd b`. A negated
/// command succeeds when what it negates fails. So a `cd` in it may have
/// failed while `node` succeeded.
pub(super) fn is_negated(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    loop {
        if cursor.node().kind() == node_kinds::NEGATED_COMMAND {
            return true;
        }
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return false;
            }
        }
    }
}

/// Whether the argument `text` of `exit` may stand for more than one word.
///
/// zsh refuses that with "too many arguments" and goes on past. It may when
/// it is a glob, `$@` or `$*`, an array or a brace expansion. `$?` and
/// `${name}` are one word.
fn many_words(text: &str) -> bool {
    text.char_indices().any(|(at, c)| match c {
        '*' | '[' | '@' => true,
        '?' | '{' => !text[..at].ends_with('$'),
        _ => false,
    })
}

/// Returns the ids of the lists along the last command of `node`.
///
/// These are the lists whose last command a redirect after `node` is opened
/// before.
pub(super) fn list_ids(node: Node<'_>) -> Vec<usize> {
    let mut ids = Vec::new();
    let mut last = node;
    while matches!(
        last.kind(),
        node_kinds::LIST | node_kinds::PIPELINE | node_kinds::NEGATED_COMMAND
    ) {
        if last.kind() == node_kinds::LIST {
            ids.push(last.id());
        }
        let Some(next) = last_child(last) else { break };
        last = next;
    }
    ids
}

/// Whether `node` is a here-document redirect that holds the rest of its
/// pipeline.
///
/// An example is `<<EOF | nc host 1`.
pub(super) fn piped_heredoc(node: Node<'_>) -> bool {
    node.kind() == node_kinds::HEREDOC_REDIRECT && {
        let mut cursor = node.walk();
        let found = node
            .named_children(&mut cursor)
            .any(|part| part.kind() == node_kinds::PIPELINE);
        found
    }
}

/// Returns how many words of `rest` are a lone `-` that the grammar leaves out.
///
/// The `rest` is the text after a command.
///
/// Those are the ones that stand between the command and a here-document
/// (`<<`, not the here-string `<<<`).
pub(super) fn dashes_before_heredoc(rest: &str) -> usize {
    let mut rest = rest.trim_start_matches([' ', '\t']);
    let mut found = 0;
    while let Some(after) = rest.strip_prefix('-') {
        if !after.starts_with([' ', '\t', '<']) {
            return 0;
        }
        found += 1;
        rest = after.trim_start_matches([' ', '\t']);
    }
    if found > 0 && rest.starts_with("<<") && !rest.starts_with("<<<") {
        found
    } else {
        0
    }
}

/// The command [`PosixWalker::list_next`] gives the walk, and where to walk it.
struct NextCommand<'tree> {
    node: Node<'tree>,
    stage: Option<Stage>,
    level: usize,
}

/// A list [`PosixWalker::list`] is reading: the list and where its commands are.
struct Listed<'tree> {
    node: Node<'tree>,
    children: Vec<Node<'tree>>,
    /// The child to read next.
    next: usize,
    list: unit::List,
    /// How many commands of it were read.
    at: usize,
    /// The right side of `&&` or `||` being read.
    link: Option<unit::Link>,
    /// Where an `exit` on the right side of an `||` leaves the line.
    exit: Option<unit::Exit>,
    /// The last command, when a redirect on the whole list is on it.
    last: Option<usize>,
    /// The last command, when the list is the first stage of a pipeline.
    ///
    /// It comes with the stage the pipeline is in.
    staged: Option<(usize, Option<Stage>)>,
    stage: Option<Stage>,
    level: usize,
}

/// The nodes of a command's arguments, taken one at a time.
///
/// The ones still to come stay in view.
pub(super) struct Cursor<'t> {
    items: Vec<Node<'t>>,
    pub(super) at: usize,
}

impl<'t> Cursor<'t> {
    pub(super) fn new(items: Vec<Node<'t>>) -> Self {
        Self { items, at: 0 }
    }

    pub(super) fn next(&mut self) -> Option<Node<'t>> {
        let item = self.items.get(self.at).copied();
        self.at += usize::from(item.is_some());
        item
    }

    pub(super) fn peek(&self) -> Option<&Node<'t>> {
        self.items.get(self.at)
    }

    /// Returns what has not been taken.
    pub(super) fn rest(&self) -> &[Node<'t>] {
        self.items.get(self.at..).unwrap_or_default()
    }
}

impl PosixWalker<'_> {
    /// Reads a list of commands joined by `&&` and `||`.
    ///
    /// The right side of either may not run.
    ///
    /// The grammar makes the left side of each `&&` and `||` a list of its
    /// own, a level deeper (`a && b && c` is `(a && b) && c`). So a chain is
    /// as deep as it is long. The lists on its left are read in a loop that
    /// holds each one on the heap, never by the walk recursing into them. So
    /// a chain at the length limit, thousands of lists, takes no more of the
    /// thread's stack than one list does. Each is still a level of the tree:
    /// past the depth limit the line is unreadable.
    ///
    /// Only the walk of a command recurses; all else is done in the helpers.
    /// So this frame, which lists nested in subshells recurse through, stays
    /// small.
    pub(super) fn list(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut open = Vec::new();
        self.list_open(&mut open, node, stage, level);
        while let Some(next) = self.list_next(&mut open) {
            self.walk(next.node, next.stage, next.level);
            self.list_walked(&mut open);
        }
    }

    /// Begins reading the list `node`, on top of the lists `open` holds.
    #[inline(never)]
    fn list_open<'tree>(
        &mut self,
        open: &mut Vec<Listed<'tree>>,
        node: Node<'tree>,
        stage: Option<Stage>,
        level: usize,
    ) {
        let list = self.split.list_start();
        let last = self
            .tail_of
            .contains(&node.id())
            .then(|| last_child(node).map(|last| last.id()))
            .flatten();
        // The first stage of a pipeline that the grammar made of the list
        // before it (see [`PosixWalker::unstaged`]): only the last command is in
        // the pipeline.
        let staged = match self.unstaged.take() {
            Some((id, outer)) if id == node.id() => last_child(node).map(|last| (last.id(), outer)),
            other => {
                self.unstaged = other;
                None
            }
        };
        let mut cursor = node.walk();
        let children = node.children(&mut cursor).collect();
        open.push(Listed {
            node,
            children,
            next: 0,
            list,
            at: 0,
            link: None,
            exit: None,
            last,
            staged,
            stage,
            level,
        });
    }

    /// Returns the next command of the lists `open` holds for the walk.
    ///
    /// It comes with the stage and level to walk it at. The answer is `None`
    /// when all are read. A list on the left of the one being read is opened
    /// here, and a list read to the end is closed.
    #[inline(never)]
    fn list_next<'tree>(&mut self, open: &mut Vec<Listed<'tree>>) -> Option<NextCommand<'tree>> {
        loop {
            let reading = open.last_mut()?;
            let Some(child) = reading.children.get(reading.next).copied() else {
                let done = open.pop()?;
                self.split.list_end(done.list);
                if let Some(outer) = open.last_mut() {
                    // The list read was the left side of `outer`.
                    self.leave(done.node, super::Job::Foreground);
                    self.split.no_list_head();
                    outer.at += 1;
                }
                continue;
            };
            reading.next += 1;
            let Some((stage, level)) = self.list_child(reading, child) else {
                continue;
            };
            if reading.link.is_none() && child.kind() == node_kinds::LIST {
                if self.enter(child, level, super::Job::Foreground) {
                    self.list_open(open, child, stage, level);
                } else {
                    self.split.no_list_head();
                    reading.at += 1;
                }
                continue;
            }
            return Some(NextCommand {
                node: child,
                stage,
                level,
            });
        }
    }

    /// Takes `child`, the next child of the list `reading` holds.
    ///
    /// `None` when it is an operator. Otherwise it gives the stage and level
    /// to read the command at. It begins a link when the child is on the
    /// right side of `&&` or `||`.
    #[inline(never)]
    fn list_child(
        &mut self,
        reading: &mut Listed<'_>,
        child: Node<'_>,
    ) -> Option<(Option<Stage>, usize)> {
        let stage = match reading.staged {
            Some((last, outer)) if child.id() != last => outer,
            _ => reading.stage,
        };
        // The right side of `||` only runs when the left failed: a `cd`
        // on the left may not have moved the line. When that side ends
        // the shell (`cd s || exit`), the rest of the line runs only
        // where the left side took it.
        if child.kind() == node_kinds::DOUBLE_PIPE {
            // A redirect the grammar holds on the whole list is on its
            // last command (`cd s || exit 2> e`).
            // A left side that may succeed when its `cd` failed (`! cd
            // s || exit`, or a `cd` the line made a function of) does
            // not say the `cd` ran.
            if reading.stage.is_none()
                && reading.staged.is_none()
                && child
                    .next_named_sibling()
                    .is_some_and(|right| self.exits(right))
                && !redirected_last(reading.node)
                && !child
                    .prev_named_sibling()
                    .is_none_or(|left| self.negates(left))
                && !["cd", "chdir", "pushd", "popd"]
                    .iter()
                    .any(|name| self.split.defines_function(name))
            {
                reading.exit = Some(self.split.exits_after());
            }
            self.split.list_or(&reading.list);
        }
        if !child.is_named() {
            return None;
        }
        // A `cd` on the right side runs only when the left let it. When it
        // did not (`cd sub && cd sub2`), the line may still be where that
        // side began, or where the list did.
        reading.link = (reading.at > 0).then(|| self.split.link_start());
        // A redirect on the whole list is opened before its last command
        // runs, and after the ones before it did. After `&&`, a plain `cd`
        // before it that failed leaves the line in no place of its own.
        if Some(child.id()) == reading.last {
            self.tail = Some(Tail {
                here: self.split.opens_here(),
                now: self.split.opens_now(),
                moved: self.split.cds_read_so_far(),
                moves: self.split.cds_run_so_far(),
                first: self.split.next_unit(),
            });
        }
        if reading.link.is_none() {
            self.split.set_list_head(heads_list(child));
        }
        Some((stage, reading.level + 1))
    }

    /// Finishes the command that [`PosixWalker::list_next`] gave the walk.
    ///
    /// It is a command of the list on top of `open`, and the walk has read it.
    #[inline(never)]
    fn list_walked(&mut self, open: &mut [Listed<'_>]) {
        let Some(reading) = open.last_mut() else {
            return;
        };
        if let Some(link) = reading.link.take() {
            self.split.link_end(&reading.list, link);
            if let Some(exit) = reading.exit.take() {
                self.split.exited(exit);
            }
        } else {
            self.split.no_list_head();
        }
        reading.at += 1;
    }

    /// Whether `node`, the right side of an `||`, ends the shell.
    ///
    /// It does when it is the builtin `exit`, alone or last in a `{ …; }`
    /// group. These do not count:
    /// - `return`, which bash goes on past outside a function;
    /// - an `exit` with a redirect, before or after its name, which does not
    ///   run when the redirect fails;
    /// - one with more than one argument, which zsh goes on past;
    /// - one in a subshell, a pipeline or the background, which ends only
    ///   that process;
    /// - one after a function of that name, an alias, `enable` or `disable`
    ///   may have changed what the name stands for.
    fn exits(&self, node: Node<'_>) -> bool {
        let mut node = node;
        while node.kind() == node_kinds::COMPOUND_STATEMENT {
            // `{ …; exit & }` ends only the background process.
            let Some(last) = last_child(node).filter(|last| {
                last.next_sibling()
                    .is_none_or(|next| next.kind() != node_kinds::AMPERSAND)
            }) else {
                return false;
            };
            node = last;
        }
        let mut cursor = node.walk();
        let mut arguments = node.children_by_field_name("argument", &mut cursor);
        let one = arguments
            .next()
            .is_none_or(|argument| !many_words(unit::text(&argument, self.source)))
            && arguments.next().is_none();
        let mut cursor = node.walk();
        let redirected = node.named_children(&mut cursor).any(|child| {
            matches!(
                child.kind(),
                node_kinds::FILE_REDIRECT
                    | node_kinds::HEREDOC_REDIRECT
                    | node_kinds::HERESTRING_REDIRECT
            )
        });
        node.kind() == node_kinds::COMMAND
            && node
                .child_by_field_name("name")
                .is_some_and(|name| unit::text(&name, self.source) == "exit")
            && one
            && !redirected
            && !self.split.defines_function("exit")
            && !self.split.renames_builtins()
    }
}
