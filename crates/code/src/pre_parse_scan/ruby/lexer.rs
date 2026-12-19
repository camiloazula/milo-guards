//! The lexer of the Ruby scan, which walks the code once, byte by byte.
//!
//! It keeps what the tokens before a byte say about what the byte may start.
//!
//! A step of the walk reads one byte in the region the scan is in. The region
//! is text the scan is unsure of, a literal, a heredoc's body, or code. The
//! step answers with the [`RubyFlow`] the walk goes on in.

use std::cell::OnceCell;

use super::names::ruby_space;
use super::raw::raw_depth;
use super::state::{Conditionals, Rb, RubyScan};
use crate::pre_parse_scan::{host_chars_ruby as host_ruby, Next, Scanned};

mod literal;
mod operator;
mod unsure;
mod word;

/// Where the walk goes on after a step of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RubyFlow {
    /// The step read what it found: go on with the byte the cursor is at.
    Next,
    /// The scan is done.
    End,
    /// The step left the byte unread: the next step reads it.
    Onward,
}

/// What the last token was, when the token after it reads differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LastToken {
    /// Any other.
    Other,
    /// After `def`, a method's name follows, which may be an operator.
    Def,
    /// After `class`, `class << self` may follow.
    Class,
    /// A `.`, `&.` or `::`: a member's name follows, which is no keyword.
    Member,
    /// After `return`, an `if` ends the statement (`return if x`).
    Return,
    /// A symbol: an operator's symbol after it is one too (`alias :a :<<`).
    Symbol,
}

/// What was true before the token the walk is at.
#[derive(Debug, Clone, Copy)]
pub(super) struct Before {
    /// Whether the token before was a name that may be a call.
    ///
    /// Such a call may take an argument after a space (`p /a/`, `puts <<A`).
    pub(super) command: bool,
    /// The token before.
    pub(super) last: LastToken,
    /// Whether an `alias` or an `undef` still waits for this token as a name.
    ///
    /// The grammar may then read a backtick or a `<` as the operator's name
    /// (`` alias `a ``, `alias <<A`).
    pub(super) naming: bool,
    /// Whether the token before was a `..`.
    ///
    /// After `.. x` the grammar reads a `/`, a `%` or a `<<` as an operator. The
    /// scan reads each as the start of a literal.
    pub(super) range: bool,
}

/// Where the walk is in its line.
#[derive(Debug)]
struct Line {
    /// The walk is at the start of a line.
    start: bool,
    /// Whether the last line that held a token left a statement open.
    ///
    /// A `.` or an operator at its end leaves it open, as in `x = 1 +`. `__END__`
    /// ends the code only after a statement is done.
    continues: bool,
    /// This line holds a token.
    tokens: bool,
}

/// What a `..` before the token tells.
///
/// After `.. x` the grammar reads a `/`, a `%` or a `<<` as an operator. The
/// scan reads each as the start of a literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Range {
    /// No `..` before.
    None,
    /// A `..` came last.
    Dots,
    /// The last name came right after a `..`.
    Named,
}

/// What the walk counts of the text it is unsure of.
#[derive(Debug, Default)]
struct Doubtful {
    /// The openers a `%` literal's delimiter may be.
    openers: usize,
    /// The heredocs the line may start.
    heredocs: usize,
}

/// The scan of Ruby code: where it is in the code, and what it met.
pub(super) struct RubyLexer<'t> {
    code: &'t str,
    text: &'t [u8],
    scan: RubyScan,
    /// Where the walk is in the code.
    at: usize,
    line: Line,
    last: LastToken,
    /// How many names an `alias` (two) or an `undef` (one) still waits for.
    names: usize,
    /// Whether a `defined?` still waits for its operand: a line that ends
    /// there goes on.
    defined_wait: bool,
    range: Range,
    /// Where the last name past ASCII that a `!` or a `:` ends starts.
    ///
    /// It is read when first needed.
    late: OnceCell<Option<usize>>,
    /// Where the next literal's opener or line feed is, after an operator's last symbol.
    next_mark: usize,
    doubtful: Doubtful,
}

