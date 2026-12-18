//! What the script of a `sed` runs, writes and reads besides editing its text.
//!
//! - the `e` command and the `e` flag of `s` run a command;
//! - `w` and `W` and the `w` flag of `s` write a file;
//! - `r` and `R` read one.
//!
//! The script is split only as far as it takes to find them. That means its
//! addresses, its commands and their flags, the text of `a`, `i` and `c`, and
//! the parts of `s` and `y` between their delimiters.
//!
//! A script that cannot be split cleanly is unread, and so is a script a
//! file holds. A script cannot be split cleanly when it has:
//! - a delimiter that is unusual;
//! - a part that ends differently in GNU's reading and in BSD's;
//! - an escaped new line;
//! - an expansion where a command or a flag stands.
//!
//! GNU `sed` ends the part of an `s` or `y` at the first delimiter that no
//! backslash escapes. BSD's, like POSIX, does not end it inside a bracket
//! expression of a pattern (`s/[^/]*$//`). There a backslash is a character
//! like any other, and `[:class:]`, `[.symbol.]` and `[=class=]` are read
//! whole. The script is split both ways, and each way that makes sense
//! counts: what either finds is found.

use std::collections::HashSet;

use crate::arg::Arg;
use crate::arg::OPAQUE;

/// What stands for a shell expansion in a script that holds some.
///
/// The text it expands to is not known, so only a place where any text may
/// stand takes it.
const HOLE: char = '\u{1}';

/// The delimiters of `s` and `y` that are read: any other is unusual.
const DELIMITERS: &str = "/|,#:;@%!_-+=~^.?*<>&'\"";

/// What the script of a `sed` line does besides editing its text.
#[derive(Debug, Default)]
pub(crate) struct SedActs<'a> {
    /// The script that runs a command (`e`), when one does.
    pub(crate) runs: Option<&'a Arg>,
    /// The script that is not read.
    ///
    /// It is one the guard cannot split, or a dynamic one.
    pub(crate) unread: Option<&'a Arg>,
    /// The file a script is taken from (`-f`).
    pub(crate) script_file: Option<&'a Arg>,
    /// The files it writes (`w`, `W`, the `w` flag of `s`).
    pub(crate) writes: Vec<Arg>,
    /// The files it reads (`r`, `R`).
    pub(crate) reads: Vec<Arg>,
}

/// One piece of script as it was written, the same piece read by each way.
struct SedPiece {
    /// The characters, with a [`HOLE`] for each expansion.
    chars: Vec<char>,
    /// The text of each expansion, in order.
    holes: Vec<String>,
}

/// What the parts of one reading of a script found.
#[derive(Default)]
struct SedEffects {
    runs: bool,
    writes: Vec<Arg>,
    reads: Vec<Arg>,
}

/// Returns the script of the `sed` that is given `args`, and what it does.
pub(crate) fn read(args: &[Arg]) -> SedActs<'_> {
    let mut acts = SedActs::default();
    // Each script with how many bytes of its word are the option it is
    // joined to.
    let mut scripts: Vec<(&Arg, usize)> = Vec::new();
    let mut given = false;
    let mut operands: Vec<&Arg> = Vec::new();
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            operands.push(arg);
            continue;
        };
        if text == "--" {
            operands.extend(iter.by_ref());
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            given |= read_long(arg, long, &mut iter, &mut scripts, &mut acts);
            continue;
        }
        if text.len() < 2 || !text.starts_with('-') {
            operands.push(arg);
            continue;
        }
        given |= read_short(arg, text, &mut iter, &mut scripts, &mut acts);
    }
    if !given {
        if let Some(first) = operands.first().copied() {
            scripts.push((first, 0));
        }
    }
    read_scripts(&scripts, &mut acts);
    acts
}

