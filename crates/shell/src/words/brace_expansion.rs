//! Brace expansion: the words a POSIX shell makes of a word with a brace list.
//!
//! The shells are bash, zsh and ksh, and a sequence counts as a list. The
//! words are made before the program runs, so a list among a program's
//! arguments can make an option and its value out of one word.
//!
//! The walk reads each argument with a list twice. It reads it as written, with
//! [`braces`] and [`spelled_out`], as path rules always have, and as the words
//! the shell makes of it ([`spell`]). Every finding of either is the line's.
//! Dash and ash expand nothing, so the line as written is a reading too.
//! PowerShell and cmd expand no braces, and are taken as written only.
//!
//! A word may hold [`MAX_LISTS`] lists and make [`MAX_BRACES`] words, or as
//! many as a command of its length can hold. The line may spend [`MAX_SPELLED`]
//! bytes. Past a bound, each element of each list is read alone, with every
//! other list a `*` and nothing ([`approximate`]), which takes no room. A word
//! too long for that, with too many lists, or in a form the guard does not
//! model, is dynamic. The walk says so in a finding of its own.

use crate::arg::Arg;
use crate::unit::Split;
use crate::words::QuotedChar;

mod ansi_c_strings;
mod lists;

use ansi_c_strings::ansi_c;
pub(crate) use ansi_c_strings::{ansi_text, ansi_word};
pub(crate) use lists::spelled_out;
use lists::{approximate, expand, first_group};

/// The most words one brace word is expanded into.
///
/// A bigger one is read as a dynamic word. As a path operand, that is the
/// folder before its first list.
const MAX_BRACES: usize = 256;

/// The most brace lists in one word that are expanded.
const MAX_LISTS: usize = 12;

/// The most brace lists in one word that are read an element at a time.
const MAX_ALONE_LISTS: usize = 64;

/// The most bytes of words the expansions of one line make in all.
///
/// So many words each made many ways are not read without end.
const MAX_SPELLED: usize = 256 * 1024;

/// The longest word whose lists are read one element at a time.
///
/// They are read so when they make too many words to spell out.
const MAX_APPROXIMATED: usize = 1024;

/// What stands for an empty quoted word (`''`, `""`) in a word spelled out.
///
/// The empty word is an argument. No character of the word is this one.
const EMPTY: char = '\u{fdd0}';

/// What stands for some expansions in a word being spelled out.
///
/// It stands for a dynamic expansion (`$x`, `${x:-y}`). It also stands for one
/// that runs a command (`$(…)`, a backtick, `<(…)`).
const HOLE: char = '\u{fdd1}';
const HOLE_RUNS: char = '\u{fdd2}';

/// What the shell makes of a word as written.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BraceSpelling {
    /// A word with no brace list or sequence outside quotes, an escape and `${…}`.
    Plain,
    /// The words it makes, in order, empty ones that were bare left out.
    Words(Vec<BraceWord>),
    /// Each element of each of its lists alone, not the words it makes.
    ///
    /// The other lists are any and nothing. The words' order and pairing are
    /// lost, so the word is also one the guard does not spell out.
    Alone(Vec<BraceWord>),
    /// A word that does have a list or a sequence, and cannot be read.
    ///
    /// It is too long to read one element at a time, or in a form the guard
    /// does not model (zsh's `{a-z}`, ksh's `{1..3%d}`).
    Unknown,
}

/// One word a brace word is spelled out into.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BraceWord {
    /// What it is, with each dynamic expansion as [`crate::arg::OPAQUE`].
    pub(crate) text: String,
    /// Whether it has such an expansion: it is a template, not a value.
    pub(crate) hole: bool,
    /// Whether one of them runs a command.
    pub(crate) runs: bool,
}

/// What a line has left to spell words out with: bytes and words.
#[derive(Clone, Copy)]
struct Room {
    bytes: usize,
    words: usize,
}

impl Room {
    /// Spends a word of `word`'s length; `None` when there is not the room.
    fn take(&mut self, word: &str) -> Option<()> {
        self.words = self.words.checked_sub(1)?;
        self.bytes = self.bytes.checked_sub(word.len())?;
        Some(())
    }
}

/// Returns what the shell makes of the word `source` (quotes and all) in a command.
pub(crate) fn spell(source: &str, split: &mut Split) -> BraceSpelling {
    spell_as(source, split, SpellAs::Words)
}

