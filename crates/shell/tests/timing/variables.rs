//! Timing of lines that set, copy and read variables, devices, drives and appends.

use crate::common::lines::{after, names_set_many_times};
use crate::common::{assert_linear_by, filled, posix, windows};
use crate::long_lines::took_with_effect;
use crate::noise::paths_for;
use crate::{assert_linear, common, serial};
use milo_guards_shell::Shell;
use std::fmt::Write as _;

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the guard keeps no clock; only this test times it, to catch a stall"
)]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn commands_of_a_name_the_line_sets_many_times_are_read_in_linear_time() {
    let _serial = serial();
    // Every command may run any target the line sets its name to, so the
    // readings are bounded.
    //
    // Targets of the name's own key must still cost one lookup for each
    // command, not a walk of every target. Each line is written at the length
    // limit and a quarter as long. The long one takes about four times as long
    // as the short one, `judge` and `effect` together.
    let paths = paths_for(Shell::PowerShell);
    for (head, unit, _) in &names_set_many_times() {
        assert_linear_by(
            &format!("{}… {unit}…", &head[..20]),
            |line| took_with_effect(line, Shell::PowerShell, &paths),
            |size| after(head, unit, size),
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
#[allow(clippy::too_many_lines, reason = "a table of rows, one each")]
fn blocks_held_in_variables_properties_and_members_are_read_in_linear_time() {
    let _serial = serial();
    // PowerShell variables and values, each read within a bound.
    //
    // The checks are:
    // - the variables of a line are read once for the whole of it;
    // - the ones that may reach the session are followed from one to the next
    //   once each;
    // - a chain of members or calls is walked down only as deep as a tree is;
    // - a value is read for blocks only as deep as a limit;
    // - the letters of numbers are made lower case in one pass;
    // - subexpressions in strings are read only as deep as a limit;
    // - a cmdlet is given at most 16 default parameter values;
    // - the cmdlets of a line are given at most 1024 arguments by default
    //   values.
    //
    // Each row is the part repeated, the head and the tail. A table of 16
    // entries, each `entry`.
    let defaults = |entry: &str| {
        format!(
            "$PSDefaultParameterValues = @{{ {} }}; ",
            vec![entry; 16].join("; ")
        )
    };
    let sixteen = format!(
        "$PSDefaultParameterValues = @{{ {} }}; ",
        (0..16)
            .map(|at| format!("'*:P{at}' = '~'"))
            .collect::<Vec<_>>()
            .join("; ")
    );
    let any_p = defaults("'Remove-*:P*' = '~'");
    let path = defaults("'Remove-*:Path' = '~'");
    // The most entries a splat binds.
    let bound = splatted(16);
    let rows = [
        ("Invoke-Command $sb; ", "$sb = { Get-ChildItem }; ", ""),
        // A splat of a table the line writes out binds what it holds.
        (
            "Set-Content @p; ",
            "$p = @{ Path = 'x'; Value = 'y' }; ",
            "",
        ),
        ("$q = @{ Path = 'x' }; Set-Content @q; ", "", ""),
        ("Set-Content @p; ", bound.as_str(), ""),
        ("$v = 1; ", "", "Invoke-Command $v"),
        ("$v = { 1 }; Invoke-Command $v; ", "", ""),
        (".a()", "$x", ""),
        (".a()", "$ExecutionContext", ""),
        (".a", "$ExecutionContext", " = $b"),
        ("[0]", "$ExecutionContext.InvokeCommand", ".Value = $b"),
        (".Add(1, $b)", "$PSDefaultParameterValues", ""),
        ("Remove-Item -Recurse; ", sixteen.as_str(), ""),
        (
            "$PSDefaultParameterValues['*:Path'] = '~'; ",
            "",
            "Remove-Item",
        ),
        ("ri;", any_p.as_str(), ""),
        ("ri;", path.as_str(), ""),
        ("gci|ri;", any_p.as_str(), ""),
        ("iex 'ri';", any_p.as_str(), ""),
        ("Update-TypeData -Force -TypeName X ", "", "x.ps1xml"),
        ("$env:BASH_ENV = 'x.sh'; bash; ", "", ""),
        ("@{e=", "Get-ChildItem | Sort-Object ", ""),
        ("@{e=@{e=1}}, ", "Get-ChildItem | Sort-Object ", "x"),
        (" -replace 'a', $b", "'a'", ""),
        (" -replace 'a', 'b'", "'a'", ""),
        ("1MB ", "echo ", ""),
        ("1MB+", "", "1"),
        ("\"$(1MB)\" ", "echo ", ""),
        ("\"$(", "echo ", ""),
        (".SessionStateProxy", "$x", ".$h = $b"),
        (".$h", "$x.InvokeCommand", " = $b"),
        (
            "[0]",
            "$x",
            ".psobject.Properties['CommandNotFoundAction'].Value = $b",
        ),
        (
            "$a = $e; $e = $a; ",
            "$e = $ExecutionContext; ",
            "$a.$m.$h = $b",
        ),
        ("Name, ", "Get-ChildItem | Select-Object ", "x"),
        ("Name, ", "Compare-Object $a $c -Property ", "x"),
        (" -split $b", "'a'", ""),
        ("Invoke-Command; ", "", ""),
        (
            "$h.Add(1, 2); ",
            "$h = @{}; ",
            "Get-ChildItem | Select-Object $h",
        ),
        ("$o | Add-Member ScriptMethod X $b; ", "", ""),
        (
            "-Value $b ",
            "Add-Member -MemberType ScriptMethod -Name X ",
            "",
        ),
    ];
    let paths = paths_for(Shell::PowerShell);
    for (part, head, tail) in rows {
        assert_linear(
            &format!("{head}{part}…{tail}"),
            Shell::PowerShell,
            &paths,
            |size| {
                format!(
                    "{head}{}{tail}",
                    filled(part, size, head.len() + tail.len())
                )
            },
        );
    }
}

/// Returns a PowerShell table of `count` entries, each its own key, held in
/// `$p`.
///
/// The line is `$p = @{ K0 = 'v'; K1 = 'v'; … }; `.
pub(crate) fn splatted(count: usize) -> String {
    format!(
        "$p = @{{ {} }}; ",
        (0..count)
            .map(|at| format!("K{at} = 'v'"))
            .collect::<Vec<_>>()
            .join("; ")
    )
}

/// Returns `count` distinct names, each with a space after it: `a0 a1 a2 …`.
pub(crate) fn distinct_names(count: usize) -> String {
    (0..count)
        .map(|at| format!("a{at}"))
        .collect::<Vec<_>>()
        .join(" ")
        + " "
}

/// Returns PowerShell writes of distinct patterns, in at most `size` bytes.
///
/// `pattern` gives the pattern of each count.
///
/// Each is followed by a run of a script: `sc *a0 x;.\b;sc *a1 x;.\b;…`.
pub(crate) fn distinct_patterns(size: usize, pattern: impl Fn(usize) -> String) -> String {
    let mut line = String::new();
    for at in 0.. {
        let next = format!("sc {} x;.\\b;", pattern(at));
        if line.len() + next.len() > size {
            break;
        }
        line.push_str(&next);
    }
    line
}

/// Returns a chain of PowerShell assignments, each to a variable of its own.
///
/// The line is `$a0 = $a1 = … gc .env`, of at most `size` bytes.
pub(crate) fn distinct_assignments(size: usize) -> String {
    let tail = "gc .env";
    let mut line = String::new();
    for at in 0.. {
        let next = format!("$a{at} = ");
        if line.len() + next.len() + tail.len() > size {
            break;
        }
        line += &next;
    }
    line + tail
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn drives_devices_and_session_places_are_read_in_linear_time() {
    let _serial = serial();
    // Drives, session words, program variables and `/dev/fd` paths, each read
    // once.
    //
    // Each drive the line makes is looked up by name. A word on a session drive
    // is read once. A variable a program reads as its arguments is noted once
    // for a value only known when it runs. A path past `/dev/fd` is walked
    // once.
    let windows = windows();
    let distinct = |each: fn(usize) -> String| {
        move |size: usize| {
            let mut line = String::new();
            for at in 0.. {
                let next = each(at);
                if line.len() + next.len() > size {
                    break;
                }
                line.push_str(&next);
            }
            line
        }
    };
    assert_linear(
        "New-PSDrive d<n> …; Remove-Item d<n>:\\x",
        Shell::PowerShell,
        &windows,
        distinct(|at| format!("New-PSDrive d{at} Registry HKCU:\\; Remove-Item d{at}:\\x; ")),
    );
    assert_linear(
        "Set-Item Env:x<n> 1; Remove-Item $env:TEMP\\x",
        Shell::PowerShell,
        &windows,
        distinct(|at| format!("Set-Item Env:x{at} 1; Remove-Item -Recurse \"$env:TEMP\\x\"; ")),
    );
    for (what, head, part) in [
        ("Set-Item Env:$n x …", "", "Set-Item Env:$n x; "),
        ("Set-Item Env:* x …", "", "Set-Item Env:* x; "),
        ("cd Env:; Set-Item $n x …", "cd Env:; ", "Set-Item $n x; "),
        ("Rename-Item Env:* a …", "", "Rename-Item Env:* a; "),
        (
            "Rename-Item Env:* npm_config_call …",
            "",
            "Rename-Item Env:* npm_config_call; ",
        ),
        (
            "Set-Item Env`:TEMP x …",
            "",
            "Set-Item Env`:TEMP x; Remove-Item \"$env:TEMP\\x\"; ",
        ),
    ] {
        assert_linear(what, Shell::PowerShell, &windows, |size| {
            format!("{head}{}", filled(part, size, head.len()))
        });
    }
    assert_linear(
        "Remove-Item Temp:\\x …",
        Shell::PowerShell,
        &windows,
        |size| filled("Remove-Item Temp:\\x\\NUL; ", size, 0),
    );
    for (what, part, last) in [
        ("cp x src/a*/a*/…/x", "a*/", "x"),
        ("cp x src/a*/a*/…/.envrc", "a*/", ".envrc"),
        ("cp x src/**/**/…/x", "**/", "x"),
        ("cp x src/**/**/…/.envrc", "**/", ".envrc"),
    ] {
        assert_linear(what, Shell::Posix, &posix(), |size| {
            common::lines::long_pattern_copy(size, part, last)
        });
    }
    assert_linear(
        "echo x > /dev/fd/../fd/…",
        Shell::Posix,
        &posix(),
        |size| {
            format!(
                "echo x > /dev/fd/{}1",
                filled("../fd/", size, "echo x > /dev/fd/1".len())
            )
        },
    );
    assert_linear(
        "echo x > /dev/fd/../cwd/../stdout; …",
        Shell::Posix,
        &posix(),
        |size| filled("echo x > /dev/fd/../cwd/../stdout; ", size, 0),
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn appends_to_a_variable_a_program_reads_are_read_in_linear_time() {
    let _serial = serial();
    // `NAME+=x` joins x to each of the values the line gave the variable, up to
    // eight.
    //
    // Each value it makes is one the next append joins to. So a line of appends
    // makes values as long as the line has appends, eight to each. Unbounded,
    // the work grows with the square of the line. Each program that reads them
    // all, here sixteen, reads the square of the line again. So a value is not
    // joined past the bytes a line may hold in one. It is then only known when
    // it runs.
    let (shell, paths) = (Shell::Posix, posix());
    for part in [
        "TF_CLI_ARGS+=b; ",
        "export TF_CLI_ARGS_apply+=bc; ",
        "TF_CLI_ARGS+=bbbbbbbbbbbbbbbb; ",
        "export TF_CLI_ARGS+=bbbbbbbbbbbbbbbb; ",
    ] {
        assert_linear(
            &format!("{part}… terraform apply"),
            shell,
            &paths,
            |size| format!("{}terraform apply", filled(part, size, 64)),
        );
        let applies = "terraform apply; ".repeat(16);
        assert_linear(
            &format!("{part}… terraform apply; x16"),
            shell,
            &paths,
            |size| format!("{}{applies}", filled(part, size, applies.len() + 64)),
        );
    }
    // An append looks back to the newest value the line surely gave its
    // variable.
    //
    // It looks through the values of other variables between, however many. A
    // line of appends that may not run has no such value to stop at. The
    // looking is paid for by the values the line noted, not once more for each
    // append.
    let names = [
        "PAGER",
        "EDITOR",
        "VISUAL",
        "GIT_PAGER",
        "GIT_EDITOR",
        "MANPAGER",
        "SUDO_EDITOR",
    ];
    let others: String = (0..70)
        .map(|at| [names[at % names.len()], "=a", &at.to_string(), "; "].concat())
        .collect();
    for part in [
        "if c; then GIT_SSH_COMMAND+=b; fi; ",
        "GIT_SSH_COMMAND=ssh; GIT_SSH_COMMAND+=' -o x'; ",
        "if c; then export TF_CLI_ARGS+=b; fi; ",
    ] {
        assert_linear(
            &format!("{others}{part}… git fetch"),
            shell,
            &paths,
            |size| format!("{others}{}git fetch", filled(part, size, others.len() + 64)),
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_copy_from_a_bucket_with_many_unknown_options_is_read_in_linear_time() {
    let _serial = serial();
    // Copies from a bucket given an option the guard does not know the arity
    // of.
    //
    // That option may have taken the word after it. So any word that is not a
    // bucket's may be where the copy lands, and each is read as the
    // destination.
    //
    // The names of the files must not be made distinct again for each
    // destination. A set of every source, built once for each of thousands of
    // destinations, takes 0.7 s at 64 KB, 10 times as long as at 16 KB.
    // Different words, each read with each name, take seconds: 9.5 s at 14 KB.
    // They are counted by `MAX_ITEM_PAIRS` in `detect/files/items.rs`.
    let (shell, paths) = (Shell::Posix, posix());
    for (head, option) in [
        ("aws s3 cp ", "--zz x "),
        ("aws s3 sync ", "--zz x "),
        ("gsutil cp ", "--zz x "),
        ("gcloud storage cp ", "--zz x "),
        ("azcopy cp ", "--zz x "),
        ("rclone copy ", "--zz x "),
    ] {
        assert_linear(&format!("{head}{option}… x y"), shell, &paths, |size| {
            format!("{head}{}x y", filled(option, size, 64))
        });
    }
    for head in ["aws s3 cp ", "gsutil cp ", "gcloud storage cp "] {
        assert_linear(
            &format!("{head}--zz a0 --zz a1 … x y"),
            shell,
            &paths,
            |size| {
                let mut line = String::from(head);
                let mut at = 0;
                while line.len() + 64 < size {
                    let _ = write!(line, "--zz a{at} ");
                    at += 1;
                }
                line + "x y"
            },
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn assignments_of_a_counter_and_commands_after_variables_a_program_reads_are_read_in_linear_time() {
    let _serial = serial();
    // Two reads that must not search the line, or every value, again for each
    // command.
    //
    // `$RANDOM` is a number where the line names it only to read it. Found by
    // searching the line for the name once for each assignment that reads it,
    // the work grows with the square of the line. That takes 11 times as long
    // at 64 KB as at 16 KB.
    //
    // A command is asked which library the line made it load. That must not go
    // through every value the line noted of the variables a program reads. If
    // it does, a line that sets one of them before each command reads the
    // square of the line too. Here those are `PAGER`, and a `GIT_SSH_COMMAND`
    // that may not run.
    let (shell, paths) = (Shell::Posix, posix());
    for (part, last) in [
        ("D=/x/$RANDOM; ", "echo hi"),
        ("D=/x/$RANDOM; ", "rm -rf $D"),
        ("ZIPOPT=-q$RANDOM; ", "zip x"),
        ("D=${RANDOM}; ", "echo hi"),
    ] {
        assert_linear(&format!("{part}… {last}"), shell, &paths, |size| {
            format!("{}{last}", filled(part, size, 64))
        });
    }
    assert_linear(
        "if c; then GIT_SSH_COMMAND+=b; fi; ls; …",
        shell,
        &paths,
        |size| {
            let part = "if c; then GIT_SSH_COMMAND+=b; fi; ls; ";
            format!("{}ls", filled(part, size, 64))
        },
    );
    // Each git asks for the commands the line's variables name, and for
    // the config the line gives it through its environment. It follows the
    // values of those variables only, to a bound, not every value the line
    // noted.
    for part in [
        "if c; then GIT_SSH_COMMAND+=b; fi; git fetch; ",
        "if c; then PAGER=less; fi; git log; ",
        "if c; then RSYNC_RSH=ssh; fi; git log; ",
    ] {
        assert_linear(&format!("{part}…"), shell, &paths, |size| {
            format!("{}git fetch", filled(part, size, 64))
        });
    }
    // Each value differs, so each is noted, and each command that follows
    // asks for the library the line made it load.
    assert_linear("PAGER=a0; ls; PAGER=a1; ls; …", shell, &paths, |size| {
        let mut line = String::new();
        let mut at = 0;
        while line.len() + 64 < size {
            let _ = write!(line, "PAGER=a{at}; ls; ");
            at += 1;
        }
        line + "ls"
    });
    // The config git reads from its environment is read for each git command
    // from the values the line gave it.
    //
    // Each is read once for it. A variable of many values is read to the first
    // 64.
    for (name, part) in [
        (
            "GIT_CONFIG_PARAMETERS",
            "if c; then GIT_CONFIG_PARAMETERS=\"'user.name=a'\"; fi; git log; ",
        ),
        (
            "GIT_CONFIG_VALUE_0",
            "if c; then GIT_CONFIG_VALUE_0=a; fi; if c; then GIT_CONFIG_VALUE_0=b; fi; git log; ",
        ),
    ] {
        assert_linear(&format!("{name}: {part}…"), shell, &paths, |size| {
            let head =
                "export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=user.name GIT_CONFIG_VALUE_0=s; ";
            format!("{head}{}git log", filled(part, size, head.len() + 64))
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_format_printed_into_a_variable_once_for_each_word_is_read_in_linear_time() {
    let _serial = serial();
    // `printf -v NAME FORMAT WORDS…` prints the format again for each word it
    // has no place for.
    //
    // So a format of half the line, and as many words as fit in the other half,
    // print the square of the line. What a variable a program reads is given by
    // it is not built past the length limit. The value is then only known when
    // it runs.
    let (shell, paths) = (Shell::Posix, posix());
    for name in ["TF_CLI_ARGS", "ZIPOPT"] {
        let head = format!("printf -v {name} '");
        assert_linear(
            &format!("printf -v {name} '<format>%s' a a …"),
            shell,
            &paths,
            |size| {
                let format = "A".repeat(size / 2 - 64);
                let words = filled("a ", size / 2, 64);
                format!("{head}{format}%s' {words}; terraform apply")
            },
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_value_used_many_times_is_read_in_linear_time() {
    let _serial = serial();
    // The readings of a command with its variables' values are counted in
    // words, and also in bytes copied.
    //
    // A word is as long as its value. A value of half the line, used by the
    // other half as often as it fits, would be copied in full for each use. The
    // work would then grow with the square of the line. So the bytes the
    // readings copy are counted too. Past them the line is `unknown`.
    let (shell, paths) = (Shell::Posix, posix());
    assert_linear("M=<half the line>; echo $M $M …", shell, &paths, |size| {
        let value = "a".repeat(size / 2 - 64);
        format!("M={value}; echo{}", filled(" $M", size / 2, 64))
    });
    assert_linear(
        "M=\"<half the line>\"; echo \"$M\" \"$M\" …",
        shell,
        &paths,
        |size| {
            let value = "a".repeat(size / 2 - 64);
            format!("M=\"{value}\"; echo{}", filled(" \"$M\"", size / 2, 64))
        },
    );
    assert_linear(
        "M=\"<half the line>\"; cd \"$M\"; cat \"$M\"; …",
        shell,
        &paths,
        |size| {
            let value = "a".repeat(size / 2 - 64);
            format!(
                "M=\"{value}\"; {}",
                filled("cd \"$M\"; cat \"$M\"; ", size / 2, 64)
            )
        },
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_folder_kept_after_a_cd_is_read_in_linear_time() {
    let _serial = serial();
    // A folder past what the guard follows keeps its whole text, held once for
    // the commands after the `cd`.
    //
    // A copy in every command would make a folder of half the line, with
    // commands in the other half, copy half the line for each. The memory would
    // grow with the square of the line, 286 MB at the limit. That is held in
    // `memory.rs`, and by the count of copies in `unit/tests.rs`. The time of
    // the copies is small beside the parse. So these rows hold the time of such
    // a line to what it is.
    type Enter = fn(&str) -> String;
    let (shell, paths) = (Shell::Posix, posix());
    let rows: [(&str, Enter, &str); 7] = [
        ("cd <half the line>; ls; …", |d| format!("cd {d}; "), "ls; "),
        (
            "cd <half the line> || true; ls; …",
            |d| format!("cd {d} || true; "),
            "ls; ",
        ),
        (
            "cd <half the line>; touch x; cat y; …",
            |d| format!("cd {d}; "),
            "touch x; cat y; ",
        ),
        (
            "cd <half the line>; ./run.sh; …",
            |d| format!("cd {d}; "),
            "./run.sh; ",
        ),
        (
            "f() { ls; }; cd <half the line>; f; …",
            |d| format!("f() {{ ls; }}; cd {d}; "),
            "f; ",
        ),
        (
            "M=<half the line>; cd \"$M\"; ls; …",
            |d| format!("M={d}; cd \"$M\"; "),
            "ls; ",
        ),
        (
            "cd \"$HOME<half the line>\"; ls; …",
            |d| format!("cd \"$HOME{d}\"; "),
            "ls; ",
        ),
    ];
    for (what, enter, unit) in rows {
        assert_linear(what, shell, &paths, |size| {
            let folder = format!("/{}", "a".repeat(size / 2 - 64));
            format!("{}{}", enter(&folder), filled(unit, size / 2, 64))
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn values_only_known_when_they_run_are_read_in_linear_time() {
    let _serial = serial();
    // Each value only known when it runs is read once.
    //
    // That is as an output of `dd`, an operand an option's value adds, or a
    // destination. It is also an option that destroys or changes a setting,
    // split into words or starting with a `-`.
    let (shell, paths) = (Shell::Posix, posix());
    for (head, part, tail) in [
        ("dd if=a ", "of=$x bs=$b ", ""),
        ("tar -cf x.tar ", "--exclude $e -C $d ", "--remove-files"),
        ("tar -cf x.tar ", "\"--$x\" ", "src"),
        ("zip -m x.zip ", "-b $t ", "src"),
        ("shred ", "-n $n ", "x"),
        ("mv ", "-S $x ", "a b"),
        ("cp ", "--target-directory=\"$t\" ", "a"),
        ("git push ", "$f ", "origin main"),
        ("git push ", "\"-$f\" \"${x:---force}\" ", "origin main"),
        ("find ~ -name x ", "\"$a\" ", ""),
        ("docker image prune ", "$f ", ""),
        ("terraform apply ", "$f ", ""),
        ("iptables ", "-s $ip ", ""),
    ] {
        assert_linear(&format!("{head}{part}…"), shell, &paths, |size| {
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
fn powershell_lines_scanned_for_a_refused_less_than_are_read_in_linear_time() {
    let _serial = serial();
    // Each node's own text is scanned once for a `<` PowerShell refuses
    // (`refused_input` in `powershell.rs`).
    //
    // The rows are a quote that runs on past a child, and a `<` inside a
    // substitution in a string. The last row is a `<` the grammar reads as a
    // redirect over and over.
    let (shell, paths) = (Shell::PowerShell, paths_for(Shell::PowerShell));
    for (head, part, tail) in [
        ("echo ", "a\"$a<\" ", ""),
        ("echo \"", "$(1)<", "\""),
        ("echo ", "< ", ""),
    ] {
        assert_linear(&format!("{head}{part}…"), shell, &paths, |size| {
            format!(
                "{head}{}{tail}",
                filled(part, size, head.len() + tail.len())
            )
        });
    }
}
