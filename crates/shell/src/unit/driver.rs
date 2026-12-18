//! The driver of the walk: how a line is split into units.
//!
//! The line is parsed with the grammar of its shell and walked node by node.

use std::borrow::Cow;
use std::rc::Rc;

use milo_guards_core::reasons::{TAKES_TOO_LONG, TOO_LONG, UNSEEN_SCRIPT};

use super::limits::{
    Recovery, LEXED_PIECE, MAX_DEPTH, MAX_LEN, MAX_LEXED, MAX_LEXED_BASE, MAX_NESTED_READ,
    MAX_QUIET, MAX_RECOVERIES, MAX_SCANNED, MAX_SCANNED_BASE,
};
use super::split::{
    Autocd, CmdState, ExtendedGlob, Platform, PowerShellState, ShellOptions, Split,
};
use super::{Arg, Unit};
use crate::located::{KeptRanges, Placing};
use crate::{Purpose, Rule, Shell};

/// Where a line runs: the drives of its folders, and whether they are mounted.
///
/// The default is a host with no drives, as on Linux or macOS.
#[derive(Clone, Copy, Default)]
pub(crate) struct Host {
    /// The drive the working directory is on, as `C` in `C:\work`.
    pub(crate) cwd_drive: Option<char>,
    /// The drive home is on.
    pub(crate) home_drive: Option<char>,
    /// Whether the caller names a Git Bash or Cygwin root as a drive mount.
    pub(crate) drives_mounted: bool,
}

/// Split `command` as [`split_on`] does, on a host with no drives.
pub(crate) fn split(command: &str, shell: Shell, purpose: Purpose) -> Split {
    split_on(command, shell, Host::default(), purpose)
}

/// Split `command` into units, as it runs on `host`.
///
/// The purpose says whether the line is also read for the effect stage, or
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
    split.hide_bodies();
    split.settle_later_actions();
    split.settle_bodies();
    split.settle_functions();
    split.settle_pwd();
    split.settle_ruby_pwd();
    split
}

/// Read `command` once, as it runs on `host`, for `purpose`.
fn first_pass(command: &str, shell: Shell, host: Host, purpose: Purpose) -> Split {
    let mut split = Split::default();
    if purpose == Purpose::Locate {
        split.placing = KeptRanges(Some(Box::new(Placing::new(command.len()))));
    }
    start(&mut split, LineDrives::Unread, host);
    split.work.line_len = command.len();
    split.cmd.extensions_off = crate::cmd::extensions_off(command);
    split.effect_only.on = purpose == Purpose::Effect;
    script(&mut split, command, shell, 0);
    split
}

/// Read `command` again, because it makes a PowerShell drive.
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

/// Read `command` again, because a body may run with `extendedglob` or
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
    /// Keep whether `tree` has an error, when it is the line's first reading.
    ///
    /// The `tree` is the grammar's first reading of a script `depth` levels
    /// deep. It is kept only when it is the line itself (depth 0) and the first
    /// reading of it. Only the `__testing` feature keeps it, for
    /// `testing::grammar`. Without it this does nothing. It says whether this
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

    /// Keep that the line was read in full once its variable paths were quoted.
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

    /// What [`Self::note_grammar`] kept: `None` when the line itself was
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

/// Whether a read of the line knows the PowerShell drives it makes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LineDrives {
    /// The first read, which finds them.
    Unread,
    /// A read again, knowing them.
    Known,
}

/// Start `split` afresh for a read of the line on `host`.
///
/// `drives` says whether the read knows the drives the line makes. This is
/// a function of its own, as [`start_again_extended`] is. So the `Split` it
/// builds is not held on the stack while [`split`] reads the line. The walk
/// of a deeply nested line needs all of it.
#[inline(never)]
pub(super) fn start(split: &mut Split, drives: LineDrives, host: Host) {
    let placing = split
        .placing
        .as_deref()
        .map(|placing| Box::new(placing.again()));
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
        placing: KeptRanges(placing),
        ..Split::default()
    };
}