/// Returns what the shell makes of `source`, each element of each list alone.
///
/// The other lists may be any. This is read when the words themselves are
/// not, as for a word zsh reads another way. It spends no room.
pub(crate) fn elements(source: &str, split: &mut Split) -> BraceSpelling {
    spell_as(source, split, SpellAs::Elements)
}

/// What [`spell_as`] makes of a word's brace lists.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SpellAs {
    /// The words the shell makes of them.
    Words,
    /// Each element of each list alone.
    Elements,
}

fn spell_as(source: &str, split: &mut Split, spelled: SpellAs) -> BraceSpelling {
    let alone = spelled == SpellAs::Elements;
    if !may_list(source) {
        return BraceSpelling::Plain;
    }
    if source.contains([EMPTY, HOLE, HOLE_RUNS]) {
        return BraceSpelling::Unknown;
    }
    let Some(scanned) = scan(source, split, ScanFor::Words) else {
        return BraceSpelling::Unknown;
    };
    let chars = &scanned.chars;
    let lists = chars
        .iter()
        .filter(|ch| ch.bare && ch.character == '{')
        .count();
    if lists == 0 {
        return BraceSpelling::Plain;
    }
    if lists > MAX_ALONE_LISTS {
        return BraceSpelling::Unknown;
    }
    if first_group(chars).is_none() {
        return if unformed(chars) {
            BraceSpelling::Unknown
        } else {
            BraceSpelling::Plain
        };
    }
    // A command makes as many words as one of its length can hold: a word is
    // at least a byte and a space.
    let full = Room {
        bytes: MAX_SPELLED.saturating_sub(split.spelled_bytes()),
        words: (split.line_len() / 2)
            .max(MAX_BRACES)
            .saturating_sub(split.spelled_words()),
    };
    let mut room = full;
    let (mut found, mut listed) = (Vec::new(), false);
    let exact = !alone
        && lists <= MAX_LISTS
        && full.words > 0
        && full.bytes > 0
        && expand(chars, &mut found, &mut listed, &mut room).is_some();
    if !exact {
        return alone_spelling(chars, lists, full, split);
    }
    split.count_spelled(full.bytes - room.bytes, full.words - room.words);
    BraceSpelling::Words(made_of(found))
}

/// Returns the spelling of a word whose brace lists are read each element alone.
///
/// The word is its `chars`, with `lists` lists. It spends at most `full` room.
fn alone_spelling(
    chars: &[QuotedChar],
    lists: usize,
    full: Room,
    split: &mut Split,
) -> BraceSpelling {
    // Each element alone, within what the line may spend on it: the bytes it
    // spells out, and as many words as a line of its length holds.
    if chars.len() > MAX_APPROXIMATED || full.bytes == 0 {
        return BraceSpelling::Unknown;
    }
    let most = (split.line_len())
        .max(MAX_BRACES)
        .saturating_sub(split.alone_words());
    let Some(words) = approximate(chars, MAX_BRACES.min(most)) else {
        return BraceSpelling::Unknown;
    };
    let bytes: usize = words.iter().map(String::len).sum();
    split.count_alone(words.len(), bytes.min(full.bytes));
    if bytes > full.bytes {
        split.use_up_spelled(MAX_SPELLED);
        return BraceSpelling::Unknown;
    }
    // Their order is lost and so is what goes with what, unless the word
    // is one list, whose elements alone are the words it makes.
    let lone = lists == 1 && first_group(chars).is_some();
    let made = made_of(words);
    if lone {
        BraceSpelling::Words(made)
    } else {
        BraceSpelling::Alone(made)
    }
}

/// Returns the walk's words for `words`, without the empty ones a bare element made.
fn made_of(words: Vec<String>) -> Vec<BraceWord> {
    words
        .into_iter()
        .filter_map(|word| {
            let kept = word.contains(EMPTY);
            let (hole, runs) = (word.contains([HOLE, HOLE_RUNS]), word.contains(HOLE_RUNS));
            let mut text = String::with_capacity(word.len());
            for c in word.chars() {
                match c {
                    EMPTY => {}
                    HOLE | HOLE_RUNS => text.push_str(crate::arg::OPAQUE),
                    c => text.push(c),
                }
            }
            // An empty word the shell made of a bare element is no argument;
            // a quoted one (`''`) is.
            (!text.is_empty() || kept).then_some(BraceWord { text, hole, runs })
        })
        .collect()
}

