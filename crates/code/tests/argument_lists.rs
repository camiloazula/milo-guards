//! The argument lists of a call that starts a program, held to a count: a
//! call with names of several strings among its words is one list for each
//! choice of one string for each name, each holding every word of the call,
//! so seven names of two strings among thousands of words were 128 lists of
//! thousands of words (1 GB at the length limit). The lists of one call hold
//! at most `MAX_LISTED` arguments and `MAX_LISTED_BYTES` bytes together, as
//! they would end; past it the names that are left are each one word only
//! known when the code runs. Never fewer words, and never a word the code
//! gave taken for safe: every list holds every word of the call.
//!
//! The lists of many calls are held together: the bytes of every list a
//! reading builds, each word counting at least `LISTED_WORD`, are spent from
//! its budget (`LISTED_BYTES` for each byte of the code and `LISTED_BASE`),
//! and past it the reading stops and the code is not read. Many calls of four
//! names of two strings of 4 KB were 4,900 lists of 15 KB, which the shell
//! guard judged in a third of a second.

mod common;

use common::shapes::{call, long_calls};
use common::{arg, shown};
use milo_guards_code::testing;
use milo_guards_code::Language::{self, JavaScript, Python, Ruby};
use milo_guards_code::{Act, MAX_LEN};

/// The bounds, as this file holds them (see `src/lib.rs`).
const MAX_CHOICES: usize = 256;
const MAX_LISTED: usize = 32 * 1024;
const MAX_LISTED_BYTES: usize = 256 * 1024;

/// The budget of the lists the reader builds for all the calls of a piece of
/// code, as this file holds it (see `src/unit.rs`).
const LISTED_BYTES: usize = 16;
const LISTED_WORD: usize = 8;
const LISTED_BASE: usize = 256 * 1024;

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

/// How many bytes a reading's lists count for, as the budget counts them.
fn counted(lists: &[Vec<milo_guards_code::Arg>]) -> usize {
    lists
        .iter()
        .flatten()
        .map(|word| word.text().len().max(LISTED_WORD))
        .sum()
}

#[test]
fn many_calls_with_names_of_two_long_strings_are_stopped_by_the_bytes_of_their_lists() {
    testing::lift_length_limit();
    for language in [Python, JavaScript] {
        for size in [
            3 * 1024,
            8 * 1024,
            16 * 1024,
            32 * 1024,
            testing::MEASURED_LEN,
        ] {
            let code = long_calls(language, size);
            let at = format!("{language:?}, {size} bytes");
            let (reading, work) = testing::read(language, &code);
            let allowed = size * LISTED_BYTES + LISTED_BASE;
            // Stopped: the lists of the calls went past what the code may
            // build, by one call at the most (16 lists of 15 KB).
            assert!(work.stopped, "{at}: {work:?}");
            assert!(work.listed > allowed, "{at}: {work:?}");
            assert!(work.listed <= allowed + LISTED_BASE, "{at}: {work:?}");
            // The reading says the code was not read, and it keeps the
            // programs it found before: the lists it built, and no more.
            assert!(
                reading.acts.iter().any(|act| matches!(act, Act::Unread(_))),
                "{at}: no `Unread`"
            );
            let lists: Vec<_> = reading
                .acts
                .iter()
                .filter_map(|act| match act {
                    Act::Program(words) => Some(words.clone()),
                    _ => None,
                })
                .collect();
            assert!(lists.len() >= 16, "{at}: {} lists", lists.len());
            assert_eq!(counted(&lists), work.listed, "{at}");
            assert!(counted(&lists) <= allowed + LISTED_BASE, "{at}");
        }
    }
}

#[test]
fn a_call_alone_is_built_whole_and_calls_of_short_words_are_all_read() {
    testing::lift_length_limit();
    for language in [Python, JavaScript] {
        // One call of four names of two long strings, 16 lists of 15 KB,
        // is within the base of the budget at every length.
        let one = long_calls(language, 3 * 1024);
        let calls = one.matches("rm").count();
        assert!(calls > 1, "{language:?}");
        let first = match language {
            JavaScript => one.replacen("r('rm', [a0, a1, a2, a3]);\n", "", calls - 1),
            _ => one.replacen("r(['rm', a0, a1, a2, a3])\n", "", calls - 1),
        };
        let at = format!("{language:?}, one call");
        let lists = programs(language, &first, &at);
        assert_eq!(lists.len(), 16, "{at}");
        // Many calls with names of two short strings, as many as a file
        // of 16 KiB holds, are all read, none stopped.
        let sets = match language {
            JavaScript => "var r = require('child_process').spawnSync;\nvar a = '/p';\na = '/q';\nvar b = '/r';\nb = '/s';\n".to_string(),
            _ => "import subprocess\nr = subprocess.run\na = '/p'\na = '/q'\nb = '/r'\nb = '/s'\n".to_string(),
        };
        let call = match language {
            JavaScript => "r('rm', ['-r', a, b]);\n",
            _ => "r(['rm', '-r', a, b])\n",
        };
        let code = common::shapes::fit(&sets, call, "", MAX_LEN);
        let at = format!("{language:?}, calls of short words");
        let (reading, work) = testing::read(language, &code);
        assert!(!work.stopped, "{at}: {work:?}");
        // A list for each choice of the two names, and for every call
        // (the names are read as strings for the first calls, and as words
        // only known when the code runs past `MAX_EXPANDED`).
        let calls = code.matches("rm").count();
        assert!(calls > 300, "{at}: {calls}");
        let lists = reading
            .acts
            .iter()
            .filter(|act| matches!(act, Act::Program(_)))
            .count();
        assert!(
            lists >= calls + 3 * 200,
            "{at}: {lists} lists, {calls} calls"
        );
        assert!(work.listed < MAX_LEN * LISTED_BYTES, "{at}: {work:?}");
    }
}
