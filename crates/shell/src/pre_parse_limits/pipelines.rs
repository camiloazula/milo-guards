//! Two counts taken byte by byte.
//!
//! They count the brackets open at once, and the pipes of each POSIX pipeline.

use super::posix_literals::breaks_word;
use super::{MAX_LINE_PIPES, MAX_PIPES};
use crate::unit::MAX_TREE_DEPTH;
use crate::Shell;

/// The brackets a script opens and has not closed, counted byte by byte.
///
/// Each kind is counted apart, so a closer counts off only its own kind:
///
/// - `(` in every shell;
/// - `${` in a POSIX shell, where a `{` elsewhere is a word as often as a
///   group;
/// - `{` and `[` in PowerShell, which open a block, a hash table, a variable's
///   name (`${…}`), a type or an index.
///
/// The grammars are slow to find a line of these unreadable. cmd's grammar
/// takes time that grows with the square of the depth. PowerShell's lexer reads
/// on to the next `}` at each `${`. The grammars recover from an error at each
/// one, up to a second at the length limit. The count reads the line once.
#[derive(Default)]
pub(super) struct Openers {
    parens: usize,
    braces: usize,
    squares: usize,
}

impl Openers {
    /// Counts the byte at `at`.
    ///
    /// Returns whether more brackets are now open than a parse tree is walked
    /// deep.
    pub(super) fn too_deep(&mut self, bytes: &[u8], at: usize, shell: Shell) -> bool {
        let count = match bytes.get(at) {
            Some(b'(' | b')') => &mut self.parens,
            Some(b'{') if shell == Shell::PowerShell => &mut self.braces,
            Some(b'{') if shell == Shell::Posix && at > 0 && bytes[at - 1] == b'$' => {
                &mut self.braces
            }
            // Only a `${` is counted in a POSIX shell, but any `}` may
            // close it.
            Some(b'}') if shell != Shell::Cmd => &mut self.braces,
            Some(b'[' | b']') if shell == Shell::PowerShell => &mut self.squares,
            _ => return false,
        };
        if matches!(bytes.get(at), Some(b')' | b'}' | b']')) {
            *count = count.saturating_sub(1);
            return false;
        }
        *count += 1;
        self.parens + self.braces + self.squares > MAX_TREE_DEPTH
    }
}

/// The pipes of each POSIX pipeline, counted byte by byte over the code
/// (see [`MAX_PIPES`]).
#[derive(Default)]
pub(super) struct Pipelines {
    /// The pipes of the pipeline the count is in.
    pub(super) piped: usize,
    /// The pipes of the line so far.
    ///
    /// They count this script and the scripts read before it.
    pub(super) total: usize,
    /// The pipes of the pipeline a separator just ended.
    ///
    /// A `|` right after the separator is an error, which the grammar reads as
    /// going on with that pipeline.
    pub(super) held: Option<usize>,
    /// The brackets and compound commands open, innermost last.
    ///
    /// Each has the pipes counted when it opened: a list inside it ends a
    /// pipeline only back to there.
    pub(super) open: Vec<(Group, usize)>,
    /// Whether a word that starts now is in command position.
    ///
    /// In command position, a reserved word counts as one.
    pub(super) command: bool,
    /// The last byte of code before this one that is not a blank.
    pub(super) last: u8,
    /// Whether the next byte is escaped.
    ///
    /// It is when a backslash that is not itself escaped comes right before it.
    pub(super) escaping: bool,
    /// Whether the byte just before this one was escaped.
    pub(super) after_escaped: bool,
}

/// A bracket or compound command a pipeline may go on around.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Paren,
    Brace,
    Test,
    If,
    Loop,
    Case,
}

