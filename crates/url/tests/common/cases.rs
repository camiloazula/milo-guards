//! The URL guard's case files: what the words of a case mean, and the runner.
//!
//! The runner checks every case of a file. The format is in CONTRIBUTING.md.
//! The reading of it is shared with the other guards (see [`format`]).
//!
//! A case is `[@PATHS] ANSWER... | URL`, or `address ANSWER... | ADDRESS`:
//! - `address` says the text is an address the caller connected to, judged by
//!   `judge_address`, with no paths.
//! - `@PATHS` names the machine a `file:` URL's path is placed on: `@posix`,
//!   `@macos`, `@windows`, or a `paths` declaration earlier in the file.
//!   Without it, the URL is judged on `posix`.
//! - The answer is `safe`, or fields. Rules are their wire names, comma
//!   separated.
//!
//! The fields are:
//! - `finds=RULES`: every rule is found, and `a/b` is either;
//! - `rules=RULES`: exactly these, in order;
//! - `first=RULE`: the first finding;
//! - `lacks=RULES`: none of them;
//! - `reason="..."` and `target="..."`: the reason and the target of the first
//!   finding of `first`, or of the one rule of `finds`.
//!
//! Every case is also held to what every answer keeps. A finding that the URL
//! or the address is unreadable carries no target, so no copy of it.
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
use milo_guards_url::{
    judge, judge_address, Assessment, Finding, Link, Paths, Protected, Rule, Secret,
};

use super::{macos, posix, windows};

/// One case of a case file.
#[derive(Debug, Clone)]
pub struct Case {
    /// Where it is: `tests/cases/NAME.cases:LINE`.
    pub origin: String,
    pub paths: Paths,
    pub expect: Expect,
    /// The URL judged, decoded; for an address case, the address.
    pub url: String,
    /// Whether the text is an address, judged by `judge_address`.
    pub address: bool,
}

impl Case {
    /// Returns the answer the guard gives the case's text.
    pub fn judged(&self) -> Assessment {
        if self.address {
            judge_address(&self.url)
        } else {
            judge(&self.url, &self.paths)
        }
    }
}

/// What a case expects of its URL.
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
    pub target: Option<String>,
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
/// It is what is judged (a URL on its paths, or an address), the text judged
/// and the answer.
pub fn key(case: &Case) -> (String, String, Expect) {
    (judged_on(case), case.url.clone(), case.expect.clone())
}

/// Returns what a case is judged on: `address` for an address, else its paths.
fn judged_on(case: &Case) -> String {
    if case.address {
        "address".to_string()
    } else {
        format!("{:?}", case.paths)
    }
}

/// Returns one line for a case, its fields tab separated.
///
/// The fields are where it is, the paths (`address` for an address), the
/// answer, and the URL or the address as Rust writes a string.
pub fn dumped(case: &Case) -> String {
    format!(
        "{}\t{}\t{}\t{:?}",
        case.origin,
        judged_on(case),
        case.expect.spelled(),
        case.url
    )
}

/// Returns what is wrong with `case`, one message per problem.
///
/// There is one message for each expectation it misses, and one when a finding
/// that the URL is unreadable carries a target.
pub fn wrong(case: &Case) -> Vec<String> {
    let Case {
        origin,
        expect,
        url,
        ..
    } = case;
    let assessment = case.judged();
    let findings = assessment.findings();
    let mut wrong = Vec::new();
    if findings
        .iter()
        .any(|finding| finding.rule == Rule::Unreadable && finding.target.is_some())
    {
        wrong.push(format!(
            "{origin}: an unreadable finding carries a target: {url:?}\n    got {findings:?}"
        ));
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
    let of: Option<&Finding> = match expect.first {
        Some(_) => first,
        None => expect
            .finds
            .first()
            .and_then(|group| group.first())
            .and_then(|rule| findings.iter().find(|finding| finding.rule == *rule)),
    };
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
    if !missed.is_empty() {
        wrong.push(format!(
            "{origin}: expected {}: {url:?}\n    got {findings:?}",
            missed.join(", ")
        ));
    }
    wrong
}

/// Returns the cases of `records`, or every refusal.
///
/// A refusal is an unknown word or field, a malformed answer, an unknown
/// machine, or a repeated case.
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
        "URL",
        machines,
        |record, url, machines| {
            case(&record.words, machines).map(|(paths, expect, address)| Case {
                origin: record.origin.clone(),
                paths,
                expect,
                url: url.to_string(),
                address,
            })
        },
        |case| (case.origin.clone(), key(case)),
    )
}

/// Returns the paths and answer of a case's words, and whether it is an
/// address.
fn case(
    words: &[Word],
    machines: &HashMap<String, Paths>,
) -> Result<(Paths, Expect, bool), Vec<String>> {
    let (machine, answer, address) = match words.first() {
        Some(Word::Bare(head)) if head.starts_with('@') => (&head[1..], &words[1..], false),
        Some(Word::Bare(head)) if head == "address" => ("posix", &words[1..], true),
        _ => ("posix", words, false),
    };
    let paths = machines
        .get(machine)
        .ok_or_else(|| vec![format!("no paths named `{machine}`")])?
        .clone();
    let expect = runner::answer_of(
        answer,
        |expect, name, value| {
            if name == "address" && value.is_none() {
                return Err("`address` must come first".to_string());
            }
            if address && name.starts_with('@') && value.is_none() {
                return Err(format!("an address is judged with no paths: `{name}`"));
            }
            add(expect, name, value)
        },
        whole,
    )?;
    Ok((paths, expect, address))
}

/// Returns `expect` with the word `name` (and its `value`) added.
fn add(expect: &mut Expect, name: &str, value: Option<&str>) -> Result<(), String> {
    match (name, value) {
        ("safe", None) => expect.safe = true,
        ("finds", Some(value)) => expect.finds = runner::rule_groups(&Rule::ALL, value)?,
        ("rules", Some(value)) => expect.rules = Some(runner::rules(&Rule::ALL, value)?),
        ("first", Some(value)) => expect.first = Some(runner::rule(&Rule::ALL, value)?),
        ("lacks", Some(value)) => expect.lacks = runner::rules(&Rule::ALL, value)?,
        ("reason", Some(value)) => expect.reason = Some(value.to_string()),
        ("target", Some(value)) => expect.target = Some(value.to_string()),
        ("safe", Some(_)) => return Err("`safe` takes no value".to_string()),
        ("finds" | "rules" | "first" | "lacks" | "reason" | "target", None) => {
            return Err(format!("`{name}` takes a value: `{name}=...`"))
        }
        (other, None) if other.starts_with('@') => {
            return Err(format!("the paths `{other}` must come first"))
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
        || expect.target.is_some();
    if expect.safe && (risky || !expect.lacks.is_empty()) {
        return Err("`safe` takes no other rule field".to_string());
    }
    if !expect.safe && !risky && expect.lacks.is_empty() {
        return Err(
            "a case with no answer: `safe`, `finds`, `rules`, `first` or `lacks`".to_string(),
        );
    }
    let one = runner::names_one_rule(expect.first, &expect.finds);
    if expect.reason.is_some() && !one {
        return Err("`reason` takes `first`, or `finds` of one rule".to_string());
    }
    if expect.target.is_some() && !one {
        return Err("`target` takes `first`, or `finds` of one rule".to_string());
    }
    Ok(())
}
