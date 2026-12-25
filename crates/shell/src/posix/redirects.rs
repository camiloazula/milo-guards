//! Redirects: what they open, read or write, and where their descriptors point.
//!
//! This also covers the here-documents and here-strings that feed a command.

use std::ops::Range;

use tree_sitter::Node;

use super::grammar_cuts::{cut_chain, is_descriptor, lost_in};
use super::line_continuations::backtick_codes;
use super::lists::last_simple;
use super::words::{heredoc_fed, literal_tilde, literal_user_tilde, runs_command, Delimiter, Tabs};
use super::{PosixWalker, DOWNLOADED_INPUT};
use crate::posix::node_kinds;
use crate::unit::{self, Arg, OpensFrom, RedirectFlow, RedirectForm, Stage, Unit, WordSpan};
use crate::words::source_text;
use crate::{Rule, Shell};

/// The words after the file of a redirect on a statement.
///
/// Examples are `rm 2>/dev/null -rf ~` and `command >out rm -rf ~`. The
/// grammar reads every word after the operator as one more file. The shell
/// reads only the first. So the rest are arguments of the command the
/// redirect is on, after the ones before it.
pub(super) struct Lost {
    /// The node id of that command.
    ///
    /// It is the statement's body, or the last command of the list, pipeline or
    /// negation the body is.
    pub(super) command: usize,
    /// The node ids of the redirects the words were taken from.
    pub(super) redirects: Vec<usize>,
    pub(super) words: Vec<Arg>,
    /// Where each of `words` is in the text.
    pub(super) ranges: Vec<Range<usize>>,
    /// Whether one of the words had a `(D)` glob qualifier.
    pub(super) qualified: bool,
}

/// The redirects of a statement whose body is a command.
///
/// It holds the node id of that command, what redirects its input, and where
/// the redirects start.
pub(super) struct Redirected {
    pub(super) body: usize,
    inputs: Vec<Option<Arg>>,
    pub(super) from: usize,
    /// Where the statement is: its command's words, with the redirects.
    pub(super) range: Range<usize>,
}

