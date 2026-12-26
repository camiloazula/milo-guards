//! The driver of the walk: how a line is split into units.
//!
//! The line is parsed with the grammar of its shell and walked node by node.

use milo_guards_core::reasons::{TOO_LONG, UNSEEN_SCRIPT};

use super::limits::{MAX_DEPTH, MAX_LEN, MAX_NESTED_READ};
#[cfg(feature = "__testing")]
use super::parsing::Parsed;
use super::split::{
    Autocd, CmdState, ExtendedGlob, Platform, PowerShellState, ShellOptions, Split,
};
use super::{Arg, Unit};
use crate::located::{FindingRanges, KeptRanges};
use crate::{Purpose, Rule, Shell};

/// Where a line runs: the drives of its folders, and whether they are mounted.
///
/// The default is a host with no drives, as on Linux or macOS.
#[derive(Clone, Copy, Default)]
pub(crate) struct Host {
    /// The drive the working folder is on, as `C` in `C:\work`.
    pub(crate) cwd_drive: Option<char>,
    /// The drive home is on.
    pub(crate) home_drive: Option<char>,
    /// Whether the caller names a Git Bash or Cygwin root as a drive mount.
    pub(crate) drives_mounted: bool,
}

/// Splits `command` as [`split_on`] does, on a host with no drives.
pub(crate) fn split(command: &str, shell: Shell, purpose: Purpose) -> Split {
    split_on(command, shell, Host::default(), purpose)
}

/// Splits `command` into units, as it runs on `host`.
///
/// The purpose tells whether the line is also read for the effect stage, or
/// keeps where each part of it is, for [`crate::locate`].
///
/// The line is read in up to three passes:
/// - [`first_pass`] always;
/// - [`again_for_psdrives`] when the line makes a PowerShell drive;
/// - [`again_for_extended_options`] when a body may run with `extendedglob`
///   or `autocd` on.
///
/// Each pass after the first starts from a fresh `Split`. Then the line's
/// bodies, functions and folders are settled.
pub(crate) fn split_on(command: &str, shell: Shell, host: Host, purpose: Purpose) -> Split {
    let mut split = first_pass(command, shell, host, purpose);
    // How the grammar read the line in the first pass: a pass again starts a
    // fresh `Split`, and this is what `testing::grammar` gives.
    #[cfg(feature = "__testing")]
    let first = split.grammar;
    if split.powershell.psdrive {
        again_for_psdrives(&mut split, command, shell, host);
    }
    if bodies_need_extended_options(&split) {
        again_for_extended_options(&mut split, command, shell);
    }
    #[cfg(feature = "__testing")]
    {
        split.grammar = first;
    }
    split.settle();
    split
}

/// Reads `command` once, as it runs on `host`, for `purpose`.
fn first_pass(command: &str, shell: Shell, host: Host, purpose: Purpose) -> Split {
    let mut split = Split::default();
    if purpose == Purpose::Locate {
        split.ranges = KeptRanges(Some(Box::new(FindingRanges::new(command.len()))));
    }
    start(&mut split, LineDrives::Unread, host);
    split.work.line_len = command.len();
    split.cmd.extensions_off = crate::cmd::extensions_off(command);
    split.effect_only.on = purpose == Purpose::Effect;
    script(&mut split, command, shell, 0);
    split
}

/// Reads `command` again, because it makes a PowerShell drive.
///
/// A drive the line makes may be entered before the text that makes it (a
/// function body, a loop). So the line is read again knowing it.
fn again_for_psdrives(split: &mut Split, command: &str, shell: Shell, host: Host) {
    start(split, LineDrives::Known, host);
    split.work.line_len = command.len();
    script(split, command, shell, 0);
}

/// Whether the line turns `extendedglob` or `autocd` on before a body may run.
///
/// The body is a function body or a loop that may run after the option is on.
fn bodies_need_extended_options(split: &Split) -> bool {
    (split.options.extended.ever || split.options.autocd.ever)
        && !(split.bodies.in_body.is_empty()
            && split.bodies.write_in_body.is_empty()
            && split.bodies.read_in_body.is_empty())
}

