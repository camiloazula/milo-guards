//! The shell guard's judging of a line's inline code at the bounds of the code reader's scan before a parse fit a
//! thread of a small stack. tree-sitter's parser goes back through its
//! stack by recursion as it merges the ways it reads code, and the reader
//! walks the tree it builds by recursion too: within the bounds of the scan,
//! a reading needs less than 0.7 MiB (the most measured, 0.64 MiB: Python
//! nested 399 deep, `-c` of a line inside seven shells in shells of 11
//! `if`s each), against the 2 MiB a thread Rust or tokio starts is given.
//! `just timing` runs this in an optimized build too, where the thread has
//! 1 MiB.
//!
//! The same holds of the walk of the line itself, which a script the line
//! starts (`sh -c '…'`, `eval`, `trap`, a command a variable sets, `iex`,
//! `cmd /c`) walks again on top of the frames of the line around it: the
//! levels of both count against one budget, and the most measured over every
//! nesting construct at the edge of what reads (each held at its edge, and
//! the ones that read at every count listed in `FLAT`), scripts in scripts to
//! eight levels, each inside 397 levels and inside as many as the budget
//! leaves each of up to eight, and code under shells is 0.64 MiB (657 KiB) in
//! an optimized build and 1.73 MiB (1,770 KiB) in a debug one (a line of
//! eight shells of 397 subshells each took 6.5 and 9.2 MiB before).

mod common;

use common::{posix, windows};
use milo_guards_shell::{classify, effect, explain, locate, Paths, Shell};

/// The code reader's own bounds (`milo_guards_code::MAX_TREE_DEPTH` and
/// `MAX_LEN`, 64 KiB, the line's own limit too), written out so that this builds
/// without the reader too; the code here is held 64 bytes within the limit,
/// for the words of the line around it.
const MAX_TREE_DEPTH: usize = 400;
const MAX_LEN: usize = 64 * 1024 - 64;

/// The longest line the shell guard reads (64 KiB): the
/// brace lists below are held to it, and not to the shorter code of the reader.
const MAX_LINE: usize = 64 * 1024;

/// The most stack a reading may take: a thread of 1 MiB in an optimized
/// build, as a caller runs it; 2 MiB in a debug build, whose frames are
/// larger (the most measured there 1.73 MiB), and 4 MiB in the instrumented
/// one of `just coverage`.
const STACK: usize = if cfg!(coverage) {
    4 << 20
} else if cfg!(debug_assertions) {
    2 << 20
} else {
    1 << 20
};

/// Code at the bounds of the reader's scan before a parse, each within the
/// length limit, as `(python, code)`: nested just within the depth the scan
/// lets through, by each opener it counts; the `await`s before a `/` and
/// the stars where Python allows none it lets through, nested so; chains
/// no scan counts; and shapes it refuses.
fn at_the_bounds() -> Vec<(bool, String)> {
    let deep = MAX_TREE_DEPTH - 1;
    let fill = |head: &str, unit: &str| {
        let count = (MAX_LEN - 64 - head.len()) / unit.len();
        format!("{head}{}a\n", unit.repeat(count))
    };
    let nested = |open: &str, middle: &str, close: &str, count: usize| {
        format!(
            "x = {}{middle}{}\n",
            open.repeat(count),
            close.repeat(count)
        )
    };
    vec![
        (true, nested("(", "a", ")", deep)),
        (true, nested("{1:", "a", "}", deep)),
        (true, nested("f'{", "a", "}'", deep / 2)),
        (true, "(".repeat(deep - 4) + &"+*a".repeat(4)),
        (true, fill("x = ", "not ")),
        (true, fill("x = ", "a if b else ")),
        (true, fill("", "(")),
        (true, fill("", "+*a")),
        (false, nested("(", "a", ")", deep)),
        (false, nested("`${", "a", "}`", deep / 2)),
        (false, nested("a?", "b", ":c", deep)),
        (false, "(".repeat(deep - 4) + &"(await /".repeat(4)),
        (false, "`${".repeat(deep / 2 - 4) + &"`${await /".repeat(4)),
        (false, fill("x = ", "await ")),
        (false, fill("x = ", "await a=")),
        (false, fill("", "(")),
        (false, fill("", "(await /")),
        (false, fill("", "(a,await /(")),
        (true, "(".repeat(MAX_LEN - 64) + &"+*a".repeat(4)),
        (false, "(".repeat(MAX_LEN - 64) + &"(await /".repeat(4)),
        // Spaces the grammars pass over and the lexers' own comments,
        // where a scan that read them otherwise once read no mark and no
        // depth: a zero-width space between an operator and its star, or
        // an `await` and its `/`, an HTML-like comment holding a backtick,
        // a comment holding a `>` in a JSX tag, and a backtick before a
        // triple quote in Python.
        (true, fill("", "+\u{200b}*a")),
        (true, fill("", "+\x0b*a")),
        (true, fill("x = `\'\'\'`\n", "+*a")),
        (false, fill("<!-- `\n", "(a,await\u{200b}/(")),
        (false, fill("<!-- `\n", "(await\u{200b}/")),
        (false, fill("x = <a /* > */ b/>;\n", "(a,await\u{200b}/(")),
        (false, fill("", "(a,await\u{a0}/(")),
        // Closers in comments once cancelled the openers before them, and a
        // `#` hid a star.
        (
            false,
            fill(
                "<!-- a\r`\n",
                &("{a:".repeat(400) + "/*" + &"}".repeat(400) + "*/"),
            ),
        ),
        (
            false,
            fill(
                "x = /a\r`/;\n",
                &("{a:".repeat(400) + "//" + &"}".repeat(400) + "\n"),
            ),
        ),
        (true, fill("x = f\"\\N{\"\"\"}\"\n", "+#\n*a")),
        (true, fill("x = f\"{a:\"}\"\"\"\n", "+ #+\n*a")),
        (false, fill("", "(await <!--c\n/")),
    ]
}

