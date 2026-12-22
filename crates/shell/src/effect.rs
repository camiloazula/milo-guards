//! Whether a line only reads, and where.
//!
//! This is the second answer beside `judge`, taken from the same split and the
//! same findings. A line is [`Effect::ReadsOnly`] only when everything in it is
//! understood and none of it changes anything:
//! - every unit is a known reader run with reading flags;
//! - no redirect writes a file;
//! - nothing is dynamic;
//! - the rules found nothing but an elevation or a read of a key.
//!
//! A reader is a program in a short table. A program the table does not know
//! is [`Effect::Unknown`], never reading. The same table tells which files a
//! reader opens, which is what the rule about reading a key judges. Where the
//! reads land is [`Reach`]: the `reach` module tells what a unit reads.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};

use crate::path::{Access, Place, Scope, ShellResolver};

mod git;
pub(crate) mod operands;
mod paths;
mod programs;
mod reach;
use crate::unit::{moves_to, Arg, Split, Unit};
use crate::variable_values::substituted;
use crate::{Finding, Rule, Shell};
use operands::{operands, place_effect, unquoted, Context};
use reach::Manner;

pub use paths::{How, ReadPath};

pub(super) use self::programs::git_subcommand;
use self::programs::{cmd, git, posix, powershell};
use crate::programs::option_effects::{gnu, guarded, RawEffect, TOOLS, WRITERS};

/// What a line does to the machine, as far as the guard can read.
///
/// It is the answer of [`effect`](fn@crate::effect), beside
/// [`judge`](crate::judge)'s.
///
/// The two answers are independent. `mkdir build` is safe and
/// [`Changes`](Self::Changes); `cat ~/.ssh/id_ed25519` is
/// [`ReadsOnly`](Self::ReadsOnly) with a [`Reach::Beyond`], and not a line to
/// run without a thought. What to do with either is the caller's policy.
///
/// This enum is exhaustive on purpose, as [`Rule`] is. The three answers
/// are the whole question. A fourth would change what a caller's gate means
/// by "reads only". So it must break every caller's `match` at compile time,
/// rather than reach a fallback arm nobody chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effect {
    /// The line changes nothing on the machine.
    ///
    /// Every part of the line is a known reader run with reading flags, and
    /// nothing is written. The [`Reach`] tells whether what it reads stays in
    /// the workspace.
    ReadsOnly(Reach),
    /// Something in the line changes things.
    ///
    /// It is a known writer, or writes through a redirect, or is a package
    /// manager or a build tool. Or a rule found it risky for what it changes.
    Changes,
    /// The guard cannot tell what the line does.
    ///
    /// The cause is a program it does not know, a dynamic program or script, or
    /// a line it could not read in full. It is never
    /// [`ReadsOnly`](Self::ReadsOnly): what cannot be read is not reads-only.
    Unknown,
}

/// Where the reads of a line that only reads land: the second half of
/// [`Effect::ReadsOnly`].
///
/// `Reach` is about reading what is not the project's.
///
/// [`Workspace`](Self::Workspace) says every place the line reads is the
/// project's own: inside a workspace folder, a temporary file, or the null
/// device. The repository's history, a startup file and a path the caller
/// protects are inside the workspace too.
///
/// [`Beyond`](Self::Beyond) says at least one read lands elsewhere: the home
/// folder, a system folder, anything else outside the workspace, or a secret
/// (a key, a credential) even inside it. A line that reads nothing
/// (`echo hi`, `pwd`) is `Workspace`.
///
/// What a line reads is:
/// - every file operand, and the source of every `<` redirect;
/// - the folders a lister lists;
/// - the working folder, when a reader with no file operand reads it
///   implicitly (`ls`, `git status`, `rg TODO`, `find`, `grep -r x`).
///
/// So `ls` run from outside the workspace, or after `cd ~`, is `Beyond`. A
/// reader whose implicit input the guard cannot place is `Beyond`, never
/// `Workspace`. A reader that goes below the folders it names reaches what
/// is below them; that is a recursive search, or a listing of every name. A
/// folder that holds a secret read that way is `Beyond`.
///
/// This enum is exhaustive on purpose, for the same reason as [`Effect`]: a
/// third answer would change what a caller's careful mode means by "stays in
/// the workspace".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reach {
    /// Every read stays inside a workspace folder or a harmless place.
    ///
    /// The harmless places are a temporary file and the null device. No read is
    /// of a secret.
    Workspace,
    /// At least one read lands elsewhere, or is a secret.
    Beyond,
}

