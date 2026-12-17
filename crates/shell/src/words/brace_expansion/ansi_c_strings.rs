//! ANSI-C strings (`$'…'`): the text bash and zsh read in one, for brace
//! expansion and for the code or script a word hands its program.

use crate::unit::Arg;

/// The text of `source`, one ANSI-C string written whole (`$'a\nb'`), as the
/// shell reads it; `None` for anything else, or a string that does not close.
pub(crate) fn ansi_text(source: &str) -> Option<String> {
    let mut iter = source.strip_prefix("$'")?.chars().peekable();
    let decoded = ansi_c(&mut iter)?;
    iter.next().is_none().then(|| decoded.into_iter().collect())
}

/// The code or script text an argument written as one ANSI-C word hands its program.
///
/// An example is `$'print(1)\\nx'`. The reader keeps such a word as only
/// known when it runs, since a `~` it makes is no home directory. Code and a
/// script have no such reading, so they are read as the text the word is.
/// It is `None` for any other argument, and for a word only partly ANSI-C
/// (`$'a'"$b"`). Only bash and zsh read `$'…'` so
/// (`ReadingShell::ansi_c_words`).
pub(crate) fn ansi_word(arg: &Arg) -> Option<String> {
    match arg {
        Arg::Unknown(written) => ansi_text(written),
        _ => None,
    }
}

/// The characters of an ANSI-C string (`$'…'`) whose opening quote has been
/// read, up to the closing one.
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
        let number = |iter: &mut std::iter::Peekable<std::str::Chars<'_>>,
                      radix: u32,
                      most: usize,
                      first: Option<char>| {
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
        };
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
            'x' => {
                let (value, count) = number(iter, 16, 2, None);
                if count == 0 {
                    out.extend(['\\', 'x']);
                    continue;
                }
                char::from_u32(value)
            }
            'u' | 'U' => {
                let (value, count) = number(iter, 16, if e == 'u' { 4 } else { 8 }, None);
                if count == 0 {
                    out.extend(['\\', e]);
                    continue;
                }
                char::from_u32(value)
            }
            'c' => iter
                .next()
                .and_then(|x| char::from_u32(u32::from(x) & 0x1f)),
            other => {
                out.extend(['\\', other]);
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