/// Ruby at the bounds of the reader's scan before a parse, each within the
/// length limit: nested just within the depth the scan lets through, by
/// each opener it counts (brackets, the blocks of `begin`, `do` and `->`,
/// literals and their `#{…}` fields as deep as the grammar's scanner holds
/// them), heredocs as many as it holds, a path worked out of a chain the
/// reader follows, chains no scan counts, and shapes it refuses.
fn ruby_at_the_bounds() -> Vec<String> {
    let deep = MAX_TREE_DEPTH - 1;
    let fill = |head: &str, unit: &str, tail: &str| {
        let count = (MAX_LEN - 64 - head.len() - tail.len()) / unit.len();
        format!("{head}{}{tail}\n", unit.repeat(count))
    };
    // As many levels as fit the length limit, at most `count`: a block of
    // `begin` and `end` takes ten bytes, so the limit holds fewer than the
    // depth the scan allows.
    let nested = |open: &str, middle: &str, close: &str, count: usize| {
        let fits = (MAX_LEN - 64 - middle.len()) / (open.len() + close.len());
        let count = count.min(fits);
        format!(
            "x = {}{middle}{}\n",
            open.repeat(count),
            close.repeat(count)
        )
    };
    let strings = 64;
    // The brackets of each of eight heredocs' fields: eight of them fit the
    // length limit together.
    let each = deep.min(((MAX_LEN - 256) / 8 - 16) / 2);
    vec![
        nested("(", "a", ")", deep),
        nested("[", "a", "]", deep),
        nested("{a=>", "a", "}", deep),
        nested("begin ", "a", " end", deep),
        nested("a do ", "a", " end", deep),
        nested("-> { ", "a", " }", deep),
        format!(
            "x = {}{}a{}{}\n",
            "\"#{".repeat(strings),
            "(".repeat(deep - 2 * strings),
            ")".repeat(deep - 2 * strings),
            "}\"".repeat(strings)
        ),
        format!(
            "x = [{}]\n{}",
            ["<<A"; 8].join(", "),
            format!("#{{{}a{}}}\nA\n", "(".repeat(each), ")".repeat(each)).repeat(8)
        ),
        format!(
            "File.read({}'a'{})\n",
            "(".repeat(deep - 1),
            ")".repeat(deep - 1)
        ),
        fill("File.read(", "'a' + ", "'a')"),
        fill("File.read(Pathname.new('/a')", " / 'b'", ")"),
        fill("File.read(File.join(", "'a', ", "'a'))"),
        fill("", "p /a/;", "a"),
        fill("x = ", "a ? b : ", "a"),
        fill("", "p ", "a"),
        fill("x = ", "- ", "a"),
        fill("x = ", "not ", "a"),
        fill("x = ", "a.", "a"),
        fill("x = ", "a = ", "a"),
        fill("", "(", "a"),
        fill("", "begin ", "a"),
        "(".repeat(MAX_LEN - 64),
    ]
}

