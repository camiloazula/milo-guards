//! The work judging code costs, held to a count, not to the clock.
//!
//! The counts are:
//! - how many times an act is judged;
//! - how many moves the places the code is judged from are built of;
//! - how many bytes of paths are joined;
//! - the work of the parses the guard asks of the code reader, for code it
//!   stops on.
//!
//! A count is the same on every machine, so this runs in every build. It reads
//! the counts through the crate's `__testing` feature, and the reader's counts
//! through the reader's. Only their own tests turn those features on.

use milo_guards_code::{MAX_DEPTH, MAX_TREE_DEPTH};
use milo_guards_core::testing::posix;
use milo_guards_script::testing::{work, MAX_ACT_BYTES, MAX_JOINED, MAX_PLACES};
use milo_guards_script::{Language, Rule, MAX_LEN};

/// The most times one act is judged.
///
/// An act is judged from each place, and from each folder a move that may have
/// failed left the code in there.
const PER_ACT: usize = MAX_PLACES * (MAX_PLACES + 1);

/// The most bytes of code run inside code that the guard reads.
const MAX_NESTED_READ: usize = 4 * MAX_LEN;

/// Returns `os.chdir('a')` repeated `count` times, then a delete.
fn chdirs(count: usize) -> String {
    format!(
        "import os\n{}os.remove('/home/me/x')\n",
        "os.chdir('a')\n".repeat(count)
    )
}

#[test]
fn many_chdirs_build_no_more_places_than_the_limit() {
    let mut largest = 0;
    let mut count = 1;
    while chdirs(count).len() <= MAX_LEN {
        let code = chdirs(count);
        let cost = work(Language::Python, &code, &posix());
        // Past the limit the code is judged from two places, where it
        // started and anywhere, whatever the number of moves.
        if 2 * count > MAX_PLACES {
            assert_eq!(cost.place_moves, 1, "{count} moves");
        } else {
            // One move to each place (the first target alone, each target
            // alone, the first `n` together from the second on), and one for
            // each target in a place of several.
            let expected = count + (1..count).map(|at| at + 1).sum::<usize>();
            assert_eq!(cost.place_moves, expected, "{count} moves: {cost:?}");
        }
        // Each act is judged from each place, and from each folder a move
        // that may have failed left the code in.
        assert!(cost.judged <= PER_ACT, "{count} moves: {cost:?}");
        let rules: Vec<Rule> = cost.answer.findings().iter().map(|f| f.rule).collect();
        assert!(rules.contains(&Rule::Delete), "{count} moves: {rules:?}");
        largest = largest.max(cost.place_moves);
        count = if count < 16 { count + 1 } else { count * 2 };
    }
    // The longest code was read, and the count stayed within the limit.
    assert!(count > 100, "{count}");
    assert!(largest <= MAX_PLACES * MAX_PLACES, "{largest}");
}

#[test]
fn many_acts_are_each_judged_a_bounded_number_of_times() {
    // Acts after a few moves: each act costs the places, never more.
    for acts in [10, 100, 1_000] {
        let code = format!(
            "import os\nos.chdir('/tmp')\nos.chdir('sub')\n{}",
            "os.remove('x')\n".repeat(acts)
        );
        let cost = work(Language::Python, &code, &posix());
        assert!(cost.judged <= acts * PER_ACT, "{acts}: {cost:?}");
        assert!(
            cost.place_moves <= MAX_PLACES * MAX_PLACES,
            "{acts}: {cost:?}"
        );
    }
}

/// The name of a long folder.
const LONG: &str = "d";

/// Returns nine moves to a long folder, named once, then `count` deletes.
///
/// The code is within the length limit, and the folder it moves to is not.
fn long_moves(count: usize) -> String {
    let folder = LONG.repeat(500);
    format!(
        "import os\nd = '{folder}'\n{}{}",
        "os.chdir(d)\n".repeat(9),
        "os.remove(\"x\")\n".repeat(count)
    )
}

