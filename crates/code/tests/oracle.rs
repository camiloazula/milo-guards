//! The counts the reader's scan makes on the bytes alone.
//!
//! They are held against the grammar's own reading.
//!
//! The test makes small code at random from every piece that has misled a
//! reading of the text. The pieces are comments, strings, escapes, regular
//! expressions, odd spaces, line ends, byte-order marks, hashbangs, format
//! strings' fields and spreads.
//!
//! On the bytes, the scan counts three things:
//! - the depth of the brackets;
//! - the stars after an operator;
//! - the `await`s before a `/`.
//!
//! None of these counts may be lower than what tree-sitter's tree holds. A
//! count lower than the grammar's is one a crafted head could blind. This test
//! finds such a reading.

use milo_guards_code::testing;
use milo_guards_code::Language::{self, JavaScript, Perl, Python, Ruby};

use milo_guards_testkit::lcg::Lcg;

/// The pieces code is made of.
///
/// They are each head that once blinded a reading of the text, and the bytes
/// around strings, comments and brackets.
const PYTHON: [&str; 63] = [
    "x = f\"{a:\"){x:",
    "\"){x:",
    "x = f'{a:'",
    "x = f\"{a:{b:\"}}\"\n",
    "}}}",
    "x = f\"\\N{\"\"\"}\"\n",
    "x = f\"{a:\"}\"\"\"\n",
    "x = f\"{lambda: ",
    "x = f\"{y:=",
    "x = `'''`\n",
    "#",
    "# (((\n",
    "\n",
    "\r",
    "\r\n",
    "\\",
    "\\\n",
    "\0",
    "'",
    "\"",
    "'''",
    "\"\"\"",
    "f'",
    "fr\"",
    "ff'",
    "rb'",
    "t\"",
    "u'",
    "{",
    "}",
    "(",
    ")",
    "[",
    "]",
    "{{",
    "}}",
    ":",
    "!r",
    "=",
    "==",
    "+",
    "-",
    "*",
    "**",
    "+*a",
    "(+*a",
    "not ",
    "lambda ",
    "a",
    " ",
    "\u{200b}",
    "\u{2060}",
    "\u{feff}",
    "\u{a0}",
    "\x0b",
    "\x0c",
    "\\N{",
    "x = ",
    ",",
    "if ",
    "#!x\n",
    "\u{2028}",
    "\t",
];

const JAVASCRIPT: [&str; 79] = [
    "\n-->\ra\n/",
    "\n-->\ra\u{2028}/",
    "\n-->\ra\u{2029}/",
    "x = 'a\\\r\n`';\n",
    "x = 'a\\?\n`';\n",
    "x = \"a\\\r\n`\";\n",
    "[`]`",
    "(`)`",
    "{`}`\n",
    "x = <\u{e9}>",
    "x = /a\r`/\n",
    "x = /a\u{2028}`/\n",
    "x = /a\u{2029}`/\n",
    "<!-- a\r`\n",
    "\n#!`\n",
    "\u{feff}#!`\n",
    "x = 'a\\\r\n`';\n",
    "x = /a\r`/;\n",
    "x = /a\u{2028}`/;\n",
    "x = export <a>\n",
    "x = <a /* > */ b/>;\n",
    "/*",
    "*/",
    "//",
    "<!--",
    "-->",
    "\n",
    "\r",
    "\r\n",
    "\u{2028}",
    "\u{2029}",
    "'",
    "\"",
    "`",
    "${",
    "}",
    "{",
    "(",
    ")",
    "[",
    "]",
    "{a:",
    "/",
    "/a/",
    "\\",
    "await ",
    "await",
    "...",
    ".",
    "x",
    "a",
    " ",
    "\u{200b}",
    "\u{a0}",
    "\u{feff}",
    "#!",
    "<a>",
    "</a>",
    "<a ",
    "/>",
    ">",
    "=",
    "+",
    "?",
    ":",
    ";",
    ",",
    "export ",
    "if(a)",
    "}/",
    "x=",
    "f(",
    "*",
    "-",
    "!",
    "(await /",
    "f(...await /",
    "\t",
    "\u{3000}",
];

