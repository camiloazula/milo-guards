//! Brace expansion: the words a POSIX shell makes of a word with a brace list.
//!
//! The shells are bash, zsh and ksh, and a sequence counts as a list. The
//! words are made before the program runs. So a list among a program's
//! arguments can make an option and its value out of one word.
//!
//! The walk reads each argument with a list twice. It reads it as the line
//! writes it, with [`braces`] and [`spelled_out`], as path rules always have.
//! It also reads the words the shell makes of it ([`spell`]). Every finding
//! of either is the line's. Dash and ash expand nothing, so the line as
//! written is a reading too. PowerShell and cmd expand no braces, and are
//! read as written only.
//!
//! A word is spelled out within bounds. It may hold [`MAX_LISTS`] lists and
//! make [`MAX_BRACES`] words, or as many as a command of its length can hold.
//! The line may spend [`MAX_SPELLED`] bytes. Past one, a word is read as each
//! element of each of its lists alone, with every other list a `*` and nothing
//! ([`approximate`]). That takes no room. A word too long for that, with too
//! many lists, or in a form the guard does not model, is dynamic. The walk says
//! so in a finding of its own.

use crate::arg::Arg;
use crate::unit::Split;

mod ansi_c_strings;

use ansi_c_strings::ansi_c;
pub(crate) use ansi_c_strings::{ansi_text, ansi_word};

/// The most words one brace word is expanded into.
///
/// A bigger one is read as a dynamic word. As a path operand, that is the
/// folder before its first list.
const MAX_BRACES: usize = 256;

/// The most brace lists in one word that are expanded.
const MAX_LISTS: usize = 12;

/// The most brace lists in one word that are read an element at a time.
const MAX_ALONE_LISTS: usize = 64;

/// The most bytes of words the expansions of one line make in all. So many
/// words each made many ways are not read without end.
const MAX_SPELLED: usize = 256 * 1024;

/// The longest word whose lists are read one element at a time. They are read
/// so when they make too many words to spell out.
const MAX_APPROXIMATED: usize = 1024;

/// What stands for an empty quoted word (`''`, `""`) in a word spelled out. The
/// empty word is an argument. No character of the word is this one.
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
    /// A word with nothing to spell out. It has no brace list or sequence
    /// outside quotes, an escape and a `${…}`.
    Plain,
    /// The words it makes, in order, empty ones that were bare left out.
    Words(Vec<BraceWord>),
    /// Each element of each of its lists alone, not the words it makes.
    ///
    /// The other lists are any and nothing. The order and the pairing of the
    /// words are lost. So the word is also one the guard does not spell out.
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
    /// Spend a word of `word`'s length; `None` when there is not the room.
    fn take(&mut self, word: &str) -> Option<()> {
        self.words = self.words.checked_sub(1)?;
        self.bytes = self.bytes.checked_sub(word.len())?;
        Some(())
    }
}

/// What the shell makes of `source`, a word, in the words of a command. The
/// word is as the line writes it, quotes and all.
pub(crate) fn spell(source: &str, split: &mut Split) -> BraceSpelling {
    spell_as(source, split, SpellAs::Words)
}

/// What the shell makes of `source`, each element of each list alone.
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
    let lists = chars.iter().filter(|(c, bare)| *bare && *c == '{').count();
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

