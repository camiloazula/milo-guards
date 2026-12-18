//! Tests of how zsh reads a word with `extendedglob`, and of what turns it on.

use super::*;

fn args(words: &[&str]) -> Vec<Arg> {
    words
        .iter()
        .map(|word| {
            if word.starts_with('$') {
                Arg::Unknown((*word).to_string())
            } else {
                Arg::Known((*word).to_string())
            }
        })
        .collect()
}

/// Returns a word as typed.
///
/// A `\` makes the next character itself, and so does anything inside
/// `'…'`.
fn word(text: &str) -> Vec<QuotedChar> {
    let mut out = Vec::new();
    let (mut quoted, mut escaped) = (false, false);
    for c in text.chars() {
        if escaped {
            out.push(QuotedChar::quoted(c));
            escaped = false;
        } else if c == '\\' && !quoted {
            escaped = true;
        } else if c == '\'' {
            quoted = !quoted;
        } else {
            out.push(QuotedChar {
                character: c,
                bare: !quoted,
            });
        }
    }
    out
}

fn read(text: &str) -> Option<ExtglobMeaning> {
    meaning(&word(text))
}

fn pattern(text: &str) -> ExtglobMeaning {
    ExtglobMeaning::Pattern(text.to_string())
}

#[test]
fn options_name_the_flag_in_any_case_and_with_underscores() {
    for (key, words, want) in [
        ("setopt", &["extendedglob"][..], Some(true)),
        ("setopt", &["EXTENDED_GLOB"], Some(true)),
        ("setopt", &["extended_glob"], Some(true)),
        ("setopt", &["noextendedglob"], Some(false)),
        ("setopt", &["NO_EXTENDED_GLOB"], Some(false)),
        ("setopt", &["globdots", "extendedglob"], Some(true)),
        ("setopt", &["extendedglob", "noextendedglob"], Some(true)),
        ("setopt", &["$option"], Some(true)),
        ("setopt", &["-m", "*glob"], Some(true)),
        ("setopt", &["globdots"], None),
        ("setopt", &["-L"], None),
        ("setopt", &[], None),
        ("unsetopt", &["extendedglob"], Some(false)),
        ("unsetopt", &["noextendedglob"], Some(true)),
        ("unsetopt", &["$option"], Some(true)),
        ("set", &["-o", "extendedglob"], Some(true)),
        ("set", &["-eo", "EXTENDED_GLOB"], Some(true)),
        ("set", &["+o", "extendedglob"], Some(false)),
        ("set", &["-o", "noextendedglob"], Some(false)),
        ("set", &["+o", "noextendedglob"], Some(true)),
        ("set", &["-o", "$option"], Some(true)),
        ("set", &["-o", "pipefail"], None),
        ("set", &["-o"], None),
        ("set", &["--", "-o", "extendedglob"], None),
        ("set", &["-e"], None),
        ("emulate", &["zsh", "-o", "extendedglob"], Some(true)),
        ("emulate", &["-L", "zsh", "-o", "EXTENDED_GLOB"], Some(true)),
        (
            "emulate",
            &["-LR", "zsh", "+o", "extendedglob"],
            Some(false),
        ),
        ("emulate", &["zsh", "-o", "$option"], Some(true)),
        ("emulate", &["zsh"], None),
        ("emulate", &["zsh", "-c", "set -o extendedglob"], None),
        ("emulate", &["zsh", "-Lc", "x", "-o", "extendedglob"], None),
        ("source", &["./env.sh"], Some(true)),
        (".", &["./env.sh"], Some(true)),
        ("echo", &["extendedglob"], None),
    ] {
        assert_eq!(
            change(EXTENDED_GLOB, key, &args(words)),
            want,
            "{key} {words:?}"
        );
    }
}

#[test]
fn an_assignment_to_the_options_table_names_the_flag() {
    for (name, words, want) in [
        ("options[extendedglob]", &["on"][..], true),
        ("options[EXTENDED_GLOB]", &["on"], true),
        ("options[extendedglob]", &["$value"], true),
        ("options[extendedglob]", &[], true),
        ("options[$name]", &["on"], true),
        ("options[noextendedglob]", &["off"], true),
        ("options", &["extendedglob", "on"], true),
        ("options", &["$x"], true),
        ("options[extendedglob]", &["off"], false),
        ("options[noextendedglob]", &["on"], false),
        ("options[globdots]", &["on"], false),
        ("options", &["globdots", "on"], false),
        ("option[extendedglob]", &["on"], false),
        ("extendedglob", &["on"], false),
    ] {
        assert_eq!(
            assigns(EXTENDED_GLOB, name, &args(words)),
            want,
            "{name} {words:?}"
        );
    }
}

#[test]
fn a_shell_starts_with_the_option_when_its_flags_say_so() {
    for (words, want) in [
        (&["-o", "extendedglob", "-c", "x"][..], true),
        (&["-o", "EXTENDED_GLOB", "-c", "x"], true),
        (&["--extendedglob", "-c", "x"], true),
        (&["--extended-glob", "-c", "x"], true),
        (&["-o", "$option", "-c", "x"], true),
        (&["-O", "extglob", "-o", "extendedglob", "-c", "x"], true),
        (&["-c", "x"], false),
        (&["-o", "globdots", "-c", "x"], false),
        (&["+o", "extendedglob", "-c", "x"], false),
        (&["-o", "noextendedglob", "-c", "x"], false),
        (&["-O", "extendedglob", "-c", "x"], false),
        (&["-c", "x", "-o", "extendedglob"], false),
        (&["--", "-o", "extendedglob"], false),
        (&[], false),
    ] {
        assert_eq!(starts_with(EXTENDED_GLOB, &args(words)), want, "{words:?}");
    }
}

