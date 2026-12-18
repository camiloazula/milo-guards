//! Lines built at the bounds of the scan, run on a small stack.

use crate::common::posix;
use crate::{MAX_LEN, MAX_LINE, MAX_TREE_DEPTH, STACK};
use milo_guards_shell::{effect, judge, Shell};

/// Returns code at the bounds of the reader's scan before a parse, as `(python,
/// code)`.
///
/// Each is within the length limit.
///
/// The rows are:
/// - code nested just within the depth the scan lets through, by each opener it
///   counts;
/// - the `await`s before a `/`, and the stars where Python allows none, that
///   the scan lets through, nested the same way;
/// - chains no scan counts;
/// - shapes the scan refuses.
pub(crate) fn at_the_bounds() -> Vec<(bool, String)> {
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
        // Spaces the grammars pass over, and the lexers' own comments.
        //
        // A scan that read these otherwise would find no mark and no depth in
        // them. The rows are:
        // - a zero-width space between an operator and its star;
        // - a zero-width space between an `await` and its `/`;
        // - an HTML-like comment holding a backtick;
        // - a comment holding a `>` in a JSX tag;
        // - a backtick before a triple quote in Python.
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

/// Returns Ruby at the bounds of the reader's scan before a parse.
///
/// Each is within the length limit.
///
/// The rows are:
/// - code nested just within the depth the scan lets through, by each opener it
///   counts;
/// - as many heredocs as the scanner holds;
/// - a path worked out of a chain the reader follows;
/// - chains no scan counts;
/// - shapes the scan refuses.
///
/// The openers are brackets, the blocks of `begin`, `do` and `->`, and literals
/// and their `#{…}` fields. Literals count as deep as the grammar's scanner
/// holds them.
pub(crate) fn ruby_at_the_bounds() -> Vec<String> {
    let deep = MAX_TREE_DEPTH - 1;
    let fill = |head: &str, unit: &str, tail: &str| {
        let count = (MAX_LEN - 64 - head.len() - tail.len()) / unit.len();
        format!("{head}{}{tail}\n", unit.repeat(count))
    };
    // As many levels as fit the length limit, at most `count`.
    //
    // A block of `begin` and `end` takes ten bytes, so the limit holds fewer
    // than the depth the scan allows.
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
                let _ = judge(&line, Shell::Posix, &paths);
                let _ = effect(&line, Shell::Posix, &paths);
            }
            for line in &lines {
                let paths = posix();
                let _ = judge(line, Shell::Posix, &paths);
                let _ = effect(line, Shell::Posix, &paths);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Returns lines with brace lists at the bounds of their expansion.
///
/// Each is within the length limit.
///
/// They are lists nested in one word, to the most it spells out and past it.
/// They also include a word of as many lists as the length limit allows, and a
/// list in a shell inside shells.
pub(crate) fn brace_lists_at_the_bounds() -> Vec<String> {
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
                let _ = judge(line, Shell::Posix, &paths);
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
            let _ = judge(&line, Shell::Posix, &paths);
            let _ = effect(&line, Shell::Posix, &paths);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Returns Ruby that takes tree-sitter-ruby's scanner to the assertion that
/// aborts.
///
/// Each holds a heredoc's word longer than the scanner holds. Each comes after
/// a context that a scan before a parse could misread:
/// - a `%` literal, `__dir__`, `__END__` or `=begin`;
/// - a `/` after a value, or a quoted word;
/// - white space or a character Ruby or the grammar reads otherwise: a no-break
///   space, U+3000, a zero-width space, U+FEFF, U+2028, an em space, `\v`, `\f`
///   or `\r`.
///
/// The raw text alone refuses each.
pub(crate) fn ruby_crashes() -> Vec<String> {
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