/// The spelling of a word whose brace lists are read each element alone. The
/// word is its `chars`, with `lists` lists. It spends at most `full` room.
fn alone_spelling(
    chars: &[(char, bool)],
    lists: usize,
    full: Room,
    split: &mut Split,
) -> BraceSpelling {
    // Each element alone, within what the line may spend on it: the
    // bytes it spells out, and as many words as a line of its length
    // holds.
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

/// The words `words` are, as the walk reads a word. The empty ones a bare
/// element made are left out.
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

/// Whether `text` may hold a brace list or a sequence. It may when it holds a
/// `{`, and a `,`, `..` or `-` (`{a-z}`) somewhere. It is a cheap test that
/// most words fail, before the word is read.
fn may_list(text: &str) -> bool {
    text.contains('{') && text.contains([',', '.', '-'])
}

/// Whether the bare braces of `chars` are a form some shell reads as words.
///
/// None of the braces makes a list or a sequence. The forms are zsh's with
/// `BRACE_CCL` (`{a-z}`) and ksh93's (`{1..3%d}`). They are not modelled, so
/// a word with one is not read.
fn unformed(chars: &[(char, bool)]) -> bool {
    let mut at = 0;
    while let Some(open) = chars
        .get(at..)
        .and_then(|rest| rest.iter().position(|&(c, bare)| bare && c == '{'))
        .map(|found| found + at)
    {
        let rest = chars.get(open + 1..).unwrap_or_default();
        if let Some(close) = rest
            .iter()
            .position(|&(c, bare)| bare && (c == '}' || c == '{'))
        {
            if rest.get(close).is_some_and(|&(c, _)| c == '}') {
                let inner = rest.get(..close).unwrap_or_default();
                let range = inner
                    .windows(3)
                    .any(|w| w[1] == ('-', true) && w[0].0 != '-' && w[2].0 != '-');
                let formatted = inner.iter().any(|&(c, bare)| bare && c == '%')
                    && inner.windows(2).any(|w| w[0].0 == '.' && w[1].0 == '.');
                if range || formatted {
                    return true;
                }
            }
        }
        at = open + 1;
    }
    false
}

/// A word read into characters, each with whether it is bare. A bare character
/// is not quoted and not escaped.
struct Scanned {
    chars: Vec<(char, bool)>,
    /// It holds an ANSI-C string (`$'…'`), a value known when the line is
    /// read.
    ansi: bool,
    /// It holds an expansion the line gives no value for (`$x`, `${x:-y}`,
    /// `$(…)`, a backtick).
    opaque: bool,
    /// A quote opened before the first bare slash, in a leading `~`'s prefix.
    /// The prefix is that of a `~` the word starts with (`~''/x` and `''~` are
    /// no tilde).
    quoted_prefix: bool,
}

/// The place a variable names, when it is a place the guard knows. These are
/// `$HOME`, `$PWD` and `$TMPDIR`, unless the line sets them.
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
    /// For the words it makes. An expansion is one [`HOLE`], and an empty
    /// quoted word is an [`EMPTY`].
    Words,
    /// As a path operand reads it.
    Path,
}

/// Read `source` as the shell reads a word.
///
/// Quotes and escapes are taken off as the shell takes them. An ANSI-C
/// string, and the places a few variables name, are read as their values.
/// Any other expansion is left as written, not bare, with the word marked.
///
/// `scan_for` says what the word is read for. `None` for a string that does
/// not close.
fn scan(source: &str, split: &Split, scan_for: ScanFor) -> Option<Scanned> {
    let spelling = scan_for == ScanFor::Words;
    // Each character, and whether it is bare.
    let mut chars: Vec<(char, bool)> = Vec::with_capacity(source.len());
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
                quoted_prefix |= !chars.iter().any(|(c, bare)| *c == '/' && *bare);
                ansi_c_chars(&mut iter, &mut chars, spelling)?;
            }
            // `$HOME`, `$PWD` and `$TMPDIR` are the places the guard names,
            // as in a plain word, unless the line sets them.
            (None | Some('"'), '$') => opaque |= !expansion(&mut iter, &mut chars, split, spelling),
            (None, '\'' | '"') => {
                quoted_prefix |= !chars.iter().any(|(c, bare)| *c == '/' && *bare);
                quote = Some(c);
                opened = chars.len();
            }
            (Some(open), c) if c == open => {
                quote = None;
                if spelling && chars.len() == opened {
                    chars.push((EMPTY, false));
                }
            }
            (Some('\''), c) => chars.push((c, false)),
            (_, '`') => {
                opaque = true;
                hole(&mut chars, backquoted(&mut iter), spelling);
            }
            // `<(cmd)` and `>(cmd)` are the command's, not the word's.
            (None, '<' | '>') if iter.peek() == Some(&'(') => {
                opaque = true;
                let mut region = vec![(c, false)];
                skip_balanced(&mut iter, &mut region, '(', ')');
                hole(&mut chars, region, spelling);
            }
            (None, '\\') => chars.push((iter.next()?, false)),
            (Some(_), '\\') => chars.extend(double_quoted_escape(iter.next()?)),
            (Some(_), c) => chars.push((c, false)),
            (None, c) => chars.push((c, true)),
        }
    }
    Some(Scanned {
        chars,
        ansi,
        opaque,
        quoted_prefix,
    })
}

