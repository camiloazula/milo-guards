//! Timing of `find` expressions, wildcard classes, and many flags and words.
//!
//! Nested codes, named secrets and many pipelines are timed too.

use crate::cmd_lines::no_slower_than;
use crate::common::lines::{distinct_folders, Shape, FIND_EXPRESSIONS};
use crate::common::{filled, head, posix, under};
use crate::long_lines::fit;
use crate::noise::paths_for;
use crate::{assert_linear, serial, took, Grown};
use milo_guards_shell::{Protected, Secret, Shell};
use std::fmt::Write as _;
use std::time::Duration;

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn find_expressions_are_read_in_linear_time() {
    let _serial = serial();
    // A `find` expression is read for `.git` and its entries below each folder
    // searched.
    //
    // Its name and path patterns are asked of every name `.git` holds. A path
    // pattern is asked again for each folder.
    let paths = posix();
    for (what, line) in FIND_EXPRESSIONS {
        assert_linear(what, Shell::Posix, &paths, line);
    }
}

/// Returns `unit` repeated between `head` and `tail`, to at most `size` bytes.
///
/// `head` and `tail` hold the characters past ASCII `here` writes.
pub(crate) fn repeated(head: &str, unit: &str, tail: &str, size: usize) -> String {
    let count = size.saturating_sub(head.len() + tail.len()) / unit.len();
    format!("{head}{}{tail}", unit.repeat(count))
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn characters_a_library_may_class_are_read_in_linear_time() {
    let _serial = serial();
    // The grammar is handed none of them, and the text is read once for the
    // places a scanner asks about, however its quotes, substitutions and
    // here-documents nest.
    let paths = posix();
    // Each row: a head, the unit repeated and a tail.
    let rows = [
        ("words past ASCII", "ls ", "caf\u{e9} ", ""),
        ("letters past ASCII", "ls ", "a\u{3b1}\u{65e5} ", ""),
        (
            "quoted text past ASCII",
            "echo \"",
            "caf\u{e9} \u{3000}",
            "\"",
        ),
        (
            "a here-document of lines that start with one",
            "cat <<EOF\n",
            "\u{e9}x\n",
            "EOF",
        ),
        (
            "a quoted here-document of such lines",
            "cat <<'EOF'\n",
            "\u{3000}x\n",
            "EOF",
        ),
        (
            "a here-document of substitutions",
            "cat <<EOF\n",
            "$(ls \u{e9})\n",
            "EOF",
        ),
    ];
    for (what, head, unit, tail) in rows {
        assert_linear(what, Shell::Posix, &paths, |size| {
            repeated(head, unit, tail, size)
        });
    }
    // Quotes and substitutions nested, one character at each level, cost no
    // more than the same line in ASCII.
    for depth in [4, 8, 40] {
        let nested = |character: &str| {
            let mut line = String::new();
            for _ in 0..depth {
                let _ = write!(line, "echo \"{character}$(");
            }
            let _ = write!(line, "ls {character}");
            line.push_str(&")\"".repeat(depth));
            line
        };
        let (ascii, wide) = (
            took(&nested("a"), Shell::Posix, &paths),
            took(&nested("\u{e9}"), Shell::Posix, &paths),
        );
        assert!(
            no_slower_than(
                &format!("{depth} levels of quotes and substitutions"),
                wide,
                ascii,
                3,
                Duration::from_millis(5)
            )
            .is_ok(),
            "{depth} levels: {wide:?}, in ASCII {ascii:?}"
        );
    }
}

/// Returns distinct words, each `/a` and a number, of at most `size` bytes in all.
pub(crate) fn distinct_words(size: usize) -> String {
    let mut words = String::new();
    let mut at = 0;
    loop {
        let word = format!(" /a{at}");
        if words.len() + word.len() > size {
            return words;
        }
        words.push_str(&word);
        at += 1;
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_shell_given_many_flags_and_words_is_read_in_linear_time() {
    let _serial = serial();
    // A cluster of letters, known or not, a run of options and many distinct
    // words after them: each is read once, whatever the shell's table says.
    let paths = posix();
    let shapes: [(&str, Grown); 9] = [
        (
            "sh -c -EEE… x",
            Box::new(|size| format!("sh -c -{} x", "E".repeat(size.saturating_sub(9)))),
        ),
        (
            "sh -c -ZZZ… x",
            Box::new(|size| format!("sh -c -{} x", "Z".repeat(size.saturating_sub(9)))),
        ),
        (
            "sh -c -E /a0 /a1 …",
            Box::new(|size| format!("sh -c -E{}", distinct_words(size.saturating_sub(8)))),
        ),
        (
            "sh -c -Z /a0 /a1 …",
            Box::new(|size| format!("sh -c -Z{}", distinct_words(size.saturating_sub(8)))),
        ),
        (
            "sh -c -E -E -E … x",
            Box::new(|size| format!("sh -c {}x", "-E ".repeat(size.saturating_sub(8) / 3))),
        ),
        (
            "fish -c a -c a … x",
            Box::new(|size| format!("fish {}x", "-c a ".repeat(size.saturating_sub(7) / 5))),
        ),
        (
            "fish -C a -C a … x",
            Box::new(|size| format!("fish {}x", "-C a ".repeat(size.saturating_sub(7) / 5))),
        ),
        (
            "tcsh -c a -c a … x",
            Box::new(|size| format!("tcsh {}x", "-c a ".repeat(size.saturating_sub(7) / 5))),
        ),
        (
            "bash -rcfile a -rcfile a … x",
            Box::new(|size| format!("bash {}x", "-rcfile a ".repeat(size.saturating_sub(7) / 10))),
        ),
    ];
    for (what, line) in &shapes {
        assert_linear(what, Shell::Posix, &paths, line);
    }
}

/// Returns `word` in double quotes, so that a shell given it reads it back.
pub(crate) fn double_quoted(word: &str) -> String {
    let mut quoted = String::from("\"");
    for c in word.chars() {
        if matches!(c, '\\' | '"' | '$' | '`') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// Returns `program` given `fan` codes (`-c`), nested `depth` levels deep.
///
/// Each code is a `program` given `fan` codes, in the quotes of its level.
pub(crate) fn nested_codes(program: &str, fan: usize, depth: usize) -> String {
    let mut code = "true".to_string();
    for _ in 0..depth {
        let mut line = program.to_string();
        for _ in 0..fan {
            line.push_str(" -c ");
            line.push_str(&double_quoted(&code));
        }
        code = line;
    }
    code
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn codes_of_a_shell_nested_in_codes_cost_no_more_than_tcsh_reads() {
    let _serial = serial();
    // tcsh reads each code once, and fish reads them as one script and each on
    // its own besides.
    //
    // Nested, fish's reading costs twice as much at each level. So a line that
    // gives fish more than 16 commands in all, nested ones too, is not read
    // (`MAX_FISH_CODES`). Without that count, a 46 KB line of three levels of
    // fourteen takes five times as long as tcsh's. Four levels of six take
    // seven times as long.
    let paths = posix();
    for (fan, depth) in [(14, 3), (6, 4), (2, 3), (4, 2)] {
        let (fish, tcsh) = (
            nested_codes("fish", fan, depth),
            nested_codes("tcsh", fan, depth),
        );
        assert!(fish.len() <= 64 * 1024, "{fan} codes, {depth} levels");
        let (fish, tcsh) = (
            took(&fish, Shell::Posix, &paths),
            took(&tcsh, Shell::Posix, &paths),
        );
        assert!(
            fish <= tcsh * 2 + Duration::from_millis(5),
            "{fan} codes in {depth} levels: fish {fish:?}, tcsh {tcsh:?}"
        );
    }
    // One `-C` code that fills the line is read once, as a `-c` one is. It must
    // not be read three times: joined, alone, and as a command the line names.
    let big = format!("'echo {}'", "a; ".repeat(60_000 / 3));
    let (init, command) = (
        took(&format!("fish -C {big}"), Shell::Posix, &paths),
        took(&format!("fish -c {big}"), Shell::Posix, &paths),
    );
    assert!(
        init <= command * 3 / 2 + Duration::from_millis(5),
        "fish -C {init:?}, fish -c {command:?}"
    );
    // At the cap: sixteen codes that fill the line are read once alone and
    // once joined, two readings of the line, and one more is not read.
    let code = |size: usize| format!("echo {}", "a; ".repeat(size / 3));
    for (codes, most) in [(16, 3), (17, 1)] {
        let line = |program: &str| {
            let mut line = program.to_string();
            for _ in 0..codes {
                let _ = write!(line, " -c '{}'", code(3_700));
            }
            line
        };
        let (fish, tcsh) = (line("fish"), line("tcsh"));
        assert!(fish.len() <= 64 * 1024, "{codes} codes");
        let (fish, tcsh) = (
            took(&fish, Shell::Posix, &paths),
            took(&tcsh, Shell::Posix, &paths),
        );
        assert!(
            fish <= tcsh * most + Duration::from_millis(5),
            "{codes} codes: fish {fish:?}, tcsh {tcsh:?}"
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn lines_over_named_secrets_are_read_in_linear_time() {
    let _serial = serial();
    // With a secret named in the workspace, no plain name there is skipped
    // unread.
    //
    // Each is looked up among the named paths, and each pattern is matched
    // against them. That happens from the line's folder, and from one that a
    // `cd` the guard cannot follow moved to.
    let paths = posix().with_secrets((0..51).map(|at| {
        Secret::file(
            format!("/home/me/work/repo/deploy{at}/token.json"),
            "the deploy token",
        )
    }));
    let shapes: [Shape; 4] = [
        ("plain names", |size| {
            filled("cat src/a.rs b.txt; ", size, 20)
        }),
        ("patterns", |size| {
            filled("cat src/*.rs d*/t*.json; ", size, 25)
        }),
        ("patterns sent", |size| {
            filled("scp d*/t*.json h:; ", size, 19)
        }),
        ("names after an unknown cd", |size| {
            format!("cd \"$x\" && {}", filled("cat token.json d*/x; ", size, 21))
        }),
    ];
    for (what, line) in shapes {
        assert_linear(what, Shell::Posix, &paths, line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn find_name_tests_over_protected_files_are_read_in_linear_time() {
    let _serial = serial();
    // A `find -delete` walks its expression again for the name of each
    // protected file below the folder it searches.
    //
    // That happens once for each unit, and for each name test of a long chain,
    // for each name.
    let paths = posix().with_protected((0..51).map(|at| {
        Protected::file(
            format!("/home/me/work/repo/.agent/rules{at}.md"),
            "the agent's rules",
        )
    }));
    let shapes: [Shape; 3] = [
        ("repeated searches", |size| {
            filled("find . -name '*.log' -delete; ", size, 20)
        }),
        ("names joined by -o", |size| {
            format!("find . {}-delete", filled("-name '*.log' -o ", size, 20))
        }),
        ("negated brackets joined by -o", |size| {
            format!("find . {}-delete", filled("-name '[!R]x' -o ", size, 20))
        }),
    ];
    for (what, line) in shapes {
        assert_linear(what, Shell::Posix, &paths, line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn lines_of_many_short_pipelines_stay_within_a_quarter_of_a_second() {
    let _serial = serial();
    // Lines of pipelines that each stay under the count of one pipeline, but
    // add up to more than a line is read for.
    //
    // The counts are `MAX_PIPES` and `MAX_LINE_PIPES` in `pre_parse_limits.rs`.
    // Unstopped, such a line takes just over a quarter of a second at the
    // length limit: 0.29 and 0.27 s. The grammar takes about twice as long over
    // a stage as over a command. So does the same in a script the line runs
    // (`bash -c '…'`). They are stopped before the parse and take a
    // millisecond. The bound is the bar of a quarter of a second.
    //
    // The rows just under the count take most of the bar, as any line of 32,000
    // commands does. So they are held to how their time grows instead, in the
    // table of
    // `shapes_that_stalled_a_grammar_or_a_rule_are_read_in_linear_time`.
    //
    // PowerShell's pipelines are held there too, since they are not counted.
    // Its grammar takes no longer over a pipeline that ends in an error than
    // over one that ends well. For example, `echo a|` repeated takes 0.08 to
    // 0.14 s. The line `a;)` repeated, which PowerShell's recoveries stop, is
    // held to the bar.
    const BAR: Duration = Duration::from_millis(250);
    let long = |part: String, head: &str, shell: Shell| (shell, fit(&part, head, "", 64 * 1024));
    let rows = [
        long(format!("{}a;", "a|".repeat(300)), "echo ", Shell::Posix),
        long(format!("{}a&", "a|".repeat(20)), "", Shell::Posix),
        long(format!("{}a;", "a|".repeat(300)), "", Shell::Posix),
        long(
            format!("bash -c '{}a;'; ", "a|".repeat(300)),
            "",
            Shell::Posix,
        ),
        long("a;)".to_string(), "", Shell::PowerShell),
        // The lines of a here-document's body that start with a backslash
        // are code to the grammar, each a pipeline of its own: 2 to 5 s.
        (
            Shell::Posix,
            fit("\\a|a|a\n", "cat <<'EOF'\n", "EOF", 64 * 1024),
        ),
    ];
    for (shell, line) in rows {
        let took = took(&line, shell, &paths_for(shell));
        assert!(
            under(&format!("{shell:?} {}", head(&line)), took, BAR),
            "{took:?} for {:?}",
            head(&line)
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn find_path_tests_over_many_folders_are_read_in_time() {
    let _serial = serial();
    // Each of these short lines asks a path pattern of every name `.git` holds.
    //
    // It asks it for each folder searched and each way it spells `.git`.
    // Uncounted, that work takes seconds. Counted, they take milliseconds, and
    // the bound leaves room for a slower machine.
    const LIMIT: Duration = Duration::from_millis(250);
    let paths = posix();
    let live = |pairs: usize| "*?".repeat(pairs);
    let lines = [
        format!(
            "find {}-ipath '{}[Z]' -delete",
            ".// ".repeat(250),
            live(120)
        ),
        format!(
            "find {}-ipath '{}[Z]' -delete",
            distinct_folders(250),
            live(120)
        ),
        format!("find {}-ipath '{}' -delete", ".// ".repeat(120), live(250)),
        format!("find {}-ipath '{}' -delete", ".// ".repeat(30), live(1000)),
        // Just inside the work allowed, and just past it.
        format!("find .// -ipath '{}[Z]' -delete", live(260)),
        format!("find .// -ipath '{}[Z]' -delete", live(280)),
        format!("find . -path '{}' -delete", live(2000)),
    ];
    for line in lines {
        let took = took(&line, Shell::Posix, &paths);
        assert!(
            under(&head(&line), took, LIMIT),
            "{took:?} for {:?}",
            &line[..40]
        );
    }
}
