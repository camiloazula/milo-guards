//! Walks a POSIX script to find its literal text, so the counts skip it.
//!
//! The entry point is [`posix`]. What is skipped, and where the walk gives up,
//! is in the comment of [`super`].

use std::ops::ControlFlow;

use super::{Counted, Kind};

/// A bracket the POSIX walk is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bracket {
    /// A plain `(`: a subshell, a function's `()`, a pattern.
    Plain,
    /// `$(`; `string` is set inside a double-quoted string, which goes on
    /// after the `)`.
    Substitution { string: bool },
    /// The outer `(` of `((` or `$((`.
    Arithmetic,
    /// `$[`, and a `[` in it.
    Square,
}

/// The brackets a POSIX walk is in, innermost last.
#[derive(Default)]
struct Brackets {
    open: Vec<Bracket>,
    /// How many of them are arithmetic, where `<<` is a shift.
    arithmetic: usize,
}

impl Brackets {
    fn push(&mut self, bracket: Bracket) {
        if matches!(bracket, Bracket::Arithmetic | Bracket::Square) {
            self.arithmetic += 1;
        }
        self.open.push(bracket);
    }

    /// Closes the innermost bracket when `byte` (`)` or `]`) closes it.
    fn close(&mut self, byte: u8) -> Option<Bracket> {
        let last = *self.open.last()?;
        if (byte == b']') != (last == Bracket::Square) {
            return None;
        }
        self.open.pop();
        if matches!(last, Bracket::Arithmetic | Bracket::Square) {
            self.arithmetic -= 1;
        }
        Some(last)
    }

    /// Opens `$(` at `at` (just past the `$`), or `$((`.
    ///
    /// `string` marks that it is in a double-quoted string. Returns where the walk
    /// goes on.
    fn substitution(
        &mut self,
        counted: &mut Counted,
        bytes: &[u8],
        at: usize,
        string: bool,
    ) -> usize {
        self.push(Bracket::Substitution { string });
        counted.push(b'(', Kind::Code);
        if bytes.get(at + 1) == Some(&b'(') {
            self.push(Bracket::Arithmetic);
            counted.push(b'(', Kind::Code);
            return at + 2;
        }
        at + 1
    }
}

/// Returns what a POSIX script's counts read (see the module comment).
pub(super) fn posix(bytes: &[u8]) -> Counted {
    let mut walk = Walk {
        bytes,
        counted: Counted::with_capacity(bytes.len()),
        at: 0,
        double: false,
        comment: false,
        dollar: false,
        waiting: Vec::new(),
        brackets: Brackets::default(),
    };
    while let Some(&byte) = bytes.get(walk.at) {
        if let ControlFlow::Break(from) = walk.step(byte) {
            return walk.counted.rest(bytes, from);
        }
    }
    walk.counted
}

/// The state of the walk over a POSIX script that [`posix`] makes.
///
/// A method that returns `Break(from)` ends the walk: everything from `from` on is
/// counted as code.
struct Walk<'b> {
    bytes: &'b [u8],
    counted: Counted,
    /// Where the walk stands.
    at: usize,
    /// Whether it is in a double-quoted string.
    double: bool,
    /// Whether it is in a comment, which ends at a line break.
    comment: bool,
    /// Whether the byte before was a `$`.
    dollar: bool,
    /// The here-documents the line started, whose bodies follow it.
    waiting: Vec<Heredoc>,
    brackets: Brackets,
}

