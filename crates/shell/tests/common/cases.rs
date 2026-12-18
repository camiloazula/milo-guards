//! The shell guard's case files: what the words of a case mean, and the runner.
//!
//! The runner checks every case of a file. The format is in CONTRIBUTING.md.
//! The reading of it is shared with the other guards (see [`format`]).
//!
//! A case is `SHELL[@PATHS] ANSWER... | LINE`:
//! - `SHELL` is `posix`, `powershell` or `cmd`.
//! - `PATHS` names the machine the line is judged on: `posix`, `macos`,
//!   `windows`, or a `paths` declaration earlier in the file. Without it, a
//!   POSIX line is judged on `posix` and the others on `windows`.
//! - The answer is `safe`, or fields. Rules are their wire names, comma
//!   separated.
//!
//! The fields are:
//! - `finds=RULES`: every rule is found, and `a/b` is either;
//! - `rules=RULES`: exactly these, in order;
//! - `first=RULE`: the first finding;
//! - `lacks=RULES`: none of them;
//! - `reason="..."`: the reason of the first finding of `first`, or of the one
//!   rule of `finds`;
//! - `instead="..."`: what that finding says to do instead, or `instead=none`
//!   for no advice;
//! - `range="..."`: the text of the range `locate` gives that same finding;
//! - `at=N`: where that range starts, in bytes;
//! - `covering=target|part|line`: what the range covers;
//! - `effect=reads_workspace|reads_beyond|changes|unknown`.
//!
//! Every case also goes through [`super::disagreements`]. Its `effect`,
//! `explain`, `effect_paths` and `locate` agree with `judge`. The ranges
//! `locate` gives are in the line and read as their targets (see
//! [`super::misplaced`]). Every finding's reason and `instead` are each one
//! plain sentence (see [`unsaid`]).
//!
//! A declaration is `paths NAME FIELDS`, read by [`format::declaration`]. Its
//! fields are:
//! - `base=MACHINE`, or `cwd=` and `home=`;
//! - `workspace=`, one for each folder, after the base's;
//! - `folder=` or `file=`, a protected path, followed by its `words=`;
//! - `secret_folder=` or `secret_file=`, a secret the caller names, followed by
//!   its `words=`.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "a test reads its case files from the crate's `tests/cases`"
)]

pub use milo_guards_testkit::cases as format;
use milo_guards_testkit::guard_runner as runner;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use format::{Record, Word};
use milo_guards_core::RuleName;
use milo_guards_shell::{
    effect, judge, locate, Covers, Effect, Link, Paths, Protected, Reach, Rule, Secret, Shell,
};

use super::{disagreements, macos, posix, windows};

/// One case of a case file.
#[derive(Debug, Clone)]
pub struct Case {
    /// Where it is: `tests/cases/NAME.cases:LINE`.
    pub origin: String,
    pub shell: Shell,
    /// The name of the paths a case is judged on, as the dump prints it.
    ///
    /// It is `posix`, `macos`, `windows` or the name of a `paths` line.
    pub machine: String,
    pub paths: Paths,
    pub expect: Expect,
    /// The command line, decoded.
    pub line: String,
}

/// What a case expects of its line.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Expect {
    pub safe: bool,
    /// Each group must be found: one of its rules is.
    pub finds: Vec<Vec<Rule>>,
    /// The rules found, exactly and in order.
    pub rules: Option<Vec<Rule>>,
    pub first: Option<Rule>,
    pub lacks: Vec<Rule>,
    pub reason: Option<String>,
    /// What the finding of `reason` says to do instead.
    pub instead: Option<Instead>,
    /// The text of the range `locate` gives the finding of `reason`.
    pub range: Option<String>,
    /// Where that range starts, in bytes.
    pub at: Option<usize>,
    /// What that range covers.
    pub covers: Option<Covers>,
    pub effect: Option<Effect>,
}

/// What a case expects a finding to say to do instead.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Instead {
    /// No advice: `instead=none`.
    Nothing,
    /// This advice.
    Says(String),
}

impl Instead {
    /// Returns what `instead` on a finding says this is.
    fn of(instead: Option<&String>) -> Self {
        instead.map_or(Self::Nothing, |text| Self::Says(text.clone()))
    }
}

