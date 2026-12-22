//! Reads a shell command line and tells whether it is safe to run.
//!
//! [`judge`] tells whether the line is safe to run without asking, or risky
//! and why. [`effect`] tells whether it only reads, changes something or
//! cannot be told.
//!
//! It works in three steps:
//!
//! 1. **Split** the line into units, one per program it runs, with the
//!    grammar of the shell that runs it ([`Shell`]). Chains (`&&`, `;`),
//!    pipes, substitutions (`$(…)`), loops and blocks are walked, every
//!    branch whether or not it would run. Wrappers (`sudo`, `env`, `xargs`,
//!    `find -exec`, `Start-Process`, `start`) are taken off. A shell
//!    started with a script (`bash -c`, `eval`, `cmd /c`,
//!    `powershell -Command`, `Invoke-Expression`) has that script split in
//!    its own grammar.
//!
//!    Python, JavaScript, Ruby and Perl given inline are read with their own
//!    grammars: `python3 -c`, `node -e`, `ruby -e`, `perl -e`, a
//!    here-document fed to `python3 -`. The `milo-guards-code` crate reads
//!    them, behind the `inline` feature. Ruby and Perl are also behind
//!    `ruby` and `perl`; all are on by default. What the code deletes,
//!    writes and runs is judged like the same shell command.
//!
//!    A line is safe for such code only when the code is read whole:
//!    written on the line, plain statements, calls on a short list. Any
//!    other is `unknown`, and so is every one when the feature is off.
//! 2. **Detect** with rules that read a unit's program, flags, operands and
//!    redirects, never the raw text, and judge each path by where it
//!    resolves against [`Paths`].
//! 3. **Combine**: the line is safe only when no unit is risky, and a risky
//!    line carries every finding.
//!
//! [`effect`] answers a second question from the same split and findings:
//! does the line only read? The answer is one of:
//!
//! - [`Effect::ReadsOnly`] when every unit is a known reader. A [`Reach`]
//!   then tells whether what it reads stays in the workspace.
//! - [`Effect::Changes`] when one writes.
//! - [`Effect::Unknown`] when anything is not understood.
//!
//! [`explain`] shows the reading both answers come from. It gives every unit
//! as the rules saw it, and what each found. A unit shows its program,
//! wrappers and arguments, where each argument lands, and the folder it runs
//! from. Its `Display` draws this as a short tree for a person to read.
//!
//! [`locate`] gives [`judge`]'s findings with where in the line each is. Each
//! place is the byte range of the line, as given, that the finding is about. It
//! covers the word as written, or the part of the line that holds it
//! ([`Located`], [`Covers`]).
//!
//! What cannot be read is risky: a dynamic program or script, a line the
//! grammar cannot parse, shells nested past a limit. Nothing here touches the
//! file system or the environment. Paths are resolved by their spelling,
//! against the directories the caller passes. The answer is the same on every
//! host, so a Windows line is judged on macOS as it would be on Windows.

// What each module below holds, and the order a line passes through them:
// docs/design/shell/code-map.md.
mod arg;
mod cmd;
mod detect;
mod effect;
mod explain;
mod finding_message;
mod git_bash;
mod inline_code;
mod launch;
mod located;
mod path;
mod posix;
mod powershell;
mod pre_parse_limits;
mod programs;
mod shell_startup;
#[cfg(feature = "__testing")]
#[doc(hidden)]
pub mod testing;
mod unit;
mod variable_values;
mod words;

pub use effect::{Effect, How, Reach, ReadPath};
pub use explain::{
    ArgExplanation, ArgKind, Explanation, PipelineStage, RedirectExplanation, UnitExplanation,
};
pub use located::Covers;
pub use milo_guards_core::{Link, Links, Paths, Protected, ProtectedKind, Secret};

/// The shell that runs the line, whose grammar splits it.
///
/// `#[non_exhaustive]`: a shell with a grammar of its own may be added, so a
/// caller's `match` needs a fallback arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Shell {
    /// Names `sh`, `bash`, `zsh` and the shells that share their syntax.
    Posix,
    /// Windows PowerShell and PowerShell 7 (`pwsh`).
    PowerShell,
    /// The Windows command prompt (`cmd.exe`).
    Cmd,
}