#[test]
fn autocd_is_read_by_its_name_and_its_letter() {
    for (key, words, want) in [
        ("setopt", &["autocd"][..], Some(true)),
        ("setopt", &["AUTO_CD"], Some(true)),
        ("setopt", &["noautocd"], Some(false)),
        ("setopt", &["-J"], Some(true)),
        ("setopt", &["+J"], Some(false)),
        ("unsetopt", &["-J"], Some(false)),
        ("unsetopt", &["+J"], Some(true)),
        ("unsetopt", &["NO_AUTO_CD"], Some(true)),
        ("set", &["-J"], Some(true)),
        ("set", &["-eJ"], Some(true)),
        ("set", &["+J"], Some(false)),
        ("set", &["-o", "auto_cd"], Some(true)),
        ("set", &["-e"], None),
        ("setopt", &["extendedglob"], None),
        ("shopt", &["-s", "autocd"], Some(true)),
        ("shopt", &["-s", "cdspell", "autocd"], Some(true)),
        ("shopt", &["-s", "$o"], Some(true)),
        ("shopt", &["$f", "autocd"], Some(true)),
        ("shopt", &["-u", "autocd"], None),
        ("shopt", &["-u", "$o"], None),
        ("shopt", &["-s", "cdspell"], None),
        ("shopt", &["autocd"], None),
        ("shopt", &["-p"], None),
    ] {
        assert_eq!(change(AUTO_CD, key, &args(words)), want, "{key} {words:?}");
    }
    assert_eq!(change(EXTENDED_GLOB, "set", &args(&["-J"])), None);
    assert_eq!(change(EXTENDED_GLOB, "shopt", &args(&["-s", "$o"])), None);
    for (words, want) in [
        (&["-J", "-c", "x"][..], true),
        (&["-o", "autocd", "-c", "x"], true),
        (&["--auto-cd", "-c", "x"], true),
        (&["+J", "-c", "x"], false),
        (&["-O", "autocd", "-c", "x"], true),
        (&["+O", "autocd", "-c", "x"], false),
        (&["-O", "cdspell", "-c", "x"], false),
        (&["-c", "x"], false),
    ] {
        assert_eq!(starts_with(AUTO_CD, &args(words)), want, "{words:?}");
    }
    assert!(assigns(AUTO_CD, "options[autocd]", &args(&["on"])));
    assert!(!assigns(AUTO_CD, "options[autocd]", &args(&["off"])));
}

#[test]
fn a_word_reads_as_a_pattern_that_takes_what_zsh_matches() {
    for (text, want) in [
        (".gi#t", pattern(".g*t")),
        (".gi##t", pattern(".g*t")),
        (".g^x", pattern(".g*")),
        ("*.o~*.c", pattern("*.o")),
        (".git~x", pattern(".git")),
        ("~/.gi#t", pattern("~/.g*t")),
        ("~/x~y", pattern("~/x")),
        ("/~x", pattern("/")),
        ("a~b/c", pattern("a")),
        ("src/^x/.gi#t", pattern("src/*/.g*t")),
        ("^x", pattern("*")),
        ("^x/y", pattern("*/y")),
        ("a#b", pattern("*b")),
        ("#x", pattern("*x")),
        ("x*#", pattern("x*")),
        ("[.x]#git", pattern("*git")),
        (".[a-z]#", pattern(".*")),
        ("--grep=^fix", pattern("--grep=*")),
        ("x^y^z", pattern("x*")),
        // A leading `x#` before no dot, `x##`, and a wildcard or a
        // bracket repeated, none of which starts a name with a dot.
        ("x#git", pattern("*git")),
        ("x##.git", pattern("*.git")),
        ("[x]#.git", pattern("*.git")),
        ("?#.git", pattern("*.git")),
        ("ax#.git", pattern("a*.git")),
        ("x#[.]git", pattern("*[.]git")),
    ] {
        assert_eq!(read(text), Some(want), "{text}");
    }
}

#[test]
fn a_word_whose_leading_part_may_be_left_out_before_a_dot_reads_two_ways() {
    for (text, hidden, rest) in [
        ("x#.git", ".git", "*.git"),
        ("g#.git", ".git", "*.git"),
        ("x#.gi#t", ".g*t", "*.g*t"),
        ("src/g#.git", "src/.git", "src/*.git"),
        ("~/x#.ssh/id_rsa", "~/.ssh/id_rsa", "~/*.ssh/id_rsa"),
        ("x#y#.git", ".git", "*.git"),
        ("\\x#.git", ".git", "*.git"),
        ("x#'.'git", ".git", "*.git"),
        ("x#.git~y", ".git", "*.git"),
    ] {
        assert_eq!(
            read(text),
            Some(ExtglobMeaning::Either(hidden.to_string(), rest.to_string())),
            "{text}"
        );
    }
}

#[test]
fn a_word_whose_reading_no_plain_pattern_takes_is_unknown() {
    for text in [
        ".#git",
        ".##git",
        "x/.#git",
        "(a|b)#",
        "(#i).git",
        "x#.git/y#.ssh",
        "x#.#git",
        "x#.(a|b)",
    ] {
        assert_eq!(read(text), Some(ExtglobMeaning::Unknown), "{text}");
    }
}

#[test]
fn a_word_without_an_active_operator_reads_as_written() {
    for text in [
        "plain",
        "*.o",
        "~",
        "~/x",
        "'.gi#t'",
        ".gi\\#t",
        "'*.o~*.c'",
        "x\\^y",
        "[#^~]",
        "[^x]git",
        "[]~]",
        "[[:alpha:]~]",
        "",
    ] {
        assert_eq!(read(text), None, "{text}");
    }
}
