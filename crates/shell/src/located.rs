//! Where in the caller's line each finding is.
//!
//! This is what [`locate`](crate::locate) reads. The walk over the line keeps
//! it only when it is asked for. A finding's range is worked out from it.
//!
//! The walk reads several texts: the line, as its grammar is handed it, and
//! each script and piece of code the line runs. The guard prepares the line
//! before the grammar sees it:
//! - backslash-newlines are joined;
//! - PowerShell's spaces, quotes and dashes are written in ASCII;
//! - a number's letters are put in lower case;
//! - a word that is a variable and a path is put in quotes;
//! - a line break is put at the end of a cmd line.
//!
//! A [`Map`] tells where each byte of such a text is in the caller's line. It
//! is exact where it is the same byte there, and only as a whole where it is
//! not. Each word the walk reads for a program, an argument or a redirect's
//! file is kept as a [`Spot`]. Each unit keeps the spots of its program and
//! its arguments ([`Words`]).
//!
//! A rule that makes a finding about an argument it was handed tells
//! [`crate::detect`] which argument by where it is in memory ([`Ident`]). The
//! finding's range is that argument's word. A finding with no such word is
//! located at the part of the line it was found in ([`Here`]). That part is its
//! command, or the word that holds the script or code it was found in. No word
//! is ever found by what it reads as.
//!
//! None of it is kept when no range is asked for. Then the split's
//! `ranges`, a [`KeptRanges`], holds `None`. The functions `judge`, `effect`
//! and `explain` read the line as before. A finding never depends on it, so
//! `locate` gives `judge`'s findings.

use std::ops::Range;
use std::rc::Rc;

mod map;
mod ranges;
mod resolve;
mod split_ranges;
mod words;

use self::map::Piece;
pub(crate) use self::map::{diffed, verified, Edit, Fit, Map};
pub(crate) use self::ranges::KeptRanges;
#[cfg(feature = "__testing")]
pub(crate) use self::resolve::counted;
pub use self::resolve::Covers;
pub(crate) use self::resolve::{locate, Ident, Origin, Owned};
use self::words::{Cut, Text};
pub(crate) use self::words::{Here, LinePart, Source, Spot, Uncompared, WordKind, Worded};

/// Where the script or code about to be read comes from (see
/// [`Split::launch`]).
///
/// It is a part of one word, from where in its value it starts. Or it is the
/// words of arguments joined by a space.
#[derive(Debug)]
enum From {
    /// The word, and where in its value the script starts.
    At(usize, usize),
    /// Each argument's text, and its word.
    Join(Vec<(String, Option<usize>)>),
}

/// The texts a unit comes from, counted from `level` on.
///
/// The level is the count of texts being read when it was set. A script that
/// the script reads does not come from its words.
#[derive(Debug)]
struct Launcher {
    level: usize,
    from: From,
}

/// What the walk keeps for the ranges of a line's findings.
#[derive(Debug, Default)]
pub(crate) struct FindingRanges {
    /// The length of the caller's line.
    line: usize,
    texts: Vec<Text>,
    /// The parts being read, the innermost last.
    heres: Vec<Here>,
    pub(crate) spots: Vec<Spot>,
    /// In step with [`Split::findings`]: where each was found.
    pub(crate) findings: Vec<Rc<Here>>,
    /// In step with [`Split::unread_findings`].
    pub(crate) unread: Vec<Rc<Here>>,
    launcher: Option<Launcher>,
    /// Each run of units that holds a redirect, with where the redirect is
    /// read.
    ///
    /// The second range is the part of the line the redirect is read in (see
    /// `KeptRanges::hold_redirect`).
    holds: Vec<(Range<usize>, Range<usize>)>,
    /// The work done to locate the line's findings, counted in steps.
    ///
    /// A step is a spot kept, a piece of a map made, or an argument read for
    /// where a script comes from. The test `tests/robust/locate_work.rs` holds
    /// this count to a bound.
    pub(crate) work: usize,
}

