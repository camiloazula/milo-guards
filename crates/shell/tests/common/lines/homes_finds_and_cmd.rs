//! Lines of homes set from the working folder, finds in finds and `cmd` commands.

use super::super::filled;
use super::calls_and_names::chain;
use super::folders_and_patterns::{after, Shape};

/// The shapes of [`HOME_FROM_PWD`], of about `size`: a home set from the
/// working folder, over and over.
///
/// The home is set by `export HOME=$PWD`, each time followed by the `git` that
/// reads it. Before it is a head of folders the line may be in
/// (`cd /tmp/a0 || true; …`), or a `cd` in each unit.
///
/// The values are a place git reads config from. Each is judged once for each
/// `git`, against every one before it. So they are no more than the line has,
/// however many folders it may be in.
///
/// Values that each differ (`export HOME=$PWD/a<n>`) are read in more than
/// linear time. So is any variable git reads, since every value before a `git`
/// is read for it. That shape is not timed here.
pub fn homes_from_the_working_folder(
    size: usize,
    head: &str,
    unit: impl Fn(usize) -> String,
) -> String {
    let mut line = head.to_string();
    for at in 0.. {
        let next = unit(at);
        if line.len() + next.len() > size {
            break;
        }
        line.push_str(&next);
    }
    line
}

/// Eight `cd … || true`, so the line may be in as many folders, then the unit
/// as many times as fit.
pub const MANY_FOLDERS: &str =
    "cd /tmp/a0 || true; cd /tmp/a1 || true; cd /tmp/a2 || true; cd /tmp/a3 || true; \
     cd /tmp/a4 || true; cd /tmp/a5 || true; cd /tmp/a6 || true; cd /tmp/a7 || true; ";

/// A shape of [`homes_from_the_working_folder`]: its name, the head and the
/// unit of the `at`th.
pub type HomeShape = (&'static str, &'static str, fn(usize) -> String);

/// The shapes of [`homes_from_the_working_folder`].
pub const HOME_FROM_PWD: [HomeShape; 2] = [
    (
        "the same home from $PWD after eight folders",
        MANY_FOLDERS,
        |_| "export HOME=$PWD; git status; ".to_string(),
    ),
    (
        "a home from $PWD after a cd to a folder of its own each",
        "",
        |at| format!("cd d{at}; export HOME=$PWD; git status; "),
    ),
];

