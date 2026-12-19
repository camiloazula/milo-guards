//! What a piped `echo`, `printf` or `Write-Output` prints to the client after it.
//!
//! It is read as each shell reads its escapes.

use super::options::{attached, runs, statement_text, Holes};
use crate::unit::{Arg, Unit};
use crate::Shell;

/// How many readings of what a program prints are kept.
///
/// One is as written. The others are as each shell that decodes differently
/// prints it.
pub(super) const READINGS: usize = 4;

/// What a piped `echo`, `printf` or `Write-Output` prints.
///
/// The first text is its words as they are written. The others are as each
/// shell prints it (see [`SHELLS`]).
pub(super) struct ProducerOutput {
    pub(super) texts: [Arg; READINGS],
    /// Whether it ends the text with a newline.
    pub(super) newline: bool,
    /// Whether it prints more than the stage may: the text is not read.
    pub(super) over: bool,
    /// Whether a word of it runs a command substitution.
    ///
    /// A substitution prints what the line does not show.
    pub(super) runs: bool,
}

/// What a shell decodes where shells differ.
///
/// A line is read as every one of them prints it: it is not known which shell
/// runs the line.
#[derive(Clone, Copy)]
pub(super) struct Quirks {
    /// Says whether `\xHH` is decoded, which dash leaves as written.
    hex: bool,
    /// Whether it leaves `\NNN` with no 0 in front as written.
    ///
    /// This is in `echo -e` and `%b`. Bash's `echo` and zsh's leave it as written.
    bare: bool,
    /// Whether it leaves `\"`, `\'` and `\?` in a `printf` format as written.
    ///
    /// Bash decodes them, while zsh and dash leave them as written.
    quotes: bool,
}

/// The shells whose printing differs: bash, zsh and dash.
///
/// Bash differs in `printf` and `%b`. Zsh differs in `printf`, `%b`, `echo`,
/// and bash's `echo -e`. Dash differs in `printf`, `%b` and `echo`.
const SHELLS: [Quirks; 3] = [
    Quirks {
        hex: true,
        bare: true,
        quotes: true,
    },
    Quirks {
        hex: true,
        bare: false,
        quotes: false,
    },
    Quirks {
        hex: false,
        bare: true,
        quotes: false,
    },
];

pub(super) const NOTHING_KNOWN: Arg = Arg::Unknown(String::new());

/// The most programs of one stage taken as the text fed to the next client.
///
/// A larger group is `unknown`.
pub(super) const MAX_PRODUCERS: usize = 256;

/// The most text a stage is read to print, written and printed together.
///
/// More is `unknown`.
pub(super) const TEXT_LIMIT: usize = 1 << 18;

/// What an escape is, as a program reads it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EscapeReads {
    /// A `printf` format.
    ///
    /// In it `\NNN` is one to three octal digits, with a 0 in front counting as
    /// one. An escape it does not know is not read.
    Format,
    /// Marks `echo -e` and the `%b` of `printf`.
    ///
    /// In them `\0NNN` is a 0 and up to three octal digits, and `\c` ends the
    /// output. What is not an escape stays as written.
    Echo,
}

/// What the escape at the front of the text is.
enum Escape {
    /// Decoded, and put on the output.
    Decoded,
    /// Marks `\c`, after which the output ends.
    Ends,
    /// Not decoded here: the backslash stays as written.
    Literal,
    /// Not read the same way by every shell: the text is not known.
    Unknown,
}

