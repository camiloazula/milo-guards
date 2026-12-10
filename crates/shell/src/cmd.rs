//! Splitting a Windows command prompt line (`cmd.exe`) with
//! tree-sitter-batch.

use std::ops::Range;

use tree_sitter::Node;

use crate::launch;
use crate::path;
use crate::powershell::native;
use crate::startup;
use crate::unit::{self, Arg, OpensFrom, Split, Stage, Unit};
use crate::{Rule, Shell};

mod percent;

pub(crate) use percent::extensions_off;

pub(crate) fn split(split: &mut Split, text: &str, depth: usize) {
    // The grammar ends every statement at a line break.
    let ended = if text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}\n")
    };
    if split.placing.is_some() {
        split.begin_text(text, &[(&ended, ended_at(text, &ended))]);
    }
    read(split, &ended, depth);
    split.end_text();
}

/// The edit that put a line break at the end of `text`, to make `ended`.
fn ended_at(text: &str, ended: &str) -> Vec<crate::located::Edit> {
    if ended.len() > text.len() {
        vec![crate::located::Edit {
            old: text.len()..text.len(),
            new: text.len()..ended.len(),
        }]
    } else {
        Vec::new()
    }
}

/// Read `text`, a cmd line that ends with a line break, into `split`.
fn read(split: &mut Split, text: &str, depth: usize) {
    let language = tree_sitter_batch::LANGUAGE.into();
    // cmd reads `^"` outside quotes as a quote character that opens no
    // quoted text, and the grammar as a quote that does: `echo ^" & echo
    // x & echo ^"` is three commands to cmd and one `echo` to the grammar.
    // So the grammar is handed the text with each such quote written as a
    // letter, the same length, and the words are read from the text as
    // written, where the program gets its `"`.
    let dynamic = !split.extensions_off;
    let phase = percent::read(text, &[], dynamic);
    let itself = match (dynamic, phase.extensions) {
        (false, _) => Itself::Undefined,
        (true, false) => Itself::Defined,
        (true, true) => Itself::BothWays,
    };
    let parsed = escaped_quotes_as_letters(text, &phase, true);
    let Some(tree) = unit::parse(split, &parsed, &language, unit::Recovery::Cheap) else {
        return;
    };
    split.note_grammar(depth, &tree);
    split.text_read(!tree.root_node().has_error());
    assigned(split, tree.root_node(), text);
    phase_problems(split, &phase);
    let mut walker = Walker {
        source: text,
        depth,
        uncertain: phase.uncertain,
        itself,
        input: false,
        tail: false,
        blocks: 0,
        block_head: None,
        loops: Vec::new(),
        redirected: None,
        split,
    };
    walker.walk(tree.root_node(), None, 0);
    walker.close_loops();
    walker.read_other_ways(
        tree.root_node(),
        text,
        &phase,
        tree.root_node().has_error(),
        0,
    );
}

/// Say what a first phase read of the text leaves open: a `%…%` whose value
/// is only known when the line runs may bring a quote or an operator in, or
/// start the next pair elsewhere, so the quotes and operators the line reads
/// are not the ones it shows; and a caret and a line break before another
/// line break escape the second, which cmd may read as part of a word.
fn phase_problems(split: &mut Split, phase: &percent::Phase) {
    if phase.uncertain {
        split.problem(
            Rule::Unknown,
            "holds a variable that may bring a quote or an operator only known when it runs",
            None,
        );
    }
    if phase.escaped_break {
        split.problem(
            Rule::Unknown,
            "has a caret and a line break join to another line break, which cmd may read as part of a word",
            None,
        );
    }
}

/// `text` with each `"` that a `^` escapes outside double quotes (`phase`,
/// as [`percent::read`] read them) written as `x`: cmd takes that quote
/// for a character and opens no quoted text with it, so the `&`, `|` and
/// redirects after it still split the line. A `^^` is a caret, so the quote
/// after it is a quote. A caret before a line break joins the next line and
/// escapes its first character, so a quote there is a character too, and one
/// before a variable that is nothing escapes the character after it. The
/// line break a caret joins is written as a space, which the grammar reads
/// as a statement that goes on (it ends one at a line break, and a word
/// that ends in the caret before it); the words are read from the text as
/// written, where cmd joins them (see [`touches`]), unless `join` is false,
/// when the line breaks stay. Every byte stays where it was.
fn escaped_quotes_as_letters(text: &str, phase: &percent::Phase, join: bool) -> String {
    let mut changed: Vec<(usize, char)> = phase
        .escaped
        .iter()
        .map(|at| (*at, 'x'))
        .chain(phase.joined.iter().filter(|_| join).map(|at| (*at, ' ')))
        .collect();
    changed.sort_unstable();
    let mut parsed = String::with_capacity(text.len());
    let mut from = 0;
    for (at, letter) in changed {
        parsed.push_str(&text[from..at]);
        parsed.push(letter);
        from = at + 1;
    }
    parsed.push_str(&text[from..]);
    parsed
}

/// `set TEMP=…`: a variable the line sets no longer names its usual place.
fn assigned(split: &mut Split, root: Node<'_>, text: &str) {
    let mut names = Vec::new();
    unit::for_each_node(root, |node| {
        if node.kind() == "variable_name"
            && node
                .parent()
                .is_some_and(|parent| parent.kind() == "variable_assignment")
        {
            names.push(unit::text(&node, text).to_string());
        }
    });
    for name in names {
        split.reassign(&name);
        split.set(&name);
    }
}

/// Whether the variables cmd defines itself (`CD`, `DATE`) are defined, as
/// they are with command extensions on. The line does not say, so a line that
/// reads another way where they are not (see [`Walker::read_other_ways`]) is
/// read both ways, once each, from its top: the texts read again inside it
/// are read as the line is read, and not both ways again each.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Itself {
    /// Defined, and no other reading of the line is made.
    Defined,
    /// Defined, and the line is also read, from its top, with them not.
    BothWays,
    /// Not defined: where the line says so (`/e:off`), or the reading of a
    /// line that is read both ways with them not.
    Undefined,
}

impl Itself {
    /// Whether the variables are defined.
    fn defined(self) -> bool {
        self != Self::Undefined
    }
}

struct Walker<'a> {
    source: &'a str,
    depth: usize,
    /// Whether the text was found to hold a `%…%` whose value may bring a
    /// quote or an operator in, which is already said.
    uncertain: bool,
    /// How the variables cmd defines itself are read in the line this walk
    /// belongs to, and so in every text read again inside it.
    itself: Itself,
    /// Whether the commands being walked have a file redirected onto their
    /// input (`python < x.py`, `(python) < x.py`).
    input: bool,
    /// The `for` loops whose command goes on past where the grammar ends
    /// it, each with the node it ends with (see [`Walker::open_loop`]):
    /// `None` for one that ends with the statement this text was split
    /// from.
    loops: Vec<Option<usize>>,
    /// Whether the text is the rest of a longer statement, split again on
    /// its own (see [`Self::statement`]).
    tail: bool,
    /// How many `( … )` blocks the node being walked is in.
    blocks: usize,
    /// The first statement of the block being walked, when it is in one
    /// block only: the one statement in a block that no line of the block
    /// comes before (see [`Walker::label`]).
    block_head: Option<usize>,
    /// The command a statement with redirects runs (`ssh host < .env`), by
    /// its node id, and where the statement is: for the ranges of the
    /// line's findings, the command is the statement, redirects and all.
    redirected: Option<(usize, Range<usize>)>,
    split: &'a mut Split,
}