/// Put the ANSI-C string after `$'` in `iter` in `chars`, decoded. A `~` it
/// starts a word with is no home, so it is read as `./~`. `None` when the
/// string does not close.
fn ansi_c_chars(
    iter: &mut std::iter::Peekable<std::str::Chars<'_>>,
    chars: &mut Vec<(char, bool)>,
    spelling: bool,
) -> Option<()> {
    let decoded = ansi_c(iter)?;
    if chars.is_empty() && decoded.first() == Some(&'~') {
        chars.extend([('.', false), ('/', false)]);
    }
    if spelling && decoded.is_empty() {
        chars.push((EMPTY, false));
    }
    chars.extend(decoded.into_iter().map(|c| (c, false)));
    Some(())
}

/// Put the expansion after a `$` in `iter` in `chars`. It puts the value of a
/// place the guard names, or else a [`hole`]. It returns whether it was such a
/// place.
fn expansion(
    iter: &mut std::iter::Peekable<std::str::Chars<'_>>,
    chars: &mut Vec<(char, bool)>,
    split: &Split,
    spelling: bool,
) -> bool {
    let mut probe = iter.clone();
    let value = variable_name(&mut probe).and_then(|name| known_variable(&name, split));
    if let Some(value) = value {
        *iter = probe;
        chars.extend(value.chars().map(|c| (c, false)));
        return true;
    }
    let mut region = vec![('$', false)];
    skip_expansion(iter, &mut region);
    hole(chars, region, spelling);
    false
}

/// The characters a backslash and `next` stand for in double quotes. The
/// backslash escapes only `"`, `\`, `$` and a backquote, and is kept before any
/// other.
fn double_quoted_escape(next: char) -> impl Iterator<Item = (char, bool)> {
    let kept = !matches!(next, '"' | '\\' | '$' | '`');
    kept.then_some(('\\', false))
        .into_iter()
        .chain([(next, false)])
}