impl Expect {
    /// Returns the answer as a case file writes it, its fields in a fixed order.
    pub fn spelled(&self) -> String {
        let names = |rules: &[Rule]| {
            rules
                .iter()
                .map(|rule| rule.name())
                .collect::<Vec<_>>()
                .join(",")
        };
        let mut words = Vec::new();
        if self.safe {
            words.push("safe".to_string());
        }
        if !self.finds.is_empty() {
            let groups: Vec<String> = self
                .finds
                .iter()
                .map(|group| {
                    group
                        .iter()
                        .map(|rule| rule.name())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .collect();
            words.push(format!("finds={}", groups.join(",")));
        }
        if let Some(rules) = &self.rules {
            words.push(format!("rules={}", names(rules)));
        }
        if let Some(rule) = self.first {
            words.push(format!("first={}", rule.name()));
        }
        if !self.lacks.is_empty() {
            words.push(format!("lacks={}", names(&self.lacks)));
        }
        if let Some(reason) = &self.reason {
            words.push(format!("reason={reason:?}"));
        }
        match &self.instead {
            Some(Instead::Says(instead)) => words.push(format!("instead={instead:?}")),
            Some(Instead::Nothing) => words.push("instead=none".to_string()),
            None => {}
        }
        if let Some(range) = &self.range {
            words.push(format!("range={range:?}"));
        }
        if let Some(at) = self.at {
            words.push(format!("at={at}"));
        }
        if let Some(covers) = self.covers {
            words.push(format!("covering={}", covers_name(covers)));
        }
        if let Some(effect) = self.effect {
            words.push(format!("effect={}", effect_name(effect)));
        }
        words.join(" ")
    }
}

/// Returns what a range covers, as a case file writes it.
pub fn covers_name(covers: Covers) -> &'static str {
    match covers {
        Covers::Target => "target",
        Covers::Part => "part",
        Covers::Line => "line",
        _ => "other",
    }
}

/// Returns an effect as a case file writes it.
pub fn effect_name(effect: Effect) -> &'static str {
    match effect {
        Effect::ReadsOnly(Reach::Workspace) => "reads_workspace",
        Effect::ReadsOnly(Reach::Beyond) => "reads_beyond",
        Effect::Changes => "changes",
        Effect::Unknown => "unknown",
    }
}

/// Checks every case of the file named `name`.
///
/// A missing file, a refused line and a wrong case each fail the test, named by
/// file and line.
pub fn check(name: &str) {
    runner::check_cases(name, cases, wrong);
}

/// Returns the cases of the file named `name`; every refusal fails the test.
pub fn load(name: &str) -> Vec<Case> {
    runner::load_cases(name, cases)
}

/// Returns the cases of `source`, the text of the file `file`, or every refusal.
pub fn parse(file: &str, source: &str) -> Result<Vec<Case>, Vec<String>> {
    format::parse(file, source).and_then(|records| cases(&records))
}

/// Returns the key a repeated case shares with the first.
///
/// The key is the shell, the paths, the line and the answer.
pub fn key(case: &Case) -> (Shell, String, String, Expect) {
    (
        case.shell,
        format!("{:?}", case.paths),
        case.line.clone(),
        case.expect.clone(),
    )
}

/// Returns one line for a case, tab separated.
///
/// The line holds where the case is, the shell, the paths, the answer and the
/// line as Rust writes a string.
pub fn dumped(case: &Case) -> String {
    format!(
        "{}\t{:?}\t{}\t{}\t{:?}",
        case.origin,
        case.shell,
        case.machine,
        case.expect.spelled(),
        case.line
    )
}

/// Returns what is wrong with `case`.
///
/// There is one message for each expectation it misses, and for each answer
/// that disagrees with `judge`.
pub fn wrong(case: &Case) -> Vec<String> {
    let Case {
        origin,
        shell,
        paths,
        expect,
        line,
        ..
    } = case;
    let mut wrong: Vec<String> = disagreements(*shell, paths, [line.as_str()])
        .into_iter()
        .map(|why| format!("{origin}: {why}"))
        .collect();
    let assessment = judge(line, *shell, paths);
    let findings = assessment.findings();
    wrong.extend(
        findings
            .iter()
            .flat_map(unsaid)
            .map(|why| format!("{origin}: {why}: {line:?}")),
    );
    let found: Vec<Rule> = findings.iter().map(|finding| finding.rule).collect();
    let mut missed = Vec::new();
    if expect.safe && !assessment.is_safe() {
        missed.push("safe".to_string());
    }
    for group in &expect.finds {
        if !group.iter().any(|rule| found.contains(rule)) {
            missed.push(format!("finds {group:?}"));
        }
    }
    if let Some(rules) = &expect.rules {
        if &found != rules {
            missed.push(format!("rules {rules:?}"));
        }
    }
    let first = findings.first();
    if let Some(rule) = expect.first {
        if first.map(|finding| finding.rule) != Some(rule) {
            missed.push(format!("first {rule:?}"));
        }
    }
    for rule in &expect.lacks {
        if found.contains(rule) {
            missed.push(format!("lacks {rule:?}"));
        }
    }
    // The finding `reason` and `instead` are about: the first, or the one
    // of the one rule of `finds`.
    let of = match expect.first {
        Some(_) => first,
        None => expect
            .finds
            .first()
            .and_then(|group| group.first())
            .and_then(|rule| findings.iter().find(|finding| finding.rule == *rule)),
    };
    missed.extend(missed_words(expect, of));
    missed.extend(missed_placement(case, findings, of));
    if let Some(want) = expect.effect {
        let got = effect(line, *shell, paths);
        if got != want {
            missed.push(format!("effect {want:?}, got {got:?}"));
        }
    }
    if !missed.is_empty() {
        wrong.push(format!(
            "{origin}: expected {}: {line:?}\n    got {findings:?}",
            missed.join(", ")
        ));
    }
    wrong
}

