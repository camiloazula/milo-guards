//! Timing of loops and function bodies that run again, machine settings and writers.

use crate::common::{filled, posix};
use crate::noise::paths_for;
use crate::{assert_linear, serial};
use milo_guards_shell::Shell;

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn loops_and_function_bodies_that_run_again_elsewhere_are_read_in_linear_time() {
    let _serial = serial();
    // A loop or function body with a `cd` is judged from a few folders, however
    // deeply nested or called.
    //
    // Each unit and redirect of a loop with a `cd`, or of a function body a
    // `cd` comes after, is judged once more. It is judged from a folder only
    // known when it runs. It is also judged from the few folders the walk knows
    // it runs from: where each call is made, and where a loop's body ends. That
    // holds however many loops and bodies it is nested in, and however many
    // calls there are.
    let (shell, paths) = (Shell::Posix, posix());
    for (what, head, part) in [
        (
            "f() { … }; cd …; f; cd …; f…",
            "f() { rm -rf b > o < i; }; ",
            "cd d; f; cd /e; f; ",
        ),
        (
            "for … f … cd …",
            "f() { rm -rf b > o; }; for i in 1 2; do ",
            "f; cd /a; f; cd b; ",
        ),
        (
            "TRAPEXIT() { … }; cd …",
            "TRAPEXIT() { rm -rf b > o; }; ",
            "cd /a || cd b; ",
        ),
        // Every call is made before the `cd`.
        (
            "f() { … }; f; cd …; ls…",
            "f() { rm -rf b > o; }; ",
            "f; cd d; ls; ",
        ),
        // A use of an alias with words runs its last command with them.
        (
            "alias x='…' y=x; cd …; y ……",
            "alias x='rm -rf b' y=x; ",
            "cd d; y c > o; ",
        ),
    ] {
        assert_linear(what, shell, &paths, |size| {
            let tail = if head.contains(" do ") { "done" } else { "" };
            format!(
                "{head}{}{tail}",
                filled(part, size, head.len() + tail.len())
            )
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn each_call_and_cd_of_a_loop_or_function_body_is_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    for (what, part, tail) in [
        (
            "for … cd …; done…",
            "for i in 1 2; do rm -rf b > o; cd x; done; ",
            "",
        ),
        ("f() { … }…; cd /", "f() { rm -rf b > o; }; ", "cd /"),
        (
            "f() { … cd …; }; f…",
            "f() { rm -rf b > o; cd x; }; f; ",
            "",
        ),
        // zsh's `repeat` runs its body again, as a loop does.
        (
            "repeat 2 { … cd …; }…",
            "repeat 2 { rm -rf b > o; cd x; }; ",
            "",
        ),
        (
            "repeat 2 do … cd …; done…",
            "repeat 2 do rm -rf b > o; cd x; done; ",
            "",
        ),
        // A short `repeat` repeats the chain its command starts: each one
        // in the chain is a body to the end of it.
        (
            "repeat 2 a && … cd …",
            "repeat 2 rm -rf b > o && cd x && ",
            "ls",
        ),
        // An alias's value is a body too, read from where it is used.
        ("alias x='…'…; cd /", "alias x='rm -rf b > o'; x; ", "cd /"),
        (
            "alias x='… cd …'; x…",
            "alias x='rm -rf b > o; cd x' y=ls; x; ",
            "",
        ),
        // What a here-string on a loop runs is read from where it starts.
        (
            "while …; do cd ..; done <<< \"$(…)\"…",
            "while read l; do cd ..; done <<< \"$(rm -rf b)\"; ",
            "",
        ),
        // With `autocd` on, a command of one word is a `cd`.
        ("setopt autocd; a; b…", "setopt autocd; a; rm -rf b; ", ""),
        (
            "alias x='…' y=x; y ……",
            "alias x='rm -rf b' y=x; y c > o; ",
            "",
        ),
        // A body may run after the line turns it on.
        (
            "f() { a; … }; setopt autocd; f…",
            "f() { a; rm -rf b; }; setopt autocd; f; ",
            "",
        ),
    ] {
        assert_linear(what, shell, &paths, |size| {
            format!("{}{tail}", filled(part, size, tail.len()))
        });
    }
    for (what, open, close) in [
        ("while x; do … (100 deep)", "while x; do ", "done; "),
        ("f() { f() { … (100 deep)", "f() { ", "}; "),
    ] {
        let (open, close) = (open.repeat(100), close.repeat(100));
        assert_linear(what, shell, &paths, |size| {
            let slack = open.len() + close.len() + 6;
            format!(
                "{open}{}cd /; {close}",
                filled("rm -rf b > o < i; ", size, slack)
            )
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn repeat_bodies_nested_to_the_length_of_the_line_are_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    // The grammar reads a `repeat`'s body as the commands after it, so its
    // bodies nest as deep as the line is long.
    for (what, open, close) in [
        (
            "repeat 2 { … (nested to the length)",
            "repeat 2 { rm -rf b > o; cd x; ",
            "}; ",
        ),
        (
            "repeat 2 do … (nested to the length)",
            "repeat 2 do rm -rf b > o; cd x; ",
            "done; ",
        ),
        // Inside a loop the grammar reads, whose `done` it pairs with the
        // innermost `do`.
        (
            "for … do repeat 2 { … (nested to the length)",
            "for i in 1; do repeat 2 { rm -rf b > o; cd x; ",
            "}; done; ",
        ),
        (
            "for … do repeat 2 do … (nested to the length)",
            "for i in 1; do repeat 2 do rm -rf b > o; cd x; ",
            "done; done; ",
        ),
    ] {
        assert_linear(what, shell, &paths, |size| {
            let deep = size / (open.len() + close.len());
            format!("{}{}", open.repeat(deep), close.repeat(deep))
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn machine_settings_given_many_patterns_names_or_options_are_read_in_linear_time() {
    let _serial = serial();
    // System settings lines at the length limit are read in time that grows
    // with their length.
    //
    // Each row is the shell, the part repeated, the head and the tail. The
    // checks are:
    // - each unit pattern is tested against the units that protect the machine
    //   and the ones it needs;
    // - each name copied into a folder is tested against the files SELinux
    //   reads, with the folder placed once;
    // - each service folder named as `.` is placed where it lands;
    // - each option of a settings program is read once.
    let rows = [
        (
            Shell::Posix,
            ("'*a*b*c*d*e*f*g*h*i*j*k*l*m*n*o*p' ", "systemctl stop ", ""),
        ),
        (Shell::Posix, ("'[a-z]?*[0-9]' ", "systemctl edit ", "")),
        (Shell::Posix, ("? ", "systemctl stop ", "")),
        (Shell::Posix, ("d*@x* ", "sv down ", "")),
        (Shell::Posix, ("conf* ", "cp ", " /etc/selinux/")),
        (Shell::Posix, ("s* ", "cp -r ", " /etc/")),
        (Shell::Posix, ("$x ", "auditctl -k ", "")),
        (Shell::Posix, ("-v ", "efibootmgr ", "")),
        (Shell::Posix, ("-nv ", "iptables ", "")),
        (Shell::Posix, ("a=b ", "sysctl ", "")),
        (Shell::Posix, ("x ", "semanage fcontext ", "")),
        (Shell::Posix, ("--info ALL ", "grubby ", "")),
        (Shell::PowerShell, ("x ", "service ", " stop")),
        (Shell::Posix, ("$x ", "service ", " sshd onedisable")),
        (Shell::Posix, ("-j x ", "service ", " sshd stop")),
        (Shell::Posix, (". ", "cd /etc/service/sshd && sv down ", "")),
        (
            Shell::Posix,
            (". ", "cd /run/service/sshd && s6-svc -d ", ""),
        ),
        (Shell::Posix, ("'d*@x*' ", "rcctl stop ", "")),
        (Shell::Posix, ("x_enable=YES ", "sysrc ", "")),
        (Shell::Posix, ("-wd ", "s6-svc ", " /run/service/x")),
        (Shell::Posix, ("d*@x* ", "s6-rc -d change ", "")),
        (Shell::Posix, ("--force ", "dinitctl ", " stop x")),
        (Shell::Posix, ("-v ", "insserv ", " x")),
        (Shell::Posix, ("start 20 2 . ", "update-rc.d x ", "")),
        (Shell::Posix, ("'d*@x*' ", "brew services stop ", "")),
        (Shell::Posix, ("-a ", "nsenter ", " true")),
    ];
    for (shell, (part, head, tail)) in rows {
        assert_linear(
            &format!("{head}{part}…{tail} in {shell:?}"),
            shell,
            &paths_for(shell),
            |size| {
                format!(
                    "{head}{}{tail}",
                    filled(part, size, head.len() + tail.len())
                )
            },
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn writers_given_many_files_commands_or_libraries_are_read_in_linear_time() {
    let _serial = serial();
    // Each file, ex command, option and library is read once.
    //
    // The rows are ex commands joined by bars, a `:g` that runs many, a long
    // pattern, and many `-c` options. They also include awk's `@include`s and
    // operands, and certutil's operands.
    let (shell, paths) = (Shell::Posix, posix());
    for (head, part, tail) in [
        ("ex -sc '", "s/a/b/|", "wq' a"),
        ("ex -sc 'g/x/", "d|", "' a"),
        ("ex -sc '%s/", "\\/a", "/b/|wq' a"),
        ("vim -es ", "-c wq ", "a"),
        ("vim -es ", "a b ", ""),
        ("awk '", "@include \"inplace\" ", "1' a"),
        ("awk -i inplace 1 ", "a x=1 ", ""),
        ("sort a | sponge ", "a ", ""),
        ("certutil -decode a ", "b ", ""),
    ] {
        assert_linear(&format!("{head}{part}…"), shell, &paths, |size| {
            format!(
                "{head}{}{tail}",
                filled(part, size, head.len() + tail.len())
            )
        });
    }
}
