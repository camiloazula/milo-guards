//! The files `split` and `csplit` write, and what `split --filter` runs.
//!
//! The names of the pieces come from their options. `split --filter` runs its
//! command on each piece.

use crate::launch::Launch;
use crate::unit::Arg;
use crate::{unit, Shell};

/// The option letters of `split` and `csplit` that take a value.
///
/// `SPLIT_LONG`, below, holds the long names of those options. Both lists cover
/// GNU's and BSD's `split`, and `csplit`.
pub(super) const SPLIT_SHORT: &str = "abClntp";

pub(super) const SPLIT_LONG: [&str; 8] = [
    "suffix-length",
    "bytes",
    "line-bytes",
    "lines",
    "number",
    "separator",
    "additional-suffix",
    "filter",
];

/// Every long option of `split`, for the prefixes of their names.
pub(super) const SPLIT_ALL: [&str; 15] = [
    "suffix-length",
    "bytes",
    "line-bytes",
    "lines",
    "number",
    "separator",
    "additional-suffix",
    "filter",
    "elide-empty-files",
    "numeric-suffixes",
    "hex-suffixes",
    "unbuffered",
    "verbose",
    "help",
    "version",
];

pub(super) const CSPLIT_SHORT: &str = "bfn";

pub(super) const CSPLIT_LONG: [&str; 3] = ["suffix-format", "prefix", "digits"];

pub(super) const CSPLIT_ALL: [&str; 10] = [
    "suffix-format",
    "prefix",
    "digits",
    "keep-files",
    "quiet",
    "silent",
    "elide-empty-files",
    "suppress-matched",
    "help",
    "version",
];

/// Returns the operands of `split` or `csplit`, past its options.
///
/// The options are read as `getopt` reads them (`split -db 100 FILE`, `csplit
/// -sf PREFIX FILE`).
pub(super) fn pieces_operands<'a>(key: &str, args: &'a [Arg]) -> Vec<&'a Arg> {
    if key == "csplit" {
        unit::operands_clustered(args, CSPLIT_SHORT, &CSPLIT_LONG, &CSPLIT_ALL)
    } else {
        unit::operands_clustered(args, SPLIT_SHORT, &SPLIT_LONG, &SPLIT_ALL)
    }
}

/// Returns the file `split` or `csplit` reads.
///
/// It is its first operand, or its input for none or `-`.
pub(crate) fn split_input(key: &str, args: &[Arg]) -> Option<Arg> {
    pieces_operands(key, args)
        .first()
        .filter(|file| file.known() != Some("-"))
        .map(|file| (*file).clone())
}

/// The most names of pieces the guard judges for one command.
pub(super) const MOST_PIECES: usize = 32;

/// Returns the values of a `split` or `csplit` option, by its letter and long
/// name.
///
/// The long name may be written as any prefix that no other long option starts
/// with. The value is attached after `=` or is the next word.
pub(super) fn piece_option(key: &str, args: &[Arg], short: &str, long: &str) -> Vec<Arg> {
    let (all, valued) = if key == "csplit" {
        (&CSPLIT_ALL[..], CSPLIT_SHORT)
    } else {
        (&SPLIT_ALL[..], SPLIT_SHORT)
    };
    let mut found = unit::option_values(args, short, &[], valued);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            // `--name=$VALUE`: the value is dynamic.
            found.extend(unit::unknown_joined(arg, |name| {
                name.strip_prefix("--")
                    .is_some_and(|name| unit::long_named(name, all) == Some(long))
            }));
            continue;
        };
        if text == "--" {
            break;
        }
        let Some(name) = text.strip_prefix("--") else {
            continue;
        };
        let (name, value) = name
            .split_once('=')
            .map_or((name, None), |(name, value)| (name, Some(value)));
        if unit::long_named(name, all) == Some(long) {
            match value {
                Some(value) => found.push(Arg::Known(value.to_string())),
                None => found.extend(iter.next().cloned()),
            }
        }
    }
    found
}