/// Whether `unit`, a program known as `key`, follows the links in a folder.
///
/// It opens what it finds through the symbolic links it meets as it walks the
/// folder (see `reach`).
pub(crate) fn follows_links(unit: &Unit, key: &str) -> bool {
    reach::follows_links(unit, key)
}

/// Whether a word of `args` is the flag `short` or one of the `long` flags.
///
/// See `reach`.
pub(crate) fn flagged(args: &[Arg], short: char, long: &[&str]) -> bool {
    reach::flagged(args, short, long)
}

/// Returns how cautious a caller must be of an [`Effect`], from least to most.
///
/// The caller is one that lets reads in the workspace through. The order is:
/// reads in the workspace, reads beyond it, changes, unknown.
pub(crate) fn rank(effect: Effect) -> u8 {
    match effect {
        Effect::ReadsOnly(Reach::Workspace) => 0,
        Effect::ReadsOnly(Reach::Beyond) => 1,
        Effect::Changes => 2,
        Effect::Unknown => 3,
    }
}

/// Returns the effect of a line already split and judged by the rules.
///
/// `judge` uses the same `split` and `findings`. So the two answers cannot
/// disagree about what the units are.
pub(crate) fn of(split: &Split, findings: &[Finding], resolver: &ShellResolver) -> Effect {
    read_line(split, findings, resolver, Gather::EffectOnly).effect
}

/// Returns the places a line that only reads reads, and how each is read.
///
/// They come from the same reading as [`of`], and are `None` for any other
/// line. They are absolute, sorted, and without repeats. A read that is not a
/// place on a disk has none and is left out. Such a read is a device, or a
/// path on another drive's own working folder. It is judged by its place
/// already.
pub(crate) fn paths(
    split: &Split,
    findings: &[Finding],
    resolver: &ShellResolver,
) -> Option<Vec<ReadPath>> {
    let reads = read_line(split, findings, resolver, Gather::Paths);
    matches!(reads.effect, Effect::ReadsOnly(_))
        .then(|| paths::resolve(&reads.landed, &reads.followed, resolver))
}

/// What reading a line gave.
///
/// It holds the line's effect. When the paths were asked for, it also holds
/// where each read landed, and which pipeline stages pass names on to a
/// program that opens them.
struct LineReading {
    effect: Effect,
    landed: Vec<paths::Landed>,
    followed: BTreeSet<(usize, usize)>,
}

/// What [`read_line`] gathers besides the line's effect.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gather {
    /// Nothing: the effect is all that is asked for.
    EffectOnly,
    /// Where each read lands too, for [`paths`].
    Paths,
}

/// Reads the line once: its effect, and the paths when `gather` asks.
fn read_line(
    split: &Split,
    findings: &[Finding],
    resolver: &ShellResolver,
    gather: Gather,
) -> LineReading {
    let mut seen = Seen::default();
    add_findings(&mut seen, findings);
    add_beside_units(&mut seen, split, resolver);
    let context = Context {
        resolver,
        producers: first_at_each_stage(split.units()),
        beyond: Cell::new(false),
        lost: Cell::new(false),
        landed: (gather == Gather::Paths).then(|| RefCell::new(Vec::new())),
        followed: RefCell::default(),
        stage: Cell::new(None),
        physical: split.keeps_physical_path(),
        dir: RefCell::new(None),
        cd_target: Cell::new(false),
        placed: RefCell::default(),
        entered: RefCell::default(),
    };
    for read in split.redirect_reads() {
        context
            .dir
            .replace(read.dir.as_deref().and_then(Arg::known).map(str::to_string));
        seen.add(place_effect(
            &context,
            read.shell,
            read.dir.as_deref(),
            &read.target,
            Manner::default(),
        ));
    }
    add_unit_effects(&mut seen, split, &context);
    seen.unknown |= context.lost.get();
    let effect = seen.effect(context.beyond.get());
    LineReading {
        effect,
        landed: context.landed.map(RefCell::into_inner).unwrap_or_default(),
        followed: context.followed.into_inner(),
    }
}

