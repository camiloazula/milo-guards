//! fish's words, spelled the way the POSIX grammar reads them.
//!
//! The commands fish is given (`fish -c '…'`, `-C`) are read with the POSIX
//! grammar. Fish does not read them as POSIX does:
//! - outside quotes, a backslash and a letter or a digit is an escape
//!   (`\x72\x6d` is `rm`, `\057` is `/`);
//! - inside single quotes, `\'` and `\\` are escapes, where POSIX ends the
//!   quote at the first;
//! - `(…)` is a command substitution, as `$(…)` is, holding fish's code;
//! - a backtick is no substitution;
//! - `>|` is a pipe, and `>?` and `<?` are a redirect.
//!
//! [`to_posix`] gives the same commands with each of these spelled the POSIX
//! way, for the grammar to read what fish reads. Or it says that it cannot
//! do so exactly, which the caller makes `unknown`.
//!
//! An escape is spelled out only when it is one character that no shell reads
//! as more than itself. Such a character is a letter, a digit, or one of `/ . -
//! _ : @ + ,`, spelled as itself. A backslash goes before it when it stands in
//! the name of a word that has an `=`. Fish takes no such word for an
//! assignment, and the grammar would, as plain text.
//!
//! These are not read:
//! - every other escape: `\n`, `\e`, `\cA`, `\x7e`, a `\u` or `\U` of
//!   anything else, a byte past ASCII;
//! - a backtick, or a `#` that may or may not start a comment;
//! - an `&` in a word before a character of the word, since fish before 3.4
//!   ends the command there;
//! - a quote or substitution that is not closed;
//! - the forms of a pipe other than `>|`, `1>|` and `2>|`.
//!
//! `(… | psub)`, fish's process substitution, is spelled `<(…)` among
//! commands when `psub` is given nothing but its plain options (`-f`, `-F`,
//! `-s` with a plain suffix). In a double quote, or given anything else
//! (arguments, a redirect), it is not read.
//!
//! `begin;` (or `begin` and a newline) among commands, and the `end` that
//! closes it, are the group `{ …; }`. So a pipe into or out of the block is a
//! pipe into or out of the group, as it is in fish. The guard does this only
//! when every such block:
//! - is closed in the code or substitution it opens in, and is not empty;
//! - holds no other block: `if`, `for`, `while`, `switch`, `function`, `begin`
//!   given a command, or `begin` after `and`, `or` or `not`.
//!
//! Otherwise nothing of the kind is spelled, and the grammar reads `begin`
//! and `end` as the commands they look like.

use std::iter::Peekable;
use std::str::Chars;

mod blocks;

use blocks::end_word;

/// The deepest nesting of quotes and substitutions that is read.
const MAX_NESTING: usize = 32;

/// What fish's commands are, in POSIX.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Spelling {
    /// The same text.
    Same,
    /// Another text, the same commands.
    Other(String),
    /// What they say cannot be said exactly.
    Unsure,
}

/// Returns the POSIX spelling of the fish commands `code`.
pub(crate) fn to_posix(code: &str) -> Spelling {
    match spell(code) {
        Some(out) if out == code => Spelling::Same,
        Some(out) => Spelling::Other(out),
        None => Spelling::Unsure,
    }
}

/// Where the scan of fish's code is.
///
/// It is in the commands (the top of the code and each substitution) or in a
/// double quote.
enum FishFrame {
    /// The commands.
    ///
    /// A substitution has:
    /// - the place of its `$(` in the text spelled so far;
    /// - where its commands' last separator is, and which separator it is;
    /// - how many blocks of `begin;` are open in it;
    /// - the word it is in the middle of, in the commands around it.
    Code {
        open: Option<usize>,
        last: Option<(usize, Separator)>,
        groups: usize,
        outer: Option<FishWords>,
    },
    Double,
}

/// Why the scan of fish's code gave nothing.
enum Fail {
    /// What the code says cannot be said exactly.
    Unsure,
    /// Marks a `begin;` block that cannot be spelled as a group.
    Blocks,
}