/// The pieces Perl code is made of.
///
/// They are the brackets, the quotes and quote-like operators with their
/// delimiters, heredocs, pod and `__END__`. They are also the sigils that open
/// a block or a subscript, which the grammar's scanner reads by what comes
/// before them.
#[cfg(feature = "perl")]
const PERL: [&str; 52] = [
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    "${",
    "@{",
    "$#{",
    "@{[",
    "->",
    "->[",
    "->{",
    "'",
    "\"",
    "`",
    "q(",
    "qq{",
    "qw[",
    "qr/",
    "s/a/b/",
    "s{a}{b}",
    "s{",
    "m{",
    "m/",
    "tr/",
    "y/",
    "/",
    "<<A\n",
    "<<~'A'\n",
    "A\n",
    "=pod\n",
    "=cut\n",
    "__END__\n",
    "# c\n",
    "\n",
    "\\",
    "$x",
    "@x",
    "%h",
    "$#a",
    ";",
    "x",
    "a",
    " ",
    "<>",
    "<$f>",
    "\\\"",
    "}}",
    "{{",
    ")]",
    "\u{a0}",
];

/// Returns random code of `pieces` pieces of `alphabet`.
fn made(random: &mut Lcg, alphabet: &[&str], pieces: usize) -> String {
    (0..pieces)
        .map(|_| alphabet[random.below(alphabet.len())])
        .collect()
}

/// Returns the leaves of the tree of `text` in `language`, in order.
///
/// They go up to the grammar's first error.
///
/// The reader stops its parse at that error too. Each leaf has its kind, its
/// text, whether it is an extra (a comment), and where it starts and ends.
fn leaves(language: Language, text: &str) -> Vec<(String, String, bool, usize, usize)> {
    let grammar: tree_sitter::Language = match language {
        Python => tree_sitter_python::LANGUAGE.into(),
        JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        // Ruby's counts are its own scan's, held by its own tests.
        Ruby => return Vec::new(),
        #[cfg(feature = "perl")]
        Perl => ts_parser_perl::LANGUAGE.into(),
        #[cfg(not(feature = "perl"))]
        Perl => return Vec::new(),
    };
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(&grammar).is_err() {
        return Vec::new();
    }
    // Some small code costs tree-sitter's recovery from its errors seconds.
    //
    // An example is `(/ />await[await[='';`, which the reader stops at its
    // first error. Past ten thousand reports of progress the parse is given up,
    // and the code holds nothing the grammar read.
    let mut reports = 0;
    let mut progress = |_: &tree_sitter::ParseState| {
        reports += 1;
        if reports > 10_000 {
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    };
    let options = tree_sitter::ParseOptions::new().progress_callback(&mut progress);
    let bytes = text.as_bytes();
    let mut read = |at: usize, _: tree_sitter::Point| -> &[u8] { bytes.get(at..).unwrap_or(&[]) };
    let Some(tree) = parser.parse_with_options(&mut read, None, Some(options)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cursor = tree.walk();
    'walk: loop {
        let node = cursor.node();
        if node.is_error() || node.is_missing() {
            break;
        }
        if node.child_count() == 0 {
            let skipped = node.is_extra() || node.kind().contains("comment");
            let source = text.get(node.byte_range()).unwrap_or("").to_string();
            out.push((
                node.kind().to_string(),
                source,
                skipped,
                node.start_byte(),
                node.end_byte(),
            ));
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                break 'walk;
            }
        }
    }
    out
}