/// Returns the expectations of the words of `of` that it misses.
///
/// `of` is the finding the words are about. The words are its `reason` and its
/// `instead`.
fn missed_words(expect: &Expect, of: Option<&milo_guards_shell::Finding>) -> Vec<String> {
    let mut missed = Vec::new();
    if let Some(reason) = &expect.reason {
        if of.map(|finding| finding.reason.as_str()) != Some(reason.as_str()) {
            missed.push(format!("reason {reason:?}"));
        }
    }
    if let Some(instead) = &expect.instead {
        if of
            .map(|finding| Instead::of(finding.instead.as_ref()))
            .as_ref()
            != Some(instead)
        {
            missed.push(format!("instead {instead:?}"));
        }
    }
    missed
}

/// Returns the expectations about where a finding sits that `locate` does not
/// meet.
///
/// The finding is `of`, the one `reason` and `instead` are about. The
/// expectations are `range`, `at` and `covers`.
fn missed_placement(
    case: &Case,
    findings: &[milo_guards_shell::Finding],
    of: Option<&milo_guards_shell::Finding>,
) -> Vec<String> {
    let Case {
        shell,
        paths,
        expect,
        line,
        ..
    } = case;
    let mut missed = Vec::new();
    if expect.range.is_none() && expect.at.is_none() && expect.covers.is_none() {
        return missed;
    }
    // The same finding, by its place among the line's: `locate` gives
    // `judge`'s, in the same order.
    let index = of.and_then(|of| {
        findings
            .iter()
            .position(|finding| std::ptr::eq(finding, of))
    });
    let located = locate(line, *shell, paths);
    let placed = index.and_then(|index| located.get(index));
    let range = placed.map(|placed| placed.range.clone());
    let text = range.clone().and_then(|range| line.get(range));
    if let Some(want) = &expect.range {
        if text != Some(want.as_str()) {
            missed.push(format!("range {want:?}, got {text:?}"));
        }
    }
    if let Some(want) = expect.at {
        if range.as_ref().map(|range| range.start) != Some(want) {
            missed.push(format!("at {want}, got {range:?}"));
        }
    }
    if let Some(want) = expect.covers {
        let got = placed.map(|placed| placed.covers);
        if got != Some(want) {
            missed.push(format!("covering {}, got {got:?}", covers_name(want)));
        }
    }
    missed
}

/// Returns what is wrong with what `finding` says.
///
/// Its reason and its `instead` must each be one plain sentence, as a
/// permission prompt shows it. Each must be not empty, on one line, with no
/// space at either end, no trailing period and no second sentence.
pub fn unsaid(finding: &milo_guards_shell::Finding) -> Vec<String> {
    [
        ("reason", Some(&finding.reason)),
        ("instead", finding.instead.as_ref()),
    ]
    .into_iter()
    .filter_map(|(field, text)| Some((field, text?)))
    .filter(|(_, text)| {
        text.is_empty()
            || text.trim() != text.as_str()
            || text.ends_with('.')
            || text.contains(['\n', '\r'])
            || text.contains(". ")
    })
    .map(|(field, text)| format!("the {field} {text:?} is not one plain sentence"))
    .collect()
}

/// Returns the cases of `records`, or every refusal.
///
/// A refusal is an unknown word or field, a malformed answer, an unknown
/// machine or a repeated case.
fn cases(records: &[Record]) -> Result<Vec<Case>, Vec<String>> {
    let machines: HashMap<String, Paths> = [
        ("posix".to_string(), posix()),
        ("macos".to_string(), macos()),
        ("windows".to_string(), windows()),
    ]
    .into_iter()
    .collect();
    runner::cases_of(
        records,
        "LINE",
        machines,
        |record, line, machines| {
            case(&record.words, machines).map(|(shell, (machine, paths), expect)| Case {
                origin: record.origin.clone(),
                shell,
                machine,
                paths,
                expect,
                line: line.to_string(),
            })
        },
        |case| (case.origin.clone(), key(case)),
    )
}