/// Clear `split` for a second read of the line, keeping what it was started with.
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
    let placing = split
        .placing
        .as_deref()
        .map(|placing| Box::new(placing.again()));
    *split = fresh;
    split.effect_only.on = effect;
    split.placing = KeptRanges(placing);
}

/// Whether `text`, a script or inline code `depth` levels deep, may be read.
///
/// It must not be nested too deeply, nor be too long. It must not be the one
/// that takes the line past the budget of nested text. A finding says why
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

/// Why the caller's line, run by `shell`, reads another way than its text.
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

/// Where a script runs, which says whether what it does to the line stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunsIn {
    /// In this shell, as `eval`'s script does: what it does to the working
    /// directory stays.
    ThisShell,
    /// In a process of its own: its `cd`, functions and location stacks are
    /// its own.
    OwnProcess,
}

/// Split `text`, run by `shell`, `depth` shells deep, into `split`.
pub(crate) fn script(split: &mut Split, text: &str, shell: Shell, depth: usize) {
    script_in(split, text, shell, depth, RunsIn::OwnProcess);
}

/// As [`script`], with the script run where `runs` says.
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

/// `text` with each NUL written as another character of the same length.
///
/// See [`parse`]. A NUL at a word's edge becomes a space, and one inside a word
/// becomes a `,`.
fn without_nul(text: &str) -> String {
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

/// Parse `text` with `language`.
///
/// The answer is:
/// - `None` and a finding when the parser gives nothing back or reads past
///   its budget. The budget is [`MAX_LEXED`], and for a grammar whose
///   recoveries are counted also [`MAX_RECOVERIES`] and [`MAX_SCANNED`].
/// - the tree and a finding when part of the tree is an error;
/// - the tree alone otherwise.
///
/// A grammar whose recoveries are counted is first run without its log. It
/// runs for as many of the line's steps as [`MAX_QUIET`] leaves. A text it
/// reads whole in them with no error is read as fast as the grammar reads.
/// Such a text started no recovery, since a recovery leaves an error or a
/// missing node in the tree. Any other text is read again from its start
/// with the log kept. So what is counted is what the log of the whole parse
/// says, and the quiet run only adds the steps it was allowed.
pub(crate) fn parse(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
) -> Option<tree_sitter::Tree> {
    parse_reporting(split, text, language, recovery, TreeError::Report)
}

/// [`parse`] that leaves the finding for an error in the tree to its caller.
///
/// The caller says whether the tree is read in full another way (see
/// [`not_read_in_full`]). Every other finding is made as `parse` makes it.
pub(crate) fn parse_unreported(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
) -> Option<tree_sitter::Tree> {
    parse_reporting(split, text, language, recovery, TreeError::LeaveToCaller)
}

/// How the grammar read a line itself, as `testing::grammar` gives it.
#[cfg(feature = "__testing")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Parsed {
    /// The first reading had no error.
    Whole,
    /// The first reading had an error, and a quoted reading had none.
    ///
    /// The reading again put the line's variable paths in double quotes, every
    /// word quoted a command's argument.
    Quoted,
    /// The first reading had an error, and the line stays unreadable.
    Error,
}

/// The finding for a tree with an error in it.
///
/// The line is not read in full.
pub(crate) fn not_read_in_full(split: &mut Split) {
    split.problem(Rule::Unreadable, "cannot be read in full", None);
}

/// Whether a parse reports an error in the tree itself, or leaves it.
///
/// It leaves the error to its caller.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TreeError {
    /// The parse makes the finding (see [`not_read_in_full`]).
    Report,
    /// The caller makes it, when the tree is not read in full another way.
    LeaveToCaller,
}

/// What the line's parse budgets allow, given every byte it has parsed.
struct Budgets {
    /// The bytes the grammar may lex.
    lexed: usize,
    /// The characters its scanner may read.
    scanned: usize,
}

/// What a quiet run of the grammar (see [`parse`]) came to.
enum QuietRun {
    /// It read the text whole, with no error.
    Whole(tree_sitter::Tree),
    /// It spent the budget: the finding is made.
    Over,
    /// The text is to be read again with the log kept.
    Again,
}