impl PosixWalker<'_> {
    /// Returns what redirects the input of the command at `node`.
    ///
    /// A here-document or here-string gives its text. Any other redirect of
    /// the input, such as a file or a second one, gives an unknown. Which one
    /// the program reads is not worth working out. The byte where the
    /// redirects start comes too.
    ///
    /// `None` when the input is not redirected. `None` too when the command
    /// is part of a pipeline, where the tree does not tell which command a
    /// here-document is for.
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

    /// Returns what the redirects of a redirected statement are for its body.
    ///
    /// It is given when the body is a command.
    ///
    /// Asking the tree for a node's parent walks it from the top. A long
    /// line would pay for that at each command.
    pub(super) fn redirects(&self, statement: Node<'_>) -> Option<Redirected> {
        let body = statement
            .child_by_field_name("body")
            .filter(|body| body.kind() == node_kinds::COMMAND)?;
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

    /// Returns the `NAME` of `word`, an argument, when it is a `{NAME}` before a
    /// redirect.
    ///
    /// The `{NAME}` is one word to the grammar, or a concatenation. It is
    /// stuck to the redirect operator after it (`exec {fd}>out`,
    /// `exec {fd}>&-`). Bash opens a descriptor and puts its number in `NAME`.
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

    /// Returns the words the grammar took for more files of the redirects of `statement`.
    ///
    /// See [`Lost`]. With them comes the command they are arguments of. It is
    /// `None` when there are none. It is `None` too when the statement's body
    /// is a group, a loop, a branch or a subshell, which takes no arguments.
    /// The redirects are then unreadable (see the `file_redirect` arm of
    /// [`Self::node`]).
    pub(super) fn lost_words(&self, statement: Node<'_>) -> Option<Lost> {
        let (redirects, mut nodes, dashes) = self.lost_parts(statement);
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
        let command = if body.kind() == node_kinds::COMMAND {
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

    /// Returns the redirects of `statement` that hold words the grammar took for files.
    ///
    /// Each comes with those words and the `-` words the grammar dropped (see
    /// [`Self::lost_words`]).
    fn lost_parts<'n>(
        &self,
        statement: Node<'n>,
    ) -> (Vec<usize>, Vec<Node<'n>>, Vec<Range<usize>>) {
        let mut redirects = Vec::new();
        let mut nodes = Vec::new();
        let mut dashes = Vec::new();
        let mut cursor = statement.walk();
        for redirect in statement.children_by_field_name("redirect", &mut cursor) {
            // The redirects the grammar holds inside a here-document's
            // (`cat <<EOF > out -n`) are the command's too.
            let mut inner = redirect.walk();
            let held: Vec<Node<'_>> = if redirect.kind() == node_kinds::HEREDOC_REDIRECT {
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
        (redirects, nodes, dashes)
    }

    /// Collects the redirects of the input at `redirect`.
    ///
    /// This includes the ones the tree nests inside a here-document.
    ///
    /// Each is its text when it is one, and `None` when the program reads
    /// something else.
    fn inputs(&self, redirect: Node<'_>, inputs: &mut Vec<Option<Arg>>) {
        let on_input = match redirect.child_by_field_name("descriptor") {
            Some(descriptor) => unit::text(&descriptor, self.source) == "0",
            None => self
                .adjacent_descriptor(redirect)
                .is_none_or(|number| number == 0),
        };
        let mut cursor = redirect.walk();
        match redirect.kind() {
            node_kinds::HEREDOC_REDIRECT => {
                if on_input {
                    inputs.push(self.heredoc(redirect));
                }
                for child in redirect.named_children(&mut cursor) {
                    if matches!(
                        child.kind(),
                        node_kinds::FILE_REDIRECT | node_kinds::HERESTRING_REDIRECT
                    ) {
                        self.inputs(child, inputs);
                    }
                }
            }
            node_kinds::HERESTRING_REDIRECT if on_input => {
                let text = redirect
                    .named_children(&mut cursor)
                    .find(|child| child.kind() != node_kinds::FILE_DESCRIPTOR);
                inputs.push(text.and_then(|text| match self.arg(text) {
                    Arg::Known(text) => Some(Arg::Known(format!("{text}\n"))),
                    _ => None,
                }));
            }
            node_kinds::FILE_REDIRECT if on_input => {
                let operator = redirect
                    .children(&mut cursor)
                    .find(|child| !child.is_named())
                    .map(|child| unit::text(&child, self.source));
                if operator.is_some_and(|operator| operator.starts_with('<')) {
                    let downloads = redirect
                        .child_by_field_name("destination")
                        .filter(|to| to.kind() == node_kinds::PROCESS_SUBSTITUTION)
                        .is_some_and(|to| self.downloads(to));
                    inputs.push(downloads.then(|| Arg::Unknown(DOWNLOADED_INPUT.to_string())));
                }
            }
            _ => {}
        }
    }

    /// Returns the text of a here-document, when it is plain text.
    ///
    /// It is plain when the delimiter is quoted, or the body has nothing the
    /// shell would expand. A `<<-` takes the tabs off the front of each line.
    fn heredoc(&self, redirect: Node<'_>) -> Option<Arg> {
        let mut cursor = redirect.walk();
        let children: Vec<Node<'_>> = redirect.named_children(&mut cursor).collect();
        let start = children
            .iter()
            .find(|child| child.kind() == node_kinds::HEREDOC_START)?;
        let body = children
            .iter()
            .find(|child| child.kind() == node_kinds::HEREDOC_BODY)?;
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

    /// Walks `redirect`, a redirect of a file on a command whose own units are
    /// `own`.
    ///
    /// The shell opens the file before the command runs. So when the command
    /// moves the line (`cd sub < f`), the file is read from the folder the
    /// command starts in, not the one it goes to.
    pub(super) fn walk_redirect(
        &mut self,
        redirect: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        own: Range<usize>,
    ) {
        let naming = self.file_naming(redirect);
        let from = self.split.starts_in(own, naming);
        self.walk_redirect_from(redirect, stage, level, from);
    }

    /// Walks `redirect`, a redirect of a file the shell opens from a folder.
    ///
    /// The folder is the one `from` sets.
    pub(super) fn walk_redirect_from(
        &mut self,
        redirect: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        from: OpensFrom,
    ) {
        let outer = self.split.open_redirects_from(from);
        self.walk(redirect, stage, level + 1);
        self.split.open_redirects_from(outer);
    }

    /// Reads the backtick substitutions in the body of an unquoted here-document.
    ///
    /// The shell runs them as it does a `$(…)`, and the grammar does not read
    /// them. Each is read as a script of its own. What cannot be read is
    /// `Unreadable`:
    /// - a backtick that never closes;
    /// - one in a part the grammar read itself (`${x:-`…`}`);
    /// - one in a here-document that sits in a backtick substitution. The
    ///   outer one takes a backslash off first, so the body is not what it
    ///   looks like.
    pub(super) fn heredoc_backticks(&mut self, redirect: Node<'_>) {
        let mut cursor = redirect.walk();
        let parts: Vec<Node<'_>> = redirect.children(&mut cursor).collect();
        let quoted = parts.iter().any(|part| {
            part.kind() == node_kinds::HEREDOC_START
                && unit::text(part, self.source).contains(['\'', '"', '\\'])
        });
        let strips = parts
            .iter()
            .any(|part| !part.is_named() && unit::text(part, self.source) == "<<-");
        let Some(body) = parts
            .iter()
            .find(|part| part.kind() == node_kinds::HEREDOC_BODY)
        else {
            return;
        };
        if quoted {
            return;
        }
        let escaped = self.in_escaped_backticks(redirect);
        let text = unit::text(body, self.source);
        if !escaped && !text.contains('`') {
            return;
        }
        let ReadParts {
            ranges: skip,
            unread_backtick,
        } = self.read_parts(*body);
        let inner = unread_backtick || escaped;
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

    /// Whether `redirect` sits in a backtick substitution that holds an escaped
    /// backtick.
    ///
    /// The grammar ends a backtick substitution at the first backtick, one a
    /// backslash escapes too, so what it holds around an unquoted here-document
    /// is not what the shell reads.
    fn in_escaped_backticks(&self, redirect: Node<'_>) -> bool {
        let mut escaped = false;
        let mut within = redirect.parent();
        while let Some(parent) = within {
            escaped |= parent.kind() == node_kinds::COMMAND_SUBSTITUTION
                && unit::text(&parent, self.source).starts_with('`')
                && unit::text(&parent, self.source).contains("\\`");
            within = parent.parent();
        }
        escaped
    }

    /// Returns the parts of a here-document's `body` the grammar read itself.
    ///
    /// They are ranges in the body. The answer also tells whether any of them
    /// holds a backtick the grammar did not read as a substitution.
    fn read_parts(&self, body: Node<'_>) -> ReadParts {
        let from = body.start_byte();
        let mut cursor = body.walk();
        let mut skip = Vec::new();
        let mut inner = false;
        for part in body.named_children(&mut cursor) {
            // The body's plain text between expansions is a part of the tree
            // too, but not one the grammar read: `backtick_codes` scans it.
            if matches!(
                part.kind(),
                node_kinds::HEREDOC_CONTENT | node_kinds::HEREDOC_END
            ) {
                continue;
            }
            let range =
                part.start_byte().saturating_sub(from)..part.end_byte().saturating_sub(from);
            inner |= part.kind() != node_kinds::COMMAND_SUBSTITUTION
                && unit::text(&part, self.source).contains('`');
            skip.push(range);
        }
        ReadParts {
            ranges: skip,
            unread_backtick: inner,
        }
    }

    /// Walks a here-document's redirect.
    ///
    /// The grammar holds the redirects written after its start (`<<EOF < f`)
    /// inside it. The value `from` may tell where the statement it belongs to
    /// opens its redirects from. Then they are placed like any redirect of
    /// that statement.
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
                Some(from) if child.kind() == node_kinds::FILE_REDIRECT => {
                    self.walk_redirect_from(*child, stage, level, from.clone());
                }
                _ => {
                    self.walk_in(*child, stage, level + 1, super::Job::at(&children, at));
                }
            }
        }
    }

    /// Returns the word kept for the file of `redirect` (see [`PosixWalker::files`]).
    pub(super) fn file_word(&self, redirect: Node<'_>) -> Option<usize> {
        let destination = redirect.child_by_field_name("destination")?;
        self.files.get(&destination.id()).copied()
    }

    /// Returns how `redirect` is written on `node`, the command, group or loop it
    /// is on.
    pub(super) fn written(&self, redirect: Node<'_>, node: Node<'_>) -> RedirectForm {
        RedirectForm {
            descriptor: self.descriptor(redirect),
            copies: self.copied_descriptor(redirect),
            width: node.end_byte().saturating_sub(node.start_byte()),
            from: self.opened.get(&redirect.id()).cloned().unwrap_or_default(),
            placed: None,
        }
    }

    /// Returns the descriptor a redirect copies by number (`3` in `>&3`).
    ///
    /// A move (`>&3-`) copies it too. A dynamic word (`>&$fd`) names none.
    fn copied_descriptor(&self, redirect: Node<'_>) -> Option<u64> {
        let mut cursor = redirect.walk();
        let operator = redirect
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        if !matches!(operator, Some("<&" | ">&")) {
            return None;
        }
        let word = self.arg(redirect.child_by_field_name("destination")?);
        let text = word.known()?;
        let number = text.strip_suffix('-').unwrap_or(text);
        number
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| number.parse().ok())
            .flatten()
    }

    /// Returns the number of the descriptor a redirect is written on (`3` in `3< file`).
    ///
    /// When it writes none, it is the one its operator copies or closes:
    /// `<&4` is the input's, `>&4` the output's. `None` when it names none, or
    /// a name (`{fd}`).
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

    /// Returns the number written right against `redirect` that the grammar did not read.
    ///
    /// It has a blank or nothing before it. The grammar took it for a word of
    /// the redirect before, or of the command, not the redirect's descriptor.
    /// An example is `0` in `bash 3< x.sh 0<&3`, which the shell reads as its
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

    /// Whether `node` is a redirect that opens a descriptor on no file the line names.
    ///
    /// Such a redirect is a here-string or a here-document. It is also a copy
    /// or a close of another descriptor (`3<&4`, `3<&-`). The shell applies
    /// these to the descriptor as it does a file, in the order the redirects
    /// are written.
    pub(super) fn opens_no_file(&self, node: Node<'_>) -> bool {
        match node.kind() {
            node_kinds::HERESTRING_REDIRECT | node_kinds::HEREDOC_REDIRECT => true,
            node_kinds::FILE_REDIRECT => self.file_redirect(node).is_none(),
            _ => false,
        }
    }

    /// Notes a redirect that gives an input from another descriptor (`<&3`).
    pub(super) fn note_input_copy(&mut self, node: Node<'_>) {
        if node.kind() == node_kinds::FILE_REDIRECT && self.file_redirect(node).is_none() {
            self.split.note_input_copied();
        }
    }

    /// Returns the file a redirect names, and which way it moves data.
    ///
    /// The answer is `None` for any other node, or a descriptor.
    pub(super) fn file_redirect(&self, node: Node<'_>) -> Option<(Arg, RedirectFlow)> {
        if node.kind() != node_kinds::FILE_REDIRECT {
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
        let flow = if matches!(operator, Some("<" | "<>")) {
            RedirectFlow::Input
        } else {
            RedirectFlow::Output
        };
        Some((self.arg(destination), flow))
    }

    /// Returns the text a here-string or unquoted here-document feeds, as the source
    /// writes it.
    ///
    /// This is when it holds an expansion, as in `<<< "$k"` or `<<EOF` with
    /// `$k` in its body. What a substitution in it runs is a unit of its own.
    pub(super) fn fed_text(&self, node: Node<'_>) -> Option<Arg> {
        let mut cursor = node.walk();
        let text = match node.kind() {
            node_kinds::HERESTRING_REDIRECT => {
                let arg = self.arg(node.named_children(&mut cursor).next()?);
                return arg.is_unknown().then_some(arg);
            }
            node_kinds::HEREDOC_REDIRECT => {
                let body = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == node_kinds::HEREDOC_BODY)?;
                let mut cursor = body.walk();
                body.named_children(&mut cursor)
                    .filter(|part| {
                        matches!(
                            part.kind(),
                            node_kinds::SIMPLE_EXPANSION | node_kinds::EXPANSION
                        )
                    })
                    .map(|part| unit::text(&part, self.source))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            _ => return None,
        };
        (!text.is_empty()).then_some(Arg::Unknown(text))
    }

    /// Returns the text a here-string or a here-document feeds, as written.
    ///
    /// It is given whether or not it holds an expansion, and is a template when
    /// it does. It is the statements a database client reads from its input.
    pub(super) fn fed_literal(&self, node: Node<'_>) -> Option<Arg> {
        let mut cursor = node.walk();
        match node.kind() {
            node_kinds::HERESTRING_REDIRECT => {
                Some(self.arg(node.named_children(&mut cursor).next()?))
            }
            node_kinds::HEREDOC_REDIRECT => Some(self.heredoc_literal(node)),
            _ => None,
        }
    }

    /// Returns the text the here-document of `node` feeds, as written (see
    /// [`Self::fed_literal`]).
    fn heredoc_literal(&self, node: Node<'_>) -> Arg {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let kind = |kind: &str| children.iter().find(|child| child.kind() == kind);
        let body = kind(node_kinds::HEREDOC_BODY);
        let opened = kind(node_kinds::HEREDOC_START).map(|start| start.end_position().row);
        // A first line that starts with a backslash is read as
        // arguments of the redirect, not as the start of the body.
        // The body is what is on the lines after the one that opens
        // it.
        let mut arguments = node.walk();
        let lost: Vec<Node<'_>> = node
            .children_by_field_name("argument", &mut arguments)
            .filter(|argument| opened.is_some_and(|row| argument.start_position().row > row))
            .collect();
        let from = lost
            .iter()
            .map(Node::start_byte)
            .chain(body.map(Node::start_byte))
            .min();
        let end = kind(node_kinds::HEREDOC_END)
            .map(Node::start_byte)
            .or_else(|| body.map(Node::end_byte));
        let (Some(from), Some(end)) = (from, end) else {
            return Arg::Known(String::new());
        };
        // From the start of its line.
        let from = self
            .source
            .get(..from)
            .and_then(|before| before.rfind('\n'))
            .map_or(0, |newline| newline + 1);
        let raw = source_text::slice(self.source, from..end);
        // The delimiter is quoted when any part of it is: `'EOF'`,
        // `"EOF"`, `\EOF`.
        let quoted = kind(node_kinds::HEREDOC_START)
            .is_some_and(|start| unit::text(start, self.source).contains(['\'', '"', '\\']));
        let strips = node
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .is_some_and(|operator| unit::text(&operator, self.source) == "<<-");
        // Whether an expansion in the body runs a command, as the
        // grammar reads it: a quoted delimiter expands nothing.
        let delimiter = if quoted {
            Delimiter::Quoted
        } else {
            Delimiter::Unquoted {
                runs: lost.iter().copied().chain(body.copied()).any(runs_command),
            }
        };
        let strips = if strips { Tabs::Stripped } else { Tabs::Kept };
        heredoc_fed(raw, strips, delimiter)
    }

    /// Reads a redirect that writes.
    ///
    /// These are `>`, `>>`, `&>`, `>|`, `<>`, and `>&` to a file rather than a
    /// descriptor.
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
        if destination.kind() == node_kinds::PROCESS_SUBSTITUTION && self.downloads(destination) {
            self.split
                .note_download(unit::text(&destination, self.source));
        }
        let end = cut_chain(destination, self.source).end;
        let file = self.spot(destination.start_byte()..end, &target, WordSpan::Whole);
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
        let before = self.split.qualify_dotglob(self.qualified(destination));
        self.redirect_at(operator, destination, target, file);
        self.split.restore_dotglob_qualified(before);
    }

    /// Notes what a redirect to `destination` reads and writes.
    ///
    /// It is read once the words of the destination have their `(D)` qualifier.
    fn redirect_at(
        &mut self,
        operator: Option<&str>,
        destination: Node<'_>,
        target: Arg,
        file: Option<usize>,
    ) {
        // `effect` judges where a read comes from. Bash opens
        // `/dev/tcp/HOST/PORT` itself, so a read from it is a connection.
        // Zsh with `extendedglob` on opens what its reading of the word
        // matches, and bash opens the word as written. Both are judged. A
        // quoted `~` is judged both ways too (see `literal_tilde`).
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
    }
}

/// The parts of a here-document's body the grammar read itself.
struct ReadParts {
    /// The parts, as ranges in the body.
    ranges: Vec<Range<usize>>,
    /// Whether one of them holds a backtick the grammar did not read as a
    /// substitution.
    unread_backtick: bool,
}
