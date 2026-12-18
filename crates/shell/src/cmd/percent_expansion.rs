//! How cmd reads a command line before it splits it.
//!
//! The first phase puts the value of each `%name%` in. Only then does cmd read
//! the quotes, the carets and the operators of what is left. A variable with a
//! dynamic value may hold any of them. Where a pair of `%` starts depends on
//! which names are defined.

/// What cmd's first phase leaves of a text, as far as the text says.
pub(super) struct Phase {
    /// The first of the searched characters outside every `%…%`.
    ///
    /// It is found wherever the quotes and carets are.
    pub(super) first: Option<usize>,
    /// The first of them outside double quotes and not escaped with a `^`.
    pub(super) unquoted: Option<usize>,
    /// Where each `"` that a `^` escapes is.
    ///
    /// Cmd takes such a quote for a character and opens no quoted text with it.
    pub(super) escaped: Vec<usize>,
    /// Where each `\r` and `\n` that a `^` joins to the next line is.
    ///
    /// Cmd reads the joined lines as one.
    pub(super) joined: Vec<usize>,
    /// Whether a `^` joins a line to the next with a line break right after.
    ///
    /// The caret escapes that break. How cmd reads the word it is in is then
    /// not known.
    pub(super) escaped_break: bool,
    /// Whether the text may be read another way.
    ///
    /// It may when it has either of these:
    /// - a `%…%` whose value may hold a quote, a caret or an operator, or
    ///   whose being defined changes where the next pair starts;
    /// - a `^` before a value that may be nothing.
    pub(super) uncertain: bool,
    /// Whether the text reads another way where command extensions are off.
    ///
    /// No line shows that; the registry sets them. It reads another way with
    /// a `^` before a part of a variable cmd defines itself that is nothing,
    /// then a quote, a caret, an operator or a line break. The text is then
    /// also read with those variables not defined (`read` with
    /// [`CmdVariables::Undefined`]).
    pub(super) extensions: bool,
}

/// Whether the variables cmd defines itself (see [`DYNAMIC`]) are defined.
///
/// They are with command extensions on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CmdVariables {
    /// Defined, as with command extensions on.
    Defined,
    /// Not defined, as with command extensions off.
    Undefined,
}

/// What stands where a `%…%` was, or a character that was not in one.
#[derive(Clone, Copy)]
enum PercentItem {
    /// A character of the text.
    ///
    /// A part that is nothing leaves no item, so a `^` before it escapes the
    /// character after it.
    Char {
        /// The character.
        c: char,
        /// Its byte in the text.
        byte: usize,
        /// Whether a part that is nothing was right before it.
        after_empty: bool,
    },
    /// The value of a variable, one character of no consequence.
    Value,
    /// A value that may be nothing (`%X:~0,2%`).
    Maybe,
}

/// How cmd reads the text between two `%`, as the name of a variable.
enum PercentName {
    /// Marks `%%`, since no variable has no name.
    Empty,
    /// A word with white space in it, which names no variable.
    ///
    /// Cmd leaves the text as it is.
    Not,
    /// Marks `%NAME%`, a value of one or more characters of no consequence.
    Plain,
    /// A name with a quote, a caret or an operator in it.
    ///
    /// A variable may have such a name. Cmd then puts its value in.
    Odd,
    /// A part of a value, as in `%NAME:~1,2%` or `%NAME:a=b%`.
    ///
    /// The part may be nothing. It is nothing when it is `:~N,0` of a variable
    /// cmd defines itself.
    Part { nothing: bool },
    /// A value that holds a quote or an operator.
    ///
    /// One is `%CMDCMDLINE%`, which is the line cmd was started with. Another
    /// is a replacement that brings one in (`%NAME:a=" & rd x %`).
    Brings,
}

/// The characters that change how cmd splits a line after its first phase.
const SPECIAL: [char; 6] = ['"', '^', '&', '|', '<', '>'];

