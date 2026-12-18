//! zsh's `extendedglob`: the option, and how a word reads under it.
//!
//! It also holds the reading of a zsh option the line turns on, which `autocd`
//! shares.
//!
//! With the option on, zsh reads `#`, `##`, `^` and `~` in an unquoted word
//! as parts of a pattern:
//! - `x#` is zero or more of `x`;
//! - `x##` is one or more of `x`;
//! - `^x` is anything but `x`;
//! - `x~y` is what `x` matches but `y` does not.
//!
//! So `rm -rf .gi#t` and `rm -rf .g^x` take `.git`, which the same words read
//! as plain names do not.
//!
//! This module reads the units that turn the option on or off, or a zsh
//! started with it. [`crate::unit::Split`] carries it to the units after.
//! The POSIX walker reads each word again under it (see [`meaning`]).
//! `autocd` runs a command that is one word naming a folder as a `cd` to
//! it. It is read on and off the same way (see [`AUTO_CD`]).

use crate::arg::Arg;
use crate::words::dotglob::Turn;
use crate::words::QuotedChar;

/// A zsh option, read wherever the line may turn it on or off.
///
/// It is its name, as zsh spells it with no underscores and in lower case.
/// With it is the letter that stands for it among the flags of `set`,
/// `setopt` and a zsh it starts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ZshOption {
    name: &'static str,
    letter: Option<char>,
    /// The name of bash's option that does the same.
    ///
    /// `shopt -s` and a bash's `-O` turn it on.
    bash: Option<&'static str>,
}

/// Names `extendedglob`, which has no letter.
pub(crate) const EXTENDED_GLOB: ZshOption = ZshOption {
    name: "extendedglob",
    letter: None,
    bash: None,
};

/// Names `autocd`, `-J`, and bash's `shopt -s autocd`.
pub(crate) const AUTO_CD: ZshOption = ZshOption {
    name: "autocd",
    letter: Some('J'),
    bash: Some("autocd"),
};

/// Returns zsh's reading of an option name.
///
/// It is `Some(true)` for the option's name in any case and with any
/// underscores, and `Some(false)` for it with `no` before.
fn named(option: ZshOption, name: &str) -> Option<bool> {
    let name: String = name
        .chars()
        .filter(|c| *c != '_')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if name == option.name {
        Some(true)
    } else if name.strip_prefix("no") == Some(option.name) {
        Some(false)
    } else {
        None
    }
}

/// Whether `flags` hold the option's letter.
///
/// The `flags` are the letters of one word after its `-` or `+`.
fn lettered(option: ZshOption, flags: &str) -> bool {
    option.letter.is_some_and(|letter| flags.contains(letter))
}

/// Returns what the builtin `key` does to the option when run with `args`.
///
/// `Some(true)` turns it on, `Some(false)` off, `None` leaves it. The
/// builtins name it so:
/// - `setopt` and `unsetopt` name it (`extendedglob`, `EXTENDED_GLOB`,
///   `noextendedglob`) or give its letter (`setopt -J`);
/// - `set` and `emulate` name it after `-o` or `+o`, or by its letter
///   (`set -J`).
///
/// On wins when a line names it both ways. A dynamic name, and a `-m` pattern,
/// which may name it, count as on. So does `source` or `.`, whose file the
/// guard cannot read. Bash's `shopt -s` turns on the option of bash's that does
/// the same (see [`shopt`]).
pub(crate) fn change(option: ZshOption, key: &str, args: &[Arg]) -> Option<bool> {
    match key {
        "shopt" => shopt(option, args),
        "setopt" => options(option, args, Turn::On),
        "unsetopt" => options(option, args, Turn::Off),
        "set" => set(option, args),
        // `emulate zsh -o extendedglob`: the pairs before its `-c` script.
        "emulate" => set(option, script_flags(args)),
        "source" | "." => Some(true),
        _ => None,
    }
}

/// Returns the words of `emulate` before its `-c`, alone or in a group (`-Lc`).
///
/// What comes after is the script it runs and that script's words.
fn script_flags(args: &[Arg]) -> &[Arg] {
    let end = args
        .iter()
        .position(|arg| {
            arg.known().is_some_and(|text| {
                text.starts_with('-') && !text.starts_with("--") && text.contains('c')
            })
        })
        .unwrap_or(args.len());
    &args[..end]
}

