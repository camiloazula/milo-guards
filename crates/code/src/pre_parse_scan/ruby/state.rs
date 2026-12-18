//! The state of the Ruby scan: its stack and what it met on the line.

use crate::parse_budget::MAX_TREE_DEPTH;
use crate::pre_parse_scan::Next;

use super::MAX_RUBY_LITERALS;

/// What a literal is, for the scanner's questions to the host's C library.
///
/// The grammar's scanner asks the library about the characters in it (see
/// [`host_chars_ruby`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lit {
    /// A string, a symbol, a command string, or a `%` literal of no other kind.
    Plain,
    /// A `%w`, `%W`, `%i` or `%I` literal: its words end at a space.
    Words,
    /// A regular expression, `/…/` or `%r(…)`: its flags follow.
    Regex,
}

/// The `?` of conditionals whose `:` the scan has not met, and a colon seen.
///
/// It also notes whether the scan has met one's colon in the statement.
#[derive(Default)]
pub(super) struct Conditionals {
    /// How many conditionals are open, each with its `:` still to come.
    ///
    /// A `:` right after a value, with one open, may be its colon. The grammar
    /// reads that colon, and it starts no symbol.
    pub(super) open: usize,
    /// Whether a name after a colon may be a call or a value operated on.
    ///
    /// Given a literal or a heredoc, the grammar reads such a name as a call or as
    /// a value operated on. The scan cannot tell which.
    pub(super) colon: bool,
}

/// A literal on the Ruby scan's stack: what ends it, what it reads, its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Quote {
    /// The byte that closes it.
    pub(super) close: u8,
    /// The byte that opens it again inside it (a `%` literal's paired
    /// delimiter), or none.
    pub(super) open: u8,
    /// Whether it reads `#{…}`.
    pub(super) interp: bool,
    /// How deep it nests its delimiter.
    pub(super) nest: usize,
    /// What it is.
    pub(super) kind: Lit,
}

/// What a frame of the Ruby scan's stack is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rb {
    /// An opening bracket of code.
    Bracket(u8),
    /// A block a keyword opened, up to its `end`.
    ///
    /// It notes whether the head of a loop is still open. A `do` there is the
    /// loop's own.
    Block { head: bool },
    /// A literal.
    Text(Quote),
    /// The code of a `#{…}` field.
    Field,
    /// The body of a heredoc.
    Heredoc {
        /// The heredoc's place among the heredocs.
        index: usize,
        /// Whether the scan is at the start of one of its lines.
        at_line_start: bool,
    },
}

impl Quote {
    /// Returns a literal that closes at `close`, with its other fields at their start.
    ///
    /// No delimiter opens it again, and it is not nested.
    pub(super) fn new(close: u8, interp: bool, kind: Lit) -> Self {
        Self {
            close,
            open: 0,
            interp,
            nest: 0,
            kind,
        }
    }

    /// Returns a literal that closes at `close` and reads `#{…}`.
    ///
    /// Its other fields are at their start, as [`Self::new`] sets them.
    pub(super) fn interpolating(close: u8, kind: Lit) -> Self {
        Self::new(close, true, kind)
    }
}

/// A heredoc the Ruby scan met.
///
/// It holds the heredoc's word, whether its end may be indented (`<<-`, `<<~`),
/// and whether it reads `#{…}`.
pub(super) struct Heredoc {
    pub(super) word: Vec<u8>,
    pub(super) indent: bool,
    pub(super) interp: bool,
}

/// The Ruby scan's state.
#[derive(Default)]
pub(super) struct RubyScan {
    pub(super) frames: Vec<Rb>,
    pub(super) levels: usize,
    pub(super) most: usize,
    pub(super) literals: usize,
    /// The scanner's limits the code goes past (see [`ruby`]).
    pub(super) marks: usize,
    /// The characters past ASCII the scanner may ask the host's C library about.
    ///
    /// They are counted where the code holds them and the scanner may ask (see
    /// [`host_chars_ruby`]).
    pub(super) classed: usize,
    pub(super) heredocs: Vec<Heredoc>,
    /// The heredocs started on this line, whose bodies start at its end.
    pub(super) pending: Vec<usize>,
    /// The heredocs whose bodies come after the one being read, in order.
    ///
    /// One body is open at a time, as the grammar reads them.
    pub(super) queue: Vec<usize>,
    pub(super) next: Next,
    /// Whether the last token was a name that may be a call.
    ///
    /// Such a call may take an argument after a space (`p /a/`, `puts <<A`).
    pub(super) command: bool,
    /// Whether the scan is unsure of what the text is.
    ///
    /// It is unsure to the end of the line or to the end of the code. Every opener
    /// counts, and no closer closes.
    pub(super) unsure: bool,
    pub(super) unsure_to_end: bool,
    /// The conditionals of the statement (see [`Conditionals`]).
    pub(super) conditionals: Conditionals,
    /// Where the line of the last `#$` or `#@` in a heredoc's body ends.
    ///
    /// It also holds whether that line ends with the heredoc's word (see
    /// [`host_chars_ruby::line_ends_with`]). Each line is read once.
    pub(super) word_line: Option<(usize, bool)>,
}

impl RubyScan {
    pub(super) fn push(&mut self, frame: Rb) {
        if matches!(frame, Rb::Text(_)) {
            self.literals += 1;
            if self.literals > MAX_RUBY_LITERALS {
                self.marks += 1;
            }
        }
        self.frames.push(frame);
        self.levels += 1;
        self.most = self.most.max(self.levels);
    }

    pub(super) fn pop(&mut self) {
        if let Some(frame) = self.frames.pop() {
            self.levels -= 1;
            if matches!(frame, Rb::Text(_)) {
                self.literals -= 1;
            }
        }
    }

    pub(super) fn top(&self) -> Option<Rb> {
        self.frames.last().copied()
    }

    pub(super) fn set_top(&mut self, frame: Rb) {
        if let Some(top) = self.frames.last_mut() {
            *top = frame;
        }
    }

    /// Makes the scan unsure from here.
    ///
    /// It is unsure to the end of the code in two cases:
    /// - a heredoc's body is to come;
    /// - the rest of the line may start what a line's end does not end: a literal,
    ///   a heredoc, or a line that goes on.
    ///
    /// Otherwise it is unsure to the end of the line.
    pub(super) fn doubt(&mut self, text: &[u8], at: usize) {
        self.unsure = true;
        let rest = text.get(at + 1..).unwrap_or_default();
        let rest = rest.split(|&b| b == b'\n').next().unwrap_or_default();
        if !self.pending.is_empty() || rest.iter().any(|b| b"\"'`%/\\?:".contains(b) || *b == b'<')
        {
            self.unsure_to_end = true;
        }
    }

    /// Whether the scan has seen enough to refuse the code.
    pub(super) fn refused(&self) -> bool {
        self.most > MAX_TREE_DEPTH || self.marks > 0
    }
}