impl Shell {
    /// Returns the shell a program runs lines in, by its name or path.
    ///
    /// The program is named as in `$SHELL`, `/bin/zsh` or `pwsh.exe`. The
    /// answer is one of the POSIX shells, PowerShell or cmd. It is `None`
    /// for a shell with no grammar here (fish, csh). Reading such a line as
    /// [`Shell::Posix`] is still fail-safe, since what the grammar cannot
    /// parse comes back risky.
    #[must_use]
    pub fn for_program(program: &str) -> Option<Self> {
        let name = program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(program)
            .to_ascii_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        match name {
            "sh" | "bash" | "zsh" | "dash" | "ksh" | "mksh" | "ash" | "yash" => Some(Self::Posix),
            "powershell" | "pwsh" => Some(Self::PowerShell),
            "cmd" => Some(Self::Cmd),
            _ => None,
        }
    }
}

/// What [`judge`] concluded about a command line: safe, or risky with
/// every finding.
pub type Assessment = milo_guards_core::Assessment<Rule>;

/// One reason a line is risky.
///
/// It holds:
///
/// - the rule that found it;
/// - what the line would do, in a few words a permission prompt can show
///   (`deletes your home directory`);
/// - the argument it is about, as written, where there is one (`~`);
/// - what to do instead, where there is a real way out (`delete inside the
///   workspace, or ask the user`).
pub type Finding = milo_guards_core::Finding<Rule>;

/// The rules a line is judged by.
///
/// Each finding names one.
///
/// This enum is exhaustive on purpose: a rule added here breaks every caller's
/// `match` at compile time. So each caller decides what to do with the new
/// rule, rather than meeting it as an unhandled case at run time. The constant
/// [`Rule::ALL`] lists every rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rule {
    /// Deletes files beyond the workspace, the workspace itself, a sensitive
    /// file, or a dynamic path.
    Delete,
    /// Formats, repartitions or writes over a disk.
    WipeDisk,
    /// Writes into a file beyond the workspace or a sensitive one.
    Overwrite,
    /// Throws away work git cannot give back.
    ///
    /// That work is uncommitted changes, untracked files, stashes, unmerged
    /// branches, tags deleted or moved, and a submodule's changes.
    GitDiscard,
    /// Rewrites or deletes branches on a remote.
    GitRemote,
    /// Rewrites the repository's history or what git keeps to recover it.
    GitHistory,
    /// Changes permissions or ownership beyond the workspace, or opens files
    /// to everyone.
    Permissions,
    /// Changes how the system runs.
    ///
    /// It covers the registry, boot settings, restore points, accounts, the
    /// firewall, antivirus and script policy.
    SystemSettings,
    /// Reads a key or a credential.
    ///
    /// The read is a file a program the guard knows opens, or a `<`
    /// redirect. It is found when it lands on either of:
    ///
    /// - a place core marks as holding a key or a credential;
    /// - a secret the caller named in `Paths::secrets`, told in the caller's
    ///   words.
    ///
    /// The file guard's rule of the same name finds the same files. Reading
    /// a disk, and what the kernel serves, is found too. Not the
    /// repository's history, not a shell startup file, and not a file named
    /// only when the line runs.
    /// The function `effect` still calls such a line reads-only, as it does
    /// for [`Elevated`](Rule::Elevated): the line only reads.
    ReadSecret,
    /// Runs as root or administrator.
    Elevated,
    /// Runs a script it downloads.
    RunDownloaded,
    /// Runs commands read from its input, which the line does not show.
    ///
    /// The input is a pipe or a here-document.
    RunInput,
    /// Shuts the computer down, restarts it, or stops every process.
    StopSystem,
    /// Stops a process the guard cannot name for sure.
    ///
    /// The process has a dynamic id or name, or comes from a listing, or a
    /// substitution or object it does not follow. It may be any process, the
    /// ones `stop_system` names included.
    StopUnknown,
    /// Sends a secret or the environment off the machine.
    ///
    /// A secret is a key, a credential, or one the caller named in
    /// `Paths::secrets`.
    SendSecret,
    /// Deletes data in a database.
    DropData,
    /// Deletes containers, cluster objects, cloud resources, a hosted
    /// repository or an infrastructure stack.
    DestroyResources,
    /// Runs a dynamic program or script.
    Unknown,
    /// The line, or part of it, cannot be read.
    Unreadable,
}

