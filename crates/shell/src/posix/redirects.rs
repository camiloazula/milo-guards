//! Redirects: what a redirect opens, reads or writes, where its descriptor
//! points, and the here-documents and here-strings that feed a command.

use std::ops::Range;

use tree_sitter::Node;

use super::cuts::{cut_chain, is_descriptor, lost_in};
use super::join::backtick_codes;
use super::lists::{last_simple, list_ids, piped_heredoc, plain};
use super::words::{heredoc_fed, literal_tilde, literal_user_tilde, runs_command};
use super::{Walker, DOWNLOADED_INPUT};
use crate::unit::{self, Arg, OpensFrom, Split, Stage, Unit, Written};
use crate::{Rule, Shell};

/// The words after the file of a redirect on a statement (`rm 2>/dev/null
/// -rf ~`, `command >out rm -rf ~`): the grammar reads every word after the
/// operator as one more file, and the shell only the first, so the rest are
/// arguments of the command the redirect is on, after the ones before it.
pub(super) struct Lost {
    /// The node id of that command: the statement's body, or the last
    /// command of the list, pipeline or negation it is.
    pub(super) command: usize,
    /// The node ids of the redirects the words were taken from.
    pub(super) redirects: Vec<usize>,
    pub(super) words: Vec<Arg>,
    /// Where each of `words` is in the text.
    pub(super) ranges: Vec<Range<usize>>,
    /// Whether one of the words had a `(D)` glob qualifier.
    pub(super) qualified: bool,
}

/// The redirects of a statement whose body is a command: the node id of
/// that command, what redirects its input, and where the redirects start.
pub(super) struct Redirected {
    pub(super) body: usize,
    inputs: Vec<Option<Arg>>,
    pub(super) from: usize,
    /// Where the statement is: its command's words, with the redirects.
    pub(super) range: Range<usize>,
}