#[test]
fn the_bytes_of_paths_joined_for_an_act_are_bounded() {
    // However long the folders are, each act joins at most a fixed number of
    // bytes.
    //
    // So the work grows with the number of acts, not with the length of the
    // folders times it.
    let mut last = None;
    for count in [10, 100] {
        let code = long_moves(count);
        assert!(code.len() <= MAX_LEN, "{count}");
        let cost = work(Language::Python, &code, &posix());
        assert!(
            cost.joined_bytes <= count * MAX_ACT_BYTES,
            "{count}: {}",
            cost.joined_bytes
        );
        if let Some((before, joined)) = last {
            // Ten times the acts join no more than that times the
            // bytes, and a little: linear, not quadratic.
            let times = count / before;
            assert!(
                cost.joined_bytes <= times * joined + MAX_ACT_BYTES,
                "{count}"
            );
        }
        last = Some((count, cost.joined_bytes));
        // A folder spelled past the longest path is dynamic. A delete there is
        // of a dynamic path.
        let rules: Vec<Rule> = cost.answer.findings().iter().map(|f| f.rule).collect();
        assert!(!cost.answer.is_safe(), "{count}: {rules:?}");
    }
    const { assert!(9 * 501 > MAX_JOINED) };
}

/// Returns the rules of the code's answer.
fn rules_of(code: &str) -> Vec<Rule> {
    work(Language::Python, code, &posix())
        .answer
        .findings()
        .iter()
        .map(|finding| finding.rule)
        .collect()
}

/// Returns the reasons of the code's `delete` findings.
fn deletes(code: &str) -> Vec<String> {
    work(Language::Python, code, &posix())
        .answer
        .findings()
        .iter()
        .filter(|finding| finding.rule == Rule::Delete)
        .map(|finding| finding.reason.clone())
        .collect()
}

#[test]
fn a_path_joined_past_the_bound_is_only_known_when_it_runs() {
    // Two moves to long folders in the workspace: the folder is under the
    // bound, and a long name joined to it is past it. Read as the bare name
    // from where the code started, it would be a harmless file of the
    // workspace. It is a dynamic path instead.
    let folder = "d".repeat(MAX_JOINED / 2 - 8);
    let name = "x".repeat(64);
    let code = format!("import os\nf = '{folder}'\nos.chdir(f)\nos.chdir(f)\nos.remove('{name}')");
    assert!(code.len() <= MAX_LEN, "{}", code.len());
    assert!(
        2 * folder.len() < MAX_JOINED,
        "the folder is under the bound"
    );
    assert!(
        2 * folder.len() + 2 + name.len() > MAX_JOINED,
        "the path is past it"
    );
    assert!(
        deletes(&code)
            .iter()
            .any(|reason| reason == "deletes a path only known when it runs"),
        "{:?}",
        rules_of(&code)
    );
}

#[test]
fn a_folder_moved_to_past_the_bound_is_only_known_when_it_runs() {
    // Three moves whose folder, together, is past the bound. From there a short
    // name is a dynamic path, not a known one.
    let folder = "d".repeat(MAX_JOINED / 3 + 8);
    let code =
        format!("import os\nf = '{folder}'\nos.chdir(f)\nos.chdir(f)\nos.chdir(f)\nos.remove('x')");
    assert!(code.len() <= MAX_LEN, "{}", code.len());
    assert!(
        deletes(&code)
            .iter()
            .any(|reason| reason == "deletes a path only known when it runs"),
        "{:?}",
        rules_of(&code)
    );
    // A program run from there moves to a dynamic folder, never to the long
    // folder spelled out.
    let code = format!(
        "import os\nf = '{folder}'\nos.chdir(f)\nos.chdir(f)\nos.chdir(f)\nos.system('ls')"
    );
    let answer = work(Language::Python, &code, &posix()).answer;
    let targets: Vec<&str> = answer
        .findings()
        .iter()
        .filter(|finding| finding.rule == Rule::RunProgram)
        .filter_map(|finding| finding.target.as_deref())
        .collect();
    assert!(
        targets.contains(&"cd -- \"$UNKNOWN\" && sh -c ls"),
        "{targets:?}"
    );
    assert!(
        targets.iter().all(|target| target.len() < MAX_JOINED),
        "{targets:?}"
    );
}

