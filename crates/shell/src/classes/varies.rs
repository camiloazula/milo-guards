//! Whether a POSIX shell text holds a character a host's C library may read
//! in a way of its own, found in one pass with a stack.

use super::{blank, holds_control_blank};

/// What a POSIX shell is reading at a point of a text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Posix {
    /// Commands: where the scanner asks of every character.
    Code,
    /// Inside `( … )` or `$( … )`: commands, to the matching `)`.
    Paren,
    /// Inside `$(( … ))` or `(( … ))`: arithmetic, to its `))`, where `<<`
    /// is a shift.
    Arith,
    /// Inside a `( … )` of arithmetic.
    Group,
    /// Inside the `[ … ]` of a subscript (`a[1<<2]`, `${a[1<<2]}`, `$[1<<2]`),
    /// where `<<` is a shift.
    Bracket,
    /// Inside backticks: commands, to the closing one.
    Tick,
    /// Inside `${ … }`: a parameter and its operator's words.
    Brace,
    /// Inside double quotes: text, with expansions and substitutions in it.
    Double,
    /// The body of a here-document whose delimiter is not quoted: text as
    /// double quotes read it, a `"` a plain character.
    Here,
    /// Inside single quotes, or the body of a quoted here-document.
    Single,
    /// Inside a `$'…'`, where a backslash escapes.
    Ansi,
}

/// One level of what a POSIX shell is reading.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) kind: Posix,
    /// Whether an arithmetic expression or a subscript is this level or one
    /// that holds it, where `<<` is a shift and no here-document starts.
    pub(super) arith: bool,
}

/// Start reading `kind` inside what the stack holds.
pub(super) fn open(stack: &mut Vec<Frame>, kind: Posix) {
    let arith = matches!(kind, Posix::Arith | Posix::Group | Posix::Bracket)
        || stack.last().is_some_and(|frame| frame.arith);
    stack.push(Frame { kind, arith });
}

/// A here-document whose body is still to come, or being read.
pub(super) struct Document {
    pub(super) word: Vec<char>,
    /// Whether `<<-` takes the tabs off the front of the body's lines.
    pub(super) tabs: bool,
    /// Whether the delimiter had a quote or a backslash: the body is then
    /// plain text.
    pub(super) quoted: bool,
}

/// What a POSIX shell text holds that a host's C library may read in a way
/// of its own (see [`posix_varies`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Varies {
    /// Nothing: the line gets the answer of its ASCII twin.
    No,
    /// A blank where a scanner may ask, or a character past ASCII in the
    /// name of an assignment.
    Unknown,
    /// A here-document with a character past ASCII in its delimiter: the
    /// grammar is handed the same word for two of a length.
    Unreadable,
}

