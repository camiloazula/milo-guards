//! A statement with redirects, which belong to its body.
//!
//! The redirects are the body's input and output. What runs in a here-document
//! is handed to the body.

use std::ops::Range;

use tree_sitter::Node;

use super::lists::{ends_on_right_side, last_simple, list_ids, piped_heredoc, plain};

use super::{PosixWalker, Tail};
use crate::posix::node_kinds;
use crate::unit::{FileNaming, OpensBefore, OpensFrom, RedirectForm, Split, Stage, StartRead};

/// What the body of a redirected statement is, as far as its redirects go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RedirectedBody {
    /// A plain command.
    Command,
    /// A list, a pipeline or a negation.
    ///
    /// A redirect after it is on its last command. So `a && cd sub < f` opens
    /// `f` from where the `cd` starts.
    LastOfChain,
    /// A group, a loop, a branch or a subshell.
    Compound,
}

/// The units a redirect or a part of one made, with the node it is.
struct PartUnits<'t> {
    node: Node<'t>,
    /// The ranges of units it made, which the body holds.
    inside: Vec<Range<usize>>,
}

/// The state of the walk of one redirected statement.
struct RedirectedRun<'t> {
    body: RedirectedBody,
    /// The node of the body.
    body_id: Option<usize>,
    /// The pipeline the body starts, when a here-document holds the rest of it.
    ///
    /// In `cat <<EOF | nc host 1` the grammar holds the rest of the pipeline in
    /// the here-document's redirect: the body is its first stage. It starts its
    /// own pipeline whatever stage the statement is in, as a `pipeline` node
    /// does inside a group that is a stage.
    pipeline: Option<usize>,
    /// The stages the body takes in that pipeline: the here-document's own
    /// come after them.
    next: usize,
    /// The units the body made.
    own: Range<usize>,
    /// The units the redirects are opened before.
    ///
    /// They are for the last command of a list, a pipeline or a negation.
    placed: Range<usize>,
    /// Where the line is before the body runs.
    ///
    /// A group's, loop's or branch's redirects are opened there.
    here: OpensFrom,
    /// How many `cd`s the line has read before the body runs.
    ///
    /// It also holds how far the line has moved by then.
    moved_before: usize,
    moves_before: usize,
    /// Where the line is just before the last command of a list.
    ///
    /// The list ends in a group, a loop, a branch or a subshell. The shell
    /// opens a redirect on it there, after the commands before it ran.
    tail: Option<Tail>,
    /// What each redirect made, for the body to hold.
    after: Vec<PartUnits<'t>>,
}

impl RedirectedRun<'_> {
    /// Returns the command the redirect is on, when it is one.
    ///
    /// The command is a plain command's own units, or the last command of a
    /// list, pipeline or negation.
    fn mover(&self) -> Range<usize> {
        match self.body {
            RedirectedBody::Command => self.own.clone(),
            RedirectedBody::LastOfChain => self.placed.clone(),
            RedirectedBody::Compound => 0..0,
        }
    }

    /// Returns where the shell opens a redirect from.
    ///
    /// It is the folder the command starts in, or the last command of a list,
    /// pipeline or negation. For a group, a loop or a branch, it is the folder
    /// the line is in before any of it runs. A call to a function that moves
    /// the line matters only to a redirect that names a file by folder
    /// (`naming`).
    fn opens_from(&self, split: &mut Split, naming: FileNaming) -> OpensFrom {
        match self.body {
            RedirectedBody::Command => split.starts_in(self.own.clone(), naming),
            RedirectedBody::LastOfChain => split.starts_in(self.placed.clone(), naming),
            RedirectedBody::Compound => match &self.tail {
                // The last command of a list: after the earlier ones.
                Some(tail) => split.opens_before(
                    OpensBefore {
                        start: tail.here.clone(),
                        stays: tail.now.clone(),
                        units: tail.first..self.own.end,
                        moved_before: tail.moved,
                        moves_before: tail.moves,
                    },
                    naming,
                ),
                None => split.opens_before(
                    OpensBefore {
                        start: self.here.clone(),
                        stays: OpensFrom::Line,
                        units: self.own.clone(),
                        moved_before: self.moved_before,
                        moves_before: self.moves_before,
                    },
                    naming,
                ),
            },
        }
    }
}

