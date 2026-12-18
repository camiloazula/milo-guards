//! The redirects and assignments of a cmd command.

use tree_sitter::Node;

use super::{unquoted, unquoted_any, CmdWalker, CommandTextScan};
use crate::cmd::node_kinds;
use crate::unit::{Arg, RunsIn, WordSpan};
use crate::{path, unit, Rule, Shell};

impl CmdWalker<'_> {
    /// Whether the redirects of `node` hand the command an input.
    ///
    /// The input may be a file (`<`, `0<`) or another handle (`0<&3`, `<&3`,
    /// `0>&3`). The line does not show its content. The null device holds
    /// nothing to read (`python < NUL`). Handle 0 made a copy of itself
    /// (`0<&0`) is the input the command had. So neither of those is an input.
    /// Every redirect counts, not only the first: `python < NUL < x.py` reads
    /// `x.py`.
    pub(super) fn reads_input(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let mut reads = false;
        let mut input = false;
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                node_kinds::REDIRECT_OP => {
                    reads = unit::text(&child, self.source)
                        .trim_start_matches(|c: char| c.is_ascii_digit())
                        .starts_with('<');
                }
                node_kinds::REDIRECT_TARGET if reads => {
                    let target = self.quoted_value(child);
                    input |= !target
                        .known()
                        .is_some_and(|target| path::null_device(target, Shell::Cmd));
                    reads = false;
                }
                node_kinds::FD_REDIRECT => input |= self.duplicates_input(child),
                _ => {}
            }
        }
        input
    }

    /// Whether the handle duplication `node` makes the input a copy of another
    /// handle.
    ///
    /// The duplication is `N<&M` or `N>&M`, and the input is handle 0. Cmd
    /// reads both operators as a copy of handle `M` into handle `N`. When `N`
    /// is not written, it is 0 for `<&` and 1 for `>&`. The handle `M` may be a
    /// variable (`0<&%h%`), read as cmd expands it. A dynamic one may be any
    /// handle.
    pub(super) fn duplicates_input(&self, node: Node<'_>) -> bool {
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
            .find(|child| child.kind() == node_kinds::VARIABLE_REFERENCE)
        {
            Some(variable) => self.value(&[variable]),
            None => Arg::Known(rest.to_string()),
        };
        source.known().is_none_or(|source| source.trim() != "0")
    }

    /// Returns a redirect that writes to a file: `>`, `>>`, `2>`.
    ///
    /// A duplication (`2>&1`) writes nothing. Returns the files it reads (`<`), and
    /// notes each read.
    pub(super) fn redirect(&mut self, node: Node<'_>) -> Vec<(Arg, Option<usize>)> {
        let mut cursor = node.walk();
        let mut operator = None;
        let mut inputs = Vec::new();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                node_kinds::REDIRECT_OP => operator = Some(unit::text(&child, self.source)),
                node_kinds::REDIRECT_TARGET => {
                    let target_text = unit::text(&child, self.source);
                    let duplicates = operator.is_some_and(|op| op.ends_with('&'));
                    let writes = operator.is_some_and(|op| op.contains('>') && !duplicates);
                    if writes && !target_text.starts_with('&') {
                        let file = self.value(&[child]);
                        let written = unit::text(&child, self.source);
                        let whole = unquoted(written) == Some(file.text());
                        let word = self.spot(child.byte_range(), &file, WordSpan::whole_if(whole));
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
                        let word = self.spot(child.byte_range(), &file, WordSpan::whole_if(whole));
                        self.split.read_at(Shell::Cmd, file, word);
                    }
                    if !duplicates && operator.is_some_and(|op| op.contains('<')) {
                        let file = self.value(&[child]);
                        let written = unit::text(&child, self.source);
                        let word = self.spot(
                            child.byte_range(),
                            &file,
                            WordSpan::whole_if(written == file.text()),
                        );
                        inputs.push((file, word));
                    }
                }
                _ => {}
            }
        }
        inputs
    }

    /// Splits again what follows a `set` value where cmd ends it.
    ///
    /// The grammar reads `set X=1 && del y` as one assignment whose value is
    /// everything after `=`. Cmd ends the value at an unquoted `&` or `|`,
    /// and at a redirect, which it makes: `set x=1 > f` creates `f`. What
    /// follows is split again, so nothing hides in a value.
    pub(super) fn assignment(&mut self, node: Node<'_>) {
        let text = unit::text(&node, self.source);
        let scan = unquoted_any(text, &['&', '|', '<', '>']);
        // A `set` before a `|` is a stage of a pipeline, which runs in a cmd
        // of its own: what it sets is not the line's.
        let piped = matches!(
            scan,
            CommandTextScan::Found(at) | CommandTextScan::Opaque(Some(at))
                if text[at..].starts_with('|') && !text[at..].starts_with("||")
        );
        self.split.enter_subshells(usize::from(piped));
        self.read_tf_cli_args(node);
        self.split.leave_subshells(usize::from(piped));
        let at = match scan {
            CommandTextScan::Found(at) => Some(at),
            CommandTextScan::Missing => None,
            // The value holds a `%…%` that may change the quotes and the
            // operators after it. The line is unknown. What follows the first
            // operator outside them is taken as written.
            CommandTextScan::Opaque(at) => {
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
                // An `&` or `&&` runs what follows in this cmd, after the
                // `set`, which always succeeds. The grammar's own statements
                // do the same for the quoted form. An `||` runs it only when
                // the `set` failed. A pipe's stages are cmds of their own.
                let or = text[at..].starts_with("||");
                let piped = !or && text[at..].starts_with('|');
                self.split.enter_branches(usize::from(or));
                let runs = if piped {
                    RunsIn::OwnProcess
                } else {
                    RunsIn::ThisShell
                };
                unit::script_in(self.split, rest, Shell::Cmd, self.depth + 1, runs);
                self.split.leave_branches(usize::from(or));
            }
        }
    }
}