/// Whether an assignment to zsh's `options` table turns the option on.
///
/// These turn it on:
/// - `options[extendedglob]=on`, where the key is the option's name in any case
///   and with any underscores, or is dynamic. The value is not the one that
///   turns it off.
/// - `options=(…)` or `options+=(…)` that names it or holds a dynamic word.
///
/// `name` is the assignment's name as written, `values` its value's words.
pub(crate) fn assigns(option: ZshOption, name: &str, values: &[Arg]) -> bool {
    if name == "options" {
        return values.iter().any(|value| {
            value
                .known()
                .is_none_or(|word| named(option, word).is_some())
        });
    }
    let Some(key) = name
        .strip_prefix("options[")
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return false;
    };
    let on = if key.contains(['$', '`', '"', '\'', '\\']) {
        None
    } else {
        named(option, key)
    };
    let off = match on {
        Some(true) => "off",
        Some(false) => "on",
        None if key.contains(['$', '`', '"', '\'', '\\']) => "",
        None => return false,
    };
    values
        .first()
        .is_none_or(|value| value.known().is_none_or(|word| word != off))
}

/// Combines both changes, with "on" winning.
fn and(change: Option<bool>, one: bool) -> bool {
    change.unwrap_or(false) || one
}

/// Returns what bash's `shopt` does to the option.
///
/// The answer is `Some(true)` when it sets it (`shopt -s autocd`). It is too
/// when it sets a dynamic name: `shopt -s $o`, and `shopt $f autocd`, whose
/// `$f` may be `-s`. Unsetting it is not read, and neither is a `shopt` that
/// only prints or asks.
fn shopt(option: ZshOption, args: &[Arg]) -> Option<bool> {
    let bash = option.bash?;
    let mut setting = None;
    let mut named = false;
    let mut unknown = false;
    for arg in args {
        match arg.known() {
            Some(flags) if flags.starts_with('-') && flags.len() > 1 => {
                if flags.contains('s') {
                    setting = Some(true);
                }
                if flags.contains('u') {
                    setting = Some(false);
                }
            }
            Some(name) => named |= name == bash,
            None => unknown = true,
        }
    }
    let on = match setting {
        Some(true) => named || unknown,
        Some(false) => false,
        None => unknown,
    };
    on.then_some(true)
}

fn options(option: ZshOption, args: &[Arg], turn: Turn) -> Option<bool> {
    let setting = turn == Turn::On;
    let mut change = None;
    for arg in args {
        let one = match arg.known() {
            Some(flags) if flags.starts_with(['-', '+']) && flags.len() > 1 => {
                if flags.contains('m') {
                    true
                } else if lettered(option, &flags[1..]) {
                    // `setopt +J` turns it off, as `unsetopt -J` does.
                    (flags.starts_with('-')) == setting
                } else {
                    continue;
                }
            }
            Some(name) => match named(option, name) {
                Some(on) => on == setting,
                None => continue,
            },
            None => true,
        };
        change = Some(and(change, one));
    }
    change
}

fn set(option: ZshOption, args: &[Arg]) -> Option<bool> {
    let mut change = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        let Some(sign) = text.chars().next().filter(|sign| matches!(sign, '-' | '+')) else {
            continue;
        };
        if text.len() < 2 || text.starts_with("--") {
            continue;
        }
        if lettered(option, &text[1..]) {
            change = Some(and(change, sign == '-'));
        }
        if !text.contains('o') {
            continue;
        }
        let one = match iter.next().map(Arg::known) {
            Some(Some(name)) => match named(option, name) {
                Some(on) => on == (sign == '-'),
                None => continue,
            },
            Some(None) => true,
            None => continue,
        };
        change = Some(and(change, one));
    }
    change
}

/// Whether a shell's own flags turn the option on when it starts.
///
/// - Zsh's `-o extendedglob`, `--extendedglob`, `--extended-glob`, or its
///   letter (`zsh -J`).
/// - Bash's `-O` and the name of bash's option that does the same
///   (`bash -O autocd`).
///
/// A dynamic name or flag counts as on. Only the flags before the script are
/// read.
pub(crate) fn starts_with(option: ZshOption, args: &[Arg]) -> bool {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            return true;
        };
        if text == "--" || !text.starts_with(['-', '+']) || text.len() < 2 {
            return false;
        }
        let sign = text.chars().next().unwrap_or('-');
        if let Some(long) = text.strip_prefix("--") {
            if named(option, &long.replace('-', "")) == Some(true) {
                return true;
            }
            continue;
        }
        let flags = &text[1..];
        if sign == '-' && lettered(option, flags) {
            return true;
        }
        // bash's `-O` takes a name too, which is bash's own.
        for flag in ['O', 'o'] {
            if !flags.contains(flag) {
                continue;
            }
            match iter.next().map(Arg::known) {
                Some(Some(name)) => {
                    let on = if flag == 'o' {
                        named(option, name) == Some(sign == '-')
                    } else {
                        sign == '-' && option.bash == Some(name)
                    };
                    if on {
                        return true;
                    }
                }
                Some(None) => return true,
                None => {}
            }
        }
    }
    false
}