impl FindingRanges {
    pub(crate) fn new(line: usize) -> Self {
        Self {
            line,
            ..Self::default()
        }
    }

    /// Returns a fresh one for the same line, for a read of it again.
    pub(crate) fn again(&self) -> Self {
        Self {
            line: self.line,
            work: self.work,
            ..Self::default()
        }
    }

    /// Returns the part being read now: the line, when nothing is.
    fn here(&self) -> Here {
        match self.heres.last() {
            Some(here) => Here {
                range: here.range.clone(),
                kind: here.kind,
                target_range: None,
            },
            None => Here {
                range: 0..self.line,
                kind: WordKind::Line,
                target_range: None,
            },
        }
    }

    fn map(&self) -> Option<&Map> {
        self.texts.last().map(|text| &text.map)
    }

    /// Returns where `text`, handed to a grammar, is.
    ///
    /// - A part of the text being read, by where it is in memory.
    /// - What the unit that runs it gives it (see [`Self::launched`]).
    /// - Or else the whole of the part being read.
    fn map_of(&mut self, text: &str) -> Map {
        let len = text.len();
        let Some(top) = self.texts.last() else {
            return Map::exact(len, 0);
        };
        let address = text.as_ptr() as usize;
        if top.len > 0 && address >= top.address && address + len <= top.address + top.len {
            let map = top.map.slice(address - top.address, len);
            self.work += 1 + map.pieces.len();
            return map;
        }
        if let Some(map) = self.launched(text) {
            return map;
        }
        Map::whole(len, self.here().range)
    }

    /// Returns the map of `text`, a script or code the unit being launched passes on.
    ///
    /// It comes from the words its launcher says it was made of (see
    /// [`From`]). It maps to one of:
    /// - the part of the word, byte for byte, when the word's value is its
    ///   own bytes and the text is that part of it;
    /// - else the word as a whole;
    /// - or each joined word as a whole, and each space between at what is
    ///   between them.
    ///
    /// `None` when no launcher said.
    fn launched(&mut self, text: &str) -> Option<Map> {
        let level = self.texts.len();
        let launcher = self
            .launcher
            .as_ref()
            .filter(|launcher| launcher.level == level)?;
        let len = text.len();
        let spots = &self.spots;
        // A script that is one argument joined to none is that argument's
        // value.
        let from = match &launcher.from {
            From::Join(words) if words.len() == 1 => words[0].1.map(|at| (at, 0)),
            From::At(at, offset) => Some((*at, *offset)),
            From::Join(_) => None,
        };
        let (map, work) = match (from, &launcher.from) {
            (Some((at, offset)), _) => {
                let spot = spots.get(at)?;
                let same = spot.read_as.get(offset..offset + len) == Some(text);
                let map = match spot.value {
                    Some(value) if spot.whole && same => Map::exact(len, value + offset),
                    _ => Map::whole(len, spot.range.clone()),
                };
                // The bytes compared, as many as the script's.
                (map, 1 + len)
            }
            (None, From::At(..)) => return None,
            (None, From::Join(words)) => {
                let held: Option<Vec<&Spot>> =
                    words.iter().map(|(_, at)| spots.get((*at)?)).collect();
                let held = held?;
                let map = if is_joined(words, text) {
                    Map::joined(words, &held)
                } else {
                    let start = held.first().map_or(0, |spot| spot.range.start);
                    let end = held.last().map_or(0, |spot| spot.range.end);
                    Map::whole(len, start..end)
                };
                // The words looked over, and the script's bytes compared.
                (map, 2 * words.len() + len)
            }
        };
        self.work += work;
        Some(map)
    }
}

/// Whether `text` is `words` joined by a space.
fn is_joined(words: &[(String, Option<usize>)], text: &str) -> bool {
    let mut rest = text;
    for (at, (word, _)) in words.iter().enumerate() {
        if at > 0 {
            match rest.strip_prefix(' ') {
                Some(after) => rest = after,
                None => return false,
            }
        }
        match rest.strip_prefix(word.as_str()) {
            Some(after) => rest = after,
            None => return false,
        }
    }
    rest.is_empty()
}