/// Returns the names `csplit` gives the suffix of its pieces by `format`.
///
/// `format` is a `printf` format of one integer conversion (`%02d.txt`,
/// `c%.0d`). The answer holds the names for the numbers of the first pieces,
/// and the pattern of every name it makes (`chap*.md`). It is `None` for a
/// format that is not one of those.
pub(super) fn formatted_suffixes(format: &str) -> Option<(Vec<String>, String)> {
    let at = {
        let mut chars = format.char_indices();
        loop {
            let (at, c) = chars.next()?;
            if c == '%' {
                if format[at + 1..].starts_with('%') {
                    chars.next();
                    continue;
                }
                break at;
            }
        }
    };
    let (before, spec) = format.split_at(at);
    let spec = &spec[1..];
    let flags_end = spec
        .find(|c: char| !"-+ #0'".contains(c))
        .unwrap_or(spec.len());
    let (flags, spec) = spec.split_at(flags_end);
    let width_end = spec
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(spec.len());
    let (width, spec) = spec.split_at(width_end);
    let (precision, spec) = match spec.strip_prefix('.') {
        Some(rest) => {
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            (
                Some(rest[..end].parse::<usize>().unwrap_or(0)),
                &rest[end..],
            )
        }
        None => (None, spec),
    };
    let conversion = spec.chars().next()?;
    let after = &spec[conversion.len_utf8()..];
    if !"diuoxX".contains(conversion) || after.replace("%%", "").contains('%') {
        return None;
    }
    let width = width.parse::<usize>().unwrap_or(0).min(64);
    let literal = |text: &str| text.replace("%%", "%");
    let names = (0..MOST_PIECES)
        .map(|number| {
            let digits = formatted_number(number, conversion, flags, precision, width);
            format!("{}{digits}{}", literal(before), literal(after))
        })
        .collect();
    Some((names, format!("{}*{}", literal(before), literal(after))))
}

/// Returns the text a `printf` integer `conversion`, with its `flags`, `precision`
/// and `width`, gives `number`.
fn formatted_number(
    number: usize,
    conversion: char,
    flags: &str,
    precision: Option<usize>,
    width: usize,
) -> String {
    let mut digits = match conversion {
        'o' => format!("{number:o}"),
        'x' => format!("{number:x}"),
        'X' => format!("{number:X}"),
        _ => number.to_string(),
    };
    if let Some(precision) = precision {
        if precision == 0 && number == 0 {
            digits.clear();
        }
        while digits.len() < precision.min(64) {
            digits.insert(0, '0');
        }
    }
    if flags.contains('#') && number != 0 {
        match conversion {
            'x' => digits.insert_str(0, "0x"),
            'X' => digits.insert_str(0, "0X"),
            'o' => digits.insert(0, '0'),
            _ => {}
        }
    }
    if flags.contains('+') && "di".contains(conversion) {
        digits.insert(0, '+');
    }
    while digits.len() < width {
        if flags.contains('-') {
            digits.push(' ');
        } else if flags.contains('0') && precision.is_none() {
            digits.insert(0, '0');
        } else {
            digits.insert(0, ' ');
        }
    }
    digits
}

/// What `split` options have said so far of the names of its pieces.
///
/// The options are `-d`, `-x`, `--numeric-suffixes` and `--hex-suffixes`.
#[derive(Default)]
pub(super) struct Numbering<'a> {
    /// The names are numbers or hex digits.
    numbered: bool,
    /// They are hex digits.
    hex: bool,
    /// Where they start, as the last option that said so wrote it.
    from: Option<&'a str>,
    /// A FROM was not digits the option allowed.
    refused: bool,
}

