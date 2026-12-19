//! The line as the rules saw it: [`explain`](crate::explain) and the types it
//! returns.

use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use crate::detect::Judged;
use crate::path::{Access, Scope, ShellResolver};
use crate::unit::{self, Arg, Split, Unit};
use crate::{Assessment, Finding, JudgedLine, Shell};

/// How an argument's value is known.
///
/// `#[non_exhaustive]`: a caller's `match` needs a fallback arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ArgKind {
    /// Its value is in the text: `target`, `~/x`, `"a b"`.
    Known,
    /// A dynamic value: `$VAR`, `$(…)`, `%X%`.
    Unknown,
    /// Known except for the expansions in it: `"rm -rf $d"`.
    Template,
    /// What the previous stage of its pipeline hands it (`xargs`, `$_`).
    Input,
}

/// One argument of a unit, as written and as the rules read it.
///
/// `#[non_exhaustive]`: fields may be added.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ArgExplanation {
    /// The argument as written, with the quotes taken off a known value.
    ///
    /// A known argument holds its value with the quotes taken off: `a b` for
    /// `'a b'`, `git reset --hard` for the script of
    /// `bash -c 'git reset --hard'`. An unknown or template argument keeps its
    /// source text (`"$X"`, quotes and all), since it has no value yet. For
    /// what a pipeline passes on, it is a placeholder (`<input>`).
    pub written: String,
    /// How its value is known.
    pub kind: ArgKind,
    /// Where it would land if read as a path, in the words of a reason.
    ///
    /// An example is `your home directory`, from the folder the unit runs
    /// from. Every known argument that is not an option is placed, whether
    /// or not the program takes it as a path. So `reset` in `git reset` lands
    /// inside the workspace; the rules decide which are paths.
    ///
    /// `None` for an option (`-rf`, `/s`), a dynamic value, and what a pipeline
    /// passes on. In a POSIX shell nothing after the first `--` is an option: in
    /// `rm -- -rf`, `--` is not placed and `-rf` is.
    pub resolved: Option<String>,
}

/// Where a unit sits in a pipeline.
///
/// `#[non_exhaustive]`: fields may be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct PipelineStage {
    /// The pipeline's number in the line, from 1.
    pub pipeline: usize,
    /// The stage in it, from 0.
    pub index: usize,
}

/// One program the line runs, as the rules saw it.
///
/// `#[non_exhaustive]`: fields may be added.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnitExplanation {
    /// The shell whose grammar read it.
    pub shell: Shell,
    /// How many levels deep the script it came from is nested.
    ///
    /// It is the number the depth limit counts:
    /// - `0` for the line itself;
    /// - one more for each `bash -c`, `eval` or `cmd /c`;
    /// - one more for a part of the line that the grammar reads again. Examples
    ///   are what follows the `&&` in cmd's `set X=1 && del y`, and the stage
    ///   after `--%` in PowerShell.
    pub depth: usize,
    /// The program as written, after its wrappers came off.
    pub program: String,
    /// The name the rules know the program by (`rm` for `/bin/RM`).
    ///
    /// It is set when the program's value is known.
    pub key: Option<String>,
    /// The arguments, after the wrappers' own.
    pub args: Vec<ArgExplanation>,
    /// The wrappers taken off in front of the program, outermost first
    /// (`sudo`, `env`, `xargs`, `find`).
    pub wrappers: Vec<String>,
    /// The folder an earlier `cd` of the line moved to, as written.
    ///
    /// It is set when such a `cd` ran, and relative paths resolve from there.
    /// Every unit and redirect that runs from the same `cd` shares the one
    /// text. So a long folder is held once, not for every command after it.
    pub dir: Option<Arc<str>>,
    /// Whether a wildcard in its arguments may match a leading dot.
    pub hidden: bool,
    /// Its place in a pipeline, when it is a stage of one.
    pub stage: Option<PipelineStage>,
    /// The findings this unit produced.
    pub findings: Vec<Finding>,
}

/// A write a redirect makes (`> file`, `>> file`), as the rules saw it.
///
/// `#[non_exhaustive]`: fields may be added.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RedirectExplanation {
    /// The shell whose grammar read it.
    pub shell: Shell,
    /// The target as written.
    pub target: String,
    /// Where the target lands, in the words of a reason.
    ///
    /// It is read from the folder the redirect runs from. It is `None` when the
    /// target is dynamic.
    pub resolved: Option<String>,
    /// Gives the folder the unit runs in, as [`UnitExplanation::dir`] does.
    pub dir: Option<Arc<str>>,
    /// The findings this write produced.
    pub findings: Vec<Finding>,
}