/// Whether a POSIX shell text holds a [`blank`] where a scanner may ask the C
/// library about it, or a character past ASCII in the name of an assignment
/// where a command's name or a prefix assignment may stand (see
/// [`assignment`]), or a here-document whose delimiter holds a character
/// past ASCII, which the grammar is handed as one word for every other
/// of its length. The grammars' scanners are handed a token at its start,
/// and read on through a word, so a blank counts where it
/// stands outside quotes, comments and escapes, inside `$( … )`, a backtick,
/// `$(( … ))` and `${ … }` wherever they stand, in the text of double quotes
/// and an unquoted here-document's body right after a bare `$` (which the
/// grammar reads as the `$` of the word after a space), and at the start of a
/// line of any here-document's body, after its white space. Not inside single
/// quotes, a `$'…'`, a comment, nor in a run of text in double quotes: where
/// it starts, goes on (after the quote, an escape or a line break) or follows
/// an expansion, it is text in every shell and the grammar is handed none. The text
/// is read in one pass, with a stack and no recursion, so its cost grows with
/// its length however it nests.
#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
pub(crate) fn posix_varies(text: &str) -> Varies {
    if text.is_ascii() && !holds_control_blank(text) {
        return Varies::No;
    }
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let mut unknown = false;
    let mut stack = vec![Frame {
        kind: Posix::Code,
        arith: false,
    }];
    let mut word_start = true;
    // Whether a command's name or a prefix assignment may stand here.
    let mut cmd_pos = true;
    let mut waiting: std::collections::VecDeque<Document> = std::collections::VecDeque::new();
    // The body being read: its delimiter and where the stack stood.
    let mut body: Option<(Document, usize)> = None;
    let mut line_start = true;
    let mut i = 0;
    while let Some(c) = at(i) {
        if line_start {
            line_start = false;
            if let Some((document, base)) = &body {
                let end = chars
                    .get(i..)
                    .and_then(|rest| rest.iter().position(|c| *c == '\n'))
                    .map_or(chars.len(), |found| i + found);
                let line = chars.get(i..end).unwrap_or_default();
                let read = if document.tabs {
                    let first = line.iter().position(|c| *c != '\t').unwrap_or(line.len());
                    line.get(first..).unwrap_or_default()
                } else {
                    line
                };
                if read == document.word.as_slice() {
                    // The delimiter's line ends the body.
                    stack.truncate(*base);
                    body = None;
                    i = end;
                    word_start = true;
                    cmd_pos = true;
                    // The next here-document starts after this line.
                    if at(i) == Some('\n') {
                        i += 1;
                        line_start = true;
                        if let Some(next) = waiting.pop_front() {
                            push_body(&mut stack, &next);
                            body = Some((next, stack.len() - 1));
                        }
                    }
                    continue;
                }
                // Where a line starts, past its white space, is asked about.
                if line
                    .iter()
                    .find(|c| !c.is_ascii_whitespace())
                    .is_some_and(|c| blank(*c))
                {
                    unknown = true;
                }
                if document.quoted && stack.len() == base + 1 {
                    // Plain text: only where it starts a line is asked.
                    i = end;
                    if at(i) == Some('\n') {
                        i += 1;
                        line_start = true;
                    }
                    continue;
                }
            }
        }
        let context = stack.last().map_or(Posix::Code, |frame| frame.kind);
        let arith = stack.last().is_some_and(|frame| frame.arith);
        let next = at(i + 1);
        let mut starts = false;
        match context {
            Posix::Single => {
                if c == '\'' {
                    stack.pop();
                }
            }
            Posix::Ansi => match c {
                '\\' => i += 1,
                '\'' => {
                    stack.pop();
                }
                _ => {}
            },
            Posix::Double | Posix::Here => {
                match c {
                    // An escape is read with the text, not asked about.
                    '\\' => i += 1,
                    '"' if context == Posix::Double => {
                        stack.pop();
                    }
                    '$' if next == Some('(') && at(i + 2) == Some('(') => {
                        open(&mut stack, Posix::Arith);
                        i += 2;
                    }
                    '$' if next == Some('(') => {
                        open(&mut stack, Posix::Paren);
                        starts = true;
                        cmd_pos = true;
                        i += 1;
                    }
                    '$' if next == Some('{') => {
                        open(&mut stack, Posix::Brace);
                        i += 1;
                    }
                    // A `$` before a blank: the grammar reads one that some
                    // library classes as a space as the end of a bare `$`,
                    // and the next word as its name (`"$ x"` is `$x` to it).
                    '$' if at(i + 1).is_some_and(blank) => unknown = true,
                    '`' => {
                        open(&mut stack, Posix::Tick);
                        starts = true;
                        cmd_pos = true;
                    }
                    // Where an expansion ends, the text goes on as text in
                    // every shell, and the grammar is handed no blank there
                    // (`_`, or a character that is no name's where a name
                    // ends), so its reading is the shell's: a blank there is
                    // read whole (#400).
                    _ => {}
                }
            }
            Posix::Code
            | Posix::Paren
            | Posix::Arith
            | Posix::Group
            | Posix::Bracket
            | Posix::Tick
            | Posix::Brace => {
                let depth = stack.len();
                if word_start
                    && cmd_pos
                    && matches!(context, Posix::Code | Posix::Paren | Posix::Tick)
                    && !c.is_ascii_whitespace()
                    && !";&|()<>#".contains(c)
                {
                    // The word that starts here: a name and a `=` make an
                    // assignment, and a character past ASCII in the name
                    // makes zsh read one where bash runs a command.
                    match assignment(&chars, i) {
                        Some(true) => unknown = true,
                        Some(false) => {}
                        None => cmd_pos = keyword(&chars, i),
                    }
                }
                match c {
                    '\\' => {
                        if at(i + 1).is_some_and(blank) {
                            unknown = true;
                        }
                        i += 1;
                    }
                    '\'' => open(&mut stack, Posix::Single),
                    '"' => open(&mut stack, Posix::Double),
                    '$' if next == Some('\'') => {
                        open(&mut stack, Posix::Ansi);
                        i += 1;
                    }
                    '$' if next == Some('(') && at(i + 2) == Some('(') => {
                        open(&mut stack, Posix::Arith);
                        i += 2;
                    }
                    '$' if next == Some('(') => {
                        open(&mut stack, Posix::Paren);
                        i += 1;
                    }
                    '$' if next == Some('{') => {
                        open(&mut stack, Posix::Brace);
                        i += 1;
                    }
                    '$' if next == Some('[') => {
                        open(&mut stack, Posix::Bracket);
                        i += 1;
                    }
                    '(' if word_start && next == Some('(') && !arith => {
                        open(&mut stack, Posix::Arith);
                        i += 1;
                    }
                    '(' if arith => open(&mut stack, Posix::Group),
                    '(' => open(&mut stack, Posix::Paren),
                    ')' if context == Posix::Arith && next == Some(')') => {
                        stack.pop();
                        i += 1;
                    }
                    ')' if matches!(context, Posix::Paren | Posix::Arith | Posix::Group) => {
                        stack.pop();
                    }
                    // A subscript: `[` after a name, and inside one.
                    '[' if context == Posix::Bracket
                        || i.checked_sub(1)
                            .and_then(at)
                            .is_some_and(|p| p.is_ascii_alphanumeric() || p == '_') =>
                    {
                        open(&mut stack, Posix::Bracket);
                    }
                    ']' if context == Posix::Bracket => {
                        stack.pop();
                    }
                    '`' if context == Posix::Tick => {
                        stack.pop();
                    }
                    '`' => open(&mut stack, Posix::Tick),
                    '}' if context == Posix::Brace => {
                        stack.pop();
                    }
                    '#' if word_start
                        && !matches!(
                            context,
                            Posix::Brace | Posix::Arith | Posix::Group | Posix::Bracket
                        ) =>
                    {
                        while at(i + 1).is_some_and(|c| c != '\n') {
                            i += 1;
                        }
                    }
                    '<' if next == Some('<') && body.is_none() => {
                        i += 1;
                        if at(i + 1) == Some('<') {
                            // A here-string's word is a word.
                            i += 1;
                        } else {
                            let tabs = at(i + 1) == Some('-');
                            if tabs {
                                i += 1;
                            }
                            while at(i + 1).is_some_and(|c| c == ' ' || c == '\t') {
                                i += 1;
                            }
                            let read = delimiter(&chars, i + 1, tabs);
                            if read.wide {
                                return Varies::Unreadable;
                            }
                            // Only where commands are read does `<<` start a
                            // here-document; in arithmetic and a subscript
                            // it is a shift, and the word is read on.
                            if matches!(context, Posix::Code | Posix::Paren | Posix::Tick) && !arith
                            {
                                waiting.push_back(read.document);
                                i = read.end;
                                word_start = false;
                                continue;
                            }
                        }
                    }
                    '\n' if body.is_none() && !waiting.is_empty() => {
                        if !arith {
                            if let Some(next) = waiting.pop_front() {
                                push_body(&mut stack, &next);
                                body = Some((next, stack.len() - 1));
                            }
                        }
                        line_start = true;
                        word_start = true;
                        cmd_pos = true;
                        i += 1;
                        continue;
                    }
                    c if blank(c) => unknown = true,
                    _ => {}
                }
                starts = c.is_ascii_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')');
                // A substitution or a group starts commands.
                let opened = stack.len() > depth
                    && matches!(
                        stack.last(),
                        Some(Frame {
                            kind: Posix::Paren | Posix::Tick,
                            ..
                        })
                    );
                starts |= opened;
                if opened || matches!(c, ';' | '&' | '|' | '(' | '\n' | '`') {
                    cmd_pos = true;
                }
            }
        }
        if c == '\n' {
            line_start = true;
        }
        word_start = starts;
        i += 1;
    }
    if unknown {
        Varies::Unknown
    } else {
        Varies::No
    }
}