/// Returns the shell, paths (with their name) and answer of a case's words.
fn case(
    words: &[Word],
    machines: &HashMap<String, Paths>,
) -> Result<(Shell, (String, Paths), Expect), Vec<String>> {
    let Some(Word::Bare(head)) = words.first() else {
        return Err(vec!["a case starts with its shell".to_string()]);
    };
    let (shell, machine) = match head.split_once('@') {
        Some((shell, machine)) => (shell, Some(machine)),
        None => (head.as_str(), None),
    };
    let shell = match shell {
        "posix" => Shell::Posix,
        "powershell" => Shell::PowerShell,
        "cmd" => Shell::Cmd,
        other => return Err(vec![format!("an unknown shell `{other}`")]),
    };
    let machine = machine.unwrap_or(if shell == Shell::Posix {
        "posix"
    } else {
        "windows"
    });
    let paths = machines
        .get(machine)
        .ok_or_else(|| vec![format!("no paths named `{machine}`")])?
        .clone();
    let expect = runner::answer_of(&words[1..], answer, whole)?;
    Ok((shell, (machine.to_string(), paths), expect))
}

/// Adds the word `name`, and its `value`, to `expect`.
fn answer(expect: &mut Expect, name: &str, value: Option<&str>) -> Result<(), String> {
    match (name, value) {
        ("safe", None) => expect.safe = true,
        ("finds", Some(value)) => expect.finds = runner::rule_groups(&Rule::ALL, value)?,
        ("rules", Some(value)) => expect.rules = Some(runner::rules(&Rule::ALL, value)?),
        ("first", Some(value)) => expect.first = Some(runner::rule(&Rule::ALL, value)?),
        ("lacks", Some(value)) => expect.lacks = runner::rules(&Rule::ALL, value)?,
        ("reason", Some(value)) => expect.reason = Some(value.to_string()),
        ("instead", Some("none")) => expect.instead = Some(Instead::Nothing),
        ("instead", Some(value)) => expect.instead = Some(Instead::Says(value.to_string())),
        ("range", Some(value)) => expect.range = Some(value.to_string()),
        ("at", Some(value)) => {
            expect.at = Some(
                value
                    .parse()
                    .map_err(|_| format!("`at` takes a number of bytes, not `{value}`"))?,
            );
        }
        ("covering", Some(value)) => {
            expect.covers = Some(match value {
                "target" => Covers::Target,
                "part" => Covers::Part,
                "line" => Covers::Line,
                other => return Err(format!("an unknown covering `{other}`")),
            });
        }
        ("effect", Some(value)) => {
            expect.effect = Some(match value {
                "reads_workspace" => Effect::ReadsOnly(Reach::Workspace),
                "reads_beyond" => Effect::ReadsOnly(Reach::Beyond),
                "changes" => Effect::Changes,
                "unknown" => Effect::Unknown,
                other => return Err(format!("an unknown effect `{other}`")),
            });
        }
        ("safe", Some(_)) => return Err("`safe` takes no value".to_string()),
        (
            "finds" | "rules" | "first" | "lacks" | "reason" | "instead" | "range" | "at"
            | "covering" | "effect",
            None,
        ) => return Err(format!("`{name}` takes a value: `{name}=...`")),
        (other, None) => return Err(format!("an unknown word `{other}`")),
        (other, Some(_)) => return Err(format!("an unknown field `{other}`")),
    }
    Ok(())
}

/// Whether the answer's fields make one answer.
fn whole(expect: &Expect) -> Result<(), String> {
    let risky = !expect.finds.is_empty()
        || expect.rules.is_some()
        || expect.first.is_some()
        || expect.reason.is_some()
        || expect.instead.is_some()
        || expect.range.is_some()
        || expect.at.is_some()
        || expect.covers.is_some();
    if expect.safe && (risky || !expect.lacks.is_empty()) {
        return Err("`safe` takes no other rule field".to_string());
    }
    if !expect.safe && !risky && expect.lacks.is_empty() && expect.effect.is_none() {
        return Err(
            "a case with no answer: `safe`, `finds`, `rules`, `first`, `lacks` or `effect`"
                .to_string(),
        );
    }
    for (field, given) in [
        ("reason", expect.reason.is_some()),
        ("instead", expect.instead.is_some()),
        ("range", expect.range.is_some()),
        ("at", expect.at.is_some()),
        ("covering", expect.covers.is_some()),
    ] {
        if given && !runner::names_one_rule(expect.first, &expect.finds) {
            return Err(format!("`{field}` takes `first`, or `finds` of one rule"));
        }
    }
    Ok(())
}