fn parse_reporting(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
    errors: TreeError,
) -> Option<tree_sitter::Tree> {
    let text = grammar_text(split, text, language);
    let text = text.as_ref();
    let budgets = budgets_left(split, text.len())?;
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(language).is_err() {
        split.problem(Rule::Unreadable, "cannot be read", None);
        return None;
    }
    if recovery == Recovery::Counted {
        match quiet_parse(split, &mut parser, text, &budgets) {
            QuietRun::Whole(tree) => return Some(tree),
            QuietRun::Over => return None,
            QuietRun::Again => {}
        }
    }
    logged_parse(split, &mut parser, text, &budgets, recovery, errors)
}

/// The text the grammar is handed for `text`.
fn grammar_text<'a>(
    split: &mut Split,
    text: &'a str,
    language: &tree_sitter::Language,
) -> Cow<'a, str> {
    // A grammar's scanner reads a NUL as the end of its input, and stops
    // there inside quotes. A line with one is unreadable already
    // (`controlled`). The grammar is handed another character in its place,
    // so what follows it is still read. A shell fed the line drops a
    // NUL. So one that starts or ends a word, or stands by a space, is a
    // space. One inside a word is a `,`, which keeps the word whole. The
    // walk reads the text as written.
    if text.contains('\0') {
        let stood = without_nul(text);
        Cow::Owned(host_safe_text(split, &stood, language).into_owned())
    } else {
        host_safe_text(split, text, language)
    }
}

/// Add the `len` bytes about to be parsed to the line's count.
///
/// It says what the budgets allow. Once one is spent it gives `None`, with the
/// finding made.
fn budgets_left(split: &mut Split, len: usize) -> Option<Budgets> {
    // The budgets are the line's, shared by every script and piece of code
    // in it, so a line that starts many cannot spend them many times over.
    split.work.parsed_bytes = split.work.parsed_bytes.saturating_add(len);
    let budgets = Budgets {
        lexed: MAX_LEXED
            .saturating_mul(split.work.parsed_bytes)
            .saturating_add(MAX_LEXED_BASE),
        scanned: MAX_SCANNED
            .saturating_mul(split.work.parsed_bytes)
            .saturating_add(MAX_SCANNED_BASE),
    };
    // A budget an earlier parse of the line spent is checked only as the
    // grammar reads. A grammar starts its first recovery from an error in
    // full before it reads again. So each later script with an error would
    // pay for one recovery, with no limit but the length of the line. So a
    // parse starts only while every budget is left.
    if split.work.lexed_bytes > budgets.lexed
        || split.work.scanned_chars > budgets.scanned
        || split.work.recoveries > MAX_RECOVERIES
    {
        split.problem(Rule::Unreadable, TAKES_TOO_LONG, None);
        return None;
    }
    Some(budgets)
}

/// Run the grammar on `text` without its log, for as many steps as
/// [`MAX_QUIET`] leaves.
fn quiet_parse(
    split: &mut Split,
    parser: &mut tree_sitter::Parser,
    text: &str,
    budgets: &Budgets,
) -> QuietRun {
    let quiet = MAX_QUIET.saturating_sub(split.work.quiet_reports);
    if quiet == 0 {
        return QuietRun::Again;
    }
    let budget = budgets.lexed.saturating_sub(split.work.lexed_bytes);
    let run = parse_once(parser, text, budget, Log::Quiet(quiet));
    split.work.quiet_reports = split.work.quiet_reports.saturating_add(run.steps);
    split.work.lexed_bytes = split.work.lexed_bytes.saturating_add(run.lexed);
    match run.tree {
        Some(tree) if !tree.root_node().has_error() => return QuietRun::Whole(tree),
        _ if run.over => {
            split.problem(Rule::Unreadable, TAKES_TOO_LONG, None);
            return QuietRun::Over;
        }
        _ => {}
    }
    // Read again from the start, not from where the quiet run stopped.
    parser.reset();
    QuietRun::Again
}