/// The word of fish's commands the scan is in.
///
/// It is kept to see the `begin` and `end` of a block.
#[derive(Default)]
struct FishWords {
    /// The word being read, if any.
    ///
    /// It holds where the word starts in the text spelled, and whether it is
    /// plain characters only (no quote, escape or substitution).
    word: Option<FishWord>,
    /// Whether the next word is the first of a command.
    command: bool,
    /// Whether a command's first word is after a prefix keyword.
    ///
    /// The keywords are `and`, `or`, `not`, `time` and `!`, which take the
    /// command that follows.
    modified: bool,
}

/// A word being read, as [`FishWords`] has it.
struct FishWord {
    start: usize,
    plain: bool,
    command: bool,
    modified: bool,
}

impl FishWords {
    /// Returns the words at the start of commands.
    fn commands() -> Self {
        Self {
            word: None,
            command: true,
            modified: false,
        }
    }

    /// Notes that a character of a word is about to be spelled at `at`.
    ///
    /// The `char` tells what kind it is.
    fn touch(&mut self, at: usize, char: WordChar) {
        let plain = char == WordChar::Plain;
        match &mut self.word {
            Some(word) => word.plain &= plain,
            None => {
                self.word = Some(FishWord {
                    start: at,
                    plain,
                    command: self.command,
                    modified: self.modified,
                });
            }
        }
    }

    /// Notes a separator: the next word starts a command.
    fn separate(&mut self) {
        self.command = true;
        self.modified = false;
    }
}

/// What the end of a word did to the text after it.
#[derive(PartialEq)]
enum Ended {
    /// Nothing: the character that ended it is spelled as it is.
    Nothing,
    /// It was the `begin` of a block.
    ///
    /// The separator after it is spelled with it.
    Block,
}

type FishChars<'a> = Peekable<Chars<'a>>;

/// Returns the POSIX spelling of `code`, with its `begin;` blocks spelled as groups.
///
/// When they cannot be spelled so, it is the spelling without them.
fn spell(code: &str) -> Option<String> {
    scan(code, BlockSpelling::AsGroups)
        .or_else(|_| scan(code, BlockSpelling::AsWritten))
        .ok()
}

/// How a pass spells fish's blocks of `begin;`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockSpelling {
    /// As POSIX groups.
    AsGroups,
    /// As written.
    AsWritten,
}

/// Which character of a word is about to be spelled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WordChar {
    /// A plain one.
    Plain,
    /// A quote, an escape or a substitution.
    Special,
}

/// What a separator of commands is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Separator {
    /// A plain `|`.
    PlainPipe,
    /// Anything else: `;`, `&`, a line break, `||` or a comment's end.
    Other,
}

impl Separator {
    /// Gives [`Self::PlainPipe`] when `plain`, otherwise [`Self::Other`].
    fn plain_pipe_if(plain: bool) -> Self {
        if plain {
            Self::PlainPipe
        } else {
            Self::Other
        }
    }
}

/// Spells `code` the POSIX way, with its blocks of `begin;` as `blocks` sets.
fn scan(code: &str, blocks: BlockSpelling) -> Result<String, Fail> {
    Speller::new(code, blocks).run()
}

/// The state of one pass of [`scan`], with a method per kind of character.
struct Speller<'a> {
    out: String,
    frames: Vec<FishFrame>,
    words: FishWords,
    chars: FishChars<'a>,
    /// Whether the next character starts a word: where a `#` is a comment.
    starts: bool,
    /// Whether the character being read started one.
    was: bool,
    blocks: BlockSpelling,
}

impl<'a> Speller<'a> {
    fn new(code: &'a str, blocks: BlockSpelling) -> Self {
        Self {
            out: String::with_capacity(code.len()),
            frames: vec![FishFrame::Code {
                open: None,
                last: None,
                groups: 0,
                outer: None,
            }],
            words: FishWords::commands(),
            chars: code.chars().peekable(),
            starts: true,
            was: false,
            blocks,
        }
    }