#[test]
fn the_bytes_joined_are_counted_again_for_each_act() {
    // One move to a long folder in the workspace, then many deletes there.
    //
    // Each act joins a few kilobytes, well within its own budget. All of them
    // together go far past one act's. Every delete is in the workspace.
    let folder = "d".repeat(2_000);
    let code = format!(
        "import os\nos.chdir('{folder}')\n{}",
        "os.remove('x')\n".repeat(40)
    );
    let cost = work(Language::Python, &code, &posix());
    assert!(cost.joined_bytes > MAX_ACT_BYTES, "{}", cost.joined_bytes);
    assert!(deletes(&code).is_empty(), "{:?}", rules_of(&code));
}

/// Returns `unit` repeated between `head` and `tail` to fill `size` bytes.
fn fit(head: &str, unit: &str, tail: &str, size: usize) -> String {
    let count = (size - head.len() - tail.len()) / unit.len();
    format!("{head}{}{tail}", unit.repeat(count))
}

/// The code the reader does not read.
///
/// Each is `(what, language, head, unit, tail, the size in KB from which it is
/// not read)`.
///
/// The rows are:
/// - code that meets an error, stopped where the recovery starts;
/// - code the reader stops on, past the work it may do for it: Python read two
///   ways at once that never part.
///
/// The recoveries are:
/// - one that goes round the same tokens with no end, after statements and with
///   a long name at its end;
/// - recoveries that wrap an error never closed;
/// - a lexer that goes over the same comments again after an error.
///
/// Unbounded, each takes seconds, or does not end.
const STOPPED: [(&str, Language, &str, &str, &str, usize); 9] = [
    (
        "a round after statements",
        Language::JavaScript,
        "",
        "x;\n",
        "c(.c(''.(X%'''\"';c(=",
        1,
    ),
    (
        "a round with a long name",
        Language::JavaScript,
        "c(.c(''.(X%'''\"';",
        "c",
        "(=",
        1,
    ),
    (
        "an error wrapped",
        Language::JavaScript,
        "in ",
        "%c=>; ",
        "",
        1,
    ),
    (
        "an error wrapped",
        Language::JavaScript,
        ">",
        "%|&c=",
        "",
        2,
    ),
    ("an error wrapped", Language::Python, "", "if:X@*\\", "", 2),
    (
        "two ways that never part",
        Language::Python,
        "",
        "+*a",
        "",
        2,
    ),
    (
        "comments after an error",
        Language::Python,
        "!=]0x ]",
        "\n#",
        "",
        16,
    ),
    (
        "comments after an error",
        Language::JavaScript,
        "/*xfrom  @catch",
        "@/*== ",
        "",
        16,
    ),
    // Ruby: code that meets an error.
    (
        "an error after statements",
        Language::Ruby,
        "",
        "x\n",
        "x = (\n",
        1,
    ),
];

/// The code the reader reads whole, or finds too deep to read, never stopped.
///
/// The reader does this within its work.
///
/// Each row is
/// `(what, language, head, unit, tail, whether past some depth it is too deep to read)`.
/// A chain of calls named again from each link costs a second unbounded. The
/// grammar's two ways that cost Ruby most are read whole at every size. They
/// are a chain of members, and a call and an index told apart by a space.
const READ_WHOLE: [(&str, Language, &str, &str, &str, bool); 6] = [
    (
        "a chain of calls",
        Language::JavaScript,
        "x",
        "()",
        "",
        true,
    ),
    ("a chain of calls", Language::Python, "x", "()", "", true),
    (
        "a chain of calls with arguments",
        Language::JavaScript,
        "x = a",
        ".b(a,a,a,a,a,a,a,a,a,a)",
        ";\n",
        true,
    ),
    ("a chain of members", Language::Ruby, "x", ".a", "", false),
    (
        "two ways that never part",
        Language::Ruby,
        "",
        "a [b];",
        "",
        false,
    ),
    (
        "a chain of calls with arguments",
        Language::Ruby,
        "x = a",
        ".b(a,a,a,a,a,a,a,a,a,a)",
        "\n",
        false,
    ),
];