/// Whether `text` may hold a brace list or a sequence.
///
/// It may when it holds a `{`, and a `,`, `..` or `-` (`{a-z}`) somewhere. It
/// is a cheap test that most words fail, before the word is read.
fn may_list(text: &str) -> bool {
    text.contains('{') && text.contains([',', '.', '-'])
}

/// Whether the bare braces of `chars` are a form some shell reads as words.
///
/// None of the braces makes a list or a sequence. The forms are zsh's with
/// `BRACE_CCL` (`{a-z}`) and ksh93's (`{1..3%d}`). They are not modelled, so
/// a word with one is not read.
fn unformed(chars: &[QuotedChar]) -> bool {
    let mut at = 0;
    while let Some(open) = chars
        .get(at..)
        .and_then(|rest| rest.iter().position(|ch| ch.bare && ch.character == '{'))
        .map(|found| found + at)
    {
        let rest = chars.get(open + 1..).unwrap_or_default();
        if let Some(close) = rest
            .iter()
            .position(|ch| ch.bare && (ch.character == '}' || ch.character == '{'))
        {
            if rest.get(close).is_some_and(|ch| ch.character == '}') {
                let inner = rest.get(..close).unwrap_or_default();
                let range = inner.windows(3).any(|w| {
                    w[1] == QuotedChar::bare('-') && w[0].character != '-' && w[2].character != '-'
                });
                let formatted = inner.iter().any(|ch| ch.bare && ch.character == '%')
                    && inner
                        .windows(2)
                        .any(|w| w[0].character == '.' && w[1].character == '.');
                if range || formatted {
                    return true;
                }
            }
        }
        at = open + 1;
    }
    false
}

/// A word read into characters, each with whether it is bare: not quoted or escaped.
struct Scanned {
    chars: Vec<QuotedChar>,
    /// It holds an ANSI-C string (`$'…'`), a value known when the line is
    /// read.
    ansi: bool,
    /// It holds an expansion the line gives no value for (`$x`, `${x:-y}`,
    /// `$(…)`, a backtick).
    opaque: bool,
    /// A quote opened in the prefix of a `~` the word starts with.
    ///
    /// The prefix ends at the first bare slash: `~''/x` and `''~` are no tilde.
    quoted_prefix: bool,
}

/// Returns the place `$HOME`, `$PWD` or `$TMPDIR` names, unless the line sets it.
fn known_variable(name: &str, split: &Split) -> Option<&'static str> {
    let value = match name {
        "HOME" => "~",
        "PWD" => ".",
        "TMPDIR" => "/tmp",
        _ => return None,
    };
    (!split.is_reassigned(name)).then_some(value)
}

/// What [`scan`] reads a word for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanFor {
    /// For the words it makes.
    ///
    /// An expansion is one [`HOLE`], and an empty quoted word is an [`EMPTY`].
    Words,
    /// As a path operand reads it.
    Path,
}

/// Reads `source` as the shell reads a word, for what `scan_for` sets.
///
/// Quotes and escapes are taken off as the shell takes them. An ANSI-C
/// string, and the places a few variables name, are read as their values.
/// Any other expansion is left as written, not bare, with the word marked.
/// `None` for a string that does not close.
fn scan(source: &str, split: &Split, scan_for: ScanFor) -> Option<Scanned> {
    let spelling = scan_for == ScanFor::Words;
    // Each character, and whether it is bare.
    let mut chars: Vec<QuotedChar> = Vec::with_capacity(source.len());
    let mut quote: Option<char> = None;
    let mut opened = 0;
    let (mut ansi, mut opaque) = (false, false);
    let mut quoted_prefix = false;
    let mut iter = source.chars().peekable();
    while let Some(c) = iter.next() {
        match (quote, c) {
            (None, '$') if iter.peek() == Some(&'\'') => {
                iter.next();
                ansi = true;
                quoted_prefix |= !chars.iter().any(|ch| ch.character == '/' && ch.bare);
                ansi_c_chars(&mut iter, &mut chars, spelling)?;
            }
            // `$HOME`, `$PWD` and `$TMPDIR` are the places the guard names,
            // as in a plain word, unless the line sets them.
            (None | Some('"'), '$') => opaque |= !expansion(&mut iter, &mut chars, split, spelling),
            (None, '\'' | '"') => {
                quoted_prefix |= !chars.iter().any(|ch| ch.character == '/' && ch.bare);
                quote = Some(c);
                opened = chars.len();
            }
            (Some(open), c) if c == open => {
                quote = None;
                if spelling && chars.len() == opened {
                    chars.push(QuotedChar::quoted(EMPTY));
                }
            }
            (Some('\''), c) => chars.push(QuotedChar::quoted(c)),
            (_, '`') => {
                opaque = true;
                hole(&mut chars, backquoted(&mut iter), spelling);
            }
            // `<(cmd)` and `>(cmd)` are the command's, not the word's.
            (None, '<' | '>') if iter.peek() == Some(&'(') => {
                opaque = true;
                let mut region = vec![QuotedChar::quoted(c)];
                skip_balanced(&mut iter, &mut region, '(', ')');
                hole(&mut chars, region, spelling);
            }
            (None, '\\') => chars.push(QuotedChar::quoted(iter.next()?)),
            (Some(_), '\\') => chars.extend(double_quoted_escape(iter.next()?)),
            (Some(_), c) => chars.push(QuotedChar::quoted(c)),
            (None, c) => chars.push(QuotedChar::bare(c)),
        }
    }
    Some(Scanned {
        chars,
        ansi,
        opaque,
        quoted_prefix,
    })
}