impl Walker<'_> {
    fn walk(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if level + self.split.base > unit::MAX_TREE_DEPTH {
            self.split
                .problem(Rule::Unreadable, "nests too deeply to read", None);
            return;
        }
        let above = std::mem::replace(&mut self.split.at, level);
        self.walk_kind(node, stage, level);
        self.split.at = above;
    }

    fn walk_kind(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // The right side of an `&&` after a statement runs when it
        // succeeded, whatever a `cd` before it did (see
        // [`Split::statement`]).
        if matches!(
            node.kind(),
            "pipe_stmt"
                | "cond_exec"
                | "redirect_stmt"
                | "variable_assignment"
                | "for_stmt"
                | "if_stmt"
        ) {
            self.split.statement();
        }
        match node.kind() {
            "cmd" | "call_stmt" => self.command_node(node, stage, level),
            "pipe_stmt" => {
                let pipeline = self.split.pipeline(stage);
                self.pipe_in(node, pipeline, 0, level);
            }
            // The right side of `&&` and `||` may not run, and the right
            // side of `||` runs only when the left failed: a `cd` on the
            // left may not have moved the line.
            "cond_exec" => self.cond_node(node, stage, level),
            // `cmd < f`, `cmd > f`, `< f cmd`: a file redirected onto the
            // command's input feeds the units it runs.
            "redirect_stmt" => self.redirected_node(node, stage, level),
            "redirection" => {
                self.redirect(node);
            }
            "variable_assignment" => {
                self.assignment(node);
                self.children(node, stage, level);
            }
            "comment" => {
                self.joined_line(node, level);
                self.comment(node, level);
            }
            "label" => {
                self.joined_line(node, level);
                self.label(node);
            }
            "parenthesized" => self.block(node, stage, level),
            // `for %%i in (…) do …`: what it does runs once for each item.
            "for_stmt" => self.for_node(node, stage, level),
            // What a condition guards may not run.
            "if_stmt" => {
                self.split.branches += 1;
                self.children(node, stage, level);
                self.split.branches -= 1;
            }
            _ => self.children(node, stage, level),
        }
        while self.loops.last() == Some(&Some(node.id())) {
            self.loops.pop();
            self.end_loop();
        }
    }

    /// A command, or a `call`. An arm of [`Self::walk`], kept out of its frame,
    /// which nests as deep as the tree.
    #[inline(never)]
    fn command_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let range = match &self.redirected {
            Some((id, range)) if *id == node.id() => range.clone(),
            _ => node.byte_range(),
        };
        self.split.enter_command(range);
        if node.kind() == "call_stmt" {
            self.called_set(unit::text(&node, self.source));
        }
        if !self.statement(node, stage, level) {
            self.command(node, stage, level);
            self.children(node, None, level);
        }
        self.split.leave_command();
    }

    /// Commands joined by `&&` and `||`. An arm of [`Self::walk`], kept out of
    /// its frame, which nests as deep as the tree.
    #[inline(never)]
    fn cond_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let list = self.split.list_start();
        let mut at = 0;
        let mut exit = None;
        for child in node.children(&mut cursor) {
            // When the right side of `||` ends cmd (`cd s || exit`),
            // the rest of the line runs only where the left side
            // took it.
            if child.kind() == "||" {
                if stage.is_none()
                    && child
                        .next_named_sibling()
                        .is_some_and(|right| self.exits(right))
                {
                    exit = Some(self.split.exits_after());
                }
                self.split.list_or(&list);
            }
            if !child.is_named() {
                continue;
            }
            // A `cd` on the right side runs only when the left let
            // it: when it did not, the line may still be where that
            // side began, or where the list did.
            if at > 0 {
                let link = self.split.link_start();
                self.walk(child, stage, level + 1);
                self.split.link_end(&list, link);
                if let Some(exit) = exit.take() {
                    self.split.exited(exit);
                }
            } else {
                self.split.list_head(child.kind() == "cond_exec");
                self.walk(child, stage, level + 1);
                self.split.list_head(false);
            }
            at += 1;
        }
        self.split.list_end(list);
    }

    /// A redirected statement. An arm of [`Self::walk`], kept out of its frame,
    /// which nests as deep as the tree.
    #[inline(never)]
    fn redirected_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let mut inputs = Vec::new();
        let mut own: Option<Range<usize>> = None;
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // The one command the statement runs is the statement, for the
        // ranges of the line's findings.
        let mut commands = children
            .iter()
            .filter(|child| child.kind() != "redirection");
        let outer_redirected = self.redirected.take();
        if let (Some(only), None) = (commands.next(), commands.next()) {
            if matches!(only.kind(), "cmd" | "call_stmt") {
                self.redirected = Some((only.id(), node.byte_range()));
            }
        }
        self.split.enter_command(node.byte_range());
        // What the commands read from their input is the file: an
        // interpreter runs it (`python < x.py`).
        let outer = self.input;
        self.input |= children
            .iter()
            .any(|child| child.kind() == "redirection" && self.reads_input(*child));
        for child in children
            .iter()
            .filter(|child| child.kind() != "redirection")
        {
            let first = self.split.units.len();
            self.walk(*child, stage, level + 1);
            let range = first..self.split.units.len();
            own = Some(own.map_or(range.clone(), |own| own.start..range.end));
        }
        self.input = outer;
        // The shell opens a redirect before the command runs, so a
        // command that moves the line (`cd sub > f`) is redirected
        // from the folder it starts in.
        let from = own
            .clone()
            .map_or(OpensFrom::Line, |own| self.split.starts_in(own, true));
        let before = self.split.open_from(from);
        for child in children
            .iter()
            .filter(|child| child.kind() == "redirection")
        {
            inputs.extend(self.redirect(*child));
        }
        self.split.open_from(before);
        if let Some(own) = own {
            for (target, file) in inputs {
                self.split.redirect_at(own.clone(), target, true, file);
            }
        }
        self.split.leave_command();
        self.redirected = outer_redirected;
    }

    /// A `for` loop. An arm of [`Self::walk`], kept out of its frame, which
    /// nests as deep as the tree.
    #[inline(never)]
    fn for_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.repeats += 1;
        self.split.begin_body();
        self.children(node, stage, level);
        self.open_loop(node);
    }

    /// Note that the `for` loop `node` has been read as far as the grammar
    /// takes it. cmd reads the whole rest of the statement after `do` as
    /// its command, past `&`, `&&` and `||` (`for %%i in (1 2) do rd /s /q
    /// build & cd ..` runs the `cd` on each pass), where the grammar ends it
    /// at the first: the loop ends with the list it is the start of, or,
    /// when the text is the rest of a longer statement (see
    /// [`Self::tail`]), with that statement.
    fn open_loop(&mut self, node: Node<'_>) {
        let mut end = None;
        let mut at = node;
        while let Some(parent) = at
            .parent()
            .filter(|parent| matches!(parent.kind(), "command_sep" | "cond_exec"))
        {
            end = Some(parent.id());
            at = parent;
        }
        match end {
            Some(end) => self.loops.push(Some(end)),
            None if self.tail && at.end_byte() + 1 >= self.source.len() => {
                self.loops.push(None);
            }
            None => self.end_loop(),
        }
    }

    /// Note that a `for` loop's command has been read to its end.
    fn end_loop(&mut self) {
        self.split.end_body(None);
        self.split.repeats -= 1;
    }

    /// End every loop still open once the line is read.
    fn close_loops(&mut self) {
        while self.loops.pop().is_some() {
            self.end_loop();
        }
    }

    /// The grammar reads an `if` or a `for` only at the start of a line:
    /// after `&&`, `||` or `|` (`ver && if exist q rd /s /q C:\x`) it is a
    /// command named `if` whose condition and body are its arguments. Nor
    /// does it read a `call`, `if` or `for` spelled with carets (`ca^ll`,
    /// `i^f`), which cmd takes off first, or a `call` that a `call` runs
    /// (`call call rd …`, a `call` of the program `call`). cmd reads each as
    /// the statement it is, so the command's text (from the second `call`,
    /// in the last case) is split again on its own, the carets of its first
    /// word taken off, where the grammar reads it as one; a `,`, `;` or `=`
    /// ends that word as a space does (`ca^ll,rd` is `call rd`). Returns
    /// whether it was. An `if` or a `for` with no carets that already starts the text
    /// it was split from is not split again: the grammar would read it the
    /// same way. The text split again counts against the line's budget of
    /// nested text, so a command that holds another such command, and so
    /// on, cannot make the line be read again and again.
    #[inline(never)]
    fn statement(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) -> bool {
        let call = node.kind() == "call_stmt";
        let Some((word, _)) = parts(node, self.source) else {
            return false;
        };
        let Some(range) = span(&word) else {
            return false;
        };
        // cmd skips the `,`, `;` and `=` before the name and ends it at the
        // first one after, as at a space (see `Self::word`): `ca^ll,,rd` is
        // `call rd`.
        let whole = self.source.get(range.clone()).unwrap_or_default();
        let raw = whole.trim_start_matches(DELIMITERS);
        let (raw, rest) = match find_unquoted(raw, |c| DELIMITERS.contains(&c)) {
            Some(end) => (&raw[..end], raw[end..].trim_start_matches(DELIMITERS)),
            None => (raw, ""),
        };
        let bare = unescape(raw);
        let is =
            |text: &str, names: &[&str]| names.iter().any(|name| name.eq_ignore_ascii_case(text));
        let spelled = !raw.contains('"')
            && if call {
                is(&bare, &["call"])
            } else {
                raw.contains('^') && is(&bare, &["call", "if", "for"])
            };
        let name = word
            .first()
            .filter(|name| name.kind() == "command_name")
            .map(|name| unit::text(name, self.source))
            .unwrap_or_default();
        let later = !call && node.start_byte() != 0 && is(name, &["if", "for"]);
        if !spelled && !later {
            return false;
        }
        let from = if call { range.start } else { node.start_byte() };
        // The text as written, when it is that: what is read again is then
        // placed byte for byte.
        let written = (!spelled)
            .then(|| self.source.get(from..node.end_byte()))
            .flatten();
        let text = if spelled {
            let before = self.source.get(from..range.start).unwrap_or_default();
            let after = self
                .source
                .get(range.end..node.end_byte())
                .unwrap_or_default();
            let rest = if rest.is_empty() {
                String::new()
            } else {
                format!(" {rest}")
            };
            format!("{before}{bare}{rest}{after}\n")
        } else {
            let command = self.source.get(from..node.end_byte()).unwrap_or_default();
            format!("{command}\n")
        };
        let phase = percent::read(&text, &[], self.itself.defined());
        self.read_again(node, &text, written, stage, level, Some(&phase));
        true
    }

    /// Split `text`, the text of `node` as cmd reads it, again on its own,
    /// as the rest of the statement `node` ends. The text split again
    /// counts against the line's budget of nested text. `written` is the
    /// part of the source it is with a line break after, when it is one.
    /// `phase` is how cmd's first phase reads `text`, when the text is not
    /// already as the grammar is handed it (see [`Self::read_text`]).
    fn read_again(
        &mut self,
        node: Node<'_>,
        text: &str,
        written: Option<&str>,
        stage: Option<Stage>,
        level: usize,
        phase: Option<&percent::Phase>,
    ) {
        if !unit::read_again(
            self.split,
            text,
            "reads too many of its commands again to judge",
        ) {
            return;
        }
        // What is not the source as written is placed at the node.
        self.split.enter_command(node.byte_range());
        if self.split.placing.is_some() {
            match written {
                Some(written) => self
                    .split
                    .begin_text(written, &[(text, ended_at(written, text))]),
                None => self.split.begin_text(text, &[]),
            }
        }
        self.read_text(node, text, stage, level, phase);
        self.split.end_text();
        self.split.leave_command();
    }

    /// Read `text` (the text of `node`, which `phase` read, and the grammar
    /// was handed with the lines a caret joins as one) once more where cmd
    /// may read it another way, so what that finds is still found:
    ///
    /// - the grammar cannot read every place a caret and a line break join
    ///   (`^<LF>rd` at the start of a statement is not a word it knows):
    ///   `error` says it could not, and the text is read with the lines
    ///   apart, as it was read before they were joined;
    /// - a caret before a part of a variable that is nothing escapes the
    ///   character after it only where cmd defines the variable, which command
    ///   extensions off (set in the registry, no line shows it) make not so:
    ///   the text is read as it is then.
    fn read_other_ways(
        &mut self,
        node: Node<'_>,
        text: &str,
        phase: &percent::Phase,
        error: bool,
        level: usize,
    ) {
        if error && !phase.joined.is_empty() {
            let apart = escaped_quotes_as_letters(text, phase, false);
            self.read_again(node, &apart, None, None, level, None);
        }
        // The line is read so once, from its top (`level` 0), and each text
        // inside it with it, not again by each text (`BothWays`): else each
        // text read again doubles the readings of those inside it. The
        // reading with the variables not defined (`Undefined`) reads
        // nothing another way, as it has no part of a variable that is
        // nothing.
        if phase.extensions && (level == 0 || self.itself != Itself::BothWays) {
            let off = percent::read(text, &[], false);
            let on = std::mem::replace(&mut self.itself, Itself::Undefined);
            self.read_again(node, text, None, None, level, Some(&off));
            self.itself = on;
        }
    }

    /// [`Self::read_again`], once the text is let be read. The grammar is
    /// handed the text as `phase` reads it, with the quotes a caret escapes
    /// written as letters, when there is one; the words are read from `text`.
    fn read_text(
        &mut self,
        node: Node<'_>,
        text: &str,
        stage: Option<Stage>,
        level: usize,
        phase: Option<&percent::Phase>,
    ) {
        let language = tree_sitter_batch::LANGUAGE.into();
        let parsed = phase.map(|phase| escaped_quotes_as_letters(text, phase, true));
        let parsed = parsed.as_deref().unwrap_or(text);
        if let Some(tree) = unit::parse(self.split, parsed, &language, unit::Recovery::Cheap) {
            self.split.text_read(!tree.root_node().has_error());
            assigned(self.split, tree.root_node(), text);
            if let Some(phase) = phase {
                phase_problems(self.split, phase);
            }
            let mut walker = Walker {
                source: text,
                depth: self.depth,
                uncertain: phase.is_some_and(|phase| phase.uncertain),
                itself: self.itself,
                input: self.input,
                tail: true,
                blocks: self.blocks,
                block_head: None,
                loops: Vec::new(),
                redirected: None,
                split: self.split,
            };
            walker.walk(tree.root_node(), stage, level + 1);
            if let Some(phase) = phase {
                let error = tree.root_node().has_error();
                walker.read_other_ways(tree.root_node(), text, phase, error, level + 1);
            }
            // A loop whose command goes on to the end of the text goes on
            // with the statement it was split from.
            let open = walker.loops.len();
            for _ in 0..open {
                self.open_loop(node);
            }
        }
    }

    /// The stages of `node`, numbered from `first` in `pipeline`, and the
    /// number after the last. The grammar nests `a | b | c` as
    /// `(a | b) | c`: the inner pipe is part of the same pipeline.
    fn pipe_in(&mut self, node: Node<'_>, pipeline: usize, first: usize, level: usize) -> usize {
        if level + self.split.base > unit::MAX_TREE_DEPTH {
            self.split
                .problem(Rule::Unreadable, "nests too deeply to read", None);
            return first;
        }
        let mut next = first;
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "pipe_stmt" {
                next = self.pipe_in(child, pipeline, next, level + 1);
            } else {
                let stage = Stage {
                    pipeline,
                    index: next,
                };
                self.walk(child, Some(stage), level + 1);
                next += 1;
            }
        }
        next
    }

    fn children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.walk(child, stage, level + 1);
        }
    }

    /// A `( … )` block. An arm of [`Self::walk`], kept out of its frame,
    /// which nests as deep as the tree.
    #[inline(never)]
    fn block(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let outer = self.block_head;
        self.blocks += 1;
        self.block_head = node.named_child(0).map(|head| head.id());
        self.children(node, stage, level);
        self.blocks -= 1;
        self.block_head = outer;
    }

    /// A label, `:name`, or a `::` comment, which the grammar reads to the
    /// end of the line. cmd skips it, but not always in a `( … )` block:
    /// there it runs a line as a command when the line above ended with a
    /// label it skipped (at the end of an `&` chain, in an `if`, `else` or
    /// `for` body, or joined to that line by a `^`), and with it every
    /// command joined to it. Any statement of a block but its first may be
    /// such a line, so one that holds an `&`, `|`, `<` or `>` outside
    /// quotes, a `%` (a variable may hold any of them), or ends in a `^`
    /// that joins the next line to it, cannot be read. Elsewhere a label
    /// judges nothing.
    fn label(&mut self, node: Node<'_>) {
        if self.may_run(node) {
            self.split
                .problem(Rule::Unreadable, "cannot be read in full", None);
        }
    }

    /// A label or a comment whose text a `^` and a line break join to the
    /// next line (the grammar reads the break as a space, and the text to the
    /// end of the next line): cmd skips it as one line when it joins them,
    /// where it may run the next as a command when it does not, or when the
    /// line is run in a block (see [`Self::label`]). How cmd reads it is not
    /// known, so it is `unknown`, and the text after the break is read as
    /// the command it may be.
    fn joined_line(&mut self, node: Node<'_>, level: usize) {
        self.joined_after(node, unit::text(&node, self.source), level);
    }

    /// [`Self::joined_line`] for `text`, the part of `node` that cmd skips: a
    /// label, a comment, or what follows the name of a `rem` command (its
    /// name may be spelled as a word: `rem.`, `r^em`). The text after the
    /// break is read as cmd's first phase reads it (the quotes a caret
    /// escapes are characters), and as the grammar reads it, with the lines
    /// a caret joins as one.
    fn joined_after(&mut self, node: Node<'_>, text: &str, level: usize) {
        let Some(mut rest) = joined_rest(text) else {
            return;
        };
        self.split.problem(
            Rule::Unknown,
            "has a label, comment or rem a caret and a line break join to the next line, which cmd may run as a command",
            None,
        );
        // A line that only a label, a comment or a `rem` holds finds nothing
        // when it is read again, and the line after its own caret and line
        // break is read from there: so, in a rest that is one line to cmd
        // (see [`one_line`]), it is passed over, where reading the whole rest
        // would read each line of a chain of them once for each line before
        // it.
        if one_line(rest) {
            let plain = !rest.contains(MORE_THAN_SKIPPED);
            while let Some((line, next)) = joined_split(rest) {
                if !self.skipped(line, plain) || next.is_empty() {
                    break;
                }
                rest = next;
            }
        }
        let rest = format!("{rest}\n");
        let phase = percent::read(&rest, &[], self.itself.defined());
        self.read_again(node, &rest, None, None, level, Some(&phase));
    }

    /// Whether `line`, the text between a line break a caret joins and the
    /// caret that joins the next, is a line cmd skips whole, and that finds
    /// nothing when it is read again as a command: a label, a `::` comment, or
    /// `rem` and a space, a tab or the end, with no quote, `%`, `^`, operator,
    /// parenthesis or `'VBS` marker in it, outside a `( … )` block (where cmd
    /// may run the line after a label, see [`Self::label`]). A `rem.` is a
    /// command to the grammar, which ends it at an operator, so it is one only
    /// where no text after it holds one (`plain`).
    fn skipped(&self, line: &str, plain: bool) -> bool {
        // The caret and the line break join the word the line ends with to
        // the next line's first word, unless it ends with white space.
        if self.blocks > 0
            || !line.ends_with([' ', '\t'])
            || line.contains(MORE_THAN_SKIPPED)
            || line.contains(['^', '\r', '\n'])
        {
            return false;
        }
        let line = line.trim_start_matches([' ', '\t']);
        let label = line.strip_prefix(':').is_some_and(|name| {
            name.starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | ':'))
        });
        let rem = line.strip_prefix('@').unwrap_or(line);
        let rem = rem
            .get(..3)
            .is_some_and(|head| head.eq_ignore_ascii_case("rem"))
            && match rem.as_bytes().get(3..) {
                Some([] | [b' ' | b'\t', ..]) => true,
                Some([b'.'] | [b'.', b' ' | b'\t', ..]) => plain,
                _ => false,
            };
        label || rem
    }

    /// Whether `node`, a label or a `::` comment, may be a line cmd runs in
    /// a `( … )` block and holds more than a label (see [`Self::label`]).
    fn may_run(&self, node: Node<'_>) -> bool {
        let first = self.blocks == 1 && self.block_head == Some(node.id());
        self.blocks > 0 && !first && holds_more(unit::text(&node, self.source))
    }

    /// A comment the grammar reads. The guard trusts only two kinds, both
    /// of which cmd skips: the `rem` command spelled `rem` or `@rem`, in any
    /// case, then a space, a tab or the end of the line, which skips the rest
    /// of the line, `&` and `|` and all; and `::` at the start of a
    /// statement, a label that never runs (but see [`Self::label`] for one
    /// in a `( … )` block). cmd takes `rem` before other delimiters too; the
    /// guard judges those as text cmd runs. The grammar reads more as a comment running to the end of the line, all
    /// text cmd runs: `<#` and `%#…#%` (a redirect and a variable to cmd),
    /// a `:` that `::` does not start, a `::` after a label in a `( … )`
    /// block (cmd runs the line after a label there as a command), and any
    /// line with `'VBS` after a space or a tab (a marker for files that are
    /// also Visual Basic scripts; to cmd, one more argument). A line with
    /// `'VBS` is read again with a caret before each `'VBS` outside quotes,
    /// which cmd takes off, so the grammar reads the command it is (see
    /// [`vbs_read`]); any other is unreadable. After `goto`'s label the
    /// comment is words `goto` ignores, but cmd still ends the statement at
    /// a `&`, `|` or redirect in them: such words cannot be read.
    fn comment(&mut self, node: Node<'_>, level: usize) {
        let text = unit::text(&node, self.source);
        if node
            .parent()
            .is_some_and(|parent| parent.kind() == "goto_stmt")
        {
            if text.contains(['&', '|', '<', '>']) {
                self.split
                    .problem(Rule::Unreadable, "cannot be read in full", None);
            }
            return;
        }
        if is_rem(text) {
            // The grammar ends the comment where cmd's name for the command
            // does not (`rem.x`, `rem/x`, `rem,x`, `@rem=x`): what follows,
            // to the end of the line, is skipped too, with the line a caret
            // and a line break join to it.
            let after = self.source.get(node.end_byte()..).unwrap_or_default();
            if after.starts_with(REM_ENDS) {
                self.joined_after(node, first_line(after), level);
            }
            return;
        }
        if text.starts_with("::") && !after_label(node, self.source) {
            self.label(node);
            return;
        }
        match vbs_read(text) {
            Some(again) => {
                let again = format!("{again}\n");
                let phase = percent::read(&again, &[], self.itself.defined());
                self.read_again(node, &again, None, None, level, Some(&phase));
            }
            None => self
                .split
                .problem(Rule::Unreadable, "cannot be read in full", None),
        }
    }

    /// Whether `node`, the right side of an `||`, ends cmd: `exit` (with
    /// `/b` too, which outside a batch file ends cmd), alone or last in a
    /// `( … )` block, which runs in cmd itself. Not `exit /?`, which only
    /// prints its help, nor any argument with `/?` in it (`exit /b/?`).
    fn exits(&self, node: Node<'_>) -> bool {
        let mut node = node;
        loop {
            let mut cursor = node.walk();
            let children = node.named_children(&mut cursor);
            match node.kind() {
                "exit_stmt" => return true,
                "cmd" => {
                    let mut name = false;
                    let mut help = false;
                    for child in children {
                        match child.kind() {
                            "command_name" => {
                                name = unit::text(&child, self.source).eq_ignore_ascii_case("exit");
                            }
                            "argument_list" => {
                                let mut cursor = child.walk();
                                help = child.named_children(&mut cursor).any(|argument| {
                                    unit::text(&argument, self.source).contains("/?")
                                });
                            }
                            _ => {}
                        }
                    }
                    return name && !help;
                }
                "parenthesized" | "command_sep" => match children.last() {
                    Some(last) => node = last,
                    None => return false,
                },
                _ => return false,
            }
        }
    }

    /// A command as the program its first word names. A `call`, `if` or
    /// `for` read here is one [`Self::statement`] did not read as the
    /// statement it is, spelled in a way it does not know (`call^,rd`): what
    /// it runs cannot be read. A `call` of a label (`call:sub`) runs no
    /// program.
    #[inline(never)]
    fn command(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let Some((word, after)) = parts(node, self.source) else {
            return;
        };
        // A caret and a line break before white space after the first word:
        // cmd escapes the white space, and how it then reads the word is not
        // known (`r^<LF> d` may be `rd`, `r` or `r d`).
        if word
            .last()
            .is_some_and(|last| blank_after_join(self.source, last.end_byte()))
        {
            self.split.problem(
                Rule::Unknown,
                "has a word a caret and a line break join to a blank, which cmd may read as one word",
                None,
            );
        }
        let (args, spans) = self.args(&after);
        let mut readings = self.word(&word);
        // `rem` read as a command's word (`rem.`, `rem/`, `rem,`, `r^em`):
        // what follows it is skipped, as a comment's text is, with the line a
        // caret and a line break join to it (see [`Self::joined_line`]).
        if readings.iter().any(|reading| {
            reading
                .program
                .known()
                .is_some_and(|program| program.eq_ignore_ascii_case("rem"))
        }) {
            if let Some(range) = span(&word) {
                let skipped = self
                    .source
                    .get(range.end..node.end_byte())
                    .unwrap_or_default();
                self.joined_after(node, skipped, level);
            }
        }
        let recorded = if self.split.placing.is_some() {
            self.spots(&word, &readings, &args, &spans)
        } else {
            None
        };
        // `call.bat`, `for.exe`: the built-in cmd may read before the dot.
        let mut called = Vec::new();
        readings.retain(|reading| {
            if !reading.before_dot {
                return true;
            }
            match reading
                .program
                .known()
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("call") => match self.called(reading) {
                    Some(more) => {
                        called.extend(more);
                        false
                    }
                    None => true,
                },
                Some("for") => !self.bad_for(reading, &args),
                _ => true,
            }
        });
        readings.extend(called);
        let statement = readings.iter().any(|reading| {
            let name = reading.program.known().map(str::to_ascii_lowercase);
            match name.as_deref() {
                Some("if" | "for") => true,
                Some("call") => !reading
                    .first
                    .first()
                    .and_then(|(first, _)| first.known())
                    .is_some_and(|first| first.starts_with(':')),
                _ => false,
            }
        });
        if statement {
            self.split.problem(
                Rule::Unreadable,
                "runs a call, if or for that cannot be read",
                None,
            );
        }
        let mut units = Vec::new();
        for reading in readings {
            let raw = raw_arguments(&reading, &after).and_then(|range| self.source.get(range));
            // The words of the reading they were kept for.
            let words = recorded.as_ref().filter(|recorded| {
                recorded.program == reading.program && recorded.first == reading.first.len()
            });
            let mut unit = self.unit(reading, args.clone(), spans.clone(), &after, stage);
            if let Some(words) = words {
                unit.words = self.unit_words(&unit, words, &args, &after);
            }
            if let Some(raw) = raw {
                // Only a unit with words kept for its ranges (see
                // `crate::located`) is compared.
                let before = unit.words.0.is_some().then(|| unit.args.clone());
                self.own_split(&mut unit, raw);
                // The program split its words again: they are not the
                // grammar's.
                if before.is_some_and(|before| unit.args != before) {
                    unit.words = crate::located::Worded::default();
                }
            }
            units.push(unit);
        }
        launch::add_readings(self.split, units, self.depth);
    }

    /// Keep the word at `range`, read as `arg`, for the ranges of the
    /// line's findings (see [`crate::located`]).
    fn spot(&mut self, range: Range<usize>, arg: &Arg, whole: bool) -> Option<usize> {
        if self.split.placing.is_some() {
            let written = self.source.get(range.clone()).unwrap_or_default();
            self.split.spot(range, arg, written, whole)
        } else {
            None
        }
    }

    /// Keep the words of a command: its first word, `word`, as the program
    /// of its first reading (the word is the program alone when the
    /// reading leaves nothing of it as an argument), what that reading
    /// leaves of it, and its arguments, `args` at `spans`.
    fn spots(
        &mut self,
        word: &[Node<'_>],
        readings: &[Reading],
        args: &[Arg],
        spans: &[Range<usize>],
    ) -> Option<Recorded> {
        let (range, reading) = (span(word)?, readings.first()?);
        let program = self.spot(range, &reading.program, reading.first.is_empty());
        let mut words: Vec<Option<usize>> = reading
            .first
            .clone()
            .into_iter()
            .map(|(arg, range)| self.spot(range, &arg, true))
            .collect();
        if args.len() != spans.len() {
            return None;
        }
        for (arg, range) in args.iter().zip(spans) {
            words.push(self.spot(range.clone(), arg, true));
        }
        Some(Recorded {
            program: reading.program.clone(),
            first: reading.first.len(),
            word: program,
            words,
        })
    }

    /// The words of `unit`, made of the reading `recorded` was kept for and
    /// `args`, the arguments after its word, made of `pieces`: in step with
    /// its arguments when [`Self::unit`] only put the rest of the word in
    /// front of them, or took a `start` title off.
    fn unit_words(
        &self,
        unit: &Unit,
        recorded: &Recorded,
        args: &[Arg],
        pieces: &[Node<'_>],
    ) -> crate::located::Worded {
        let mut words = recorded.words.clone();
        let title = recorded.first == 0
            && pieces.first().is_some_and(|first| first.kind() == "string")
            && unit.args.len() + 1 == words.len()
            && unit.args.get(..) == args.get(1..);
        if title {
            words.remove(0);
        }
        if words.len() == unit.args.len() {
            crate::located::Worded::new(recorded.word, words)
        } else {
            crate::located::Worded::default()
        }
    }

    /// What a `call` that cmd may read before a `.`, `\` or `:` of its
    /// word runs (`call.bat x`): the program the rest of the word names,
    /// read with the character that ends the built-in's name (`.bat`, or
    /// `\..\Windows\System32\shutdown.exe`, a path) and without it, as
    /// `echo.` drops it (`bat`, or a built-in: `call.rd /s /q C:\x` runs
    /// `rd`). `None` when the rest is not known or is that character alone.
    fn called(&self, reading: &Reading) -> Option<Vec<Reading>> {
        let (first, span) = reading.first.first()?;
        first.known()?;
        let word = self.source.get(span.clone())?;
        let mut chars = word.char_indices();
        chars.next();
        let (at, _) = chars.next()?;
        let mut readings = self.path(word, span.start);
        readings.extend(self.name(&word[at..], span.start + at));
        Some(readings)
    }

    /// Whether a `for` that cmd may read before a `.`, `\` or `:` of its
    /// word (`for.exe`) is one it refuses: the word after the name, read
    /// with the character that ends the name or without it, starts neither
    /// a loop variable (`%`) nor an option (`/`), so cmd reports a syntax
    /// error and runs nothing for it. The rest of the word must be one
    /// piece the line shows whole: a word with a part only known when it
    /// runs, or quoted or expanded apart (`for.;%i in (1) do …`), may start a
    /// loop variable after the delimiters, and so keeps the built-in reading.
    fn bad_for(&self, reading: &Reading, args: &[Arg]) -> bool {
        let [(first, _)] = reading.first.as_slice() else {
            return false;
        };
        let Some(first) = first.known() else {
            return false;
        };
        let dropped = first.get(1..).unwrap_or_default();
        let next = if dropped.trim_start_matches(DELIMITERS).is_empty() {
            match args.first() {
                Some(arg) => arg.known(),
                None => Some(""),
            }
        } else {
            Some(dropped.trim_start_matches(DELIMITERS))
        };
        let starts_loop = |text: &str| text.starts_with(['%', '/', '^', '!']);
        next.is_some_and(|next| !starts_loop(next)) && !starts_loop(first)
    }

    /// The arguments of a program that splits its own command line, as
    /// it reads them: cmd hands every program it starts, all but its own
    /// built-in commands, the text after its name as written, carets outside
    /// quotes and variables apart (`raw`), and the program splits it. A
    /// program does so by the C runtime's rules, where `\"` is a quote and a
    /// quote does not end a word (`bash -c "echo \"hi\"; rm -rf ~"` hands
    /// bash `echo "hi"; rm -rf ~`), and so does a runner or a wrapper that
    /// starts another (`uv run bash -c …`, `wsl …`, `git submodule foreach
    /// …`). `start` hands the program it starts the same text, after a title
    /// in quotes. `cmd` runs the text after `/c` as it is, quotes and all
    /// (`cmd /c bash -c "rm -rf ~"`), by its own rule for the quotes around
    /// it. A word with a variable that is only known when it runs is unknown.
    fn own_split(&self, unit: &mut Unit, raw: &str) {
        let Some(key) = unit.key() else {
            return;
        };
        let Some(program) = unit.program.known() else {
            return;
        };
        let start = program.eq_ignore_ascii_case("start");
        if is_built_in(program) && !start {
            return;
        }
        let text = uncaret(raw);
        // Each word, and the text it was written as: a word only known when
        // it runs keeps its quotes (`docker rm -f "%IDS%"` is one name).
        let words = if key == "cmd" {
            native::words("cmd", &[], &text)
                .into_iter()
                .map(|word| (word.clone(), word))
                .collect()
        } else {
            let mut words = native::argv_written(&text);
            // `start "title" program …`: the title is no argument (see
            // `Self::unit`).
            if start && text.trim_start().starts_with('"') && words.len() >= 2 {
                words.remove(0);
            }
            words
        };
        unit.args = words
            .into_iter()
            .map(|(word, written)| {
                expand_variables(&word, self.split).map_or(Arg::Unknown(written), Arg::Known)
            })
            .collect();
    }

    /// The unit of `reading`, the program and what is left of its word, and
    /// then `args`, the arguments after the word, made of the grammar's
    /// `pieces`; `spans` are where each argument is in the source.
    fn unit(
        &self,
        reading: Reading,
        mut args: Vec<Arg>,
        mut spans: Vec<Range<usize>>,
        pieces: &[Node<'_>],
        stage: Option<Stage>,
    ) -> Unit {
        let Reading { program, first, .. } = reading;
        // `start "title" program …`: cmd takes a first quoted argument as
        // the window's title, which the values here no longer show.
        let title =
            first.is_empty() && pieces.first().is_some_and(|first| first.kind() == "string");
        for (at, (first, span)) in first.into_iter().enumerate() {
            args.insert(at, first);
            spans.insert(at, span);
        }
        let key = program
            .known()
            .map(|program| unit::key(program, Shell::Cmd));
        if matches!(key.as_deref(), Some("cd" | "chdir" | "pushd")) {
            self.one_folder(&mut args, &spans);
        }
        if program
            .known()
            .is_some_and(|program| program.eq_ignore_ascii_case("start"))
            && args.len() >= 2
            && title
        {
            args.remove(0);
        }
        let mut unit = Unit::new(Shell::Cmd, program, args, stage);
        if self.input {
            unit.stdin = Some(Arg::Unknown("<input>".to_string()));
        }
        unit
    }

    /// How cmd reads a command's first word, made of the touching `pieces`:
    /// each program it may name, with what is left of the word as its first
    /// arguments.
    ///
    /// cmd ends the name at the first `,`, `;` or `=` outside quotes, as it
    /// does at a space, and skips them before the name: `shutdown,/s` is
    /// `shutdown /s`. The name is then read by [`Self::name`].
    fn word(&self, pieces: &[Node<'_>]) -> Vec<Reading> {
        let Some(range) = span(pieces) else {
            return vec![Reading::program(Arg::Unknown(String::new()))];
        };
        let whole = self.source.get(range.clone()).unwrap_or_default();
        let raw = whole.trim_start_matches(DELIMITERS);
        let start = range.start + (whole.len() - raw.len());
        if raw.is_empty() {
            return vec![Reading::program(Arg::Unknown(whole.to_string()))];
        }
        let (name, rest) = match find_unquoted(raw, |c| DELIMITERS.contains(&c)) {
            Some(end) => {
                let after = raw[end..].trim_start_matches(DELIMITERS);
                let from = start + (raw.len() - after.len());
                let rest = (!after.is_empty()).then(|| (self.known(after), from..range.end));
                (&raw[..end], rest)
            }
            None => (raw, None),
        };
        let mut readings = self.name(name, start);
        if let Some(rest) = rest {
            for reading in &mut readings {
                reading.first.push(rest.clone());
            }
        }
        readings
    }

    /// How cmd reads a command's name, `raw`, which is at `start` in the
    /// source.
    ///
    /// A name in quotes is a program's path. Otherwise cmd looks for one
    /// of its built-in commands at the start of the name, with the carets
    /// taken off (`r^d` is `rd`): the whole name, or the part before the
    /// first `+`, `/`, `[`, `]` or `(` (`rd/s`, `echo(x`), or the part
    /// before the first `.`, `\` or `:` (`echo.x`, `cd..`, `cd\x`). The
    /// rest of the name is the built-in's first argument; `echo` drops the
    /// one character after its name. In the last case cmd runs the file the
    /// name names instead when there is one, which only the disk can say: a
    /// name that names a program (`dir.bat`,
    /// `echo\..\..\Windows\System32\shutdown.exe`) is read both ways. A name
    /// that starts with no built-in is the path of a program (see
    /// [`Self::path`]).
    fn name(&self, raw: &str, start: usize) -> Vec<Reading> {
        if raw.contains('"') {
            return self.path(raw, start);
        }
        // Each character as cmd reads it, carets taken off, and where it is
        // in `raw`.
        let mut chars = Vec::new();
        let mut iter = raw.char_indices();
        while let Some((at, c)) = iter.next() {
            if c == '^' {
                // A caret before a line break joins the next line, and
                // escapes the first character of it.
                let mut next = iter.next();
                if matches!(next, Some((_, '\r'))) {
                    next = iter.next();
                }
                if matches!(next, Some((_, '\n'))) {
                    next = iter.next();
                }
                if let Some(next) = next {
                    chars.push(next);
                }
            } else {
                chars.push((at, c));
            }
        }
        let text: String = chars.iter().map(|(_, c)| *c).collect();
        let prefix = |end: usize| -> String { chars[..end].iter().map(|(_, c)| *c).collect() };
        let find = |set: &[char]| chars.iter().position(|(_, c)| set.contains(c));
        let built_in = if is_built_in(&text) {
            Some((chars.len(), false))
        } else {
            find(&['+', '/', '[', ']', ',', ';', '=', '('])
                .filter(|end| is_built_in(&prefix(*end)))
                .map(|end| (end, false))
                .or_else(|| {
                    find(&['.', '\\', ':'])
                        .filter(|end| is_built_in(&prefix(*end)))
                        .map(|end| (end, true))
                })
        };
        let Some((end, maybe_file)) = built_in else {
            return self.path(raw, start);
        };
        let name = prefix(end);
        // `echo.x` says `x`.
        let skip = usize::from(name.eq_ignore_ascii_case("echo"));
        let first = chars
            .get(end + skip)
            .map(|(at, _)| (self.known(&raw[*at..]), start + at..start + raw.len()));
        let mut readings = vec![Reading {
            program: Arg::Known(name),
            first: first.into_iter().collect(),
            before_dot: maybe_file,
        }];
        if maybe_file {
            readings.extend(
                self.path(raw, start)
                    .into_iter()
                    .filter(|reading| reading.program.known().is_some_and(names_program)),
            );
        }
        readings
    }

    /// The programs a name that starts with no built-in, `raw` at `start`
    /// in the source, may run: a path, with the variables put in and the
    /// quotes taken off, judged by its last part (`C:\Windows\System32\cmd.exe`
    /// is `cmd`). A `/` outside the quotes ends the name (`cmd/c`,
    /// `"C:\x\cmd.exe"/c`) and starts the first argument, unless it follows
    /// a drive (`C:/Windows/System32/shutdown.exe` is `shutdown`). After a
    /// folder in a name with no quotes (`C:\Windows/System32/shutdown.exe`)
    /// it may be either, so both are read. A bare drive (`D:`) is the
    /// program `D` given `:`, as the grammar reads it.
    fn path(&self, raw: &str, start: usize) -> Vec<Reading> {
        let end = start + raw.len();
        let whole = self.known(raw);
        if let Some(drive) = whole.known().filter(|text| is_drive(text)) {
            return vec![Reading {
                program: Arg::Known(drive[..1].to_string()),
                first: vec![(Arg::Known(":".to_string()), end.saturating_sub(1)..end)],
                before_dot: false,
            }];
        }
        let whole = Reading::program(whole);
        let Some(at) = find_unquoted(raw, |c| c == '/').filter(|at| *at > 0) else {
            return vec![whole];
        };
        let before = self.known(&raw[..at]);
        if before.known().is_some_and(is_drive) {
            return vec![whole];
        }
        let folder = !raw[..at].contains('"')
            && (raw[..at].contains(['\\', ':'])
                || before
                    .known()
                    .is_some_and(|text| text.contains(['\\', ':'])));
        let cut = Reading {
            program: before,
            first: vec![(self.known(&raw[at..]), start + at..end)],
            before_dot: false,
        };
        if folder {
            vec![cut, whole]
        } else {
            vec![cut]
        }
    }

    /// `text` with the quotes taken off and the variables that name a known
    /// place put in, or only known when it runs.
    fn known(&self, text: &str) -> Arg {
        expand(&text.replace('"', ""), self.split)
            .map_or_else(|| Arg::Unknown(text.to_string()), Arg::Known)
    }

    /// The arguments of a list. cmd splits arguments at spaces only, so the
    /// pieces the grammar gives that touch (`%USERPROFILE%` and `\x`) are
    /// one argument.
    fn args(&self, pieces: &[Node<'_>]) -> (Vec<Arg>, Vec<Range<usize>>) {
        let mut args = Vec::new();
        let mut spans = Vec::new();
        let mut group: Vec<Node<'_>> = Vec::new();
        for &piece in pieces {
            if group
                .last()
                .is_some_and(|last| !touches(self.source, last.end_byte(), piece.start_byte()))
            {
                args.push(self.value(&group));
                spans.extend(span(&group));
                group.clear();
            }
            group.push(piece);
        }
        if !group.is_empty() {
            args.push(self.value(&group));
            spans.extend(span(&group));
        }
        (args, spans)
    }

    /// The operands of a cmd `cd` (`chdir`, `pushd`) written with more than
    /// one word (`cd My Folder`) as the one folder cmd reads: the words
    /// joined as written, the spaces between them kept and none after the
    /// last. A word known only when it runs, or a later `/d`, which cmd may
    /// read as the switch, leaves the folder known only when it runs. The
    /// operands are the `args` from the first that is no switch; `spans` are
    /// where each is in the source.
    fn one_folder(&self, args: &mut Vec<Arg>, spans: &[Range<usize>]) {
        let first = args
            .iter()
            .position(|arg| !arg.known().is_some_and(unit::is_switch));
        let Some(first) = first.filter(|first| first + 1 < args.len()) else {
            return;
        };
        let (Some(start), Some(end)) = (spans.get(first), spans.last()) else {
            return;
        };
        let written = self
            .source
            .get(start.start..end.end)
            .unwrap_or_default()
            .to_string();
        let mut joined = Some(String::new());
        for (at, arg) in args.iter().enumerate().skip(first) {
            let gap = at
                .checked_sub(1)
                .filter(|before| *before >= first)
                .and_then(|before| {
                    self.source
                        .get(spans.get(before)?.end..spans.get(at)?.start)
                })
                .unwrap_or_default();
            joined = match (joined, arg.known()) {
                (Some(mut text), Some(word))
                    if !(at > first && word.eq_ignore_ascii_case("/d")) =>
                {
                    text.push_str(gap);
                    text.push_str(word);
                    Some(text)
                }
                _ => None,
            };
        }
        args.truncate(first);
        args.push(joined.map_or_else(|| Arg::Unknown(written), Arg::Known));
    }

    /// One argument made of touching pieces.
    fn value(&self, pieces: &[Node<'_>]) -> Arg {
        let source = match (pieces.first(), pieces.last()) {
            (Some(first), Some(last)) => self
                .source
                .get(first.start_byte()..last.end_byte())
                .unwrap_or_default(),
            _ => "",
        };
        let mut value = String::new();
        for piece in pieces {
            let text = unit::text(piece, self.source);
            let text = match piece.kind() {
                "string" => text
                    .strip_prefix('"')
                    .map_or(text, |inner| inner.strip_suffix('"').unwrap_or(inner)),
                "command_name" | "command_option" | "argument_value" | "variable_reference"
                | "redirect_target" => text,
                _ => return Arg::Unknown(source.to_string()),
            };
            match expand(text, self.split) {
                Some(text) => value.push_str(&text),
                None => return Arg::Unknown(source.to_string()),
            }
        }
        Arg::Known(value)
    }

    /// A redirect's target with its quotes taken off, as cmd takes them off
    /// before it opens the file: `< "C:\Users\me\.ssh\id_rsa"` reads the
    /// file the unquoted word names.
    fn quoted_value(&self, target: Node<'_>) -> Arg {
        // The grammar ends the target at a space inside the quotes; cmd ends it
        // at the closing quote.
        let rest = self.source.get(target.start_byte()..).unwrap_or_default();
        let source = match rest.strip_prefix('"').and_then(|inner| inner.find('"')) {
            Some(close) => &rest[..close + 2],
            None => unit::text(&target, self.source),
        };
        let unquoted = source.replace('"', "");
        match expand(&unquoted, self.split) {
            Some(text) => Arg::Known(text),
            None => Arg::Unknown(source.to_string()),
        }
    }

    /// Whether the redirects of `node` hand the command an input: a file
    /// (`<`, `0<`) or another handle (`0<&3`, `<&3`, `0>&3`), whose content
    /// the line does not show. The null device holds nothing to read
    /// (`python < NUL`), and handle 0 made a copy of itself (`0<&0`) is the
    /// input the command had, so neither is one. Every redirect counts, not
    /// only the first: `python < NUL < x.py` reads `x.py`.
    fn reads_input(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let mut reads = false;
        let mut input = false;
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "redirect_op" => {
                    reads = unit::text(&child, self.source)
                        .trim_start_matches(|c: char| c.is_ascii_digit())
                        .starts_with('<');
                }
                "redirect_target" if reads => {
                    let target = self.quoted_value(child);
                    input |= !target
                        .known()
                        .is_some_and(|target| path::null_device(target, Shell::Cmd));
                    reads = false;
                }
                "fd_redirect" => input |= self.duplicates_input(child),
                _ => {}
            }
        }
        input
    }

    /// Whether the handle duplication `node` (`N<&M`, `N>&M`) makes the
    /// input, handle 0, a copy of another handle. cmd reads both operators
    /// as a copy of handle `M` into handle `N`; `N` is 0 for `<&` and 1 for
    /// `>&` when it is not written. `M` may be a variable (`0<&%h%`), read
    /// as cmd expands it; one only known when it runs may be any handle.
    fn duplicates_input(&self, node: Node<'_>) -> bool {
        let text = unit::text(&node, self.source);
        let Some((handle, rest)) = text.split_once('&') else {
            return true;
        };
        let into = match handle.strip_suffix(['<', '>']) {
            Some("") if handle.ends_with('<') => "0",
            Some("") => "1",
            Some(digit) => digit,
            None => return true,
        };
        if into != "0" {
            return false;
        }
        let mut cursor = node.walk();
        let source = match node
            .named_children(&mut cursor)
            .find(|child| child.kind() == "variable_reference")
        {
            Some(variable) => self.value(&[variable]),
            None => Arg::Known(rest.to_string()),
        };
        source.known().is_none_or(|source| source.trim() != "0")
    }

    /// A redirect that writes to a file: `>`, `>>`, `2>`. A duplication
    /// (`2>&1`) writes nothing. Returns the files it reads (`<`), and notes each read.
    fn redirect(&mut self, node: Node<'_>) -> Vec<(Arg, Option<usize>)> {
        let mut cursor = node.walk();
        let mut operator = None;
        let mut inputs = Vec::new();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "redirect_op" => operator = Some(unit::text(&child, self.source)),
                "redirect_target" => {
                    let target_text = unit::text(&child, self.source);
                    let duplicates = operator.is_some_and(|op| op.ends_with('&'));
                    let writes = operator.is_some_and(|op| op.contains('>') && !duplicates);
                    if writes && !target_text.starts_with('&') {
                        let file = self.value(&[child]);
                        let written = unit::text(&child, self.source);
                        let whole = unquoted(written) == Some(file.text());
                        let word = self.spot(child.byte_range(), &file, whole);
                        self.split.write_at(Shell::Cmd, file, word);
                    }
                    // `<` and `0<`.
                    if operator.is_some_and(|op| {
                        op.trim_start_matches(|c: char| c.is_ascii_digit()) == "<"
                    }) {
                        let file = self.quoted_value(child);
                        // The value may run past the grammar's word (a
                        // space in its quotes).
                        let written = unit::text(&child, self.source);
                        let whole = unquoted(written) == Some(file.text());
                        let word = self.spot(child.byte_range(), &file, whole);
                        self.split.read_at(Shell::Cmd, file, word);
                    }
                    if !duplicates && operator.is_some_and(|op| op.contains('<')) {
                        let file = self.value(&[child]);
                        let written = unit::text(&child, self.source);
                        let word = self.spot(child.byte_range(), &file, written == file.text());
                        inputs.push((file, word));
                    }
                }
                _ => {}
            }
        }
        inputs
    }

    /// The grammar reads `set X=1 && del y` as one assignment whose value
    /// is everything after `=`; cmd ends the value at an unquoted `&` or
    /// `|`, and at a redirect, which it makes: `set x=1 > f` creates `f`.
    /// What follows is split again, so nothing hides in a value.
    fn assignment(&mut self, node: Node<'_>) {
        let text = unit::text(&node, self.source);
        let scan = unquoted_any(text, &['&', '|', '<', '>']);
        // A `set` before a `|` is a stage of a pipeline, which runs in a cmd
        // of its own: what it sets is not the line's.
        let piped = matches!(
            scan,
            Scan::Found(at) | Scan::Opaque(Some(at))
                if text[at..].starts_with('|') && !text[at..].starts_with("||")
        );
        self.split.apart += usize::from(piped);
        self.tf_cli_args(node);
        self.split.apart -= usize::from(piped);
        let at = match scan {
            Scan::Found(at) => Some(at),
            Scan::Missing => None,
            // The value holds a `%…%` that may change the quotes and the
            // operators after it: the line is unknown, and what follows the
            // first operator outside them is read as written.
            Scan::Opaque(at) => {
                if !self.uncertain {
                    self.split.problem(
                        Rule::Unknown,
                        "sets a value that holds a quote or an operator only known when it runs",
                        Some(text),
                    );
                }
                at
            }
        };
        if let Some(at) = at {
            if text[at..].starts_with(['<', '>']) {
                // The redirect, judged as `echo` given it is.
                unit::script(
                    self.split,
                    &format!("echo {}", &text[at..]),
                    Shell::Cmd,
                    self.depth + 1,
                );
                return;
            }
            let rest = text[at..].trim_start_matches(['&', '|', ' ', '\t']);
            if !rest.is_empty() {
                // `&` and `&&` run what follows in this cmd, after the `set`
                // (which always succeeds), as the grammar's own statements
                // do for the quoted form; `||` only when it failed, and a
                // pipe's stages are cmds of their own.
                let or = text[at..].starts_with("||");
                let piped = !or && text[at..].starts_with('|');
                self.split.branches += usize::from(or);
                unit::script_in(self.split, rest, Shell::Cmd, self.depth + 1, !piped);
                self.split.branches -= usize::from(or);
            }
        }
    }
}

impl Walker<'_> {
    /// `call set NAME=value`: `call` runs the line it is given in this
    /// cmd, so the variable is set as `set` sets it (`call call set` is two
    /// of them, and the carets are taken off as for `set`). The text `raw` is
    /// the statement: a switch (`/a`, `/p`) or a value with a variable cmd
    /// expands (`%X%`, `!X!`) is only known when it runs, and so is a name
    /// written with one.
    #[inline(never)]
    fn called_set(&mut self, raw: &str) {
        let decoded = unescape(raw);
        let mut rest = decoded.as_str();
        let mut calls = 0;
        // Each `call` in front of the line runs what follows it.
        while let Some(after) = rest
            .get(..4)
            .filter(|word| word.eq_ignore_ascii_case("call"))
            .and_then(|_| rest.get(4..))
            .filter(|after| after.is_empty() || after.starts_with([' ', '\t']))
        {
            rest = after.trim_start();
            calls += 1;
        }
        let Some(rest) = (calls > 0)
            .then_some(rest)
            .filter(|rest| {
                rest.get(..3)
                    .is_some_and(|word| word.eq_ignore_ascii_case("set"))
            })
            .and_then(|rest| rest.get(3..))
            .filter(|rest| rest.starts_with([' ', '\t']))
        else {
            return;
        };
        let rest = rest.trim();
        let switched = rest.starts_with('/');
        let rest = if switched {
            rest.trim_start_matches(|c: char| !c.is_whitespace())
        } else {
            rest
        };
        let text = rest.replace('"', "");
        let unknown = Arg::Unknown(raw.to_string());
        let Some((name, value)) = text.trim().split_once('=') else {
            // `call set /p NAME` and the like: the name may be any.
            self.split
                .note_variable("TF_CLI_ARGS", unknown.clone(), true, self.depth);
            startup::environment(self.split, None, unknown, self.depth);
            return;
        };
        let (name, value) = (name.trim(), value.trim());
        if name.contains(['%', '!']) {
            self.split
                .note_variable("TF_CLI_ARGS", unknown.clone(), true, self.depth);
            startup::environment(self.split, None, unknown, self.depth);
            return;
        }
        let value = if switched || value.contains(['%', '!', '&', '|', '<', '>']) {
            unknown
        } else {
            Arg::Known(value.to_string())
        };
        self.split.note_variable(name, value, true, self.depth);
    }

    /// `set TF_CLI_ARGS=-destroy`, `set "TF_CLI_ARGS_apply=-destroy"`:
    /// terraform reads the value as arguments of its command, in any later
    /// command that runs it, as `zip` reads `ZIPOPT` (and `ZIP`) as options. cmd reads the names of variables in any case.
    /// The value ends at an unquoted `&` or `|`; one with a switch (`set /p`
    /// reads it from the input) or a variable cmd expands later (`!X!`) is
    /// only known when it runs. `set /a` gives a number, which holds no
    /// flag.
    fn tf_cli_args(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let mut children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // `set /p NAME=prompt`: the grammar holds the name a level down.
        if let Some(prompt) = children
            .iter()
            .find(|child| child.kind() == "prompt_assignment")
            .copied()
        {
            let mut cursor = prompt.walk();
            children.extend(prompt.named_children(&mut cursor));
        }
        let source = unit::text(&node, self.source);
        // `set /a BASH_ENV=1`: a number, which still names a file a bash the
        // line starts runs first.
        if let Some(sum) = children
            .iter()
            .find(|child| child.kind() == "arithmetic_assignment")
        {
            let text = unit::text(sum, self.source);
            for name in arithmetic_names(text) {
                if startup::named_file(name) {
                    startup::environment(
                        self.split,
                        Some(name),
                        Arg::Unknown(source.to_string()),
                        self.depth,
                    );
                }
            }
            return;
        }
        // `set %n%=x.sh`: a name only known when it runs may be `BASH_ENV`.
        if children
            .iter()
            .any(|child| child.kind() == "variable_reference")
        {
            startup::environment(
                self.split,
                None,
                Arg::Unknown(source.to_string()),
                self.depth,
            );
        }
        let Some(written_name) = children
            .iter()
            .find(|child| child.kind() == "variable_name")
            .map(|name| unit::text(name, self.source).trim())
        else {
            return;
        };
        let zip =
            written_name.eq_ignore_ascii_case("ZIPOPT") || written_name.eq_ignore_ascii_case("ZIP");
        let node_options = written_name.eq_ignore_ascii_case("NODE_OPTIONS");
        let terraform = unit::argument_variable(written_name);
        let startup = startup::named_file(written_name);
        // `set "BASH_FUNC_f%%=() { … }"`: a function a bash the line starts
        // defines.
        let function = startup::function_variable(written_name, true);
        if !zip && !node_options && terraform.is_none() && !startup && !function {
            return;
        }
        let plain = children.iter().all(|child| {
            matches!(
                child.kind(),
                "set_keyword" | "variable_name" | "assignment_value" | "quoted_assignment_value"
            )
        });
        let written = children
            .iter()
            .find(|child| matches!(child.kind(), "assignment_value" | "quoted_assignment_value"))
            .map_or("", |value| {
                let text = unit::text(value, self.source);
                if value.kind() == "quoted_assignment_value" {
                    text
                } else {
                    unquoted_operator(text).map_or(text, |at| &text[..at])
                }
            });
        // A `%…%` that holds a quote or an operator is only known when it
        // runs: what is written around it still is the value, and a flag
        // there (`-destroy`) is read as written.
        let value = if let Scan::Opaque(end) = unquoted_any(source, &['&', '|']) {
            let after = source.split_once('=').map_or("", |(_, value)| value);
            let end = end
                .and_then(|at| at.checked_sub(source.len() - after.len()))
                .unwrap_or(after.len());
            let written = without_substitutions(after.get(..end).unwrap_or(after));
            Some(written.replace('"', "").trim().to_string())
        } else if plain && !written.contains('!') {
            expand(written.trim_matches('"').trim(), self.split)
        } else {
            None
        };
        // A `~` the value starts with is a folder of that name, not the home
        // directory, which cmd does not expand (`set HOME=~`).
        let literal_tilde = terraform
            .as_deref()
            .is_some_and(|name| unit::SETTINGS_VARIABLES.contains(&name))
            && source
                .split_once('=')
                .is_some_and(|(_, after)| after.trim_start_matches(['"', ' ']).starts_with('~'));
        let value = value.map(|text| {
            if literal_tilde && text.starts_with('~') {
                format!(".\\{text}")
            } else {
                text
            }
        });
        let value = value.map_or_else(|| Arg::Unknown(source.to_string()), Arg::Known);
        if let Some(name) = &terraform {
            self.split.note_ruby_pwd(name, source);
        }
        // `set BASH_ENV=x.sh`: a bash the line starts runs the file first.
        if startup || function {
            // The grammar reads a name up to a `%`: the `%%` that ends the
            // name of a function is part of it as written.
            let name = source
                .trim_start()
                .get(3..)
                .map(|rest| rest.trim_start().trim_start_matches('"'))
                .and_then(|rest| rest.split_once('='))
                .map(|(spelled, _)| spelled.trim())
                .filter(|spelled| function && spelled.starts_with(written_name))
                .unwrap_or(written_name);
            startup::environment(self.split, Some(name), value, self.depth);
            return;
        }
        match terraform {
            Some(name) => self.split.note_argument_variable(name, value),
            // `set NODE_OPTIONS=--require ./x.js`: every node a later
            // command starts loads it first.
            None if node_options => self.split.node_options.push(value),
            None => {
                let sure = self.split.sure();
                self.split.zip_env.set(written_name, &value, true, sure);
            }
        }
    }
}