impl Walker<'_> {
    /// What redirects the input of the command at `node`: a here-document or
    /// here-string gives its text, and any other redirect of the input (a
    /// file, a second one) an unknown, since which one the program reads is
    /// not worth working out. The byte where the redirects start comes too.
    /// `None` when the input is not redirected, or the command is part of a
    /// pipeline, where the tree does not say which command a here-document
    /// is for.
    pub(super) fn input(&self, node: Node<'_>) -> Option<(Arg, usize)> {
        // A here-string is a redirect of the command itself; the others are
        // the redirected statement's, whose body the command is.
        let mut inputs = Vec::new();
        let mut from = usize::MAX;
        let mut cursor = node.walk();
        for redirect in node.children_by_field_name("redirect", &mut cursor) {
            from = from.min(redirect.start_byte());
            self.inputs(redirect, &mut inputs);
        }
        if let Some(redirected) = self.redirected.as_ref().filter(|r| r.body == node.id()) {
            inputs.extend(redirected.inputs.iter().cloned());
            from = from.min(redirected.from);
        }
        let input = match inputs.len() {
            0 => return None,
            1 => inputs.pop().flatten(),
            _ => None,
        };
        Some((
            input.unwrap_or_else(|| Arg::Unknown("<input>".to_string())),
            from,
        ))
    }

    /// What the redirects of a redirected statement are for its body, when
    /// the body is a command; asking the tree for a node's parent walks it
    /// from the top, which a long line would pay for at each command.
    pub(super) fn redirects(&self, statement: Node<'_>) -> Option<Redirected> {
        let body = statement
            .child_by_field_name("body")
            .filter(|body| body.kind() == "command")?;
        let mut inputs = Vec::new();
        let mut from = usize::MAX;
        let mut cursor = statement.walk();
        for redirect in statement.children_by_field_name("redirect", &mut cursor) {
            from = from.min(redirect.start_byte());
            self.inputs(redirect, &mut inputs);
        }
        Some(Redirected {
            body: body.id(),
            inputs,
            from,
            range: statement.byte_range(),
        })
    }

    /// The `NAME` of `word`, an argument, when it is a `{NAME}` (one word to
    /// the grammar, or a concatenation) stuck to the redirect operator after
    /// it (`exec {fd}>out`, `exec {fd}>&-`): bash opens a descriptor and puts
    /// its number in `NAME`.
    pub(super) fn names_descriptor(&self, word: Node<'_>) -> Option<String> {
        let text = unit::text(&word, self.source);
        text.strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
            .filter(|name| {
                name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
            .filter(|_| {
                self.source
                    .get(word.end_byte()..)
                    .is_some_and(|rest| rest.starts_with(['<', '>']))
            })
            .map(str::to_string)
    }

    /// The words the grammar took for more files of the redirects of
    /// `statement` (see [`Lost`]), with the command they are arguments of.
    /// `None` when there are none, or when the statement's body is a group,
    /// a loop, a branch or a subshell, which takes no arguments: the
    /// redirects are then unreadable (see the `file_redirect` arm of
    /// [`Self::node`]).
    pub(super) fn lost_words(&self, statement: Node<'_>) -> Option<Lost> {
        let mut redirects = Vec::new();
        let mut nodes = Vec::new();
        let mut dashes = Vec::new();
        let mut cursor = statement.walk();
        for redirect in statement.children_by_field_name("redirect", &mut cursor) {
            // The redirects the grammar holds inside a here-document's
            // (`cat <<EOF > out -n`) are the command's too.
            let mut inner = redirect.walk();
            let held: Vec<Node<'_>> = if redirect.kind() == "heredoc_redirect" {
                redirect
                    .children_by_field_name("redirect", &mut inner)
                    .collect()
            } else {
                Vec::new()
            };
            for redirect in std::iter::once(redirect).chain(held) {
                // A redirect the grammar reads differently from the shell
                // leaves the words unread: it is left to `lost_unread`.
                if self.unreadable_number(redirect) {
                    continue;
                }
                let dropped = self.dashes(redirect).unwrap_or_default().to_vec();
                let lost = lost_in(redirect, self.source);
                if lost.is_empty() && dropped.is_empty() {
                    continue;
                }
                redirects.push(redirect.id());
                nodes.extend(lost);
                // The `-` words the grammar dropped are put back, each in
                // its place.
                dashes.extend(dropped);
            }
        }
        if redirects.is_empty() {
            return None;
        }
        nodes.sort_by_key(Node::start_byte);
        let qualified = nodes.iter().any(|word| self.qualified(*word));
        let mut found: Vec<(Range<usize>, Arg)> = nodes
            .iter()
            .map(|word| (word.byte_range(), self.arg(*word)))
            .chain(
                dashes
                    .into_iter()
                    .map(|range| (range, Arg::Known("-".to_string()))),
            )
            .collect();
        found.sort_by_key(|(range, _)| range.start);
        let (ranges, words): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        let body = statement.child_by_field_name("body")?;
        let command = if body.kind() == "command" {
            body
        } else {
            last_simple(body)?
        };
        Some(Lost {
            command: command.id(),
            redirects,
            words,
            ranges,
            qualified,
        })
    }

    /// The redirects of the input at `redirect`, also the ones the tree
    /// nests inside a here-document: each is its text when it is one, and
    /// `None` when the program reads something else.
    fn inputs(&self, redirect: Node<'_>, inputs: &mut Vec<Option<Arg>>) {
        let on_input = match redirect.child_by_field_name("descriptor") {
            Some(descriptor) => unit::text(&descriptor, self.source) == "0",
            None => self
                .adjacent_descriptor(redirect)
                .is_none_or(|number| number == 0),
        };
        let mut cursor = redirect.walk();
        match redirect.kind() {
            "heredoc_redirect" => {
                if on_input {
                    inputs.push(self.heredoc(redirect));
                }
                for child in redirect.named_children(&mut cursor) {
                    if matches!(child.kind(), "file_redirect" | "herestring_redirect") {
                        self.inputs(child, inputs);
                    }
                }
            }
            "herestring_redirect" if on_input => {
                let text = redirect
                    .named_children(&mut cursor)
                    .find(|child| child.kind() != "file_descriptor");
                inputs.push(text.and_then(|text| match self.arg(text) {
                    Arg::Known(text) => Some(Arg::Known(format!("{text}\n"))),
                    _ => None,
                }));
            }
            "file_redirect" if on_input => {
                let operator = redirect
                    .children(&mut cursor)
                    .find(|child| !child.is_named())
                    .map(|child| unit::text(&child, self.source));
                if operator.is_some_and(|operator| operator.starts_with('<')) {
                    let downloads = redirect
                        .child_by_field_name("destination")
                        .filter(|to| to.kind() == "process_substitution")
                        .is_some_and(|to| self.downloads(to));
                    inputs.push(downloads.then(|| Arg::Unknown(DOWNLOADED_INPUT.to_string())));
                }
            }
            _ => {}
        }
    }

    /// The text of a here-document, when it is plain text: the delimiter is
    /// quoted, or the body has nothing the shell would expand. `<<-` takes
    /// the tabs off the front of each line.
    fn heredoc(&self, redirect: Node<'_>) -> Option<Arg> {
        let mut cursor = redirect.walk();
        let children: Vec<Node<'_>> = redirect.named_children(&mut cursor).collect();
        let start = children
            .iter()
            .find(|child| child.kind() == "heredoc_start")?;
        let body = children
            .iter()
            .find(|child| child.kind() == "heredoc_body")?;
        let delimiter = unit::text(start, self.source);
        let body = unit::text(body, self.source);
        let quoted = delimiter.contains(['\'', '"', '\\']);
        if !quoted && body.contains(['$', '`', '\\']) {
            return None;
        }
        let strips = redirect
            .children(&mut cursor)
            .any(|child| !child.is_named() && unit::text(&child, self.source) == "<<-");
        let text = if strips {
            body.lines()
                .map(|line| line.trim_start_matches('\t'))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            body.to_string()
        };
        Some(Arg::Known(text))
    }

    /// Walk `redirect`, a redirect of a file on a command whose own units are
    /// `own`. The shell opens the file before the command runs, so when the
    /// command moves the line (`cd sub < f`) the file is read from the folder
    /// the command starts in, not the one it goes to.
    pub(super) fn walk_redirect(
        &mut self,
        redirect: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        own: Range<usize>,
    ) {
        let by_folder = self.opens_by_folder(redirect);
        let from = self.split.starts_in(own, by_folder);
        self.walk_redirect_from(redirect, stage, level, from);
    }

    /// Walk `redirect`, a redirect of a file that the shell opens from the
    /// folder `from` says.
    pub(super) fn walk_redirect_from(
        &mut self,
        redirect: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        from: OpensFrom,
    ) {
        let outer = self.split.open_from(from);
        self.walk(redirect, stage, level + 1);
        self.split.open_from(outer);
    }

    /// The backtick substitutions in the body of an unquoted here-document,
    /// which the shell runs as it does a `$(…)` and the grammar does not read:
    /// each is read as a script of its own. What cannot be read is
    /// `Unreadable`: a backtick that never closes, one in a part the grammar
    /// read itself (`${x:-`…`}`), and one in a here-document that sits in a
    /// backtick substitution, where the outer one takes a backslash off first
    /// and the body is not what it looks like.
    fn heredoc_backticks(&mut self, redirect: Node<'_>) {
        let mut cursor = redirect.walk();
        let parts: Vec<Node<'_>> = redirect.children(&mut cursor).collect();
        let quoted = parts.iter().any(|part| {
            part.kind() == "heredoc_start"
                && unit::text(part, self.source).contains(['\'', '"', '\\'])
        });
        let strips = parts
            .iter()
            .any(|part| !part.is_named() && unit::text(part, self.source) == "<<-");
        let Some(body) = parts.iter().find(|part| part.kind() == "heredoc_body") else {
            return;
        };
        if quoted {
            return;
        }
        // The grammar ends a backtick substitution at the first backtick, one
        // a backslash escapes too, so what it holds around an unquoted
        // here-document is not what the shell reads.
        let mut escaped = false;
        let mut within = redirect.parent();
        while let Some(parent) = within {
            escaped |= parent.kind() == "command_substitution"
                && unit::text(&parent, self.source).starts_with('`')
                && unit::text(&parent, self.source).contains("\\`");
            within = parent.parent();
        }
        let text = unit::text(body, self.source);
        if !escaped && !text.contains('`') {
            return;
        }
        let from = body.start_byte();
        let mut cursor = body.walk();
        let mut skip = Vec::new();
        let mut inner = escaped;
        for part in body.named_children(&mut cursor) {
            // The body's plain text between expansions is a part of the tree
            // too, but not one the grammar read: `backtick_codes` scans it.
            if matches!(part.kind(), "heredoc_content" | "heredoc_end") {
                continue;
            }
            let range =
                part.start_byte().saturating_sub(from)..part.end_byte().saturating_sub(from);
            inner |= part.kind() != "command_substitution"
                && unit::text(&part, self.source).contains('`');
            skip.push(range);
        }
        let codes = if inner {
            None
        } else {
            backtick_codes(text, &skip, strips)
        };
        let Some(codes) = codes else {
            self.split.problem(
                Rule::Unreadable,
                "has a backtick in a here-document that cannot be read",
                None,
            );
            return;
        };
        for code in codes {
            unit::script(self.split, &code, Shell::Posix, self.depth + 1);
        }
    }

    /// A here-document's redirect. The grammar holds the redirects written
    /// after its start (`<<EOF < f`) inside it: when `from` says where the
    /// statement it belongs to opens its redirects from, they are placed like
    /// any redirect of that statement.
    pub(super) fn walk_heredoc(
        &mut self,
        node: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        from: Option<OpensFrom>,
    ) {
        self.lost_unread(node);
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        self.heredoc_backticks(node);
        for (at, child) in children.iter().enumerate() {
            if !child.is_named() {
                continue;
            }
            match &from {
                Some(from) if child.kind() == "file_redirect" => {
                    self.walk_redirect_from(*child, stage, level, from.clone());
                }
                _ => {
                    let background = children.get(at + 1).is_some_and(|next| next.kind() == "&");
                    self.walk_in(*child, stage, level + 1, background);
                }
            }
        }
    }

    /// A statement with redirects: they belong to its body, whose input and
    /// output they are, and what runs in a here-document is handed to it.
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    pub(super) fn redirected(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let body_node = node.child_by_field_name("body");
        let body = body_node.map(|body| body.id());
        let simple = body_node.is_some_and(|body| body.kind() == "command");
        // A redirect after a list, a pipeline or a negation is on its last
        // command: `a && cd sub < f` opens `f` from where the `cd` starts.
        let last = body_node.and_then(last_simple);
        let chained = last.is_some();
        let mut cursor = node.walk();
        let all: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // In `cat <<EOF | nc host 1` the grammar holds the rest of the
        // pipeline in the here-document's redirect: the body is its first
        // stage. It starts its own pipeline whatever stage the statement is
        // in, as a `pipeline` node does inside a group that is a stage.
        let pipeline = all
            .iter()
            .any(|child| piped_heredoc(*child))
            .then(|| self.split.pipeline(stage));
        let mut own = 0..0;
        // Where the line is, and how many `cd`s it has read, before the body
        // runs: a group's, loop's or branch's redirects are opened there.
        let here = self.split.opens_here();
        let moved_before = self.split.moved_so_far();
        let moves_before = self.split.moves_so_far();
        // The units the redirects are opened before: a plain command's own,
        // or the last command of a list, pipeline or negation.
        let mut placed = 0..0;
        // Where the line is just before the last command of a list that ends
        // in a group, a loop, a branch or a subshell: the shell opens a
        // redirect on it there, after the commands before it ran.
        let mut tail = None;
        let mut after = Vec::new();
        // The stages the body takes in that pipeline: the here-document's
        // own come after them.
        let mut next = 1;
        for child in &all {
            let first = self.split.units.len();
            if Some(child.id()) == body {
                let outer_lists = std::mem::replace(
                    &mut self.tail_of,
                    if chained {
                        Vec::new()
                    } else {
                        list_ids(*child)
                    },
                );
                let outer_tail = self.tail.take();
                match pipeline {
                    // `echo hi | cat .env <<EOF | nc host 1`: the body is
                    // itself a pipeline, whose stages come first.
                    Some(pipeline) if child.kind() == "pipeline" => {
                        next = self.pipeline_in(*child, pipeline, 0, level + 1);
                    }
                    Some(pipeline) => {
                        self.walk(*child, Some(Stage { pipeline, index: 0 }), level + 1);
                    }
                    None => self.walk(*child, stage, level + 1),
                }
                self.tail_of = outer_lists;
                tail = std::mem::replace(&mut self.tail, outer_tail);
                own = first..self.split.units.len();
                if chained {
                    placed = self.last_command.clone();
                }
            } else if let (Some(pipeline), true) = (pipeline, piped_heredoc(*child)) {
                let mover = if simple {
                    own.clone()
                } else if chained {
                    placed.clone()
                } else {
                    0..0
                };
                // What the redirect's own parts run is handed to the body,
                // and what the rest of the pipeline runs is not.
                // They are expanded before the body runs, from where it
                // starts; the rest of the pipeline runs where it runs.
                let mut inside = Vec::new();
                let first = self.split.units.len();
                self.split.enter_start(&mover, false);
                self.heredoc_backticks(*child);
                self.split.leave_start();
                inside.push(first..self.split.units.len());
                let mut cursor = child.walk();
                for part in child.named_children(&mut cursor) {
                    let first = self.split.units.len();
                    if part.kind() == "pipeline" {
                        self.pipeline_in(part, pipeline, next, level + 1);
                    } else {
                        self.split.enter_start(&mover, plain(part));
                        self.walk(part, None, level + 1);
                        self.split.leave_start();
                        inside.push(first..self.split.units.len());
                    }
                }
                after.push((*child, inside));
            } else {
                // The command the redirect is on, when it is one: a plain
                // command's own units, or the last command of a list,
                // pipeline or negation.
                let mover = if simple {
                    own.clone()
                } else if chained {
                    placed.clone()
                } else {
                    0..0
                };
                let redirects = matches!(child.kind(), "file_redirect" | "heredoc_redirect");
                // The shell opens a redirect before the body runs: from the
                // folder the command starts in, the last command of a list,
                // pipeline or negation, or, for a group, a loop or a branch,
                // the folder the line is in before any of it runs.
                // A call to a function that moves the line matters only to a
                // redirect that names a file by folder.
                let by_folder = redirects && self.opens_by_folder(*child);
                let compound = !simple && !chained;
                let opens_by = |split: &mut Split, by_folder: bool| {
                    if simple {
                        split.starts_in(own.clone(), by_folder)
                    } else if chained {
                        split.starts_in(placed.clone(), by_folder)
                    } else if let Some(tail) = &tail {
                        // The last command of a list: after the earlier ones.
                        split.opens_before(
                            tail.here.clone(),
                            tail.now.clone(),
                            tail.first..own.end,
                            tail.moved,
                            tail.moves,
                            by_folder,
                        )
                    } else {
                        split.opens_before(
                            here.clone(),
                            OpensFrom::Line,
                            own.clone(),
                            moved_before,
                            moves_before,
                            by_folder,
                        )
                    }
                };
                let opens = if redirects {
                    opens_by(self.split, by_folder)
                } else {
                    OpensFrom::Line
                };
                // What the redirect expands (`<<< "$(cat f)"`, a
                // here-document's body) is expanded before the command it is
                // on runs, so from where it starts when it moves the line;
                // on a group, a loop or a branch, from where the redirect
                // opens its file, before the body runs, wherever the body
                // left the line (any folder a function it calls may start
                // in too).
                let expanded = (compound
                    && !plain(*child)
                    && matches!(child.kind(), "herestring_redirect" | "heredoc_redirect"))
                .then(|| opens_by(self.split, true));
                match &expanded {
                    Some(from) => self.split.enter_from(from),
                    None => self.split.enter_start(&mover, plain(*child)),
                }
                if child.kind() == "file_redirect" {
                    self.walk_redirect_from(*child, stage, level, opens);
                } else if child.kind() == "heredoc_redirect" {
                    self.walk_heredoc(*child, stage, level, Some(opens));
                } else {
                    self.walk(*child, stage, level + 1);
                }
                if expanded.is_some() {
                    self.split.leave_from();
                } else {
                    self.split.leave_start();
                }
                let whole = first..self.split.units.len();
                after.push((*child, std::iter::once(whole).collect()));
            }
        }
        // A file redirected onto a list that ends in a group, a loop, a
        // branch or a subshell is the last command's, not the earlier ones'.
        let redirected = tail
            .as_ref()
            .map_or_else(|| own.clone(), |tail| tail.first..own.end);
        // What the redirects are on: the command, when it is a plain one or
        // the last of a list, pipeline or negation, so that they and the
        // redirects written in the command (`3< a cmd 3< b`) are on one
        // command, which the shell applies left to right.
        let on = last
            .or_else(|| body_node.filter(|_| simple))
            .unwrap_or(node);
        // The shell opens them for the last command alone, though they are
        // held on the whole list: a redirect on an earlier command of it is
        // not one they are narrower than.
        let opened_on = chained.then_some(placed);
        for (child, inside) in after {
            if let Some((target, input)) = self.file_redirect(child) {
                let file = self.file_word(child);
                let written = Written {
                    placed: opened_on.clone(),
                    ..self.written(child, on)
                };
                self.split
                    .redirect_on(redirected.clone(), target, input, file, written);
            } else if let Some(text) = self.fed_text(child) {
                self.split.feed(own.clone(), text);
            }
            if self.opens_no_file(child) {
                let written = Written {
                    placed: opened_on.clone(),
                    ..self.written(child, on)
                };
                self.split.opens_text(redirected.clone(), written);
            }
            if let Some(text) = self.fed_literal(child) {
                self.split.text_fed(own.clone(), text);
            }
            for inside in inside {
                self.split.nest(own.clone(), inside);
            }
        }
    }

    /// The word kept for the file of `redirect` (see [`Walker::files`]).
    pub(super) fn file_word(&self, redirect: Node<'_>) -> Option<usize> {
        let destination = redirect.child_by_field_name("destination")?;
        self.files.get(&destination.id()).copied()
    }

    /// How `redirect` is written on `node`, the command, group or loop it
    /// is on.
    pub(super) fn written(&self, redirect: Node<'_>, node: Node<'_>) -> Written {
        Written {
            descriptor: self.descriptor(redirect),
            width: node.end_byte().saturating_sub(node.start_byte()),
            from: self.opened.get(&redirect.id()).cloned().unwrap_or_default(),
            placed: None,
        }
    }

    /// The number of the descriptor a redirect is written on (`3` in `3<
    /// file`), or the one its operator copies or closes when it writes none
    /// (`<&4` is the input's, `>&4` the output's); `None` when it names
    /// none, or a name (`{fd}`).
    fn descriptor(&self, redirect: Node<'_>) -> Option<u64> {
        let Some(descriptor) = redirect.child_by_field_name("descriptor") else {
            // The number the grammar left to the word before it (see
            // [`names_redirect`]).
            if let Some(number) = self.adjacent_descriptor(redirect) {
                return Some(number);
            }
            let mut cursor = redirect.walk();
            let operator = redirect
                .children(&mut cursor)
                .find(|child| !child.is_named())
                .map(|child| unit::text(&child, self.source));
            return match operator {
                Some("<&" | "<&-") => Some(0),
                Some(">&" | ">&-") => Some(1),
                _ => None,
            };
        };
        // A number too long to be one is a descriptor nobody has opened.
        Some(
            unit::text(&descriptor, self.source)
                .parse()
                .unwrap_or(u64::MAX),
        )
    }

    /// The number written right against `redirect`, with a blank or nothing
    /// before it, when the grammar did not read it as the redirect's
    /// descriptor (it took it for a word of the redirect before, or of the
    /// command): `0` in `bash 3< x.sh 0<&3`, which the shell reads as its
    /// descriptor.
    fn adjacent_descriptor(&self, redirect: Node<'_>) -> Option<u64> {
        let before = self.source.get(..redirect.start_byte())?;
        let rest = before.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = &before[rest.len()..];
        // A number an `int` does not hold is a word, not a descriptor.
        (is_descriptor(digits) && rest.chars().next_back().is_none_or(char::is_whitespace))
            .then(|| digits.parse().ok())
            .flatten()
    }

    /// Whether `node` is a redirect that opens a descriptor on no file the
    /// line names: a here-string or a here-document, and a copy or a close
    /// of another descriptor (`3<&4`, `3<&-`), which the shell applies to the
    /// descriptor as it does a file, in the order the redirects are written.
    pub(super) fn opens_no_file(&self, node: Node<'_>) -> bool {
        match node.kind() {
            "herestring_redirect" | "heredoc_redirect" => true,
            "file_redirect" => self.file_redirect(node).is_none(),
            _ => false,
        }
    }

    /// The file a redirect names, and whether it feeds input (`<`) rather
    /// than taking output; `None` for any other node, or a descriptor.
    pub(super) fn file_redirect(&self, node: Node<'_>) -> Option<(Arg, bool)> {
        if node.kind() != "file_redirect" {
            return None;
        }
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        if operator == Some("<&") {
            return None;
        }
        let destination = node.child_by_field_name("destination")?;
        Some((self.arg(destination), matches!(operator, Some("<" | "<>"))))
    }

    /// The text a here-string or an unquoted here-document feeds when it
    /// holds an expansion, as the source writes it: `<<< "$k"`, `<<EOF` with
    /// `$k` in its body. What a substitution in it runs is a unit of its own.
    pub(super) fn fed_text(&self, node: Node<'_>) -> Option<Arg> {
        let mut cursor = node.walk();
        let text = match node.kind() {
            "herestring_redirect" => {
                let arg = self.arg(node.named_children(&mut cursor).next()?);
                return arg.is_unknown().then_some(arg);
            }
            "heredoc_redirect" => {
                let body = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "heredoc_body")?;
                let mut cursor = body.walk();
                body.named_children(&mut cursor)
                    .filter(|part| matches!(part.kind(), "simple_expansion" | "expansion"))
                    .map(|part| unit::text(&part, self.source))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            _ => return None,
        };
        (!text.is_empty()).then_some(Arg::Unknown(text))
    }

    /// The text a here-string or a here-document feeds, as written, whether
    /// or not it holds an expansion (a template when it does): the
    /// statements a database client reads from its input.
    pub(super) fn fed_literal(&self, node: Node<'_>) -> Option<Arg> {
        let mut cursor = node.walk();
        match node.kind() {
            "herestring_redirect" => Some(self.arg(node.named_children(&mut cursor).next()?)),
            "heredoc_redirect" => {
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                let kind = |kind: &str| children.iter().find(|child| child.kind() == kind);
                let body = kind("heredoc_body");
                let opened = kind("heredoc_start").map(|start| start.end_position().row);
                // A first line that starts with a backslash is read as
                // arguments of the redirect, not as the start of the body;
                // the body is what is on the lines after the one that
                // opens it.
                let mut arguments = node.walk();
                let lost: Vec<Node<'_>> = node
                    .children_by_field_name("argument", &mut arguments)
                    .filter(|argument| {
                        opened.is_some_and(|row| argument.start_position().row > row)
                    })
                    .collect();
                let from = lost
                    .iter()
                    .map(Node::start_byte)
                    .chain(body.map(Node::start_byte))
                    .min();
                let end = kind("heredoc_end")
                    .map(Node::start_byte)
                    .or_else(|| body.map(Node::end_byte));
                let (Some(from), Some(end)) = (from, end) else {
                    return Some(Arg::Known(String::new()));
                };
                // From the start of its line.
                let from = self
                    .source
                    .get(..from)
                    .and_then(|before| before.rfind('\n'))
                    .map_or(0, |newline| newline + 1);
                let raw = self.source.get(from..end).unwrap_or_default();
                // The delimiter is quoted when any part of it is: `'EOF'`,
                // `"EOF"`, `\EOF`.
                let quoted = kind("heredoc_start").is_some_and(|start| {
                    unit::text(start, self.source).contains(['\'', '"', '\\'])
                });
                let strips = node
                    .children(&mut cursor)
                    .find(|child| !child.is_named())
                    .is_some_and(|operator| unit::text(&operator, self.source) == "<<-");
                // Whether an expansion in the body runs a command, as the
                // grammar reads it: a quoted delimiter expands nothing.
                let runs = !quoted && lost.iter().copied().chain(body.copied()).any(runs_command);
                Some(heredoc_fed(raw, strips, quoted, runs))
            }
            _ => None,
        }
    }

    /// A redirect that writes: `>`, `>>`, `&>`, `>|`, `<>`, and `>&` to a
    /// file rather than a descriptor.
    pub(super) fn redirect(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        let Some(destination) = node.child_by_field_name("destination") else {
            return;
        };
        let target = literal_user_tilde(self.arg(destination), destination, self.source);
        // `bash /dev/fd/3 3< <(curl -s https://x)`: a process substitution
        // whose commands download, opened on a descriptor a shell runs, is
        // a download.
        if destination.kind() == "process_substitution" && self.downloads(destination) {
            self.split
                .downloads
                .insert(unit::text(&destination, self.source).to_string());
        }
        let (_, end) = cut_chain(destination, self.source);
        let file = self.spot(destination.start_byte()..end, &target, true);
        if let Some(file) = file {
            self.files.insert(destination.id(), file);
        }
        // A file opened on a descriptor by number is read from where the
        // shell opens it, which a group's redirect does before its commands
        // move the line.
        if operator.is_some_and(|operator| matches!(operator, "<" | "<>"))
            && self.descriptor(node).is_some()
        {
            let dirs = self.split.opening_dirs();
            self.opened.insert(node.id(), dirs);
        }
        let before = self.split.qualify(self.qualified(destination));
        // `effect` judges where a read comes from: bash opens
        // `/dev/tcp/HOST/PORT` itself, so a read from it is a connection.
        // zsh with `extendedglob` on opens what its reading of the word
        // matches; bash, the word as written: both are judged. A quoted `~`
        // is judged both ways too (see `literal_tilde`).
        let reading = self
            .zsh_reading(destination)
            .or_else(|| literal_tilde(&target, destination, self.source).map(|arg| vec![arg]))
            .unwrap_or_default();
        if operator == Some("<") {
            self.split.read_at(Shell::Posix, target.clone(), file);
            for reading in &reading {
                self.split.read(Shell::Posix, reading.clone());
            }
        }
        let writes = match operator {
            Some(">" | ">>" | "&>" | "&>>" | ">|" | "<>") => true,
            Some(">&" | "&>&") => !target
                .known()
                .is_some_and(|text| text == "-" || text.chars().all(|c| c.is_ascii_digit())),
            _ => false,
        };
        if writes {
            // The file as the values the line gives its variables make it.
            let named = Unit::new(
                Shell::Posix,
                Arg::Known(String::new()),
                vec![target.clone()],
                None,
            );
            let valued = self.split.valued_units(&named);
            self.split.write_at(Shell::Posix, target, file);
            for reading in reading {
                self.split.write(Shell::Posix, reading);
            }
            for copy in valued {
                if let Some(each) = copy.args.into_iter().next() {
                    self.split.write(Shell::Posix, each);
                }
            }
        }
        self.split.restore_qualified(before);
    }
}