/// `find -exec find …` lines whose arguments weigh a lot, each named, and each
/// at most 64 KB.
///
/// The work of `find -exec` is the bytes it builds, not the arguments it hands
/// on. So a few arguments of many `{}` each, or one big one, would blow up a
/// budget counted in arguments.
pub fn finds_in_finds_of_heavy_arguments() -> [(&'static str, String); 4] {
    let levels = |places: &str, each: usize, last: &str| {
        let mut line = format!("find {places}");
        for _ in 0..each {
            line += "-exec find . . . . . . . . ";
        }
        line + last
    };
    [
        // One place of a thousand bytes, four levels of eight places, and an
        // argument of a thousand `{}`: a megabyte for each of 4,096 runs.
        (
            "levels of long arguments",
            levels(
                &format!("{} ", "a".repeat(1_000)),
                4,
                &format!("-exec echo {} \\;", "{}".repeat(1_000)),
            ),
        ),
        // One place of 25,000 bytes and one argument of 17,000 `{}`: 425 MB.
        (
            "one huge argument",
            format!(
                "find {} -exec echo {} \\;",
                "a".repeat(25_000),
                "{}".repeat(17_000)
            ),
        ),
        // The same, with twelve levels in front.
        (
            "one huge argument, deeper",
            format!(
                "find {} {}-exec echo {} \\;",
                "a".repeat(25_000),
                "-exec find . ".repeat(12),
                "{}".repeat(17_000)
            ),
        ),
        // Eight places and seven levels, then a script of 55 KB.
        (
            "a script at the bottom",
            format!(
                "find . . . . . . . . {}-exec sh -c 'echo {}' \\;",
                "-exec find . . . . . . . . ".repeat(6),
                "a".repeat(55_000)
            ),
        ),
    ]
}

/// cmd lines of 64 KB, or nested 390 deep, that delete `C:\` after commands cmd
/// reads again.
///
/// cmd reads those as statements of their own: `ver && if …`, `i^f`, `f^or`,
/// `ca^ll` and `call call`. Each holds the rest of the line.
pub fn cmd_commands_read_again() -> [String; 9] {
    let fit = |unit: &str| {
        let tail = "rd /s /q C:\\";
        let count = (64 * 1024 - tail.len()) / unit.len();
        format!("{}{tail}", unit.repeat(count))
    };
    let nested = |open: &str| {
        let count = 390;
        format!("{}rd /s /q C:\\{}", open.repeat(count), ")".repeat(count))
    };
    [
        fit("ver && if a "),
        fit("i^f a "),
        fit("f^or %%i in (a) do "),
        fit("ca^ll "),
        fit("call "),
        fit("call.bat & "),
        fit("call.rd x & "),
        nested("ver && if a ("),
        nested("i^f a ("),
    ]
}

/// The line cmd reads two ways, with command extensions on and off: the
/// caret before a part of `CD` that is nothing escapes the quote or the `%`.
/// It deletes the home directory when the quote is escaped.
pub const CMD_TWO_WAYS: &str = "echo ^%CD:~0,0%\" & rd /s /q C:\\Users\\me & echo \"";

/// cmd lines that nest texts the guard reads again, 16 to 64 deep, before
/// [`CMD_TWO_WAYS`].
///
/// The texts are `call`, and a `rem.` or a label that a caret and a line break
/// join to the next line. Each line is named by what it nests. Each text is
/// read the way the line is read, not both ways again. So the time grows with
/// the depth, not as two to its power.
pub fn cmd_nested_before_two_ways() -> [(String, String); 7] {
    let nested = |unit: &str, depth: usize| {
        (
            format!("{} × {depth}", unit.replace('\n', "<LF>")),
            format!("{}{CMD_TWO_WAYS}", unit.repeat(depth)),
        )
    };
    [
        nested("call ", 16),
        nested("call ", 64),
        nested("rem. x ^\n", 16),
        nested("rem. x ^\n", 32),
        nested(":a ^\n", 16),
        nested(":a ^\n", 64),
        nested("rem x ^\n", 64),
    ]
}

/// cmd lines of about a size that delete `C:\x` after a chain of lines a caret
/// and a line break join.
///
/// Each joined line is only a label, a comment or a `rem`: cmd skips it, or
/// runs the line after it. The chain is read once, not once for each line of
/// it.
pub const CMD_CHAINS: [Shape; 3] = [
    ("`rem. x ^<LF>` chain", |size| {
        format!("{}rd /s /q C:\\x", filled("rem. x ^\n", size, 16))
    }),
    ("`rem x ^<LF>` chain", |size| {
        format!("{}rd /s /q C:\\x", filled("rem x ^\n", size, 16))
    }),
    ("`:a ^<LF>` chain", |size| {
        format!("{}rd /s /q C:\\x", filled(":a ^\n", size, 16))
    }),
];

/// [`CMD_CHAINS`], but each `rem.` joins the line after it, which is a command
/// of its own that line, a statement for each.
pub const CMD_JOINED_LINES: Shape = ("`rem. ^<LF>x<LF>` lines", |size| {
    format!("{}rd /s /q C:\\x", filled("rem. ^\nx\n", size, 16))
});

/// cmd lines of about a size that delete `C:\\` with the `'VBS` marker in them,
/// with a caret before each marker.
///
/// cmd's grammar reads the marker as a comment. The guard reads it again as the
/// command cmd runs. The rows have many markers, after a space or a tab, after
/// quoted words, and markers already given a caret.
pub const VBS_MARKERS: [Shape; 4] = [
    ("markers after spaces", |size| {
        format!("rd /s /q C:\\ {}", filled("x 'VBS ", size, 16))
    }),
    ("markers after tabs", |size| {
        format!("rd /s /q C:\\ {}", filled("x\t'VBS\t", size, 16))
    }),
    ("quoted words after a marker", |size| {
        format!("rd /s /q C:\\ 'VBS {}", filled("\"a\" ", size, 24))
    }),
    ("markers with a caret", |size| {
        format!("rd /s /q C:\\ 'VBS {}", filled("^'VBS ", size, 24))
    }),
];