/// Reads the long option `arg` of `sed`, and tells whether it gives a script.
///
/// `long` is what follows its `--`. Its value is taken from `iter` when it is
/// not attached.
fn read_long<'a>(
    arg: &'a Arg,
    long: &str,
    iter: &mut std::iter::Peekable<std::slice::Iter<'a, Arg>>,
    scripts: &mut Vec<(&'a Arg, usize)>,
    acts: &mut SedActs<'a>,
) -> bool {
    let mut given = false;
    let (name, value) = long
        .split_once('=')
        .map_or((long, None), |(name, value)| (name, Some(value)));
    match name {
        "expression" => {
            given = true;
            match value {
                Some(_) => scripts.push((arg, "--expression=".len())),
                None => scripts.extend(iter.next().map(|script| (script, 0))),
            }
        }
        "file" => {
            given = true;
            acts.script_file = acts.script_file.or(Some(arg));
            if value.is_none() {
                iter.next();
            }
        }
        "line-length" if value.is_none() => {
            iter.next();
        }
        _ => {}
    }
    given
}

/// Reads a bundle of one-letter `sed` options, and tells whether it gives a
/// script.
///
/// The bundle is `arg`, whose text is `text`. A value is taken from `iter` when
/// it is not attached.
fn read_short<'a>(
    arg: &'a Arg,
    text: &str,
    iter: &mut std::iter::Peekable<std::slice::Iter<'a, Arg>>,
    scripts: &mut Vec<(&'a Arg, usize)>,
    acts: &mut SedActs<'a>,
) -> bool {
    let mut given = false;
    for (at, letter) in text[1..].char_indices() {
        let rest = &text[1 + at + letter.len_utf8()..];
        match letter {
            'e' | 'f' | 'l' => {
                if letter != 'l' {
                    given = true;
                }
                // The rest of the word is its value, or the next word.
                let joined = text.len() - rest.len();
                let value = if rest.is_empty() {
                    iter.next().map(|next| (next, 0))
                } else {
                    Some((arg, joined))
                };
                match (letter, value) {
                    ('e', Some(value)) => scripts.push(value),
                    ('f', Some((file, _))) => {
                        acts.script_file = acts.script_file.or(Some(file));
                    }
                    _ => {}
                }
                break;
            }
            // The suffix of an edit in place, attached; BSD's, the next
            // word, when it is empty or starts with a dot.
            'i' => {
                if rest.is_empty()
                    && iter
                        .peek()
                        .and_then(|next| next.known())
                        .is_some_and(|next| next.is_empty() || next.starts_with('.'))
                {
                    iter.next();
                }
                break;
            }
            _ => {}
        }
    }
    given
}

/// Reads the scripts, joined in the order they were given, one to a line.
fn read_scripts<'a>(scripts: &[(&'a Arg, usize)], acts: &mut SedActs<'a>) {
    let mut pieces = Vec::with_capacity(scripts.len());
    for &(arg, skip) in scripts {
        let Some(piece) = piece(arg, skip) else {
            acts.unread = acts.unread.or(Some(arg));
            return;
        };
        pieces.push(piece);
    }
    let first = scripts.first().map(|(arg, _)| *arg);
    let Some(found) = effects(&pieces) else {
        acts.unread = acts.unread.or(first);
        return;
    };
    if found.runs {
        acts.runs = scripts
            .iter()
            .zip(&pieces)
            .find(|(_, piece)| piece.chars.contains(&'e'))
            .map(|((arg, _), _)| *arg)
            .or(first);
    }
    for (files, found) in [
        (&mut acts.writes, found.writes),
        (&mut acts.reads, found.reads),
    ] {
        let mut seen = HashSet::new();
        for file in found {
            if seen.insert(file.clone()) {
                files.push(file);
            }
        }
    }
}

/// Returns what the script `pieces` make does, joined one to a line.
///
/// It is `None` when no reading of it parses.
fn effects(pieces: &[SedPiece]) -> Option<SedEffects> {
    let mut chars = Vec::new();
    let mut holes = Vec::new();
    for piece in pieces {
        if !chars.is_empty() {
            chars.push('\n');
        }
        chars.extend_from_slice(&piece.chars);
        holes.extend(piece.holes.iter().cloned());
    }
    let before = holes_before(&chars, &holes);
    let mut found: Option<SedEffects> = None;
    for brackets in [false, true] {
        let mut reading = SedPass {
            chars: &chars,
            at: 0,
            brackets,
            holes: &holes,
            before: &before,
            found: SedEffects::default(),
        };
        if reading.script().is_some() {
            let one = reading.found;
            found = Some(match found {
                None => one,
                Some(mut other) => {
                    other.runs |= one.runs;
                    other.writes.extend(one.writes);
                    other.reads.extend(one.reads);
                    other
                }
            });
        }
    }
    found
}