impl<'t> RubyLexer<'t> {
    /// Returns a lexer at the start of `code`.
    pub(super) fn new(code: &'t str) -> Self {
        Self {
            code,
            text: code.as_bytes(),
            scan: RubyScan::default(),
            at: 0,
            line: Line {
                start: true,
                continues: false,
                tokens: false,
            },
            last: LastToken::Other,
            names: 0,
            defined_wait: false,
            range: Range::None,
            late: OnceCell::new(),
            next_mark: 0,
            doubtful: Doubtful::default(),
        }
    }

    /// Walks the whole code, and returns what the scan found in it.
    pub(super) fn run(mut self) -> Scanned {
        while self.at < self.text.len() && !self.scan.refused() {
            let byte = self.text[self.at];
            let mut flow = self.region(byte);
            if flow == RubyFlow::Onward {
                flow = self.layout(byte);
            }
            if flow == RubyFlow::Onward {
                flow = self.token(byte);
            }
            match flow {
                RubyFlow::End => break,
                RubyFlow::Next => {}
                RubyFlow::Onward => self.at += 1,
            }
        }
        Scanned {
            depth: self.scan.most,
            marks: self.scan.marks,
            classed: self.scan.classed,
            raw_depth: raw_depth(self.text),
            ..Scanned::default()
        }
    }

    /// Marks the text from here as one the scan is unsure of.
    fn doubt(&mut self) {
        self.scan.doubt(self.text, self.at);
    }

    /// Marks the text from here to the end of the code as unsure.
    fn doubt_to_end(&mut self) {
        self.doubt();
        self.scan.unsure_to_end = true;
    }

    /// Runs the step of the region the byte is in.
    ///
    /// The region is text the scan is unsure of, a literal, or a heredoc's body. In
    /// code the step is [`RubyFlow::Onward`].
    fn region(&mut self, byte: u8) -> RubyFlow {
        if self.scan.unsure {
            self.in_unsure(byte);
            return RubyFlow::Next;
        }
        match self.scan.top() {
            Some(Rb::Text(quote)) => {
                self.in_literal(byte, quote);
                RubyFlow::Next
            }
            Some(Rb::Heredoc {
                index,
                at_line_start: start,
            }) => self.in_heredoc(byte, index, start),
            _ => RubyFlow::Onward,
        }
    }

    /// Runs the step of what the code lays out.
    ///
    /// It lays out where a line starts, where a line ends, a blank or a
    /// comment.
    fn layout(&mut self, byte: u8) -> RubyFlow {
        if self.line.start {
            self.line.start = false;
            let flow = self.at_line_start();
            if flow != RubyFlow::Onward {
                return flow;
            }
        }
        self.scan.classed += host_ruby::in_code(self.code, self.at);
        match byte {
            b'\n' => {
                self.newline();
                RubyFlow::Next
            }
            b'\r'
                if !self.scan.pending.is_empty() && self.text.get(self.at + 1) != Some(&b'\n') =>
            {
                // The grammar starts a heredoc's body after a carriage return.
                self.doubt_to_end();
                RubyFlow::Next
            }
            b' ' | b'\t' | b'\r' | 0x0b | 0x0c => {
                if self.scan.command {
                    self.scan.next = Next::Either;
                }
                self.at += 1;
                RubyFlow::Next
            }
            b'\\' if matches!(self.text.get(self.at + 1), Some(b'\n')) => {
                self.at += 2;
                RubyFlow::Next
            }
            b'#' => {
                while self.at < self.text.len() && self.text[self.at] != b'\n' {
                    self.at += 1;
                }
                RubyFlow::Next
            }
            _ => RubyFlow::Onward,
        }
    }