impl Walk<'_> {
    /// Counts `byte`, at the position, as `kind` and moves past it.
    fn take(&mut self, byte: u8, kind: Kind) {
        self.counted.push(byte, kind);
        self.at += 1;
    }

    /// Counts the two bytes at the position (an escape) as `kind`.
    fn escape(&mut self, kind: Kind) {
        let at = self.at;
        self.counted.extend(
            self.bytes.get(at..at + 2).unwrap_or(&self.bytes[at..]),
            kind,
        );
        self.at += 2;
    }

    fn step(&mut self, byte: u8) -> ControlFlow<usize> {
        if self.comment && byte != b'\n' {
            self.take(byte, Kind::Comment);
            return ControlFlow::Continue(());
        }
        self.comment = false;
        if self.double {
            return self.in_string(byte);
        }
        let after_dollar = std::mem::replace(&mut self.dollar, false);
        let (bytes, at) = (self.bytes, self.at);
        match byte {
            b'\\' => self.escape(Kind::Code),
            b'\'' => match single_closed(bytes, at + 1, after_dollar) {
                Some(end) => {
                    self.counted.push(b'x', Kind::Code);
                    self.at = end + 1;
                }
                None => return ControlFlow::Break(at),
            },
            b'"' => {
                self.take(byte, Kind::Text);
                self.double = true;
            }
            b'#' if at == 0 || breaks_word(bytes[at - 1]) => {
                self.take(byte, Kind::Comment);
                self.comment = true;
            }
            b'(' if after_dollar => {
                self.at = self
                    .brackets
                    .substitution(&mut self.counted, bytes, at, false);
            }
            b'(' => {
                let arithmetic = bytes.get(at + 1) == Some(&b'(');
                self.brackets.push(if arithmetic {
                    Bracket::Arithmetic
                } else {
                    Bracket::Plain
                });
                self.take(byte, Kind::Code);
            }
            b'[' if after_dollar || self.brackets.open.last() == Some(&Bracket::Square) => {
                self.brackets.push(Bracket::Square);
                self.take(byte, Kind::Code);
            }
            b')' | b']' => {
                if self.brackets.close(byte) == Some(Bracket::Substitution { string: true }) {
                    self.double = true;
                }
                self.take(byte, Kind::Code);
            }
            // A `case` pattern closes with a `)` that opened nothing, which
            // in brackets would close the wrong one.
            b'c' if !self.brackets.open.is_empty()
                && (at == 0 || breaks_word(bytes[at - 1]))
                && bytes[at..].starts_with(b"case")
                && bytes.get(at + 4).is_none_or(|byte| breaks_word(*byte)) =>
            {
                return ControlFlow::Break(at);
            }
            b'<' => return self.angle(),
            b'\n' => return self.heredoc_bodies(),
            _ => {
                self.take(byte, Kind::Code);
                self.dollar = byte == b'$';
            }
        }
        ControlFlow::Continue(())
    }

    /// Returns a byte in a double-quoted string.
    fn in_string(&mut self, byte: u8) -> ControlFlow<usize> {
        match byte {
            b'\\' => self.escape(Kind::Text),
            b'"' => {
                self.take(byte, Kind::Text);
                self.double = false;
            }
            // A backquote's substitution in a string holds quotes and
            // backslashes of its own.
            b'`' => return ControlFlow::Break(self.at),
            // A `$(` in a string is code up to its `)`, and the string
            // goes on after it.
            b'$' if self.bytes.get(self.at + 1) == Some(&b'(') => {
                self.counted.push(byte, Kind::Code);
                self.at =
                    self.brackets
                        .substitution(&mut self.counted, self.bytes, self.at + 1, true);
                self.double = false;
            }
            _ => self.take(byte, Kind::Text),
        }
        ControlFlow::Continue(())
    }

    /// Returns a run of `<`, which is a here-document's start when it is `<<`.
    fn angle(&mut self) -> ControlFlow<usize> {
        let (bytes, at) = (self.bytes, self.at);
        let run = bytes[at..].iter().take_while(|byte| **byte == b'<').count();
        self.counted.extend(&bytes[at..at + run], Kind::Code);
        self.at += run;
        // In arithmetic, `<<` is a shift.
        if run == 2 && self.brackets.arithmetic == 0 {
            let Some((heredoc, end)) = heredoc(bytes, self.at) else {
                return ControlFlow::Break(self.at);
            };
            self.counted.extend(&bytes[self.at..end], Kind::Code);
            self.at = end;
            self.waiting.push(heredoc);
        }
        ControlFlow::Continue(())
    }

    /// Reads a line break and the bodies of the here-documents the line started.
    ///
    /// The bodies follow the line break in order.
    fn heredoc_bodies(&mut self) -> ControlFlow<usize> {
        self.take(b'\n', Kind::Code);
        let bytes = self.bytes;
        for heredoc in self.waiting.drain(..) {
            let at = self.at;
            let Some(close) = heredoc.body_end(bytes, at) else {
                return ControlFlow::Break(at);
            };
            if !close.exact {
                // The grammar ends the body at a line that starts
                // with the delimiter after the blanks at the start
                // of the line, and reads the rest of that line, and
                // what follows, as code.
                if !heredoc.literal(&bytes[at..close.line]) {
                    self.counted.heredoc_body(&bytes[at..close.line]);
                }
                return ControlFlow::Break(close.line);
            }
            if !heredoc.literal(&bytes[at..close.end]) {
                self.counted.heredoc_body(&bytes[at..close.end]);
            }
            self.at = close.end;
        }
        ControlFlow::Continue(())
    }
}