/// Counts, for each position in `chars`, the holes that come before it.
///
/// It is empty when there are no `holes`.
fn holes_before(chars: &[char], holes: &[String]) -> Vec<usize> {
    let mut before = Vec::new();
    if !holes.is_empty() {
        let mut count = 0;
        before.reserve(chars.len() + 1);
        for c in chars {
            before.push(count);
            count += usize::from(*c == HOLE);
        }
        before.push(count);
    }
    before
}

/// Returns the characters of `arg`, with a hole for each expansion.
///
/// It is `None` for a dynamic word, whose script is not its text.
fn piece(arg: &Arg, skip: usize) -> Option<SedPiece> {
    match arg {
        Arg::Known(text) if !text.contains(HOLE) => Some(SedPiece {
            chars: text.get(skip..)?.chars().collect(),
            holes: Vec::new(),
        }),
        // Each expansion of a template stands as `$__v`.
        Arg::Template { text, .. } if !text.contains(HOLE) => {
            let mut chars = Vec::new();
            let mut holes = Vec::new();
            let mut parts = text.get(skip..)?.split(OPAQUE);
            chars.extend(parts.next().unwrap_or_default().chars());
            for part in parts {
                chars.push(HOLE);
                holes.push(OPAQUE.to_string());
                chars.extend(part.chars());
            }
            Some(SedPiece { chars, holes })
        }
        _ => None,
    }
}

/// What one part of a command between its delimiters is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// A regular expression, whose bracket expressions may hold the delimiter.
    ///
    /// Examples are an address and the first part of `s`.
    Regex,
    /// Plain text, where `[` is a character.
    ///
    /// Examples are the second part of `s`, and both parts of `y`.
    Text,
}

/// One reading of the joined script.
struct SedPass<'a> {
    chars: &'a [char],
    at: usize,
    /// Whether a bracket expression holds a delimiter (BSD's and POSIX's
    /// reading) or not (GNU's).
    brackets: bool,
    /// The text of each expansion, in order.
    ///
    /// The field `before` gives, for each position of the script, how many
    /// expansions come before it.
    holes: &'a [String],
    before: &'a [usize],
    found: SedEffects,
}