#[test]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the readings run on a thread with a small stack"
)]
fn here_documents_at_the_bounds_fit_a_small_stack() {
    // Each shape is read on a thread of [`STACK`] bytes: a reading that
    // overflows it aborts the test.
    let shapes: Vec<(&str, String)> = at_the_bounds()
        .into_iter()
        .map(|(python, code)| (if python { "python3" } else { "node" }, code))
        .chain(ruby_at_the_bounds().into_iter().map(|code| ("ruby", code)))
        .chain(ruby_crashes().into_iter().map(|code| ("ruby", code)))
        .collect();
    // And each crash on the line itself, as `ruby -e`.
    let lines: Vec<String> = ruby_crashes()
        .into_iter()
        .map(|code| format!("ruby -e '{}'", code.replace('\'', "'\\''")))
        .collect();
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            for (program, code) in &shapes {
                let line = format!("{program} <<'EOF'\n{code}\nEOF\n");
                let paths = posix();
                let _ = classify(&line, Shell::Posix, &paths);
                let _ = effect(&line, Shell::Posix, &paths);
            }
            for line in &lines {
                let paths = posix();
                let _ = classify(line, Shell::Posix, &paths);
                let _ = effect(line, Shell::Posix, &paths);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Lines with brace lists at the bounds of their expansion: lists nested in
/// one word to the most it spells out and past it, a word of as many lists as
/// the length limit allows, and a list in a shell inside shells, each
/// within the length limit.
fn brace_lists_at_the_bounds() -> Vec<String> {
    let mut lines = Vec::new();
    for depth in [1, 12, 13, 200, MAX_TREE_DEPTH, MAX_LINE / 6] {
        lines.push(format!(
            "echo {}x{}",
            "{a,".repeat(depth),
            "}".repeat(depth)
        ));
        lines.push(format!(
            "bash {}x{}",
            "{-c,".repeat(depth),
            "}".repeat(depth)
        ));
    }
    // An escaped blank after a quote, where the grammar cuts a list in two,
    // many times, with the `{` quoted and bare.
    lines.push(format!("echo {}x", "'{'\\ ".repeat(MAX_LINE / 5 - 2)));
    lines.push(format!(
        "echo >/dev/null {}x",
        "'{'\\ ".repeat(MAX_LINE / 5 - 4)
    ));
    lines.push(format!("echo {}x", "{'a'\\ ".repeat(MAX_LINE / 6 - 2)));
    for part in ["{$1", "{\\{", "{\\}", "{\\a"] {
        lines.push(format!("echo {}", part.repeat(MAX_LINE / 4 - 2)));
    }
    lines.push(format!("echo {}", "{a,b}".repeat(MAX_LINE / 5 - 2)));
    lines.push(format!("echo {}", "{1..3}".repeat(MAX_LINE / 6 - 2)));
    lines.push(format!("echo {}", "{a,b} ".repeat(MAX_LINE / 6 - 2)));
    // Each shell reads the next as a string, one level in.
    let mut line = "echo {a,'b c'}".to_string();
    for _ in 0..12 {
        line = format!(
            "sh -c \"{}\"",
            line.replace('\\', "\\\\").replace('"', "\\\"")
        );
        lines.push(line.clone());
    }
    lines
}

#[test]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the readings run on a thread with a small stack"
)]
fn brace_lists_at_the_bounds_fit_a_small_stack() {
    let lines = brace_lists_at_the_bounds();
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            for line in &lines {
                assert!(line.len() <= MAX_LINE, "{}", line.len());
                let paths = posix();
                let _ = classify(line, Shell::Posix, &paths);
                let _ = effect(line, Shell::Posix, &paths);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the readings run on a thread with a small stack"
)]
fn a_shell_line_with_many_letters_it_does_not_know_nested_deep_fits_a_small_stack() {
    // A cluster of letters a shell's table does not have, and many distinct
    // words after it, nested in substitutions.
    let mut words = String::new();
    for at in 0..12_000 {
        words.push_str(" w");
        words.push_str(&at.to_string());
    }
    let line = format!(
        "{}sh -c -{}{words}{}",
        "echo $(".repeat(100),
        "Z".repeat(12_940),
        ")".repeat(100)
    );
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let paths = posix();
            let _ = classify(&line, Shell::Posix, &paths);
            let _ = effect(&line, Shell::Posix, &paths);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Ruby that took tree-sitter-ruby's scanner to the assertion that aborts the
/// process (a heredoc's word longer than it holds), each past a context the scan
/// before a parse once misread: a `%` literal, `__dir__`, `__END__`,
/// `=begin`, a `/` after a value, a quoted word, and white space or a
/// character Ruby or the grammar reads otherwise (a no-break space, U+3000,
/// a zero-width space, U+FEFF, U+2028, an em space, `\v`, `\f`, `\r`). The
/// raw text alone refuses each.
fn ruby_crashes() -> Vec<String> {
    let word = "A".repeat(300);
    let plain = [
        "y = <<W\nW\n",
        "x%(\")\ny = <<W\nW\n\"\n",
        "%\u{1}\ny = <<W\nW\n\u{1}\n",
        "x = 1 %q\u{1}\ny = <<W\nW\n\u{1}\n",
        "__dir__ <<W\nW\n",
        "x = (\n__END__\n<<W\nW\n)\n",
        "=begin\n=end\u{b}\ny = <<W\nW\n=end\n",
        "@x /2; y = <<W\nW\n#/\n",
        "x = {} /2; y = <<W\nW\n#/\n",
        "y = <<\"W\"\nW\n",
        // Right after a quote or a method's `.`, where Ruby starts no
        // heredoc but the grammar, at an error, may.
        "x = ''<<`W`\n",
        "x = a.<<\"W\"\n",
        "x = \"<<`W`\"\n",
    ];
    let around = [
        "x = 1S<<W\nW\n",
        "y = 1\nS=begin\n=end\n<<W\nW\n",
        "=begin\n=endS\nx = <<W\nW\n=end\n",
        "x = 1 #S\ny = <<W\nW\n",
        "x = yS/2; z = <<W\nW\n#/\n",
        "x = 'S'; z = <<W\nW\n",
        "p :aS?b; z = <<W\nW\n",
        "x = 1\nS__END__\ny = <<W\nW\n",
    ];
    let spaces = [
        "\u{a0}", "\u{3000}", "\u{200b}", "\u{feff}", "\u{2028}", "\u{2003}", "\u{b}", "\u{c}",
        "\r",
    ];
    let mut shapes: Vec<String> = plain
        .iter()
        .map(|shape| shape.replace('W', &word))
        .collect();
    for shape in around {
        for space in spaces {
            shapes.push(shape.replace('S', space).replace('W', &word));
        }
    }
    shapes
}

/// The nesting constructs of each shell, as `(shell, name, open, middle,
/// close)`: a line is `open` repeated, the `middle`, and `close` repeated as
/// many times. Each of the grammars' ways to nest, and the openers that never
/// close, are here.
const NESTERS: &[(Shell, &str, &str, &str, &str)] = &[
    (Shell::Posix, "subshell", "( ", "echo x", " )"),
    (Shell::Posix, "cmdsub", "echo $(", "echo x", ")"),
    (Shell::Posix, "cmdsub-dq", "echo \"$(", "echo x", ")\""),
    (Shell::Posix, "cmdsub-assign", "a=$(", "echo x", ")"),
    (Shell::Posix, "procsub", "cat <(", "echo x", ")"),
    (Shell::Posix, "brace-group", "{ ", "echo x", "; }"),
    (Shell::Posix, "if", "if true; then ", "echo x", "; fi"),
    (Shell::Posix, "if-cond", "if ", "true", "; then :; fi"),
    (
        Shell::Posix,
        "if-else",
        "if true; then :; else ",
        "echo x",
        "; fi",
    ),
    (
        Shell::Posix,
        "elif",
        "if a; then :; elif ",
        "true",
        "; then :; fi",
    ),
    (Shell::Posix, "while", "while true; do ", "echo x", "; done"),
    (Shell::Posix, "while-cond", "while ", "true", "; do :; done"),
    (Shell::Posix, "until", "until true; do ", "echo x", "; done"),
    (Shell::Posix, "for", "for i in a; do ", "echo x", "; done"),
    (Shell::Posix, "cfor", "for ((;;)); do ", "echo x", "; done"),
    (
        Shell::Posix,
        "select",
        "select i in a; do ",
        "echo x",
        "; done",
    ),
    (Shell::Posix, "case", "case x in x) ", "echo x", ";; esac"),
    (
        Shell::Posix,
        "case-word",
        "case $(",
        "echo x",
        ") in x) :;; esac",
    ),
    (Shell::Posix, "function", "f() { ", "echo x", "; }"),
    (
        Shell::Posix,
        "function-kw",
        "function f { ",
        "echo x",
        "; }",
    ),
    (Shell::Posix, "function-sub", "f() ( ", "echo x", " )"),
    (Shell::Posix, "negate", "! ", "true", ""),
    (Shell::Posix, "time", "time ", "true", ""),
    (Shell::Posix, "coproc", "coproc ", "true", ""),
    (Shell::Posix, "arith-paren", "echo $((", "1", "))"),
    (Shell::Posix, "arith-inner", "(", "1", ")"),
    (Shell::Posix, "arith-unary", "-", "1", ""),
    (Shell::Posix, "arith-not", "!", "1", ""),
    (Shell::Posix, "arith-ternary", "a?", "1", ":2"),
    (Shell::Posix, "arith-ternary-l", "a?1:", "1", ""),
    (Shell::Posix, "arith-assign", "x=", "0", ""),
    (Shell::Posix, "arith-binary", "1+", "1", ""),
    (Shell::Posix, "arith-binary-r", "1**", "1", ""),
    (Shell::Posix, "arith-comma", "1,", "1", ""),
    (Shell::Posix, "arith-sub", "$(( 1 + ", "1", " ))"),
    (Shell::Posix, "arith-cmdsub", "$(( $(echo ", "1", ") ))"),
    (Shell::Posix, "arith-index", "a[", "1", "]"),
    (Shell::Posix, "test-paren", "( ", "a", " )"),
    (Shell::Posix, "test-not", "! ", "a", ""),
    (Shell::Posix, "test-and", "a && ", "a", ""),
    (Shell::Posix, "test-or", "a || ", "a", ""),
    (Shell::Posix, "expansion", "echo ${a:-", "x", "}"),
    (Shell::Posix, "expansion-dq", "echo \"${a:-", "x", "}\""),
    (
        Shell::Posix,
        "expansion-cmd",
        "echo ${a:-$(echo ",
        "x",
        ")}",
    ),
    (Shell::Posix, "expansion-sub", "echo ${a/", "x", "/y}"),
    (Shell::Posix, "expansion-idx", "echo ${a[", "1", "]}"),
    (Shell::Posix, "array", "a=(", "x", ")"),
    (Shell::Posix, "brace-exp", "echo {a,", "x", "}"),
    (Shell::Posix, "brace-exp-cmd", "bash {-c,", "x", "}"),
    (
        Shell::Posix,
        "dq-cmdsub-word",
        "echo a\"$(",
        "echo x",
        ")\"b",
    ),
    (Shell::Posix, "redir-cmdsub", "echo > $(", "echo x", ")"),
    (Shell::Posix, "herestring", "cat <<< $(", "echo x", ")"),
    (Shell::Posix, "and-chain", "echo x && ", "echo x", ""),
    (Shell::Posix, "or-chain", "echo x || ", "echo x", ""),
    (Shell::Posix, "semi-chain", "echo x; ", "echo x", ""),
    (Shell::Posix, "pipe-chain", "echo x | ", "cat", ""),
    (Shell::Posix, "bg-chain", "echo x & ", "echo x", ""),
    (Shell::Posix, "nl-chain", "echo x\n", "echo x", ""),
    (Shell::Posix, "pipe-amp", "echo x |& ", "cat", ""),
    (Shell::Posix, "concat", "a\"b\"", "c", ""),
    (Shell::Posix, "concat-var", "$a", "c", ""),
    (Shell::Posix, "assign-chain", "a=1 ", "echo", ""),
    (Shell::Posix, "redir-chain", ">a ", "echo", ""),
    (Shell::Posix, "wrappers", "sudo ", "rm -rf x", ""),
    (Shell::Posix, "env-wrappers", "env A=1 ", "rm -rf x", ""),
    (
        Shell::Posix,
        "find-exec",
        "find . -exec ",
        "rm -rf x \\;",
        "",
    ),
    (Shell::Posix, "xargs", "xargs ", "rm x", ""),
    (Shell::Posix, "eval-plain", "eval ", "echo x", ""),
    (Shell::Posix, "exec", "exec ", "echo x", ""),
    (Shell::Posix, "timeout", "timeout 1 ", "echo x", ""),
    (Shell::Posix, "open-paren", "(", "", ""),
    (Shell::Posix, "open-brace", "{ ", "", ""),
    (Shell::Posix, "open-if", "if ", "", ""),
    (Shell::Posix, "open-case", "case x in x) ", "", ""),
    (Shell::Posix, "open-dq", "\"$(", "", ""),
    (Shell::Posix, "open-bt", "`", "", ""),
    (Shell::Posix, "open-sq-dollar", "${a:-", "", ""),
    (Shell::Posix, "open-bracket", "[[ ", "", ""),
    (Shell::Posix, "open-arith", "((", "", ""),
    (Shell::Posix, "open-word-brace", "{", "", ""),
    (Shell::Posix, "open-word-brace-comma", "{a,", "", ""),
    (Shell::Posix, "open-heredoc", "cat <<A\n", "", ""),
    (Shell::Posix, "backslash", "\\", "a", ""),
    (Shell::Posix, "close-paren", ")", "", ""),
    (Shell::Posix, "fi", "fi ", "", ""),
    (Shell::Posix, "then", "then ", "", ""),
    (Shell::Posix, "do", "do ", "", ""),
    (Shell::Posix, "bang-word", "!", "true", ""),
    (Shell::Posix, "extglob", "echo @(", "a", ")"),
    (Shell::Posix, "extglob2", "echo a@(b|", "a", ")"),
    (Shell::Posix, "ansi", "echo $'", "a", "'"),
    (Shell::Posix, "var-brace", "${", "a", "}"),
    (Shell::Posix, "indirect", "echo ${!", "a", "}"),
    (Shell::Posix, "dollar-bracket", "echo $[", "1", "]"),
    (Shell::PowerShell, "ps-paren", "(", "1", ")"),
    (Shell::PowerShell, "ps-subexpr", "$(", "1", ")"),
    (Shell::PowerShell, "ps-array", "@(", "1", ")"),
    (Shell::PowerShell, "ps-block", "{", "1", "}"),
    (Shell::PowerShell, "ps-call-block", "& {", "rm x", "}"),
    (Shell::PowerShell, "ps-dot-block", ". {", "rm x", "}"),
    (Shell::PowerShell, "ps-hash", "@{a=", "1", "}"),
    (Shell::PowerShell, "ps-if", "if ($true) {", "rm x", "}"),
    (Shell::PowerShell, "ps-if-cond", "if (", "$true", ") {}"),
    (
        Shell::PowerShell,
        "ps-else",
        "if ($a) {} else {",
        "rm x",
        "}",
    ),
    (
        Shell::PowerShell,
        "ps-elseif",
        "if ($a) {} elseif (",
        "$a",
        ") {}",
    ),
    (
        Shell::PowerShell,
        "ps-while",
        "while ($true) {",
        "rm x",
        "}",
    ),
    (
        Shell::PowerShell,
        "ps-foreach",
        "foreach ($i in $a) {",
        "rm x",
        "}",
    ),
    (Shell::PowerShell, "ps-for", "for (;;) {", "rm x", "}"),
    (Shell::PowerShell, "ps-do", "do {", "rm x", "} while ($a)"),
    (
        Shell::PowerShell,
        "ps-switch",
        "switch ($a) { 1 {",
        "rm x",
        "} }",
    ),
    (Shell::PowerShell, "ps-try", "try {", "rm x", "} catch {}"),
    (
        Shell::PowerShell,
        "ps-finally",
        "try {} finally {",
        "rm x",
        "}",
    ),
    (
        Shell::PowerShell,
        "ps-function",
        "function f {",
        "rm x",
        "}",
    ),
    (
        Shell::PowerShell,
        "ps-foreach-obj",
        "$a | ForEach-Object {",
        "rm x",
        "}",
    ),
    (Shell::PowerShell, "ps-foreach-pct", "1 | % {", "rm x", "}"),
    (Shell::PowerShell, "ps-where", "$a | ? {", "$true", "}"),
    (
        Shell::PowerShell,
        "ps-invoke-cmd",
        "Invoke-Command {",
        "rm x",
        "}",
    ),
    (Shell::PowerShell, "ps-cast", "[int]", "1", ""),
    (Shell::PowerShell, "ps-not", "-not ", "1", ""),
    (Shell::PowerShell, "ps-bang", "!", "1", ""),
    (Shell::PowerShell, "ps-neg", "-", "1", ""),
    (Shell::PowerShell, "ps-comma", ",", "1", ""),
    (Shell::PowerShell, "ps-incr", "++", "$a", ""),
    (Shell::PowerShell, "ps-member", "$a", "", ".b"),
    (Shell::PowerShell, "ps-index", "$a", "", "[0]"),
    (Shell::PowerShell, "ps-call", "$a", "", ".b()"),
    (Shell::PowerShell, "ps-call-arg", "$a.b(", "1", ")"),
    (Shell::PowerShell, "ps-static", "[a]::b(", "1", ")"),
    (Shell::PowerShell, "ps-index-in", "$a[", "0", "]"),
    (Shell::PowerShell, "ps-string-sub", "\"$(", "1", ")\""),
    (
        Shell::PowerShell,
        "ps-string-sub-cmd",
        "echo \"$(",
        "rm x",
        ")\"",
    ),
    (Shell::PowerShell, "ps-plus", "1+", "1", ""),
    (Shell::PowerShell, "ps-list", "1,", "1", ""),
    (Shell::PowerShell, "ps-range", "1..", "1", ""),
    (Shell::PowerShell, "ps-and", "$a -and ", "$a", ""),
    (Shell::PowerShell, "ps-format", "'a' -f ", "1", ""),
    (Shell::PowerShell, "ps-assign", "$a = ", "1", ""),
    (Shell::PowerShell, "ps-pipe", "echo x | ", "cat", ""),
    (Shell::PowerShell, "ps-semi", "echo x; ", "echo x", ""),
    (Shell::PowerShell, "ps-andand", "echo x && ", "echo x", ""),
    (Shell::PowerShell, "ps-oror", "echo x || ", "echo x", ""),
    (Shell::PowerShell, "ps-nl", "echo x\n", "echo x", ""),
    (Shell::PowerShell, "ps-cmd-paren", "echo (", "echo x", ")"),
    (Shell::PowerShell, "ps-cmd-sub", "echo $(", "echo x", ")"),
    (Shell::PowerShell, "ps-cmd-arr", "echo @(", "echo x", ")"),
    (Shell::PowerShell, "ps-assign-sub", "$a = $(", "rm x", ")"),
    (Shell::PowerShell, "ps-type", "[a[", "b", "]]"),
    (Shell::PowerShell, "ps-attr", "[a(", "1", ")]"),
    (Shell::PowerShell, "ps-param", "param(", "$a", ")"),
    (Shell::PowerShell, "ps-iex", "iex ", "x", ""),
    (Shell::PowerShell, "ps-amp", "& ", "x", ""),
    (Shell::PowerShell, "ps-open-paren", "(", "", ""),
    (Shell::PowerShell, "ps-open-brace", "{", "", ""),
    (Shell::PowerShell, "ps-open-sub", "$(", "", ""),
    (Shell::PowerShell, "ps-open-hash", "@{", "", ""),
    (Shell::PowerShell, "ps-open-dq", "\"$(", "", ""),
    (Shell::PowerShell, "ps-open-if", "if ", "", ""),
    (Shell::PowerShell, "ps-open-bracket", "[", "", ""),
    (Shell::PowerShell, "ps-tick", "`", "a", ""),
    (Shell::PowerShell, "ps-redir", "echo x > ", "a", ""),
    (Shell::PowerShell, "ps-var-brace", "${", "a", "}"),
    (Shell::PowerShell, "ps-ternary", "$a ? ", "1", " : 2"),
    (Shell::PowerShell, "ps-ternary-l", "$a ? 1 : ", "1", ""),
    (Shell::PowerShell, "ps-coalesce", "$a ?? ", "1", ""),
    (Shell::PowerShell, "ps-flag", "-a ", "1", ""),
    (Shell::Cmd, "cmd-paren", "(", "echo x", ")"),
    (Shell::Cmd, "cmd-if", "if 1==1 (", "echo x", ")"),
    (Shell::Cmd, "cmd-if-bare", "if 1==1 ", "echo x", ""),
    (Shell::Cmd, "cmd-if-not", "if not ", "1==1 echo x", ""),
    (
        Shell::Cmd,
        "cmd-if-nots",
        "if 1==1 if not 2==1 ",
        "echo x",
        "",
    ),
    (
        Shell::Cmd,
        "cmd-else",
        "if 1==2 (echo y) else (",
        "echo x",
        ")",
    ),
    (
        Shell::Cmd,
        "cmd-else-bare",
        "if 1==2 (echo y) else ",
        "echo x",
        "",
    ),
    (Shell::Cmd, "cmd-for", "for %i in (a) do (", "echo x", ")"),
    (
        Shell::Cmd,
        "cmd-for-bare",
        "for %i in (a) do ",
        "echo x",
        "",
    ),
    (
        Shell::Cmd,
        "cmd-for-f",
        "for /f %i in ('",
        "echo x",
        "') do echo y",
    ),
    (Shell::Cmd, "cmd-amp", "echo x & ", "echo x", ""),
    (Shell::Cmd, "cmd-andand", "echo x && ", "echo x", ""),
    (Shell::Cmd, "cmd-oror", "echo x || ", "echo x", ""),
    (Shell::Cmd, "cmd-pipe", "echo x | ", "more", ""),
    (Shell::Cmd, "cmd-at", "@", "echo x", ""),
    (Shell::Cmd, "cmd-call", "call ", "echo x", ""),
    (Shell::Cmd, "cmd-cmdc", "cmd /c ", "echo x", ""),
    (Shell::Cmd, "cmd-start", "start /b ", "echo x", ""),
    (Shell::Cmd, "cmd-nl", "echo x\r\n", "echo x", ""),
    (Shell::Cmd, "cmd-open-paren", "(", "", ""),
    (Shell::Cmd, "cmd-caret", "^", "a", ""),
    (Shell::Cmd, "cmd-redir", "echo x > ", "a", ""),
    (Shell::Cmd, "cmd-quote", "\"", "a", ""),
    (Shell::Cmd, "cmd-percent", "%", "a", ""),
    (Shell::Cmd, "cmd-close", ")", "", ""),
];

/// The most levels of each construct of [`NESTERS`] that reads, as `(name, edge)`,
/// in the order of `NESTERS`: one more level is too deep. The flat constructs of
/// [`FLAT`] have none. Found once by halving; pinned so that the test makes two
/// readings of each, not nine.
const EDGES: &[(&str, usize)] = &[
    ("subshell", 397),
    ("cmdsub", 198),
    ("cmdsub-dq", 132),
    ("cmdsub-assign", 198),
    ("procsub", 198),
    ("brace-group", 397),
    ("if", 397),
    ("if-cond", 397),
    ("if-else", 198),
    ("elif", 198),
    ("while", 198),
    ("while-cond", 396),
    ("until", 198),
    ("for", 198),
    ("cfor", 198),
    ("select", 198),
    ("case", 198),
    ("case-word", 198),
    ("function", 198),
    ("function-kw", 198),
    ("function-sub", 198),
    ("arith-paren", 199),
    ("arith-inner", 397),
    ("arith-not", 397),
    ("arith-ternary", 397),
    ("arith-ternary-l", 397),
    ("arith-assign", 397),
    ("arith-binary", 397),
    ("arith-binary-r", 397),
    ("arith-sub", 159),
    ("arith-cmdsub", 132),
    ("test-paren", 398),
    ("test-not", 398),
    ("test-and", 398),
    ("test-or", 398),
    ("expansion", 199),
    ("expansion-dq", 133),
    ("expansion-cmd", 132),
    ("expansion-sub", 398),
    ("expansion-idx", 395),
    ("array", 400),
    ("dq-cmdsub-word", 99),
    ("redir-cmdsub", 132),
    ("herestring", 132),
    ("and-chain", 397),
    ("or-chain", 397),
    ("eval-plain", 8),
    ("open-paren", 400),
    ("open-dq", 400),
    ("open-sq-dollar", 400),
    ("open-arith", 200),
    ("extglob", 198),
    ("extglob2", 400),
    ("var-brace", 400),
    ("indirect", 400),
    ("ps-paren", 32),
    ("ps-subexpr", 29),
    ("ps-array", 29),
    ("ps-block", 25),
    ("ps-call-block", 49),
    ("ps-dot-block", 49),
    ("ps-hash", 27),
    ("ps-if", 129),
    ("ps-if-cond", 56),
    ("ps-else", 97),
    ("ps-elseif", 400),
    ("ps-while", 129),
    ("ps-foreach", 129),
    ("ps-for", 131),
    ("ps-do", 129),
    ("ps-switch", 65),
    ("ps-try", 131),
    ("ps-finally", 98),
    ("ps-function", 98),
    ("ps-foreach-obj", 39),
    ("ps-foreach-pct", 39),
    ("ps-where", 38),
    ("ps-invoke-cmd", 39),
    ("ps-cast", 128),
    ("ps-not", 193),
    ("ps-bang", 193),
    ("ps-neg", 257),
    ("ps-comma", 193),
    ("ps-incr", 129),
    ("ps-member", 386),
    ("ps-index", 377),
    ("ps-call", 386),
    ("ps-call-arg", 32),
    ("ps-static", 32),
    ("ps-index-in", 38),
    ("ps-string-sub", 25),
    ("ps-string-sub-cmd", 39),
    ("ps-plus", 386),
    ("ps-and", 387),
    ("ps-format", 386),
    ("ps-assign", 193),
    ("ps-cmd-paren", 56),
    ("ps-cmd-sub", 49),
    ("ps-cmd-arr", 49),
    ("ps-assign-sub", 26),
    ("ps-type", 96),
    ("ps-attr", 26),
    ("ps-param", 400),
    ("ps-open-paren", 400),
    ("ps-open-brace", 400),
    ("ps-open-sub", 400),
    ("ps-open-hash", 400),
    ("ps-open-dq", 400),
    ("ps-open-bracket", 400),
    ("ps-var-brace", 400),
    ("ps-flag", 193),
    ("cmd-paren", 397),
    ("cmd-if", 198),
    ("cmd-if-bare", 397),
    ("cmd-if-nots", 198),
    ("cmd-else", 132),
    ("cmd-else-bare", 198),
    ("cmd-for", 400),
    ("cmd-for-f", 400),
    ("cmd-amp", 397),
    ("cmd-andand", 397),
    ("cmd-oror", 397),
    ("cmd-pipe", 397),
    ("cmd-call", 199),
    ("cmd-cmdc", 8),
    ("cmd-open-paren", 400),
];

/// The most levels each shell of a line of [`shared_budget`] may have for the
/// whole to read, as `(name, scripts, levels)`, pinned as [`EDGES`] are: one
/// more level is too deep (or past the length limit).
const BUDGETS: &[(&str, usize, usize)] = &[
    ("subshells", 1, 198),
    ("subshells", 2, 131),
    ("subshells", 3, 98),
    ("subshells", 4, 78),
    ("subshells", 5, 65),
    ("subshells", 6, 55),
    ("subshells", 7, 48),
    ("subshells", 8, 43),
    ("ifs", 1, 198),
    ("ifs", 2, 131),
    ("ifs", 3, 98),
    ("ifs", 4, 78),
    ("ifs", 5, 65),
    ("ifs", 6, 55),
    ("ifs", 7, 48),
    ("ifs", 8, 43),
    ("cmdsubs", 1, 99),
    ("cmdsubs", 2, 65),
    ("cmdsubs", 3, 49),
    ("cmdsubs", 4, 39),
    ("cmdsubs", 5, 32),
    ("cmdsubs", 6, 27),
    ("cmdsubs", 7, 24),
    ("cmdsubs", 8, 21),
    ("python3 -c ifs", 1, 49),
    ("python3 -c ifs", 2, 32),
    ("python3 -c ifs", 3, 24),
    ("python3 -c ifs", 4, 19),
    ("python3 -c ifs", 5, 15),
    ("python3 -c ifs", 6, 13),
    ("python3 -c ifs", 7, 11),
    ("python3 -c ifs", 8, 0),
    ("python3 -c cmdsubs", 1, 24),
    ("python3 -c cmdsubs", 2, 16),
    ("python3 -c cmdsubs", 3, 12),
    ("python3 -c cmdsubs", 4, 9),
    ("python3 -c cmdsubs", 5, 7),
    ("python3 -c cmdsubs", 6, 6),
    ("python3 -c cmdsubs", 7, 5),
    ("python3 -c cmdsubs", 8, 0),
    ("python3 heredoc ifs", 1, 48),
    ("python3 heredoc ifs", 2, 32),
    ("python3 heredoc ifs", 3, 23),
    ("python3 heredoc ifs", 4, 18),
    ("python3 heredoc ifs", 5, 15),
    ("python3 heredoc ifs", 6, 13),
    ("python3 heredoc ifs", 7, 11),
    ("python3 heredoc ifs", 8, 0),
    ("python3 heredoc cmdsubs", 1, 24),
    ("python3 heredoc cmdsubs", 2, 16),
    ("python3 heredoc cmdsubs", 3, 11),
    ("python3 heredoc cmdsubs", 4, 9),
    ("python3 heredoc cmdsubs", 5, 7),
    ("python3 heredoc cmdsubs", 6, 6),
    ("python3 heredoc cmdsubs", 7, 5),
    ("python3 heredoc cmdsubs", 8, 0),
];

/// The constructs of [`NESTERS`] that read at every count tried, flat ones
/// that have no edge to hold, sorted.
const FLAT: &[&str] = &[
    "ansi",
    "arith-comma",
    "arith-index",
    "arith-unary",
    "assign-chain",
    "backslash",
    "bang-word",
    "bg-chain",
    "brace-exp",
    "brace-exp-cmd",
    "close-paren",
    "cmd-at",
    "cmd-caret",
    "cmd-close",
    "cmd-for-bare",
    "cmd-if-not",
    "cmd-nl",
    "cmd-percent",
    "cmd-quote",
    "cmd-redir",
    "cmd-start",
    "concat",
    "concat-var",
    "coproc",
    "do",
    "dollar-bracket",
    "env-wrappers",
    "exec",
    "fi",
    "find-exec",
    "negate",
    "nl-chain",
    "open-brace",
    "open-bracket",
    "open-bt",
    "open-case",
    "open-heredoc",
    "open-if",
    "open-word-brace",
    "open-word-brace-comma",
    "pipe-amp",
    "pipe-chain",
    "ps-amp",
    "ps-andand",
    "ps-coalesce",
    "ps-iex",
    "ps-list",
    "ps-nl",
    "ps-open-if",
    "ps-oror",
    "ps-pipe",
    "ps-range",
    "ps-redir",
    "ps-semi",
    "ps-ternary",
    "ps-ternary-l",
    "ps-tick",
    "redir-chain",
    "semi-chain",
    "then",
    "time",
    "timeout",
    "wrappers",
    "xargs",
];

/// `middle` inside `count` of `open` and `close`.
fn nest(open: &str, middle: &str, close: &str, count: usize) -> String {
    format!("{}{middle}{}", open.repeat(count), close.repeat(count))
}

/// A line of a nesting construct of `shell` in the form its grammar reads:
/// arithmetic inside `$(( … ))` and a test inside `[[ … ]]`.
fn nested_line(name: &str, open: &str, middle: &str, close: &str, count: usize) -> String {
    let body = nest(open, middle, close, count);
    if name.starts_with("arith-") && !matches!(name, "arith-paren" | "arith-sub" | "arith-cmdsub") {
        format!("echo $(( {body} ))")
    } else if name.starts_with("test-") {
        format!("[[ {body} ]]")
    } else {
        body
    }
}

fn paths_of(shell: Shell) -> Paths {
    if shell == Shell::Posix {
        posix()
    } else {
        windows()
    }
}

/// Every reading of `line` the guard offers, as a caller makes them.
fn read_every_way(line: &str, shell: Shell) {
    let paths = paths_of(shell);
    let _ = classify(line, shell, &paths);
    let _ = effect(line, shell, &paths);
    let _ = explain(line, shell, &paths);
    let _ = locate(line, shell, &paths);
}

/// Whether the guard stops at `line` for nesting too deeply.
fn too_deep(line: &str, shell: Shell) -> bool {
    classify(line, shell, &paths_of(shell))
        .findings()
        .iter()
        .any(|finding| finding.reason.contains("too deeply"))
}

/// Lines of each nesting construct at the most levels the guard reads and at
/// one more, each within the length limit, and the names of the constructs
/// that read at every count there is (flat ones, which have no edge). Each
/// edge is pinned in [`EDGES`] and checked here, on a thread with room for a
/// reading of any depth: it reads at the edge and is too deep one past it.
fn nesters_at_their_edge(
    nesters: &[(Shell, &str, &str, &str, &str)],
) -> (Vec<(String, Shell, String)>, Vec<String>) {
    let mut lines = Vec::new();
    let mut flat = Vec::new();
    for &(shell, name, open, middle, close) in nesters {
        let unit = (open.len() + close.len()).max(1);
        // A level of the tree is at least a bracket, so none reads past 400.
        let most = ((MAX_LINE - 128 - middle.len()) / unit).min(MAX_TREE_DEPTH + 1);
        let line = |count: usize| nested_line(name, open, middle, close, count);
        let Some(&(_, edge)) = EDGES.iter().find(|(pinned, _)| *pinned == name) else {
            // A construct with no edge pinned must read at every count.
            assert!(
                !too_deep(&line(most), shell),
                "{name} is too deep at {most} levels and has no edge in EDGES: add `(\"{name}\", n)`, n the most levels that read"
            );
            flat.push(name.to_string());
            continue;
        };
        assert!(
            !too_deep(&line(edge), shell),
            "{name} is too deep at its pinned edge of {edge} levels: it now reads fewer; lower its entry in EDGES to the most levels that read"
        );
        assert!(
            too_deep(&line(edge + 1), shell),
            "{name} reads at {} levels, one past its pinned edge of {edge}: raise its entry in EDGES to the most levels that read (or move it to FLAT if it reads at {most})",
            edge + 1
        );
        for count in [edge, edge + 1] {
            lines.push((format!("{name} x {count}"), shell, line(count)));
        }
    }
    (lines, flat)
}

/// `line` as the one word of `starter`, in single quotes.
fn quoted(line: &str) -> String {
    format!("'{}'", line.replace('\'', "'\\''"))
}

/// `line` as the one word of `sh -c`, in double quotes.
fn double_quoted(line: &str) -> String {
    format!(
        "\"{}\"",
        line.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('$', "\\$")
            .replace('`', "\\`")
    )
}

/// Lines in which a script starts a script, `levels` times, each inside
/// `count` of a nesting construct: the scripts are read while the walk of
/// the lines around them is still on the stack.
fn scripts_in_scripts() -> Vec<(String, Shell, String)> {
    let mut lines = Vec::new();
    let mut add = |name: String, shell: Shell, line: String| {
        assert!(line.len() <= MAX_LINE, "{name}: {}", line.len());
        lines.push((name, shell, line));
    };
    let count = 397;
    // A shell in a shell, as a word in single or double quotes, `eval`, a
    // trap, and the command a variable sets.
    for (name, open, close) in [
        ("subshells", "( ", " )"),
        ("ifs", "if true; then ", "; fi"),
        ("cmdsubs", "echo $(", ")"),
    ] {
        for (starter, quote) in [
            ("sh -c", double_quoted as fn(&str) -> String),
            ("sh -c", quoted),
            ("eval", quoted),
            ("trap", quoted),
            ("GIT_SSH_COMMAND=", quoted),
        ] {
            for levels in [1, 2, 8] {
                let mut line = nest(open, "echo x", close, count);
                let mut fits = true;
                for _ in 0..levels {
                    let script = quote(&line);
                    let word = match starter {
                        "trap" => format!("trap {script} EXIT"),
                        "GIT_SSH_COMMAND=" => format!("GIT_SSH_COMMAND={script} git fetch"),
                        _ => format!("{starter} {script}"),
                    };
                    line = nest(open, &word, close, count);
                    // Quotes in quotes grow by their escapes at each level.
                    fits = fits && line.len() <= MAX_LINE;
                }
                if fits {
                    add(format!("{starter} {name} x {levels}"), Shell::Posix, line);
                }
            }
        }
    }
    // PowerShell: a script of `iex` or `pwsh -c` inside a long chain of
    // assignments, and `iex` in blocks of `if`.
    for runner in ["iex", "pwsh -c"] {
        for levels in [1, 4, 8] {
            let mut line = "$a = ".repeat(150) + "1";
            for _ in 0..levels {
                line = format!(
                    "{}{runner} '{}'",
                    "$a = ".repeat(150),
                    line.replace('\'', "''")
                );
            }
            add(
                format!("{runner} assignments x {levels}"),
                Shell::PowerShell,
                line,
            );
        }
    }
    for count in [10, 24, 26] {
        let mut line = nest("if ($true) {", "rm x", "}", count);
        for _ in 0..7 {
            line = nest(
                "if ($true) {",
                &format!("iex '{}'", line.replace('\'', "''")),
                "}",
                count,
            );
        }
        add(format!("iex ifs {count} x 7"), Shell::PowerShell, line);
    }
    // cmd: `call` as far as it reads, and `cmd /c` around each kind.
    add(
        "call x 199".to_string(),
        Shell::Cmd,
        "call ".repeat(199) + "echo x",
    );
    for (name, open) in [("call", "call "), ("if", "if 1==1 "), ("and", "echo x && ")] {
        for levels in [1, 2, 4, 8] {
            for count in [50, 100, 199] {
                let mut line = format!("{}echo x", open.repeat(count));
                for _ in 0..levels {
                    line = format!("{}cmd /c \"{line}\"", open.repeat(count));
                }
                if line.len() <= MAX_LINE {
                    add(
                        format!("cmd /c {name} {count} x {levels}"),
                        Shell::Cmd,
                        line,
                    );
                }
            }
        }
    }
    lines
}

/// `inner` inside `count` of `open` and `close`, inside a shell of `sh -c`
/// inside the same, `scripts` times: the line and its scripts share the
/// budget of levels.
fn scripts_under(open: &str, close: &str, inner: &str, scripts: usize, count: usize) -> String {
    let mut line = nest(open, inner, close, count);
    for _ in 0..scripts {
        line = nest(open, &format!("sh -c {}", quoted(&line)), close, count);
    }
    line
}

/// Lines at the worst case of the shared budget: `scripts` shells in shells,
/// each inside as many levels as the whole still reads (about 400 over
/// `scripts + 1`, the most the sum of the levels allows each), where
/// `scripts_in_scripts` has each inside 397, and the inner scripts are
/// refused at once. Subshells, `if`s and `$(…)`s around `echo x`, and around
/// Python as `-c` and as a here-document, whose code is read only under
/// 100 levels of the line.
fn shared_budget() -> Vec<(String, Shell, String)> {
    let code = format!("x = {}\n", nest("(", "a", ")", 399));
    let python_c = format!("python3 -c {}", quoted(&code));
    let here_document = format!("python3 <<'EOF'\n{code}EOF\n");
    let mut lines = Vec::new();
    for (name, open, close, inner) in [
        ("subshells", "( ", " )", "echo x"),
        ("ifs", "if true; then ", "; fi", "echo x"),
        ("cmdsubs", "echo $(", ")", "echo x"),
        ("python3 -c ifs", "if true; then ", "; fi", &*python_c),
        ("python3 -c cmdsubs", "echo $(", ")", &*python_c),
        // A `;` after the delimiter's line is an error: `fi` takes its own.
        (
            "python3 heredoc ifs",
            "if true; then ",
            "\nfi",
            &*here_document,
        ),
        ("python3 heredoc cmdsubs", "echo $(", ")", &*here_document),
    ] {
        for scripts in 1..=8 {
            // The most levels each script may have for the whole to read,
            // pinned in `BUDGETS`.
            let pinned = BUDGETS
                .iter()
                .find(|(pinned, count, _)| *pinned == name && *count == scripts);
            assert!(
                pinned.is_some(),
                "{name} x {scripts} has no entry in BUDGETS: add `(\"{name}\", {scripts}, n)`, n the most levels that read"
            );
            let low = pinned.map_or(0, |&(_, _, low)| low);
            let refused = |at: usize| {
                let line = scripts_under(open, close, inner, scripts, at);
                line.len() > MAX_LINE || too_deep(&line, Shell::Posix)
            };
            // Zero levels is the floor of the search: it is read, not checked.
            assert!(
                low == 0 || !refused(low),
                "{name} x {scripts} does not read at its pinned {low} levels: lower its entry in BUDGETS to the most levels that read"
            );
            assert!(
                refused(low + 1),
                "{name} x {scripts} reads at {} levels, one past its pinned {low}: raise its entry in BUDGETS to the most levels that read",
                low + 1
            );
            let line = scripts_under(open, close, inner, scripts, low);
            assert!(line.len() <= MAX_LINE, "{name} x {scripts}: {}", line.len());
            lines.push((format!("{name} x {scripts} x {low}"), Shell::Posix, line));
        }
    }
    lines
}

/// Inline code of Python under subshells, just below and above the levels
/// the guard reads code under, and under 390 of them, as a here-document and
/// as `python3 -c`.
fn code_under_subshells() -> Vec<(String, Shell, String)> {
    let code = format!("x = {}\n", nest("(", "a", ")", 399));
    let mut lines = Vec::new();
    for count in [0, 90, 98, 99, 100, 101, 150, 390] {
        let (open, close) = ("( ".repeat(count), " )".repeat(count));
        lines.push((
            format!("python3 heredoc under {count}"),
            Shell::Posix,
            format!("{open}python3 <<'EOF'\n{code}EOF\n{close}"),
        ));
        lines.push((
            format!("python3 -c under {count}"),
            Shell::Posix,
            format!("{open}python3 -c {}{close}", quoted(&code)),
        ));
    }
    lines
}

#[test]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the readings run on a thread with a small stack"
)]
fn nesting_at_its_deepest_readable_count_fits_a_small_stack() {
    // The constructs are read in parts, on the machine's cores: each part
    // finds its edges on a thread with room for any reading, and reads them
    // on a thread of [`STACK`] bytes.
    let workers: Vec<_> = (0..8)
        .map(|worker| {
            let part: Vec<_> = NESTERS.iter().copied().skip(worker).step_by(8).collect();
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn(move || {
                    let (lines, flat) = nesters_at_their_edge(&part);
                    std::thread::Builder::new()
                        .stack_size(STACK)
                        .spawn(move || {
                            for (_, shell, line) in &lines {
                                read_every_way(line, *shell);
                            }
                        })
                        .unwrap()
                        .join()
                        .unwrap();
                    flat
                })
                .unwrap()
        })
        .collect();
    let mut flat: Vec<String> = workers
        .into_iter()
        .flat_map(|worker| worker.join().unwrap())
        .collect();
    flat.sort();
    // The constructs with no edge to hold: each reads at every count the line
    // allows, or at 401, past the depth any reading has. A construct that
    // joins them, or leaves them, is a change to look at.
    assert_eq!(flat, FLAT, "constructs that never reach the limit");
}

#[test]
#[allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the readings run on a thread with a small stack"
)]
fn scripts_in_scripts_and_code_under_shells_fit_a_small_stack() {
    // The lines are found on a thread with room for a reading of any depth,
    // and read on one of [`STACK`] bytes.
    let lines = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            let mut lines = scripts_in_scripts();
            lines.extend(shared_budget());
            lines.extend(code_under_subshells());
            lines
        })
        .unwrap()
        .join()
        .unwrap();
    // Each line is read on a thread of [`STACK`] bytes, in parts on the
    // machine's cores.
    let lines = std::sync::Arc::new(lines);
    let readers: Vec<_> = (0..8)
        .map(|worker| {
            let lines = std::sync::Arc::clone(&lines);
            std::thread::Builder::new()
                .stack_size(STACK)
                .spawn(move || {
                    for (_, shell, line) in lines.iter().skip(worker).step_by(8) {
                        read_every_way(line, *shell);
                    }
                })
                .unwrap()
        })
        .collect();
    for reader in readers {
        reader.join().unwrap();
    }
}