/// Reads `command` again, because a body may run with `extendedglob` or
/// `autocd` on.
///
/// A function body or a loop may run after the line turns either on,
/// wherever it is written. So their words are read again with it on (see
/// [`bodies_need_extended_options`]).
fn again_for_extended_options(split: &mut Split, command: &str, shell: Shell) {
    start_again_extended(split);
    split.work.line_len = command.len();
    script(split, command, shell, 0);
}

impl Split {
    /// Settles what only the whole walk tells: bodies, functions, later actions and folders.
    pub(crate) fn settle(&mut self) {
        self.turn_dotglob_on_in_bodies();
        self.settle_later_actions();
        self.settle_bodies();
        self.settle_functions();
        self.settle_pwd();
        self.settle_ruby_pwd();
    }

    /// Keeps whether `tree` has an error, when it is the line's first reading.
    ///
    /// The `tree` is the grammar's first reading of a script `depth` levels
    /// deep. It is kept only when it is the line itself (depth 0) and the first
    /// reading of it. Only the `__testing` feature keeps it, for
    /// `testing::grammar`. Without it this does nothing. It tells whether this
    /// call kept it (always `false` without the feature).
    pub(crate) fn note_grammar(&mut self, depth: usize, tree: &tree_sitter::Tree) -> bool {
        #[cfg(feature = "__testing")]
        if depth == 0 {
            let first = self.grammar.is_none();
            self.grammar.get_or_insert(if tree.root_node().has_error() {
                Parsed::Error
            } else {
                Parsed::Whole
            });
            return first;
        }
        #[cfg(not(feature = "__testing"))]
        let _ = (depth, tree);
        false
    }

    /// Keeps that the line was read in full once its variable paths were quoted.
    ///
    /// The first reading of the line, which [`Self::note_grammar`] kept, had
    /// an error. It was read again with its variable paths quoted, and that
    /// reading was whole: every word it quoted was a command's argument. So
    /// the guard reads the line in full. Only the `__testing` feature keeps
    /// this, for `testing::grammar`; without it this does nothing.
    pub(crate) fn note_quoted(&mut self) {
        #[cfg(feature = "__testing")]
        {
            self.grammar = Some(Parsed::Quoted);
        }
    }

    /// Returns what [`Self::note_grammar`] kept: `None` when the line itself was
    /// never handed to its grammar.
    #[cfg(feature = "__testing")]
    pub(crate) fn grammar(&self) -> Option<Parsed> {
        self.grammar
    }
}

/// Whether `unit` may change the environment of the programs after it.
///
/// It may when it:
/// - exports a variable;
/// - turns exporting on for them all (`set -a`);
/// - reads a file that may set them;
/// - changes what a program's name stands for: an alias, a path `hash`
///   remembers, or a builtin `enable` loads or turns off.
pub(super) fn sets_environment(unit: &Unit) -> bool {
    unit.key().is_some_and(|key| {
        matches!(
            key.as_str(),
            "export"
                | "declare"
                | "typeset"
                | "readonly"
                | "local"
                | "set"
                | "source"
                | "."
                | "read"
                | "let"
                | "mapfile"
                | "readarray"
                | "getopts"
                | "alias"
                | "unalias"
                | "hash"
                | "enable"
        ) || (key == "printf"
            && unit
                .args
                .iter()
                .filter_map(Arg::known)
                .any(|arg| arg.strip_prefix("-v").is_some()))
    })
}

/// Whether a pass over the line knows the PowerShell drives it makes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LineDrives {
    /// The first read, which finds them.
    Unread,
    /// A read again, knowing them.
    Known,
}

