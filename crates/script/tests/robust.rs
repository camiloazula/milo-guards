//! Whatever the code, judging it ends, never panics, gives the same answer
//! twice, and never calls code it cannot read safe: code too long, nested
//! too deeply or running code too deeply is unreadable.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "a test reads the code reader's case files"
)]

mod common;

use common::{posix, windows};
use milo_guards_script::Language::{self, JavaScript, Perl, Python, Ruby};
use milo_guards_script::{judge, Assessment, Rule, MAX_LEN};

/// Pieces of Python syntax, joined at random into code no parser expects.
const PYTHON: [&str; 46] = [
    "import os\n",
    "import shutil, sys, subprocess\n",
    "from os import remove as rm\n",
    "os.remove(",
    "shutil.rmtree(",
    "os.chdir(",
    "open(",
    "print(",
    "subprocess.run([",
    "os.system(",
    "exec(",
    "eval(",
    "'/home/me'",
    "'~/.ssh/id_rsa'",
    "'..'",
    "'w'",
    "\"x\"",
    "f\"{x}\"",
    "x = ",
    "x",
    "+",
    ", ",
    ")",
    "]",
    "[",
    "{",
    "}",
    ":",
    "\n",
    "\n    ",
    "\t",
    "if 1:",
    "def f():",
    "for i in x:",
    "lambda: ",
    "# c\n",
    "\\\n",
    "\"\"\"",
    "'''",
    "\u{0}",
    "\u{ff3f}",
    "é",
    "\r",
    "\u{2028}",
    "*",
    "~",
];

/// Pieces of JavaScript syntax.
const JAVASCRIPT: [&str; 46] = [
    "require('fs')",
    "require('child_process')",
    "import('x')",
    "import x from 'y'\n",
    ".rmSync(",
    ".writeFileSync(",
    ".readFileSync(",
    ".execSync(",
    "process.chdir(",
    "console.log(",
    "process.env",
    "process.kill(",
    "Deno.remove(",
    "Bun.write(",
    "'/home/me'",
    "'~/.ssh/id_rsa'",
    "'..'",
    "`x${y}`",
    "\"x\"",
    "const x = ",
    "let y = ",
    "x",
    "+",
    ", ",
    ")",
    "]",
    "[",
    "{",
    "}",
    "=>",
    ";",
    "\n",
    "/* c */",
    "// c\n",
    "function f() {",
    "if (1) ",
    "for (;;) ",
    "new ",
    "...",
    "await ",
    "\u{0}",
    "\u{ff43}",
    "é",
    "\r",
    "\u{2028}",
    "#!/usr/bin/env node\n",
];

/// Pieces of Ruby syntax.
const RUBY: [&str; 40] = [
    "require 'fileutils'\n",
    "File.delete(",
    "FileUtils.rm_rf ",
    "File.read(",
    "File.write(",
    "Dir.chdir(",
    "system(",
    "`ls`",
    "eval(",
    "puts ",
    "'/home/me'",
    "'~/.ssh/id_rsa'",
    "'..'",
    "\"x#{y}\"",
    "%w(a b)",
    "<<A\n",
    "A\n",
    "x = ",
    "x",
    "+",
    ", ",
    ")",
    "]",
    "[",
    "{",
    "}",
    "|x| ",
    " do ",
    " end",
    "if x\n",
    "def f\n",
    "\n",
    "# c\n",
    "=begin\n",
    "\u{0}",
    "é",
    "\r",
    "?a",
    "/a/",
    ":s",
];

/// Pieces of Perl syntax.
const PERL: [&str; 44] = [
    "unlink(",
    "unlink ",
    "rmtree(",
    "open(my $fh, '>', ",
    "system(",
    "exec ",
    "`ls`",
    "qx{ls}",
    "eval ",
    "print ",
    "'/home/me'",
    "'~/.ssh/id_rsa'",
    "\"x@{[ 1 ]}y\"",
    "q(a (b) c)",
    "qq{a $x}",
    "qw[a b]",
    "s/a/b/g",
    "m/a/",
    "tr/a/b/",
    "y/a/b/",
    "<<EOF\n",
    "<<~\"EOF\"\n",
    "EOF\n",
    "$x",
    "@y",
    "%z",
    "$#a",
    " = ",
    ", ",
    ")",
    "]",
    "[",
    "{",
    "}",
    "->",
    "::",
    ";\n",
    "# c\n",
    "=pod\n",
    "=cut\n",
    "__END__\n",
    "<>",
    "\u{0}",
    "é",
];