/// The names `set /a` gives a value to (`set /a a=1, BASH_ENV+=2`): before
/// each `=` of an assignment, or of an operator and `=`, in each part
/// between commas, without the quotes and the switch it is written with. A
/// name with `%` or `!` in it is only known when it runs, and may be any.
fn arithmetic_names(text: &str) -> Vec<&str> {
    let text = text.trim_start();
    let text = text
        .get(..2)
        .filter(|head| head.eq_ignore_ascii_case("/a"))
        .map_or(text, |_| &text[2..]);
    text.split(',')
        .filter_map(|part| {
            let (name, _) = part.split_once('=')?;
            let name = name
                .trim_end_matches(['+', '-', '*', '/', '%', '&', '|', '^', '<', '>'])
                .trim()
                .trim_matches(['"', '(', ' ']);
            Some(if name.contains(['%', '!']) {
                "BASH_ENV"
            } else {
                name
            })
        })
        .collect()
}

/// The characters that end the name of a built-in command where the line goes
/// on (`rem.x`, `rem/x`, `cd..`, `echo(x`): cmd takes the name before them.
const REM_ENDS: &[char] = &['.', '\\', ':', '+', '/', '[', ']', ',', ';', '=', '('];

/// The characters that may make a line more than a label, a comment or a `rem`
/// (see [`Walker::skipped`]): a quote, a variable, an operator, a parenthesis,
/// a `'VBS` marker.
const MORE_THAN_SKIPPED: [char; 9] = ['"', '%', '&', '|', '<', '>', '(', ')', '\''];

