//! Comparing the two guards' whole answers for one case.

use crate::cases::Code;
use crate::tables::{
    BY_DESIGN, FILE_ACTS, MAPPED, SETTINGS_WRITE, SETTINGS_WRITES, UNREAD_FULLY, UNREAD_HERE,
    WINDOWS_MAPPED, WINDOWS_PROGRAM,
};
use crate::Said;
use milo_guards::code::declares_other_encoding;
use milo_guards::script::Language;
use milo_guards::shell::Shell;
use milo_guards::{script, shell, Assessment, Finding, Paths, RuleName};
use std::collections::BTreeSet;

/// Returns the shell guard's shell for the script guard's target lines.
///
/// The lines are for the machine `paths` describe.
pub(crate) fn shell_of(paths: &Paths) -> Shell {
    milo_guards::shell_of(script::target_shell(paths))
}

/// Returns the shell line that hands `code` to the interpreter of `language`.
pub(crate) fn line_of(language: Language, code: &str) -> String {
    let word = format!("'{}'", code.replace('\'', "'\\''"));
    match language {
        Language::Python => format!("python3 -c {word}"),
        Language::JavaScript => format!("node -e {word}"),
        Language::Ruby => format!("ruby -e {word}"),
        Language::Perl => format!("perl -e {word}"),
    }
}

pub(crate) fn language_name(language: Language) -> &'static str {
    match language {
        Language::Python => "python",
        Language::JavaScript => "javascript",
        Language::Ruby => "ruby",
        Language::Perl => "perl",
    }
}

pub(crate) fn said<R: RuleName>(findings: &[Finding<R>]) -> BTreeSet<Said> {
    findings
        .iter()
        .map(|finding| {
            (
                finding.rule.name().to_string(),
                finding.reason.clone(),
                finding.instead.clone(),
            )
        })
        .collect()
}

