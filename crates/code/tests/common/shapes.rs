//! The shapes of code that cost most at the length limit, as the review of
//! `MAX_LEN` found them, which the timing, the memory and the counts of the
//! reader's tests read at the same lengths: a chain of calls named again
//! from each link, a long name read thousands of times, and a call that
//! starts a program with names of several strings among thousands of words,
//! and a name set to a long value read through member chains on each line
//! (the shape that sets the limit at 16 KiB, camiloazula/milo-guards#402).

#![allow(dead_code, unreachable_pub)]

use milo_guards_code::Language::{self, JavaScript, Python, Ruby};

/// `unit` repeated between `head` and `tail` to fill `size` bytes.
pub fn fit(head: &str, unit: &str, tail: &str, size: usize) -> String {
    let count = size.saturating_sub(head.len() + tail.len()) / unit.len();
    format!("{head}{}{tail}", unit.repeat(count))
}

/// Seven names that are each set to two strings (the second `long` bytes
/// longer), then a call that starts a program with all seven among its words
/// and the name `b0` repeated to fill `size` bytes.
pub fn call(language: Language, long: usize, size: usize) -> String {
    let big = "x".repeat(long);
    let sets: String = (0..7)
        .map(|i| match language {
            JavaScript => format!("var a{i} = '/p';\na{i} = '/q{big}';\n"),
            _ => format!("a{i} = '/p'\na{i} = '/q{big}'\n"),
        })
        .collect();
    let names = (0..7)
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    match language {
        JavaScript => fit(
            &format!("var b0 = '/x';\n{sets}require('child_process').spawnSync('rm', [{names}, "),
            "b0, ",
            "]);\n",
            size,
        ),
        Ruby => fit(
            &format!("b0 = '/x'\n{sets}system('rm', {names}, "),
            "b0, ",
            "b0)\n",
            size,
        ),
        Python => fit(
            &format!("b0 = '/x'\n{sets}import subprocess\nsubprocess.run(['rm', {names}, "),
            "b0, ",
            "])\n",
            size,
        ),
    }
}

/// The costly shapes of the review at `size` bytes: `(what, language,
/// code)`.
pub fn costly(size: usize) -> Vec<(String, Language, String)> {
    let args = ".b(a,a,a,a,a,a,a,a,a,a)";
    let mut shapes = vec![
        (
            "a chain of calls with arguments".to_string(),
            JavaScript,
            fit("x = a", args, ";\n", size),
        ),
        (
            "a chain of calls with arguments".to_string(),
            Python,
            fit("x = a", args, "\n", size),
        ),
        (
            "a chain of calls".to_string(),
            JavaScript,
            fit("x", "()", "", size),
        ),
    ];
    for (language, set, read) in [(Python, "x = ", "x\n"), (JavaScript, "x = ", "x;")] {
        shapes.push((
            "a long name read many times".to_string(),
            language,
            fit(&format!("{set}{}\n", "a".repeat(size / 2)), read, "", size),
        ));
    }
    // A name set to a value of 0.45 of the size, then member chains of 300
    // links on that name, on each line.
    let chain = ".b".repeat(300);
    for (language, set, end) in [(Python, "x = ", "\n"), (JavaScript, "var x = ", ";\n")] {
        shapes.push((
            "a long name read through member chains".to_string(),
            language,
            fit(
                &format!("{set}{}{end}", "a".repeat(size * 45 / 100)),
                &format!("x{chain}{end}"),
                "",
                size,
            ),
        ));
    }
    for language in [Python, JavaScript] {
        shapes.push((
            "names of several strings among many words".to_string(),
            language,
            call(language, 0, size),
        ));
        shapes.push((
            "long names of several strings among many words".to_string(),
            language,
            // Seven names of this many bytes each must fit the size.
            call(language, 3_000.min(size / 8), size),
        ));
    }
    shapes
}