/// The characters that end a command's name as a space does.
const DELIMITERS: &[char] = &[',', ';', '='];

/// Whether the pieces of `source` that end at `end` and start at `start`
/// touch, as cmd reads them: nothing between them, or a `^` and a line
/// break, which joins the next line and escapes its first character, so
/// the word goes on (`r^<LF>d` is `rd`). The grammar may take the `^` into
/// the piece before it, which is then the last character of that piece.
fn touches(source: &str, end: usize, start: usize) -> bool {
    if end == start {
        return true;
    }
    let Some(before) = source.get(..start) else {
        return false;
    };
    let Some(caret) = before
        .strip_suffix("\r\n")
        .or_else(|| before.strip_suffix('\n'))
        .and_then(|line| line.strip_suffix('^'))
    else {
        return false;
    };
    // The caret escapes the line break, not another caret, and ends the
    // piece before or follows it.
    let escapes = caret.len() - caret.trim_end_matches('^').len();
    escapes % 2 == 0 && (caret.len() == end || caret.len() + 1 == end)
}

/// Whether the text of `source` at `end`, where a word ends, is a `^` and a
/// line break and then a space or a tab: the grammar may have taken the `^`
/// into the word, so the one before `end` counts too.
fn blank_after_join(source: &str, end: usize) -> bool {
    let join = |text: &str| {
        text.strip_prefix('^')
            .and_then(|rest| {
                rest.strip_prefix("\r\n")
                    .or_else(|| rest.strip_prefix('\n'))
            })
            .is_some_and(|rest| rest.starts_with([' ', '\t']))
    };
    source.get(end..).is_some_and(join)
        || source
            .get(end.saturating_sub(1)..)
            .is_some_and(|text| join(text) && source[..end].ends_with('^'))
}

