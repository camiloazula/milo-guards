//! Canonical equivalence of names: the same text spelled two ways.
//!
//! An example is `é` as one character, or as `e` and a combining acute
//! accent. APFS and HFS+ open either spelling as the same file. HFS+ keeps the
//! decomposed one on disk. So a name listed from a Mac's disk and a name a
//! caller typed may differ only in it. A protected path, a key or a startup
//! file is matched in either spelling.
//!
//! The tables are Unicode 17.0's, the version the shell guard's tables name.
//! They hold:
//!
//! - every character with a canonical decomposition, but the Hangul
//!   syllables, which decompose by a rule;
//! - its full decomposition;
//! - the canonical combining class of every character that has one.
//!
//! They were made from the Unicode Character Database's `UnicodeData.txt`,
//! through the decompositions and combining classes Python 3.15's
//! `unicodedata` holds. The tests below hold them to the properties a
//! decomposition has.

mod classes;
mod decomposed;
mod decompositions;

use classes::CLASSES;
use decomposed::DECOMPOSED;
use decompositions::DECOMPOSITIONS;

// The Hangul syllable composition constants, named as the Unicode standard
// names them (section 3.12). A syllable is `S_BASE` plus an index. The index
// is made of a leading consonant (`L`), a vowel (`V`) and an optional
// trailing consonant (`T`) of the jamo blocks.

/// The first Hangul syllable.
const S_BASE: u32 = 0xAC00;
/// The first leading consonant jamo.
const L_BASE: u32 = 0x1100;
/// The first vowel jamo.
const V_BASE: u32 = 0x1161;
/// The code point before the first trailing consonant jamo.
///
/// So the trailing consonant of index 1 is the first.
const T_BASE: u32 = 0x11A7;
/// How many trailing consonants a syllable can have, with none counted.
const T_COUNT: u32 = 28;
/// How many vowels there are.
const V_COUNT: u32 = 21;
/// How many syllables share one leading consonant.
const N_COUNT: u32 = V_COUNT * T_COUNT;
/// How many leading consonants there are.
const L_COUNT: u32 = 19;
/// How many Hangul syllables there are.
const S_COUNT: u32 = L_COUNT * N_COUNT;