/// Returns the grammar's own counts of `text`.
///
/// They are the most brackets it reads open at once, the stars it reads after
/// an operator, and the `await`s it reads before a `/`.
fn truth(language: Language, text: &str) -> (usize, usize) {
    let leaves = leaves(language, text);
    let mut depth: usize = 0;
    let mut most = 0;
    for (kind, _, skipped, _, _) in &leaves {
        if *skipped {
            continue;
        }
        match kind.as_str() {
            "(" | "[" | "{" | "${" => {
                depth += 1;
                most = most.max(depth);
            }
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    let code: Vec<_> = leaves.iter().filter(|leaf| !leaf.2).collect();
    let marks = match language {
        Python => {
            let before_star = |kind: &str| {
                matches!(
                    kind,
                    "+" | "-"
                        | "*"
                        | "/"
                        | "%"
                        | "@"
                        | "&"
                        | "|"
                        | "^"
                        | "~"
                        | "<"
                        | ">"
                        | "=="
                        | "!="
                        | "<="
                        | ">="
                        | ":="
                        | "//"
                        | "**"
                        | "<<"
                        | ">>"
                        | "->"
                        | "<>"
                        | "not"
                        | "and"
                        | "or"
                        | "is"
                        | "if"
                        | "elif"
                        | "else"
                        | "while"
                        | "with"
                        | "assert"
                        | "del"
                        | "await"
                )
            };
            // A run of stars the grammar splits into two tokens is no star
            // after an operator.
            //
            // The two shapes are `(**a`, read as a star inside a star, and
            // `a***b`, a `**` then a star with nothing between. They cost
            // nothing: 8 KB of either reads in 2 ms. The same two with a space
            // between cost the star that follows an operator.
            code.windows(2)
                .filter(|pair| {
                    let split = matches!(pair[0].0.as_str(), "*" | "**") && pair[0].4 == pair[1].3;
                    matches!(pair[1].0.as_str(), "*" | "**") && before_star(&pair[0].0) && !split
                })
                .count()
        }
        Ruby | Perl => 0,
        JavaScript => code
            .windows(2)
            .filter(|pair| {
                (pair[0].0 == "await" || pair[0].1 == "await")
                    && (pair[1].0.starts_with('/') || pair[1].1.starts_with('/'))
            })
            .count(),
    };
    (most, marks)
}

/// Checks that random code's byte counts are never fewer than the grammar's.
///
/// It checks `cases` random pieces of code in `language`, of up to `pieces`
/// pieces each, from `seed`. The cases where a count is fewer are returned, at
/// most a few.
fn check(language: Language, seed: u64, cases: usize, pieces: usize) -> Vec<String> {
    let alphabet: &[&str] = match language {
        Python => &PYTHON,
        JavaScript => &JAVASCRIPT,
        #[cfg(feature = "perl")]
        Perl => &PERL,
        Ruby => return Vec::new(),
        #[cfg(not(feature = "perl"))]
        Perl => return Vec::new(),
    };
    let mut random = Lcg(seed);
    let mut fewer = Vec::new();
    for _ in 0..cases {
        let count = 1 + random.below(pieces);
        let code = made(&mut random, alphabet, count);
        let text = testing::handed(language, &code);
        let testing::RawCounts {
            depth: raw_depth,
            marks: raw_marks,
        } = testing::raw(language, &text);
        let (depth, marks) = truth(language, &text);
        if raw_depth < depth || raw_marks < marks {
            fewer.push(format!(
                "{language:?} {text:?}: raw ({raw_depth}, {raw_marks}), grammar ({depth}, {marks})"
            ));
            if fewer.len() > 4 {
                break;
            }
        }
    }
    fewer
}

#[test]
fn the_counts_on_the_bytes_are_never_fewer_than_the_grammar_s() {
    // Each seed makes other code; the lengths are small, so the grammar's
    // tree is built for each in a few microseconds.
    for language in [Python, JavaScript, Perl] {
        for seed in [7, 21, 22, 23, 31, 32, 33] {
            let fewer = check(language, seed, 3_000, 40);
            assert!(fewer.is_empty(), "{}", fewer.join("\n"));
        }
    }
}

/// Whether the counts on the bytes of `code` are at least the grammar's.
fn holds(language: Language, code: &str) -> bool {
    let text = testing::handed(language, code);
    let testing::RawCounts {
        depth: raw_depth,
        marks: raw_marks,
    } = testing::raw(language, &text);
    let (depth, marks) = truth(language, &text);
    raw_depth >= depth && raw_marks >= marks
}

#[test]
fn heads_that_hide_a_deep_nesting_from_the_scan_still_count_it() {
    // Two pieces that must not hide what comes after them from the scan.
    //
    // They are a string ended at a line feed after a carriage return, and a
    // format string's spec with a quote in it. What follows them is read by the
    // grammar nested 500 deep. It is pieces of code that hold a closer in a
    // template, and as many closers at the end.
    for (open, close) in [("[`]`", "]"), ("(`)`", ")"), ("{`}`\n", "}")] {
        for head in [
            "x='a\\\r\n`'\n",
            "x=\"a\\\r\n`\"\n",
            "x='a\\?\n`'\n",
            "x=/a\r`/\n",
            "x=/a\u{2028}`/\n",
            "",
        ] {
            let code = format!("{head}{}{}", open.repeat(500), close.repeat(500));
            assert!(holds(JavaScript, &code), "{code:?}");
        }
    }
    // A hashbang the grammar reads after a byte-order mark, a space or a
    // comment, and an HTML-like comment that runs past a carriage return.
    for code in [
        "\u{feff}#!`\n{`}`\n[",
        " #!`\n{`}`\n[",
        "/* a */#!`\n{`}`\n[",
        "<!-- a\r`\n(`)`*{`}`\n",
        "<!-- a\r`\n[`]`[`]`]]\n",
    ] {
        assert!(holds(JavaScript, code), "{code:?}");
    }
    for head in ["x=f\"{a:", "x=f'{a:"] {
        let quote = if head.contains('"') { "\"" } else { "'" };
        let code = format!(
            "{head}{}{}{quote}",
            format!("{quote}){{x:").repeat(500),
            "}".repeat(501)
        );
        assert!(holds(Python, &code), "{code:?}");
    }
}
