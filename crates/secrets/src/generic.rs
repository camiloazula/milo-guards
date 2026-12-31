//! A password, a secret or a token written down as the value of a name.
//!
//! Examples are `password=hunter22`, `"api_key": "…"` and `export TOKEN=…`.
//!
//! This is the one detector that reads a name. So it is the one where code
//! is easy to mistake for a secret (`password: String`, `token = self.token`,
//! `let secret = get_secret();`). It judges the value it reads.
//!
//! **Where a value ends is decided on the text as it was written**, with the
//! quoting and the separators that text uses. Reading escapes is for
//! recognising a secret, never for ending one. So `%26`, `%20`, `"` and a
//! JSON `\"` inside a value are part of it:
//!
//! - a value in quotes ends at its closing quote, read with the escaping of
//!   the formats that write one: `\"` and `\'` (JSON, shell, code), `''`
//!   (YAML, SQL);
//! - a value in a string written `\"…\"` ends at the closing `\"`;
//! - any other value ends at white space or the end of the line. It also
//!   ends at the closer of the bracket or quote the name sits in (`(a=b)`,
//!   `"a=b"`). And it ends at the format's own separator: `&` before another
//!   `name=` of a query, `;` before another `Name=` of a connection string.
//!   A `|`, `,`, `(` or backtick does not end it;
//! - such a value inside an open double-quoted string also ends at a line end
//!   the string writes (`\n`, `\r`). A value in quotes or braces must close
//!   before it: one that does not is read as a value with no quotes. In quotes,
//!   a backslash of the value before a line end escapes it, as before a newline.
//!
//! A log or a `.jsonl` file writes a whole text in one string. So a name
//! judged there must get the answer it gets in the text itself. [`Walk`] goes
//! over the written text once and holds which strings the line has open:
//!
//! - a quote is `"`, `\"`, `\\\"` or seven backslashes and `"`, one for each
//!   depth of strings in strings. Single quotes are not read, since prose has
//!   apostrophes;
//! - a line end is written with the backslashes of its string's depth: `\n` in
//!   a string, `\\n` in a string in a string. So `\\n` in a plain string is a
//!   backslash and an `n` of the value;
//! - a written line end closes the strings deeper than the one that writes it,
//!   as a newline closes them all;
//! - after a written line end, the `n` or `r` is not part of the next name;
//! - a name that begins a written line is on a line of its own, as in an
//!   environment file. So is one that begins a string, when its value ends at a
//!   written line end.
//!
//! With no open string, a `\n` in a value is part of it (`PASSWORD=ab\ncd12`).
//! Two cases are read wrongly, and are accepted. In each, a password with `\n`
//! or `\r` in it may be cut, or not found at all when what is left is no value.
//! That holds for a password in quotes too (`"password='ab\ncd12ef'"`):
//!
//! - a stray `"` earlier on the line opens a string that is not there;
//! - a string that keeps its backslashes, as a shell's `"ab\ncd"` does, is read
//!   as one that writes a line end.
//!
//! The text is scanned once from front to back: after a value has been read,
//! accepted or not, the scan goes on after it, so no value is read again. A
//! brace that does not close is remembered ([`OpenBraces`]).
//!
//! The value is judged by what it is:
//!
//! - the name must end in a word that names a secret (`password`, `secret`,
//!   `token`, `api_key`, …); `tokens`, `max_tokens` and `password_hash` do
//!   not;
//! - a value that is no value is not a secret:
//!   - empty, or shorter than six characters;
//!   - a reference to a variable or a template field;
//!   - a stand-in ([`text::is_placeholder`]);
//!   - a call, an index, or a chain of names;
//!   - the value of a cursor of pagination (`next_page_token`);
//!   - a quoted word of a locale file (`"password": "Contraseña"`);
//!   - a quoted value of under eight characters after `token` or `api_key`;
//! - a quoted value has no space in it;
//! - an unquoted value is a secret only in one of these cases:
//!   - the name is tied to it (`password=value`), as an environment file, a
//!     query or a connection string write it;
//!   - it has a digit in it (`password: hunter22`), which a word of code
//!     does not;
//!   - it ends in `=` (base64 padding).
//!
//! The span is the value, without its quotes, so a caller that scrubs it
//! keeps the name.