/// How the guard read a line: every unit as the rules saw it.
///
/// It also holds what each unit found. The function
/// [`explain`](crate::explain) returns it.
///
/// `Display` prints it as a short indented tree. `judge` takes its
/// answer from the same reading, so [`findings`](Self::findings) is what
/// `judge` reports.
///
/// `#[non_exhaustive]`: fields may be added.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Explanation {
    /// The line, as given.
    pub command: String,
    /// The shell that was said to run it.
    pub shell: Shell,
    /// Every program the line runs, in the order the split found them.
    pub units: Vec<UnitExplanation>,
    /// The writes the line's redirects make.
    pub redirects: Vec<RedirectExplanation>,
    /// What the line itself found, apart from any unit.
    ///
    /// Examples are a part that cannot be read, a dynamic script or program,
    /// and a limit hit.
    pub line: Vec<Finding>,
    /// Every finding of the line, each once: what `judge` reports.
    findings: Vec<Finding>,
}

impl Explanation {
    /// Returns every finding of the line, each once, in the order `judge`
    /// reports them.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// Returns what `judge` answers for the line: safe when there is no finding.
    pub fn assessment(&self) -> Assessment {
        self.findings.iter().cloned().collect()
    }
}

/// Returns the name of a shell in the tree.
const fn shell_name(shell: Shell) -> &'static str {
    match shell {
        Shell::Posix => "posix",
        Shell::PowerShell => "powershell",
        Shell::Cmd => "cmd",
    }
}

pub(crate) fn explanation(command: &str, shell: Shell, judged_line: &JudgedLine) -> Explanation {
    let JudgedLine {
        split,
        judged,
        resolver,
        ..
    } = judged_line;
    let Judged {
        found,
        line,
        units,
        writes,
        ..
    } = judged;
    // Arguments run from the same folder land in the same place. So each
    // word is placed once for each folder. A runner read many ways hands
    // thousands of copies of a few words on. A loop runs one word in
    // thousands of units.
    let mut placed = LandingCache::new();
    let mut folders = ExplainedFolders::new();
    Explanation {
        command: command.to_string(),
        shell,
        units: split
            .units()
            .iter()
            .zip(units)
            .map(|(unit, findings)| of_unit(unit, findings, resolver, &mut placed, &mut folders))
            .collect(),
        redirects: redirects(split, writes, resolver, &mut folders),
        line: line.clone(),
        findings: found.clone(),
    }
}

fn redirects(
    split: &Split,
    writes: &[Vec<Finding>],
    resolver: &ShellResolver,
    folders: &mut ExplainedFolders,
) -> Vec<RedirectExplanation> {
    split
        .writes()
        .iter()
        .zip(writes)
        .map(|(write, findings)| RedirectExplanation {
            shell: write.shell,
            target: write.target.text().to_string(),
            resolved: resolved(
                &write.target,
                Scope {
                    dir: write.dir.as_deref(),
                    dotglob: write.dotglob,
                },
                write.shell,
                resolver,
                WordLanding::Written,
            ),
            dir: folder(write.dir.as_ref(), folders),
            findings: findings.clone(),
        })
        .collect()
}

/// What a word is that lands somewhere.
#[derive(Clone, Copy)]
enum WordLanding {
    /// An argument of a command.
    Argument,
    /// The file a redirect writes into.
    Written,
}

/// Returns where `arg` lands from `scope`'s folder, in words.
///
/// It is `None` when `arg` is not a value the text gives.
fn resolved(
    arg: &Arg,
    scope: Scope<'_>,
    shell: Shell,
    resolver: &ShellResolver,
    landing: WordLanding,
) -> Option<String> {
    arg.known()?;
    let place = match landing {
        WordLanding::Written => resolver.place_into(scope, arg, shell, Access::Item),
        WordLanding::Argument => resolver.place(scope, arg, shell, Access::Item),
    };
    Some(place.words().to_string())
}

/// Where each word lands, keyed by four things.
///
/// The keys are the folder it runs from, its shell, whether its wildcards match
/// hidden names, and its text. The folder is the whole [`Arg`], not its text.
/// So `cd '$Y'` and `cd $Y` spell the same text. But one is a folder the text
/// names, and the other one is dynamic.
type LandingCache<'a> = HashMap<(Option<&'a Arg>, &'static str, bool, &'a str), Option<String>>;