/// Checks the bounds of the one budget the readings of code of `len` bytes
/// share.
///
/// They are written out as the reader's `tests/parse_budget.rs` writes them.
/// Each comes with how far a count may go past it before that is seen.
fn within_budget(len: usize, work: milo_guards_code::testing::Work, label: &str) {
    let bounds = [
        ("reports", work.reports, len / 6 + 64 + 1),
        ("quiet", work.quiet, 64 + 1),
        ("tangled", work.tangled, 384 + 16),
        ("selected", work.selected, 1024 + 4096),
        ("handed", work.handed, len * 64 + (16 << 20) + 259 * 12),
        ("walked", work.walked, len * 16 + (64 << 10) + len),
        ("names", work.names, 32 << 20),
    ];
    for (what, count, most) in bounds {
        assert!(
            count <= most,
            "{label}: {what} {count}, over {most}: {work:?}"
        );
    }
}

#[test]
fn code_the_reader_stops_on_is_unreadable_after_bounded_work() {
    use milo_guards_core::testing::windows;
    for (what, language, head, unit, tail, from) in STOPPED {
        // Each size to the length limit, 64 KiB.
        for kb in [1, 2, 3, 8, 16, 32, 64] {
            let code = fit(head, unit, tail, (kb * 1024).min(MAX_LEN));
            let at = format!("{what} ({language:?}), {kb} KB");
            for paths in [posix(), windows()] {
                let cost = work(language, &code, &paths);
                let reader = cost.reader.unwrap_or_else(|| panic!("{at}: not read"));
                // Every reading the guard makes of the code, and of the code
                // inside it, within the one budget.
                within_budget(code.len(), reader, &at);
                assert!(!cost.answer.is_safe(), "{at}");
                let not_read = reader.stopped || reader.errors > 0;
                if kb >= from {
                    assert!(not_read, "{at}: {reader:?}");
                }
                if not_read {
                    let unreadable: Vec<&str> = cost
                        .answer
                        .findings()
                        .iter()
                        .filter(|f| f.rule == Rule::Unreadable)
                        .map(|f| f.reason.as_str())
                        .collect();
                    // `does not parse` for code that meets an error; `takes
                    // too long to read` for code the reader stops on, unless
                    // it was found to nest too deeply first.
                    assert!(
                        unreadable.iter().any(|why| matches!(
                            *why,
                            "takes too long to read"
                                | "does not parse"
                                | "nests too deeply to read"
                        )),
                        "{at}: {:?}",
                        cost.answer
                    );
                }
            }
        }
    }
}

#[test]
fn code_the_reader_reads_whole_is_judged_in_bounded_work() {
    use milo_guards_core::testing::windows;
    for (what, language, head, unit, tail, deep) in READ_WHOLE {
        for kb in [1, 8, 16] {
            let code = fit(head, unit, tail, (kb * 1024).min(MAX_LEN));
            let at = format!("{what} ({language:?}), {kb} KB");
            for paths in [posix(), windows()] {
                let cost = work(language, &code, &paths);
                let reader = cost.reader.unwrap_or_else(|| panic!("{at}: not read"));
                within_budget(code.len(), reader, &at);
                assert!(!reader.stopped, "{at}: {reader:?}");
                assert_eq!(reader.errors, 0, "{at}: {reader:?}");
                if deep && kb >= 8 {
                    // Too deep to read: said so, and never safe.
                    assert!(!cost.answer.is_safe(), "{at}");
                    assert!(
                        cost.answer
                            .findings()
                            .iter()
                            .any(|f| f.rule == Rule::Unreadable
                                && f.reason == "nests too deeply to read"),
                        "{at}: {:?}",
                        cost.answer
                    );
                }
            }
        }
    }
}