use std::sync::OnceLock;

use regex::Regex;

use crate::mask::Mask;
use crate::reading::Reading;
use crate::scan::Hit;
use crate::{text, Rule};

/// A name, and the operator after it, up to the value.
const KEY: &str = r#"([A-Za-z_][A-Za-z0-9_.\-]{0,79})\\?["']?[ \t]*(?::=|=>|==|[:=])[ \t]*"#;

/// What a lowercase text must hold for any name here to be a secret's.
const NEEDLES: [&str; 8] = [
    "pass",
    "pwd",
    "secret",
    "token",
    "key",
    "credential",
    "auth",
    "private",
];

/// The shortest value read as a secret.
const MIN_VALUE: usize = 6;

/// How far past a separator a name and its `=` are looked for.
const LOOKAHEAD: usize = 40;

fn key() -> Option<&'static Regex> {
    static REGEX: OnceLock<Option<Regex>> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(KEY).ok()).as_ref()
}

/// Adds a hit for each secret written as a name's value in the text.
pub(crate) fn add_hits(reading: &Reading<'_>, lower: &str, out: &mut Vec<Hit>) {
    if !NEEDLES.iter().any(|needle| lower.contains(needle)) {
        return;
    }
    let Some(regex) = key() else {
        return;
    };
    let read = reading.text();
    let written = reading.written();
    let mut at = 0;
    let mut walk = Walk::new(written);
    let mut open_braces = OpenBraces::default();
    while let Some(captures) = regex.captures_at(read, at) {
        let (Some(whole), Some(name)) = (captures.get(0), captures.get(1)) else {
            break;
        };
        // A name that is not a secret's has its value read as the text goes
        // on: a name written inside it is still found.
        at = whole.end();
        let gap = read.get(name.end()..whole.end()).unwrap_or_default();
        let name_end = reading.written_point(name.end());
        let mut name_at = reading.written_point(name.start());
        let mut name = name.as_str();
        walk.advance(name_at + 1);
        // A written line end stops after the first letter: it is not the name's.
        if walk.content == name_at + 1 {
            name = name.get(1..).unwrap_or_default();
            name_at += 1;
        }
        let Some(word) = secret_word(name) else {
            continue;
        };
        if is_cursor(name) {
            continue;
        }
        let tied = !gap.contains([' ', '\t']) && gap.trim_matches(['"', '\'', '\\']) == "=";
        // A key of data is written in quotes: `"password": "…"`.
        let key_quoted = gap.trim_start_matches('\\').starts_with(['"', '\'']);
        let from = reading.written_point(whole.end());
        let begins_line = walk.begins_line(written, name_at);
        let opens_string = walk.opens_string;
        walk.advance(from);
        let around = Around {
            enclosure: enclosure(written, name_at, name_end),
            strings: walk.strings,
        };
        let Some(value) = read_value(written, from, around, &mut open_braces) else {
            continue;
        };
        // Whatever is decided, the scan goes on after the value.
        at = at.max(reading.read_point(value.after));
        let raw = written.get(value.start..value.end).unwrap_or_default();
        // A string that only begins with the name may be a line of code.
        let env_file = tied && begins_line && (!opens_string || value.at_line_end);
        // A word of a locale file under a key of data, not a password.
        let label = value.quoted && key_quoted && is_label(raw);
        if !label
            && accept(
                word,
                raw,
                &Written {
                    quoted: value.quoted,
                    tied,
                    env_file,
                },
            )
        {
            out.push(Hit {
                rule: Rule::GenericSecret,
                reason: "holds a password or secret",
                start: reading.read_point(value.start),
                end: reading.read_point(value.end),
                mask: Mask::Length,
            });
        }
    }
}

