//! The work `locate` does is held to a bound of the text the line's grammars parse.

use crate::common::lines::{
    deep_traps, dotglob_loops, input_redirects_over_many_units, long_alias, nested_outputs,
    open_bracket_shapes, open_brackets, variable_chain, wide_traps, wrapper_shapes, OUTPUT_SHAPES,
    VARIABLE_COPIES,
};
use crate::common::{check, posix};
use crate::noise::{paths_for, Lcg, SHELLS};
use crate::PIECES;
use milo_guards_shell::{testing, Paths, Rule, Shell};

/// The steps `locate` may take for each byte of text the grammars parse for a
/// line, and the counts beside them.
///
/// Those are the words it keeps, the pieces of its maps, and the arguments it
/// reads for where a script comes from (see `testing::ranges`).
pub(crate) const WORK_PER_BYTE: usize = 16;

pub(crate) const WORK_BASE: usize = 4 * 1024;

/// Whether `locate` kept to [`WORK_PER_BYTE`] for `line`; what it did when
/// not.
pub(crate) fn placed_within(line: &str, shell: Shell, paths: &Paths) -> Option<String> {
    let placed = testing::ranges(line, shell, paths);
    let bound = WORK_PER_BYTE * placed.parsed.max(line.len()) + WORK_BASE;
    (placed.work > bound).then(|| {
        format!(
            "{shell:?}: {} steps for {} bytes parsed, past {bound}: {:?}",
            placed.work,
            placed.parsed,
            line.get(..60.min(line.len())).unwrap_or_default()
        )
    })
}

#[test]
#[allow(clippy::too_many_lines, reason = "a list of lines, one each")]
fn locate_works_within_a_bound_of_the_text_it_reads() {
    // The lines that read the most for their length, held to their counts above
    // and in `tests/timing/`.
    //
    // They are nested traps, wide ones, an alias used thousands of times,
    // loops, and a long chain of variables. They are also nested outputs,
    // redirects over many units, wrappers read to a count, and the random
    // lines.
    let size = 64 * 1024;
    let mut lines: Vec<(Shell, String)> = vec![
        (Shell::Posix, deep_traps()),
        (Shell::Posix, wide_traps(size)),
        (Shell::Posix, long_alias(size)),
        (Shell::Posix, dotglob_loops(size)),
        (Shell::Posix, variable_chain(VARIABLE_COPIES)),
        (Shell::Posix, "bash -c 'rm -rf ~' ".repeat(3_000)),
        // One command that runs many scripts, with many arguments besides,
        // and one script handed many.
        (
            Shell::Posix,
            format!(
                "tar -cf x.tar {}",
                "--checkpoint-action=exec=ls ".repeat(2_000)
            ),
        ),
        (
            Shell::Posix,
            format!(
                "tar -cf x.tar {}{}",
                "--checkpoint-action=exec=ls ".repeat(1_500),
                "a ".repeat(8_000)
            ),
        ),
        (
            Shell::Posix,
            format!("eval {}", "'rm -rf ~' ".repeat(5_000)),
        ),
        // A group of many commands with many redirects, and groups in
        // groups, each with its own: every command holds every redirect of
        // each group it is in.
        (
            Shell::Posix,
            format!("{{ {}}} {}", "a; ".repeat(10_000), ">f ".repeat(10_000)),
        ),
        (
            Shell::Posix,
            format!("{}{}", "{ a; ".repeat(6_000), "} >f ".repeat(6_000)),
        ),
        (
            Shell::Posix,
            format!("{}{}", "( a; ".repeat(6_000), ") <f ".repeat(6_000)),
        ),
        (
            Shell::Posix,
            format!("bash -c 'rm -rf ~' {}", "a ".repeat(30_000)),
        ),
        (
            Shell::Posix,
            format!(
                "python3 -c \"import os; {}\"",
                (0..2_000).fold(String::new(), |code, at| {
                    code + "os.remove('/home/me/.ssh/k" + &at.to_string() + "'); "
                })
            ),
        ),
        (Shell::Posix, "eval rm -rf ~; ".repeat(4_000)),
        (
            Shell::Posix,
            format!(
                "python3 -c \"{}\"",
                "open('/home/me/x').read(); ".repeat(2_000)
            ),
        ),
        (
            Shell::PowerShell,
            "Remove-Item\u{a0}C:\\Windows; ".repeat(2_000),
        ),
        (Shell::Cmd, "set X=1 && rd /s /q C:\\x & ".repeat(2_000)),
    ];
    lines.push((Shell::Posix, nested_outputs(size)));
    for (head, part, tail) in OUTPUT_SHAPES {
        lines.push((Shell::Posix, format!("{head}{}{tail}", part.repeat(2_000))));
    }
    lines.extend(input_redirects_over_many_units().map(|line| (Shell::Posix, line)));
    for (shell, (head, part, tail), _) in wrapper_shapes() {
        lines.push((shell, format!("{head}{}{tail}", part.repeat(2_000))));
    }
    for (shell, head, tail, _) in open_bracket_shapes() {
        lines.push((shell, open_brackets(head, tail, size)));
    }
    let mut random = Lcg(11);
    for _ in 0..300 {
        let length = random.next() % 64;
        let line: String = (0..length)
            .map(|_| PIECES[random.next() % PIECES.len()])
            .collect::<Vec<_>>()
            .join(" ");
        for shell in SHELLS {
            lines.push((shell, line.clone()));
        }
    }
    let over: Vec<String> = lines
        .iter()
        .filter_map(|(shell, line)| placed_within(line, *shell, &paths_for(*shell)))
        .collect();
    assert!(over.is_empty(), "{}", over.join("\n"));
}

#[test]
fn a_line_full_of_letters_a_shell_does_not_know_is_unknown_and_one_of_known_ones_is_read() {
    // A letter the shell's table does not have is not guessed at: the line is
    // unknown, however many there are. Letters it has are flags, read as
    // such, however many.
    let paths = posix();
    let strange = format!("sh -c -{} 'rm -rf ~'", "Z".repeat(20_000));
    let words = format!("sh -c {}'rm -rf ~'", "-Z ".repeat(5_000));
    let known = format!("sh -c -{} 'rm -rf ~'", "E".repeat(20_000));
    let named = format!("sh -c {}'rm -rf ~'", "-O x ".repeat(5_000));
    for line in [&strange, &words, &named] {
        check(Shell::Posix, &paths, &[], &[(line, Rule::Unknown)]);
    }
    check(Shell::Posix, &paths, &[], &[(&known, Rule::Delete)]);
}