/// What a word reads as with the option on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExtglobMeaning {
    /// A plain pattern (`*`, `?`, `[…]`) matching every name the word can, or
    /// more.
    Pattern(String),
    /// Two plain patterns that take between them every name the word can.
    ///
    /// One is for the names that start with a dot, and one for the rest. So
    /// `x#.git` is `.git`, and `*.git`.
    Either(String, String),
    /// A pattern no plain one stands for.
    ///
    /// Examples are a leading dot repeated (`.#git` is `git` and `.git`), and a
    /// group (`(a|b)#`).
    Unknown,
}

/// Returns the ranges of `chars` that are one element of a pattern each.
///
/// A bracket expression is one as a whole (`[!.]`, `[[:alpha:]#]`), and
/// anything else is one character. A quoted or escaped `[` opens nothing. It is
/// linear in the word. A run of `[` that never closes does not scan to its end
/// at each one.
fn elements(chars: &[QuotedChar]) -> Vec<(usize, usize)> {
    let closes = closes(chars);
    let mut out = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let end = if chars[at] == QuotedChar::bare('[') {
            bracket_end(chars, &closes, at).unwrap_or(at)
        } else {
            at
        };
        out.push((at, end + 1));
        at = end + 1;
    }
    out
}

/// Returns where the bracket expression that opens at `open` closes.
///
/// A `]` first in it, after a `!` or `^`, is a member. So is `[:alpha:]`
/// inside it. A `/` ends the part, so no bracket goes past one. `None` when
/// nothing closes it, and the `[` is itself. `closes` is [`closes`] of
/// `chars`.
fn bracket_end(chars: &[QuotedChar], closes: &[Option<usize>], open: usize) -> Option<usize> {
    let mut at = open + 1;
    if matches!(
        chars.get(at),
        Some(QuotedChar {
            character: '!' | '^',
            ..
        })
    ) {
        at += 1;
    }
    if matches!(chars.get(at), Some(QuotedChar { character: ']', .. })) {
        at += 1;
    }
    closes.get(at).copied().flatten()
}

/// Returns where a bracket expression from each place in `chars`, and the end,
/// closes.
///
/// It closes at the first `]`, past whole `[:alpha:]`-style elements, before
/// a `/` or the end. The entry is `None` when there is none. The text is read
/// from the end, so each place is read once.
fn closes(chars: &[QuotedChar]) -> Vec<Option<usize>> {
    let len = chars.len();
    // The first `:]` at or after each place.
    let mut class_end = vec![None; len + 1];
    for at in (0..len).rev() {
        class_end[at] = if chars[at].character == ':'
            && chars.get(at + 1).is_some_and(|c| c.character == ']')
        {
            Some(at)
        } else {
            class_end[at + 1]
        };
    }
    let mut closes = vec![None; len + 1];
    for at in (0..len).rev() {
        closes[at] = match chars[at].character {
            ']' => Some(at),
            '/' => None,
            '[' if chars.get(at + 1).is_some_and(|c| c.character == ':') => class_end
                .get(at + 2)
                .copied()
                .flatten()
                .and_then(|close| closes.get(close + 2).copied().flatten()),
            _ => closes[at + 1],
        };
    }
    closes
}

/// Returns how zsh reads a word with `extendedglob` on, as a plain pattern.
///
/// The pattern matches at least every name zsh's own does. `None` when the
/// option changes nothing in the word. Each of `chars`, the word's
/// characters, comes with whether the shell reads it as written: a quoted or
/// escaped one is itself.
///
/// - `x~y` matches what `x` does and `y` does not: the word is read as `x`.
///   A `~` that starts the word is the home directory.
/// - `x#` and `x##` are any number of `x`: read as `*`. When `x` is the dot
///   that starts a name (`.#git`), the pattern can match a hidden name and a
///   name that is not one, which no plain pattern does: [`ExtglobMeaning::Unknown`].
///   A single `#` may be on a plain character that starts a name, or that
///   only such ones come before. It may leave them all out, and a dot after
///   then starts the name. So `x#.git` matches `.git` and `x.git`, and reads
///   as [`ExtglobMeaning::Either`], `.git` and `*.git`. A wildcard or a bracket that
///   starts a name never matches its dot, even repeated (`[x]#.git` is not
///   `.git`). A second such place in the word is [`ExtglobMeaning::Unknown`].
/// - `^x` is any name but `x`, to the end of its part: read as `*`.
/// - A group (`(a|b)`) with any of them is [`ExtglobMeaning::Unknown`].
pub(crate) fn meaning(chars: &[QuotedChar]) -> Option<ExtglobMeaning> {
    meaning_while(chars, EitherReading::Allowed)
}