fn of_unit<'a>(
    unit: &'a Unit,
    findings: &[Finding],
    resolver: &ShellResolver,
    placed: &mut LandingCache<'a>,
    folders: &mut ExplainedFolders,
) -> UnitExplanation {
    // In a POSIX shell the first `--` ends the options: what follows it is an
    // operand, whatever it starts with (`rm -- -rf` deletes a file `-rf`).
    let mut ended = false;
    let dir = unit.dir.as_deref();
    UnitExplanation {
        shell: unit.shell,
        depth: unit.depth,
        program: unit.program.text().to_string(),
        key: unit.key(),
        args: unit
            .args
            .iter()
            .map(|arg| {
                let option = !ended
                    && arg
                        .known()
                        .is_some_and(|text| is_option_or_switch(text, unit.shell));
                ended |= unit.shell == Shell::Posix && arg.known() == Some("--");
                (arg, option)
            })
            .map(|(arg, option)| ArgExplanation {
                written: arg.text().to_string(),
                kind: match arg {
                    Arg::Known(_) => ArgKind::Known,
                    Arg::Unknown(_) => ArgKind::Unknown,
                    Arg::Template { .. } => ArgKind::Template,
                    Arg::Input => ArgKind::Input,
                    Arg::Null => ArgKind::Unknown,
                },
                resolved: arg.known().filter(|_| !option).and_then(|text| {
                    placed
                        .entry((dir, shell_name(unit.shell), unit.standing.dotglob, text))
                        .or_insert_with(|| {
                            resolved(
                                arg,
                                Scope {
                                    dir: unit.dir.as_deref(),
                                    dotglob: unit.standing.dotglob,
                                },
                                unit.shell,
                                resolver,
                                WordLanding::Argument,
                            )
                        })
                        .clone()
                }),
            })
            .collect(),
        wrappers: unit.wrappers.clone(),
        dir: folder(unit.dir.as_ref(), folders),
        hidden: unit.standing.dotglob,
        stage: unit.stage.map(|stage| PipelineStage {
            pipeline: stage.pipeline,
            index: stage.index,
        }),
        findings: findings.to_vec(),
    }
}

/// The text of each folder a `cd` moved to, keyed by the folder.
///
/// The units after a `cd` share one [`Arg`], and their explanations share one
/// text of it.
type ExplainedFolders = HashMap<*const Arg, Arc<str>>;

/// Returns the text of `dir`, shared with every unit that runs from the same folder.
///
/// The key is the address of the shared [`Arg`], which `split` holds while the
/// map lives, so it names one folder.
fn folder(dir: Option<&Rc<Arg>>, folders: &mut ExplainedFolders) -> Option<Arc<str>> {
    let dir = dir?;
    Some(Arc::clone(
        folders
            .entry(Rc::as_ptr(dir))
            .or_insert_with(|| Arc::from(dir.text())),
    ))
}

/// Whether `text` is an option, which is not read as a path.
///
/// Options are `-rf` and `--force`, and for PowerShell and cmd `/s`.
fn is_option_or_switch(text: &str, shell: Shell) -> bool {
    (text.len() > 1 && text.starts_with('-')) || (shell != Shell::Posix && unit::is_switch(text))
}

/// A text as the tree prints it, with the characters that mislead escaped.
///
/// These are written as escapes (`\n`, `\u{1b}`, `\u{202e}`):
/// - a control character: a newline, a tab, an ESC;
/// - a line or paragraph separator;
/// - a format character: a right-to-left override, a bidi isolate, a
///   zero-width space.
///
/// So what the line holds cannot pose as a line of the tree. Nor can it
/// reach a terminal as a sequence, or show its text in another order than
/// it is read. The fields stay raw; only the tree escapes.
struct Escaped<'a>(&'a str);

