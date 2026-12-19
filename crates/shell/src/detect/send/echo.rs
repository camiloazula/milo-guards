//! What `echo` and `printf` print.
//!
//! What they print is taken as a secret on its way to a file or a program.

use crate::unit::{Arg, Unit};

/// Returns what `echo` or `printf` prints, when its words are known.
///
/// For `echo` it is the words without its options (`-n`, `-e`). For
/// `printf` it is the format applied to its arguments
/// (`printf 'put %s\n' .env`). Escapes such as `\n` are read.
pub(super) fn printed(unit: &Unit) -> Option<String> {
    let words: Vec<&str> = unit.args.iter().map(Arg::known).collect::<Option<_>>()?;
    let text = match unit.key()?.as_str() {
        "echo" => {
            let start = words
                .iter()
                .position(|word| {
                    !(word.len() > 1
                        && word.starts_with('-')
                        && word[1..]
                            .chars()
                            .all(|letter| matches!(letter, 'n' | 'e' | 'E')))
                })
                .unwrap_or(words.len());
            words.get(start..).unwrap_or_default().join(" ")
        }
        "printf" => {
            let words = match words.first() {
                Some(&"--") => words.get(1..).unwrap_or_default(),
                _ => words.as_slice(),
            };
            let (format, values) = words.split_first()?;
            printf(format, values)
        }
        _ => return None,
    };
    Some(unescape_c(&text))
}

/// Returns what `printf` prints for a known format and values.
///
/// Each conversion takes the next value, and `%%` is a `%`. The format is
/// used again while values are left. A value is printed as written, whatever
/// the conversion.
fn printf(format: &str, values: &[&str]) -> String {
    let mut out = String::new();
    let mut values = values.iter();
    loop {
        let mut took = false;
        let mut chars = format.chars().peekable();
        while let Some(letter) = chars.next() {
            if letter != '%' {
                out.push(letter);
                continue;
            }
            if chars.peek() == Some(&'%') {
                chars.next();
                out.push('%');
                continue;
            }
            // Flags, width and precision, then the conversion letter.
            while chars.peek().is_some_and(|next| !next.is_ascii_alphabetic()) {
                chars.next();
            }
            chars.next();
            took = true;
            if let Some(value) = values.next() {
                out.push_str(value);
            }
        }
        if !took || values.len() == 0 {
            break;
        }
    }
    out
}

/// Returns the escapes `echo -e`, `printf` and an ANSI-C string read.
///
/// They are `\n`, `\t`, `\\`, `\'` and `\"`. Any other is kept as written.
fn unescape_c(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(letter) = chars.next() {
        if letter != '\\' {
            out.push(letter);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other @ ('\\' | '\'' | '"')) => out.push(other),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Returns the text of an ANSI-C string written as a whole word, its escapes read.
///
/// An example is `$'cd x\nput .env'`.
pub(super) fn ansi_c(text: &str) -> Option<String> {
    let inner = text.strip_prefix("$'")?.strip_suffix('\'')?;
    Some(unescape_c(inner))
}