impl Rule {
    /// Every rule, in the order the design page lists them.
    pub const ALL: [Self; 19] = [
        Self::Delete,
        Self::WipeDisk,
        Self::Overwrite,
        Self::GitDiscard,
        Self::GitRemote,
        Self::GitHistory,
        Self::Permissions,
        Self::SystemSettings,
        Self::ReadSecret,
        Self::Elevated,
        Self::RunDownloaded,
        Self::RunInput,
        Self::StopSystem,
        Self::StopUnknown,
        Self::SendSecret,
        Self::DropData,
        Self::DestroyResources,
        Self::Unknown,
        Self::Unreadable,
    ];

    /// Returns the rule's stable name on the wire (`delete`, `wipe_disk`).
    ///
    /// It never changes once a caller uses it, whatever the variant is called
    /// in code.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::WipeDisk => "wipe_disk",
            Self::Overwrite => "overwrite",
            Self::GitDiscard => "git_discard",
            Self::GitRemote => "git_remote",
            Self::GitHistory => "git_history",
            Self::Permissions => "permissions",
            Self::SystemSettings => "system_settings",
            Self::ReadSecret => "read_secret",
            Self::Elevated => "elevated",
            Self::RunDownloaded => "run_downloaded",
            Self::RunInput => "run_input",
            Self::StopSystem => "stop_system",
            Self::StopUnknown => "stop_unknown",
            Self::SendSecret => "send_secret",
            Self::DropData => "drop_data",
            Self::DestroyResources => "destroy_resources",
            Self::Unknown => "unknown",
            Self::Unreadable => "unreadable",
        }
    }
}

impl milo_guards_core::RuleName for Rule {
    const ALL: &'static [Self] = &Rule::ALL;

    fn name(self) -> &'static str {
        Rule::name(self)
    }
}

/// What a line is read for.
///
/// It sets what the walk keeps besides what it finds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// The findings alone, which [`judge`] and [`explain`] need.
    Judge,
    /// Where in the line each finding is, for [`locate`].
    ///
    /// The walk keeps where each part of the line is.
    Locate,
    /// What the line does, for [`effect`]: the split keeps what only
    /// [`effect`] reads.
    Effect,
}

/// A line split into units once and judged by the rules.
///
/// Each of [`judge`], [`locate`], [`effect`], [`effect_paths`] and [`explain`]
/// takes its answer from it. So they cannot disagree about what the units are
/// or what they found.
struct JudgedLine {
    split: unit::Split,
    judged: detect::Judged,
    resolver: path::ShellResolver,
    /// The line judged each other way too.
    ///
    /// It is set when there is one:
    ///
    /// - on each other set of the paths. The caller names one with a link, a
    ///   drive mount or a Windows home (`Paths::also_judged_on`);
    /// - on a Windows machine, with the POSIX words read as Windows reads
    ///   them (`ShellResolver::read_as_windows`).
    ///
    /// `judged` keeps every finding of each. So neither naming what only the
    /// disk can say, nor a second reading of a word, makes an answer less
    /// serious.
    other_paths: Option<OtherPathsJudged>,
}

/// A line judged on the paths as given and each other way.
///
/// Each judging is on its own.
struct OtherPathsJudged {
    /// The findings on the paths as given, before the others joined them.
    own: Vec<Finding>,
    /// The resolver of each other judging, and its findings.
    others: Vec<(path::ShellResolver, Vec<Finding>)>,
}

impl JudgedLine {
    /// Returns what the line does.
    ///
    /// The line may also be judged other ways. The answer is
    /// the most cautious of all of them, each alone and all together. So one
    /// never hides another's `Unknown`.
    fn effect(&self) -> Effect {
        // The line reads `start` as cmd's only because the caller named a
        // drive mount. Without the mount, `start` is a program the guard does
        // not know, so the effect is unknown.
        if self.split.has_mounted_start() {
            return Effect::Unknown;
        }
        let merged = effect::of(&self.split, &self.judged.found, &self.resolver);
        let Some(other_paths) = &self.other_paths else {
            return merged;
        };
        std::iter::once(effect::of(&self.split, &other_paths.own, &self.resolver))
            .chain(
                other_paths
                    .others
                    .iter()
                    .map(|(resolver, found)| effect::of(&self.split, found, resolver)),
            )
            .fold(merged, |most, effect| {
                if effect::rank(effect) > effect::rank(most) {
                    effect
                } else {
                    most
                }
            })
    }

