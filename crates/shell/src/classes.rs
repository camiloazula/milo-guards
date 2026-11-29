//! The characters a grammar's scanner reads by the C library of the host.
//!
//! The scanners of the bash, PowerShell and JavaScript grammars ask the C
//! library whether a character is a space, a letter or a digit (`iswspace`,
//! `iswalpha`, `iswalnum`, `iswdigit`), and the libraries disagree past
//! ASCII: glibc's and Apple's C locale class no other character, musl's and
//! Microsoft's class Unicode's, each by its own table, and Microsoft's
//! `wint_t` is 16 bits, so a character past U+FFFF is read as the one its low
//! 16 bits name (U+13000 as U+3000, a space). The same line could then be
//! read one way on one host and another way on the next.
//!
//! So the guard hands no grammar such a character, and its answer is the same
//! on every host. ASCII is classed alike by every library.
//!
//! - A POSIX text is handed to the grammar with every character past ASCII
//!   written as `_` (a name's character to every scanner and a space or
//!   a letter to none), once for each byte it has, so every range of the
//!   tree is a range of the text as written and the walk reads the words
//!   from it. The grammar's own lexer reads such a character as part of a
//!   word, as it is read here, so the tree is the one it makes of the text.
//!   A text that holds a space or a blank some library reads as one where a
//!   scanner may ask about it (outside quotes and comments, inside a
//!   substitution, an expansion or the text of a here-document where it
//!   starts a word or a line), or a character past ASCII in the name of an
//!   assignment (zsh reads it as one where bash runs a command), is
//!   `unknown` as well. A letter, a name of a file, a word of another script
//!   or an emoji is no such thing, and the line gets the answer of its ASCII
//!   twin (see [`posix_varies`] and [`blank`]).
//! - A PowerShell text is written with the spaces that are not ASCII ones as
//!   ASCII ones before the grammar sees it (`powershell::spelling`), and its
//!   scanner asks only whether a character is a space, so only a character
//!   past U+FFFF whose low 16 bits Microsoft's table classes as one counts:
//!   it is handed to the grammar as U+20041, which no library classes as a
//!   space, the length of the other, and read as PowerShell reads it, a
//!   letter (see [`powershell_stand_in`]).
//!
//! cmd's and Python's grammars ask the library nothing; JavaScript's and
//! Ruby's are read by the code reader (`milo-guards-code`).

use std::borrow::Cow;

/// Why a text with a character a scanner may read by the host's library is
/// not read whole.
pub(crate) const VARIES: &str = "holds a character that some systems read as a space or a letter";

/// `text` as the bash grammar is handed it: each character past ASCII written
/// as `_` once for each byte it has.
pub(crate) fn posix_stand_in(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .flat_map(|c| std::iter::repeat_n(if c.is_ascii() { c } else { '_' }, c.len_utf8()))
            .collect(),
    )
}

/// A PowerShell text as the grammar is handed it: each character past
/// U+FFFF whose low 16 bits Microsoft's table classes as a space (U+13000,
/// whose low bits are U+3000) written as one no library classes as a space,
/// U+20041, of the same length.
pub(crate) fn powershell_stand_in(text: &str) -> Cow<'_, str> {
    let varies = |c: char| {
        let code = u32::from(c);
        code > 0xFFFF && char::from_u32(code & 0xFFFF).is_some_and(space)
    };
    if text.is_ascii() || !text.chars().any(varies) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .map(|c| if varies(c) { '\u{20041}' } else { c })
            .collect(),
    )
}

/// A space a library may class as one: Unicode's white space, the control
/// characters of ASCII and the few some tables count too (U+180E, U+200B to
/// U+200F, U+2060, U+FEFF).
fn space(c: char) -> bool {
    c.is_whitespace()
        || c.is_ascii_control()
        || matches!(
            c,
            '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}'
        )
}

/// What a POSIX shell is reading at a point of a text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Posix {
    /// Commands: where the scanner asks of every character.
    Code,
    /// Inside `( … )` or `$( … )`: commands, to the matching `)`.
    Paren,
    /// Inside `$(( … ))` or `(( … ))`: arithmetic, to its `))`, where `<<`
    /// is a shift.
    Arith,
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

/// A here-document whose body is still to come, or being read.
struct Document {
    word: Vec<char>,
    /// Whether `<<-` takes the tabs off the front of the body's lines.
    tabs: bool,
    /// Whether the delimiter had a quote or a backslash: the body is then
    /// plain text.
    quoted: bool,
}