/// The pieces of a command's first word and the pieces after it. The
/// grammar ends a command's name where cmd does not
/// (`C:\Windows\System32\cmd.exe` is `C` given `:\Windows…`, `r^d` is `r`
/// given `^d`): the name and the pieces that touch it are the word.
fn parts<'t>(node: Node<'t>, source: &str) -> Option<(Vec<Node<'t>>, Vec<Node<'t>>)> {
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
    // `call %X%` names its program with a variable: the first piece is
    // the program whatever its kind, so no command goes unread.
    let name = children
        .iter()
        .find(|child| child.kind() == "command_name")
        .or_else(|| {
            children
                .iter()
                .find(|child| child.kind() != "argument_list")
        })?;
    let pieces: Vec<Node<'_>> = children
        .iter()
        .find(|child| child.kind() == "argument_list")
        .map(|list| {
            let mut cursor = list.walk();
            list.named_children(&mut cursor).collect()
        })
        .unwrap_or_default();
    let mut word = vec![*name];
    for piece in &pieces {
        if word
            .last()
            .is_some_and(|last| touches(source, last.end_byte(), piece.start_byte()))
        {
            word.push(*piece);
        } else {
            break;
        }
    }
    let after = pieces.get(word.len() - 1..).unwrap_or_default().to_vec();
    Some((word, after))
}