/// Whether a word may still be read as [`ExtglobMeaning::Either`].
///
/// It may once only, so the word is read at most twice.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EitherReading {
    /// It may.
    Allowed,
    /// It was read so already.
    Spent,
}

/// Reads `chars` as [`meaning`] does, as far as `either` allows.
///
/// `either` says whether the word may still be read as
/// [`ExtglobMeaning::Either`].
fn meaning_while(chars: &[QuotedChar], either: EitherReading) -> Option<ExtglobMeaning> {
    let elements = elements(chars);
    // What a `~` past the first character leaves out is not read.
    let cut = elements.iter().position(|&element| {
        element.0 > 0 && single(chars, element) == Some(QuotedChar::bare('~'))
    });
    let kept = &elements[..cut.unwrap_or(elements.len())];
    let mut word = WordRead::new(chars, kept, either, cut.is_some());
    while word.at < kept.len() {
        let element = kept[word.at];
        word.at += 1;
        if word.element(element).is_err() {
            return Some(ExtglobMeaning::Unknown);
        }
    }
    word.into_meaning()
}

/// Returns the character an element is, when it is one character.
fn single(chars: &[QuotedChar], (start, end): (usize, usize)) -> Option<QuotedChar> {
    (end == start + 1).then(|| chars[start])
}

/// What of the part [`WordRead`] reads can be left out.
#[derive(Clone, Copy)]
struct LeftOut {
    /// Whether what the part holds so far can be left out (`x#`, `x#y#`).
    ///
    /// Then what follows may start the name.
    now: bool,
    /// Says whether `now` holds what came before the part's last element.
    before: bool,
    /// Whether the part's last element is one plain character.
    plain: bool,
}

impl LeftOut {
    /// Adds one more element, `last`, which cannot be left out, to the part.
    fn next(&mut self, last: LastElement) {
        *self = LeftOut {
            now: false,
            before: self.now,
            plain: last == LastElement::Plain,
        };
    }
}

/// What the last element of a part is, for [`LeftOut::next`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum LastElement {
    /// One plain character.
    Plain,
    /// Anything else: a wildcard, a bracket, a group's character.
    Other,
}

/// A word that cannot be read: [`ExtglobMeaning::Unknown`].
struct Unreadable;

/// A word being read element by element, by [`read`].
struct WordRead<'a> {
    /// The word's characters, each with whether it is unquoted.
    chars: &'a [QuotedChar],
    /// The elements read, up to a `~` that cuts the rest.
    kept: &'a [(usize, usize)],
    /// The next element to read in `kept`.
    at: usize,
    /// Whether the word may still be read as [`ExtglobMeaning::Either`].
    either: EitherReading,
    /// Whether anything read changes the word.
    changed: bool,
    /// Whether the word holds a group.
    group: bool,
    /// The reading so far.
    out: String,
    /// Where the part being read starts in `out`.
    part: usize,
    /// Where the part's last element starts in `out`.
    last: Option<usize>,
    /// Whether a `^` has taken the rest of the part.
    negated: bool,
    /// What of the part can be left out.
    open: LeftOut,
    /// Where the part starts in `chars`.
    part_chars: usize,
    /// The reading of the word with the names that start with a dot.
    ///
    /// It is set once the word splits.
    hidden: Option<String>,
}

impl<'a> WordRead<'a> {
    /// Returns a word about to be read, `changed` already when a `~` cut it.
    fn new(
        chars: &'a [QuotedChar],
        kept: &'a [(usize, usize)],
        either: EitherReading,
        changed: bool,
    ) -> Self {
        WordRead {
            chars,
            kept,
            at: 0,
            either,
            changed,
            group: false,
            out: String::with_capacity(chars.len()),
            part: 0,
            last: None,
            negated: false,
            open: LeftOut {
                now: true,
                before: true,
                plain: false,
            },
            part_chars: 0,
            hidden: None,
        }
    }