/// Whether a POSIX shell text holds a [`blank`] where a scanner may ask the C
/// library about it, or a character past ASCII in the name of an assignment
/// where a command's name or a prefix assignment may stand (see
/// [`assignment`]). The grammars' scanners are handed a token at its start,
/// and read on through a word, so a blank counts where it
/// stands outside quotes, comments and escapes, inside `$( … )`, a backtick,
/// `$(( … ))` and `${ … }` wherever they stand, and in the text of double
/// quotes and an unquoted here-document's body where it starts a run of
/// text (after an expansion, an escape or a line break, and after a `$`),
/// and at the start of a line of any here-document's body, after its white
/// space. Not inside single quotes, a `$'…'`, a comment, or inside a run of
/// text in double quotes. The text is read in one pass, with a stack and no
/// recursion, so its cost grows with its length however it nests.
pub(crate) fn posix_varies(text: &str) -> bool {
    if text.is_ascii() {
        return false;
    }
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let blank_at = |i: usize| chars.get(i).is_some_and(|c| blank(*c));
    let mut stack = vec![Posix::Code];
    let mut word_start = true;
    // Whether a command's name or a prefix assignment may stand here.
    let mut cmd_pos = true;
    // Whether the last character was part of a run of text the grammar reads
    // as one token (in double quotes and an unquoted here-document's body).
    let mut run = false;
    // Whether the last character was a `$` or part of the name after it.
    let mut name = false;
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
                    run = false;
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
                    return true;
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
                run = false;
            }
        }
        let context = stack.last().copied().unwrap_or(Posix::Code);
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
                let mut plain = true;
                let named = std::mem::take(&mut name);
                match c {
                    '\\' => {
                        plain = false;
                        if blank_at(i + 1) {
                            return true;
                        }
                        i += 1;
                    }
                    '"' if context == Posix::Double => {
                        plain = false;
                        stack.pop();
                    }
                    '$' if next == Some('(') && at(i + 2) == Some('(') => {
                        plain = false;
                        stack.push(Posix::Arith);
                        i += 2;
                    }
                    '$' if next == Some('(') => {
                        plain = false;
                        stack.push(Posix::Paren);
                        starts = true;
                        cmd_pos = true;
                        i += 1;
                    }
                    '$' if next == Some('{') => {
                        plain = false;
                        stack.push(Posix::Brace);
                        i += 1;
                    }
                    '$' => {
                        plain = false;
                        name = true;
                        if blank_at(i + 1) {
                            return true;
                        }
                    }
                    '`' => {
                        plain = false;
                        stack.push(Posix::Tick);
                        starts = true;
                        cmd_pos = true;
                    }
                    // The name of an expansion, or the one character of a
                    // special parameter, is the expansion's.
                    c if named && (c.is_ascii_alphanumeric() || c == '_') => {
                        plain = false;
                        name = true;
                    }
                    c if !c.is_ascii() => {
                        if named && c.is_alphanumeric() {
                            plain = false;
                            name = true;
                        } else if !run && blank(c) {
                            return true;
                        }
                    }
                    _ if named => plain = false,
                    _ => {}
                }
                run = plain;
            }
            Posix::Code | Posix::Paren | Posix::Arith | Posix::Tick | Posix::Brace => {
                run = false;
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
                        Some(true) => return true,
                        Some(false) => {}
                        None => cmd_pos = keyword(&chars, i),
                    }
                }
                match c {
                    '\\' => {
                        if blank_at(i + 1) {
                            return true;
                        }
                        i += 1;
                    }
                    '\'' => stack.push(Posix::Single),
                    '"' => stack.push(Posix::Double),
                    '$' if next == Some('\'') => {
                        stack.push(Posix::Ansi);
                        i += 1;
                    }
                    '$' if next == Some('(') && at(i + 2) == Some('(') => {
                        stack.push(Posix::Arith);
                        i += 2;
                    }
                    '$' if next == Some('(') => {
                        stack.push(Posix::Paren);
                        i += 1;
                    }
                    '$' if next == Some('{') => {
                        stack.push(Posix::Brace);
                        i += 1;
                    }
                    '(' if word_start && next == Some('(') && context != Posix::Arith => {
                        stack.push(Posix::Arith);
                        i += 1;
                    }
                    '(' => stack.push(Posix::Paren),
                    ')' if context == Posix::Arith && next == Some(')') => {
                        stack.pop();
                        i += 1;
                    }
                    ')' if matches!(context, Posix::Paren | Posix::Arith) => {
                        stack.pop();
                    }
                    '`' if context == Posix::Tick => {
                        stack.pop();
                    }
                    '`' => stack.push(Posix::Tick),
                    '}' if context == Posix::Brace => {
                        stack.pop();
                    }
                    '#' if word_start && !matches!(context, Posix::Brace | Posix::Arith) => {
                        while at(i + 1).is_some_and(|c| c != '\n') {
                            i += 1;
                        }
                    }
                    '<' if next == Some('<') && context != Posix::Arith && body.is_none() => {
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
                            let Some((document, end)) = delimiter(&chars, i + 1, tabs) else {
                                return true;
                            };
                            waiting.push_back(document);
                            i = end;
                            word_start = false;
                            continue;
                        }
                    }
                    '\n' if body.is_none() && !waiting.is_empty() => {
                        if !matches!(context, Posix::Arith) {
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
                    c if blank(c) => return true,
                    _ => {}
                }
                starts = c.is_ascii_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')');
                // A substitution or a group starts commands.
                let opened =
                    stack.len() > depth && matches!(stack.last(), Some(Posix::Paren | Posix::Tick));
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
    false
}

