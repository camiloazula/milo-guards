//! The words the brace lists of a scanned word stand for.
//!
//! [`spelled_out`] makes every word of the lists, up to a bound. Past it,
//! [`approximate`] reads each element alone, and [`expand`] spells a word for
//! the walk.

use super::{Room, MAX_BRACES, MAX_LISTS};
use crate::words::QuotedChar;

/// Returns the words the brace lists in `chars` stand for, or `None` with no
/// list.
///
/// Some words are not spelled out: one with more lists than [`MAX_LISTS`],
/// or one that stands for more than [`MAX_BRACES`] words. It would make as
/// many words as the product of the lists' sizes, and be read once for each.
/// Such a word stands for the folder before its first list, where it ends in
/// one (`~/.ssh/{a,b}{a,b}…` lands in `~/.ssh/`).
pub(crate) fn spelled_out(chars: &[QuotedChar]) -> Option<Vec<String>> {
    let lists = chars
        .iter()
        .filter(|ch| ch.bare && ch.character == '{')
        .count();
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
        .take_while(|ch| !(ch.bare && ch.character == '{'))
        .map(|ch| ch.character)
        .collect();
    Some(if before.ends_with('/') {
        vec![before]
    } else {
        Vec::new()
    })
}

/// Expands the first bare brace list in `chars`, then each word it makes.
///
/// It is `None` once there are more than [`MAX_BRACES`] words.
fn expand_lists(chars: &[QuotedChar], found: &mut Vec<String>, listed: &mut bool) -> Option<()> {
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
    found.push(chars.iter().map(|ch| ch.character).collect());
    Some(())
}

/// Returns the first bare `{` that closes with a bare comma between.
///
/// It gives where it opens, where it closes, and the commas at its top level.
fn first_list(chars: &[QuotedChar]) -> Option<(usize, usize, Vec<usize>)> {
    for (open, _) in chars
        .iter()
        .enumerate()
        .filter(|(_, ch)| ch.bare && ch.character == '{')
    {
        let (mut depth, mut commas) = (0_usize, Vec::new());
        for (at, &QuotedChar { character: c, bare }) in chars.iter().enumerate().skip(open) {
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

/// Expands the first bare brace list or sequence, then each word it makes.
///
/// The list is in `chars`. It is `None` once there are more than [`MAX_BRACES`]
/// words, or more than `room` has.
pub(super) fn expand(
    chars: &[QuotedChar],
    found: &mut Vec<String>,
    listed: &mut bool,
    room: &mut Room,
) -> Option<()> {
    if let Some((open, close, group)) = first_group(chars) {
        *listed = true;
        let most = room.words.min(MAX_BRACES);
        let mut each = |piece: &[QuotedChar], found: &mut Vec<String>| {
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
                    let piece: Vec<QuotedChar> = made.chars().map(QuotedChar::quoted).collect();
                    each(&piece, found)?;
                }
            }
        }
        return Some(());
    }
    if found.len() >= MAX_BRACES {
        return None;
    }
    let word: String = chars.iter().map(|ch| ch.character).collect();
    room.take(&word)?;
    found.push(word);
    Some(())
}

/// Returns what the words of `chars` are, past what can be spelled out.
///
/// It goes as far as an option or a path in one can be told. Each element of
/// each list or sequence is alone, with every other list a `*`. A sequence of
/// over [`MAX_BRACES`] numbers is a `*` itself. `None` past `most` words.
pub(super) fn approximate(chars: &[QuotedChar], most: usize) -> Option<Vec<String>> {
    let groups = outer_groups(chars);
    let plain = |from: usize, to: usize| -> String {
        chars
            .get(from..to)
            .unwrap_or_default()
            .iter()
            .map(|ch| ch.character)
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

/// Returns the lists and sequences of `chars` that are not in another.
///
/// It gives where each opens and closes, and its commas, as places in `chars`.
fn outer_groups(chars: &[QuotedChar]) -> Vec<(usize, usize, BraceGroup)> {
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

/// Returns which of `groups` may make nothing: a list with an empty element.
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

/// Returns the elements of the `group` of `chars` between `open` and `close`.
///
/// Each is given as its characters. It is `None` past `most` words.
fn group_elements(
    chars: &[QuotedChar],
    (open, close): (usize, usize),
    group: &BraceGroup,
    most: usize,
) -> Option<Vec<Vec<QuotedChar>>> {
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
                    .map(|word| word.chars().map(QuotedChar::quoted).collect())
                    .collect()
            }
            _ => vec![vec![QuotedChar::quoted('*')]],
        },
    })
}

/// What a brace is: a list or a sequence expression.
///
/// A list comes with where its commas are, a sequence with what its braces hold.
pub(super) enum BraceGroup {
    List(Vec<usize>),
    Sequence(String),
}

/// Returns the first bare brace list or sequence expression.
///
/// A list is a bare `{` that closes with a bare comma between. A sequence
/// expression is `{1..3}`, `{a..c}` or `{1..9..2}`. It gives where it opens,
/// where it closes, and what it is.
pub(super) fn first_group(chars: &[QuotedChar]) -> Option<(usize, usize, BraceGroup)> {
    for (open, _) in chars
        .iter()
        .enumerate()
        .filter(|(_, ch)| ch.bare && ch.character == '{')
    {
        let (mut depth, mut commas) = (0_usize, Vec::new());
        for (at, &QuotedChar { character: c, bare }) in chars.iter().enumerate().skip(open) {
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

/// Returns what is between the braces of a sequence expression, when `inner` is one.
///
/// It must all be bare, with no brace or comma. It holds two integers or two
/// single characters, and an integer step ([`crate::path::sequence`]).
fn sequence_text(inner: &[QuotedChar]) -> Option<String> {
    if inner
        .iter()
        .any(|ch| !ch.bare || matches!(ch.character, '{' | '}' | ','))
    {
        return None;
    }
    let text: String = inner.iter().map(|ch| ch.character).collect();
    crate::path::sequence(&text).then_some(text)
}

/// What a sequence expression is.
///
/// It holds where it starts and ends, by what step, and how wide its numbers
/// are padded. It also holds whether they are numbers (or characters).
struct Sequence {
    start: i128,
    end: i128,
    step: i128,
    width: usize,
    numeric: bool,
}

impl Sequence {
    /// Returns the sequence expression `text` (`1..3`, `a..e`, `01..10..3`).
    ///
    /// `text` is known to be one. It is `None` for a number too big to read.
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

    /// Returns how many words it makes.
    fn count(&self) -> i128 {
        (self.end - self.start).abs() / self.step + 1
    }

    /// Returns the words it makes.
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