/// Run the grammar on `text` with the log `recovery` asks for.
///
/// It counts what the grammar spent.
fn logged_parse(
    split: &mut Split,
    parser: &mut tree_sitter::Parser,
    text: &str,
    budgets: &Budgets,
    recovery: Recovery,
    errors: TreeError,
) -> Option<tree_sitter::Tree> {
    let logged = match recovery {
        Recovery::Counted => Log::Counted {
            scan: budgets.scanned.saturating_sub(split.work.scanned_chars),
            recoveries: MAX_RECOVERIES.saturating_sub(split.work.recoveries),
        },
        Recovery::Cheap => Log::Off,
    };
    let budget = budgets.lexed.saturating_sub(split.work.lexed_bytes);
    let run = parse_once(parser, text, budget, logged);
    split.work.lexed_bytes = split.work.lexed_bytes.saturating_add(run.lexed);
    split.work.scanned_chars = split.work.scanned_chars.saturating_add(run.scanned);
    split.work.recoveries = split.work.recoveries.saturating_add(run.recoveries);
    if run.over {
        split.problem(Rule::Unreadable, TAKES_TOO_LONG, None);
        return None;
    }
    if let Some(tree) = run.tree {
        if errors == TreeError::Report && tree.root_node().has_error() {
            not_read_in_full(split);
        }
        Some(tree)
    } else {
        split.problem(Rule::Unreadable, "cannot be read", None);
        None
    }
}

/// The text a grammar is handed for `text`, safe from the host's C library.
///
/// It holds no character the host's C library may class one way on one system
/// and another way on the next.
fn host_safe_text<'a>(
    split: &mut Split,
    text: &'a str,
    language: &tree_sitter::Language,
) -> Cow<'a, str> {
    // A grammar's scanner asks the host's C library whether a character past
    // ASCII is a space or a letter, and the libraries disagree. So the
    // grammar is handed none of them (see [`crate::words::host_char_classes`]). Each
    // is written as ASCII or as a letter of the same length. A text that
    // holds one where a scanner asks is `unknown`. So is one that holds an
    // ASCII control some library classes as a space (U+001C to U+001F). The
    // walk reads the text as written.
    let posix = *language == tree_sitter_bash::LANGUAGE.into();
    if text.is_ascii() && !(posix && crate::words::host_char_classes::holds_control_blank(text)) {
        Cow::Borrowed(text)
    } else if posix {
        match crate::words::host_char_classes::posix_varies(text) {
            crate::words::host_char_classes::Varies::No => {
                crate::words::host_char_classes::posix_stand_in(text)
            }
            crate::words::host_char_classes::Varies::Unknown => {
                split.problem(Rule::Unknown, crate::words::host_char_classes::VARIES, None);
                crate::words::host_char_classes::posix_stand_in(text)
            }
            // A text the grammar would read as another is never safe. But
            // what the line does beside the here-document is still found, so
            // it is read all the same. A blank is read as a space where it may
            // end the delimiter, so the lines after the document are code.
            crate::words::host_char_classes::Varies::Unreadable => {
                split.problem(Rule::Unreadable, "cannot be read in full", None);
                crate::words::host_char_classes::posix_stand_in_spaced(text)
            }
        }
    } else if *language == tree_sitter_powershell::LANGUAGE.into() {
        crate::words::host_char_classes::powershell_stand_in(text)
    } else {
        Cow::Borrowed(text)
    }
}

/// How one run of a grammar over a text is watched (see [`parse`]).
#[derive(Clone, Copy)]
enum Log {
    /// No log, and no steps counted: cmd's grammar.
    Off,
    /// No log, for at most this many of the grammar's progress reports.
    ///
    /// See [`MAX_QUIET`]. The run stops at an error.
    Quiet(usize),
    /// The log kept, and the run stopped past these counts.
    ///
    /// The counts are of the characters its lexer moves over and of the
    /// recoveries it starts.
    Counted { scan: usize, recoveries: usize },
}

