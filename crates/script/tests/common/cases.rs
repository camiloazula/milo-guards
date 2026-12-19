//! The script guard's case files: what the words of a case mean, and the
//! runner.
//!
//! The runner checks every case of a file. The format is in CONTRIBUTING.md.
//! The reading of it is shared with the other guards (see [`format`]).
//!
//! A case is `LANGUAGE[@PATHS] ANSWER... | CODE`:
//! - `LANGUAGE` is `python`, `javascript` or `ruby`, read by [`format::head`].
//! - `PATHS` names the machine the code is judged on: `posix`, `macos`,
//!   `windows`, or a `paths` declaration earlier in the file. Without it, the
//!   code is judged on `posix`.
//! - The answer is `safe`, or fields. Rules are their wire names, comma
//!   separated.
//!
//! The fields are:
//! - `finds=RULES`: every rule is found, and `a/b` is either;
//! - `rules=RULES`: exactly these, in order;
//! - `first=RULE`: the first finding;
//! - `lacks=RULES`: none of them;
//! - `reason="..."` and `target="..."`: the reason and the target of the first
//!   finding of `first`, or of the one rule of `finds`;
//! - `instead="..."`: what that same finding says to do instead, or
//!   `instead=none` for no advice.
//!
//! Every case is also held to what every answer keeps. A reason is one plain
//! sentence with no trailing period. The same code gets the same answer twice.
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
use milo_guards_script::{judge, Language, Link, Paths, Protected, Rule, Secret};

use super::{macos, posix, windows};

/// One case of a case file.
#[derive(Debug, Clone)]
pub struct Case {
    /// Where it is: `tests/cases/NAME.cases:LINE`.
    pub origin: String,
    pub language: Language,
    /// The name of the paths the case is judged on, as the dump prints it.
    ///
    /// It is `posix`, `macos`, `windows` or the name of a `paths` line.
    pub machine: String,
    pub paths: Paths,
    pub expect: Expect,
    /// The code judged, decoded.
    pub code: String,
}

/// What a case expects of its code.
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
    /// The target of the same finding.
    pub target: Option<String>,
    /// What the same finding says to do instead.
    pub instead: Option<Instead>,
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

/// Returns the word a case file writes a language with.
pub fn language_name(language: Language) -> &'static str {
    match language {
        Language::Python => "python",
        Language::JavaScript => "javascript",
        Language::Ruby => "ruby",
        Language::Perl => "perl",
    }
}