/// What closes the string or the bracket a name is written in.
#[derive(Clone, Copy)]
struct Enclosure {
    /// The closing character.
    closer: char,
    /// Whether the opening one was written `\"`: the closer is `\"` too.
    escaped: bool,
}

/// Returns the quote or bracket a name sits in.
///
/// It is the character just before the name, unless that character is the
/// name's own opening quote (`"password": …`).
fn enclosure(written: &str, name_at: usize, name_end: usize) -> Option<Enclosure> {
    let before = text::before(written, name_at)?;
    let closer = match before {
        '"' | '\'' | '`' => before,
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    };
    let escaped = text::before(written, name_at - before.len_utf8()) == Some('\\');
    let after = written.get(name_end..)?;
    let after = after.strip_prefix('\\').unwrap_or(after);
    if closer == before && after.starts_with(before) {
        return None;
    }
    Some(Enclosure { closer, escaped })
}

/// What a value is written inside of.
#[derive(Clone, Copy)]
struct Around {
    /// The quote or bracket the name sits in.
    enclosure: Option<Enclosure>,
    /// The strings open where the value begins.
    strings: Strings,
}

/// The value after an operator.
///
/// It says where the value is, whether it was quoted, and where reading
/// resumes. Offsets are in the written text.
struct Value {
    start: usize,
    end: usize,
    after: usize,
    quoted: bool,
    /// Whether an unquoted value ends at a written line end.
    at_line_end: bool,
}

fn read_value(
    written: &str,
    from: usize,
    around: Around,
    open_braces: &mut OpenBraces,
) -> Option<Value> {
    let rest = written.get(from..)?;
    let mut chars = rest.chars();
    let first = chars.next()?;
    // A quote, or a quote written `\"` because the whole is inside a string.
    let (quote, opening) = match (first, chars.next()) {
        ('"' | '\'', _) => (Some(first), 1),
        ('\\', Some(second @ ('"' | '\''))) => (Some(second), 2),
        _ => (None, 0),
    };
    if let Some(quote) = quote {
        let inner = rest.get(opening..)?;
        if let Some(enclosed) = read_quoted(inner, quote, opening == 2, around.strings) {
            return Some(Value {
                start: from + opening,
                end: from + opening + enclosed.length,
                after: from + opening + enclosed.with_closer,
                quoted: true,
                at_line_end: false,
            });
        }
        // A quote that never closes is not one: the value is what follows.
        return read_unquoted(written, from + opening, around);
    }
    // The braces of a connection string quote a value that holds `;`:
    // `Pwd={a;b}`, with `}}` for a brace of the value. `{{` and `{%` are the
    // marks of a template.
    if first == '{' && !rest.starts_with("{{") && !rest.starts_with("{%") {
        if let Some(enclosed) = open_braces.read(written, from + 1, around.strings) {
            return Some(Value {
                start: from + 1,
                end: from + 1 + enclosed.length,
                after: from + 1 + enclosed.with_closer,
                quoted: true,
                at_line_end: false,
            });
        }
    }
    read_unquoted(written, from, around)
}

/// The lengths of a value in quotes or braces, in bytes.
struct Enclosed {
    /// The length of the value.
    length: usize,
    /// The length of the value with its closing quote or brace.
    with_closer: usize,
}

/// Holds how far braces that do not close were read, for each set of strings.
///
/// A read that failed stopped at the end of its line. A later `{` before that
/// point, with the same strings open, fails there too. The text between is not
/// read again, so a line of `pwd={a ` is read in linear time.
///
/// Its `}` pair up the same way, since each read begins just after a `{`. The
/// strings matter because they say which written line ends stop a read.
#[derive(Default)]
struct OpenBraces([usize; Strings::SETS]);

impl OpenBraces {
    /// Reads the value in braces that begins at `from`, just after its `{`.
    fn read(&mut self, written: &str, from: usize, strings: Strings) -> Option<Enclosed> {
        let stopped = self.0.get_mut(strings.0)?;
        if from < *stopped {
            return None;
        }
        match read_braced(written.get(from..)?, strings) {
            Ok(enclosed) => Some(enclosed),
            Err(length) => {
                *stopped = from + length;
                None
            }
        }
    }
}