/// Starts `split` afresh for a pass over the line on `host`.
///
/// `drives` tells whether the read knows the drives the line makes. This is
/// a function of its own, as [`start_again_extended`] is. So the `Split` it
/// builds is not held on the stack while [`split`] reads the line. The walk
/// of a deeply nested line needs all of it.
#[inline(never)]
pub(super) fn start(split: &mut Split, drives: LineDrives, host: Host) {
    let ranges = split
        .ranges
        .as_deref()
        .map(|ranges| Box::new(ranges.again()));
    *split = Split {
        cmd: CmdState {
            current: host.cwd_drive,
            home: host.home_drive,
            ..CmdState::default()
        },
        platform: Platform {
            windows: host.cwd_drive.is_some() || host.home_drive.is_some(),
            mounted: host.drives_mounted,
            ..Platform::default()
        },
        powershell: PowerShellState {
            psdrive: drives == LineDrives::Known,
            ..PowerShellState::default()
        },
        ranges: KeptRanges(ranges),
        ..Split::default()
    };
}

/// Clears `split` for a second pass over the line, keeping what it was started with.
///
/// The second read turns on whichever of these the line turns on:
/// - `extendedglob`, for the words of its function bodies and loops;
/// - `autocd`, for their commands of one word.
///
/// This is a function of its own so that the `Split` it builds is not held
/// on the stack while [`split`] reads the line. The walk of a deeply nested
/// line needs all of the stack.
#[inline(never)]
fn start_again_extended(split: &mut Split) {
    let fresh = Split {
        options: ShellOptions {
            extended: ExtendedGlob {
                bodies: split.options.extended.ever,
                ..ExtendedGlob::default()
            },
            autocd: Autocd {
                bodies: split.options.autocd.ever,
                ..Autocd::default()
            },
            ..ShellOptions::default()
        },
        cmd: CmdState {
            current: split.cmd.current,
            home: split.cmd.home,
            ..CmdState::default()
        },
        platform: Platform {
            windows: split.platform.windows,
            mounted: split.platform.mounted,
            ..Platform::default()
        },
        powershell: PowerShellState {
            psdrive: split.powershell.psdrive,
            ..PowerShellState::default()
        },
        ..Split::default()
    };
    let effect = split.effect_only.on;
    let ranges = split
        .ranges
        .as_deref()
        .map(|ranges| Box::new(ranges.again()));
    *split = fresh;
    split.effect_only.on = effect;
    split.ranges = KeptRanges(ranges);
}

/// Whether `text`, a script or inline code `depth` levels deep, may be read.
///
/// It must not be nested too deeply, nor be too long. It must not be the one
/// that takes the line past the budget of nested text. A finding tells why
/// when not.
pub(crate) fn within_limits(split: &mut Split, text: &str, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        split.problem(
            Rule::Unreadable,
            "starts shells inside shells too deeply to read",
            None,
        );
        return false;
    }
    if text.len() > MAX_LEN {
        split.problem(Rule::Unreadable, TOO_LONG, None);
        return false;
    }
    depth == 0 || read_again(split, text, "starts too many scripts to read")
}

/// Returns why the caller's line, run by `shell`, reads another way than its text.
///
/// Two kinds of character do this:
/// - a NUL, in any shell. No program can be handed one in an argument, and
///   a shell fed by its input drops it.
/// - in a POSIX shell, a control character a terminal acts on before the
///   shell sees a line typed into it. It counts wherever it stands, since a
///   terminal does not know quotes.
///
/// The control characters are every C0 control character and DEL, but not a
/// tab or a line break. A carriage return counts as a line break only before
/// a line feed, where it ends the line. What the terminal does with them:
/// - `\x15` drops what came before it on the line;
/// - `\x08` and DEL erase a character;
/// - `\x17` erases a word;
/// - `\x03` and `\x1a` stop the command;
/// - `\x04` ends the input;
/// - `\x16` quotes the next character;
/// - a lone `\r` is a line break;
/// - `\x1b` starts the sequences an editing shell reads as keys.
///
/// `None` for a line with none of them.
fn controlled(text: &str, shell: Shell) -> Option<&'static str> {
    if text.contains('\0') {
        return Some("holds a NUL character");
    }
    if shell != Shell::Posix {
        return None;
    }
    let bytes = text.as_bytes();
    // `\` and a carriage return and a line feed: the grammar reads a line
    // continuation, a shell the escaped carriage return and a line feed that
    // ends the command.
    if text.contains("\\\r\n") {
        return Some("holds a control character a terminal acts on");
    }
    let control = bytes.iter().enumerate().any(|(at, &b)| match b {
        b'\t' | b'\n' => false,
        b'\r' => bytes.get(at + 1) != Some(&b'\n'),
        b => b < 0x20 || b == 0x7f,
    });
    control.then_some("holds a control character a terminal acts on")
}