/// Adds the effect of each finding's rule.
fn add_findings(seen: &mut Seen, findings: &[Finding]) {
    for finding in findings {
        // A finding only an option the line does not show turns on is not
        // known to change anything: the line is not understood.
        if finding.reason.ends_with(crate::detect::UNREAD_OPTION) {
            seen.add(RawEffect::Unknown);
        } else {
            seen.add(rule_effect(finding.rule));
        }
    }
}

/// Adds what the line does that is read but not a unit.
///
/// These are the variables it sets, its loops, its redirects and the shares its
/// file tests look up.
fn add_beside_units(seen: &mut Seen, split: &Split, resolver: &ShellResolver) {
    seen.unknown |= split.holds_opaque();
    seen.unknown |= split
        .tested()
        .iter()
        .any(|(dir, word)| resolver.network(dir.as_deref(), word, Shell::Posix));
    seen.changes |= split.wrapper_changes();
    seen.unknown |= split.effect_sets().iter().any(|name| !harmless(name));
    seen.unknown |= split.effect_loops().iter().any(|name| !plain_loop(name));
    // A redirect is written from each folder the line may be in: once one
    // changes a file, the rest add nothing.
    seen.changes |= split.writes().iter().any(|write| {
        let place = resolver.place(
            Scope {
                dir: write.dir.as_deref(),
                dotglob: write.dotglob,
            },
            &write.target,
            write.shell,
            Access::Content,
        );
        !matches!(place, Place::Null)
    });
}

/// Returns the first unit at each pipeline stage, for what a stage is handed.
fn first_at_each_stage(units: &[Unit]) -> HashMap<(usize, usize), &Unit> {
    let mut producers = HashMap::new();
    for unit in units {
        if let Some(stage) = unit.stage {
            producers
                .entry((stage.pipeline, stage.index))
                .or_insert(unit);
        }
    }
    producers
}

/// Adds the effect of each unit, read from each folder it may run in.
///
/// A loop's words are read in place of its variable.
fn add_unit_effects(seen: &mut Seen, split: &Split, context: &Context<'_>) {
    for (at, first) in split.units().iter().enumerate() {
        // A `for` loop over words written out is read with each word in place
        // of its variable, as if the body were written out.
        let enclosing: Vec<_> = split
            .loop_bindings()
            .iter()
            .filter(|binding| binding.units.contains(&at))
            .collect();
        // Read from each other folder a `cd` before it may have left the
        // line in too, as `judge` judges it (see [`Unit::others`]).
        let moved: Vec<Unit> = first
            .others()
            .into_iter()
            .map(|dir| first.in_folder(dir))
            .collect();
        for unit in std::iter::once(first).chain(&moved) {
            context.stage.set(unit.stage);
            context
                .dir
                .replace(unit.dir.as_deref().and_then(Arg::known).map(str::to_string));
            // The shell applies the `..` of a `cd` target itself: `cd link/..`
            // is the folder `link` is in. A `cd` that keeps the physical path
            // does not do this. `cd` is not told, so a line with a `-P` lists
            // both. Bash and zsh fall back to the physical path when a folder
            // is missing before a `..`. So a part after a `..` is listed both
            // ways.
            context.cd_target.set(moves_to(unit).is_some());
            match substituted(unit, &enclosing) {
                Some(copies) => {
                    for copy in &copies {
                        seen.add(unit_effect(copy, context));
                    }
                }
                None => seen.add(unit_effect(unit, context)),
            }
        }
    }
}