#[test]
fn a_call_with_names_of_several_strings_among_many_words_is_never_judged_safe() {
    // The call `subprocess.run(['rm', a0, …, a6, b0, b0, …])`, with seven names
    // set to two strings.
    //
    // Unbounded, that is 128 lists that each hold every word: a second and a
    // gigabyte at the length limit. The lists the reader gives are bounded.
    // Past the bound, the names left are dynamic words. The program is still
    // run and still asked about.
    for size in [3 * 1024, 16 * 1024, MAX_LEN] {
        for language in [Language::Python, Language::JavaScript] {
            let sets: String = (0..7)
                .map(|i| match language {
                    Language::JavaScript => format!("var a{i} = '/p';\na{i} = '/q';\n"),
                    _ => format!("a{i} = '/p'\na{i} = '/q'\n"),
                })
                .collect();
            let names = (0..7)
                .map(|i| format!("a{i}"))
                .collect::<Vec<_>>()
                .join(", ");
            let (head, tail) = match language {
                Language::JavaScript => (
                    format!(
                        "var b0 = '/x';\n{sets}require('child_process').spawnSync('rm', [{names}, "
                    ),
                    "]);\n",
                ),
                _ => (
                    format!("b0 = '/x'\n{sets}import subprocess\nsubprocess.run(['rm', {names}, "),
                    "])\n",
                ),
            };
            let code = fit(&head, "b0, ", tail, size);
            let at = format!("{language:?}, {size} bytes");
            let cost = work(language, &code, &posix());
            let reader = cost.reader.unwrap_or_else(|| panic!("{at}: not read"));
            within_budget(code.len(), reader, &at);
            assert!(!reader.stopped, "{at}: {reader:?}");
            assert!(!cost.answer.is_safe(), "{at}");
            let rules: Vec<Rule> = cost.answer.findings().iter().map(|f| f.rule).collect();
            assert!(rules.contains(&Rule::RunProgram), "{at}: {rules:?}");
        }
    }
}

#[test]
fn code_inside_code_is_read_within_the_budget_of_the_code() {
    // The code `eval` and `exec` run, nested four deep, is read within the
    // one budget of the whole: nesting does not multiply the work.
    use milo_guards_core::testing::windows;
    let rows: [(Language, &str, String); 4] = [
        (
            Language::JavaScript,
            "eval",
            fit("/*xfrom  @catch", "@/*== ", "", MAX_LEN / 4),
        ),
        (
            Language::Python,
            "exec",
            fit("!=]0x ]", "\n#", "", MAX_LEN / 4),
        ),
        (
            Language::Python,
            "exec",
            "print(1); x = [1, 2, 3]\n".repeat(MAX_LEN / 4 / 24),
        ),
        (Language::Ruby, "eval", fit("x", ".a", "", MAX_LEN / 4)),
    ];
    for (language, runs, code) in rows {
        let mut code = code;
        for depth in 0..=4 {
            if code.len() > MAX_LEN {
                break;
            }
            let at = format!("{language:?} {depth} deep");
            for paths in [posix(), windows()] {
                let cost = work(language, &code, &paths);
                let reader = cost.reader.unwrap_or_else(|| panic!("{at}: not read"));
                within_budget(code.len(), reader, &at);
                // Code that runs code is not read whole.
                if depth > 0 || reader.stopped {
                    assert!(!cost.answer.is_safe(), "{at}");
                }
                // Code the reader stopped on inside the code is said so,
                // though the code that runs it is not the code stopped on.
                if depth > 0 && reader.stopped {
                    assert!(
                        cost.answer
                            .findings()
                            .iter()
                            .any(|f| f.rule == Rule::Unreadable
                                && f.reason == "takes too long to read"),
                        "{at}: {:?}",
                        cost.answer
                    );
                }
            }
            code = format!("{runs}({code:?})");
        }
    }
}