/// A character past ASCII that some C library reads as a space or a blank:
/// Unicode's white space (U+0085, U+00A0, U+1680, U+2000 to U+200A, U+2028,
/// U+2029, U+202F, U+205F, U+3000) and U+180E, U+200B to U+200D, U+2060 and
/// U+FEFF, and a character past U+FFFF whose low 16 bits are one (Microsoft's
/// library reads it so). Unicode's properties are the same on every host; the
/// libraries' tables are not, so this is a fixed one that holds all of them.
fn blank(c: char) -> bool {
    let low = |c: char| {
        !c.is_ascii()
            && (c.is_whitespace()
                || matches!(
                    c,
                    '\u{180e}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
                ))
    };
    let code = u32::from(c);
    low(c) || (code > 0xFFFF && char::from_u32(code & 0xFFFF).is_some_and(low))
}

/// Whether the word that starts at `at` is `NAME=` or `NAME+=` (a name of
/// letters, digits, `_` and characters past ASCII), and if it is, whether its
/// name holds a character past ASCII, which zsh reads as part of a name where
/// bash runs a command.
fn assignment(chars: &[char], at: usize) -> Option<bool> {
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
fn keyword(chars: &[char], at: usize) -> bool {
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
fn push_body(stack: &mut Vec<Posix>, document: &Document) {
    stack.push(if document.quoted {
        Posix::Single
    } else {
        Posix::Here
    });
}

/// The delimiter of a here-document that starts at `start` in `chars`, its
/// quotes and backslashes taken off, and where it ends. A quote holds spaces
/// (`<<"E F"`). `None` when a character past ASCII stands outside a quote
/// in it, where the scanner asks about it.
fn delimiter(chars: &[char], start: usize, tabs: bool) -> Option<(Document, usize)> {
    let mut word = Vec::new();
    let mut quoted = false;
    let mut quote: Option<char> = None;
    let mut i = start;
    while let Some(&c) = chars.get(i) {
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
                    if blank(next) {
                        return None;
                    }
                    word.push(next);
                }
            }
            (None, c)
                if c.is_whitespace() || matches!(c, ';' | '&' | '|' | '<' | '>' | '(' | ')') =>
            {
                break;
            }
            (None, c) => {
                if blank(c) {
                    return None;
                }
                word.push(c);
            }
        }
        i += 1;
    }
    Some((Document { word, tabs, quoted }, i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_past_ascii_outside_quotes_varies() {
        assert!(posix_varies("x=\u{3000}1 rm -rf ~"));
        assert!(posix_varies("ls a\u{a0}b"));
        assert!(posix_varies("echo a#x\u{2028}"));
        assert!(posix_varies("echo \\\u{3000}"));
        assert!(posix_varies("ls \u{13000}"));
        assert!(posix_varies("ls \u{feff}\u{200b}\u{180e}\u{2060}"));
        assert!(!posix_varies("ls cafe"));
    }

    #[test]
    fn a_letter_a_file_name_or_an_emoji_does_not() {
        for line in [
            "ls caf\u{e9}",
            "cat \u{65e5}\u{672c}\u{8a9e}.txt",
            "mkdir \u{dc}n\u{ef}code && cd \u{dc}n\u{ef}code",
            "echo h\u{e9}llo",
            "echo \u{1f389} \u{2026}",
            "echo a#caf\u{e9}",
            "echo \\\u{e9}",
            "echo \"\u{e9}\"",
            "echo \"$\u{e9}\"",
            "echo \"$(ls \u{e9})\"",
            "cat <<EOF\n\u{e9}x\n$(ls \u{e9})\nEOF",
            "cat <<'EOF'\n\u{e9}x\nEOF",
            "git commit -m \u{e9}",
            "curl x?q=\u{e9}",
            "echo --name=\u{e9}",
            "echo x=\u{e9}",
        ] {
            assert!(!posix_varies(line), "{line:?}");
        }
    }

    #[test]
    fn a_name_before_an_equals_sign_with_one_varies() {
        assert!(posix_varies("\u{e9}=1 rm -rf ~"));
        assert!(posix_varies("x=1 caf\u{e9}=2 rm"));
        assert!(posix_varies("a; \u{e9}+=1 rm"));
        assert!(posix_varies("echo \"$(\u{e9}=1 rm -rf ~)\""));
        assert!(posix_varies("if true; then \u{e9}=1; fi"));
        assert!(posix_varies("cat <<EOF\n$(\u{e9}=1 ls)\nEOF"));
        assert!(!posix_varies("echo \u{e9}=1"));
        assert!(!posix_varies("ls caf\u{e9}.txt=1"));
    }

    #[test]
    fn quotes_comments_and_runs_of_text_do_not() {
        assert!(!posix_varies("echo 'a\u{3000}b'"));
        assert!(!posix_varies("echo $'a\u{3000}b'"));
        assert!(!posix_varies("echo hi # a\u{3000}"));
        assert!(!posix_varies("echo \"a\u{3000}b\" \"a \u{3000} b\""));
        assert!(!posix_varies("echo \"$HOME/a\u{3000}b\""));
        assert!(posix_varies("echo \"\u{3000}\""));
        assert!(posix_varies("echo \"$\u{3000}\""));
        assert!(posix_varies("echo \"$HOME\u{3000}x\""));
        assert!(posix_varies("echo \"$(x)\u{3000}x\""));
        assert!(posix_varies("echo \"a\\\u{3000}\""));
    }

    #[test]
    fn code_inside_quotes_counts() {
        assert!(posix_varies("echo \"$(x\u{3000})\""));
        assert!(posix_varies("echo \"`x\u{3000}`\""));
        assert!(posix_varies("echo \"${x:-\u{3000}}\""));
        assert!(posix_varies("echo \"$((1\u{3000}+1))\""));
        assert!(posix_varies("echo \"$(a=\u{3000}1 rm -rf ~)\""));
        assert!(!posix_varies("echo \"$(echo 'a\u{3000}')\""));
    }

    #[test]
    fn here_documents_are_read_as_the_shell_ends_them() {
        assert!(!posix_varies("cat <<EOF\na\u{3000}b\nEOF\nls"));
        assert!(posix_varies("cat <<EOF\na\u{3000}b\nEOF\nls a\u{3000}b"));
        assert!(!posix_varies("cat <<-'EOF'\n\ta\u{3000}\n\tEOF"));
        assert!(posix_varies("cat <<EOF\u{3000}\nx\nEOF"));
        assert!(posix_varies("cat <<EOF\n$(x\u{3000})\nEOF"));
        assert!(posix_varies("cat <<EOF\n$\u{3000}\nEOF"));
        assert!(!posix_varies("cat <<'EOF'\n$(x\u{3000})\nEOF"));
        // A line of either body that starts with one is asked about.
        assert!(posix_varies("cat <<'EOF'\n\u{3000}EOF\nEOF"));
        assert!(posix_varies("cat <<'EOF'\n \t\u{3000}x\nEOF"));
        assert!(posix_varies("cat <<EOF\n\u{3000}x\nEOF"));
        assert!(!posix_varies("cat <<\"E F\"\nx \u{3000}\nE F\n"));
        // The body ends at the delimiter's line, and what follows is code.
        assert!(posix_varies("cat <<E\nx\nE\n\u{3000}"));
        assert!(posix_varies("cat <<A <<B\nx\nA\ny\nB\n\u{3000}"));
        assert!(!posix_varies(
            "cat <<A <<B\nx \u{3000}\nA\ny \u{3000}\nB\nls"
        ));
        assert!(posix_varies("echo $((1 << 2)); x\u{3000}"));
    }

    #[test]
    fn a_text_is_handed_to_the_grammar_with_none_of_them() {
        assert_eq!(posix_stand_in("ls cafe"), "ls cafe");
        assert_eq!(
            posix_stand_in("x=\u{3000}1 \u{e9}=2 \u{13000} 'caf\u{e9}'"),
            "x=___1 __=2 ____ 'caf__'"
        );
        assert_eq!(
            powershell_stand_in("Remove-Item x\u{13000}"),
            "Remove-Item x\u{20041}"
        );
        assert_eq!(
            powershell_stand_in("Write-Host \u{1f389}"),
            "Write-Host \u{1f389}"
        );
        assert_eq!(
            powershell_stand_in("Remove-Item caf\u{e9}"),
            "Remove-Item caf\u{e9}"
        );
    }
}