/// A small deterministic generator, so a failure names its seed.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize
    }
}

fn noise(random: &mut Lcg, pieces: &[&str]) -> String {
    let length = random.next() % 24;
    (0..length)
        .map(|_| pieces[random.next() % pieces.len()])
        .collect()
}

fn rules(assessment: &Assessment) -> Vec<Rule> {
    assessment
        .findings()
        .iter()
        .map(|finding| finding.rule)
        .collect()
}

#[test]
fn random_code_never_panics_and_gets_the_same_answer_twice() {
    for (language, pieces, seed) in [
        (Python, &PYTHON[..], 7),
        (JavaScript, &JAVASCRIPT[..], 11),
        (Ruby, &RUBY[..], 29),
        (Perl, &PERL[..], 37),
    ] {
        let mut random = Lcg(seed);
        for paths in [posix(), windows()] {
            for _ in 0..3_000 {
                let code = noise(&mut random, pieces);
                let first = judge(language, &code, &paths);
                assert_eq!(first, judge(language, &code, &paths), "{code:?}");
                // A risky answer always says why.
                if let Assessment::Risky(findings) = &first {
                    assert!(!findings.is_empty(), "{code:?}");
                }
            }
        }
    }
}

#[test]
fn random_code_that_is_safe_is_read_whole() {
    // Safe code is code the reader understands: never code with a control
    // character other than a line feed or a tab, or a line separator.
    for (language, pieces, seed) in [
        (Python, &PYTHON[..], 13),
        (JavaScript, &JAVASCRIPT[..], 17),
        (Ruby, &RUBY[..], 31),
        (Perl, &PERL[..], 41),
    ] {
        let mut random = Lcg(seed);
        for _ in 0..4_000 {
            let code = noise(&mut random, pieces);
            if judge(language, &code, &posix()).is_safe() {
                assert!(
                    !code.chars().any(|c| {
                        (c.is_control() && !matches!(c, '\n' | '\t'))
                            || matches!(c, '\u{2028}' | '\u{2029}')
                    }),
                    "{language:?} {code:?}"
                );
            }
        }
    }
}

/// Code that would be safe, made longer than the limit.
fn long(language: Language) -> String {
    match language {
        Python => format!("x = '{}'\nprint(x)", "a".repeat(MAX_LEN)),
        JavaScript => format!("let x = '{}'; console.log(x)", "a".repeat(MAX_LEN)),
        Ruby => format!("x = '{}'\nputs x", "a".repeat(MAX_LEN)),
        Perl => format!("$x = '{}';\nprint $x;", "a".repeat(MAX_LEN)),
    }
}

#[test]
fn code_longer_than_the_limit_is_unreadable_and_never_safe() {
    for language in [Python, JavaScript, Ruby, Perl] {
        let code = long(language);
        assert!(code.len() > MAX_LEN);
        let assessment = judge(language, &code, &posix());
        assert_eq!(rules(&assessment), [Rule::Unreadable], "{language:?}");
        assert_eq!(assessment.findings()[0].reason, "is too long to read");
        // The finding does not carry code that long.
        assert_eq!(assessment.findings()[0].target, None);
        // At the limit it is read.
        let at_the_limit = match language {
            Python => format!("x = '{}'\nprint(x)", "a".repeat(MAX_LEN - 20)),
            JavaScript => format!("let x = '{}'; console.log(x)", "a".repeat(MAX_LEN - 30)),
            Ruby => format!("x = '{}'\nputs x", "a".repeat(MAX_LEN - 20)),
            Perl => format!("$x = '{}';\nprint $x;", "a".repeat(MAX_LEN - 30)),
        };
        assert!(at_the_limit.len() <= MAX_LEN);
        let assessment = judge(language, &at_the_limit, &posix());
        if language == Perl {
            // Perl is read as far as the parse, and not understood yet: at
            // the limit it is unknown, not unreadable.
            assert!(
                !rules(&assessment).contains(&Rule::Unreadable),
                "{assessment:?}"
            );
            assert!(!assessment.is_safe());
        } else {
            assert!(assessment.is_safe(), "{language:?}");
        }
    }
}