/// Whether `text`, a part of the line read again as a script, may be read.
///
/// An example is cmd's `ver && if …` (see [`crate::cmd`]). The part is
/// counted against the budget of nested text. So a part that holds another
/// such part, and so on, cannot make the line be read again and again. A
/// finding gives `why` when it may not.
pub(crate) fn read_again(split: &mut Split, text: &str, why: &str) -> bool {
    split.work.nested_bytes += text.len() + 1;
    if split.work.nested_bytes > MAX_NESTED_READ {
        split.problem(Rule::Unreadable, why, None);
        return false;
    }
    true
}

/// Whether `text` may be read once more as the command a program runs.
///
/// The `text` is the value of a variable a program reads as the command it runs
/// (`npm_config_call='…' npx`).
///
/// A line sets the value once and may run it many times (`npx; npx; …`).
/// Each run is a reading of the whole value. The readings are bounded by
/// the longest line, as they would be had the line written the command out
/// each time (`npx -c '…'; npx -c '…'`). Past it, the line is unreadable.
pub(crate) fn read_from_variable(split: &mut Split, text: &str) -> bool {
    read_variable_command(split, text.len() + 1)
}

/// Runs [`read_from_variable`] for a reading that costs `cost` bytes of the budget.
///
/// Once it is spent no command a variable sets is read again, and the line has
/// said so once.
pub(crate) fn read_variable_command(split: &mut Split, cost: usize) -> bool {
    if split.work.variable_bytes > MAX_LEN {
        return false;
    }
    split.work.variable_bytes += cost;
    if split.work.variable_bytes > MAX_LEN {
        split.problem(
            Rule::Unreadable,
            "runs the command a variable sets too many times to read",
            None,
        );
        return false;
    }
    true
}

/// Where a script runs, which tells whether what it does to the line stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunsIn {
    /// In this shell, as `eval`'s script does: what it does to the working
    /// directory stays.
    ThisShell,
    /// In a process of its own: its `cd`, functions and location stacks are
    /// its own.
    OwnProcess,
}

/// Splits `text`, run by `shell`, `depth` shells deep, into `split`.
pub(crate) fn script(split: &mut Split, text: &str, shell: Shell, depth: usize) {
    script_in(split, text, shell, depth, RunsIn::OwnProcess);
}