/// The format characters of Unicode 17.0.
///
/// They are the general category `Cf`, from its `DerivedGeneralCategory.txt`.
/// They draw nothing. The bidi controls among them (U+202A to U+202E, U+2066
/// to U+2069) reorder the text around them.
const FORMAT: [(char, char); 21] = [
    ('\u{00ad}', '\u{00ad}'),
    ('\u{0600}', '\u{0605}'),
    ('\u{061c}', '\u{061c}'),
    ('\u{06dd}', '\u{06dd}'),
    ('\u{070f}', '\u{070f}'),
    ('\u{0890}', '\u{0891}'),
    ('\u{08e2}', '\u{08e2}'),
    ('\u{180e}', '\u{180e}'),
    ('\u{200b}', '\u{200f}'),
    ('\u{202a}', '\u{202e}'),
    ('\u{2060}', '\u{2064}'),
    ('\u{2066}', '\u{206f}'),
    ('\u{feff}', '\u{feff}'),
    ('\u{fff9}', '\u{fffb}'),
    ('\u{110bd}', '\u{110bd}'),
    ('\u{110cd}', '\u{110cd}'),
    ('\u{13430}', '\u{1343f}'),
    ('\u{1bca0}', '\u{1bca3}'),
    ('\u{1d173}', '\u{1d17a}'),
    ('\u{e0001}', '\u{e0001}'),
    ('\u{e0020}', '\u{e007f}'),
];

/// Whether the tree writes `c` as an escape.
fn escaped(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_control();
    }
    c.is_control()
        || matches!(c, '\u{2028}' | '\u{2029}')
        || FORMAT.iter().any(|&(from, to)| (from..=to).contains(&c))
}

impl fmt::Display for Escaped<'_> {
    /// Writes printable ASCII as it is, and other text a run at a time.
    ///
    /// The runs fall between escapes. A tree can hold megabytes of nested
    /// script, so it is not written one character at a time.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.bytes().all(|byte| matches!(byte, b' '..=b'~')) {
            return f.write_str(self.0);
        }
        let mut from = 0;
        for (at, c) in self.0.char_indices().filter(|&(_, c)| escaped(c)) {
            f.write_str(self.0.get(from..at).unwrap_or_default())?;
            write!(f, "{}", c.escape_debug())?;
            from = at + c.len_utf8();
        }
        f.write_str(self.0.get(from..).unwrap_or_default())
    }
}

impl fmt::Display for Explanation {
    /// Returns a short indented tree of the line, its units, redirects and findings.
    ///
    /// Each unit comes with what it was read as and what it found. Then come
    /// the redirects, and what the line found itself. A folder is written in
    /// full at the first unit that runs from it. A later unit or redirect
    /// that runs from the same `cd` names that unit
    /// (`runs from unit 2's folder`). So a long folder is written once.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "line ({}): {}",
            shell_name(self.shell),
            Escaped(&self.command)
        )?;
        match self.findings.len() {
            0 => writeln!(f, "verdict: safe")?,
            1 => writeln!(f, "verdict: risky, 1 finding")?,
            n => writeln!(f, "verdict: risky, {n} findings")?,
        }
        let mut shown = Shown::new();
        for (at, unit) in self.units.iter().enumerate() {
            unit.write(f, at + 1, &mut shown)?;
        }
        for redirect in &self.redirects {
            redirect.write(f, &mut shown)?;
        }
        if !self.line.is_empty() {
            writeln!(f, "line findings")?;
            for finding in &self.line {
                write_finding(f, "  ", finding)?;
            }
        }
        Ok(())
    }
}

/// The unit that first wrote each folder in full, by the folder's shared
/// text.
type Shown = HashMap<*const u8, usize>;

/// Writes the line of the folder `dir`.
///
/// The first time it is written in full. After that it is written as the
/// folder of the unit that wrote it. The `number` is the unit writing it, and
/// `None` for a redirect.
fn write_dir(
    f: &mut fmt::Formatter<'_>,
    dir: Option<&Arc<str>>,
    number: Option<usize>,
    shown: &mut Shown,
) -> fmt::Result {
    let Some(dir) = dir else {
        return Ok(());
    };
    // Two copies of one text (an explanation a caller built or cloned)
    // are two folders here: each is written in full once.
    let key = dir.as_ptr();
    if let Some(first) = shown.get(&key) {
        return writeln!(f, "  runs from unit {first}'s folder");
    }
    if let Some(number) = number {
        shown.insert(key, number);
    }
    writeln!(f, "  runs from: {}", Escaped(dir))
}