impl Pipelines {
    /// Counts the byte of code at `at`.
    ///
    /// Returns whether the pipeline it is in now has too many pipes.
    ///
    /// A line break is the last byte. `counted` says whether a pipe here counts
    /// for the whole line too.
    pub(super) fn too_many(&mut self, bytes: &[u8], at: usize, counted: bool) -> bool {
        let byte = bytes.get(at).copied().unwrap_or(b'\n');
        // A byte a backslash escapes is part of a word whatever it is. A `;`
        // or `&` ends nothing. A `|` is neither the first nor the second of
        // a `||`. So `\||` is two pipes, one of them escaped, as `\|` alone
        // is. The escaped one pipes nothing, but the count errs towards more.
        let escaped = self.escaping;
        self.escaping = !escaped && byte == b'\\';
        let before_escaped = std::mem::replace(&mut self.after_escaped, escaped);
        if matches!(byte, b' ' | b'\t') {
            return false;
        }
        let before = at.checked_sub(1).and_then(|at| bytes.get(at)).copied();
        let after = bytes.get(at + 1).copied();
        let last = std::mem::replace(&mut self.last, byte);
        let separator = match byte {
            // `||` is a list, not a pipe.
            b'|' if !escaped
                && (after == Some(b'|') || (before == Some(b'|') && !before_escaped)) =>
            {
                true
            }
            b'|' => {
                if let Some(held) = self.held.take() {
                    self.piped = self.piped.max(held);
                }
                self.piped += 1;
                // The grammar reads an escaped `|` as no pipe, and a
                // here-document's body as text. Neither adds work to the
                // line, though the pipeline's count errs towards more.
                self.total += usize::from(counted && !escaped);
                self.command = true;
                return self.piped > MAX_PIPES || self.total > MAX_LINE_PIPES;
            }
            // `|&`, `>&`, `<&` and `&>` are not lists.
            b'&' => {
                let redirect = matches!(before, Some(b'|' | b'<' | b'>')) && !before_escaped;
                !escaped && !redirect && after != Some(b'>')
            }
            b';' => !escaped,
            // A line break after a `|` goes on with the pipeline. A line
            // break that a backslash escapes joins the lines. It is escaped
            // after an odd run of backslashes, so not after `\\\\`.
            b'\n' => last != b'|' && !escaped,
            _ => false,
        };
        if separator {
            let base = self.open.last().map_or(0, |(_, base)| *base);
            self.held = Some(self.held.map_or(self.piped, |held| held.max(self.piped)));
            self.piped = base;
            self.command = true;
            return false;
        }
        if matches!(byte, b'&' | b'\n' | b'<' | b'>') {
            return false;
        }
        self.held = None;
        match byte {
            b'(' => {
                self.opened(Group::Paren);
                self.command = true;
            }
            // In a `case`, a `)` that opened nothing ends a pattern.
            b')' if self.open.last().map(|(group, _)| *group) == Some(Group::Case) => {
                self.command = true;
            }
            b')' => {
                self.closed(Group::Paren);
                self.command = false;
            }
            _ if before.is_none_or(breaks_word) => {
                let word = &bytes[at..];
                let word = &word[..word
                    .iter()
                    .position(|byte| breaks_word(*byte))
                    .unwrap_or(word.len())];
                self.word(word);
            }
            _ => {}
        }
        false
    }

    /// Reads a word, which may be a reserved one.
    fn word(&mut self, word: &[u8]) {
        let command = std::mem::replace(&mut self.command, false);
        if !command {
            if word == b"]]" {
                self.closed(Group::Test);
            }
            return;
        }
        match word {
            b"if" => self.opened(Group::If),
            b"while" | b"until" => self.opened(Group::Loop),
            b"for" | b"select" => {
                self.opened(Group::Loop);
                return;
            }
            b"case" => {
                self.opened(Group::Case);
                return;
            }
            b"{" => self.opened(Group::Brace),
            b"[[" => {
                self.opened(Group::Test);
                return;
            }
            b"then" | b"else" | b"elif" | b"do" | b"!" | b"time" => {}
            b"fi" => return self.closed(Group::If),
            b"done" => return self.closed(Group::Loop),
            b"esac" => return self.closed(Group::Case),
            b"}" => return self.closed(Group::Brace),
            _ => return,
        }
        self.command = true;
    }

    fn opened(&mut self, group: Group) {
        self.open.push((group, self.piped));
    }

    /// Closes `group` if it is the innermost one open.
    ///
    /// A word or bracket that closes another kind is an error, and closes
    /// nothing.
    fn closed(&mut self, group: Group) {
        if self.open.last().map(|(open, _)| *open) == Some(group) {
            self.open.pop();
        }
    }
}