/// What one run of a grammar over a text read and found.
struct GrammarRun {
    tree: Option<tree_sitter::Tree>,
    /// Whether it read past a budget.
    ///
    /// The budget is of the bytes it was handed or of what the log counted. The
    /// steps of a quiet run are not one, since they only end it.
    over: bool,
    lexed: usize,
    scanned: usize,
    recoveries: usize,
    /// The reports of its progress a quiet run took.
    steps: usize,
}

/// Run `parser` over `text` once, handed at most `budget` bytes and watched
/// as `log` says.
fn parse_once(parser: &mut tree_sitter::Parser, text: &str, budget: usize, log: Log) -> GrammarRun {
    use std::cell::Cell;
    let (scan_budget, recovery_budget) = match log {
        Log::Counted { scan, recoveries } => (scan, recoveries),
        Log::Off | Log::Quiet(_) => (usize::MAX, usize::MAX),
    };
    // What the grammar's log has said so far: the characters its lexer moved
    // over, and the recoveries from an error it started.
    let logged = Rc::new([Cell::new(0_usize), Cell::new(0_usize)]);
    if let Log::Counted { .. } = log {
        count_log(parser, Rc::clone(&logged));
    }
    // The bytes handed to the grammar so far.
    let lexed = Cell::new(0_usize);
    let over = || {
        lexed.get() > budget || logged[0].get() > scan_budget || logged[1].get() > recovery_budget
    };
    let mut read = |at: usize, _: tree_sitter::Point| -> &[u8] {
        // Past a budget the text ends here. So a lexer that reads on to the
        // end of the line at every token stops at once. It does not wait for
        // the next look the parser takes at its progress.
        if over() {
            lexed.set(lexed.get().saturating_add(1));
            return &[];
        }
        let piece = piece_at(text, at);
        lexed.set(lexed.get().saturating_add(piece.len().max(1)));
        piece
    };
    // The reports a quiet run took, and whether it may take another.
    let steps = Cell::new(0_usize);
    let mut progress = |state: &tree_sitter::ParseState| {
        let quiet_over = match log {
            Log::Quiet(allowed) => {
                steps.set(steps.get().saturating_add(1));
                state.has_error() || steps.get() > allowed
            }
            Log::Off | Log::Counted { .. } => false,
        };
        if quiet_over || over() {
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    };
    let options = tree_sitter::ParseOptions::new().progress_callback(&mut progress);
    let tree = parser.parse_with_options(&mut read, None, Some(options));
    if let Log::Counted { .. } = log {
        parser.set_logger(None);
    }
    GrammarRun {
        tree,
        over: over(),
        lexed: lexed.get(),
        scanned: logged[0].get(),
        recoveries: logged[1].get(),
        steps: steps.get(),
    }
}

/// Have the grammar's log counted into `logged`.
///
/// It counts the characters its lexer moves over, and the recoveries from an
/// error it starts.
fn count_log(parser: &mut tree_sitter::Parser, logged: Rc<[std::cell::Cell<usize>; 2]>) {
    parser.set_logger(Some(Box::new(move |kind, message: &str| {
        let at = match kind {
            tree_sitter::LogType::Lex => 0,
            tree_sitter::LogType::Parse if message.starts_with("resume version") => 1,
            tree_sitter::LogType::Parse => return,
        };
        logged[at].set(logged[at].get().saturating_add(1));
    })));
}

/// The piece of `text` the grammar is handed from `at`.
///
/// It is a piece at a time, ending where a character does: the lexer asks
/// again past each piece, and whenever it goes back before one.
fn piece_at(text: &str, at: usize) -> &[u8] {
    let bytes = text.as_bytes();
    let end = (at.saturating_add(LEXED_PIECE)..=bytes.len())
        .find(|end| text.is_char_boundary(*end))
        .unwrap_or(bytes.len());
    bytes.get(at..end).unwrap_or_default()
}

/// Visit every node under `root`, without recursion, so a deep tree cannot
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

/// Visit the nodes under `root`, without recursion.
///
/// It goes into the children of a node only when `visit` says so.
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

/// The source text of `node`.
pub(crate) fn text<'s>(node: &tree_sitter::Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or_default()
}