/// Decodes the one escape at the front of `chars` onto `out`.
///
/// The backslash is already read, and what the escape stands for is put on
/// `out`. The text is left where it was unless the escape was decoded.
fn escape(
    chars: &mut std::str::Chars<'_>,
    out: &mut String,
    reads: EscapeReads,
    shell: Quirks,
) -> Escape {
    let not_read = match reads {
        EscapeReads::Format => Escape::Unknown,
        EscapeReads::Echo => Escape::Literal,
    };
    let mut ahead = chars.clone();
    let Some(c) = ahead.next() else {
        return not_read;
    };
    let value = match c {
        '\\' => u32::from(c),
        '"' | '\'' | '?' if reads == EscapeReads::Format => {
            if shell.quotes {
                u32::from(c)
            } else {
                return Escape::Literal;
            }
        }
        'n' => 10,
        't' => 9,
        'r' => 13,
        'a' => 7,
        'b' => 8,
        'f' => 12,
        'v' => 11,
        'c' if reads == EscapeReads::Echo => {
            *chars = ahead;
            return Escape::Ends;
        }
        'x' if shell.hex => match digits(&mut ahead, 16, 2, 0) {
            (_, 0) => return not_read,
            (value, _) => value,
        },
        'x' => return Escape::Literal,
        '0'..='7' => {
            let Some(first) = c.to_digit(8) else {
                return not_read;
            };
            match reads {
                EscapeReads::Format => digits(&mut ahead, 8, 2, first).0,
                EscapeReads::Echo if c == '0' => digits(&mut ahead, 8, 3, first).0,
                EscapeReads::Echo if shell.bare => digits(&mut ahead, 8, 2, first).0,
                EscapeReads::Echo => return Escape::Literal,
            }
        }
        _ => return not_read,
    };
    // Only ASCII: a byte of a longer character is not text here.
    let Some(decoded) = char::from_u32(value).filter(|c| c.is_ascii() && *c != '\0') else {
        return not_read;
    };
    out.push(decoded);
    *chars = ahead;
    Escape::Decoded
}

/// Reads up to `most` digits in `radix` from the front of `ahead`.
///
/// They follow `value`, the digits already read. This gives the value and how
/// many digits it read.
fn digits(
    ahead: &mut std::str::Chars<'_>,
    radix: u32,
    most: usize,
    mut value: u32,
) -> (u32, usize) {
    let mut count = 0;
    while count < most {
        let Some(digit) = ahead.clone().next().and_then(|d| d.to_digit(radix)) else {
            break;
        };
        value = value * radix + digit;
        ahead.next();
        count += 1;
    }
    (value, count)
}

/// What `echo -e` prints, and whether a `\c` ended it.
struct Echoed {
    /// The text printed.
    text: String,
    /// Whether a `\c` ended the output, so nothing after it is printed.
    ended: bool,
}

/// Returns what `echo -e` prints for `text` in `shell`.
///
/// Its escapes are decoded, and what is not an escape is left as written.
fn echoed(text: &str, shell: Quirks) -> Echoed {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match escape(&mut chars, &mut out, EscapeReads::Echo, shell) {
                Escape::Ends => {
                    return Echoed {
                        text: out,
                        ended: true,
                    }
                }
                Escape::Decoded => {}
                Escape::Literal | Escape::Unknown => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    Echoed {
        text: out,
        ended: false,
    }
}

/// The longest text `printf` is read to print.
///
/// A line is no longer than that. More is a format blown up on purpose, and
/// is not read.
const PRINTED_LIMIT: usize = 1 << 16;

/// What `printf` prints, as far as it is read.
pub(super) enum Printed {
    Text(String),
    /// Another directive or escape than the ones that are read, or more than
    /// [`PRINTED_LIMIT`].
    Unknown,
    /// More than what is left of the stage's [`TEXT_LIMIT`].
    Over,
}

/// Returns what `printf FORMAT ARGUMENT…` prints in `shell`, as `printf` reads it.
///
/// It reads the format's escapes, and fills `%s`, `%b`, `%d` and `%%` from the
/// arguments. The format is used again while arguments are left. It stops as
/// soon as it prints more than `left`, the text the stage may still print.
fn printed(format: &str, args: &[&str], shell: Quirks, left: usize) -> Printed {
    let mut out = String::new();
    let mut used = 0;
    loop {
        let before = used;
        let mut chars = format.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match escape(&mut chars, &mut out, EscapeReads::Format, shell) {
                    Escape::Decoded => {}
                    Escape::Literal => out.push('\\'),
                    Escape::Ends | Escape::Unknown => return Printed::Unknown,
                },
                '%' => {
                    let arg = args.get(used).copied();
                    let Some(directive) = chars.next() else {
                        return Printed::Unknown;
                    };
                    match directive {
                        '%' => out.push('%'),
                        's' => {
                            used += 1;
                            out.push_str(arg.unwrap_or_default());
                        }
                        'b' => {
                            used += 1;
                            let echo = echoed(arg.unwrap_or_default(), shell);
                            out.push_str(&echo.text);
                            if echo.ended {
                                return fit(out, left);
                            }
                        }
                        'd' | 'i' => {
                            used += 1;
                            let number = arg.unwrap_or("0");
                            let digits = number.strip_prefix(['-', '+']).unwrap_or(number);
                            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                                return Printed::Unknown;
                            }
                            out.push_str(number);
                        }
                        _ => return Printed::Unknown,
                    }
                }
                c => out.push(c),
            }
        }
        if used >= args.len() || used == before || out.len() > PRINTED_LIMIT.min(left) {
            break;
        }
    }
    fit(out, left)
}

