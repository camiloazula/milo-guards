//! ANSI-C strings (`$'…'`): the text bash and zsh read in one.
//!
//! The text is read for brace expansion and for the code or script a word hands
//! its program.

use crate::arg::Arg;

/// Returns the text of `source`, one ANSI-C string written whole, as the shell reads
/// it.
///
/// An example is `$'a\nb'`. It is `None` for anything else, or a string that
/// does not close.
pub(crate) fn ansi_text(source: &str) -> Option<String> {
    let mut iter = source.strip_prefix("$'")?.chars().peekable();
    let decoded = ansi_c(&mut iter)?;
    iter.next().is_none().then(|| decoded.into_iter().collect())
}

/// Returns the code or script text that one ANSI-C word hands its program.
///
/// An example is `$'print(1)\\nx'`. The reader keeps such a word as dynamic,
/// since a `~` it makes is no home directory. Code and a script have no such
/// reading, so they are read as the text the word is. It is `None` for any
/// other argument, and for a word only partly ANSI-C (`$'a'"$b"`). Only bash
/// and zsh read `$'…'` so (`Split::reads_ansi_c_words`).
pub(crate) fn ansi_word(arg: &Arg) -> Option<String> {
    match arg {
        Arg::Unknown(written) => ansi_text(written),
        _ => None,
    }
}

/// Returns the characters of an ANSI-C string (`$'…'`), up to its closing quote.
///
/// The reading starts after its opening quote has been read.
///
/// It reads `\n`, `\t`, `\xHH`, `\nnn`, `\uHHHH`, `\e` and the rest as bash
/// reads them. It is `None` when the string does not close.
pub(super) fn ansi_c(iter: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<Vec<char>> {
    let mut out = Vec::new();
    let mut ended = false;
    loop {
        let c = iter.next()?;
        if c == '\'' {
            return Some(out);
        }
        if ended {
            continue;
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        let e = iter.next()?;
        let decoded = match escape(iter, e) {
            AnsiEscape::Decoded(decoded) => decoded,
            AnsiEscape::AsWritten(after) => {
                out.extend(['\\', after]);
                continue;
            }
        };
        match decoded {
            // A NUL ends the string, as bash reads it.
            Some('\0') => ended = true,
            Some(c) => out.push(c),
            None => return None,
        }
    }
}

/// What a backslash and the character after it stand for in an ANSI-C string.
enum AnsiEscape {
    /// The character it decodes to, `None` when it decodes to none.
    Decoded(Option<char>),
    /// The backslash and this character, as written.
    AsWritten(char),
}

/// Reads the escape whose backslash and `e` have been read, taking its digits
/// from `iter`.
fn escape(iter: &mut std::iter::Peekable<std::str::Chars<'_>>, e: char) -> AnsiEscape {
    let decoded = match e {
        'a' => Some('\x07'),
        'b' => Some('\x08'),
        'e' | 'E' => Some('\x1b'),
        'f' => Some('\x0c'),
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        'v' => Some('\x0b'),
        '\\' | '\'' | '"' | '?' => Some(e),
        '0'..='7' => {
            let (value, _) = number(iter, 8, 3, Some(e));
            char::from_u32(value & 0xff)
        }
        'x' | 'u' | 'U' => {
            let most = match e {
                'x' => 2,
                'u' => 4,
                _ => 8,
            };
            let (value, count) = number(iter, 16, most, None);
            if count == 0 {
                return AnsiEscape::AsWritten(e);
            }
            char::from_u32(value)
        }
        'c' => iter
            .next()
            .and_then(|x| char::from_u32(u32::from(x) & 0x1f)),
        other => return AnsiEscape::AsWritten(other),
    };
    AnsiEscape::Decoded(decoded)
}

/// Returns the number in `radix` that the digits next in `iter` write.
///
/// At most `most` digits are read, counting a `first` already read. It also
/// gives how many there were.
fn number(
    iter: &mut std::iter::Peekable<std::str::Chars<'_>>,
    radix: u32,
    most: usize,
    first: Option<char>,
) -> (u32, usize) {
    let mut value = first.and_then(|d| d.to_digit(radix)).unwrap_or(0);
    let mut count = usize::from(first.is_some());
    while count < most {
        match iter.peek().and_then(|d| d.to_digit(radix)) {
            Some(digit) => {
                value = value.saturating_mul(radix).saturating_add(digit);
                iter.next();
                count += 1;
            }
            None => break,
        }
    }
    (value, count)
}