/// What has been seen so far: a change beats not knowing, which beats
/// reading.
#[derive(Default)]
struct Seen {
    changes: bool,
    unknown: bool,
}

impl Seen {
    fn add(&mut self, effect: RawEffect) {
        match effect {
            RawEffect::Reads => {}
            RawEffect::Changes => self.changes = true,
            RawEffect::Unknown => self.unknown = true,
        }
    }

    /// Returns the line's effect, given whether a read reaches `beyond` the workspace.
    ///
    /// A line with a known writer changes things whatever else it holds. What
    /// the guard cannot read only matters when nothing is known to change. A
    /// line that only reads reaches `beyond` the workspace or stays in it.
    fn effect(&self, beyond: bool) -> Effect {
        if self.changes {
            Effect::Changes
        } else if self.unknown {
            Effect::Unknown
        } else if beyond {
            Effect::ReadsOnly(Reach::Beyond)
        } else {
            Effect::ReadsOnly(Reach::Workspace)
        }
    }
}

/// Returns what a finding of `rule` says about the line's effect.
///
/// No fallback arm: a new rule must be placed here.
fn rule_effect(rule: Rule) -> RawEffect {
    match rule {
        Rule::Delete
        | Rule::WipeDisk
        | Rule::Overwrite
        | Rule::GitDiscard
        | Rule::GitRemote
        | Rule::GitHistory
        | Rule::Permissions
        | Rule::SystemSettings
        | Rule::StopSystem
        | Rule::StopUnknown
        | Rule::DropData
        | Rule::DestroyResources => RawEffect::Changes,
        Rule::RunDownloaded | Rule::RunInput | Rule::Unknown | Rule::Unreadable => {
            RawEffect::Unknown
        }
        // Running as root changes nothing by itself: `sudo cat` reads only.
        // Nor does reading a key: `cat ~/.ssh/id_ed25519` reads only, and the
        // finding tells which file (the line's `Reach` is `Beyond`); what to
        // do about it is the caller's.
        Rule::Elevated | Rule::ReadSecret => RawEffect::Reads,
        // Sending a secret away sends data off the machine: it is not a read.
        Rule::SendSecret => RawEffect::Changes,
    }
}

/// Variables that set a language or a display and nothing that runs.
///
/// They are the only ones a line may set and still be read. Any other can
/// change which program runs (`PATH`, `LD_PRELOAD`) or what it does
/// (`GIT_PAGER`, `LESSOPEN`).
const HARMLESS_VARIABLES: [&str; 12] = [
    "LANG",
    "LC_ALL",
    "LC_COLLATE",
    "LC_CTYPE",
    "LC_MESSAGES",
    "LC_TIME",
    "TZ",
    "TERM",
    "COLUMNS",
    "LINES",
    "NO_COLOR",
    "CLICOLOR",
];

/// Whether setting the variable `name` leaves what programs run and do alone.
///
/// The name is as written. PowerShell's `env:X` counts too.
pub(crate) fn harmless(name: &str) -> bool {
    let name = name
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case("env:"))
        .map_or(name, |_| &name[4..]);
    HARMLESS_VARIABLES
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
}

/// The names zsh ties to the environment.
///
/// A `for` variable of one of these names would change the environment.
const TIED: [&str; 4] = ["path", "cdpath", "fpath", "manpath"];

/// Whether a `for` loop's variable is only a name for each of its words.
///
/// The variable must have a lower-case name that zsh does not tie to a search
/// path.
fn plain_loop(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !TIED.contains(&name)
}

/// The wrappers that only run the program after them, so what they run decides.
///
/// `find` is the one a `-exec` makes. Any other wrapper is a step the guard
/// does not judge: `flock` makes its lock file, `nohup` may make
/// `nohup.out`, and `tmux` and `screen` start sessions.
///
/// The words `{`, `!` and zsh's `repeat` start a command of their own. The
/// grammar reads them as a program (`! { ls; }`, `repeat 3 { ls; }`).
const WRAPPERS: [&str; 23] = [
    "sudo",
    "doas",
    "gsudo",
    "pkexec",
    "env",
    "nice",
    "ionice",
    "time",
    "gtime",
    "timeout",
    "gtimeout",
    "stdbuf",
    "xargs",
    "command",
    "builtin",
    "find",
    "noglob",
    "nocorrect",
    "-",
    "coproc",
    "{",
    "!",
    "repeat",
];