/// The variables cmd defines itself, whose value is made when it is read.
///
/// So their `:~N,0` is nothing. With command extensions off (`cmd /e:off`)
/// they are not defined. An ordinary variable may not be either: a name no
/// variable has stays in a command line as it is.
const DYNAMIC: [&str; 7] = [
    "cd",
    "date",
    "time",
    "random",
    "errorlevel",
    "cmdextversion",
    "highestnumanodenumber",
];

/// Whether `line`, as written, may start a cmd that has command extensions
/// off.
///
/// It may when it holds `/e:` followed by anything but `on`, or `/y`, the
/// switch of a launch, which the line may hold for another program too. The
/// line is any shell's.
pub(crate) fn extensions_off(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.iter().enumerate().any(|(at, &b)| {
        b == b'/'
            && match bytes.get(at + 1).map(u8::to_ascii_lowercase) {
                Some(b'e') => {
                    bytes.get(at + 2) == Some(&b':')
                        && !bytes
                            .get(at + 3..at + 5)
                            .is_some_and(|on| on.eq_ignore_ascii_case(b"on"))
                }
                Some(b'y') => !bytes.get(at + 2).is_some_and(u8::is_ascii_alphanumeric),
                _ => false,
            }
    })
}

/// Returns how `inner`, the text between a `%` and the next, reads.
///
/// The flag `dynamic` is whether the variables cmd defines itself are defined
/// (extensions on).
fn name(inner: &str, dynamic: bool) -> PercentName {
    if inner.is_empty() {
        return PercentName::Empty;
    }
    let (word, part) = match inner.split_once(':') {
        Some((word, part)) => (word, Some(part)),
        None => (inner, None),
    };
    if word.is_empty() || word.contains(char::is_whitespace) {
        return PercentName::Not;
    }
    if word.eq_ignore_ascii_case("cmdcmdline") {
        return PercentName::Brings;
    }
    match part {
        None if word.contains(SPECIAL) => PercentName::Odd,
        None => PercentName::Plain,
        Some(part) if word.contains(SPECIAL) || part.contains(SPECIAL) => PercentName::Brings,
        Some(part) => PercentName::Part {
            nothing: dynamic
                && zero_length(part)
                && DYNAMIC.iter().any(|name| name.eq_ignore_ascii_case(word)),
        },
    }
}

/// Whether `part`, what follows the `:` of a variable, is `~N,0`.
///
/// The `~N,0` is a number from where it starts, and a length of nothing. Only a
/// number cmd is sure to read as one counts. It is `0`, or digits with no sign
/// and no zero before them, after an optional `-`. The forms `+0`, `08` and
/// `-0` are read another way, or not.
fn zero_length(part: &str) -> bool {
    let Some((start, length)) = part.strip_prefix('~').and_then(|rest| rest.split_once(',')) else {
        return false;
    };
    let digits = start.strip_prefix('-').unwrap_or(start);
    let number = start == "0"
        || (digits
            .bytes()
            .next()
            .is_some_and(|first| (b'1'..=b'9').contains(&first))
            && digits.bytes().all(|b| b.is_ascii_digit()));
    number && length == "0"
}