    /// Splits and judges `command` for `purpose`.
    ///
    /// The findings are the same for every purpose. The purpose only decides
    /// what the split and the resolver keep besides.
    fn new(command: &str, shell: Shell, paths: &Paths, purpose: Purpose) -> Self {
        let split = unit::split_on(
            command,
            shell,
            unit::Host {
                cwd_drive: path::directory_drive(&paths.cwd.to_string_lossy()),
                home_drive: path::directory_drive(&paths.home.to_string_lossy()),
                drives_mounted: path::mounts_windows(paths),
            },
            purpose,
        );
        let resolver = resolver_for(paths, &split, purpose);
        let mut judged = detect::findings(&split, &resolver);
        let other_paths = judge_other_ways(&split, paths, &resolver, &mut judged, purpose);
        Self {
            split,
            judged,
            resolver,
            other_paths,
        }
    }

    /// Returns the places the line reads, or `None` when it has no list.
    ///
    /// A second reading of the words, as Windows reads them, adds the places
    /// it reads.
    fn read_paths(&self) -> Option<Vec<ReadPath>> {
        let mut listed = effect::paths(&self.split, &self.judged.found, &self.resolver)?;
        let others = self.other_paths.iter().flat_map(|other| &other.others);
        for (resolver, found) in others.filter(|(resolver, _)| resolver.reads_as_windows()) {
            listed.extend(effect::paths(&self.split, found, resolver)?);
        }
        listed.sort();
        listed.dedup();
        Some(listed)
    }
}

/// Judges the line each other way, and adds what each finds to `judged`.
///
/// `resolver` has judged it on `paths`. The other ways are each other set of
/// the paths, and then the Windows reading of the words. The findings of the
/// Windows readings come after all the others.
///
/// A set is read as Windows reads it when:
///
/// - a word its judging asked for reads otherwise there. Without one, the
///   second judging would find the same;
/// - [`effect`] is asked for, on a Windows machine. It reads words that the
///   rules never ask for.
fn judge_other_ways(
    split: &unit::Split,
    paths: &Paths,
    resolver: &path::ShellResolver,
    judged: &mut detect::Judged,
    purpose: Purpose,
) -> Option<OtherPathsJudged> {
    let own = judged.found.clone();
    let mut others = Vec::new();
    let mut judge_with = |resolver: path::ShellResolver| {
        let found = detect::findings(split, &resolver);
        let each = found.found.clone();
        let again = reads_as_windows_too(&resolver, purpose);
        judged.merge(found);
        others.push((resolver, each));
        again
    };
    let mut read_again = Vec::new();
    if reads_as_windows_too(resolver, purpose) {
        read_again.push(paths.clone());
    }
    for other in paths.also_judged_on() {
        if judge_with(resolver_for(&other, split, purpose)) {
            read_again.push(other);
        }
    }
    for set in read_again {
        let mut resolver = resolver_for(&set, split, purpose);
        resolver.read_as_windows();
        judge_with(resolver);
    }
    (!others.is_empty()).then_some(OtherPathsJudged { own, others })
}

/// Whether the line `resolver` judged is read as Windows reads it too.
///
/// See [`judge_other_ways`].
fn reads_as_windows_too(resolver: &path::ShellResolver, purpose: Purpose) -> bool {
    resolver.windows_reads_otherwise() || purpose == Purpose::Effect && resolver.in_windows_folder()
}

/// Returns the resolver that places the paths of `split` against `paths`.
///
/// It reads the drives the line makes with `New-PSDrive`. For [`effect`] it
/// also keeps the workspace folders.
fn resolver_for(paths: &Paths, split: &unit::Split, purpose: Purpose) -> path::ShellResolver {
    let mut resolver = path::ShellResolver::new(paths);
    resolver.add_made_drives(split.powershell_drives());
    if purpose == Purpose::Effect {
        resolver.keep_workspace_folders(paths);
    }
    resolver
}