pub(crate) fn answer<R: RuleName>(assessment: &Assessment<R>) -> String {
    if assessment.is_safe() {
        return "safe".to_string();
    }
    assessment
        .findings()
        .iter()
        .map(|finding| {
            format!(
                "{} \"{}\" {:?}",
                finding.rule.name(),
                finding.reason,
                finding.target.as_deref().unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Drops the reason `runs code the guard does not read fully` beside any other.
pub(crate) fn settled(mut found: BTreeSet<Said>) -> BTreeSet<Said> {
    if found.iter().any(|said| said.1 != UNREAD_FULLY) {
        found.retain(|said| said.1 != UNREAD_FULLY);
    }
    found
}

/// How two answers compare.
pub(crate) enum Compared {
    Agree,
    /// They differ by these findings of [`BY_DESIGN`] only.
    ByDesign(Vec<&'static str>),
    /// They differ otherwise: why, with both answers.
    Disagree(String),
}

/// Returns the script guard's findings as a caller combines them with the shell
/// guard's.
///
/// Each `run_program` is replaced by what the shell guard finds in its target.
/// Each mapped finding is replaced by its shell spelling. With them comes what
/// the shell guard said of each target.
fn combine(
    script: &script::Assessment,
    shell_of_targets: Shell,
    paths: &Paths,
) -> (BTreeSet<Said>, Vec<String>) {
    let mut combined: BTreeSet<Said> = BTreeSet::new();
    let mut programs = Vec::new();
    for finding in script.findings() {
        if finding.rule == script::Rule::RunProgram {
            if let Some(target) = &finding.target {
                let found = shell::judge(target, shell_of_targets, paths);
                programs.push(format!("{target:?}: {}", answer(&found)));
                combined.extend(said(found.findings()));
            }
            continue;
        }
        let mut one = said(std::slice::from_ref(finding));
        for (rule, reason, shell_rule, shell_reason) in MAPPED {
            if finding.rule.name() == rule && finding.reason == reason {
                one = [(shell_rule.to_string(), shell_reason.to_string(), None)].into();
            }
        }
        combined.extend(one);
    }
    (combined, programs)
}

/// Returns the script guard's answer, combined, against the shell guard's for
/// the whole code.
///
/// The script guard's answer is combined as a caller combines it with the shell
/// guard's answer for each program it starts.
pub(crate) fn compare(case: &Code) -> Compared {
    let Code {
        language,
        code,
        paths,
        machine,
        ..
    } = case;
    let script = script::judge(*language, code, paths);
    let shell = shell::judge(&line_of(*language, code), Shell::Posix, paths);
    // The shell guard does not read a line with a control character a
    // terminal acts on: it says so where the script guard says what the
    // code does.
    let unread_here = shell
        .findings()
        .iter()
        .any(|finding| finding.reason == "holds a control character a terminal acts on");
    if unread_here && !shell.is_safe() {
        return Compared::ByDesign(vec![UNREAD_HERE]);
    }
    let shell_of_targets = shell_of(paths);
    let windows = shell_of_targets == Shell::Cmd;
    let (mut combined, programs) = combine(&script, shell_of_targets, paths);
    let starts_program = script
        .findings()
        .iter()
        .any(|finding| finding.rule == script::Rule::RunProgram);
    if windows && starts_program {
        return windows_programs(case, &script, &shell, &combined, &programs);
    }
    let mut designed = take_by_design(&mut combined, &said(shell.findings()), *language, code);
    let ours = settled(combined);
    let mut theirs = settled(said(shell.findings()));
    designed.extend(take_settings_writes(&ours, &mut theirs));
    // A difference by design is one where the script guard says more, never
    // less, but for a write to a settings file.
    //
    // Without those findings, the two say the same. Or the shell guard says
    // only that it does not read the code whole.
    let only_unread = theirs.iter().all(|said| said.1 == UNREAD_FULLY);
    let same = ours == theirs || (!designed.is_empty() && ours.is_empty() && only_unread);
    let safe_alike =
        script.is_safe() == shell.is_safe() || (!designed.is_empty() && shell.is_safe());
    if same && safe_alike {
        return if designed.is_empty() {
            Compared::Agree
        } else {
            Compared::ByDesign(designed)
        };
    }
    let mut why = Vec::new();
    if !safe_alike {
        why.push("one is safe and the other risky".to_string());
    }
    for found in ours.difference(&theirs) {
        why.push(format!("{found:?} is not the shell guard's"));
    }
    for found in theirs.difference(&ours) {
        why.push(format!(
            "the shell guard's {found:?} is not the script guard's"
        ));
    }
    Compared::Disagree(format!(
        "{} on {machine}: {} {code:?}: {}\n    script: {}\n    shell:  {}{}",
        case.origin,
        language_name(*language),
        why.join(", "),
        answer(&script),
        answer(&shell),
        programs
            .iter()
            .map(|program| format!("\n    target {program}"))
            .collect::<Vec<_>>()
            .concat()
    ))
}

/// Takes the shell guard's finding of a settings file out of `theirs`, and gives why.
///
/// Only where the script guard, `ours`, finds the write as an `overwrite`.
fn take_settings_writes(
    ours: &BTreeSet<Said>,
    theirs: &mut BTreeSet<Said>,
) -> Option<&'static str> {
    if !ours.iter().any(|said| said.0 == "overwrite") {
        return None;
    }
    let before = theirs.len();
    theirs
        .retain(|said| said.0 != "system_settings" || !SETTINGS_WRITES.contains(&said.1.as_str()));
    (theirs.len() < before).then_some(SETTINGS_WRITE)
}

/// Takes each finding that differs by design out of `combined`, and gives why.
///
/// A finding differs by design when it differs from what the shell guard `said`
/// for a known reason.
fn take_by_design(
    combined: &mut BTreeSet<Said>,
    shell_said: &BTreeSet<Said>,
    language: Language,
    code: &str,
) -> Vec<&'static str> {
    let reads_key = combined.iter().any(|said| said.0 == "read_secret");
    let mut designed = Vec::new();
    for (rule, reason, why) in BY_DESIGN {
        let applies = if reason == BY_DESIGN[0].1 {
            language == Language::Python && declares_other_encoding(code)
        } else if reason == BY_DESIGN[3].1 {
            reads_key
        } else {
            true
        };
        let found = combined
            .iter()
            .find(|said| said.0 == rule && said.1 == reason)
            .cloned();
        if let Some(found) = found.filter(|_| applies) {
            if !shell_said.contains(&found) {
                combined.remove(&found);
                designed.push(why);
            }
        }
    }
    designed
}

/// Returns code that starts a program on a Windows machine, judged both ways.
///
/// The script guard's answer is combined with cmd's reading of each target. It
/// is held against the shell guard's answer for the whole code. Both must be
/// risky. Each finding of the shell guard about a file act must be one of
/// these:
/// - one of the combined answer's findings;
/// - excused by a program the script guard cannot write as a line, one finding
///   for each such program;
/// - one of [`WINDOWS_MAPPED`], where the shell guard's inline reading judges
///   the program as a POSIX unit and says what cmd does not do.
pub(crate) fn windows_programs(
    case: &Code,
    script: &Assessment<script::Rule>,
    shell: &Assessment<shell::Rule>,
    combined: &BTreeSet<Said>,
    programs: &[String],
) -> Compared {
    // A program with no target is one whose file acts the combined answer
    // cannot hold, since no line of it is read.
    //
    // The shell guard's findings are not tied to the program that made them: a
    // reason names a place, not a program. So they are held by count. Each
    // program with no target excuses one file-act finding of the shell guard
    // that the combined answer lacks, and no more.
    //
    // The file acts of the programs that have a target, and of the code's own
    // acts, are compared one for one. Each is in the combined answer, or uses
    // up an excuse.
    let mut excuses = script
        .findings()
        .iter()
        .filter(|finding| finding.rule == script::Rule::RunProgram && finding.target.is_none())
        .count();
    let mut why = Vec::new();
    if script.is_safe() != shell.is_safe() {
        why.push("one is safe and the other risky".to_string());
    }
    let mut mapped = Vec::new();
    for found in said(shell.findings()) {
        if !FILE_ACTS.contains(&found.0.as_str()) || combined.contains(&found) {
            continue;
        }
        if excuses > 0 {
            excuses -= 1;
            continue;
        }
        let shape = WINDOWS_MAPPED.iter().find(|(rule, reason, shape, _)| {
            *rule == found.0 && *reason == found.1 && case.code.contains(shape)
        });
        match shape {
            Some((_, _, _, because)) => mapped.push(*because),
            None => why.push(format!(
                "the shell guard's {found:?} is not the script guard's"
            )),
        }
    }
    if why.is_empty() {
        mapped.push(WINDOWS_PROGRAM);
        return Compared::ByDesign(mapped);
    }
    Compared::Disagree(format!(
        "{} on {}: {} {:?}: {}\n    script: {}\n    shell:  {}{}",
        case.origin,
        case.machine,
        language_name(case.language),
        case.code,
        why.join(", "),
        answer(script),
        answer(shell),
        programs
            .iter()
            .map(|program| format!("\n    target {program}"))
            .collect::<Vec<_>>()
            .concat()
    ))
}