/// Returns `out` as what `printf` printed, when it is within the limits.
fn fit(out: String, left: usize) -> Printed {
    if out.len() > PRINTED_LIMIT {
        Printed::Unknown
    } else if out.len() > left {
        Printed::Over
    } else {
        Printed::Text(out)
    }
}

/// The text of several words joined, and whether any has expansions.
struct JoinedWords {
    /// The words' texts, joined.
    text: String,
    /// Whether a word has expansions in it.
    has_expansions: bool,
}

/// Returns the text of `args` joined by `separator`, and whether it has expansions.
///
/// It is `None` when a word is dynamic.
fn joined(args: &[&Arg], separator: char) -> Option<JoinedWords> {
    let mut text = String::new();
    let mut has_expansions = false;
    for (index, arg) in args.iter().enumerate() {
        let word = statement_text(arg)?;
        has_expansions |= word.has_expansions;
        if index > 0 {
            text.push(separator);
        }
        text.push_str(word.text);
    }
    Some(JoinedWords {
        text,
        has_expansions,
    })
}

/// Returns whether `text` is an option of `echo`: `-n`, `-e`, `-E`, alone or bundled.
fn echo_option(text: &str) -> bool {
    text.strip_prefix('-')
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| matches!(c, 'n' | 'e' | 'E')))
}

/// Returns what a piped `echo` prints.
///
/// A POSIX `echo` may decode escapes (`sh`, `zsh`, `echo -e`), so the text is
/// read as written and as each shell decodes it.
pub(super) fn echo_output(unit: &Unit) -> ProducerOutput {
    let mut newline = true;
    let mut rest = unit.args.as_slice();
    while let Some((first, tail)) = rest.split_first() {
        match first.known() {
            Some(text) if echo_option(text) => {
                newline &= !text.contains('n');
                rest = tail;
            }
            _ => break,
        }
    }
    let words: Vec<&Arg> = rest.iter().collect();
    let Some(JoinedWords {
        text,
        has_expansions,
    }) = joined(&words, ' ')
    else {
        return ProducerOutput {
            texts: [NOTHING_KNOWN; READINGS],
            newline,
            over: false,
            runs: false,
        };
    };
    let runs_any = rest.iter().any(runs);
    let holes = Holes {
        present: has_expansions,
        runs: runs_any,
    };
    let written = attached(&text, holes);
    let decoded = |shell: Option<&Quirks>| match shell {
        Some(shell) if unit.shell == Shell::Posix => attached(&echoed(&text, *shell).text, holes),
        _ => written.clone(),
    };
    ProducerOutput {
        texts: [
            written.clone(),
            decoded(SHELLS.first()),
            decoded(SHELLS.get(1)),
            decoded(SHELLS.get(2)),
        ],
        newline,
        over: false,
        runs: unit.args.iter().any(runs),
    }
}