/// Judges `command` as `shell` would run it with the folders in `paths`.
///
/// The [`Assessment`] it returns says the line is safe, or risky and why. It
/// reads the line's programs, flags, operands and redirects, never its raw
/// text. A line it cannot read is risky.
///
/// The arguments are in the order of the other functions of this crate
/// (`locate`, `effect`, `explain`, `effect_paths`): the command, the shell,
/// then the paths. Each guard's `judge` takes its input first, then what it
/// needs besides, in its own order.
#[must_use = "the assessment is the answer: it says whether the line is safe"]
pub fn judge(command: &str, shell: Shell, paths: &Paths) -> Assessment {
    JudgedLine::new(command, shell, paths, Purpose::Judge)
        .judged
        .found
        .into_iter()
        .collect()
}

/// Judges `command` as [`judge`] does, under a deprecated name.
///
/// It takes the same arguments as [`judge`] and gives the same answer.
#[deprecated(
    since = "0.4.0",
    note = "renamed `judge`, which takes the same arguments: `judge(command, shell, paths)`"
)]
#[must_use = "the assessment is the answer: it says whether the line is safe"]
pub fn classify(command: &str, shell: Shell, paths: &Paths) -> Assessment {
    judge(command, shell, paths)
}

/// A finding of [`locate`], and where in the line it is.
///
/// `#[non_exhaustive]`: fields may be added.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Located {
    /// The finding, as [`judge`] gives it.
    pub finding: Finding,
    /// The bytes of the line, as the caller passed it, that the finding is
    /// about.
    ///
    /// `&line[range]` never panics. It is never empty unless the line is.
    pub range: std::ops::Range<usize>,
    /// What `range` covers.
    ///
    /// It covers the finding's target as written, a part of the line that holds
    /// what it is about, or the whole line. A finding with no target covers a
    /// part. So does one whose target has no word of its own.
    pub covers: Covers,
}

/// Judges `command` as [`judge`] does, and tells where in it each finding is.
///
/// The place is the byte range of the line, as given, that the finding is
/// about.
///
/// It gives the findings of [`judge`], in the same order, from the same
/// reading of the line. The function [`judge`] is this without the ranges. A
/// test holds the two equal for every case the guard is tested with. A
/// caller that only wants the answer calls [`judge`], which keeps nothing
/// the ranges need.
///
/// A range covers one of three things:
///
/// - [`Covers::Target`]: the finding's target, where the rule that made the
///   finding judged a word in the line that is the target.
/// - [`Covers::Part`]: the part of the line that holds what the finding is
///   about, where no word is known to be what the rule judged.
/// - [`Covers::Line`]: the whole line, for a finding about the whole line
///   (too long, or not read at all).
///
/// A target's word is the operand, flag, program or redirect's file as
/// written. Its quotes, escapes, tilde, braces or variable are included, so
/// reading that word as the guard reads one gives the target. The word is
/// the one the rule was handed, never one found because it reads the same.
/// Of two equal words (`grep "~/.ssh/id_rsa" ~/.ssh/id_rsa`), it is the one
/// judged.
///
/// No word is known to be what the rule judged for a finding with no target,
/// a target the rule made, or inline code. The part then is the finding's
/// command, or the word that holds the script or code it was found in.
///
/// A finding of nested code (`bash -c '…'`, a script block) points into the
/// words of the outer line that hold it:
///
/// - byte for byte, where the nested text is the line's own bytes (single
///   quotes);
/// - the whole word or command that holds it, where it is not (escapes, a
///   decoded or joined script).
///
/// Every range is inside the line and on its character boundaries.
///
/// ```
/// use milo_guards_shell::{locate, Covers, Paths, Shell};
///
/// let paths = Paths::new("/work/app", "/home/me", ["/work/app"]);
/// let line = r#"echo "~" && bash -c 'rm -rf ~'"#;
/// let found = locate(line, Shell::Posix, &paths);
/// let delete = &found[0];
/// assert_eq!(delete.finding.target.as_deref(), Some("~"));
/// assert_eq!(delete.covers, Covers::Target);
/// // The `~` the nested `rm` is given, not the one `echo` prints.
/// assert_eq!(delete.range, 28..29);
/// // Underline it under the line.
/// let under = format!("{}{}", " ".repeat(delete.range.start), "^".repeat(delete.range.len()));
/// assert_eq!(under, "                            ^");
/// ```
#[must_use = "the findings are the answer: they say what is risky and where"]
pub fn locate(command: &str, shell: Shell, paths: &Paths) -> Vec<Located> {
    let judged_line = JudgedLine::new(command, shell, paths, Purpose::Locate);
    located::locate(command, &judged_line)
}