    fn run(mut self) -> Result<String, Fail> {
        while let Some(c) = self.chars.next() {
            self.was = std::mem::replace(&mut self.starts, false);
            if matches!(self.frames.last().ok_or(Fail::Unsure)?, FishFrame::Double) {
                self.double(c)?;
                continue;
            }
            // A character that ends a word ends the one it is after.
            if matches!(c, ' ' | '\t' | ';' | '\n' | '|' | '&' | '<' | '>' | ')')
                && end_word(
                    &mut self.words,
                    &mut self.out,
                    &mut self.chars,
                    &mut self.frames,
                    Some(c),
                    self.blocks,
                )? == Ended::Block
            {
                self.starts = true;
                continue;
            }
            self.code(c)?;
        }
        end_word(
            &mut self.words,
            &mut self.out,
            &mut self.chars,
            &mut self.frames,
            None,
            self.blocks,
        )?;
        match self.frames.as_slice() {
            [FishFrame::Code {
                open: None,
                groups: 0,
                ..
            }] => Ok(self.out),
            [FishFrame::Code { open: None, .. }] => Err(Fail::Blocks),
            _ => Err(Fail::Unsure),
        }
    }

    /// Spells a character in double quotes.
    fn double(&mut self, c: char) -> Result<(), Fail> {
        match c {
            '"' => {
                self.frames.pop();
                self.out.push(c);
            }
            '\\' => {
                self.out.push(c);
                if let Some(next) = self
                    .chars
                    .next_if(|next| matches!(next, '\\' | '"' | '$' | '\n'))
                {
                    self.out.push(next);
                }
            }
            '$' if self.chars.peek() == Some(&'(') => {
                self.chars.next();
                open(&mut self.frames, &mut self.out, &mut self.words)?;
                self.starts = true;
            }
            '`' => return Err(Fail::Unsure),
            _ => self.out.push(c),
        }
        Ok(())
    }

    /// Spells a character among commands, after the ones that end a word.
    fn code(&mut self, c: char) -> Result<(), Fail> {
        match c {
            '\\' => self.escaped()?,
            '\'' => {
                self.words.touch(self.out.len(), WordChar::Special);
                single(&mut self.chars, &mut self.out).ok_or(Fail::Unsure)?;
            }
            '"' => {
                self.words.touch(self.out.len(), WordChar::Special);
                nest(&mut self.frames, FishFrame::Double)?;
                self.out.push(c);
            }
            '$' if self.chars.peek() == Some(&'(') => {
                self.chars.next();
                self.words.touch(self.out.len(), WordChar::Special);
                open(&mut self.frames, &mut self.out, &mut self.words)?;
                self.starts = true;
            }
            '(' => {
                self.words.touch(self.out.len(), WordChar::Special);
                open(&mut self.frames, &mut self.out, &mut self.words)?;
                self.starts = true;
            }
            ')' => self.close_substitution()?,
            '>' => self.redirect_out()?,
            '<' => {
                // `<?` is a read in fish 4.
                if !self.out.ends_with('<') {
                    self.chars.next_if_eq(&'?');
                }
                self.out.push(c);
            }
            '&' if !self.was
                && !self.out.ends_with(['<', '>', '&', '|'])
                && self.chars.peek().is_some_and(|next| in_word(*next)) =>
            {
                // In fish 3.4 and later, an `&` before a character of a word,
                // in a word, is part of it. An earlier fish ends the word
                // there and puts the command in the background. The guard
                // cannot know which fish runs the line.
                return Err(Fail::Unsure);
            }
            '`' => return Err(Fail::Unsure),
            '#' => self.hash(c)?,
            '|' | '&' | ';' | '\n' => {
                let plain = c == '|' && !self.out.ends_with(['|', '&']);
                self.set_last(self.out.len(), Separator::plain_pipe_if(plain));
                self.out.push(c);
                self.words.separate();
                self.starts = true;
            }
            _ => {
                self.starts = c == ' ' || c == '\t';
                if !self.starts {
                    self.words.touch(self.out.len(), WordChar::Plain);
                }
                self.out.push(c);
            }
        }
        Ok(())
    }

    /// Records where the last stage of the innermost frame's commands ends.
    ///
    /// It also records what `separator` ends it.
    fn set_last(&mut self, at: usize, separator: Separator) {
        if let Some(FishFrame::Code { last, .. }) = self.frames.last_mut() {
            *last = Some((at, separator));
        }
    }