/// Returns the suffixes `split` or `csplit` gives its pieces, in order.
///
/// - They are letters, or digits for `-d` and for `csplit` (hex for `-x`).
/// - Each has as many characters as `-a` sets (`-n` of `csplit`), or two
///   without it.
/// - `split`'s `--additional-suffix` comes after them.
///
/// It gives the pieces a `-n N` makes, or every suffix when there are few, as
/// far as [`MOST_PIECES`]. Otherwise it gives only the first. It also says
/// whether those are every suffix there can be, how long a suffix is, and what
/// ends each name. It is `None` when the pieces go to the output (`split -n
/// K/N`).
pub(super) fn piece_suffixes(
    key: &str,
    args: &[Arg],
) -> Option<(Vec<String>, bool, usize, String)> {
    let csplit = key == "csplit";
    let (short, long, valued) = if csplit {
        ("n", "digits", CSPLIT_SHORT)
    } else {
        ("a", "suffix-length", SPLIT_SHORT)
    };
    let length = suffix_length(key, args, short, long);
    // GNU `split` reads `-d`, `-x`, `--numeric-suffixes[=FROM]` and
    // `--hex-suffixes[=FROM]` in order. Each tells whether the names are numbers
    // or hex digits. One with a FROM tells where they start, and split checks it
    // against the digits it allows then. One without a FROM leaves the FROM an
    // earlier option gave.
    let numbering = read_numbering(args, valued);
    // A FROM refused when it was given writes no piece.
    if numbering.refused {
        return None;
    }
    let (hex, from) = (numbering.hex, numbering.from);
    let numbered = csplit || numbering.numbered;
    let digits = numbered.then_some(if hex && !csplit {
        Digits::Hex
    } else {
        Digits::Decimal
    });
    let alphabet = alphabet(digits);
    let radix = alphabet.len();
    let room = radix.checked_pow(length).unwrap_or(usize::MAX);
    let width = usize::try_from(length).unwrap_or(2);
    let extra = (!csplit)
        .then(|| piece_option(key, args, "", "additional-suffix").pop())
        .flatten()
        .and_then(|text| text.known().map(str::to_string))
        .unwrap_or_default();
    // FROM is a number the program reads, and refuses past what the names
    // hold: no piece is then written. One given in digits that a later option
    // does not allow (`--hex-suffixes=c -d`) is used as it is written, and
    // the names after it are any the pattern matches.
    let start = match from {
        None => 0,
        Some(text) if !Numbering::digits(text, hex) => {
            return Some((Vec::new(), false, width, extra));
        }
        Some(text) => match usize::from_str_radix(text, u32::try_from(radix).unwrap_or(10)) {
            Ok(start) if start < room => start,
            _ => return None,
        },
    };
    // `-n N` and `-n l/N`, `-n r/N`: N pieces; `-n K/N` and `-n l/K/N` write
    // one of them to the output, and no file.
    let mut count = None;
    if !csplit {
        count = split_count(key, args).ok()?;
    }
    let (wanted, complete) = wanted(count, room.saturating_sub(start), room);
    let suffixes = (0..wanted)
        .map(|at| suffix(&alphabet, width, start.saturating_add(at)) + &extra)
        .collect();
    Some((suffixes, complete, width, extra))
}

/// Returns how many characters a piece's suffix has.
///
/// It is as the option `short` or `long` says, or two without it.
fn suffix_length(key: &str, args: &[Arg], short: &str, long: &str) -> u32 {
    piece_option(key, args, short, long)
        .pop()
        .and_then(|text| text.known()?.parse::<u32>().ok())
        .unwrap_or(2)
        .clamp(1, 8)
}

/// Returns the characters a piece's suffix is made of.
///
/// They are the `digits` the pieces are numbered in, or letters without them.
fn alphabet(digits: Option<Digits>) -> Vec<char> {
    match digits {
        Some(Digits::Decimal) => ('0'..='9').collect(),
        Some(Digits::Hex) => ('0'..='9').chain('a'..='f').collect(),
        None => ('a'..='z').collect(),
    }
}

/// Returns how many suffixes [`piece_suffixes`] gives, with whether they are every
/// suffix there can be.
///
/// There are `count` pieces when `-n` says so, `left` names from the first
/// one on, and `room` names in all.
fn wanted(count: Option<usize>, left: usize, room: usize) -> (usize, bool) {
    let wanted = match count {
        Some(count) => count.min(left),
        None if room <= MOST_PIECES => left,
        None => 1,
    };
    let complete = wanted <= MOST_PIECES && (count.is_some() || room <= MOST_PIECES);
    (wanted.clamp(1, MOST_PIECES), complete)
}