impl UnitExplanation {
    fn write(&self, f: &mut fmt::Formatter<'_>, number: usize, shown: &mut Shown) -> fmt::Result {
        write!(f, "unit {number}: {}", Escaped(&self.program))?;
        if let Some(key) = self.key.as_deref().filter(|key| *key != self.program) {
            write!(f, " (read as {})", Escaped(key))?;
        }
        writeln!(f)?;
        write!(f, "  shell: {}", shell_name(self.shell))?;
        if self.depth > 0 {
            write!(f, ", nested {} deep", self.depth)?;
        }
        writeln!(f)?;
        if !self.wrappers.is_empty() {
            write!(f, "  wrappers: ")?;
            for (at, wrapper) in self.wrappers.iter().enumerate() {
                if at > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{}", Escaped(wrapper))?;
            }
            writeln!(f)?;
        }
        if let Some(stage) = self.stage {
            writeln!(f, "  pipeline {}, stage {}", stage.pipeline, stage.index)?;
        }
        write_dir(f, self.dir.as_ref(), Some(number), shown)?;
        if self.hidden {
            writeln!(f, "  wildcards match hidden names")?;
        }
        if !self.args.is_empty() {
            writeln!(f, "  args")?;
            // A unit may hold thousands of arguments: each line is written
            // in pieces, with no formatting to parse.
            for arg in &self.args {
                f.write_str("    ")?;
                fmt::Display::fmt(&Escaped(&arg.written), f)?;
                match (&arg.resolved, arg.kind) {
                    (Some(place), _) => {
                        f.write_str(" (as a path: ")?;
                        fmt::Display::fmt(&Escaped(place), f)?;
                        f.write_str(")")?;
                    }
                    (None, ArgKind::Unknown) => f.write_str(" (known only when it runs)")?,
                    (None, ArgKind::Template) => {
                        f.write_str(" (partly known only when it runs)")?;
                    }
                    (None, ArgKind::Input) => f.write_str(" (from the previous stage)")?,
                    (None, _) => {}
                }
                f.write_str("\n")?;
            }
        }
        write_findings(f, &self.findings)
    }
}

impl RedirectExplanation {
    fn write(&self, f: &mut fmt::Formatter<'_>, shown: &mut Shown) -> fmt::Result {
        write!(f, "redirect: writes to {}", Escaped(&self.target))?;
        if let Some(place) = &self.resolved {
            write!(f, " (as a path: {})", Escaped(place))?;
        }
        writeln!(f)?;
        write!(f, "  shell: {}", shell_name(self.shell))?;
        writeln!(f)?;
        write_dir(f, self.dir.as_ref(), None, shown)?;
        write_findings(f, &self.findings)
    }
}

fn write_findings(f: &mut fmt::Formatter<'_>, findings: &[Finding]) -> fmt::Result {
    if findings.is_empty() {
        return writeln!(f, "  safe");
    }
    writeln!(f, "  findings")?;
    for finding in findings {
        write_finding(f, "    ", finding)?;
    }
    Ok(())
}

fn write_finding(f: &mut fmt::Formatter<'_>, indent: &str, finding: &Finding) -> fmt::Result {
    write!(
        f,
        "{indent}{}: {}",
        finding.rule.name(),
        Escaped(&finding.reason)
    )?;
    if let Some(target) = &finding.target {
        write!(f, " ({})", Escaped(target))?;
    }
    writeln!(f)?;
    if let Some(instead) = &finding.instead {
        writeln!(f, "{indent}  instead: {}", Escaped(instead))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{escaped, Escaped, FORMAT};

    #[test]
    fn every_format_character_is_written_as_an_escape() {
        for &(from, to) in &FORMAT {
            for c in from..=to {
                assert!(escaped(c));
                let printed = Escaped(&c.to_string()).to_string();
                assert_eq!(printed, format!("\\u{{{:x}}}", u32::from(c)));
            }
        }
    }

    /// Lists the characters here rather than reading them from `FORMAT`.
    ///
    /// So a character the table lost is caught. The list holds every bidi
    /// control, and the format characters that most often hide in text.
    #[test]
    fn the_bidi_controls_and_common_invisible_characters_are_escapes() {
        let required = [
            '\u{202a}',
            '\u{202b}',
            '\u{202c}',
            '\u{202d}',
            '\u{202e}',
            '\u{2066}',
            '\u{2067}',
            '\u{2068}',
            '\u{2069}',
            '\u{00ad}',
            '\u{061c}',
            '\u{200b}',
            '\u{200c}',
            '\u{200d}',
            '\u{200e}',
            '\u{200f}',
            '\u{2060}',
            '\u{feff}',
            '\u{e0001}',
        ];
        for c in required {
            assert!(escaped(c), "{:x}", u32::from(c));
        }
    }

    #[test]
    fn other_text_is_written_as_it_is() {
        for text in ["rm -rf ~/x", "é", "日本", "a\u{301}", "\\", "'\""] {
            assert_eq!(Escaped(text).to_string(), text);
        }
    }
}