#[test]
fn pieces_of_code_each_read_whole_are_held_together() {
    // Python that runs piece after piece of code tree-sitter reads two ways at
    // once.
    //
    // The versions are merged at each token, and built at the end way by way.
    // Each piece has stars where Python allows none. The stars counted on the
    // bytes of the code around the pieces see into them. So the code is not
    // read before any piece is parsed. Both are held to the reports of the
    // code.
    use milo_guards_core::testing::windows;
    for (unit, count, pieces) in [("+*a", 200, 4), ("if/*a", 100, 5)] {
        let code = (0..pieces)
            .map(|piece| format!("exec('{}#{piece}')", unit.repeat(count)))
            .collect::<Vec<_>>()
            .join("\n");
        let at = format!("{pieces} pieces of {unit:?}");
        assert!(code.len() <= MAX_LEN, "{at}");
        for paths in [posix(), windows()] {
            let cost = work(Language::Python, &code, &paths);
            let reader = cost.reader.unwrap_or_else(|| panic!("{at}: not read"));
            within_budget(code.len(), reader, &at);
            assert!(reader.stopped && reader.reports == 0, "{at}: {reader:?}");
            assert!(!cost.answer.is_safe(), "{at}");
        }
    }
}

#[test]
fn the_acts_judged_are_counted_one_by_one() {
    // Each act is judged once where the code starts.
    let cost = work(
        Language::Python,
        "import os\nos.remove('x')\nos.remove('y')\nos.remove('z')\n",
        &posix(),
    );
    assert_eq!(cost.judged, 3, "{cost:?}");
    // After a move that may have failed, each act is judged from three places.
    //
    // They are where the code started, the folder it moved to, and, once more,
    // the folder it may have stayed in.
    let cost = work(
        Language::Python,
        "import os\nos.chdir('a')\nos.remove('x')\n",
        &posix(),
    );
    assert_eq!(cost.judged, 3, "{cost:?}");
}

/// Returns the bytes of paths joined for `code`, which holds one act.
fn joined(code: &str) -> usize {
    work(Language::Python, code, &posix()).joined_bytes
}

#[test]
fn a_path_is_joined_up_to_the_longest_and_no_further() {
    // A path spelled from the root is joined as it is. The longest path is
    // joined; one byte more is dynamic and joins nothing.
    for (size, bytes) in [
        (MAX_JOINED - 1, MAX_JOINED - 1),
        (MAX_JOINED, MAX_JOINED),
        (MAX_JOINED + 1, 0),
    ] {
        let path = format!("/{}", "a".repeat(size - 1));
        assert_eq!(joined(&format!("import os\nos.remove('{path}')\n")), bytes);
    }
}

#[test]
fn the_bytes_joined_for_an_act_stop_at_the_bound() {
    // Two moves to folders from the root, and a delete of the longest path.
    //
    // The act is judged from four places, joining the longest path from each,
    // which is the bound to the byte. The folders it is judged from after a
    // move that may have failed join no more.
    let path = format!("/{}", "a".repeat(MAX_JOINED - 1));
    let code = format!("import os\nos.chdir('/a')\nos.chdir('/b')\nos.remove('{path}')\n");
    assert_eq!(MAX_ACT_BYTES, 4 * MAX_JOINED);
    assert_eq!(joined(&code), MAX_ACT_BYTES);
    assert!(
        deletes(&code)
            .iter()
            .any(|reason| reason == "deletes a path only known when it runs"),
        "{:?}",
        rules_of(&code)
    );
}