/// Returns the lengths of a value in braces, without and with the closing
/// brace.
///
/// The value closes on its line, which ends at a newline or where one of
/// `strings` writes a line end. When it does not, the error is how far the read
/// went.
fn read_braced(inner: &str, strings: Strings) -> Result<Enclosed, usize> {
    let bytes = inner.as_bytes();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\n' | b'\r' => break,
            b'}' if bytes.get(at + 1) == Some(&b'}') => at += 2,
            b'}' => {
                return Ok(Enclosed {
                    length: at,
                    with_closer: at + 1,
                })
            }
            // A run of backslashes is read once, whole.
            b'\\' => {
                let run = backslash_run(bytes, at);
                let letter = bytes.get(at + run);
                if matches!(letter, Some(b'n' | b'r')) && strings.line_end(run).is_some() {
                    break;
                }
                at += run;
            }
            _ => at += 1,
        }
    }
    Err(at)
}

/// Returns the lengths of a value in quotes, without and with its closing
/// quote.
///
/// The text `inner` is what follows the opening quote, and `strings` are those
/// open before it. The value closes on its line, which ends at a newline or
/// where one of them writes a line end. A backslash of the text just before such
/// a line end escapes it, as one before a newline does.
///
/// A read that fails needs no memory, unlike one of [`read_braced`]. A later
/// quote written the same way either closes the earlier read or closes at once.
/// So no two reads of one kind fail over the same text.
fn read_quoted(inner: &str, quote: char, escaped: bool, strings: Strings) -> Option<Enclosed> {
    let quote = u8::try_from(quote).ok()?;
    let bytes = inner.as_bytes();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\n' | b'\r' => return None,
            // A run of backslashes is read once, whole.
            b'\\' => {
                let run = backslash_run(bytes, at);
                let next = bytes.get(at + run);
                let line_end = strings.line_end(run);
                let line_end = line_end.filter(|_| matches!(next, Some(b'n' | b'r')));
                at += run;
                if let Some(unit) = line_end {
                    // The line end takes one unit of the run, and each backslash
                    // of the text two. An odd number of those escapes it.
                    if run / unit % 4 != 3 {
                        return None;
                    }
                    at += 1;
                } else if run % 2 == 1 {
                    // The last backslash of an odd run goes with what follows.
                    // The closing `\"` of a string written `\"…\"` takes its
                    // backslash with it; any other one escapes what follows.
                    if escaped && next == Some(&quote) {
                        return Some(Enclosed {
                            length: at - 1,
                            with_closer: at + 1,
                        });
                    }
                    at += 1;
                }
            }
            // `''` inside `'…'` is one quote of the value.
            b'\'' if quote == b'\'' && bytes.get(at + 1) == Some(&b'\'') => at += 2,
            byte if byte == quote => {
                return Some(Enclosed {
                    length: at,
                    with_closer: at + 1,
                })
            }
            _ => at += 1,
        }
    }
    None
}