impl Expect {
    /// Returns the answer as a case file writes it, its fields in a fixed
    /// order.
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
        if let Some(target) = &self.target {
            words.push(format!("target={target:?}"));
        }
        match &self.instead {
            Some(Instead::Says(instead)) => words.push(format!("instead={instead:?}")),
            Some(Instead::Nothing) => words.push("instead=none".to_string()),
            None => {}
        }
        words.join(" ")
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

/// Returns the cases of `source`, the text of the file `file`, or every
/// refusal.
pub fn parse(file: &str, source: &str) -> Result<Vec<Case>, Vec<String>> {
    format::parse(file, source).and_then(|records| cases(&records))
}

/// Returns the key a repeated case shares with the first.
///
/// It is the language, the paths, the code judged and the answer.
pub fn key(case: &Case) -> (&'static str, String, String, Expect) {
    (
        language_name(case.language),
        format!("{:?}", case.paths),
        case.code.clone(),
        case.expect.clone(),
    )
}

/// Returns one line for a case, its fields tab separated.
///
/// The fields are where it is, the language, the paths, the answer, and the
/// code as Rust writes a string.
pub fn dumped(case: &Case) -> String {
    format!(
        "{}\t{}\t{}\t{}\t{:?}",
        case.origin,
        language_name(case.language),
        case.machine,
        case.expect.spelled(),
        case.code
    )
}

/// Returns what is wrong with `case`.
///
/// There is one message for each expectation it misses, and one for a reason
/// that is not one plain sentence. There is one more when the same code gets
/// another answer the second time.
pub fn wrong(case: &Case) -> Vec<String> {
    let Case {
        origin,
        language,
        paths,
        expect,
        code,
        ..
    } = case;
    let assessment = judge(*language, code, paths);
    let findings = assessment.findings();
    let mut wrong = Vec::new();
    if judge(*language, code, paths) != assessment {
        wrong.push(format!(
            "{origin}: another answer the second time: {code:?}"
        ));
    }
    for finding in findings {
        let plain = |text: &str| {
            !text.is_empty() && !text.ends_with('.') && !text.contains(". ") && !text.contains('\n')
        };
        if !plain(&finding.reason) || finding.instead.as_deref().is_some_and(|text| !plain(text)) {
            wrong.push(format!(
                "{origin}: a reason is not one plain sentence with no trailing period: {finding:?}"
            ));
        }
    }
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
    let of = match expect.first {
        Some(_) => first,
        None => expect
            .finds
            .first()
            .and_then(|group| group.first())
            .and_then(|rule| findings.iter().find(|finding| finding.rule == *rule)),
    };
    missed.extend(missed_words(expect, of));
    if !missed.is_empty() {
        wrong.push(format!(
            "{origin}: expected {}: {code:?}\n    got {findings:?}",
            missed.join(", ")
        ));
    }
    wrong
}

/// Returns the expectations about the finding `of` that its words miss.
///
/// They are its `reason`, its `target` and its `instead`.
fn missed_words(expect: &Expect, of: Option<&milo_guards_script::Finding>) -> Vec<String> {
    let mut missed = Vec::new();
    if let Some(reason) = &expect.reason {
        if of.map(|finding| finding.reason.as_str()) != Some(reason.as_str()) {
            missed.push(format!("reason {reason:?}"));
        }
    }
    if let Some(target) = &expect.target {
        if of.and_then(|finding| finding.target.as_deref()) != Some(target.as_str()) {
            missed.push(format!("target {target:?}"));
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

/// Returns the cases of `records`, or every refusal.
///
/// A refusal is an unknown word or field, a malformed answer, an unknown
/// language or machine, or a repeated case.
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
        "CODE",
        machines,
        |record, code, machines| {
            case(&record.words, machines).map(|(language, (machine, paths), expect)| Case {
                origin: record.origin.clone(),
                language,
                machine,
                paths,
                expect,
                code: code.to_string(),
            })
        },
        |case| (case.origin.clone(), key(case)),
    )
}

/// Returns the language, paths (with their name) and answer of a case's words.
fn case(
    words: &[Word],
    machines: &HashMap<String, Paths>,
) -> Result<(Language, (String, Paths), Expect), Vec<String>> {
    let Some((language, machine)) = format::head(words) else {
        return Err(vec!["a case starts with its language".to_string()]);
    };
    let language = match language {
        "python" => Language::Python,
        "javascript" => Language::JavaScript,
        "ruby" => Language::Ruby,
        "perl" => Language::Perl,
        other => return Err(vec![format!("an unknown language `{other}`")]),
    };
    let machine = machine.unwrap_or("posix");
    let paths = machines
        .get(machine)
        .ok_or_else(|| vec![format!("no paths named `{machine}`")])?
        .clone();
    let expect = runner::answer_of(&words[1..], answer, whole)?;
    Ok((language, (machine.to_string(), paths), expect))
}

/// Returns `expect` with the word `name` (and its `value`) added.
fn answer(expect: &mut Expect, name: &str, value: Option<&str>) -> Result<(), String> {
    match (name, value) {
        ("safe", None) => expect.safe = true,
        ("finds", Some(value)) => expect.finds = runner::rule_groups(&Rule::ALL, value)?,
        ("rules", Some(value)) => expect.rules = Some(runner::rules(&Rule::ALL, value)?),
        ("first", Some(value)) => expect.first = Some(runner::rule(&Rule::ALL, value)?),
        ("lacks", Some(value)) => expect.lacks = runner::rules(&Rule::ALL, value)?,
        ("reason", Some(value)) => expect.reason = Some(value.to_string()),
        ("target", Some(value)) => expect.target = Some(value.to_string()),
        ("instead", Some("none")) => expect.instead = Some(Instead::Nothing),
        ("instead", Some(value)) => expect.instead = Some(Instead::Says(value.to_string())),
        ("safe", Some(_)) => return Err("`safe` takes no value".to_string()),
        ("finds" | "rules" | "first" | "lacks" | "reason" | "target" | "instead", None) => {
            return Err(format!("`{name}` takes a value: `{name}=...`"))
        }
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
        || expect.target.is_some()
        || expect.instead.is_some();
    if expect.safe && (risky || !expect.lacks.is_empty()) {
        return Err("`safe` takes no other rule field".to_string());
    }
    if !expect.safe && !risky && expect.lacks.is_empty() {
        return Err(
            "a case with no answer: `safe`, `finds`, `rules`, `first` or `lacks`".to_string(),
        );
    }
    if (expect.reason.is_some() || expect.target.is_some() || expect.instead.is_some())
        && !runner::names_one_rule(expect.first, &expect.finds)
    {
        return Err(
            "`reason`, `target` and `instead` take `first`, or `finds` of one rule".to_string(),
        );
    }
    Ok(())
}