/// Returns code that runs code that runs a comment of `inner` bytes.
///
/// The first runs inside the code, and the second inside the first. The second
/// is `pad` bytes longer than the first holds.
fn two_deep(inner: usize, pad: usize) -> String {
    let second = format!("#{}", "x".repeat(inner - 1));
    let first = format!("exec('{second}'){}", "#".repeat(pad));
    format!("exec(\"{first}\")\n")
}

/// The reason of the finding when the code inside code is too much to read.
const TOO_MUCH: &str = "runs too much code inside code to read";

#[test]
fn code_inside_code_is_read_up_to_the_bound_and_no_further() {
    // The first code is counted twice, the second three times.
    //
    // The first is counted once to see whether it changes the directory, and
    // once when it runs. The bytes of code run inside code, and a byte for
    // each, come to the bound to the byte.
    let (inner, pad) = (52_423, 4);
    let at = two_deep(inner, pad);
    let first = 8 + inner + pad;
    assert_eq!(2 * (first + 1) + 3 * (inner + 1), MAX_NESTED_READ);
    assert!(rules_of(&at).iter().all(|rule| *rule != Rule::Unreadable));
    // Two bytes more of the first is two bytes past it.
    let past = two_deep(inner, pad + 1);
    assert!(past.len() <= MAX_LEN);
    let unreadable: Vec<String> = work(Language::Python, &past, &posix())
        .answer
        .findings()
        .iter()
        .map(|finding| finding.reason.clone())
        .collect();
    assert_eq!(unreadable, [TOO_MUCH], "{unreadable:?}");
}

/// Returns code nested three deep that runs a comment of `inner` bytes, then
/// deletes.
///
/// The delete is of a file.
///
/// Each level is inside the one before.
fn three_deep(inner: usize) -> String {
    let third = format!("#{}", "x".repeat(inner - 1));
    let second = format!("exec('{third}')");
    let first = format!("exec(\"{second}\")");
    format!("import os\nexec(\'\'\'{first}\'\'\')\nos.remove('x')\n")
}

#[test]
fn code_to_read_at_the_bound_is_judged_from_one_place() {
    // The three come to the bound to the byte when the last is asked whether it
    // changes the directory.
    //
    // They are counted as the bytes of code run inside code are. The last does
    // not change the directory, so the code is judged from the one place. The
    // code run last, which is past the bound, is judged once.
    //
    // A byte more is past the bound when asked. Then the code may have changed
    // the directory and is judged from two places. So the last is judged twice.
    for (inner, judged) in [(32_760, 4), (32_761, 5)] {
        three_deep_at_the_bound(inner, judged);
    }
}

fn three_deep_at_the_bound(inner: usize, judged: usize) {
    let (second, first) = (inner + 8, inner + 16);
    assert_eq!(
        2 * (first + 1) + 3 * (second + 1) + 3 * (inner + 1),
        MAX_NESTED_READ + 8 * (inner - 32_760)
    );
    let code = three_deep(inner);
    assert!(code.len() <= MAX_LEN, "{}", code.len());
    let cost = work(Language::Python, &code, &posix());
    assert_eq!(cost.judged, judged, "{cost:?}");
    assert!(
        cost.answer
            .findings()
            .iter()
            .any(|finding| finding.reason == TOO_MUCH),
        "{:?}",
        cost.answer
    );
}

/// Returns `code` run inside `levels` nested calls of `exec`, then a delete of
/// a file.
fn inside(levels: usize, code: &str) -> String {
    let mut nested = code.to_string();
    for _ in 0..levels {
        nested = format!("exec({nested:?})");
    }
    format!("import os\n{nested}\nos.remove('x')\n")
}