/// Returns the suffix numbered `at`, `width` characters of `alphabet`.
fn suffix(alphabet: &[char], width: usize, at: usize) -> String {
    let radix = alphabet.len();
    let mut at = at;
    let mut name = vec![alphabet[0]; width];
    for place in name.iter_mut().rev() {
        *place = alphabet[at % radix];
        at /= radix;
    }
    name.into_iter().collect()
}

/// Returns how `split`'s options say its pieces are numbered, read in order.
fn read_numbering<'a>(args: &'a [Arg], valued: &str) -> Numbering<'a> {
    let mut numbering = Numbering::default();
    for text in args.iter().filter_map(Arg::known) {
        if text == "--" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            match unit::long_named(name, &SPLIT_ALL) {
                Some("numeric-suffixes") => numbering.set(Digits::Decimal, value),
                Some("hex-suffixes") => numbering.set(Digits::Hex, value),
                _ => {}
            }
        } else if text.len() > 1 && text.starts_with('-') {
            for letter in text[1..].chars().take_while(|c| !valued.contains(*c)) {
                match letter {
                    'd' => numbering.set(Digits::Decimal, None),
                    'x' => numbering.set(Digits::Hex, None),
                    _ => {}
                }
            }
        }
    }
    numbering
}

/// Returns the number of pieces `split -n` asks for, if it names one it reads.
///
/// It is an error when the pieces go to the output (`-n K/N`).
fn split_count(key: &str, args: &[Arg]) -> Result<Option<usize>, ()> {
    let mut count = None;
    if let Some(text) = piece_option(key, args, "n", "number").pop() {
        if let Some(text) = text.known() {
            let number = text
                .strip_prefix("l/")
                .or_else(|| text.strip_prefix("r/"))
                .unwrap_or(text);
            if number.contains('/') {
                return Err(());
            }
            count = number.parse::<usize>().ok();
        }
    }
    Ok(count)
}

/// Returns the most pieces `csplit` makes from its patterns: one more than the
/// patterns.
///
/// A count after one (`{N}`) repeats it N times more. It is `None` when one
/// repeats as often as it can (`{*}`).
pub(super) fn csplit_pieces(args: &[Arg]) -> Option<usize> {
    let mut pieces: usize = 1;
    for pattern in pieces_operands("csplit", args).into_iter().skip(1) {
        let text = pattern.known()?;
        match text
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
        {
            Some("*") => return None,
            Some(count) => pieces = pieces.checked_add(count.parse::<usize>().ok()?)?,
            None => pieces += 1,
        }
    }
    Some(pieces)
}

/// Returns what the pieces of `split` or `csplit` are named, each as a path.
///
/// A name is the prefix and a suffix, in the folder the line is in. The prefix
/// of `split` is its own, or `x`, and that of `csplit` is `-f`'s, or `xx`. A
/// dynamic prefix makes the name dynamic. There are none when no piece is
/// written to a file.
pub(crate) fn pieces_names(key: &str, args: &[Arg]) -> Vec<Arg> {
    let prefix = if key == "csplit" {
        piece_option(key, args, "f", "prefix")
            .pop()
            .unwrap_or_else(|| Arg::Known("xx".to_string()))
    } else {
        pieces_operands(key, args)
            .get(1)
            .map_or_else(|| Arg::Known("x".to_string()), |prefix| (*prefix).clone())
    };
    let Some(prefix) = prefix.known() else {
        return vec![prefix];
    };
    // A format `csplit` is given for the suffix gives the names it makes. One
    // that is not a simple integer makes them dynamic.
    if key == "csplit" {
        if let Some(format) = piece_option(key, args, "b", "suffix-format").pop() {
            let unknown = Arg::Unknown(format!("{prefix}${{SPLIT_PIECE_SUFFIX}}"));
            return match format.known().and_then(formatted_suffixes) {
                Some((suffixes, pattern)) => {
                    let mut names: Vec<Arg> = suffixes
                        .into_iter()
                        .map(|suffix| Arg::Known(format!("{prefix}{suffix}")))
                        .collect();
                    // Past the names judged, more pieces are named as the
                    // format makes them: any name its pattern matches.
                    if csplit_pieces(args).is_none_or(|pieces| pieces > MOST_PIECES) {
                        names.push(Arg::Known(format!("{prefix}{pattern}")));
                    }
                    names
                }
                None => vec![unknown],
            };
        }
    }
    let Some((suffixes, complete, width, extra)) = piece_suffixes(key, args) else {
        return Vec::new();
    };
    let mut names: Vec<Arg> = suffixes
        .into_iter()
        .map(|suffix| Arg::Known(format!("{prefix}{suffix}")))
        .collect();
    // Past the names judged, any file the pattern of a piece's name matches
    // may be one.
    if !complete {
        names.push(Arg::Known(format!("{prefix}{}{extra}", "?".repeat(width))));
    }
    names
}

