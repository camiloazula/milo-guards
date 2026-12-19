//! The secrets guard's case files: what the words of a case mean, and the
//! runner.
//!
//! The runner checks every case of a file. The format is in CONTRIBUTING.md.
//! The reading of it is shared with the other guards (see [`format`]).
//!
//! A case is `ANSWER... | TEXT`. The answer is `safe`, or fields. Rules are
//! their wire names, comma separated. The fields are:
//! - `finds=RULES`: every rule is found, and `a/b` is either;
//! - `rules=RULES`: exactly these, in order;
//! - `first=RULE`: the first finding;
//! - `lacks=RULES`: none of them;
//! - `reason="..."` and `target="..."`: the reason and the masked target of the
//!   first finding of `first`, or of the one rule of `finds`;
//! - `span="..."`: the text has one span, and it covers exactly this;
//! - `covers="..."`: every byte of the first place this is in the text is in a
//!   span.
//!
//! A case file holds only texts with no credential-shaped value. The tests
//! build such values in Rust (`tests/common`), so that none sits in the
//! repository.
//!
//! Every case is also held to what every answer keeps. The spans of
//! `find_spans` are one for one with the findings of `find`, by rule. They are
//! on character boundaries, in order and apart.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "a test reads its case files from the crate's `tests/cases`"
)]

pub use milo_guards_testkit::cases as format;
use milo_guards_testkit::guard_runner as runner;

use format::Record;
use format::Word;
use milo_guards_secrets::{find, find_spans, Finding, Rule};

/// One case of a case file.
#[derive(Debug, Clone)]
pub struct Case {
    /// Where it is: `tests/cases/NAME.cases:LINE`.
    pub origin: String,
    pub expect: Expect,
    /// The text read, decoded.
    pub text: String,
}

/// What a case expects of its text.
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
    /// The text of the one span.
    pub span: Option<String>,
    /// A part of the text every byte of which is in a span.
    pub covers: Option<String>,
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
        for (name, value) in [
            ("reason", &self.reason),
            ("target", &self.target),
            ("span", &self.span),
            ("covers", &self.covers),
        ] {
            if let Some(value) = value {
                words.push(format!("{name}={value:?}"));
            }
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
/// The key is the text read and the answer.
pub fn key(case: &Case) -> (String, Expect) {
    (case.text.clone(), case.expect.clone())
}

/// Returns one line for a case, its fields tab separated.
///
/// The fields are where it is, the answer, and the text as Rust writes a
/// string.
pub fn dumped(case: &Case) -> String {
    format!(
        "{}\t{}\t{:?}",
        case.origin,
        case.expect.spelled(),
        case.text
    )
}

/// Returns what is wrong with `case`, one message per problem.
///
/// There is one message for each expectation it misses, and one when the spans
/// and the findings do not agree.
pub fn wrong(case: &Case) -> Vec<String> {
    let Case {
        origin,
        expect,
        text,
    } = case;
    let assessment = find(text);
    let findings = assessment.findings();
    let spans = find_spans(text);
    let shown: Vec<(Rule, &str)> = spans
        .iter()
        .map(|span| (span.rule, text.get(span.start..span.end).unwrap_or("?")))
        .collect();
    let mut wrong = Vec::new();
    let found: Vec<Rule> = findings.iter().map(|finding| finding.rule).collect();
    let spanned: Vec<Rule> = spans.iter().map(|span| span.rule).collect();
    let apart = spans.windows(2).all(|pair| pair[0].end <= pair[1].start);
    let bounded = spans.iter().all(|span| {
        span.start < span.end
            && text.is_char_boundary(span.start)
            && text.is_char_boundary(span.end)
    });
    if found != spanned || !apart || !bounded {
        wrong.push(format!(
            "{origin}: the spans do not agree with the findings: {text:?}\n    spans {spans:?}\n    findings {findings:?}"
        ));
    }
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
    missed.extend(missed_spans(expect, text, &spans, &shown));
    if !missed.is_empty() {
        wrong.push(format!(
            "{origin}: expected {}: {text:?}\n    got {findings:?}\n    spans {shown:?}",
            missed.join(", ")
        ));
    }
    wrong
}

/// Returns the expectations about the spans of `text` that it misses.
///
/// They are the one span `span` names, and the part `covers` names.
fn missed_spans(
    expect: &Expect,
    text: &str,
    spans: &[milo_guards_secrets::Span],
    shown: &[(Rule, &str)],
) -> Vec<String> {
    let mut missed = Vec::new();
    if let Some(span) = &expect.span {
        if shown.len() != 1 || shown[0].1 != span {
            missed.push(format!("span {span:?}"));
        }
    }
    if let Some(part) = &expect.covers {
        let covered = text.find(part.as_str()).is_some_and(|at| {
            (at..at + part.len()).all(|byte| {
                spans
                    .iter()
                    .any(|span| span.start <= byte && byte < span.end)
            })
        });
        if !covered {
            missed.push(format!("covers {part:?}"));
        }
    }
    missed
}

/// Returns the cases of `records`, or every refusal.
///
/// A refusal is an unknown word or field, a malformed answer, or a repeated
/// case.
fn cases(records: &[Record]) -> Result<Vec<Case>, Vec<String>> {
    let mut cases = Vec::new();
    let mut refused = Vec::new();
    for record in records {
        let result = match &record.text {
            None => Err(vec!["a case with no `| TEXT`".to_string()]),
            Some(text) => case(&record.words).map(|expect| {
                cases.push(Case {
                    origin: record.origin.clone(),
                    expect,
                    text: text.clone(),
                });
            }),
        };
        if let Err(whys) = result {
            refused.extend(
                whys.into_iter()
                    .map(|why| format!("{}: {why}", record.origin)),
            );
        }
    }
    refused.extend(format::repeated(
        cases.iter().map(|case| (case.origin.clone(), key(case))),
    ));
    if refused.is_empty() {
        Ok(cases)
    } else {
        Err(refused)
    }
}

/// Returns the answer of a case's words.
fn case(words: &[Word]) -> Result<Expect, Vec<String>> {
    runner::answer_of(words, add, whole)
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
        ("span", Some(value)) => expect.span = Some(value.to_string()),
        ("covers", Some("")) => return Err("`covers` takes a part of the text".to_string()),
        ("covers", Some(value)) => expect.covers = Some(value.to_string()),
        ("safe", Some(_)) => return Err("`safe` takes no value".to_string()),
        ("finds" | "rules" | "first" | "lacks" | "reason" | "target" | "span" | "covers", None) => {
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
        || expect.span.is_some()
        || expect.covers.is_some();
    if expect.safe && (risky || !expect.lacks.is_empty()) {
        return Err("`safe` takes no other field".to_string());
    }
    if !expect.safe && !risky && expect.lacks.is_empty() {
        return Err(
            "a case with no answer: `safe`, `finds`, `rules`, `first`, `lacks`, `span` or `covers`"
                .to_string(),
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