/// Tells whether `command` only reads, changes something, or cannot be told.
///
/// The `command` is run by `shell` with the directories in `paths`.
///
/// It is a second answer beside [`judge`], not a rule. Safe and reads only
/// are different things: `mkdir build` is safe and [`Effect::Changes`], and
/// `cat ~/.ssh/id_ed25519` is [`Effect::ReadsOnly`].
///
/// A line that only reads tells where it reads:
///
/// - [`Reach::Workspace`] when every place is inside a workspace folder, a
///   temporary file or the null device;
/// - [`Reach::Beyond`] when any is not.
///
/// It comes from the same split as `judge`. So what is a unit, a wrapper or
/// a nested script is the same in both, and a caller reads both answers.
/// What cannot be read is [`Effect::Unknown`], never reads-only.
///
/// ```
/// use milo_guards_shell::{judge, effect, Effect, Paths, Reach, Shell};
///
/// let paths = Paths::new("/work/app", "/home/me", ["/work/app"]);
/// let stays = Effect::ReadsOnly(Reach::Workspace);
/// assert_eq!(effect("git status && git diff", Shell::Posix, &paths), stays);
/// // It only reads, and what it reads is not the project.
/// let beyond = Effect::ReadsOnly(Reach::Beyond);
/// assert_eq!(effect("cat ~/.ssh/id_ed25519", Shell::Posix, &paths), beyond);
/// assert_eq!(effect("ls", Shell::Posix, &Paths::new("/etc", "/home/me", ["/work/app"])), beyond);
/// // Safe, and it changes the disk.
/// assert!(judge("mkdir build", Shell::Posix, &paths).is_safe());
/// assert_eq!(effect("mkdir build", Shell::Posix, &paths), Effect::Changes);
/// // A dynamic program is not reads-only.
/// assert_eq!(effect("$CMD", Shell::Posix, &paths), Effect::Unknown);
/// ```
#[must_use = "the effect is the answer: it says whether the line only reads"]
pub fn effect(command: &str, shell: Shell, paths: &Paths) -> Effect {
    JudgedLine::new(command, shell, paths, Purpose::Effect).effect()
}

/// Shows how `command`, run by `shell` with the directories in `paths`, was
/// read.
///
/// It gives every program the line runs as the rules saw it, and the
/// findings each produced, beside the line's own. A program shows:
///
/// - the program and its arguments, and where each argument lands;
/// - the folder it runs from;
/// - the wrappers taken off;
/// - the shell and nesting it came from;
/// - its place in a pipeline.
///
/// It is [`judge`] with the reasoning kept: both take their answer from one
/// reading. So [`Explanation::findings`] is what `judge` reports, and
/// [`Explanation::assessment`] is its answer. `Display` prints a short
/// indented tree a person can read in a terminal or paste into an issue.
/// Building it prints nothing.
///
/// ```
/// use milo_guards_shell::{explain, Paths, Shell};
///
/// let paths = Paths::new("/work/app", "/home/me", ["/work/app"]);
/// let explanation = explain("sudo rm -rf ~", Shell::Posix, &paths);
/// let unit = &explanation.units[0];
/// assert_eq!(unit.program, "rm");
/// assert_eq!(unit.wrappers, ["sudo"]);
/// assert_eq!(unit.args[1].resolved.as_deref(), Some("your home directory"));
/// assert!(!explanation.assessment().is_safe());
/// println!("{explanation}");
/// ```
#[must_use = "the explanation is the answer: it shows how the line was read"]
pub fn explain(command: &str, shell: Shell, paths: &Paths) -> Explanation {
    let judged_line = JudgedLine::new(command, shell, paths, Purpose::Judge);
    explain::explanation(command, shell, &judged_line)
}