impl Map {
    /// Returns a text made of `words` joined by a space.
    ///
    /// Each word is located as a whole at its word of `spots`. Each space is
    /// located at what is between the two words.
    fn joined(words: &[(String, Option<usize>)], spots: &[&Spot]) -> Self {
        let mut pieces = Vec::new();
        let mut from = 0;
        for (at, ((word, _), spot)) in words.iter().zip(spots).enumerate() {
            let range = &spot.range;
            if at > 0 {
                let before = spots[at - 1].range.end;
                pieces.push(Piece {
                    from,
                    to: from + 1,
                    start: before.min(range.start),
                    end: range.start.max(before),
                    exact: false,
                    respelled: false,
                });
                from += 1;
            }
            if !word.is_empty() {
                pieces.push(Piece {
                    from,
                    to: from + word.len(),
                    start: range.start,
                    end: range.end,
                    exact: false,
                    respelled: false,
                });
            }
            from += word.len();
        }
        let all = spots.first().map_or(0, |spot| spot.range.start)
            ..spots.last().map_or(0, |spot| spot.range.end);
        Self { pieces, all }
    }
}

#[cfg(test)]
mod tests {
    use super::resolve::{held as held_of, within_line};
    use super::words::Words;
    use super::*;
    use crate::unit::Arg;

    #[test]
    fn a_map_places_kept_bytes_exactly_and_edited_ones_whole() {
        // `r\<newline>m -rf ~`, joined into `rm -rf ~`.
        let line = Map::exact(10, 0);
        let joined = line.edited(
            &[Edit {
                old: 1..3,
                new: 1..1,
            }],
            8,
        );
        assert_eq!(joined.locate(0, 2), (0..4, Fit::Ends));
        assert_eq!(joined.locate(3, 6), (5..8, Fit::Exact));
        assert_eq!(joined.locate(7, 8), (9..10, Fit::Exact));
        // A two-byte space written as one.
        let spaced = Map::exact(4, 0).edited(
            &[Edit {
                old: 1..3,
                new: 1..2,
            }],
            3,
        );
        assert_eq!(spaced.locate(0, 3), (0..4, Fit::Ends));
        assert_eq!(spaced.locate(2, 3), (3..4, Fit::Exact));
        // A quote put in front of a word.
        let quoted = Map::exact(2, 0).edited(
            &[
                Edit {
                    old: 0..0,
                    new: 0..1,
                },
                Edit {
                    old: 2..2,
                    new: 3..4,
                },
            ],
            4,
        );
        assert_eq!(quoted.locate(0, 4), (0..2, Fit::Ends));
        assert_eq!(quoted.locate(1, 3), (0..2, Fit::Exact));
    }

    #[test]
    fn a_text_placed_whole_widens_every_range_in_it() {
        let whole = Map::whole(8, 4..20);
        assert_eq!(whole.locate(2, 3), (4..20, Fit::Wide));
        // Even the whole text: no word of it ends where it does in the line.
        assert_eq!(whole.locate(0, 8), (4..20, Fit::Wide));
        assert_eq!(Map::whole(0, 4..20).locate(0, 0), (4..20, Fit::Wide));
        let inner = Map::exact(10, 5).slice(2, 4);
        assert_eq!(inner.locate(0, 4), (7..11, Fit::Exact));
    }