/// Reads `text` as cmd does on a command line, looking for `found`.
///
/// Each `%name%` that is a variable is put in first. Then come the carets,
/// the quotes and the operators of what is left.
///
/// A `%` that closes a name no variable has is left in the text and starts
/// the next pair (`%%CD%` is a `%` and the value of `CD`). A name with white
/// space in it is taken for one no variable has.
///
/// Whether any other name is defined is not known. A pair that is not one
/// starts the next where the `%` that closed it is. The text is read with
/// each pair taken for a variable. The flag `uncertain` is true when another
/// way would read a quote, a caret or an operator that this one does not.
/// The value `variables` tells whether the variables cmd defines itself are
/// defined.
pub(super) fn read_pairs(text: &str, found: &[char], variables: CmdVariables) -> Phase {
    let dynamic = variables == CmdVariables::Defined;
    let marks: Vec<usize> = text.match_indices('%').map(|(at, _)| at).collect();
    // Whichever `%` starts a pair, a name that brings a quote or an
    // operator in may be the one.
    let mut uncertain = marks.windows(2).any(|pair| {
        matches!(
            name(&text[pair[0] + 1..pair[1]], dynamic),
            PercentName::Brings
        )
    });
    let mut items = Vec::with_capacity(text.len());
    // Whether a part that is nothing was just read, and no item has come
    // after it: the next one, a character, is marked.
    let mut gap = false;
    let chars = |items: &mut Vec<PercentItem>, gap: &mut bool, from: usize, to: usize| {
        for (at, c) in text[from..to].char_indices() {
            items.push(PercentItem::Char {
                c,
                byte: from + at,
                after_empty: std::mem::take(gap),
            });
        }
    };
    let mut at = 0;
    let mut next = 0;
    while let Some(&open) = marks.get(next) {
        chars(&mut items, &mut gap, at, open);
        at = open + 1;
        next += 1;
        let kind = marks.get(next).map_or(PercentName::Empty, |close| {
            name(&text[open + 1..*close], dynamic)
        });
        match kind {
            // This `%` is a character, and the one that closed it starts the
            // next pair.
            PercentName::Empty | PercentName::Not => {
                items.push(PercentItem::Char {
                    c: '%',
                    byte: open,
                    after_empty: std::mem::take(&mut gap),
                });
            }
            kind => {
                match kind {
                    PercentName::Odd => {
                        uncertain = true;
                        items.push(PercentItem::Value);
                        gap = false;
                    }
                    PercentName::Part { nothing: false } => {
                        items.push(PercentItem::Maybe);
                        gap = false;
                    }
                    PercentName::Part { nothing: true } => gap = true,
                    _ => {
                        items.push(PercentItem::Value);
                        gap = false;
                    }
                }
                at = marks[next] + 1;
                next += 1;
            }
        }
    }
    chars(&mut items, &mut gap, at, text.len());
    let mut phase = scan(&items, found);
    phase.uncertain |= uncertain;
    phase
}

/// Reads `items` for the carets, the quotes and `found`.
fn scan(items: &[PercentItem], found: &[char]) -> Phase {
    let mut phase = Phase {
        first: None,
        unquoted: None,
        escaped: Vec::new(),
        joined: Vec::new(),
        escaped_break: false,
        uncertain: false,
        extensions: false,
    };
    let mut quoted = false;
    let mut at = 0;
    while let Some(item) = items.get(at) {
        at += 1;
        let PercentItem::Char {
            c, byte: offset, ..
        } = *item
        else {
            continue;
        };
        if found.contains(&c) {
            phase.first.get_or_insert(offset);
        }
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '^' => at = caret(&mut phase, items, at, found),
            _ if found.contains(&c) => {
                phase.unquoted.get_or_insert(offset);
            }
            _ => {}
        }
    }
    phase
}

/// Reads the caret just before `at` in `items` into `phase`.
///
/// It notes the line break the caret joins and the character it escapes. The
/// answer is where reading goes on.
fn caret(phase: &mut Phase, items: &[PercentItem], at: usize, found: &[char]) -> usize {
    let mut at = at;
    // A caret before a line break, `\r\n` or `\n`, joins the next
    // line, and escapes the first character of it.
    let first = at;
    let before = phase.joined.len();
    for line_break in ['\r', '\n'] {
        if let Some(PercentItem::Char {
            c, byte: offset, ..
        }) = items.get(at)
        {
            if *c == line_break {
                phase.joined.push(*offset);
                at += 1;
            }
        }
    }
    phase.escaped_break |= phase.joined.len() > before
        && matches!(
            items.get(at),
            Some(PercentItem::Char { c: '\r' | '\n', .. })
        );
    // A part that is nothing right after the caret, or after the
    // line break it joins, and then a quote, a caret, an operator
    // or a line break. Such text is taken as written only where the
    // variable is defined. Command extensions off make that not
    // so. The registry sets them, and no line shows it.
    for place in [first, at] {
        if matches!(
            items.get(place),
            Some(PercentItem::Char {
                after_empty: true,
                ..
            })
        ) && special(items.get(place))
        {
            phase.uncertain = true;
            phase.extensions = true;
        }
    }
    match items.get(at) {
        Some(PercentItem::Char {
            c: '"',
            byte: quote,
            ..
        }) => phase.escaped.push(*quote),
        Some(PercentItem::Char {
            c: escaped,
            byte: offset,
            ..
        }) if found.contains(escaped) => {
            phase.first.get_or_insert(*offset);
        }
        // The caret escapes a value that may be nothing, or, if
        // that is, the next one, and so on to the character
        // after them.
        Some(PercentItem::Maybe) => {
            let rest = &items[at..];
            let run = rest
                .iter()
                .take_while(|item| matches!(item, PercentItem::Maybe))
                .count();
            phase.uncertain |= special(rest.get(run));
        }
        _ => {}
    }
    at + 1
}