/// The characters of a `` `…` `` substitution, up to its closing backquote. The
/// reading starts after its opening backquote.
fn backquoted(iter: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Vec<(char, bool)> {
    let mut region = vec![('`', false)];
    for next in iter.by_ref() {
        region.push((next, false));
        if next == '`' {
            break;
        }
    }
    region
}

/// Put the expansion `region` in `chars`. It is put as it is written. For a
/// word that is spelled out, it is one character that says whether it runs a
/// command.
fn hole(chars: &mut Vec<(char, bool)>, region: Vec<(char, bool)>, spelling: bool) {
    if !spelling {
        chars.extend(region);
        return;
    }
    let text: String = region.iter().map(|(c, _)| c).collect();
    let runs = text.contains("$(") || text.contains(['`', '<', '>']);
    chars.push((if runs { HOLE_RUNS } else { HOLE }, false));
}

/// Take the rest of an expansion after a `$` into `chars`. The `$` has been
/// read off `iter`. None of the rest is bare.
///
/// That is `${…}` and `$(…)` up to their end, and a name or a one-character
/// parameter.
fn skip_expansion(
    iter: &mut std::iter::Peekable<std::str::Chars<'_>>,
    chars: &mut Vec<(char, bool)>,
) {
    match iter.peek() {
        Some('{') => skip_balanced(iter, chars, '{', '}'),
        Some('(') => skip_balanced(iter, chars, '(', ')'),
        Some(c) if c.is_ascii_alphanumeric() || *c == '_' => {
            while let Some(c) = iter.next_if(|c| c.is_ascii_alphanumeric() || *c == '_') {
                chars.push((c, false));
            }
        }
        Some(c) if matches!(c, '@' | '*' | '#' | '?' | '-' | '$' | '!') => {
            chars.push((*c, false));
            iter.next();
        }
        _ => {}
    }
}

/// Take the group `iter` is at, from `open` up to its `close`, into `chars`.
///
/// Groups of the same two characters inside it, quoted text and escapes are
/// read as they stand. None of it is bare. All that is left is taken if it
/// does not close.
fn skip_balanced(
    iter: &mut std::iter::Peekable<std::str::Chars<'_>>,
    chars: &mut Vec<(char, bool)>,
    open: char,
    close: char,
) {
    let mut depth = 0_usize;
    let mut quote: Option<char> = None;
    while let Some(c) = iter.next() {
        chars.push((c, false));
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => {
                if let Some(next) = iter.next() {
                    chars.push((next, false));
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

/// The words a POSIX word as written stands for. The word holds a brace list or
/// an ANSI-C string.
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
    if chars.first() == Some(&('~', true)) {
        let prefix = chars
            .iter()
            .position(|(c, bare)| *c == '/' && *bare)
            .unwrap_or(chars.len());
        if scanned.quoted_prefix || chars[..prefix].iter().any(|(_, bare)| !bare) {
            chars.splice(0..0, [('.', false), ('/', false)]);
        }
    }
    let spelled = spelled_out(&scanned.chars).or_else(|| {
        scanned
            .ansi
            .then(|| vec![scanned.chars.iter().map(|(c, _)| c).collect::<String>()])
    });
    spelled.map(|found| found.into_iter().map(Arg::Known).collect())
}

/// The name of the variable after a `$` that has been read. It is `NAME` or
/// `{NAME}`. It is `None` for any other expansion (`$(…)`, `${X:-y}`, `$1`).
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

/// The words the brace lists in `chars` stand for; `None` when there is no list.
///
/// Some words are not spelled out: one with more lists than [`MAX_LISTS`],
/// or one that stands for more than [`MAX_BRACES`] words. It would make as
/// many words as the product of the lists' sizes, and be read once for each.
/// Such a word stands for the folder before its first list, where it ends in
/// one (`~/.ssh/{a,b}{a,b}…` lands in `~/.ssh/`).
pub(crate) fn spelled_out(chars: &[(char, bool)]) -> Option<Vec<String>> {
    let lists = chars.iter().filter(|(c, bare)| *bare && *c == '{').count();
    if lists == 0 {
        return None;
    }
    let mut found = Vec::new();
    let mut listed = false;
    if lists <= MAX_LISTS && expand_lists(chars, &mut found, &mut listed).is_some() {
        return listed.then_some(found);
    }
    let before: String = chars
        .iter()
        .take_while(|(c, bare)| !(*bare && *c == '{'))
        .map(|(c, _)| c)
        .collect();
    Some(if before.ends_with('/') {
        vec![before]
    } else {
        Vec::new()
    })
}

/// Expand the first bare brace list in `chars`, then each word it makes. It is
/// `None` once there are more than [`MAX_BRACES`] words.
fn expand_lists(chars: &[(char, bool)], found: &mut Vec<String>, listed: &mut bool) -> Option<()> {
    if let Some((open, close, commas)) = first_list(chars) {
        *listed = true;
        let mut start = open + 1;
        for &stop in commas.iter().chain(std::iter::once(&close)) {
            let mut word = chars[..open].to_vec();
            word.extend_from_slice(&chars[start..stop]);
            word.extend_from_slice(&chars[close + 1..]);
            expand_lists(&word, found, listed)?;
            start = stop + 1;
        }
        return Some(());
    }
    if found.len() >= MAX_BRACES {
        return None;
    }
    found.push(chars.iter().map(|(c, _)| c).collect());
    Some(())
}

/// The first bare `{` that closes with a bare comma between. It gives where it
/// opens, where it closes, and the commas at its top level.
fn first_list(chars: &[(char, bool)]) -> Option<(usize, usize, Vec<usize>)> {
    for (open, _) in chars
        .iter()
        .enumerate()
        .filter(|(_, &(c, bare))| bare && c == '{')
    {
        let (mut depth, mut commas) = (0_usize, Vec::new());
        for (at, &(c, bare)) in chars.iter().enumerate().skip(open) {
            if !bare {
                continue;
            }
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        if commas.is_empty() {
                            break;
                        }
                        return Some((open, at, commas));
                    }
                }
                ',' if depth == 1 => commas.push(at),
                _ => {}
            }
        }
    }
    None
}

/// Expand the first bare brace list or sequence, then each word it makes. The
/// list is in `chars`. It is `None` once there are more than [`MAX_BRACES`]
/// words, or more than `room` has.
fn expand(
    chars: &[(char, bool)],
    found: &mut Vec<String>,
    listed: &mut bool,
    room: &mut Room,
) -> Option<()> {
    if let Some((open, close, group)) = first_group(chars) {
        *listed = true;
        let most = room.words.min(MAX_BRACES);
        let mut each = |piece: &[(char, bool)], found: &mut Vec<String>| {
            let mut word = chars.get(..open).unwrap_or_default().to_vec();
            word.extend_from_slice(piece);
            word.extend_from_slice(chars.get(close + 1..).unwrap_or_default());
            expand(&word, found, listed, room)
        };
        match group {
            BraceGroup::List(commas) => {
                let mut start = open + 1;
                for &stop in commas.iter().chain(std::iter::once(&close)) {
                    each(chars.get(start..stop).unwrap_or_default(), found)?;
                    start = stop + 1;
                }
            }
            BraceGroup::Sequence(text) => {
                for made in Sequence::of(&text)?.words(most)? {
                    let piece: Vec<(char, bool)> = made.chars().map(|c| (c, false)).collect();
                    each(&piece, found)?;
                }
            }
        }
        return Some(());
    }
    if found.len() >= MAX_BRACES {
        return None;
    }
    let word: String = chars.iter().map(|(c, _)| c).collect();
    room.take(&word)?;
    found.push(word);
    Some(())
}

/// What the words of `chars` are, past what can be spelled out.
///
/// It goes as far as an option or a path in one can be told. Each element of
/// each list or sequence is alone, with every other list a `*`. A sequence of
/// over [`MAX_BRACES`] numbers is a `*` itself. `None` past `most` words.
fn approximate(chars: &[(char, bool)], most: usize) -> Option<Vec<String>> {
    let groups = outer_groups(chars);
    let plain = |from: usize, to: usize| -> String {
        chars
            .get(from..to)
            .unwrap_or_default()
            .iter()
            .map(|(c, _)| c)
            .collect()
    };
    if groups.is_empty() {
        return Some(vec![plain(0, chars.len())]);
    }
    let empty = may_make_nothing(&groups);
    let mut out = Vec::new();
    for (this, (open, close, group)) in groups.iter().enumerate() {
        // The word around the list, with each other list a `*`. Also the
        // word with each other list nothing, where it may be. A list may be
        // nothing when it has an empty element: the shell makes a word of
        // the element alone when the others make nothing.
        let (mut before, mut bare_before) = (String::new(), String::new());
        let mut from = 0;
        for (other, (o_open, o_close, _)) in groups.iter().enumerate().take(this) {
            before.push_str(&plain(from, *o_open));
            bare_before.push_str(&plain(from, *o_open));
            before.push('*');
            bare_before.push_str(if empty[other] { "" } else { "*" });
            from = o_close + 1;
        }
        before.push_str(&plain(from, *open));
        bare_before.push_str(&plain(from, *open));
        let (mut after, mut bare_after) = (String::new(), String::new());
        let mut from = close + 1;
        for (other, (o_open, o_close, _)) in groups.iter().enumerate().skip(this + 1) {
            after.push_str(&plain(from, *o_open));
            bare_after.push_str(&plain(from, *o_open));
            after.push('*');
            bare_after.push_str(if empty[other] { "" } else { "*" });
            from = o_close + 1;
        }
        after.push_str(&plain(from, chars.len()));
        bare_after.push_str(&plain(from, chars.len()));
        let elements = group_elements(chars, (*open, *close), group, most)?;
        for element in &elements {
            for inner in approximate(element, most)? {
                out.push(format!("{before}{inner}{after}"));
                let bare = format!("{bare_before}{inner}{bare_after}");
                if out.last() != Some(&bare) {
                    out.push(bare);
                }
                if out.len() > most {
                    return None;
                }
            }
        }
    }
    Some(out)
}

/// The lists and sequences of `chars` that are not in another. It gives where
/// each opens and closes, and its commas, all as places in `chars`.
fn outer_groups(chars: &[(char, bool)]) -> Vec<(usize, usize, BraceGroup)> {
    let mut groups = Vec::new();
    let mut at = 0;
    while let Some((open, close, group)) = chars.get(at..).and_then(first_group) {
        // Where the commas are, in `chars`, not in what is left of it.
        let group = match group {
            BraceGroup::List(commas) => {
                BraceGroup::List(commas.iter().map(|comma| comma + at).collect())
            }
            sequence @ BraceGroup::Sequence(_) => sequence,
        };
        groups.push((at + open, at + close, group));
        at += close + 1;
    }
    groups
}

/// Which of `groups` may make nothing: a list with an empty element.
fn may_make_nothing(groups: &[(usize, usize, BraceGroup)]) -> Vec<bool> {
    groups
        .iter()
        .map(|(open, close, group)| match group {
            BraceGroup::List(commas) => {
                let mut start = open + 1;
                commas.iter().chain(std::iter::once(close)).any(|&stop| {
                    let none = start == stop;
                    start = stop + 1;
                    none
                })
            }
            BraceGroup::Sequence(_) => false,
        })
        .collect()
}

/// The elements of the `group` of `chars` between `open` and `close`. Each is
/// given as its characters. It is `None` past `most` words.
fn group_elements(
    chars: &[(char, bool)],
    (open, close): (usize, usize),
    group: &BraceGroup,
    most: usize,
) -> Option<Vec<Vec<(char, bool)>>> {
    Some(match group {
        BraceGroup::List(commas) => {
            let mut start = open + 1;
            let mut each = Vec::new();
            for &stop in commas.iter().chain(std::iter::once(&close)) {
                each.push(chars.get(start..stop).unwrap_or_default().to_vec());
                start = stop + 1;
            }
            each
        }
        // Numbers are any: a `*`; characters, as many as they are.
        BraceGroup::Sequence(text) => match Sequence::of(text) {
            Some(sequence)
                if !sequence.numeric
                    && sequence.count() <= i128::try_from(MAX_BRACES).unwrap_or(0) =>
            {
                sequence
                    .words(most)?
                    .iter()
                    .map(|word| word.chars().map(|c| (c, false)).collect())
                    .collect()
            }
            _ => vec![vec![('*', false)]],
        },
    })
}

/// What a brace is: a list or a sequence expression. A list comes with where
/// its commas are. A sequence expression comes with what is between its braces.
enum BraceGroup {
    List(Vec<usize>),
    Sequence(String),
}

/// The first bare brace list or sequence expression.
///
/// A list is a bare `{` that closes with a bare comma between. A sequence
/// expression is `{1..3}`, `{a..c}` or `{1..9..2}`. It gives where it opens,
/// where it closes, and what it is.
fn first_group(chars: &[(char, bool)]) -> Option<(usize, usize, BraceGroup)> {
    for (open, _) in chars
        .iter()
        .enumerate()
        .filter(|(_, &(c, bare))| bare && c == '{')
    {
        let (mut depth, mut commas) = (0_usize, Vec::new());
        for (at, &(c, bare)) in chars.iter().enumerate().skip(open) {
            if !bare {
                continue;
            }
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        if commas.is_empty() {
                            if let Some(text) = chars.get(open + 1..at).and_then(sequence_text) {
                                return Some((open, at, BraceGroup::Sequence(text)));
                            }
                            break;
                        }
                        return Some((open, at, BraceGroup::List(commas)));
                    }
                }
                ',' if depth == 1 => commas.push(at),
                _ => {}
            }
        }
    }
    None
}