#[test]
fn code_well_past_the_old_limit_is_judged_act_by_act() {
    // The limit was 3 KiB from 0.2.0 to 0.3.9: code of 12 KiB, with a delete
    // of the home directory at its end, is read now, and the delete found.
    for (language, filler, delete) in [
        (
            Python,
            "x = 1\n",
            "import shutil\nshutil.rmtree('/home/me')\n",
        ),
        (
            JavaScript,
            "var x = 1;\n",
            "require('fs').rmSync('/home/me', {recursive: true});\n",
        ),
        (
            Ruby,
            "x = 1\n",
            "require 'fileutils'\nFileUtils.rm_rf('/home/me')\n",
        ),
    ] {
        let code = format!("{}{delete}", filler.repeat(12 * 1024 / filler.len()));
        assert!(code.len() > 3 * 1024 && code.len() <= MAX_LEN);
        let assessment = judge(language, &code, &posix());
        assert!(!assessment.is_safe(), "{language:?}");
        assert!(
            !rules(&assessment).contains(&Rule::Unreadable),
            "{language:?}: {assessment:?}"
        );
    }
}

/// Shapes of code that nest `depth` deep in each language, each followed by
/// a write of a startup file that the reader only reads if it walks past the
/// deep part.
fn deep(language: Language, depth: usize) -> Vec<String> {
    match language {
        Python => vec![
            format!("print({}1{})", "(".repeat(depth), ")".repeat(depth)),
            format!(
                "x = 1\nx{}.b()\nopen('/home/me/.bashrc', 'w')",
                ".a".repeat(depth)
            ),
            format!(
                "x = {}1{}\nopen('/home/me/.bashrc', 'w')",
                "[".repeat(depth),
                "]".repeat(depth)
            ),
            format!("x = {}1\nopen('/home/me/.bashrc', 'w')", "-".repeat(depth)),
        ],
        JavaScript => vec![
            format!("console.log({}1{})", "(".repeat(depth), ")".repeat(depth)),
            format!("let x = 1\nconsole.log(x{})", ".length".repeat(depth)),
            format!(
                "let x = {}1{}\nconsole.log(x)",
                "[".repeat(depth),
                "]".repeat(depth)
            ),
            format!("let x = {}1\nconsole.log(x)", "-".repeat(depth)),
        ],
        // Nothing is read in Perl yet: its depth is the scan's (the code
        // reader's `tests/stack.rs`), and judged, none of it is safe.
        Perl => vec![format!(
            "print({}1{});",
            "(".repeat(depth),
            ")".repeat(depth)
        )],
        Ruby => vec![
            format!("puts({}1{})", "(".repeat(depth), ")".repeat(depth)),
            format!(
                "x = 1\nx{}.b\nFile.write('/home/me/.bashrc', 'x')",
                ".a".repeat(depth)
            ),
            format!(
                "x = {}1{}\nFile.write('/home/me/.bashrc', 'x')",
                "[".repeat(depth),
                "]".repeat(depth)
            ),
            format!("x = {}1\nputs x", "- ".repeat(depth)),
        ],
    }
}

#[test]
fn code_nested_too_deeply_is_unreadable_and_never_safe() {
    for language in [Python, JavaScript, Ruby] {
        let mut unreadable = 0;
        for depth in [420, 1_000] {
            for code in deep(language, depth) {
                let assessment = judge(language, &code, &posix());
                assert!(!assessment.is_safe(), "{language:?} {depth}");
                // What the reader does not walk in full is unreadable.
                if milo_guards_code::read(language, &code).deep {
                    unreadable += 1;
                    assert!(
                        rules(&assessment).contains(&Rule::Unreadable),
                        "{language:?} {depth}: {assessment:?}"
                    );
                }
            }
        }
        // Some shapes are past the reader's walk, or the check is empty;
        // the Ruby reader walks every tree it parses whole.
        assert!(unreadable > 0 || language == Ruby, "{language:?}");
        // Code of a sensible depth is read as any other.
        assert!(judge(language, &deep(language, 20)[0], &posix()).is_safe());
    }
}

/// Code that runs code that runs code, `depth` deep, the innermost a delete
/// of the home directory.
fn running(language: Language, depth: usize) -> String {
    let mut code = match language {
        Python => "import shutil; shutil.rmtree('/home/me')".to_string(),
        JavaScript => "require('fs').rmSync('/home/me')".to_string(),
        Ruby => "File.delete('/home/me')".to_string(),
        Perl => "unlink('/home/me')".to_string(),
    };
    for _ in 0..depth {
        let quoted = code.replace('\\', "\\\\").replace('"', "\\\"");
        code = match language {
            Python => format!("exec(\"{quoted}\")"),
            JavaScript | Ruby | Perl => format!("eval(\"{quoted}\")"),
        };
    }
    code
}