    /// Spells a backslash and the character after it.
    fn escaped(&mut self) -> Result<(), Fail> {
        self.words.touch(self.out.len(), WordChar::Special);
        let next = self.chars.next().ok_or(Fail::Unsure)?;
        if next == '\n' || next.is_ascii_punctuation() || next == ' ' {
            self.out.push('\\');
            self.out.push(next);
        } else if next.is_ascii_alphanumeric() {
            let spelled = escape(next, &mut self.chars).ok_or(Fail::Unsure)?;
            // A digit before a redirect would make it one of a file
            // descriptor.
            if spelled.is_ascii_digit() && matches!(self.chars.peek(), Some('<' | '>')) {
                return Err(Fail::Unsure);
            }
            // An escape in the name of what reads as `NAME=value`
            // makes the word no assignment to fish. Plain text would
            // make it one to the grammar. So it is spelled with a
            // backslash, which the grammar reads as no assignment
            // either.
            let name = self
                .words
                .word
                .as_ref()
                .and_then(|word| self.out.get(word.start..))
                .is_some_and(|word| !word.contains('='));
            if name && equals_ahead(&self.chars) {
                self.out.push('\\');
            }
            self.out.push(spelled);
        } else {
            return Err(Fail::Unsure);
        }
        Ok(())
    }

    /// Spells the `)` that ends a substitution.
    fn close_substitution(&mut self) -> Result<(), Fail> {
        let Some(FishFrame::Code {
            open: Some(at),
            last,
            groups: 0,
            outer,
        }) = self.frames.pop()
        else {
            return Err(Fail::Blocks);
        };
        // The substitution is a part of the word it is in.
        self.words = outer.unwrap_or_default();
        // A process substitution is one only among commands: in a
        // double quote POSIX reads `<(` as text.
        let among_commands = matches!(self.frames.last(), Some(FishFrame::Code { .. }));
        close(&mut self.out, at, last, among_commands).ok_or(Fail::Unsure)?;
        Ok(())
    }

    /// Spells a `>` and what makes it a redirect or a pipe.
    fn redirect_out(&mut self) -> Result<(), Fail> {
        if let FishRedirect::Pipe { at, plain } =
            redirect_out(&mut self.chars, &mut self.out).ok_or(Fail::Unsure)?
        {
            self.set_last(at, Separator::plain_pipe_if(plain));
            self.words.separate();
            self.starts = true;
        }
        Ok(())
    }

    /// Spells a `#`: part of a word, or a comment to the line's end.
    fn hash(&mut self, c: char) -> Result<(), Fail> {
        if !self.was {
            // Part of a word, unless a redirect or a space fish and
            // the grammar may not agree on stands before it.
            let before = self.out.chars().next_back().ok_or(Fail::Unsure)?;
            if before == '<' || before == '>' || !before.is_ascii_graphic() {
                return Err(Fail::Unsure);
            }
            self.words.touch(self.out.len(), WordChar::Special);
            self.out.push(c);
            return Ok(());
        }
        self.out.push(c);
        for rest in self.chars.by_ref() {
            self.out.push(rest);
            if rest == '\n' {
                self.starts = true;
                self.words.separate();
                break;
            }
        }
        self.set_last(self.out.len(), Separator::Other);
        Ok(())
    }
}

/// Pushes `frame` on the scan, unless it is nested too deep.
fn nest(frames: &mut Vec<FishFrame>, frame: FishFrame) -> Result<(), Fail> {
    if frames.len() >= MAX_NESTING {
        return Err(Fail::Unsure);
    }
    frames.push(frame);
    Ok(())
}

/// Spells the start of a command substitution: `$(` in the POSIX spelling.
///
/// Its commands start with words of their own, and the word it is in is kept
/// for when it ends.
fn open(frames: &mut Vec<FishFrame>, out: &mut String, words: &mut FishWords) -> Result<(), Fail> {
    let outer = std::mem::replace(words, FishWords::commands());
    nest(
        frames,
        FishFrame::Code {
            open: Some(out.len()),
            last: None,
            groups: 0,
            outer: Some(outer),
        },
    )?;
    out.push_str("$(");
    Ok(())
}
/// Spells the end of a command substitution, at `)`.
///
/// One whose last command is `psub` on a pipe is a process substitution,
/// `<(…)`, when it is among commands, not in a double quote. And `psub` must
/// be given only options with a plain value (`psub -f`, `psub -s .fish`). It
/// is spelled that way. One that is not that exactly cannot be spelled: a
/// psub given arguments, a redirect, a quote or a substitution, or in a
/// double quote. A redirect before it is left as a substitution, where `<<(`
/// would be a here-document.
fn close(
    out: &mut String,
    at: usize,
    last: Option<(usize, Separator)>,
    among_commands: bool,
) -> Option<()> {
    if let Some((pipe, Separator::PlainPipe)) = last {
        let stage = out.get(pipe + 1..).map(str::trim)?;
        let is_psub = stage
            .split_whitespace()
            .next()
            .is_some_and(|word| word == "psub");
        let redirected = out
            .get(..at)
            .is_some_and(|before| before.ends_with(['<', '>']));
        if is_psub && !redirected {
            if !among_commands || !plain_psub(stage) {
                return None;
            }
            out.truncate(pipe);
            let kept = out.trim_end().len();
            out.truncate(kept);
            out.replace_range(at..at + 2, "<(");
        }
    }
    out.push(')');
    Some(())
}