#[test]
fn code_that_may_change_the_directory_is_told_to_the_depth_of_the_reader() {
    // Code nested as deep as the reader reads is known not to change the
    // directory.
    //
    // So a delete of a name is of one in the workspace. One level more is not
    // read, and may have moved anywhere.
    const ONLY_KNOWN_WHEN_IT_RUNS: &str = "deletes a path only known when it runs";
    const TOO_DEEP: &str = "runs code inside code too deeply to read";
    let reasons = |code: &str| -> Vec<String> {
        work(Language::Python, code, &posix())
            .answer
            .findings()
            .iter()
            .map(|finding| finding.reason.clone())
            .collect()
    };
    let at = inside(MAX_DEPTH, "print(1)");
    assert!(deletes(&at).is_empty(), "{:?}", rules_of(&at));
    assert!(!reasons(&at).iter().any(|reason| reason == TOO_DEEP));
    let past = inside(MAX_DEPTH + 1, "print(1)");
    assert!(reasons(&past).iter().any(|reason| reason == TOO_DEEP));
    assert!(
        deletes(&past)
            .iter()
            .any(|reason| reason == ONLY_KNOWN_WHEN_IT_RUNS),
        "{:?}",
        rules_of(&past)
    );
}

#[test]
fn code_nested_too_deep_to_read_may_have_changed_the_directory() {
    // Parentheses nested past what the reader reads: it says so, and the
    // code may have moved anywhere, whatever it holds.
    let deep = MAX_TREE_DEPTH + 10;
    let code = inside(1, &format!("{}1{}", "(".repeat(deep), ")".repeat(deep)));
    assert!(code.len() <= MAX_LEN, "{}", code.len());
    assert!(
        deletes(&code)
            .iter()
            .any(|reason| reason == "deletes a path only known when it runs"),
        "{:?}",
        rules_of(&code)
    );
}

#[test]
fn a_key_is_read_from_a_folder_spelled_past_the_longest_path_as_from_anywhere() {
    // A program started in a dynamic folder, given a key from the root to read.
    //
    // The folder is spelled past the longest path. The key is the same wherever
    // the program starts, and it is read, outright.
    let folder = format!("/{}", "d".repeat(MAX_JOINED));
    let code = format!("system('cat', in: '/home/me/.ssh/id_rsa', chdir: '{folder}')\n");
    assert!(code.len() <= MAX_LEN, "{}", code.len());
    let reasons: Vec<String> = work(Language::Ruby, &code, &posix())
        .answer
        .findings()
        .iter()
        .filter(|finding| finding.rule == Rule::ReadSecret)
        .map(|finding| finding.reason.clone())
        .collect();
    assert_eq!(reasons, ["reads your SSH keys"]);
}

#[test]
fn a_folder_moved_to_is_kept_up_to_the_longest_path_and_no_further() {
    // A program started in a folder the code moved to is run from it, spelled
    // out.
    //
    // That holds as long as a path may be. Past that, it is run from a dynamic
    // folder.
    for size in [MAX_JOINED - 1, MAX_JOINED, MAX_JOINED + 1] {
        let folder = format!("/{}", "d".repeat(size - 1));
        let code = format!("import os\nos.chdir('{folder}')\nos.system('ls')\n");
        let answer = work(Language::Python, &code, &posix()).answer;
        let targets: Vec<&str> = answer
            .findings()
            .iter()
            .filter(|finding| finding.rule == Rule::RunProgram)
            .filter_map(|finding| finding.target.as_deref())
            .collect();
        assert!(
            targets.iter().any(|target| target.contains(&folder)) == (size <= MAX_JOINED),
            "{size}: {targets:?}"
        );
    }
}

#[test]
fn code_as_long_as_the_limit_is_read_and_one_byte_more_is_not() {
    for (size, read) in [(MAX_LEN, true), (MAX_LEN + 1, false)] {
        let code = "#".repeat(size);
        let reasons: Vec<String> = work(Language::Python, &code, &posix())
            .answer
            .findings()
            .iter()
            .map(|finding| finding.reason.clone())
            .collect();
        assert_eq!(
            reasons.iter().any(|reason| reason == "is too long to read"),
            !read,
            "{size}: {reasons:?}"
        );
    }
}