/// Reads `split --filter=CMD`, which runs `CMD` through the shell for each
/// piece.
///
/// `--filter CMD` is the same, and each piece is a piece of its input.
///
/// The piece is on the command's input, and `$FILE` is the piece's name (see
/// [`pieces_names`]). The command is read once for each name. Without a
/// command, it is `split` alone.
pub(super) fn split_filter(args: &[Arg]) -> Launch {
    let mut names = pieces_names("split", args);
    if names.is_empty() {
        names.push(Arg::Unknown(String::new()));
    }
    let given = filter_commands(args);
    let mut commands = Vec::new();
    for command in given {
        match command.known() {
            Some(text) if text.contains("$FILE") || text.contains("${FILE}") => {
                for name in &names {
                    // A dynamic name is a variable the command is given that
                    // nothing sets.
                    let name = name
                        .known()
                        .filter(|text| {
                            text.chars()
                                .all(|c| c.is_ascii_alphanumeric() || "_./~-+@%,:=?".contains(c))
                        })
                        .map_or_else(|| "${SPLIT_PIECE_NAME}".to_string(), str::to_string);
                    commands.push(Arg::Known(
                        text.replace("${FILE}", &name).replace("$FILE", &name),
                    ));
                }
            }
            _ => commands.push(command),
        }
    }
    if commands.is_empty() {
        Launch::Itself
    } else {
        Launch::Commands {
            shell: Shell::Posix,
            commands,
            moves: false,
        }
    }
}

/// Returns the commands `split` is given with `--filter`, in order.
fn filter_commands(args: &[Arg]) -> Vec<Arg> {
    let mut given = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        // A long option by any unambiguous prefix of its name. A dynamic one
        // may be the option, and its value a command.
        let text = arg.known().unwrap_or_else(|| arg.text());
        if text == "--" && arg.known().is_some() {
            break;
        }
        let Some(long) = text.strip_prefix("--") else {
            continue;
        };
        let (name, value) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        if unit::long_named(name, &SPLIT_ALL) != Some("filter") {
            continue;
        }
        match (value, arg.known()) {
            (Some(value), Some(_)) => given.push(Arg::Known(value.to_string())),
            (Some(value), None) => given.push(Arg::Unknown(value.to_string())),
            (None, _) => given.extend(iter.next().cloned()),
        }
    }
    given
}

/// The digits an option says the names of the pieces are written in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Digits {
    /// Marks `-d` and `--numeric-suffixes`, which use the digits 0 to 9.
    Decimal,
    /// Marks `-x` and `--hex-suffixes`, which use the digits 0 to 9 and `a` to
    /// `f`.
    Hex,
}

impl<'a> Numbering<'a> {
    /// Records an option that numbers the pieces in `digits`, from `value` if given.
    fn set(&mut self, digits: Digits, value: Option<&'a str>) {
        let hex = digits == Digits::Hex;
        self.numbered = true;
        self.hex = hex;
        if let Some(text) = value {
            self.refused |= !Self::digits(text, hex);
            self.from = Some(text);
        }
    }

    /// Whether `text` is a number in digits, or in lower case hex digits.
    fn digits(text: &str, hex: bool) -> bool {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_digit() || (hex && matches!(c, 'a'..='f')))
    }
}