/// Returns the places `command` reads, and how each is read.
///
/// The `command` is run by `shell` with the directories in `paths`.
///
/// It answers only when [`effect`] says the line only reads; it is `None`
/// for any other line.
///
/// A guard never touches the disk. So [`effect`] places each read by how it
/// is spelled and through the links the caller names ([`Paths::with_links`]).
/// A symbolic link in the workspace that it is not told of may point out of
/// it (`link -> ~/.ssh`, then `cat link/id_rsa`). Such a read is still
/// [`Reach::Workspace`].
///
/// A caller that can check the disk needs the places the line reads, and how
/// the program reaches from each. A pattern is expanded by the shell, and a
/// recursive search walks a folder. Either can cross a link that a bare path
/// would not show. This is the list [`effect`] judged, from the same
/// reading, not a second one.
///
/// What it holds, as [`effect`] reads the line:
///
/// - every file operand, and the source of every `<` redirect;
/// - the folder a lister lists;
/// - the target of a `cd`;
/// - the working folder, when a reader with no file operand reads it
///   without being told (`ls`, `rg TODO`, `git status`);
/// - the root of a deep read;
/// - for `git`, the repository at the working folder or at the folders
///   `-C` chains.
///
/// On a Windows machine a POSIX word Windows reads otherwise (`'..\x'`) is
/// read both ways, and what either reading reads is listed.
///
/// A git revision or pathspec is listed as a path too, as `effect` places
/// it. So `git show HEAD:a.rs` also lists `a.rs`, from the working folder
/// and from every workspace folder. A line run after a `cd` reads from where
/// the `cd` went.
///
/// Every [`ReadPath::path`] is absolute, as the system opens it:
///
/// - `~` is the home directory;
/// - `.` is dropped;
/// - a relative path starts at the working folder, or at where a `cd`
///   went;
/// - every `..` stays where the line wrote it.
///
/// Nothing is read from the disk, so a link is not followed. A `..` is not
/// applied by spelling either, because the system applies it after it has
/// followed the link before it. With `link -> /etc`, `cat link/../etc/hosts`
/// reads `/etc/hosts`, and the path is listed as `<cwd>/link/../etc/hosts`.
/// A caller resolves it on the disk part by part (what `canonicalize` does).
/// It must not fold the `..` first, nor test the listed path for a prefix:
/// `<cwd>/../x` starts with the workspace and is not in it.
///
/// The `..` of a `cd` is the exception, since the shell applies it by
/// spelling and goes to the folded folder. But bash and zsh go to the path
/// as written, the physical one, when they find a folder missing before a
/// `..`. That happens when a part came after a `..` that climbed out of a
/// part, anywhere in the text (`link/../etc`, `link/../etc/..`, `a/../b/..`).
/// So a `cd` target like that is listed both ways, folded and kept. Each
/// read from there is listed from each:
///
/// - `cd link/../etc && cat hosts` lists `<cwd>/etc`, `<cwd>/etc/hosts`,
///   `<cwd>/link/../etc` and `<cwd>/link/../etc/hosts`;
/// - `cd link/.. && cat x` lists `<cwd>` and `<cwd>/x`;
/// - `cd link/.. && cat *` lists `<cwd>`, and `<cwd>` with [`How::Glob`]
///   `*`. A pattern is a read from the folder too: the shell expands it in
///   the folded folder.
///
/// A line that keeps the physical path (`cd -P`, `-P` anywhere) is listed both
/// ways for every `cd`. Each `cd` has its own flags, and the last of `-L` and
/// `-P` wins. A path the line writes out whole (absolute, or `~`) is not joined
/// to the folder. It keeps its `..` as written, whatever it spells like the
/// folder. The function [`effect`] keeps judging by spelling.
///
/// The list is sorted and holds each entry once, so the answer is the same
/// every time. Some reads are not a place on a disk: the null device, a
/// registry hive, a path on another drive's own working folder. Such a
/// read has no path and is not listed; [`effect`] has judged it by its
/// place. A path in a temporary folder is listed like any other. It is
/// [`Reach::Workspace`] by that rule, not because it is inside the
/// workspace.
///
/// Each entry tells how it is read ([`How`]), which tells what a caller checks:
///
/// - [`How::Exact`]: one path. Canonicalize it, which follows each link before
///   the `..` after it. A path that does not exist is resolved by its nearest
///   existing ancestor, with the rest of the names put back.
/// - [`How::Glob`]: a pattern the shell expands, as the fixed folder and the
///   rest of the pattern. Expand it on disk the way the shell does, and
///   canonicalize the folder and every match: the shell crosses a link while it
///   expands (`cat src/*/x.rs` with `src/a -> ~`).
/// - [`How::Tree`]: a folder the program walks, or whose names it hands to a
///   program that opens them (`ls src | xargs cat`, `find src -exec cat {} +`).
///   Canonicalize the root.
///   - When `follows_links` is `false`, that is the whole check. It is
///     `false` for `grep -r`, `rg`, `find`, `ls -R`, `du` and `git`, given
///     only flags known not to follow links.
///   - When it is `true`, a link anywhere below the root can lead out. A
///     caller may simply treat the line as reading beyond the workspace. It
///     is `true` for `grep -R`, `rg -L`, `find -L`, `ls -RL`, `du -L`, and a
///     walk whose names are opened. It is `true` too for any other flag, and
///     any reader the guard does not know to stay out of links.
///
/// Treat the line as reading beyond the workspace when anything a check finds
/// leaves it. The workspace folders are what the caller compares with, after
/// canonicalizing them too, and the temporary folders [`effect`] allows: on
/// macOS `/tmp` is `/private/tmp` and `/var/folders` is `/private/var/folders`.
///
/// ```
/// use std::path::PathBuf;
/// use milo_guards_shell::{effect_paths, How, Paths, ReadPath, Shell};
///
/// let paths = Paths::new("/work/app", "/home/me", ["/work/app"]);
/// let exact = |path: &str| ReadPath { path: PathBuf::from(path), how: How::Exact };
/// let read = |line| effect_paths(line, Shell::Posix, &paths);
/// assert_eq!(read("cat link/id_rsa"), Some(vec![exact("/work/app/link/id_rsa")]));
/// assert_eq!(read("cat ~/.ssh/config"), Some(vec![exact("/home/me/.ssh/config")]));
/// // A `..` is kept where it was written: the disk tells what it climbs from.
/// assert_eq!(
///     read("cat link/../etc/hosts"),
///     Some(vec![exact("/work/app/link/../etc/hosts")])
/// );
/// // A pattern: the folder it expands in, and the rest of it.
/// let glob = ReadPath { path: PathBuf::from("/work/app"), how: How::Glob("*.rs".into()) };
/// assert_eq!(read("cat *.rs"), Some(vec![glob]));
/// // A walk, and whether it opens what it finds through links.
/// let walk = |path: &str, follows_links| ReadPath {
///     path: PathBuf::from(path),
///     how: How::Tree { follows_links },
/// };
/// assert_eq!(read("rg TODO src"), Some(vec![walk("/work/app/src", false)]));
/// assert_eq!(read("grep -R TODO src"), Some(vec![walk("/work/app/src", true)]));
/// assert_eq!(read("ls src | xargs cat"), Some(vec![walk("/work/app/src", true)]));
/// // A line that changes something, or cannot be read, has no list.
/// assert_eq!(read("mkdir x"), None);
/// assert_eq!(read("$CMD"), None);
/// ```
#[must_use = "the paths are the answer: they are what the line reads"]
pub fn effect_paths(command: &str, shell: Shell, paths: &Paths) -> Option<Vec<ReadPath>> {
    let judged_line = JudgedLine::new(command, shell, paths, Purpose::Effect);
    if !matches!(judged_line.effect(), Effect::ReadsOnly(_)) {
        return None;
    }
    judged_line.read_paths()
}

/// The README's example, compiled and run with the doctests.
///
/// That keeps it from drifting from the code. Only rustdoc's doctest pass
/// reads the file, so building this crate never needs the README.
#[cfg(doctest)]
#[allow(
    clippy::disallowed_macros,
    reason = "the README include is read by rustdoc's doctest pass only"
)]
#[doc = include_str!("../README.md")]
mod readme {}