/// Puts the ANSI-C string after `$'` in `iter` in `chars`, decoded.
///
/// A `~` it starts a word with is no home, so it is read as `./~`. `None` when
/// the string does not close.
fn ansi_c_chars(
    iter: &mut std::iter::Peekable<std::str::Chars<'_>>,
    chars: &mut Vec<QuotedChar>,
    spelling: bool,
) -> Option<()> {
    let decoded = ansi_c(iter)?;
    if chars.is_empty() && decoded.first() == Some(&'~') {
        chars.extend([QuotedChar::quoted('.'), QuotedChar::quoted('/')]);
    }
    if spelling && decoded.is_empty() {
        chars.push(QuotedChar::quoted(EMPTY));
    }
    chars.extend(decoded.into_iter().map(QuotedChar::quoted));
    Some(())
}

/// Puts the expansion after a `$` in `iter` in `chars`.
///
/// It puts the value of a place the guard names, or else a [`hole`]. It returns
/// whether it was such a place.
fn expansion(
    iter: &mut std::iter::Peekable<std::str::Chars<'_>>,
    chars: &mut Vec<QuotedChar>,
    split: &Split,
    spelling: bool,
) -> bool {
    let mut probe = iter.clone();
    let value = variable_name(&mut probe).and_then(|name| known_variable(&name, split));
    if let Some(value) = value {
        *iter = probe;
        chars.extend(value.chars().map(QuotedChar::quoted));
        return true;
    }
    let mut region = vec![QuotedChar::quoted('$')];
    skip_expansion(iter, &mut region);
    hole(chars, region, spelling);
    false
}

/// Returns the characters a backslash and `next` stand for in double quotes.
///
/// The backslash escapes only `"`, `\`, `$` and a backquote, and is kept before
/// any other.
fn double_quoted_escape(next: char) -> impl Iterator<Item = QuotedChar> {
    let kept = !matches!(next, '"' | '\\' | '$' | '`');
    kept.then_some(QuotedChar::quoted('\\'))
        .into_iter()
        .chain([QuotedChar::quoted(next)])
}