/// Whether the word that starts at `at` is `NAME=` or `NAME+=` (a name of
/// letters, digits, `_` and characters past ASCII), and if it is, whether its
/// name holds a character past ASCII, which zsh reads as part of a name where
/// bash runs a command.
pub(super) fn assignment(chars: &[char], at: usize) -> Option<bool> {
    let mut wide = false;
    for (offset, c) in chars.get(at..)?.iter().enumerate() {
        match c {
            '=' if offset > 0 => return Some(wide),
            '+' if offset > 0 && chars.get(at + offset + 1) == Some(&'=') => return Some(wide),
            c if c.is_ascii_alphanumeric() || *c == '_' => {}
            c if !c.is_ascii() && !blank(*c) => wide = true,
            _ => return None,
        }
    }
    None
}

/// Whether the word that starts at `at` is one after which a command's name
/// may stand again (`if`, `then`, `do`, `!`, `time` and the like).
pub(super) fn keyword(chars: &[char], at: usize) -> bool {
    let word: String = chars
        .get(at..)
        .unwrap_or_default()
        .iter()
        .take_while(|c| !c.is_whitespace() && !";&|()<>".contains(**c))
        .take(8)
        .collect();
    matches!(
        word.as_str(),
        "if" | "then" | "else" | "elif" | "do" | "while" | "until" | "time" | "!" | "{" | "coproc"
    )
}