/// Whether `item` is a character cmd reads as special.
///
/// Special characters are an operator, a quote, a caret and a line break.
fn special(item: Option<&PercentItem>) -> bool {
    match item {
        Some(PercentItem::Char { c, .. }) => SPECIAL.contains(c) || matches!(c, '\r' | '\n'),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `dynamic` argument of `name` with command extensions on.
    ///
    /// Then the variables cmd defines itself are defined.
    const EXTENSIONS_ON: bool = true;

    /// The `dynamic` argument of `name` with command extensions off.
    const EXTENSIONS_OFF: bool = false;

    #[test]
    fn a_length_of_nothing_is_the_only_part_that_is_nothing() {
        assert!(zero_length("~0,0"));
        assert!(zero_length("~-3,0"));
        assert!(zero_length("~12,0"));
        // A sign, a zero before the number and a length that is not just `0`
        // are read another way, or not known to be read as nothing.
        assert!(!zero_length("~+0,0"));
        assert!(!zero_length("~08,0"));
        assert!(!zero_length("~00,0"));
        assert!(!zero_length("~-0,0"));
        assert!(!zero_length("~+3,0"));
        assert!(!zero_length("~0,00"));
        assert!(!zero_length("~0,1"));
        assert!(!zero_length("~0"));
        assert!(!zero_length("~,0"));
        assert!(!zero_length("a=b"));
    }

    #[test]
    fn a_name_is_read_by_what_it_may_bring() {
        assert!(matches!(name("", EXTENSIONS_ON), PercentName::Empty));
        assert!(matches!(name("a b", EXTENSIONS_ON), PercentName::Not));
        assert!(matches!(name(":x", EXTENSIONS_ON), PercentName::Not));
        assert!(matches!(name("CD", EXTENSIONS_ON), PercentName::Plain));
        assert!(matches!(name("a\"b", EXTENSIONS_ON), PercentName::Odd));
        assert!(matches!(
            name("CMDCMDLINE", EXTENSIONS_ON),
            PercentName::Brings
        ));
        assert!(matches!(name("CD:\"=", EXTENSIONS_ON), PercentName::Brings));
        assert!(matches!(name("X:a=&", EXTENSIONS_ON), PercentName::Brings));
        assert!(matches!(
            name("CD:~0,0", EXTENSIONS_ON),
            PercentName::Part { nothing: true }
        ));
        assert!(matches!(
            name("cd:~0,0", EXTENSIONS_ON),
            PercentName::Part { nothing: true }
        ));
        assert!(matches!(
            name("NOPE:~0,0", EXTENSIONS_ON),
            PercentName::Part { nothing: false }
        ));
        assert!(matches!(
            name("CD:~0,2", EXTENSIONS_ON),
            PercentName::Part { nothing: false }
        ));
    }

    #[test]
    fn an_ordinary_variable_may_not_be_defined_and_a_dynamic_one_is_not_with_extensions_off() {
        for ordinary in ["PATH", "HOMEDRIVE", "USERPROFILE", "TEMP", "COMSPEC", "OS"] {
            assert!(matches!(
                name(&format!("{ordinary}:~0,0"), EXTENSIONS_ON),
                PercentName::Part { nothing: false }
            ));
        }
        assert!(matches!(
            name("CD:~0,0", EXTENSIONS_OFF),
            PercentName::Part { nothing: false }
        ));
    }

    #[test]
    fn a_percent_that_closes_no_variable_starts_the_next_pair() {
        let phase = read_pairs("%%CD%&", &['&'], CmdVariables::Defined);
        assert_eq!(phase.unquoted, Some(5));
        assert!(!phase.uncertain);
    }

    #[test]
    fn a_caret_escapes_the_character_after_a_value_that_is_nothing() {
        let phase = read_pairs("^%CD:~0,0%\"", &[], CmdVariables::Defined);
        assert_eq!(phase.escaped, vec![10]);
        // Where extensions are off the caret escapes the `%`, which no line
        // shows: the text is read that way too.
        assert!(phase.uncertain && phase.extensions);
        let phase = read_pairs("^%CD:~0,0%x", &[], CmdVariables::Defined);
        assert_eq!(phase.escaped, Vec::<usize>::new());
        assert!(!phase.uncertain && !phase.extensions);
    }

    #[test]
    fn a_caret_before_values_that_may_be_nothing_may_escape_what_follows_them() {
        for text in [
            "^%CD:~999,1%\"",
            "^%CD:~999,1%%CD:~999,1%\"",
            "^%CD:~999,1%%CD:~999,1%%CD:~999,1%&",
            "^%HOMEDRIVE:~0,0%\"",
            "^%CD:~+0,0%\"",
            "^%CD:~999,1%%CD:~0,0%\"",
        ] {
            assert!(
                read_pairs(text, &[], CmdVariables::Defined).uncertain,
                "{text}"
            );
        }
        for text in ["^%CD:~999,1%x", "^%CD:~999,1%%CD:~999,1%x", "^%CD:~999,1%"] {
            assert!(
                !read_pairs(text, &[], CmdVariables::Defined).uncertain,
                "{text}"
            );
        }
    }

    #[test]
    fn the_variables_cmd_defines_are_nothing_only_with_extensions_on() {
        // Defined, the part is nothing, and the text is read the other way
        // too; not defined, it may be, and the text is read both ways.
        let on = read_pairs("^%CD:~0,0%\"", &[], CmdVariables::Defined);
        assert!(on.uncertain && on.extensions);
        let off = read_pairs("^%CD:~0,0%\"", &[], CmdVariables::Undefined);
        assert!(off.uncertain && !off.extensions);
    }

    #[test]
    fn extensions_are_off_where_a_launch_says_so() {
        for line in [
            "cmd /e:off /c echo",
            "cmd /E:OFF /c echo",
            "cmd /c /e:of echo",
            "cmd /y /c echo",
            "cmd /Y",
            // Any `/y` counts, a `copy /y` too: it only changes what a line
            // that holds a variable cmd defines itself is judged as.
            "copy /y a b",
        ] {
            assert!(extensions_off(line), "{line}");
        }
        for line in [
            "cmd /e:on /c echo",
            "cmd /E:ON /c echo",
            "cmd /c echo",
            "copy a b /yes",
            "echo e:off",
        ] {
            assert!(!extensions_off(line), "{line}");
        }
    }

    #[test]
    fn a_caret_and_a_line_break_before_another_line_break_escape_it() {
        assert!(read_pairs("r^\n\nd", &[], CmdVariables::Defined).escaped_break);
        assert!(read_pairs("r^\r\n\r\nd", &[], CmdVariables::Defined).escaped_break);
        assert!(!read_pairs("r^\nd", &[], CmdVariables::Defined).escaped_break);
        assert!(!read_pairs("r^\r\nd", &[], CmdVariables::Defined).escaped_break);
        assert!(!read_pairs("r^^\n\nd", &[], CmdVariables::Defined).escaped_break);
        assert!(!read_pairs("r^\n", &[], CmdVariables::Defined).escaped_break);
    }
}