/// Returns the characters of a `` `…` `` substitution, up to its closing backquote.
///
/// The reading starts after its opening backquote.
fn backquoted(iter: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Vec<QuotedChar> {
    let mut region = vec![QuotedChar::quoted('`')];
    for next in iter.by_ref() {
        region.push(QuotedChar::quoted(next));
        if next == '`' {
            break;
        }
    }
    region
}

/// Puts the expansion `region` in `chars`.
///
/// It is put as it is written. For a word that is spelled out, it is one
/// character that tells whether it runs a command.
fn hole(chars: &mut Vec<QuotedChar>, region: Vec<QuotedChar>, spelling: bool) {
    if !spelling {
        chars.extend(region);
        return;
    }
    let text: String = region.iter().map(|ch| ch.character).collect();
    let runs = text.contains("$(") || text.contains(['`', '<', '>']);
    chars.push(QuotedChar::quoted(if runs { HOLE_RUNS } else { HOLE }));
}

/// Takes the rest of an expansion after a `$` into `chars`.
///
/// The `$` has been read off `iter`. The rest is `${…}` or `$(…)` up to its
/// end, or a name or a one-character parameter. None of it is bare.
fn skip_expansion(
    iter: &mut std::iter::Peekable<std::str::Chars<'_>>,
    chars: &mut Vec<QuotedChar>,
) {
    match iter.peek() {
        Some('{') => skip_balanced(iter, chars, '{', '}'),
        Some('(') => skip_balanced(iter, chars, '(', ')'),
        Some(c) if c.is_ascii_alphanumeric() || *c == '_' => {
            while let Some(c) = iter.next_if(|c| c.is_ascii_alphanumeric() || *c == '_') {
                chars.push(QuotedChar::quoted(c));
            }
        }
        Some(c) if matches!(c, '@' | '*' | '#' | '?' | '-' | '$' | '!') => {
            chars.push(QuotedChar::quoted(*c));
            iter.next();
        }
        _ => {}
    }
}

/// Takes the group `iter` is at, from `open` up to its `close`, into `chars`.
///
/// Nested groups of the same two characters, quoted text and escapes are read
/// as they stand, none of it bare. If it does not close, all the rest is taken.
fn skip_balanced(
    iter: &mut std::iter::Peekable<std::str::Chars<'_>>,
    chars: &mut Vec<QuotedChar>,
    open: char,
    close: char,
) {
    let mut depth = 0_usize;
    let mut quote: Option<char> = None;
    while let Some(c) = iter.next() {
        chars.push(QuotedChar::quoted(c));
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => {
                if let Some(next) = iter.next() {
                    chars.push(QuotedChar::quoted(next));
                }
            }
            (None, '\'' | '"') => quote = Some(c),
            (Some(_), _) => {}
            (None, c) if c == open => depth += 1,
            (None, c) if c == close => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return;
                }
            }
            (None, _) => {}
        }
    }
}

/// Returns the words a POSIX word with a brace list or ANSI-C string stands
/// for.
///
/// So `~/.ssh/{id_rsa,x}` is `~/.ssh/id_rsa` and `~/.ssh/x`, and `$'\x2f'etc`
/// is `/etc`. Quotes and backslashes are taken off as the shell takes them. A
/// brace that is quoted, escaped, or has no comma in it (`{a}`, `{1..3}`) is
/// text. `None` when the word has neither, or holds an expansion (`$x`,
/// `` `cmd` ``). See [`spelled_out`] for a list that is too big.
///
/// An ANSI-C string is a value known when the line is read, so it is read; a
/// `~` it makes is a plain character, not the home directory.
pub(crate) fn braces(source: &str, split: &Split) -> Option<Vec<Arg>> {
    let mut scanned = scan(source, split, ScanFor::Path)?;
    if scanned.opaque {
        return None;
    }
    // The shell expands a `~` only when it starts the word and nothing of
    // its prefix is quoted or escaped. The prefix is the text up to the
    // first slash it reads as one. Otherwise the `~` is a plain character, a
    // name in the folder the line is in.
    let chars = &mut scanned.chars;
    if chars.first() == Some(&QuotedChar::bare('~')) {
        let prefix = chars
            .iter()
            .position(|ch| ch.character == '/' && ch.bare)
            .unwrap_or(chars.len());
        if scanned.quoted_prefix || chars[..prefix].iter().any(|ch| !ch.bare) {
            chars.splice(0..0, [QuotedChar::quoted('.'), QuotedChar::quoted('/')]);
        }
    }
    let spelled = spelled_out(&scanned.chars).or_else(|| {
        scanned.ansi.then(|| {
            vec![scanned
                .chars
                .iter()
                .map(|ch| ch.character)
                .collect::<String>()]
        })
    });
    spelled.map(|found| found.into_iter().map(Arg::Known).collect())
}

/// Returns the variable name after a `$` that has been read: `NAME` or `{NAME}`.
///
/// It is `None` for any other expansion (`$(…)`, `${X:-y}`, `$1`).
fn variable_name(iter: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    let braced = iter.peek() == Some(&'{');
    if braced {
        iter.next();
    }
    let mut name = String::new();
    while let Some(&c) = iter.peek() {
        if c.is_ascii_alphanumeric() || c == '_' {
            name.push(c);
            iter.next();
        } else {
            break;
        }
    }
    if braced && iter.next() != Some('}') {
        return None;
    }
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests;
