//! The argument lists of a call that starts a program, held to a count: a
//! call with names of several strings among its words is one list for each
//! choice of one string for each name, each holding every word of the call,
//! so seven names of two strings among thousands of words were 128 lists of
//! thousands of words (1 GB at the length limit). The lists of one call hold
//! at most `MAX_LISTED` arguments and `MAX_LISTED_BYTES` bytes together, as
//! they would end; past it the names that are left are each one word only
//! known when the code runs. Never fewer words, and never a word the code
//! gave taken for safe: every list holds every word of the call.

mod common;

use common::shapes::call;
use common::{arg, shown};
use milo_guards_code::testing;
use milo_guards_code::Language::{self, JavaScript, Python, Ruby};
use milo_guards_code::{Act, MAX_LEN};

/// The bounds, as this file holds them (see `src/lib.rs`).
const MAX_CHOICES: usize = 256;
const MAX_LISTED: usize = 32 * 1024;
const MAX_LISTED_BYTES: usize = 256 * 1024;

/// What an unknown word of a list holds: its source, cut at 60 characters
/// and a mark.
const UNKNOWN_BYTES: usize = 64;

/// The lists the reader finds in `code`, each as its words.
fn programs(language: Language, code: &str, at: &str) -> Vec<Vec<milo_guards_code::Arg>> {
    let (reading, work) = testing::read(language, code);
    assert!(!work.stopped, "{at}: {work:?}");
    reading
        .acts
        .into_iter()
        .filter_map(|act| match act {
            Act::Program(words) => Some(words),
            _ => None,
        })
        .collect()
}

#[test]
fn the_lists_of_a_call_hold_at_most_the_arguments_and_bytes_they_may_together() {
    // Held at every length the bound was measured at, past the reader's own
    // limit (16 KiB).
    testing::lift_length_limit();
    for language in [Python, JavaScript, Ruby] {
        for long in [0, 2_000] {
            for size in [3 * 1024, 16 * 1024, 32 * 1024, testing::MEASURED_LEN] {
                // Seven names of `long` bytes must fit.
                if 7 * long + 512 > size {
                    continue;
                }
                let code = call(language, long, size);
                let at = format!("{language:?}, names of {long} bytes, {size} bytes");
                let lists = programs(language, &code, &at);
                assert!(!lists.is_empty(), "{at}");
                assert!(lists.len() <= MAX_CHOICES, "{at}: {} lists", lists.len());
                let words = lists[0].len();
                // Every list holds every word of the call: none is dropped.
                assert!(lists.iter().all(|list| list.len() == words), "{at}");
                // `rm`, the seven names and the words after them.
                assert!(words > 8, "{at}: {words} words");
                let listed: usize = lists.iter().map(Vec::len).sum();
                assert!(listed <= MAX_LISTED.max(words), "{at}: {listed}");
                let bytes: usize = lists.iter().flatten().map(arg_len).sum();
                assert!(
                    bytes <= MAX_LISTED_BYTES + UNKNOWN_BYTES * words * lists.len(),
                    "{at}: {bytes} bytes"
                );
            }
        }
    }
}

fn arg_len(word: &milo_guards_code::Arg) -> usize {
    word.text().len()
}

#[test]
fn a_call_of_few_words_keeps_a_list_for_each_choice() {
    // The bound is on what the lists hold: seven names of two strings among
    // a few words are the 128 lists, each judged.
    for language in [Python, JavaScript] {
        let code = call(language, 0, 400);
        let lists = programs(language, &code, &format!("{language:?}"));
        assert_eq!(lists.len(), 128, "{language:?}");
        let first: Vec<String> = lists[0].iter().map(arg).collect();
        assert_eq!(first[0], "rm", "{language:?}");
        assert!(
            first[1..8].iter().all(|word| word.starts_with('/')),
            "{first:?}"
        );
    }
}

#[test]
fn names_that_are_not_told_apart_are_words_only_known_when_the_code_runs() {
    // Past the bound the names left are one word each only known when the
    // code runs, never one of their strings taken for the others.
    for language in [Python, JavaScript] {
        let code = call(language, 0, MAX_LEN);
        let at = format!("{language:?}");
        let lists = programs(language, &code, &at);
        assert!(lists.len() < 128, "{at}: {} lists", lists.len());
        assert!(
            lists
                .iter()
                .all(|list| list[1..8].iter().any(|word| word.known().is_none())),
            "{at}"
        );
        let first = shown(&[Act::Program(lists[0].clone())]);
        assert!(first.starts_with("run rm"), "{at}: {first:.80}");
    }
}