    /// Reads one element.
    fn element(&mut self, element: (usize, usize)) -> Result<(), Unreadable> {
        let text: String = self.chars[element.0..element.1]
            .iter()
            .map(|ch| ch.character)
            .collect();
        match single(self.chars, element) {
            Some(QuotedChar { character: '/', .. }) => self.new_part(element),
            _ if self.negated => {}
            Some(QuotedChar {
                character: '#',
                bare: true,
            }) => return self.repeat(),
            Some(QuotedChar {
                character: '^',
                bare: true,
            }) => {
                self.changed = true;
                self.negated = true;
                self.open.now = false;
                end_part_with_star(&mut self.out, self.part);
            }
            Some(QuotedChar {
                character: '(' | ')' | '|',
                bare: true,
            }) => {
                self.group = true;
                self.last = Some(self.out.len());
                self.out.push_str(&text);
                self.open.next(LastElement::Other);
            }
            other => {
                self.last = Some(self.out.len());
                self.out.push_str(&text);
                let wild = matches!(
                    other,
                    None | Some(QuotedChar {
                        character: '*' | '?',
                        bare: true
                    })
                );
                self.open.next(if wild {
                    LastElement::Other
                } else {
                    LastElement::Plain
                });
            }
        }
        Ok(())
    }

    /// Starts a new part after the `/` that is `element`.
    fn new_part(&mut self, element: (usize, usize)) {
        self.out.push('/');
        self.part = self.out.len();
        self.last = None;
        self.negated = false;
        self.open.now = true;
        self.part_chars = element.1;
    }

    /// Reads a `#` (or `##`) that repeats the last element.
    fn repeat(&mut self) -> Result<(), Unreadable> {
        self.changed = true;
        let start = self.last.unwrap_or(self.out.len());
        if start == self.part && &self.out[start..] == "." {
            return Err(Unreadable);
        }
        self.out.truncate(start);
        end_part_with_star(&mut self.out, self.part);
        self.last = Some(self.out.len() - 1);
        // `##`
        let twice = self.next_is(|ch| ch == QuotedChar::bare('#'));
        if twice {
            self.at += 1;
        }
        // `x#.git`: the `x` may be left out, and the dot then starts the name.
        self.open.now = !twice && self.open.before && self.open.plain;
        if self.open.now && self.next_is(|ch| ch.character == '.') {
            self.split_at_dot(self.kept[self.at].0)?;
        }
        Ok(())
    }

    /// Whether the next element is one character that `is` holds for.
    fn next_is(&self, is: impl Fn(QuotedChar) -> bool) -> bool {
        self.kept
            .get(self.at)
            .and_then(|&next| single(self.chars, next))
            .is_some_and(is)
    }

    /// Reads the word a second time, with what can be left out left out.
    ///
    /// It reads up to the `dot` that then starts the name.
    fn split_at_dot(&mut self, dot: usize) -> Result<(), Unreadable> {
        if self.either == EitherReading::Spent {
            return Err(Unreadable);
        }
        self.either = EitherReading::Spent;
        // The word with what can be left out left out: its names that start
        // with a dot.
        let text = dotted_names(self.chars, self.part_chars, dot).ok_or(Unreadable)?;
        self.hidden = Some(text);
        Ok(())
    }
}

impl WordRead<'_> {
    /// Returns the reading of the word once every element is read.
    ///
    /// It is read as `out`, with the names that start with a dot read as
    /// `hidden`. It is `None` when nothing in it was `changed`. It is unknown
    /// when it holds a `group`.
    fn into_meaning(self) -> Option<ExtglobMeaning> {
        match (self.changed, self.group, self.hidden) {
            (false, _, _) => None,
            (true, true, _) => Some(ExtglobMeaning::Unknown),
            (true, false, Some(hidden)) => Some(ExtglobMeaning::Either(hidden, self.out)),
            (true, false, None) => Some(ExtglobMeaning::Pattern(self.out)),
        }
    }
}

/// Ends the part of `out` that starts at `part` with a `*`.
///
/// Nothing is added when it already ends with one.
fn end_part_with_star(out: &mut String, part: usize) {
    if !out[part..].ends_with('*') {
        out.push('*');
    }
}

/// Returns the pattern of the names that start with a dot.
///
/// It is the word with what can be left out left out, from `part_chars` to
/// the dot at `dot`. It is `None` when no plain pattern stands for them.
fn dotted_names(chars: &[QuotedChar], part_chars: usize, dot: usize) -> Option<String> {
    let mut rest = chars[..part_chars].to_vec();
    rest.extend_from_slice(&chars[dot..]);
    match meaning_while(&rest, EitherReading::Spent) {
        None => Some(rest.iter().map(|ch| ch.character).collect()),
        Some(ExtglobMeaning::Pattern(text)) => Some(text),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests;