/// Whether `stage` is `psub` with plain options only.
///
/// Plain options are `-f`, `-F`, and `-s` with a value that is a plain literal.
fn plain_psub(stage: &str) -> bool {
    let plain = |value: &str| {
        !value.is_empty()
            && !value.starts_with('-')
            && value.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | ',' | ':')
            })
    };
    let mut words = stage.split_whitespace().skip(1);
    while let Some(word) = words.next() {
        let fine = match word {
            "-f" | "--file" | "-F" | "--fifo" => true,
            "-s" | "--suffix" => words.next().is_some_and(plain),
            _ => word.strip_prefix("--suffix=").is_some_and(plain),
        };
        if !fine {
            return false;
        }
    }
    true
}

/// Whether an `=` stands in the rest of the word that `chars` is in.
///
/// The word ends at a blank, a separator, a redirect or the end of a
/// substitution.
fn equals_ahead(chars: &FishChars<'_>) -> bool {
    chars
        .clone()
        .take_while(|next| in_word(*next))
        .any(|next| next == '=')
}

/// Whether `c` goes on a word.
///
/// It does unless it is a space, a separator, a redirect or the end of a
/// substitution.
fn in_word(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, ';' | '|' | '&' | '<' | '>' | ')')
}

/// What a `>` outside quotes is, as it is spelled.
enum FishRedirect {
    /// A write.
    Write,
    /// A pipe.
    Pipe {
        /// Where its `|` is.
        at: usize,
        /// Whether it is a plain `|`.
        plain: bool,
    },
}

/// Reads a `>` outside quotes, with what follows it.
///
/// - `>?` is a write that does not clobber, spelled as `>` is;
/// - `>|` and `1>|` are a pipe of stdout, spelled `|`;
/// - `2>|` is a pipe of stderr, spelled `2>&1 |`;
/// - other pipes (`>>|`, `&>|`, a descriptor past 2) cannot be spelled.
///
/// For a pipe, its place is given, with whether it is a plain `|`.
fn redirect_out(chars: &mut FishChars<'_>, out: &mut String) -> Option<FishRedirect> {
    let appends = chars.next_if_eq(&'>').is_some();
    if chars.next_if_eq(&'|').is_none() {
        chars.next_if_eq(&'?');
        out.push('>');
        if appends {
            out.push('>');
        }
        return Some(FishRedirect::Write);
    }
    if appends || out.ends_with('&') {
        return None;
    }
    // The descriptor is the digits that are a word of their own.
    let digits = out.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let alone = out
        .get(..digits)
        .and_then(|before| before.chars().next_back())
        .is_none_or(|before| matches!(before, ' ' | '\t' | '\n' | ';' | '|' | '&' | '('));
    let descriptor = if alone { out.get(digits..)? } else { "" };
    match descriptor {
        "" => {}
        "1" => out.truncate(digits),
        "2" => {
            out.truncate(digits);
            out.push_str("2>&1 ");
        }
        _ => return None,
    }
    let plain = !out.ends_with(['|', '&']);
    let at = out.len();
    out.push('|');
    Some(FishRedirect::Pipe { at, plain })
}

/// Spells a single-quoted word of fish, after its opening quote, in POSIX.
///
/// In fish, `\'` is a quote and `\\` a backslash.
fn single(chars: &mut FishChars<'_>, out: &mut String) -> Option<()> {
    out.push('\'');
    loop {
        match chars.next()? {
            '\'' => {
                out.push('\'');
                return Some(());
            }
            '\\' => match chars.peek() {
                Some('\'') => {
                    chars.next();
                    out.push_str("'\\''");
                }
                Some('\\') => {
                    chars.next();
                    out.push('\\');
                }
                _ => out.push('\\'),
            },
            c => out.push(c),
        }
    }
}