/// How many bytes of `rest`, the text after a `^`, the caret escapes: the
/// character after it, and when that is a line break (`\r\n` or `\n`), which
/// joins the next line, the first character of that line too.
fn caret_escapes(rest: &str) -> usize {
    let line = if rest.starts_with("\r\n") {
        2
    } else {
        usize::from(rest.starts_with('\n'))
    };
    line + rest[line..].chars().next().map_or(0, char::len_utf8)
}

/// Where the first character of `text` that `stop` takes is, outside
/// double quotes and `%…%` (cmd puts a variable's value in before it reads
/// the word) and not escaped with `^`.
fn find_unquoted(text: &str, stop: impl Fn(char) -> bool) -> Option<usize> {
    let mut quoted = false;
    let mut skip = 0;
    for (at, c) in text.char_indices() {
        if at < skip {
            continue;
        }
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '^' => skip = at + 1 + caret_escapes(&text[at + 1..]),
            '%' => {
                if let Some(close) = text[at + 1..].find('%') {
                    skip = at + close + 2;
                }
            }
            _ if stop(c) => return Some(at),
            _ => {}
        }
    }
    None
}

/// The first line of `text`: to the first line break that no `^` joins to the
/// next line (a `^` before it escapes this one, so the break ends the line).
fn first_line(text: &str) -> &str {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '^' => {
                // The escaped character, a line break joined to the next line
                // among them, is part of this one.
                if let Some((_, '\r')) = chars.next() {
                    chars.next();
                }
            }
            '\n' => return &text[..at],
            _ => {}
        }
    }
    text
}