fn read_unquoted(written: &str, from: usize, around: Around) -> Option<Value> {
    let Around { enclosure, strings } = around;
    let rest = written.get(from..)?;
    let bytes = rest.as_bytes();
    let closer = enclosure.map(|e| e.closer);
    // A quote that closes the string the name is in, as a string escapes it.
    // So `\"` and `''` are part of the value, and a bare `"` or `'` is the
    // end.
    let is_quote = closer.is_some_and(|c| matches!(c, '"' | '\''));
    let escaping = is_quote && !enclosure.is_some_and(|e| e.escaped);
    let mut length = 0;
    let mut backslashes = 0;
    let mut at_line_end = false;
    while let Some(&byte) = bytes.get(length) {
        // A run of backslashes is read once, whole.
        if byte == b'\\' {
            backslashes = backslash_run(bytes, length);
            let letter = bytes.get(length + backslashes);
            let line_end = strings
                .line_end(backslashes)
                .filter(|_| matches!(letter, Some(b'n' | b'r')));
            if let Some(unit) = line_end {
                length += backslashes - unit;
                at_line_end = true;
                break;
            }
            length += backslashes;
            continue;
        }
        let at_closer = closer.is_some_and(|c| u32::from(byte) == u32::from(c));
        if at_closer && escaping {
            if backslashes % 2 == 1 {
                backslashes = 0;
                length += 1;
                continue;
            }
            if byte == b'\'' && bytes.get(length + 1) == Some(&b'\'') {
                length += 2;
                continue;
            }
        }
        let ends = match byte {
            b' ' | b'\t' | b'\r' | b'\n' => true,
            b'&' => names_a_pair(bytes, length + 1, Pairs::Query),
            b';' => names_a_pair(bytes, length + 1, Pairs::ConnectionString),
            _ => at_closer,
        };
        if ends {
            break;
        }
        backslashes = 0;
        length += 1;
    }
    // The escaped closer of `\"…\"` takes its backslash with it.
    let at_closer =
        closer.is_some_and(|c| u32::from(bytes.get(length).copied().unwrap_or(0)) == u32::from(c));
    let escaped = enclosure.is_some_and(|e| e.escaped) && at_closer;
    let end = if escaped && length > 0 && bytes.get(length - 1) == Some(&b'\\') {
        length - 1
    } else {
        length
    };
    Some(Value {
        start: from,
        end: from + end,
        after: from + length,
        quoted: false,
        at_line_end,
    })
}

/// Which text a `name=value` pair is part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pairs {
    /// A URL query, whose pairs a `&` separates.
    Query,
    /// A connection string, whose pairs a `;` separates.
    ConnectionString,
}

/// Whether another pair follows a `&` or a `;`.
///
/// A pair is a name, and `=` within a few characters. A name of a connection
/// string may have spaces (`User Id=`); one of a query may not.
fn names_a_pair(bytes: &[u8], from: usize, pairs: Pairs) -> bool {
    let query = pairs == Pairs::Query;
    for &byte in bytes.iter().skip(from).take(LOOKAHEAD) {
        match byte {
            b'=' => return true,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' => {}
            b'%' | b'[' | b']' if query => {}
            b' ' if !query => {}
            _ => return false,
        }
    }
    false
}

/// Returns the word a name ends in, if it names a secret.
///
/// Its value may not repeat that word. It is `None` for any other name.
fn secret_word(name: &str) -> Option<&'static str> {
    const ENDINGS: [&str; 13] = [
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "apikey",
        "accesskey",
        "secretkey",
        "privatekey",
        "authkey",
        "credential",
        "credentials",
        "pwd",
    ];
    let lower = name.to_ascii_lowercase();
    let squeezed = text::squeezed(name);
    if let Some(ending) = ENDINGS.iter().find(|ending| squeezed.ends_with(**ending)) {
        return Some(ending);
    }
    // `pass` alone is also the end of `bypass` and `compass`.
    let whole = lower == "pass"
        || ["_pass", "-pass", ".pass"]
            .iter()
            .any(|ending| lower.ends_with(ending));
    whole.then_some("pass")
}

/// Returns how many backslashes begin at `at`.
fn backslash_run(bytes: &[u8], at: usize) -> usize {
    bytes.iter().skip(at).take_while(|b| **b == b'\\').count()
}

/// Returns the lowest power of two in `number`, and zero for zero.
fn lowest_bit(number: usize) -> usize {
    number & number.wrapping_neg()
}

/// Holds which double-quoted strings are open at a point of a line.
///
/// A string's unit is how many characters write one backslash in it: 1 in
/// `"…"`, 2 in `\"…\"`, then 4 and 8. Each unit is one bit of the number.
#[derive(Clone, Copy, Default)]
struct Strings(usize);

impl Strings {
    /// How many sets of open strings there are: one for each mix of four units.
    const SETS: usize = 16;