/// Reads a script as [`script`] does, run where `runs` sets.
pub(crate) fn script_in(split: &mut Split, text: &str, shell: Shell, depth: usize, runs: RunsIn) {
    let here = runs == RunsIn::ThisShell;
    if !may_read_script(split, text, shell, depth) {
        return;
    }
    // A nested script (`bash -c 'cd x'`) runs in its own process. Its `cd`
    // does not move the line that started it. A function it defines is not
    // the line's. The script of `eval` runs in this shell.
    let outer = split.dir_snapshot();
    // Its location stacks are its own, and empty: a `Pop-Location` there
    // does not take what the line saved.
    if !here {
        split.powershell.take_locations();
    }
    // (The line itself, at depth 0, is the shell whose functions these are.)
    let apart = !here && depth > 0;
    split.depth.subshell += usize::from(apart);
    // A group a `coproc`, `time`, `!` or `repeat` opens closes in the same
    // script.
    let groups = std::mem::take(&mut split.zsh_repeat.open_groups);
    // So does the body of a `repeat`, and a list its `do` opens.
    let repeats = split.zsh_repeat.take_repeats();
    // A new process has none of the session's default parameter values;
    // `Invoke-Expression` runs its text with them.
    let defaults = (!here).then(|| std::mem::take(&mut split.powershell.defaults));
    let (base, at) = (split.depth.tree_base, split.depth.tree_level);
    split.depth.tree_base = base + at;
    split.depth.tree_level = 0;
    match shell {
        Shell::Posix => crate::posix::split(split, text, depth),
        Shell::PowerShell => crate::powershell::split(split, text, depth),
        Shell::Cmd => crate::cmd::split(split, text, depth),
    }
    split.depth.tree_base = base;
    split.depth.tree_level = at;
    // One it never closes (`coproc {`) is a line the shell does not run
    // as written.
    if std::mem::replace(&mut split.zsh_repeat.open_groups, groups) > 0 {
        split.problem(
            Rule::Unreadable,
            "opens a group that never closes",
            Some("{"),
        );
    }
    split.restore_repeats(repeats);
    split.depth.subshell -= usize::from(apart);
    if let Some(defaults) = defaults {
        split.powershell.defaults = defaults;
    }
    if depth == 0 {
        split.locations.note_end();
    }
    if !here {
        split.restore_dir(outer);
    }
}

/// Whether `text`, run by `shell`, `depth` shells deep, is read.
///
/// It is not when it is past a limit, and then the finding is made.
fn may_read_script(split: &mut Split, text: &str, shell: Shell, depth: usize) -> bool {
    if !within_limits(split, text, depth) {
        return false;
    }
    if depth == 0 {
        if let Some(why) = controlled(text, shell) {
            split.problem(Rule::Unreadable, why, None);
        }
    }
    if let Some(why) =
        crate::pre_parse_limits::over_pre_parse_limit(text, shell, &mut split.work.pipes)
    {
        split.problem(Rule::Unreadable, why, None);
        return false;
    }
    if shell == Shell::PowerShell && split.powershell.splits_script(text) {
        split.problem(Rule::Unknown, UNSEEN_SCRIPT, Some(text));
        return false;
    }
    true
}

/// Returns `text` with each NUL written as another character of the same
/// length.
///
/// See [`parse`]. A NUL at a word's edge becomes a space, and one inside a word
/// becomes a `,`.
pub(super) fn without_nul(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let edge =
        |c: Option<&char>| c.is_none_or(|c| c.is_whitespace() || ";|&(){}<>`\0".contains(*c));
    chars
        .iter()
        .enumerate()
        .map(|(at, &c)| {
            if c != '\0' {
                c
            } else if edge(at.checked_sub(1).and_then(|before| chars.get(before)))
                || edge(chars.get(at + 1))
            {
                ' '
            } else {
                ','
            }
        })
        .collect()
}

/// Visits every node under `root`, without recursion, so a deep tree cannot
/// overflow the stack.
pub(crate) fn for_each_node<'tree>(
    root: tree_sitter::Node<'tree>,
    mut visit: impl FnMut(tree_sitter::Node<'tree>),
) {
    let mut cursor = root.walk();
    loop {
        visit(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// Visits the nodes under `root`, without recursion.
///
/// It goes into the children of a node only when `visit` allows it.
pub(crate) fn for_each_node_until<'tree>(
    root: tree_sitter::Node<'tree>,
    mut visit: impl FnMut(tree_sitter::Node<'tree>) -> bool,
) {
    let mut cursor = root.walk();
    loop {
        if visit(cursor.node()) && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// Returns the source text of `node`.
pub(crate) fn text<'s>(node: &tree_sitter::Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or_default()
}