/// Whether `text`, the lines a caret joins, are one line to cmd and the
/// grammar alike: every line break in it follows a `^` that joins the next
/// line (but the one the text may end with), and none of them is followed by
/// a caret, a line break or a `%`, which the caret before it escapes, or may.
fn one_line(text: &str) -> bool {
    let mut rest = text;
    while let Some((line, next)) = joined_split(rest) {
        if line.contains(['\r', '\n']) || next.starts_with(['\r', '\n', '^', '%']) {
            return false;
        }
        rest = next;
    }
    !rest.trim_end_matches(['\r', '\n']).contains(['\r', '\n'])
}

/// The text of `text` after the first `^` that a line break follows, which
/// joins the next line to it (a `^` before it escapes this one, so the break
/// is a line's end).
fn joined_rest(text: &str) -> Option<&str> {
    joined_split(text).map(|(_, rest)| rest)
}

/// [`joined_rest`], with the text before the `^` that joins too.
fn joined_split(text: &str) -> Option<(&str, &str)> {
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        if c != '^' {
            continue;
        }
        let rest = &text[at + 1..];
        match rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix('\n'))
        {
            Some(rest) => return Some((&text[..at], rest)),
            None => {
                chars.next();
            }
        }
    }
    None
}

/// Whether `text`, a label or a `::` comment, holds what makes it more
/// than a label when cmd runs it as a command: an `&`, `|`, `<` or `>`
/// outside double quotes and not escaped with a `^`, a `%` anywhere (a
/// variable may hold any of them), or a `^` at the end, or before a line
/// break inside (the grammar reads the break as a space after it), that joins
/// the next line to it.
fn holds_more(text: &str) -> bool {
    let text = text.trim_end_matches(['\r', '\n']);
    let carets = text.len() - text.trim_end_matches('^').len();
    text.contains('%')
        || carets % 2 == 1
        || text.contains("^\n")
        || text.contains("^\r\n")
        || find_unquoted(text, |c| matches!(c, '&' | '|' | '<' | '>')).is_some()
}

/// Whether `text`, a comment the grammar reads, is the `rem` command the
/// guard trusts: `rem`, with or without an `@`, in any case, then a space,
/// a tab or the end of the line, as the grammar reads one. cmd takes more
/// spellings, which the guard judges as text cmd runs.
fn is_rem(text: &str) -> bool {
    let rest = text.strip_prefix('@').unwrap_or(text);
    rest.get(..3)
        .is_some_and(|head| head.eq_ignore_ascii_case("rem"))
        && matches!(rest.as_bytes().get(3), None | Some(b' ' | b'\t'))
}

/// Whether `node`, a comment, follows a label in a `( … )` block: cmd runs
/// the line after a label there as a command, even one that starts with
/// `::`.
fn after_label(node: Node<'_>, source: &str) -> bool {
    node.parent()
        .is_some_and(|parent| parent.kind() == "parenthesized")
        && node.prev_named_sibling().is_some_and(|before| {
            before.kind() == "label"
                || (before.kind() == "comment" && unit::text(&before, source).starts_with(':'))
        })
}