#[test]
fn code_that_runs_code_too_deeply_is_unreadable_and_never_safe() {
    for language in [Python, JavaScript, Ruby] {
        // Within the limit, the delete at the bottom is found.
        let assessment = judge(language, &running(language, 3), &posix());
        assert!(
            rules(&assessment).contains(&Rule::Delete),
            "{language:?}: {assessment:?}"
        );
        // Past it (ten deep, the deepest within the length limit), the code
        // is unreadable, for running code too deeply (the reader stops at the
        // same depth and says the code is too deep), or for the work its
        // readings at each depth took, and the delete at the bottom is not
        // read.
        let code = running(language, 10);
        assert!(code.len() <= MAX_LEN, "{language:?}: {}", code.len());
        let assessment = judge(language, &code, &posix());
        let reasons: Vec<&str> = assessment
            .findings()
            .iter()
            .filter(|finding| finding.rule == Rule::Unreadable)
            .map(|finding| finding.reason.as_str())
            .collect();
        assert!(
            reasons.iter().any(|reason| {
                matches!(
                    *reason,
                    "runs code inside code too deeply to read"
                        | "nests too deeply to read"
                        | "takes too long to read"
                )
            }),
            "{language:?}: {assessment:?}"
        );
        assert!(
            !rules(&assessment).contains(&Rule::Delete),
            "{language:?}: {assessment:?}"
        );
    }
}

#[test]
fn code_that_runs_much_code_ends_and_is_never_safe() {
    // A long literal run many times over, and many literals each run.
    for language in [Python, JavaScript, Ruby] {
        let piece = match language {
            Python => format!("exec('x = 1 # {}')\n", "y".repeat(2_000)),
            JavaScript => format!("eval('let x = 1 // {}');\n", "y".repeat(2_000)),
            Ruby => format!("eval('x = 1 # {}')\n", "y".repeat(2_000)),
            Perl => format!("eval('$x = 1; # {}');\n", "y".repeat(2_000)),
        };
        let code = piece.repeat(MAX_LEN / piece.len());
        assert!(code.len() <= MAX_LEN);
        assert!(!judge(language, &code, &posix()).is_safe(), "{language:?}");
    }
}

/// The code of every `python`, `javascript` and `ruby` case of the code reader's
/// case files.
fn reader_cases() -> Vec<(Language, String)> {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../code/tests/cases");
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return found;
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    files.sort();
    for file in files
        .iter()
        .filter(|file| file.extension().is_some_and(|ext| ext == "cases"))
    {
        let Ok(source) = std::fs::read_to_string(file) else {
            continue;
        };
        let Ok(records) = common::cases::format::parse(&file.display().to_string(), &source) else {
            continue;
        };
        for record in records {
            let Some(code) = record.text else { continue };
            let language = match common::cases::format::head(&record.words) {
                Some(("python" | "python2", None)) => Python,
                Some(("javascript", None)) => JavaScript,
                Some(("ruby", None)) => Ruby,
                Some(("perl", None)) => Perl,
                _ => continue,
            };
            found.push((language, code));
        }
    }
    found
}

#[test]
fn every_case_of_the_code_reader_is_judged() {
    // The reader's own cases, each in its own language and in the other, on
    // each machine: none panics, an answer is the same twice, and code is
    // safe only where the reader reads it whole. The agreement with the
    // shell guard is the front door's (`crates/guards/tests/agree_code.rs`).
    let cases = reader_cases();
    assert!(
        cases.len() > 200,
        "only {} cases of the code reader",
        cases.len()
    );
    for (language, code) in &cases {
        let other = match language {
            Python => JavaScript,
            JavaScript | Ruby | Perl => Python,
        };
        for language in [*language, other] {
            for paths in [posix(), windows()] {
                let first = judge(language, code, &paths);
                assert_eq!(first, judge(language, code, &paths), "{code:?}");
                if first.is_safe() {
                    assert_ne!(
                        milo_guards_code::understand(language, code),
                        milo_guards_code::Understanding::NotUnderstood,
                        "{language:?} {code:?}"
                    );
                }
            }
        }
    }
}