/// The folders where a program is still the one the shell finds by its name.
///
/// So `/usr/bin/cat` is `cat`. But `./cat` and `/tmp/x/cat` are whatever
/// someone put there.
const SYSTEM_FOLDERS: [&str; 4] = ["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"];

/// Returns what one unit does.
fn unit_effect(unit: &Unit, context: &Context<'_>) -> RawEffect {
    judge_unit(&received(unit), context)
}

/// Returns the unit with its arguments as the program receives them.
///
/// A PowerShell word with quotes in it (`--contents="\\evil\s"`) reaches the
/// program with the quotes taken off. It is judged so.
pub(crate) fn received(unit: &Unit) -> Cow<'_, Unit> {
    if unit.shell == Shell::PowerShell
        && unit
            .args
            .iter()
            .any(|arg| arg.known().is_some_and(|text| text.contains(['"', '\''])))
    {
        let mut copy = unit.clone();
        for arg in &mut copy.args {
            if let Arg::Known(text) = arg {
                *text = unquoted(text);
            }
        }
        return Cow::Owned(copy);
    }
    Cow::Borrowed(unit)
}

/// Returns what one unit does, its arguments as the program receives them.
fn judge_unit(unit: &Unit, context: &Context<'_>) -> RawEffect {
    let Some(key) = program(unit) else {
        return RawEffect::Unknown;
    };
    // A `cd` the guard follows only moves the line.
    let own = if let Some(target) = moves_to(unit) {
        // Going into a folder is a read of it: `cd ~` leaves the workspace
        // for whatever follows, a line of its own or the caller's next one.
        let entered = context
            .resolver
            .within(unit.dir.as_deref(), &target, unit.shell);
        let scope = Scope {
            dir: unit.dir.as_deref(),
            dotglob: unit.standing.dotglob,
        };
        let place = operands::entered(context, unit.shell, scope, &target);
        context.land(unit.shell, None, &entered, place.clone(), Manner::default());
        if matches!(place, Place::Unknown) {
            RawEffect::Unknown
        } else {
            RawEffect::Reads
        }
    } else {
        match unit.shell {
            Shell::Posix => posix(&key, unit),
            Shell::PowerShell => powershell(&key, unit),
            Shell::Cmd => cmd(&key, unit),
        }
    };
    let known_wrappers = unit
        .wrappers
        .iter()
        .all(|wrapper| WRAPPERS.contains(&wrapper.as_str()));
    match own {
        RawEffect::Reads if !known_wrappers => RawEffect::Unknown,
        RawEffect::Reads => operands(unit, &key, context),
        other => other,
    }
}

/// Returns the name the tables know the unit's program by, when it means that program.
///
/// The program must be known, not a script or batch file, and not named in
/// a folder other than the system's.
fn program(unit: &Unit) -> Option<String> {
    let text = unit.program.known()?;
    let base = match text.rfind(['/', '\\']) {
        Some(at) => {
            let folder = &text[..at];
            if unit.shell != Shell::Posix || !SYSTEM_FOLDERS.contains(&folder) {
                return None;
            }
            &text[at + 1..]
        }
        None => text,
    };
    let lower = base.to_ascii_lowercase();
    // `ls.bat` and `cat.exe` (in a POSIX shell) are files, not `ls` and
    // `cat`; on Windows `dir.exe` is `dir`.
    let scripts: &[&str] = if unit.shell == Shell::Posix {
        &[".exe", ".com", ".bat", ".cmd"]
    } else {
        &[".com", ".bat", ".cmd"]
    };
    if scripts.iter().any(|suffix| lower.ends_with(suffix)) {
        return None;
    }
    unit.key()
}