/// Returns what a piped `printf` prints.
///
/// It is its format filled from its arguments, as far as `left` of the
/// stage's text allows.
pub(super) fn printf_output(unit: &Unit, left: usize) -> ProducerOutput {
    let mut rest = unit.args.iter();
    let format = printf_format(&mut rest);
    let rest: Vec<&Arg> = rest.collect();
    let mut over = false;
    let filled = format.and_then(|format| {
        let format = statement_text(format)?;
        let mut args = Vec::new();
        let mut holey = format.has_expansions;
        let format = format.text;
        for arg in &rest {
            let word = statement_text(arg)?;
            holey |= word.has_expansions;
            args.push(word.text);
        }
        // Every shell's reading of it, or none when one cannot be read.
        let mut texts = Vec::new();
        for shell in &SHELLS {
            match printed(format, &args, *shell, left) {
                Printed::Text(text) => texts.push(attached(
                    &text,
                    Holes {
                        present: holey,
                        runs: false,
                    },
                )),
                Printed::Unknown => return None,
                Printed::Over => {
                    over = true;
                    return None;
                }
            }
        }
        Some(texts)
    });
    let texts = match (filled, format) {
        (None, Some(_)) => vec![NOTHING_KNOWN; SHELLS.len()],
        (None, None) => vec![attached("", Holes::default()); SHELLS.len()],
        (Some(filled), _) => filled,
    };
    let text = |at: usize| texts.get(at).cloned().unwrap_or(NOTHING_KNOWN);
    ProducerOutput {
        texts: [text(0), text(0), text(1), text(2)],
        newline: false,
        over,
        runs: unit.args.iter().any(runs),
    }
}

/// Returns the format of a `printf` given the arguments `rest`.
///
/// `rest` is left at the first argument after the format. `-v NAME` and any
/// other option come before it.
fn printf_format<'a>(rest: &mut std::slice::Iter<'a, Arg>) -> Option<&'a Arg> {
    while let Some(arg) = rest.next() {
        match arg.known() {
            Some("--") => return rest.next(),
            Some("-v") => {
                rest.next();
            }
            Some(text) if text.starts_with('-') && text.len() > 1 => {}
            _ => return Some(arg),
        }
    }
    None
}

/// Returns what a piped `Write-Output` prints: its words, as written.
///
/// PowerShell sends each argument to a program as a line of its own, and
/// `cmd`'s `echo` prints them with a space between.
pub(super) fn write_output_text(unit: &Unit) -> ProducerOutput {
    let words: Vec<&Arg> = unit.args.iter().collect();
    let separator = if unit.shell == Shell::PowerShell {
        '\n'
    } else {
        ' '
    };
    let printed = joined(&words, separator).map_or(NOTHING_KNOWN, |joined| {
        attached(
            &joined.text,
            Holes {
                present: joined.has_expansions,
                runs: false,
            },
        )
    });
    ProducerOutput {
        texts: [printed.clone(), printed.clone(), printed.clone(), printed],
        newline: true,
        over: false,
        runs: unit.args.iter().any(runs),
    }
}

/// One program's text, as [`together`] joins it to the next.
pub(super) struct OutputPiece<'a> {
    /// The text the program printed.
    pub(super) text: &'a Arg,
    /// Whether the program ended it with a newline.
    pub(super) newline: bool,
}

/// Returns what several programs printed one after the other, as one statement text.
///
/// For example, `echo -n DR; echo -n OP TABLE t` prints `DROP TABLE t`.
pub(super) fn together<'a>(printed: impl Iterator<Item = OutputPiece<'a>>) -> Arg {
    let mut text = String::new();
    let mut holes = false;
    for OutputPiece { text: arg, newline } in printed {
        let Some(word) = statement_text(arg) else {
            return NOTHING_KNOWN;
        };
        holes |= word.has_expansions;
        text.push_str(word.text);
        if newline {
            text.push('\n');
        }
    }
    attached(
        &text,
        Holes {
            present: holes,
            runs: false,
        },
    )
}

/// Returns `texts` without any that is the same as an earlier one.
pub(super) fn unique<'a>(texts: impl Iterator<Item = &'a Arg>) -> Vec<&'a Arg> {
    let mut found: Vec<&Arg> = Vec::new();
    for text in texts {
        if !found.contains(&text) {
            found.push(text);
        }
    }
    found
}