impl SedPass<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn take(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    fn blanks(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.at += 1;
        }
    }

    /// Reads the commands of the script; `None` when it cannot be split.
    fn script(&mut self) -> Option<()> {
        loop {
            while matches!(self.peek(), Some(' ' | '\t' | '\n' | ';')) {
                self.at += 1;
            }
            if self.peek().is_none() {
                return Some(());
            }
            self.address()?;
            self.blanks();
            while self.peek() == Some('!') {
                self.at += 1;
                self.blanks();
            }
            let command = self.take()?;
            match command {
                '{' => {}
                '}' | '=' | 'd' | 'D' | 'g' | 'G' | 'h' | 'H' | 'n' | 'N' | 'p' | 'P' | 'x'
                | 'z' | 'F' => self.end()?,
                '#' => self.line(),
                ':' => {
                    self.blanks();
                    self.label()?;
                }
                'b' | 't' | 'T' => {
                    self.blanks();
                    self.label_or_none();
                    self.end()?;
                }
                'q' | 'Q' | 'l' | 'L' => {
                    self.blanks();
                    self.number();
                    self.end()?;
                }
                's' => self.substitute()?,
                'y' => self.transliterate()?,
                'a' | 'i' | 'c' => self.text(),
                'r' | 'R' => {
                    let name = self.file()?;
                    self.found.reads.push(name);
                }
                'w' | 'W' => {
                    let name = self.file()?;
                    self.found.writes.push(name);
                }
                'e' => {
                    self.found.runs = true;
                    self.line();
                }
                _ => return None,
            }
        }
    }

    /// Reads the rest of the line, to its new line.
    fn line(&mut self) {
        while let Some(c) = self.take() {
            if c == '\n' {
                break;
            }
        }
    }

    /// Reads what ends a command.
    ///
    /// A command ends with a blank, then the end of the script or of the line,
    /// a `;`, a `}` or a comment.
    fn end(&mut self) -> Option<()> {
        self.blanks();
        match self.peek() {
            None | Some('\n' | ';' | '}' | '#') => Some(()),
            Some(_) => None,
        }
    }

    /// Reads the digits of a line number in an address.
    ///
    /// It is `None` when an expansion stands among them.
    fn digits(&mut self) -> Option<()> {
        while matches!(self.peek(), Some('0'..='9')) {
            self.at += 1;
        }
        (self.peek() != Some(HOLE)).then_some(())
    }

    fn number(&mut self) {
        while matches!(self.peek(), Some('0'..='9' | HOLE)) {
            self.at += 1;
        }
    }

    /// Reads the name of a label (`:a`), which ends at a blank or a `;`.
    ///
    /// A hole cannot make it.
    fn label(&mut self) -> Option<()> {
        let from = self.at;
        while !matches!(self.peek(), None | Some(' ' | '\t' | '\n' | ';')) {
            if self.peek() == Some(HOLE) {
                return None;
            }
            self.at += 1;
        }
        (self.at > from).then_some(())
    }

    fn label_or_none(&mut self) {
        while !matches!(self.peek(), None | Some(' ' | '\t' | '\n' | ';' | '}')) {
            self.at += 1;
        }
    }

    /// Reads the addresses before a command, if any.
    fn address(&mut self) -> Option<()> {
        if !self.one()? {
            return Some(());
        }
        self.blanks();
        if self.peek() == Some(',') {
            self.at += 1;
            self.blanks();
            if matches!(self.peek(), Some('+' | '~')) {
                self.at += 1;
                self.digits()?;
            } else if !self.one()? {
                return None;
            }
        }
        Some(())
    }

    /// Returns one address, and whether there was one.
    ///
    /// An address is a line number, `first~step`, `$` or a pattern with its
    /// flags.
    fn one(&mut self) -> Option<bool> {
        match self.peek() {
            // An expansion in a line number may be more script than a number
            // (`${X}p` with `X` set to `1e cmd;1`): the script is not read.
            Some(HOLE) => None,
            Some('0'..='9') => {
                self.digits()?;
                if self.peek() == Some('~') {
                    self.at += 1;
                    self.digits()?;
                }
                Some(true)
            }
            Some('$') => {
                self.at += 1;
                Some(true)
            }
            Some('/') => {
                self.at += 1;
                self.pattern('/', Part::Regex)?;
                self.pattern_flags();
                Some(true)
            }
            Some('\\') => {
                self.at += 1;
                let delimiter = self.take()?;
                if !DELIMITERS.contains(delimiter) {
                    return None;
                }
                self.pattern(delimiter, Part::Regex)?;
                self.pattern_flags();
                Some(true)
            }
            _ => Some(false),
        }
    }

    fn pattern_flags(&mut self) {
        while matches!(self.peek(), Some('I' | 'M')) {
            self.at += 1;
        }
    }

    /// Steps past one part that a `delimiter` ends.
    ///
    /// A backslash escapes the next character. A bracket expression of a
    /// [`Part::Regex`] holds the delimiter, if this reading says so. An escaped
    /// new line is not read.
    fn pattern(&mut self, delimiter: char, part: Part) -> Option<()> {
        while let Some(c) = self.take() {
            match c {
                '\\' => {
                    let escaped = self.take()?;
                    if escaped == '\n' {
                        return None;
                    }
                }
                '\n' => return None,
                '[' if part == Part::Regex && self.brackets => self.bracket()?,
                c if c == delimiter => return Some(()),
                _ => {}
            }
        }
        None
    }

    /// Moves past a bracket expression whose `[` has been read.
    ///
    /// It gives `None` when the expression does not close on its line.
    ///
    /// - A `^` and a `]` first belong to it.
    /// - `[:class:]`, `[.symbol.]` and `[=class=]` are each one item.
    /// - A backslash is a character like any other.
    fn bracket(&mut self) -> Option<()> {
        if self.peek() == Some('^') {
            self.at += 1;
        }
        if self.peek() == Some(']') {
            self.at += 1;
        }
        while let Some(c) = self.take() {
            match c {
                ']' => return Some(()),
                '\n' => return None,
                '[' if matches!(self.peek(), Some(':' | '.' | '=')) => {
                    let kind = self.take()?;
                    let mut last = ' ';
                    loop {
                        let c = self.take()?;
                        if c == '\n' {
                            return None;
                        }
                        if c == ']' && last == kind {
                            break;
                        }
                        last = c;
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Returns the delimiter of `s` and `y`.
    fn delimiter(&mut self) -> Option<char> {
        let delimiter = self.take()?;
        DELIMITERS.contains(delimiter).then_some(delimiter)
    }

    fn substitute(&mut self) -> Option<()> {
        let delimiter = self.delimiter()?;
        self.pattern(delimiter, Part::Regex)?;
        self.pattern(delimiter, Part::Text)?;
        loop {
            match self.peek() {
                Some('g' | 'p' | 'i' | 'I' | 'm' | 'M' | '0'..='9') => self.at += 1,
                Some('e') => {
                    self.at += 1;
                    self.found.runs = true;
                }
                Some('w') => {
                    self.at += 1;
                    let name = self.file()?;
                    self.found.writes.push(name);
                    return Some(());
                }
                Some(HOLE) => return None,
                _ => return self.end(),
            }
        }
    }

    fn transliterate(&mut self) -> Option<()> {
        let delimiter = self.delimiter()?;
        self.pattern(delimiter, Part::Text)?;
        self.pattern(delimiter, Part::Text)?;
        self.end()
    }

    /// Reads the text of `a`, `i` and `c`, to the end of the line.
    ///
    /// It starts after a backslash and a new line, or a blank. A backslash
    /// continues it past the end of the line.
    fn text(&mut self) {
        self.blanks();
        if self.peek() == Some('\\') {
            self.at += 1;
            self.blanks();
            if self.peek() == Some('\n') {
                self.at += 1;
            }
        }
        while let Some(c) = self.take() {
            match c {
                '\\' => {
                    self.take();
                }
                '\n' => break,
                _ => {}
            }
        }
    }

    /// Returns the file name that ends the command, to the end of the line.
    ///
    /// It is a dynamic file if it holds an expansion.
    fn file(&mut self) -> Option<Arg> {
        self.blanks();
        let from = self.at;
        while !matches!(self.peek(), None | Some('\n')) {
            self.at += 1;
        }
        let name = &self.chars[from..self.at];
        if name.is_empty() {
            return None;
        }
        if !name.contains(&HOLE) {
            return Some(Arg::Known(name.iter().collect()));
        }
        let mut next = self.before.get(from).copied().unwrap_or(0);
        let mut text = String::new();
        for c in name {
            if *c == HOLE {
                text.push_str(self.holes.get(next).map_or("$", String::as_str));
                next += 1;
            } else {
                text.push(*c);
            }
        }
        Some(Arg::Unknown(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(text: &str) -> Arg {
        Arg::Template {
            text: text.to_string(),
            source: format!("\"{text}\"").into(),
            runs: false,
        }
    }

    #[test]
    fn an_expansion_in_an_address_is_not_read() {
        // It may be more script than a number.
        let args = [Arg::Known("-n".into()), template("$__vp")];
        let acts = read(&args);
        assert!(acts.unread.is_some(), "{acts:?}");
        let piece = piece(&args[1], 0).map(|piece| piece.chars);
        assert_eq!(piece, Some(vec![HOLE, 'p']));
    }
}