/// The text cmd runs for `text`, a comment the grammar reads, with a caret
/// before each `'VBS` outside double quotes, so the grammar no longer reads
/// a comment for it. cmd takes the caret off: `rd /s /q C:\ ^'VBS` runs as
/// `rd /s /q C:\ 'VBS` does. In quotes a caret stays, so a `'VBS` there
/// that the grammar may read a comment for (after a space or a tab, or at
/// the start) cannot be read: `None`, as for a comment with no `'VBS`
/// outside quotes to put a caret before.
fn vbs_read(text: &str) -> Option<String> {
    let mut read = String::with_capacity(text.len() + 16);
    let mut quoted = false;
    let mut escaped = false;
    let mut changed = false;
    let mut previous = None;
    for (at, c) in text.char_indices() {
        if !escaped && c == '\'' && text[at..].starts_with("'VBS") {
            if !quoted {
                read.push('^');
                changed = true;
            } else if matches!(previous, None | Some(' ' | '\t')) {
                return None;
            }
        }
        read.push(c);
        if escaped {
            escaped = false;
        } else if c == '"' {
            quoted = !quoted;
        } else if c == '^' && !quoted {
            escaped = true;
        }
        previous = Some(c);
    }
    changed.then_some(read)
}

/// An argument and where it is in the source.
type Placed = (Arg, Range<usize>);

/// One way cmd may read a command's first word (see [`Walker::word`]).
/// `written`, a word as written, without the double quotes around it, when
/// it is one plain word or one in a pair of quotes; `None` for a quote left
/// open.
fn unquoted(written: &str) -> Option<&str> {
    match written.strip_prefix('"') {
        Some(rest) => rest.strip_suffix('"'),
        None => (!written.contains('"')).then_some(written),
    }
}

/// The words [`Walker::spots`] kept for a command's first reading: its
/// program and how much of its word it leaves as arguments, and the words
/// of its program and of each argument.
struct Recorded {
    program: Arg,
    first: usize,
    word: Option<usize>,
    words: Vec<Option<usize>>,
}

struct Reading {
    /// The program it names.
    program: Arg,
    /// What is left of the word, the program's first arguments, and where
    /// each is in the source.
    first: Vec<Placed>,
    /// Whether the program is a built-in found before a `.`, `\` or `:` of
    /// the word (`call.bat`, `for.exe`), which cmd may read as the file the
    /// word names instead.
    before_dot: bool,
}

impl Reading {
    fn program(program: Arg) -> Self {
        Self {
            program,
            first: Vec::new(),
            before_dot: false,
        }
    }
}

/// cmd's built-in commands: the ones it finds at the start of a longer word
/// (`echo.`, `cd..`, `rd/s`).
const BUILT_INS: &[&str] = &[
    "assoc", "break", "call", "cd", "chdir", "cls", "color", "copy", "date", "del", "dir", "dpath",
    "echo", "endlocal", "erase", "exit", "for", "ftype", "goto", "if", "keys", "md", "mkdir",
    "mklink", "move", "path", "pause", "popd", "prompt", "pushd", "rd", "rem", "ren", "rename",
    "rmdir", "set", "setlocal", "shift", "start", "time", "title", "type", "ver", "verify", "vol",
];

pub(crate) fn is_built_in(name: &str) -> bool {
    BUILT_INS
        .iter()
        .any(|built_in| built_in.eq_ignore_ascii_case(name))
}

/// Whether `text` is a drive: a letter and a colon.
fn is_drive(text: &str) -> bool {
    matches!(text.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic())
}

/// Whether `path` names a program: it ends in an extension cmd runs.
pub(crate) fn names_program(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".exe", ".com", ".bat", ".cmd"]
        .iter()
        .any(|extension| lower.ends_with(extension))
}

/// The bytes of the source that the touching `pieces` cover.
fn span(pieces: &[Node<'_>]) -> Option<Range<usize>> {
    Some(pieces.first()?.start_byte()..pieces.last()?.end_byte())
}

/// Where the first `&` or `|` outside double quotes and not escaped with
/// `^` is.
fn unquoted_operator(text: &str) -> Option<usize> {
    match unquoted_any(text, &['&', '|']) {
        Scan::Found(at) => Some(at),
        Scan::Missing | Scan::Opaque(_) => None,
    }
}

/// `text` with each `%…%` taken out.
fn without_substitutions(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        kept.push_str(&rest[..at]);
        let Some(close) = rest[at + 1..].find('%') else {
            kept.push_str(&rest[at..]);
            return kept;
        };
        rest = &rest[at + close + 2..];
    }
    kept.push_str(rest);
    kept
}

/// What a scan of a command's text for characters finds.
enum Scan {
    /// The first of them outside double quotes and not escaped with `^`.
    Found(usize),
    Missing,
    /// A `%…%` in the text holds a quote, a caret or an operator, which cmd
    /// puts its value in for before it reads the quotes, the carets and the
    /// operators: where they are is only known when it runs. The first of
    /// the characters outside every `%…%`, wherever the quotes are.
    Opaque(Option<usize>),
}

/// Where the first of `found` outside double quotes (where a `^` is a
/// character) and not escaped with `^` is, as cmd reads the text: it puts in
/// the value of each `%…%` first (see [`percent::read`]).
fn unquoted_any(text: &str, found: &[char]) -> Scan {
    let phase = percent::read(text, found, true);
    if phase.uncertain {
        Scan::Opaque(phase.first)
    } else {
        phase.unquoted.map_or(Scan::Missing, Scan::Found)
    }
}

/// `text` with cmd's escapes taken off (`^&` is `&`) and the variables that
/// name a known place put in; `None` when any other variable (`%X%`, `%%f`,
/// `!X!`), or one the line sets (or the PowerShell line that starts this
/// cmd), makes it known only when it runs.
fn expand(text: &str, split: &Split) -> Option<String> {
    expand_variables(&unescape(text), split)
}

/// `text` with the variables that name a known place put in (see
/// [`expand`]), its carets left as they are.
fn expand_variables(text: &str, split: &Split) -> Option<String> {
    if text.matches('!').count() >= 2 {
        return None;
    }
    let mut value = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        value.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after.find('%')?;
        let name = &after[..end];
        // A PowerShell line that starts this cmd may have changed it
        // (`$env:TEMP = …`, `Set-Item Env:TEMP …`): cmd is handed the
        // session's environment.
        if split.reassigned(name) || split.reassigned(&format!("env:{name}")) {
            return None;
        }
        value.push_str(place(name)?);
        rest = &after[end + 1..];
    }
    value.push_str(rest);
    Some(value)
}

/// The variables that name a known place, as paths the resolver reads.
pub(crate) fn place(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "userprofile" => "~",
        "cd" => ".",
        "temp" | "tmp" => "~\\AppData\\Local\\Temp",
        "appdata" => "~\\AppData\\Roaming",
        "localappdata" => "~\\AppData\\Local",
        "systemroot" | "windir" => "C:\\Windows",
        "systemdrive" => "C:",
        "programfiles" => "C:\\Program Files",
        "programfiles(x86)" => "C:\\Program Files (x86)",
        "programdata" => "C:\\ProgramData",
        _ => return None,
    })
}

/// Where the arguments after a command's name are in the source, as one
/// stretch: what is left of the first word, then the `after` pieces.
fn raw_arguments(reading: &Reading, after: &[Node<'_>]) -> Option<Range<usize>> {
    let start = reading
        .first
        .first()
        .map(|(_, range)| range.start)
        .or_else(|| after.first().map(Node::start_byte))?;
    let end = after
        .last()
        .map(Node::end_byte)
        .or_else(|| reading.first.last().map(|(_, range)| range.end))?;
    (start <= end).then_some(start..end)
}

/// `text` as cmd hands it to a program: the carets outside double quotes
/// taken off (`^"` is a quote cmd does not read as one, but the program
/// does), the ones inside kept. A caret and a line break go together.
fn uncaret(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '^' if !quoted => {
                skip_line_break(&mut chars);
                if let Some(next) = chars.next() {
                    value.push(next);
                }
            }
            '"' => {
                quoted = !quoted;
                value.push(c);
            }
            _ => value.push(c),
        }
    }
    value
}

/// Take a line break, `\r\n` or `\n`, off `chars`, after the `^` that joins
/// the next line to this one.
fn skip_line_break(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    if chars.peek() == Some(&'\r') {
        chars.next();
    }
    if chars.peek() == Some(&'\n') {
        chars.next();
    }
}

/// cmd's escape character is `^`: `^&` is `&`, and a `^` before a line
/// break joins the next line.
fn unescape(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '^' {
            skip_line_break(&mut chars);
            if let Some(next) = chars.next() {
                value.push(next);
            }
        } else {
            value.push(c);
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::{first_line, joined_rest, touches};

    #[test]
    fn the_text_after_the_first_caret_and_line_break_is_what_a_joined_line_holds() {
        assert_eq!(joined_rest(":a ^\nrd x"), Some("rd x"));
        assert_eq!(joined_rest(":a ^\r\nrd x"), Some("rd x"));
        assert_eq!(joined_rest(":a x ^\ny ^\nz"), Some("y ^\nz"));
        // A caret that is escaped does not join the line, a third does.
        assert_eq!(joined_rest(":a ^^\nrd x"), None);
        assert_eq!(joined_rest(":a ^^^\nrd x"), Some("rd x"));
        assert_eq!(joined_rest(":a x\nrd x"), None);
        assert_eq!(joined_rest(":a ^"), None);
    }

    #[test]
    fn a_line_goes_on_past_a_line_break_a_caret_joins() {
        assert_eq!(first_line(".x\nrd y"), ".x");
        assert_eq!(first_line(".x ^\nrd y\nz"), ".x ^\nrd y");
        assert_eq!(first_line(".x ^\r\nrd y\r\nz"), ".x ^\r\nrd y\r");
        assert_eq!(first_line(".x ^^\nrd y"), ".x ^^");
        assert_eq!(first_line(".x ^^^\nrd y"), ".x ^^^\nrd y");
        assert_eq!(first_line(".x ^"), ".x ^");
        assert_eq!(first_line(""), "");
    }

    #[test]
    fn pieces_touch_when_nothing_or_a_caret_and_a_line_break_is_between_them() {
        assert!(touches("rd", 1, 1));
        // `r^<LF>d`: the caret between the pieces.
        assert!(touches("r^\nd", 1, 3));
        assert!(touches("r^\r\nd", 1, 4));
        // The grammar took the caret into the piece before.
        assert!(touches("r^\nd", 2, 3));
        // An escaped caret does not escape the line break; a space or a
        // line break alone does not join.
        assert!(!touches("r^^\nd", 3, 4));
        assert!(!touches("r ^\nd", 1, 4));
        assert!(!touches("r\nd", 1, 2));
        assert!(!touches("r^ d", 1, 3));
    }
}