    /// Reads the start of a line.
    ///
    /// A line may start a `=begin` comment that runs to its `=end`, or hold
    /// `__END__`, which ends the code.
    fn at_line_start(&mut self) -> RubyFlow {
        let text = self.text;
        let at = self.at;
        if text[at..].starts_with(b"=begin") && text.get(at + 6).is_none_or(|&b| ruby_space(b)) {
            // A comment to a line that starts with `=end`.
            let mut from = at;
            loop {
                let Some(found) = text[from..].iter().position(|&b| b == b'\n') else {
                    self.at = text.len();
                    break;
                };
                from += found + 1;
                if text[from..].starts_with(b"=end")
                    && text.get(from + 4).is_none_or(|&b| ruby_space(b))
                {
                    self.at = text[from..]
                        .iter()
                        .position(|&b| b == b'\n')
                        .map_or(text.len(), |end| from + end);
                    break;
                }
            }
            return RubyFlow::Next;
        }
        // `__END__` alone on its line, as Ruby ends the code there, and the
        // grammar only at the top level (not inside a bracket, a block or a
        // field, where it is a name).
        let rest = text.get(at + 7..).unwrap_or_default();
        if self.scan.frames.is_empty()
            && !self.line.continues
            && text[at..].starts_with(b"__END__")
            && (rest.is_empty() || rest.starts_with(b"\n") || rest.starts_with(b"\r\n"))
        {
            return RubyFlow::End;
        }
        RubyFlow::Onward
    }

    /// Ends the line at a line feed in code.
    ///
    /// It ends the statement too, unless the statement goes on. The bodies of the
    /// heredocs the line started follow.
    fn newline(&mut self) {
        self.end_head();
        self.at += 1;
        self.line.start = true;
        if self.last == LastToken::Return {
            self.last = LastToken::Other;
        }
        if std::mem::take(&mut self.line.tokens) {
            self.line.continues = self.scan.next == Next::Operand
                || self.last == LastToken::Member
                || self.names > 0
                || self.defined_wait
                || self.scan.conditionals.open > 0;
        }
        if self.scan.next != Next::Operand {
            // A statement ended: no conditional is open.
            self.scan.conditionals = Conditionals::default();
        }
        self.scan.next = Next::Operand;
        self.scan.command = false;
        if !self.scan.pending.is_empty() {
            self.start_heredoc_bodies();
        }
    }

    /// Starts the bodies of the heredocs the line started, one after the other.
    ///
    /// The first is on top.
    fn start_heredoc_bodies(&mut self) {
        if self
            .scan
            .frames
            .iter()
            .any(|frame| matches!(frame, Rb::Heredoc { .. }))
        {
            self.doubt_to_end();
            return;
        }
        let mut pending = std::mem::take(&mut self.scan.pending);
        let first = pending.remove(0);
        self.scan.queue = pending;
        self.scan.push(Rb::Heredoc {
            index: first,
            at_line_start: true,
        });
    }

    /// Runs the step of a token of code.
    ///
    /// The token is a name, a number, an operator, a bracket or the start of a
    /// literal.
    fn token(&mut self, byte: u8) -> RubyFlow {
        self.line.tokens = true;
        let before = self.begin_token();
        // A method's name, which may be an operator (`def <=>`, `` def ` ``).
        if self.last == LastToken::Def
            && !crate::pre_parse_scan::name_byte(byte)
            && super::names::RUBY_OPERATOR_NAME.contains(&byte)
        {
            self.last = LastToken::Other;
            self.def_operator();
            return RubyFlow::Next;
        }
        if crate::pre_parse_scan::name_byte(byte)
            || byte == b'@'
            || (byte == b'$' && self.text.get(self.at + 1).is_some())
        {
            self.name(byte, before);
            return RubyFlow::Next;
        }
        self.operator(byte, before)
    }

    /// Returns what was true before this token, and resets the one-token state.
    fn begin_token(&mut self) -> Before {
        let before = Before {
            command: self.scan.command,
            last: self.last,
            naming: self.names > 0,
            range: self.range == Range::Dots,
        };
        self.scan.command = false;
        if self.range == Range::Dots {
            self.range = Range::None;
        }
        if matches!(self.last, LastToken::Return | LastToken::Symbol) {
            self.last = LastToken::Other;
        }
        self.names = self.names.saturating_sub(1);
        self.defined_wait = false;
        before
    }
}