    /// Reads a quote after `backslashes`, and says whether it opens a string.
    ///
    /// It closes an open string when the backslashes are those of its quote,
    /// with any number of the string's own backslashes before them (`"C:\\"`).
    /// The strings inside that one close with it.
    fn quote(&mut self, backslashes: usize) -> bool {
        let quote = backslashes + 1;
        let unit = lowest_bit(quote);
        if self.0 & unit != 0 {
            self.0 &= unit - 1;
            return false;
        }
        // A new string is deeper than every open one.
        let opens = quote.is_power_of_two() && quote <= 8 && quote > self.0;
        if opens {
            self.0 |= quote;
        }
        opens
    }

    /// Returns how many of `backslashes` before `n` or `r` write a line end.
    ///
    /// They are a line end when an open string's unit is left over after its
    /// pairs of units. It is `None` when they are backslashes of the text.
    fn line_end(self, backslashes: usize) -> Option<usize> {
        let unit = lowest_bit(backslashes);
        (self.0 & unit != 0).then_some(unit)
    }

    /// Closes the strings deeper than the one of `unit`, which wrote a line end.
    fn end_line(&mut self, unit: usize) {
        self.0 &= 2 * unit - 1;
    }
}

/// Walks the written text forwards, one line at a time.
///
/// A line ends at a newline, and also where an open string writes a line end.
/// Names are read front to back, so the text is walked once.
struct Walk<'a> {
    bytes: &'a [u8],
    at: usize,
    /// The strings open here; a newline closes them all.
    strings: Strings,
    /// Where the line's first character that is not a blank is.
    content: usize,
    /// Whether the line begins at the quote that opens a string.
    opens_string: bool,
}

impl<'a> Walk<'a> {
    fn new(written: &'a str) -> Self {
        let mut walk = Self {
            bytes: written.as_bytes(),
            at: 0,
            strings: Strings::default(),
            content: 0,
            opens_string: false,
        };
        walk.begin_line(false);
        walk
    }

    fn begin_line(&mut self, opens_string: bool) {
        let blanks = self
            .bytes
            .iter()
            .skip(self.at)
            .take_while(|b| matches!(b, b' ' | b'\t'))
            .count();
        self.content = self.at + blanks;
        self.opens_string = opens_string;
    }

    /// Walks on until `to`.
    fn advance(&mut self, to: usize) {
        while self.at < to {
            let Some(&byte) = self.bytes.get(self.at) else {
                return;
            };
            match byte {
                b'\n' | b'\r' => {
                    self.at += 1;
                    self.strings = Strings::default();
                    self.begin_line(false);
                }
                b'"' => self.quote(0),
                b'\\' => self.backslashes(),
                _ => self.at += 1,
            }
        }
    }

    /// Walks over a run of backslashes, and the quote or line end it writes.
    fn backslashes(&mut self) {
        let run = backslash_run(self.bytes, self.at);
        self.at += run;
        match self.bytes.get(self.at) {
            Some(b'"') => self.quote(run),
            Some(b'n' | b'r') => {
                if let Some(unit) = self.strings.line_end(run) {
                    self.at += 1;
                    self.strings.end_line(unit);
                    self.begin_line(false);
                }
            }
            _ => {}
        }
    }

    /// Walks over a quote that follows `backslashes`.
    fn quote(&mut self, backslashes: usize) {
        self.at += 1;
        if self.strings.quote(backslashes) {
            self.begin_line(true);
        }
    }

    /// Whether the name at `at` begins the line, or follows `export` on it.
    ///
    /// Such a line only sets the name, as in an environment file or a shell
    /// script.
    fn begins_line(&self, written: &str, at: usize) -> bool {
        let before = written
            .get(self.content..at)
            .unwrap_or_default()
            .trim_end_matches([' ', '\t']);
        matches!(before, "" | "export" | "declare -x")
    }
}

