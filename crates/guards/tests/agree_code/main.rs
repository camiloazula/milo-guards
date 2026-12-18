//! The script guard and the shell guard give one answer for the same code.
//!
//! An agent refused code on a code tool can hand it to an interpreter on a
//! shell line. So `script::judge(language, code)` and
//! `shell::judge("python3 -c '<code>'")` must agree. JavaScript uses `node -e`
//! and Ruby `ruby -e`. Neither guard knows of the other.
//!
//! The code comes from three places. The first is every `python`, `python2`,
//! `javascript` and `ruby` case of the code reader's case files
//! (`crates/code/tests/cases/*.cases`). Each is judged on a POSIX machine, a
//! Mac and a Windows one. Python 2's cases are judged as Python.
//!
//! The second is every POSIX line of the shell guard's inline case files
//! (`crates/shell/tests/cases/inline*.cases`) of one shape. The line is only
//! `python3 -c WORD`, `node -e WORD` or `ruby -e WORD`, the word quoted whole.
//! Each is judged on the paths the case names. When those are a sample machine,
//! it is judged on the other two too.
//!
//! The third is code made here:
//! - each act on files after one or two `chdir`s, to places risky and harmless
//!   from the start;
//! - reads and writes of what the kernel serves;
//! - every act on paths the caller protects, names as a secret, or both;
//! - every act on paths through the links the caller resolves, from a workspace
//!   on either side;
//! - every act on paths through the drives the caller says WSL mounts, from a
//!   workspace on either side.
//!
//! For each, the whole answers are compared: every rule with its reason and
//! what it says to do instead. The targets are the guards' own: a path as the
//! code spells it, a word as the line spells it.
//!
//! The script guard's answer is read as a caller combines it:
//! - its findings, with each `run_program` replaced by what the shell guard
//!   finds in its target;
//! - the target read as the machine's shell reads it: cmd on Windows, POSIX
//!   elsewhere;
//! - `runs code the guard does not read fully` said only when nothing else is,
//!   as the shell guard says it.
//!
//! Both answers must be safe, or both risky, and the two sets of findings must
//! be the same.
//!
//! Where the two differ by design, [`BY_DESIGN`] says how and why, and a case
//! may differ only so. The list [`LEFT_OUT`] holds the cases that still differ
//! otherwise, each with both answers and the reason. It fails when one of them
//! comes to agree, so neither list goes stale.

#![cfg(all(feature = "shell", feature = "script", feature = "code"))]
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use milo_guards_testkit::cases as format;

use std::collections::BTreeMap;

mod cases;
mod compare;
mod tables;

use self::cases::made_cases;
use self::cases::reader_cases;
use self::cases::shell_cases;
use self::cases::Code;
use self::compare::compare;
use self::compare::language_name;
use self::compare::Compared;
use self::tables::BY_DESIGN;
use self::tables::LEFT_OUT;
use self::tables::WINDOWS_PATHS;
use self::tables::WINDOWS_PROGRAM;

/// A finding as the two answers are compared.
///
/// It holds its rule's wire name, its reason and what it says to do instead.
type Said = (String, String, Option<String>);

fn left_out(case: &Code) -> bool {
    LEFT_OUT.iter().any(|(machine, language, code, _)| {
        *machine == case.machine && *language == language_name(case.language) && *code == case.code
    })
}

#[test]
fn the_script_guard_and_the_shell_guard_agree_on_the_code_of_every_case() {
    let (reader, shell) = match (reader_cases(), shell_cases()) {
        (Ok(reader), Ok(shell)) => (reader, shell),
        (Err(why), _) | (_, Err(why)) => panic!("{why}"),
    };
    let made = made_cases();
    // Each source gives its cases, or the check is empty.
    assert!(
        reader.len() > 600,
        "only {} cases of the reader",
        reader.len()
    );
    assert!(
        shell.len() > 4_000,
        "only {} cases of the shell guard",
        shell.len()
    );
    assert!(made.len() > 1_500, "only {} cases made here", made.len());
    let cases: Vec<Code> = reader.into_iter().chain(shell).chain(made).collect();
    let mut wrong = Vec::new();
    let mut agreeing_left_out = Vec::new();
    let mut designed: BTreeMap<&str, usize> = BTreeMap::new();
    for case in &cases {
        match (compare(case), left_out(case)) {
            (Compared::Disagree(why), false) => wrong.push(why),
            (Compared::Disagree(_), true) => {}
            (Compared::ByDesign(whys), false) => {
                for why in whys {
                    *designed.entry(why).or_default() += 1;
                }
            }
            (_, true) => {
                agreeing_left_out.push(format!(
                    "{} on {}: {:?}",
                    case.origin, case.machine, case.code
                ));
            }
            (Compared::Agree, false) => {}
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} cases disagree:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
    assert!(
        agreeing_left_out.is_empty(),
        "left out, but the guards agree: take them out of LEFT_OUT\n{}",
        agreeing_left_out.join("\n")
    );
    // Each difference by design is met, or it says nothing.
    //
    // A program cmd cannot carry, and input a program is given, are in none of
    // the cases. The script guard's own cases hold them.
    for (_, _, why) in [BY_DESIGN[0], BY_DESIGN[3]] {
        assert!(
            designed.contains_key(why),
            "no case differs by design so: {why}"
        );
    }
    assert!(
        designed.contains_key(WINDOWS_PROGRAM),
        "no program on a Windows machine"
    );
    assert!(
        designed.contains_key(WINDOWS_PATHS),
        "no Windows path on a Windows machine"
    );
    assert!(
        designed.contains_key(BY_DESIGN[4].2),
        "no read of a path that cannot be placed"
    );
}

#[test]
fn a_left_out_case_says_why() {
    for (machine, language, code, why) in LEFT_OUT {
        assert!(!machine.is_empty(), "{code:?}");
        assert!(["python", "javascript"].contains(language), "{code:?}");
        assert!(!why.is_empty(), "{code:?}");
    }
}