    #[test]
    fn words_joined_are_each_placed_as_a_whole_at_their_word() {
        // `eval rm '~'`: `rm ~`, the `~` from the word `'~'` at 8..11.
        let words = [("rm".to_string(), None), ("~".to_string(), None)];
        let spot = |range: Range<usize>, read_as: &str| Spot {
            range,
            whole: true,
            value: None,
            read_as: read_as.to_string(),
        };
        let (rm, home) = (spot(5..7, "rm"), spot(8..11, "~"));
        let joined = Map::joined(&words, &[&rm, &home]);
        assert_eq!(joined.locate(3, 4), (8..11, Fit::Wide));
        assert_eq!(joined.locate(0, 2), (5..7, Fit::Wide));
        assert_eq!(joined.locate(0, 4), (5..11, Fit::Wide));
    }

    #[test]
    fn each_unit_holds_every_redirect_of_the_runs_it_is_in() {
        // Units 0..4; a group of 1..3 at 10..20, one of 1..2 inside it at
        // 12..15, and a run 2..4 that crosses the first at 18..30.
        let holds = [(1..2, 12..15), (1..3, 10..20), (2..4, 18..30)];
        let (held, work) = held_of(5, &holds);
        assert_eq!(held, [None, Some(10..20), Some(10..30), Some(18..30), None]);
        assert!(work >= 5 + holds.len());
        assert_eq!(held_of(3, &[]), (Vec::new(), 0));
    }

    #[test]
    fn a_text_is_words_joined_only_when_each_is_where_a_space_puts_it() {
        let words = [("rm -rf".to_string(), None), ("~".to_string(), None)];
        assert!(is_joined(&words, "rm -rf ~"));
        assert!(!is_joined(&words, "rm -rf  ~"));
        assert!(!is_joined(&words, "rm -rf ~ x"));
        assert!(!is_joined(&words, "rm -rf"));
    }

    #[test]
    fn a_script_cut_from_an_argument_is_told_by_where_it_is_in_memory() {
        let args = [
            Arg::Known("--eval=rm".to_string()),
            Arg::Known("rm".to_string()),
        ];
        let Some(value) = args[0].known() else {
            unreachable!("a known argument");
        };
        let Uncompared(Some(Cut::Arg { address, byte })) = Source::part(&args[0], &value[7..])
        else {
            unreachable!("a part of the argument");
        };
        assert_eq!((Source::index(address, &args), byte), (Some(0), 7));
        // The same text elsewhere is no part of it.
        assert!(Source::part(&args[0], "rm").0.is_none());
        let Uncompared(Some(Cut::Arg { address, .. })) = Source::arg(&args[1]) else {
            unreachable!("an argument");
        };
        assert_eq!(Source::index(address, &args), Some(1));
        assert_eq!(Source::index(address, &args[..1]), None);
        assert!(Source::joined(&[]).0.is_none());
    }

    #[test]
    fn edits_that_do_not_line_up_place_the_text_whole() {
        let map = Map::exact(4, 0).edited(
            &[Edit {
                old: 2..3,
                new: 1..1,
            }],
            3,
        );
        assert_eq!(map.locate(0, 1), (0..4, Fit::Wide));
    }

    #[test]
    fn a_range_is_held_to_the_line_and_its_characters() {
        let line = "é x";
        assert_eq!(within_line(line, 1..2), 0..2);
        assert_eq!(within_line(line, 3..99), 3..4);
        assert_eq!(within_line(line, 9..99), 4..4);
    }

    #[test]
    fn words_out_of_step_with_the_arguments_are_no_word_of_them() {
        let spot = |read_as: &str| Spot {
            range: 0..1,
            whole: true,
            value: None,
            read_as: read_as.to_string(),
        };
        let spots = [spot("a"), spot("b")];
        let words = Words {
            program: None,
            args: vec![Some(0), Some(1)],
        };
        let args = [Arg::Known("a".to_string()), Arg::Known("b".to_string())];
        assert_eq!(words.of(&args, 1, &spots), Some(1));
        // An argument read again another way, or one taken off.
        let changed = [Arg::Known("a".to_string()), Arg::Known("c".to_string())];
        assert_eq!(words.of(&changed, 1, &spots), None);
        assert_eq!(words.of(&args[..1], 0, &spots), None);
    }
}
