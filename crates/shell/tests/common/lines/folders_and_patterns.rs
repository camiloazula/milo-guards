//! Lines of folders, find expressions, operator runs, LaTeX rows and rspec patterns.

use super::super::filled;
use super::calls_and_names::names;

/// Returns `count` folders, each followed by a space.
///
/// Each is the folder searched, spelled its own way and ending in `//`.
pub fn distinct_folders(count: usize) -> String {
    (0..count)
        .map(|at| format!("s{at}/..// "))
        .collect::<Vec<_>>()
        .concat()
}

/// Returns a line of a shape, and how it is made for a size.
pub type Shape = (&'static str, fn(usize) -> String);

/// `find` expressions of about a size that delete `.git/HEAD` below the folder
/// searched.
///
/// Their name and path patterns are asked of every name `.git` holds. A path
/// pattern is asked again for each folder.
pub const FIND_EXPRESSIONS: [Shape; 11] = [
    ("names joined by -o", |size| {
        format!("find . {}-delete", filled("-name HEAD -o ", size, 20))
    }),
    ("negations", |size| {
        format!("find . {}-name HEAD -delete", filled("! ", size, 30))
    }),
    ("brackets", |size| {
        let open = filled("( ", size / 2, 20);
        format!(
            "find . {open}-name HEAD{} -delete",
            " )".repeat(open.len() / 2)
        )
    }),
    ("folders and a path test", |size| {
        format!("find {}-path '*/HEAD' -delete", filled(". ", size, 30))
    }),
    ("folders and path tests", |size| {
        let half = size / 2;
        format!(
            "find {}{}-delete",
            filled(". ", half, 20),
            filled("-path '*/x' -o ", half, 20)
        )
    }),
    ("a long name pattern", |size| {
        format!("find . -name '{}' -delete", filled("*a", size, 30))
    }),
    ("a long path pattern", |size| {
        format!("find . -path '{}' -delete", filled("*a", size, 30))
    }),
    ("prunes", |size| {
        format!(
            "find . {}-name HEAD -exec rm {{}} +",
            filled("-name .git -prune -o ", size, 40)
        )
    }),
    ("tests and actions", |size| {
        format!(
            "find . {}-delete",
            filled("-type f -print -mtime 1 , ", size, 20)
        )
    }),
    // A folder ending in `//` spells `.git` three ways, a bracket reads the
    // pattern twice, and `*?` keeps every position of it live.
    (
        "folders spelled three ways and a live path pattern",
        |size| {
            let half = size / 2;
            format!(
                "find {}-ipath '{}[Z]' -delete",
                filled(".// ", half, 20),
                filled("*?", half, 20)
            )
        },
    ),
    ("distinct folders and a live path pattern", |size| {
        let half = size / 2;
        // Each is the folder searched, spelled its own way.
        let folders = distinct_folders(half / 12);
        format!(
            "find {folders}-ipath '{}[Z]' -delete",
            filled("*?", half, 20)
        )
    }),
];

/// Returns `unit` repeated after `head` to fill `size` bytes.
///
/// There is no `unit` when `head` fills it already.
pub fn after(head: &str, unit: &str, size: usize) -> String {
    let count = size.saturating_sub(head.len()) / unit.len();
    format!("{head}{}", unit.repeat(count))
}

/// Returns PowerShell lines that set a command's name many times, then use it.
///
/// Each row is the head that sets it, the use repeated after it ([`after`]),
/// and whether the line is risky. Every command may run any of the targets the
/// line sets its name to. So the readings are bounded, and past the bound the
/// line is unreadable. Targets of the name's own key add no reading. So they
/// never run the bound out, and a line of them is not held risky.
pub fn names_set_many_times() -> [(String, &'static str, bool); 4] {
    let mut many = String::new();
    for at in 0..100 {
        let at = at.to_string();
        many.push_str(&["Set-Alias x t", &at, "; Set-Alias t", &at, " y; "].concat());
    }
    let mut same = String::new();
    for at in 0..64 {
        same.push_str(&["Set-Alias x C:\\a", &at.to_string(), "\\x.exe; "].concat());
    }
    [
        (many, "x ~; ", true),
        ("Set-Alias x Remove-Item; ".to_string(), "x b; ", true),
        (same.clone(), "x; ", false),
        (same, "x | x | x | x; ", false),
    ]
}

/// Returns a copy into a long pattern of `part` folders (`a*/`, `**/`) inside the
/// workspace.
///
/// It is about `size` bytes and ends in `last`. Each part may be where a place
/// a tool runs on its own starts, such as `.vscode/tasks.json`. Checked
/// naively, that takes time in the square of the parts for every place on the
/// list.
pub fn long_pattern_copy(size: usize, part: &str, last: &str) -> String {
    let head = "cp x src/";
    format!(
        "{head}{}{last}",
        filled(part, size, head.len() + last.len())
    )
}

/// The parts of the shapes of [`operator_run`].
///
/// They are what a here-document body, and the words of a line, are made of.
///
/// They are runs of the operator characters of a pipeline, escaped and not. The
/// bash grammar reads them as a pipeline of thousands of stages ending in an
/// error. The runs are:
/// - `\||`: a pipe that is escaped and one that is not;
/// - `\;a|` and `\&a|`: a `;` or an `&` that ends nothing;
/// - `a|`: the plain pipeline, which a body of text hides from the count, and a
///   line that starts with the delimiter does not.
pub const OPERATOR_RUNS: [&str; 5] = ["\\||", "\\|\\||", "\\;a|", "\\&a|", "a|"];

/// The head and the tail that hold the run in each shape of [`operator_run`].
///
/// The first holders are:
/// - a here-document with a quoted delimiter;
/// - one with an unquoted delimiter;
/// - one with `<<-`;
/// - one read by an interpreter;
/// - plain words, with no here-document at all.
///
/// Then come here-documents whose body the grammar ends early. The grammar ends
/// it at a line that starts with the delimiter, after the blanks it skips at
/// the start of every line. It reads the rest of that line, and what follows,
/// as code. The shell reads the body on to the line that is the delimiter. The
/// line starts with:
/// - `MILOEOF` and the run;
/// - `MILOEOF` and a blank, a `\r` or a `;`;
/// - a space, tabs or spaces before `MILOEOF`.
///
/// That line also appears in the second of two here-documents, and in a
/// substitution in a string.
pub const OPERATOR_HOLDERS: [(&str, &str); 19] = [
    ("cat <<'MILOEOF'\n", "\nMILOEOF"),
    ("cat <<MILOEOF\n", "\nMILOEOF"),
    ("cat <<-MILOEOF\n", "\nMILOEOF"),
    ("python3 <<'MILOEOF'\n", "\nMILOEOF"),
    ("echo ", ""),
    ("cat <<'MILOEOF'\nMILOEOF", "\nMILOEOF"),
    ("cat <<'MILOEOF'\nMILOEOF ", "\nMILOEOF"),
    ("cat <<'MILOEOF'\nMILOEOF\r", "\nMILOEOF"),
    ("cat <<MILOEOF\nMILOEOF ", "\nMILOEOF"),
    ("cat <<-MILOEOF\n\t\tMILOEOF ", "\nMILOEOF"),
    ("cat <<MILOEOF >a\nMILOEOF;", "\nMILOEOF"),
    ("cat <<'MILOEOF'\n MILOEOF", "\nMILOEOF"),
    ("cat <<'MILOEOF'\n MILOEOF ", "\nMILOEOF"),
    ("cat <<-'MILOEOF'\n  MILOEOF ", "\nMILOEOF"),
    ("python3 <<'MILOEOF'\n\tMILOEOF ", "\nMILOEOF"),
    ("python3 <<'MILOEOF'\nMILOEOF ", "\nMILOEOF"),
    ("cat <<'A' <<'MILOEOF'\nx\nA\nMILOEOF ", "\nMILOEOF"),
    ("cat <<'MILOEOF' <<'B'\nMILOEOF ", "\nB\nB"),
    ("echo \"$(cat <<'MILOEOF'\nMILOEOF ", "\nMILOEOF\n)\""),
];

/// Returns `unit` repeated between the head and the tail of `holder`, filling
/// `size` bytes.
///
/// The unit is a shape of [`OPERATOR_RUNS`] in one of [`OPERATOR_HOLDERS`].
/// Uncounted, the memory the grammar takes for such a line grows with the
/// square of its length: 4 GB at 64 KiB. The program that reads the body does
/// not matter.
pub fn operator_run(holder: (&str, &str), unit: &str, size: usize) -> String {
    let (head, tail) = holder;
    format!(
        "{head}{}{tail}",
        filled(unit, size, head.len() + tail.len())
    )
}

/// Whether the grammar reads the run of [`operator_run`] in `holder` as code.
///
/// Then the count of pipes stops it.
///
/// It does not where the run is the body of a here-document that starts with
/// it, and `unit` does not start with a backslash. There, `a|` repeated is
/// text, a literal to the shell and to the count.
pub fn operator_run_is_code(holder: (&str, &str), unit: &str) -> bool {
    unit.starts_with('\\') || !holder.0.ends_with('\n')
}

/// The rows of a LaTeX body, in each shape of [`latex_rows`].
///
/// Each shape is a `head`, a `row` and a `tail`.
///
/// The rows end in `\\` and a line break. They hold the pipes of an absolute
/// value, `|x|` and `\|x\|`. A pipeline of the grammar's reading would count
/// those if the line break joined the lines.
pub const LATEX_ROWS: [(&str, &str, &str); 3] = [
    (
        "cat <<'EOF' > a.tex\n\\section{A}\n",
        "$|x| + |y|$ \\\\\n",
        "EOF",
    ),
    (
        "cat <<'EOF' > a.tex\n\\begin{equation}\n",
        "x|a|+|b \\\\\n",
        "\\end{equation}\nEOF",
    ),
    (
        "cat <<'EOF' > a.tex\n",
        "\\|x\\| \\le \\|y\\| \\\\\n",
        "EOF",
    ),
];

/// Returns `row` repeated between `head` and `tail` to fill `size` bytes.
///
/// The sample is one of [`LATEX_ROWS`].
pub fn latex_rows(sample: (&str, &str, &str), size: usize) -> String {
    let (head, row, tail) = sample;
    format!("{head}{}{tail}", filled(row, size, head.len() + tail.len()))
}

/// An `&` after an escaped character, which does not make a redirect with it.
///
/// The forms are `\|&`, `\>&` and `\<&`.
pub const ESCAPED_REDIRECTS: [&str; 3] = ["\\|&", "\\>&", "\\<&"];

/// Returns the lines of a trap that sets variables Ruby loads code through.
///
/// Commands come after the trap.
///
/// Read naively, these take time in the square of their length. Each row is a
/// name and a line of about `size` bytes. The rows are:
/// - a trap before each command;
/// - a trap with three variables before each `rake`;
/// - a hundred traps nested in loops, with `rake` in the innermost.
pub fn loader_trap_runs(size: usize) -> [(&'static str, String); 3] {
    let nested_head = "trap 'export RUBYOPT=-r/x' DEBUG; for i in 1; do ".repeat(100);
    let nested_tail = "done; ".repeat(100);
    [
        (
            "a trap that sets a loader before each command",
            filled("trap 'export RUBYOPT=-r/x' DEBUG; true; ", size, 0),
        ),
        (
            "a trap that sets three loaders before each rake",
            filled(
                "trap 'export IRBRC=/a PRYRC=/b RUBYOPT=-r/x' DEBUG; rake; ",
                size,
                0,
            ),
        ),
        (
            "traps nested in loops, with rake in the innermost",
            format!(
                "{nested_head}{}{nested_tail}",
                filled("rake; ", size, nested_head.len() + nested_tail.len(),)
            ),
        ),
    ]
}

/// Returns the patterns of `rspec -P` of about `size` bytes, each with its
/// name.
///
/// Each pattern is dynamic.
///
/// Read naively, they take more time and memory than the line is long. That
/// happens when each brace group is copied into every one of its alternatives
/// and nested ones are rescanned. It also happens when a path that expands to
/// nothing is dropped without being counted.
///
/// A value of `size` bytes is only known by its length. So the first four rows
/// are one long value:
/// - a group of as many empty alternatives as a line holds, before a long tail;
/// - the same, after a name and before a tail of folders;
/// - braces opened and closed one inside another;
/// - groups of one alternative, one after another.
///
/// The last three rows repeat a value short enough to be expanded, as many
/// times as the line holds:
/// - empty alternatives in groups inside groups;
/// - empty alternatives in groups;
/// - a run of 3000 bytes, then six groups of two alternatives and fifty-seven
///   of one, which each step of the expansion walks.
pub fn rspec_pattern_shapes(size: usize) -> [(&'static str, String); 7] {
    let half = |head: &str, tail: &str| (size - head.len() - tail.len() - 8) / 2;
    let (head, tail) = ("rspec -P '{", "'");
    let each = half(head, tail);
    let commas = ",".repeat(each);
    let after_name = ("rspec -P 'x{", "/a".repeat(each / 2));
    let rspec = |value: String| format!("rspec{}", filled(&format!(" -P '{value}'"), size, 5));
    [
        (
            "a group of empty alternatives before a long tail",
            format!("{head}{commas}}}{}{tail}", "a".repeat(each)),
        ),
        (
            "a group of empty alternatives before folders",
            format!("{}{commas}}}{}{tail}", after_name.0, after_name.1),
        ),
        (
            "braces nested to the length of the line",
            format!("rspec -P '{}x{}'", "{".repeat(each), "}".repeat(each)),
        ),
        (
            "groups of one alternative one after another",
            format!("rspec -P '{}'", filled("{a}", size, 12)),
        ),
        (
            "many values of empty alternatives in groups inside groups",
            rspec("{{,},}".repeat(32)),
        ),
        (
            "many values of groups of empty alternatives",
            rspec("{,}".repeat(64)),
        ),
        (
            "many values of groups of two and one alternatives after a long run",
            rspec(format!(
                "{}{}{}",
                "d".repeat(3_000),
                "{a,b}".repeat(6),
                "{c}".repeat(57),
            )),
        ),
    ]
}