/// Returns how many bytes of the start of `body` the grammar reads as code.
///
/// The `body` is a here-document's body that is counted as code. The code is
/// the lines it starts with while they start with a backslash, after any blank
/// ones. The code is all of `body` when it cannot be told that the code stops
/// there. The whole body is code when a line may do one of these:
///
/// - go on onto the next (an odd run of backslashes, or a `|`, `&&` or
///   `||`, at its end);
/// - start a quote, a substitution, a group or a here-document of its own
///   (`"`, `'`, a backquote, `(`, `<<`).
///
/// Such a line holds code the lines after it may be part of.
pub(super) fn code_lines(body: &[u8]) -> usize {
    let blank = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c);
    let mut end = 0;
    for line in body.split_inclusive(|byte| *byte == b'\n') {
        let text = line.strip_suffix(b"\n").unwrap_or(line);
        let text = text.trim_ascii_end();
        let start = text.iter().position(|byte| !blank(byte));
        let Some(start) = start else {
            end += line.len();
            continue;
        };
        if text[start] != b'\\' {
            return end;
        }
        let slashes = text.iter().rev().take_while(|byte| **byte == b'\\').count();
        let goes_on = slashes % 2 == 1 || text.ends_with(b"|") || text.ends_with(b"&&");
        let opens = text
            .iter()
            .any(|byte| matches!(byte, b'"' | b'\'' | b'`' | b'('))
            || text.windows(2).any(|pair| pair == b"<<");
        if goes_on || opens {
            return body.len();
        }
        end += line.len();
    }
    body.len()
}

/// Finds where the single-quoted string whose text starts at `from` closes.
///
/// `ansi` marks that it is a `$'…'` string, in which a backslash escapes the next
/// byte.
fn single_closed(bytes: &[u8], from: usize, ansi: bool) -> Option<usize> {
    let mut at = from;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\'' => return Some(at),
            b'\\' if ansi => at += 2,
            _ => at += 1,
        }
    }
    None
}

/// Whether `byte` ends a word, so a `#` after it starts a comment.
pub(super) fn breaks_word(byte: u8) -> bool {
    matches!(
        byte,
        b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'(' | b')' | b'<' | b'>'
    )
}

/// A here-document a line started, waiting for its body.
struct Heredoc {
    /// The delimiter, its quotes taken off.
    word: Vec<u8>,
    /// Whether the delimiter was quoted, which makes the body a literal.
    quoted: bool,
    /// Whether it is `<<-`, which takes off the tabs before the closing
    /// delimiter.
    tabs: bool,
}

/// Where a here-document's body ends (see [`Heredoc::body_end`]).
struct Close {
    /// The start of the line that closes it.
    line: usize,
    /// Just past that line.
    end: usize,
    /// Whether the line is the delimiter and nothing else.
    exact: bool,
}