/// Returns the canonical combining class of `c`.
///
/// It is 0 for a character that is not a combining mark.
fn combining_class(c: char) -> u8 {
    CLASSES
        .binary_search_by(|&(from, to, _)| {
            if to < c {
                std::cmp::Ordering::Less
            } else if from > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .map_or(0, |at| CLASSES[at].2)
}

/// Returns the canonical decomposition of `name` (Unicode's NFD).
///
/// Each character that has one is replaced by it, and a Hangul syllable by
/// its jamo. Each run of combining marks is put in canonical order. Two names
/// are canonically the same when their decompositions are equal.
pub(crate) fn decomposed(name: &str) -> Vec<char> {
    let mut out: Vec<char> = Vec::with_capacity(name.len());
    for c in name.chars() {
        let code = u32::from(c);
        if (S_BASE..S_BASE + S_COUNT).contains(&code) {
            let syllable = code - S_BASE;
            let trailing = syllable % T_COUNT;
            let jamo = [
                Some(L_BASE + syllable / N_COUNT),
                Some(V_BASE + (syllable % N_COUNT) / T_COUNT),
                (trailing != 0).then_some(T_BASE + trailing),
            ];
            out.extend(jamo.into_iter().flatten().filter_map(char::from_u32));
        } else if let Ok(at) = DECOMPOSED.binary_search(&c) {
            out.extend(DECOMPOSITIONS[at].chars());
        } else {
            out.push(c);
        }
    }
    let mut start = 0;
    while start < out.len() {
        if combining_class(out[start]) == 0 {
            start += 1;
            continue;
        }
        let end = out[start..]
            .iter()
            .position(|&c| combining_class(c) == 0)
            .map_or(out.len(), |len| start + len);
        out[start..end].sort_by_key(|&c| combining_class(c));
        start = end;
    }
    out
}

/// Returns `name` decomposed ([`decomposed`]), with its combining marks dropped.
///
/// These are the letters a pattern's `?` or class picks one by one, whichever
/// spelling the disk keeps (`caf?` picks `café` written either way). Names that
/// differ only in their marks are the same here. So it is used only where
/// matching too much fails closed.
pub(crate) fn without_marks(name: &str) -> String {
    decomposed(name)
        .into_iter()
        .filter(|&c| combining_class(c) == 0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_in_order_and_whole() {
        assert!(DECOMPOSED.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(CLASSES
            .windows(2)
            .all(|pair| pair[0].1 < pair[1].0 && pair[0].0 <= pair[0].1));
        assert!(CLASSES
            .iter()
            .all(|&(from, to, class)| from <= to && class > 0));
        for (c, decomposition) in DECOMPOSED.iter().zip(DECOMPOSITIONS) {
            // A decomposition is another text, and fully decomposed already:
            // none of its characters decomposes again.
            assert_ne!(decomposition, c.to_string(), "{c:?}");
            assert!(
                decomposition
                    .chars()
                    .all(|part| DECOMPOSED.binary_search(&part).is_err()),
                "{c:?}"
            );
            assert_eq!(
                decomposed(decomposition),
                decomposition.chars().collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn spellings_that_are_canonically_the_same_decompose_the_same() {
        for (one, other) in [
            ("caf\u{e9}", "cafe\u{301}"),
            ("\u{c5}", "\u{212b}"),
            ("\u{c5}", "A\u{30a}"),
            ("\u{1e69}", "s\u{323}\u{307}"),
            ("\u{1e69}", "s\u{307}\u{323}"),
            ("\u{d55c}", "\u{1112}\u{1161}\u{11ab}"),
            ("\u{ac00}", "\u{1100}\u{1161}"),
            ("\u{3060}", "\u{305f}\u{3099}"),
            ("\u{f1}o", "n\u{303}o"),
        ] {
            assert_eq!(decomposed(one), decomposed(other), "{one:?} {other:?}");
        }
        for (one, other) in [
            ("caf\u{e9}", "cafe"),
            ("cafe\u{301}", "cafe\u{300}"),
            ("\u{fb01}", "fi"),
            ("\u{2126}", "\u{3a9}\u{301}"),
        ] {
            assert_ne!(decomposed(one), decomposed(other), "{one:?} {other:?}");
        }
        assert_eq!(decomposed("plain"), "plain".chars().collect::<Vec<_>>());
    }

    #[test]
    fn without_marks_keeps_the_letters_of_either_spelling() {
        assert_eq!(without_marks("caf\u{e9}"), "cafe");
        assert_eq!(without_marks("cafe\u{301}"), "cafe");
        assert_eq!(without_marks("\u{1e69}x"), "sx");
        assert_eq!(without_marks("\u{d55c}"), "\u{1112}\u{1161}\u{11ab}");
    }

    #[test]
    fn a_range_of_marks_holds_its_first_and_its_last_character() {
        for (from, to, class_of) in CLASSES {
            assert_eq!(combining_class(from), class_of, "{from:?}");
            assert_eq!(combining_class(to), class_of, "{to:?}");
        }
        assert_eq!(combining_class('a'), 0);
        assert_eq!(combining_class('\u{1e94b}'), 0);
    }

    #[test]
    fn a_hangul_syllable_is_its_lead_vowel_and_trail() {
        for (syllable, jamo) in [
            ("\u{ac00}", "\u{1100}\u{1161}"),
            ("\u{b0b4}", "\u{1102}\u{1162}"),
            ("\u{adc0}", "\u{1100}\u{1171}"),
            ("\u{d55c}", "\u{1112}\u{1161}\u{11ab}"),
            ("\u{d7a3}", "\u{1112}\u{1175}\u{11c2}"),
        ] {
            assert_eq!(
                decomposed(syllable),
                jamo.chars().collect::<Vec<_>>(),
                "{syllable:?}"
            );
        }
    }
}