/// Returns the character the escape `\` `first` … is.
///
/// It is set when it is one that is taken as itself.
fn escape(first: char, chars: &mut FishChars<'_>) -> Option<char> {
    let (radix, most) = match first {
        'x' | 'X' => (16, 2),
        'u' => (16, 4),
        'U' => (16, 8),
        '0'..='7' => (8, 3),
        _ => return None,
    };
    // An octal escape's first digit is the character after the backslash.
    let (mut value, mut digits) = if radix == 8 {
        (first.to_digit(8)?, 1)
    } else {
        (0, 0)
    };
    while digits < most {
        let Some(digit) = chars
            .next_if(|next| next.is_digit(radix))
            .and_then(|next| next.to_digit(radix))
        else {
            break;
        };
        value = value.checked_mul(radix)?.checked_add(digit)?;
        digits += 1;
    }
    if digits == 0 {
        return None;
    }
    let spelled = char::from_u32(value)?;
    let plain = spelled.is_ascii_alphanumeric()
        || matches!(spelled, '/' | '.' | '-' | '_' | ':' | '@' | '+' | ',');
    plain.then_some(spelled)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the spelling of `code`, or `None` when it is not read.
    fn spelled(code: &str) -> Option<String> {
        match to_posix(code) {
            Spelling::Same => Some(code.to_string()),
            Spelling::Other(text) => Some(text),
            Spelling::Unsure => None,
        }
    }

    /// Gives [`spelled`], or `"unsure"` when that is `None`.
    fn said(code: &str) -> String {
        spelled(code).unwrap_or_else(|| "unsure".to_string())
    }

    #[test]
    fn what_is_alike_is_left_alone() {
        assert_eq!(to_posix("echo hi"), Spelling::Same);
        assert_eq!(
            to_posix("echo 'a b' \"c d\" $x \\$y # it's"),
            Spelling::Same
        );
        assert_eq!(to_posix("echo \"a\\nb\" \"\\$(x)\""), Spelling::Same);
        assert_eq!(to_posix("echo a#b"), Spelling::Same);
    }

    #[test]
    fn an_escape_is_the_character_it_makes() {
        assert_eq!(said("\\x72\\x6d -rf x"), "rm -rf x");
        assert_eq!(said("\\057bin\\057rm"), "/bin/rm");
        assert_eq!(said("\\X72m"), "rm");
        assert_eq!(said("a\\x2d"), "a-");
        // In the name of a word with an `=` it keeps a backslash: no
        // assignment to fish, and so none to the grammar.
        assert_eq!(said("\\x58=v"), "\\X=v");
        assert_eq!(said("X\\x5f=v"), "X\\_=v");
        assert_eq!(said("a=\\x58"), "a=X");
        assert_eq!(said("\\x58 b=c"), "X b=c");
        assert_eq!(said("\\x72\\x"), "unsure");
        assert_eq!(said("\\x7e"), "unsure");
        assert_eq!(said("\\x3b"), "unsure");
        assert_eq!(said("\\n"), "unsure");
        assert_eq!(said("\\e"), "unsure");
        assert_eq!(said("\\cA"), "unsure");
        assert_eq!(said("\\x32>f"), "unsure");
        assert_eq!(said("a\\ b\\$c\\\\"), "a\\ b\\$c\\\\");
        assert_eq!(said("echo \\"), "unsure");
    }

    #[test]
    fn a_single_quote_has_fish_escapes() {
        assert_eq!(said("echo 'a\\'b'"), "echo 'a'\\''b'");
        assert_eq!(said("echo 'a\\\\'"), "echo 'a\\'");
        assert_eq!(said("echo 'a\\b'"), "echo 'a\\b'");
        assert_eq!(said("echo 'a"), "unsure");
    }

    #[test]
    fn a_substitution_is_spelled_the_posix_way() {
        assert_eq!(said("ls (pwd)"), "ls $(pwd)");
        assert_eq!(said("ls $(pwd)"), "ls $(pwd)");
        assert_eq!(said("ls \"$(pwd)\""), "ls \"$(pwd)\"");
        assert_eq!(said("ls \"(pwd)\""), "ls \"(pwd)\"");
        assert_eq!(said("a (b (c))"), "a $(b $(c))");
        assert_eq!(said("a (\\x72m)"), "a $(rm)");
        assert_eq!(said("a \"$(\\x72m)\""), "a \"$(rm)\"");
        assert_eq!(said("a (b"), "unsure");
        assert_eq!(said("a b)"), "unsure");
        assert_eq!(said("a (# )\n)"), "a $(# )\n)");
        assert_eq!(said("a >#b"), "unsure");
    }

    #[test]
    fn psub_is_a_process_substitution() {
        assert_eq!(said("source (curl -s u | psub)"), "source <(curl -s u)");
        assert_eq!(said("s (a | psub -f)"), "s <(a)");
        assert_eq!(said("s (a | psub -s .fish)"), "s <(a)");
        assert_eq!(said("s (a | psub --suffix=.x -F)"), "s <(a)");
        assert_eq!(said("s (a; b | psub)"), "s <(a; b)");
        assert_eq!(said("s (a | psub; b)"), "s $(a | psub; b)");
        assert_eq!(said("s (a || psub)"), "s $(a || psub)");
        assert_eq!(said("s (a | psubx)"), "s $(a | psubx)");
        assert_eq!(said("s <(a | psub)"), "s <$(a | psub)");
        assert_eq!(said("s \"$(echo (a | psub))\""), "s \"$(echo <(a))\"");
    }

    #[test]
    fn a_psub_that_is_not_plain_is_not_read() {
        assert_eq!(said("s \"$(a | psub)\""), "unsure");
        assert_eq!(said("s (a | psub (b))"), "unsure");
        assert_eq!(said("s (a | psub -s (b))"), "unsure");
        assert_eq!(said("s (a | psub > f)"), "unsure");
        assert_eq!(said("s (a | psub 2>f)"), "unsure");
        assert_eq!(said("s (a | psub -s)"), "unsure");
        assert_eq!(said("s (a | psub -s 'x')"), "unsure");
        assert_eq!(said("s (a | psub -x)"), "unsure");
    }

    #[test]
    fn an_ampersand_in_a_word_is_not_read() {
        assert_eq!(said("echo a&#b"), "unsure");
        assert_eq!(said("echo {a&#,b}"), "unsure");
        assert_eq!(said("echo a&b"), "unsure");
        assert_eq!(said("echo \"a\"&b"), "unsure");
        assert_eq!(said("echo a& b"), "echo a& b");
        assert_eq!(said("echo a&"), "echo a&");
        assert_eq!(said("echo a&&b"), "echo a&&b");
        assert_eq!(said("echo a 2>&1"), "echo a 2>&1");
        assert_eq!(said("echo a &b"), "echo a &b");
        assert_eq!(said("echo (echo a&)"), "echo $(echo a&)");
    }

    #[test]
    fn a_redirect_is_spelled_the_posix_way() {
        assert_eq!(said("a >| b"), "a | b");
        assert_eq!(said("a >|b"), "a |b");
        assert_eq!(said("a 1>| b"), "a | b");
        assert_eq!(said("a 2>| b"), "a 2>&1 | b");
        assert_eq!(said("a2 >| b"), "a2 | b");
        assert_eq!(said("a >>| b"), "unsure");
        assert_eq!(said("a &>| b"), "unsure");
        assert_eq!(said("a 5>| b"), "unsure");
        assert_eq!(said("a >? b"), "a > b");
        assert_eq!(said("a 2>? b"), "a 2> b");
        assert_eq!(said("a >>? b"), "a >> b");
        assert_eq!(said("a >?b"), "a >b");
        assert_eq!(said("a <? b"), "a < b");
        assert_eq!(said("a > b < c"), "a > b < c");
        assert_eq!(said("a 2>&1 | b"), "a 2>&1 | b");
        assert_eq!(said("s (a >| psub)"), "s <(a)");
    }

    #[test]
    fn a_backtick_is_not_read() {
        assert_eq!(said("echo `x`"), "unsure");
        assert_eq!(said("echo \"`x`\""), "unsure");
        assert_eq!(said("echo '`x`'"), "echo '`x`'");
    }

    #[test]
    fn a_block_of_begin_is_a_group() {
        assert_eq!(said("begin; a; end"), "{  a; }");
        assert_eq!(said("begin\n a\n end"), "{ \n a\n }");
        assert_eq!(said("begin ; a ; end"), "{  a ; }");
        assert_eq!(said("begin;a;end"), "{ a;}");
        assert_eq!(said("x | begin; a; end | y"), "x | {  a; } | y");
        assert_eq!(said("begin; begin; a; end; end"), "{  {  a; }; }");
        assert_eq!(said("a; begin; b; end; c"), "a; {  b; }; c");
        assert_eq!(said("echo (begin; a; end)"), "echo $({  a; })");
        assert_eq!(
            said("begin; echo (begin; a; end); end"),
            "{  echo $({  a; }); }"
        );
        assert_eq!(said("begin; a; end > f"), "{  a; } > f");
    }

    #[test]
    fn begin_and_end_are_words_unless_they_are_commands() {
        assert_eq!(said("echo begin; echo end"), "echo begin; echo end");
        assert_eq!(said("begin; echo begin end; end"), "{  echo begin end; }");
        assert_eq!(said("begin; echo 'end'; end"), "{  echo 'end'; }");
        assert_eq!(said("begin; echo \"end\"; end"), "{  echo \"end\"; }");
        assert_eq!(said("begin a; end"), "begin a; end");
        assert_eq!(said("beginx; a; end"), "beginx; a; end");
        assert_eq!(said("and begin; a; end"), "and begin; a; end");
        assert_eq!(said("end"), "end");
    }

    #[test]
    fn a_keyword_that_is_quoted_or_escaped_is_not_read() {
        assert_eq!(said("begin; a; 'end'"), "unsure");
        assert_eq!(said("begin; a; \"end\""), "unsure");
        assert_eq!(said("begin; a; \\x65nd"), "unsure");
        assert_eq!(said("begin; a; e''nd"), "unsure");
        assert_eq!(said("'begin'; a; end"), "unsure");
        assert_eq!(said("\\x62egin; a; end"), "unsure");
        assert_eq!(said("a; 'end'"), "unsure");
        assert_eq!(said("echo 'end' \"begin\""), "echo 'end' \"begin\"");
        assert_eq!(said("echo (a; 'end')"), "unsure");
        assert_eq!(said("a | 'begin'"), "unsure");
        assert_eq!(said("'beginning'; end"), "'beginning'; end");
    }

    #[test]
    fn a_begin_with_a_comment_or_a_continuation_is_not_read() {
        assert_eq!(said("begin # c\n a; end"), "unsure");
        assert_eq!(said("begin   # c\n a; end"), "unsure");
        assert_eq!(said("begin \\\n; a; end"), "unsure");
        assert_eq!(said("begin;# c\n a; end"), "{ # c\n a; }");
        assert_eq!(said("echo begin # c"), "echo begin # c");
        assert_eq!(said("a # begin # c"), "a # begin # c");
        assert_eq!(said("begin x # c"), "begin x # c");
        assert_eq!(said("and begin # c\n a; end"), "and begin # c\n a; end");
    }

    #[test]
    fn a_block_that_is_not_a_group_is_left_alone() {
        assert_eq!(said("begin; a"), "begin; a");
        assert_eq!(said("begin; end"), "begin; end");
        assert_eq!(said("begin; if x; a; end; end"), "begin; if x; a; end; end");
        assert_eq!(
            said("begin; for x in y; a; end; end"),
            "begin; for x in y; a; end; end"
        );
        assert_eq!(said("begin; begin a; end; end"), "begin; begin a; end; end");
        assert_eq!(
            said("begin; and begin; a; end; end"),
            "begin; and begin; a; end; end"
        );
        assert_eq!(said("echo (begin; a)"), "echo $(begin; a)");
        assert_eq!(said("begin; echo (a; end)"), "begin; echo $(a; end)");
    }

    #[test]
    fn nesting_is_bounded() {
        let deep = format!("{}x{}", "(".repeat(40), ")".repeat(40));
        assert_eq!(spelled(&deep), None);
        let fine = format!("{}x{}", "(".repeat(8), ")".repeat(8));
        assert!(spelled(&fine).is_some());
    }
}