impl Heredoc {
    /// Returns where the body that starts at `from` ends; `None` when no line closes
    /// it.
    ///
    /// The grammar's scanner skips the whitespace at the start of every line
    /// (`while (iswspace(lexer->lookahead))`): a space, a tab, a vertical tab,
    /// a form feed or a `\r`. It does so for every here-document, and not only
    /// for `<<-`. It ends the body at the first line that then starts with the
    /// delimiter, whatever follows it on the line. It reads what follows as
    /// code.
    ///
    /// The shell ends a body only at a line that is the delimiter, after the
    /// tabs `<<-` takes off. So the first line that starts with it, after
    /// that whitespace, closes the body here. It is exact only when the
    /// shell would end the body there too. Any other is counted as code.
    fn body_end(&self, bytes: &[u8], from: usize) -> Option<Close> {
        let mut start = from;
        while start < bytes.len() {
            let end = bytes[start..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(bytes.len(), |at| start + at);
            let full = &bytes[start..end];
            let mut line = full;
            while self.tabs && line.first() == Some(&b'\t') {
                line = &line[1..];
            }
            let blanks = full
                .iter()
                .take_while(|byte| matches!(**byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c))
                .count();
            if full[blanks..].starts_with(&self.word) {
                return Some(Close {
                    line: start,
                    end: (end + 1).min(bytes.len()),
                    exact: line == self.word.as_slice(),
                });
            }
            start = end + 1;
        }
        None
    }

    /// Whether `body` is a literal to the shell.
    ///
    /// The body runs up to the line that closes it (see
    /// [`body_end`](Self::body_end)). It is a literal when the delimiter was
    /// quoted. It is one too when the delimiter is a plain name (not the
    /// operand of a shift in arithmetic), and the body expands nothing that
    /// runs and joins no lines.
    ///
    /// A body that starts with a backslash is not counted as one, whatever
    /// the shell does with it. The bash grammar reads the lines a body starts
    /// with as code while they start with a backslash, after any blank ones.
    /// It reads a whole command line each, quotes and substitutions that span
    /// lines included. It takes memory and time that grow with the square of
    /// a pipeline in them that ends in an error. The first line that starts
    /// with anything else, and a later line that starts with a backslash,
    /// are body.
    fn literal(&self, body: &[u8]) -> bool {
        let first = body
            .iter()
            .find(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c));
        first != Some(&b'\\')
            && (self.quoted
                || (self
                    .word
                    .first()
                    .is_some_and(|first| first.is_ascii_alphabetic() || *first == b'_')
                    && self
                        .word
                        .iter()
                        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                    && !body.contains(&b'`')
                    && !body.contains(&b'\\')
                    && !body.windows(2).any(|pair| pair == b"$(")))
    }
}

/// Reads the here-document whose delimiter follows `<<` at `at`.
///
/// Returns it with where the delimiter ends. Returns `None` for one the walk
/// cannot follow: no delimiter, or one with an expansion in it.
fn heredoc(bytes: &[u8], mut at: usize) -> Option<(Heredoc, usize)> {
    let tabs = bytes.get(at) == Some(&b'-');
    at += usize::from(tabs);
    while matches!(bytes.get(at), Some(b' ' | b'\t')) {
        at += 1;
    }
    let (mut word, mut quoted) = (Vec::new(), false);
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\'' => {
                let end = single_closed(bytes, at + 1, false)?;
                word.extend_from_slice(&bytes[at + 1..end]);
                quoted = true;
                at = end + 1;
            }
            b'"' => {
                at += 1;
                loop {
                    match *bytes.get(at)? {
                        b'"' => break,
                        b'$' | b'`' => return None,
                        b'\\' => {
                            word.push(*bytes.get(at + 1)?);
                            at += 2;
                        }
                        other => {
                            word.push(other);
                            at += 1;
                        }
                    }
                }
                quoted = true;
                at += 1;
            }
            b'\\' => {
                word.push(*bytes.get(at + 1)?);
                quoted = true;
                at += 2;
            }
            b'$' | b'`' => return None,
            byte if breaks_word(byte) => break,
            byte => {
                word.push(byte);
                at += 1;
            }
        }
    }
    (!word.is_empty()).then_some((Heredoc { word, quoted, tabs }, at))
}