/// Whether a name is that of a pagination cursor.
///
/// Examples are `next_page_token`, `nextToken` and `continuation_token`. The
/// server gives the cursor back to ask for the next page. It is an opaque text
/// that opens no door.
fn is_cursor(name: &str) -> bool {
    const ENDINGS: [&str; 7] = [
        "nextpagetoken",
        "prevpagetoken",
        "previouspagetoken",
        "nexttoken",
        "continuationtoken",
        "paginationtoken",
        "cursortoken",
    ];
    let squeezed = text::squeezed(name);
    ENDINGS.iter().any(|ending| squeezed.ends_with(ending))
}

/// The most letters of a word that is a label and not a password.
const LABEL_LETTERS: usize = 24;

/// Whether `value` is one word of a language, as in a locale file.
///
/// A locale file writes the text of a label so.
///
/// Such a word is letters only, the first a capital and the rest lower case
/// (`Contraseña`, `Confirmar`). It may end in one `?` or `!` (`Forgot?`). A
/// password of letters in any other case is not one.
fn is_label(value: &str) -> bool {
    let word = value.strip_suffix(['?', '!']).unwrap_or(value);
    let mut chars = word.chars();
    chars.next().is_some_and(char::is_uppercase)
        && chars.all(char::is_lowercase)
        && word.chars().count() <= LABEL_LETTERS
}

/// Whether `word` names a machine's key, whose value is never as short as a
/// word.
///
/// So `token = "abc123"` is a test, not a token.
fn is_machine_word(word: &str) -> bool {
    matches!(word, "token" | "apikey")
}

/// The shortest quoted value read as the value of a machine's key.
const MIN_MACHINE_VALUE: usize = 8;

/// How a value was written, for [`accept`].
struct Written {
    /// Whether the value was in quotes.
    quoted: bool,
    /// Whether the name and the value are joined by `=` with no space.
    tied: bool,
    /// Whether the line is only `NAME=value`, an environment file's.
    env_file: bool,
}

/// Whether the value read after a name that ends in `word` is a secret.
///
/// The `raw` text is the value as it was written.
fn accept(word: &str, raw: &str, written: &Written) -> bool {
    let Written {
        quoted,
        tied,
        env_file,
    } = *written;
    let decoded = Reading::new(raw);
    let whole = decoded.text();
    // What closes a statement or a list is not part of the word before it.
    let value = if quoted {
        whole
    } else {
        whole.trim_end_matches([',', ';', ':', '.', ')', '"', '\'', '`'])
    };
    if value.chars().count() < MIN_VALUE
        || text::is_reference(value)
        || text::is_placeholder(
            value,
            &text::PlaceholderContext {
                word: Some(word),
                quoted,
                address: false,
                env_file,
            },
        )
    {
        return false;
    }
    if quoted {
        let machine_short = is_machine_word(word) && value.chars().count() < MIN_MACHINE_VALUE;
        return !raw.contains([' ', '\t']) && !machine_short;
    }
    if value.contains(['[', ']']) || is_call(whole) || is_chain_of_names(value) {
        return false;
    }
    // Base64 ends in `=` when it is padded: a Kubernetes secret is written so.
    tied || value.ends_with('=') || value.bytes().any(|b| b.is_ascii_digit())
}

/// Whether `value` is a call (`get_token()`, `env::var("X")?;`).
///
/// A call is names, a `(`, and then either nothing more than a `)` that closes
/// it, or no `)` at all. So `F4ke(Pass9)word` has a `)` in the middle and is a
/// word.
fn is_call(value: &str) -> bool {
    value.split_once('(').is_some_and(|(head, tail)| {
        head.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && head
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':'))
            && (!tail.contains(')')
                || tail
                    .trim_end_matches([';', ',', '?', '.', ':'])
                    .ends_with(')'))
    })
}

/// Whether `value` is names joined by dots or colons.
///
/// Examples are `self.token` and `config::TOKEN`. Such a value reads another
/// value, and holds no secret itself.
fn is_chain_of_names(value: &str) -> bool {
    value.contains(['.', ':'])
        && value
            .chars()
            .all(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '.' | ':'))
}