/// What is between the braces of a sequence expression, when `inner` is one.
///
/// It must all be bare, with no brace or comma. It holds two integers or two
/// single characters, and an integer step ([`crate::path::sequence`]).
fn sequence_text(inner: &[(char, bool)]) -> Option<String> {
    if inner
        .iter()
        .any(|&(c, bare)| !bare || matches!(c, '{' | '}' | ','))
    {
        return None;
    }
    let text: String = inner.iter().map(|(c, _)| c).collect();
    crate::path::sequence(&text).then_some(text)
}

/// What a sequence expression is. It holds where it starts and ends, by what
/// step, and how wide its numbers are padded. It also holds whether they are
/// numbers (or characters).
struct Sequence {
    start: i128,
    end: i128,
    step: i128,
    width: usize,
    numeric: bool,
}

impl Sequence {
    /// The sequence expression `text` (`1..3`, `a..e`, `01..10..3`). The text
    /// is already known to be one. It is `None` for a number too big to read.
    fn of(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split("..").collect();
        let (from, to, step) = match parts.as_slice() {
            [from, to] => (*from, *to, 1),
            [from, to, step] => (*from, *to, step.parse::<i64>().ok()?.unsigned_abs().max(1)),
            _ => return None,
        };
        let numbers = |part: &str| {
            let digits = part.strip_prefix(['-', '+']).unwrap_or(part);
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
        };
        let numeric = numbers(from) && numbers(to);
        let (start, end, width) = if numeric {
            // A leading zero pads every number to the longest of the two.
            let padded = |part: &str| {
                let digits = part.strip_prefix(['-', '+']).unwrap_or(part);
                digits.len() > 1 && digits.starts_with('0')
            };
            let width = if padded(from) || padded(to) {
                from.len().max(to.len())
            } else {
                0
            };
            (
                i128::from(from.parse::<i64>().ok()?),
                i128::from(to.parse::<i64>().ok()?),
                width,
            )
        } else {
            let mut each = [from, to].map(|part| part.chars().next().map(u32::from));
            (i128::from(each[0].take()?), i128::from(each[1].take()?), 0)
        };
        Some(Self {
            start,
            end,
            step: i128::from(step),
            width,
            numeric,
        })
    }

    /// How many words it makes.
    fn count(&self) -> i128 {
        (self.end - self.start).abs() / self.step + 1
    }

    /// The words it makes.
    ///
    /// It is `None` for more than `most`, which is known before any is made.
    fn words(&self, most: usize) -> Option<Vec<String>> {
        let count = self.count();
        if count > i128::try_from(most).ok()? {
            return None;
        }
        let width = self.width;
        let mut words = Vec::new();
        let mut at = self.start;
        for _ in 0..count {
            words.push(if self.numeric {
                format!("{at:0width$}")
            } else {
                char::from_u32(u32::try_from(at).ok()?)?.to_string()
            });
            at += if self.end >= self.start {
                self.step
            } else {
                -self.step
            };
        }
        Some(words)
    }
}

#[cfg(test)]
mod tests;