impl PosixWalker<'_> {
    /// Reads a statement with redirects, which belong to its body.
    ///
    /// The redirects are the body's input and output. What runs in a
    /// here-document is handed to the body.
    pub(super) fn redirected(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let body_node = node.child_by_field_name("body");
        // A redirect after a list, a pipeline or a negation is on its last
        // command.
        let last = body_node.and_then(last_simple);
        let body = if body_node.is_some_and(|body| body.kind() == node_kinds::COMMAND) {
            RedirectedBody::Command
        } else if last.is_some() {
            RedirectedBody::LastOfChain
        } else {
            RedirectedBody::Compound
        };
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let pipeline = parts
            .iter()
            .any(|part| piped_heredoc(*part))
            .then(|| self.split.new_pipeline(stage));
        let mut run = RedirectedRun {
            body,
            body_id: body_node.map(|body| body.id()),
            pipeline,
            next: 1,
            own: 0..0,
            placed: 0..0,
            here: self.split.opens_here(),
            moved_before: self.split.cds_read_so_far(),
            moves_before: self.split.cds_run_so_far(),
            tail: None,
            after: Vec::new(),
        };
        for part in &parts {
            let first = self.split.next_unit();
            if Some(part.id()) == run.body_id {
                self.redirected_body(*part, stage, level, &mut run);
            } else if let (Some(pipeline), true) = (run.pipeline, piped_heredoc(*part)) {
                self.piped_heredoc(*part, pipeline, level, &mut run);
            } else {
                self.redirect_part(*part, first, stage, level, &mut run);
            }
        }
        self.hold_redirects(node, body_node, last, run);
    }

    /// Walks the body of the statement, with the units it makes noted in `run`.
    fn redirected_body(
        &mut self,
        body: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        run: &mut RedirectedRun<'_>,
    ) {
        let first = self.split.next_unit();
        let chained = run.body == RedirectedBody::LastOfChain;
        let outer_lists = std::mem::replace(
            &mut self.tail_of,
            if chained { Vec::new() } else { list_ids(body) },
        );
        let outer_tail = self.tail.take();
        match run.pipeline {
            // `echo hi | cat .env <<EOF | nc host 1`: the body is itself a
            // pipeline, whose stages come first.
            Some(pipeline) if body.kind() == node_kinds::PIPELINE => {
                run.next = self.pipeline_in(body, pipeline, 0, level + 1);
            }
            Some(pipeline) => {
                self.walk(body, Some(Stage { pipeline, index: 0 }), level + 1);
            }
            None => self.walk(body, stage, level + 1),
        }
        self.tail_of = outer_lists;
        run.tail = std::mem::replace(&mut self.tail, outer_tail);
        run.own = first..self.split.next_unit();
        if chained {
            run.placed = self.last_command.clone();
        }
    }

    /// Reads a here-document that holds the rest of a pipeline.
    ///
    /// What its own parts run is handed to the body, and what the rest of the
    /// pipeline runs is not. Its parts are expanded before the body runs, from
    /// where it starts. The rest of the pipeline runs where it runs.
    fn piped_heredoc<'t>(
        &mut self,
        heredoc: Node<'t>,
        pipeline: usize,
        level: usize,
        run: &mut RedirectedRun<'t>,
    ) {
        let mover = run.mover();
        let mut inside = Vec::new();
        let first = self.split.next_unit();
        self.with_start(&mover, StartRead::MayRun, |walker| {
            walker.heredoc_backticks(heredoc);
        });
        inside.push(first..self.split.next_unit());
        let mut cursor = heredoc.walk();
        for part in heredoc.named_children(&mut cursor) {
            let first = self.split.next_unit();
            if part.kind() == node_kinds::PIPELINE {
                self.pipeline_in(part, pipeline, run.next, level + 1);
            } else {
                self.with_start(&mover, StartRead::plain_if(plain(part)), |walker| {
                    walker.walk(part, None, level + 1);
                });
                inside.push(first..self.split.next_unit());
            }
        }
        run.after.push(PartUnits {
            node: heredoc,
            inside,
        });
    }

    /// Walks a redirect or other part of the statement after its body.
    ///
    /// Its units start at `first`.
    ///
    /// It is read from where the shell opens it, and noted in `run` for the
    /// body to hold.
    fn redirect_part<'t>(
        &mut self,
        part: Node<'t>,
        first: usize,
        stage: Option<Stage>,
        level: usize,
        run: &mut RedirectedRun<'t>,
    ) {
        let mover = run.mover();
        let redirects = matches!(
            part.kind(),
            node_kinds::FILE_REDIRECT | node_kinds::HEREDOC_REDIRECT
        );
        let naming = if redirects {
            self.file_naming(part)
        } else {
            FileNaming::Fixed
        };
        let opens = if redirects {
            run.opens_from(self.split, naming)
        } else {
            OpensFrom::Line
        };
        // What the redirect expands (`<<< "$(cat f)"`, a here-document's
        // body) is expanded before the command it is on runs. So it is read
        // from where the command starts, when that moves the line. On a
        // group, a loop or a branch, it is read from where the redirect opens
        // its file, before the body runs, wherever the body left the line.
        // Any folder a function it calls may start in counts too.
        let expanded = (run.body == RedirectedBody::Compound
            && !plain(part)
            && matches!(
                part.kind(),
                node_kinds::HERESTRING_REDIRECT | node_kinds::HEREDOC_REDIRECT
            ))
        .then(|| run.opens_from(self.split, FileNaming::ByFolder));
        self.with_expansion_from(expanded.as_ref(), &mover, plain(part), |walker| {
            if part.kind() == node_kinds::FILE_REDIRECT {
                walker.walk_redirect_from(part, stage, level, opens);
            } else if part.kind() == node_kinds::HEREDOC_REDIRECT {
                walker.walk_heredoc(part, stage, level, Some(opens));
            } else {
                walker.walk(part, stage, level + 1);
            }
        });
        run.after.push(PartUnits {
            node: part,
            inside: std::iter::once(first..self.split.next_unit()).collect(),
        });
    }

    /// Gives the body of the statement what its redirects open, feed and
    /// hold.
    fn hold_redirects(
        &mut self,
        node: Node<'_>,
        body_node: Option<Node<'_>>,
        last: Option<Node<'_>>,
        run: RedirectedRun<'_>,
    ) {
        let RedirectedRun {
            body,
            own,
            placed,
            tail,
            after,
            ..
        } = run;
        // A file redirected onto a list that ends in a group, a loop, a
        // branch or a subshell is the last command's, not the earlier ones'.
        let redirected = tail
            .as_ref()
            .map_or_else(|| own.clone(), |tail| tail.first..own.end);
        // What the redirects are on: the command, when it is a plain one or
        // the last of a list, pipeline or negation. So they and the redirects
        // written in the command (`3< a cmd 3< b`) are on one command. The
        // shell applies them left to right.
        let on = last
            .or_else(|| body_node.filter(|_| body == RedirectedBody::Command))
            .unwrap_or(node);
        // The shell opens them for the last command alone, though they are
        // held on the whole list. So a redirect on an earlier command of it is
        // not one they are narrower than.
        let opened_on = (body == RedirectedBody::LastOfChain).then_some(placed);
        let held = HeldOn {
            on,
            opened_on,
            redirected,
            own,
        };
        // They are noted after the list is read. One on a right side of `&&`
        // or `||` may still not run.
        let skippable = body_node.is_some_and(ends_on_right_side);
        self.with_branches(usize::from(skippable), |walker| {
            for part in after {
                walker.hold_redirect(part, &held);
            }
        });
    }

    /// Gives the statement's body what the redirect `part` opens, feeds and
    /// holds.
    ///
    /// The `held` value tells what it is held on.
    fn hold_redirect(&mut self, part: PartUnits<'_>, held: &HeldOn<'_>) {
        let PartUnits {
            node: child,
            inside,
        } = part;
        if let Some((target, flow)) = self.file_redirect(child) {
            let file = self.file_word(child);
            let written = RedirectForm {
                placed: held.opened_on.clone(),
                ..self.written(child, held.on)
            };
            self.split
                .redirect_on(held.redirected.clone(), target, flow, file, written);
        } else if let Some(text) = self.fed_text(child) {
            self.split.feed(held.own.clone(), text);
        }
        if self.opens_no_file(child) {
            let written = RedirectForm {
                placed: held.opened_on.clone(),
                ..self.written(child, held.on)
            };
            self.split.opens_text(held.redirected.clone(), written);
        }
        if let Some(text) = self.fed_literal(child) {
            self.split.note_text_fed(held.own.clone(), text);
        }
        for inside in inside {
            self.split.nest(held.own.clone(), inside);
        }
    }
}

/// What the redirects of a statement are held on, by
/// [`PosixWalker::hold_redirects`].
struct HeldOn<'n> {
    /// The command the redirects are on.
    on: Node<'n>,
    /// The units the shell opens them before, for the last command of a
    /// chain alone.
    opened_on: Option<Range<usize>>,
    /// The units a file redirected onto the body is on.
    redirected: Range<usize>,
    /// The units the body made.
    own: Range<usize>,
}
