//! The cmd statements the walk reads again: `if`, `for`, `call` and the
//! text they run.

use tree_sitter::Node;

use super::{
    assigned, ended_at, escaped_quotes_as_letters, find_unquoted, parts, percent_expansion,
    phase_problems, span, unescape, CmdVariables, CmdWalker, Itself, LineBreaks, DELIMITERS,
};
use crate::cmd::node_kinds;
use crate::unit;
use crate::unit::Stage;
use crate::words::source_text;

/// A text of cmd to read again.
///
/// It holds:
/// - the text as cmd reads it;
/// - the part of the source it is, with a line break after, when it is one;
/// - how cmd's first phase reads it, when the text is not already as the
///   grammar is handed it.
#[derive(Clone, Copy)]
pub(super) struct Reread<'a> {
    pub(super) text: &'a str,
    pub(super) written: Option<&'a str>,
    pub(super) phase: Option<&'a percent_expansion::Phase>,
}

impl CmdWalker<'_> {
    /// Splits again a statement the grammar misreads as a plain command.
    ///
    /// cmd reads each of these as the statement it is:
    /// - an `if` or a `for` after `&&`, `||` or `|`
    ///   (`ver && if exist q rd /s /q C:\x`). The grammar reads one only at
    ///   the start of a line. Elsewhere it is a command named `if` whose
    ///   condition and body are its arguments.
    /// - a `call`, `if` or `for` spelled with carets (`ca^ll`, `i^f`), which
    ///   cmd takes off first;
    /// - a `call` that a `call` runs (`call call rd …`, a `call` of the
    ///   program `call`).
    ///
    /// So the command's text is split again on its own, the carets of its
    /// first word taken off. In the last case the text starts from the second
    /// `call`. A `,`, `;` or `=` ends that word as a space does (`ca^ll,rd` is
    /// `call rd`). Returns whether it was split.
    ///
    /// An `if` or a `for` with no carets that already starts the text it was
    /// split from is not split again. The grammar would read it the same way.
    /// The text split again counts against the line's budget of nested text.
    /// So a command that holds another such command, and so on, cannot make
    /// the line be read again and again.
    #[inline(never)]
    pub(super) fn statement(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) -> bool {
        let call = node.kind() == node_kinds::CALL_STMT;
        let Some((word, _)) = parts(node, self.source) else {
            return false;
        };
        let Some(range) = span(&word) else {
            return false;
        };
        let (raw, rest) = name_and_rest(source_text::slice(self.source, range.clone()));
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
            .filter(|name| name.kind() == node_kinds::COMMAND_NAME)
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
            let before = source_text::slice(self.source, from..range.start);
            let after = source_text::slice(self.source, range.end..node.end_byte());
            let rest = if rest.is_empty() {
                String::new()
            } else {
                format!(" {rest}")
            };
            format!("{before}{bare}{rest}{after}\n")
        } else {
            let command = source_text::slice(self.source, from..node.end_byte());
            format!("{command}\n")
        };
        let phase = percent_expansion::read_pairs(&text, &[], self.itself.defined());
        let reread = Reread {
            text: &text,
            written,
            phase: Some(&phase),
        };
        self.read_again(node, &reread, stage, level);
        true
    }

    /// Splits `text`, the text of `node` as cmd reads it, again on its own.
    ///
    /// It is split as the rest of the statement `node` ends. The text split
    /// again counts against the line's budget of nested text. The `written`
    /// text is the part of the source it is, with a line break after, when
    /// it is one. The `phase` is how cmd's first phase reads `text`, when the
    /// text is not already as the grammar is handed it (see
    /// [`Self::read_text`]).
    pub(super) fn read_again(
        &mut self,
        node: Node<'_>,
        reread: &Reread<'_>,
        stage: Option<Stage>,
        level: usize,
    ) {
        let Reread { text, written, .. } = *reread;
        if !unit::read_again(
            self.split,
            text,
            "reads too many of its commands again to judge",
        ) {
            return;
        }
        // What is not the source as written is placed at the node.
        self.split.enter_located_command(node.byte_range());
        if self.split.is_locating() {
            match written {
                Some(written) => self
                    .split
                    .begin_located_text(written, &[(text, ended_at(written, text))]),
                None => self.split.begin_located_text(text, &[]),
            }
        }
        self.read_text(node, reread, stage, level);
        self.split.end_located_text();
        self.split.leave_located_command();
    }

    /// Reads `text` once more where cmd may read it another way.
    ///
    /// `text` is the text of `node`, which `phase` read. The grammar was
    /// handed it with the lines a caret joins as one. Reading it again means
    /// what the other way finds is still found:
    ///
    /// - the grammar cannot read every place a caret and a line break join.
    ///   For example, `^<LF>rd` at the start of a statement is not a word it
    ///   knows. Then `error` says it could not, and the text is read with the
    ///   lines apart, as it was read before they were joined.
    /// - a caret before a part of a variable that is nothing escapes the
    ///   character after it only where cmd defines the variable. Command
    ///   extensions off make that not so; they are set in the registry, and
    ///   no line shows it. The text is read as it is then.
    pub(super) fn read_other_ways(
        &mut self,
        node: Node<'_>,
        text: &str,
        phase: &percent_expansion::Phase,
        error: bool,
        level: usize,
    ) {
        if error && !phase.joined.is_empty() {
            let apart = escaped_quotes_as_letters(text, phase, LineBreaks::Kept);
            let reread = Reread {
                text: &apart,
                written: None,
                phase: None,
            };
            self.read_again(node, &reread, None, level);
        }
        // The line is read so once, from its top (`level` 0). Each text
        // inside it is read with it, not again by each text (`BothWays`).
        // Else each text read again doubles the readings of those inside
        // it. The
        // reading with the variables not defined (`Undefined`) reads
        // nothing another way, as it has no part of a variable that is
        // nothing.
        if phase.extensions && (level == 0 || self.itself != Itself::BothWays) {
            let off = percent_expansion::read_pairs(text, &[], CmdVariables::Undefined);
            let on = std::mem::replace(&mut self.itself, Itself::Undefined);
            let reread = Reread {
                text,
                written: None,
                phase: Some(&off),
            };
            self.read_again(node, &reread, None, level);
            self.itself = on;
        }
    }

    /// Runs [`Self::read_again`] once the text is let be read.
    ///
    /// The grammar is handed the text as `phase` reads it, with the quotes a
    /// caret escapes written as letters, when there is one; the words are read
    /// from `text`.
    pub(super) fn read_text(
        &mut self,
        node: Node<'_>,
        reread: &Reread<'_>,
        stage: Option<Stage>,
        level: usize,
    ) {
        let Reread { text, phase, .. } = *reread;
        let language = tree_sitter_batch::LANGUAGE.into();
        let parsed = phase.map(|phase| escaped_quotes_as_letters(text, phase, LineBreaks::Joined));
        let parsed = parsed.as_deref().unwrap_or(text);
        if let Some(tree) = unit::parse(self.split, parsed, &language, unit::Recovery::Cheap) {
            self.split.located_text_read(!tree.root_node().has_error());
            assigned(self.split, tree.root_node(), text);
            if let Some(phase) = phase {
                phase_problems(self.split, phase);
            }
            let mut walker = CmdWalker {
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
}

/// Returns the name a command's word `whole` starts with, and the rest of it.
///
/// The shell skips the `,`, `;` and `=` before the name. It ends the name at
/// the first one after, as at a space (see `CmdWalker::word`). So `ca^ll,,rd`
/// is `call rd`.
fn name_and_rest(whole: &str) -> (&str, &str) {
    let raw = whole.trim_start_matches(DELIMITERS);
    match find_unquoted(raw, |c| DELIMITERS.contains(&c)) {
        Some(end) => (&raw[..end], raw[end..].trim_start_matches(DELIMITERS)),
        None => (raw, ""),
    }
}