/// Start reading the body of a here-document: text as double quotes read it
/// when its delimiter was not quoted, plain text when it was.
pub(super) fn push_body(stack: &mut Vec<Frame>, document: &Document) {
    open(
        stack,
        if document.quoted {
            Posix::Single
        } else {
            Posix::Here
        },
    );
}

/// A here-document's delimiter as it is read (see [`delimiter`]).
pub(super) struct Delimiter {
    pub(super) document: Document,
    /// Where the delimiter ends.
    pub(super) end: usize,
    /// Whether a character past ASCII stands in it, quoted or not.
    pub(super) wide: bool,
}

/// The delimiter of a here-document that starts at `start` in `chars`, its
/// quotes and backslashes taken off, and where it ends: at an ASCII space or
/// one of `;&|<>()`, as the grammar reads it (it is handed no space past
/// ASCII). A quote holds spaces (`<<"E F"`).
pub(super) fn delimiter(chars: &[char], start: usize, tabs: bool) -> Delimiter {
    let mut word = Vec::new();
    let mut quoted = false;
    let mut quote: Option<char> = None;
    let mut wide = false;
    let mut i = start;
    while let Some(&c) = chars.get(i) {
        wide |= !c.is_ascii();
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                quoted = true;
            }
            (None, '\\') => {
                quoted = true;
                i += 1;
                if let Some(&next) = chars.get(i) {
                    wide |= !next.is_ascii();
                    word.push(next);
                }
            }
            (None, c)
                if (c.is_ascii() && c.is_whitespace())
                    || matches!(c, ';' | '&' | '|' | '<' | '>' | '(' | ')') =>
            {
                break;
            }
            (None, c) => word.push(c),
        }
        i += 1;
    }
    Delimiter {
        document: Document { word, tabs, quoted },
        end: i,
        wide,
    }
}
