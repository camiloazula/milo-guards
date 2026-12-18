//! Timing of Ruby loaders, load paths and `rspec` patterns.

use crate::common::{assert_within, filled, posix, windows};
use crate::noise::paths_for;
use crate::{assert_linear, common, serial, took};
use milo_guards_shell::Shell;
use std::fmt::Write as _;
use std::time::Duration;

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn ruby_given_many_libraries_load_paths_and_folders_is_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    // Each `-r` is looked up in each `-I` folder, and each `-C` moves from the
    // one before.
    //
    // The lookups and the moves are counted. Past a count the line is read
    // once, so the time grows with the line and no faster.
    let half = |size: usize, first: &str, second: &str, tail: &str| {
        let each = (size - tail.len() - 8) / 2;
        format!(
            "ruby{}{}{tail}",
            filled(first, each, 0),
            filled(second, each, 0)
        )
    };
    for (what, first, second) in [
        ("libraries after load paths", " -Ia", " -rx"),
        ("load paths after libraries", " -rx", " -Ia"),
        ("folders after load paths", " -Ia", " -C a"),
        ("libraries after folders", " -C a", " -rx"),
        ("libraries and folders", " -rx -C a", " -Ia -X b"),
    ] {
        assert_linear(what, shell, &paths, |size| {
            half(size, first, second, " x.rb")
        });
    }
    assert_linear(
        "one list of load paths and libraries",
        shell,
        &paths,
        |size| {
            let each = (size - 16) / 2;
            format!(
                "ruby -I {}{} x.rb",
                filled("a:", each, 0),
                filled(" -rx", each, 0)
            )
        },
    );
    assert_linear("folders", shell, &paths, |size| {
        format!("ruby{} x.rb", filled(" -C a", size, 8))
    });
    assert_linear("folders with a project", shell, &paths, |size| {
        format!("ruby{} -rbundler/setup x.rb", filled(" -C ..", size, 24))
    });
    assert_linear("configuration files of gem", shell, &paths, |size| {
        format!("gem list{}", filled(" --config-file x", size, 8))
    });
    assert_linear("a variable set in many spellings", shell, &paths, |size| {
        format!(
            "{}ruby -rbundler/setup x.rb",
            filled("Bundle_Gemfile=a bundle_gemfile=b ", size, 32)
        )
    });
    assert_linear("a variable exported many times", shell, &paths, |size| {
        format!(
            "{}ruby -rbundler/setup x.rb",
            filled("export bundle_gemfile=a; ", size, 32)
        )
    });
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn ruby_given_many_commands_or_braces_is_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    // Each `ruby -e` is read as code: the line holds as many as it can.
    for (what, part) in [
        ("commands of ruby -e", "ruby -e 'p 1'; "),
        (
            "commands of ruby -e that read a file",
            "ruby -e \"File.read('a')\"; ",
        ),
        ("commands of ruby -e with arguments", "ruby -e 'p 1' x y; "),
    ] {
        assert_linear(what, shell, &paths, |size| filled(part, size, 0));
    }
    // A word that opens brace after brace and closes none is read for a brace
    // expansion once, as an argument and as the program.
    assert_linear("braces opened in an argument", shell, &paths, |size| {
        format!("ruby -e 'p 1' '{}'", filled("{{a..", size, 16))
    });
    assert_linear("braces opened in a program", shell, &paths, |size| {
        format!("'{}' x", filled("{{a..", size, 8))
    });
    assert_linear(
        "braces opened in a word of an argument",
        shell,
        &paths,
        |size| format!("ruby -e 'p 1' {}", filled("{{a..", size, 16)),
    );
    assert_linear(
        "braces opened in a word of a program",
        shell,
        &paths,
        |size| format!("{} x", filled("{{a..", size, 8)),
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn ruby_given_many_prefixed_calls_or_loader_variables_is_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    // Each call with an assignment in front of it is checked against the
    // functions the line defines, once.
    assert_linear("prefixed calls of many functions", shell, &paths, |size| {
        let each = (size - 40) / 2;
        let mut line = String::new();
        let mut at = 0;
        while line.len() < each {
            let _ = write!(line, "f{at}() {{ :; }}; ");
            at += 1;
        }
        let mut call = 0;
        while line.len() < 2 * each {
            let _ = write!(line, "A=1 f{} ; ", call % at);
            call += 1;
        }
        format!("{line}trap 'ruby -e \"p 1\"' EXIT")
    });
    assert_linear("prefixed calls of a late function", shell, &paths, |size| {
        format!("{}f() {{ ruby -e 'p 1'; }}", filled("A=1 f; ", size, 32))
    });
    // Each value of a variable Ruby loads code through is judged once, for the
    // many commands after it that see it.
    for (what, name, value) in [
        ("JRUBY_OPTS set many times", "JRUBY_OPTS", "-w"),
        ("GEM_HOME set many times", "GEM_HOME", "lib"),
        ("RUBYOPT set many times", "RUBYOPT", "-rx"),
        ("BUNDLE_GEMFILE set many times", "BUNDLE_GEMFILE", "G"),
    ] {
        assert_linear(what, shell, &paths, |size| {
            let each = (size - 64) / 2;
            let mut line = String::new();
            let mut at = 0;
            while line.len() < each {
                let _ = write!(line, "export {name}={value}{at}; ");
                at += 1;
            }
            line.push_str(&filled("x; ", each, 0));
            line
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn ruby_given_many_variables_set_then_commands_that_move_is_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    let powershell = paths_for(Shell::PowerShell);
    // Values noted one by one and commands that move the line: each command
    // is read against the few values Ruby reads, not all that were noted.
    let many = |size: usize, set: &dyn Fn(usize) -> String, run: &dyn Fn(usize) -> String| {
        let each = (size - 64) / 2;
        let mut line = String::new();
        let mut at = 0;
        while line.len() < each {
            line.push_str(&set(at));
            at += 1;
        }
        while line.len() < 2 * each {
            line.push_str(&run(at));
            at += 1;
        }
        line
    };
    assert_linear(
        "a variable set many times, then folders",
        shell,
        &paths,
        |size| {
            many(size, &|at| format!("export TF_CLI_ARGS_a=v{at}; "), &|at| {
                format!("cd /d{at}; x; ")
            })
        },
    );
    assert_linear(
        "a variable set and a folder, interleaved",
        shell,
        &paths,
        |size| {
            let mut line = String::new();
            let mut at = 0;
            while line.len() < size - 64 {
                let _ = write!(line, "export TF_CLI_ARGS_a=v{at}; cd /d{at}; x; ");
                at += 1;
            }
            line
        },
    );
    assert_linear(
        "a variable set many times, then subshells",
        shell,
        &paths,
        |size| {
            many(size, &|at| format!("export TF_CLI_ARGS_a=v{at}; "), &|at| {
                format!("(cd /d{at}; x); ")
            })
        },
    );
    assert_linear(
        "a variable set many times, then folders, in PowerShell",
        Shell::PowerShell,
        &powershell,
        |size| {
            many(size, &|at| format!("$env:TF_CLI_ARGS_a='v{at}'; "), &|at| {
                format!("cd C:\\d{at}; x; ")
            })
        },
    );
    assert_linear(
        "loader values set, then many commands",
        shell,
        &paths,
        |size| {
            let mut line = String::new();
            for at in 0..64 {
                let _ = write!(line, "export RUBYLIB=/w{at}; ");
            }
            line.push_str(&filled("x; ", size, line.len() + 8));
            line
        },
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn ruby_given_a_long_list_in_a_loader_variable_is_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    let powershell = paths_for(Shell::PowerShell);
    // A value of many parts is only known when it runs, judged once, and so
    // is a line of many values, in every spelling of the name.
    assert_linear("a long list in RUBYLIB", shell, &paths, |size| {
        tail(
            size,
            &format!("export RUBYLIB={}; ", filled("a:", size / 2, 0)),
        )
    });
    assert_linear(
        "a long list in RUBYLIB, in PowerShell",
        Shell::PowerShell,
        &powershell,
        |size| {
            tail(
                size,
                &format!("$env:RUBYLIB='{}'; ", filled("a;", size / 2, 0)),
            )
        },
    );
    assert_linear("many load paths in RUBYOPT", shell, &paths, |size| {
        tail(
            size,
            &format!("export RUBYOPT='{}'; ", filled("-Ia ", size / 2, 0)),
        )
    });
    assert_linear("many libraries in RUBYOPT", shell, &paths, |size| {
        tail(
            size,
            &format!("export RUBYOPT='{}'; ", filled("-r./a ", size / 2, 0)),
        )
    });
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn ruby_given_many_values_of_many_parts_is_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    let powershell = paths_for(Shell::PowerShell);
    assert_linear("64 values of many parts", shell, &paths, |size| {
        let part = filled("a:", size / 2 / 64, 0);
        let mut head = String::new();
        for at in 0..64 {
            let _ = write!(head, "export RUBYLIB=a{at}:{part}; ");
        }
        tail(size, &head)
    });
    assert_linear(
        "a long list in one word of RUBYOPT",
        shell,
        &paths,
        |size| {
            tail(
                size,
                &format!("export RUBYOPT='-I{}'; ", filled("/a:", size / 2, 0)),
            )
        },
    );
    assert_linear(
        "a long list with one semicolon in RUBYLIB",
        shell,
        &paths,
        |size| {
            tail(
                size,
                &format!("export RUBYLIB='{};'; ", filled("/a:", size / 2, 0)),
            )
        },
    );
    assert_linear(
        "a long list in a word of RUBYOPT, in PowerShell",
        Shell::PowerShell,
        &powershell,
        |size| {
            tail(
                size,
                &format!("$env:RUBYOPT='-I{}'; ", filled("C:/a;", size / 2, 0)),
            )
        },
    );
    assert_linear("the most parts of a few values", shell, &paths, |size| {
        let mut head = String::new();
        for at in 0..4 {
            let _ = write!(head, "export RUBYLIB=a{at}:{}; ", "a:".repeat(6));
        }
        tail(size, &head)
    });
    assert_linear("the most options of a few values", shell, &paths, |size| {
        let mut head = String::new();
        for at in 0..3 {
            let _ = write!(head, "export RUBYOPT='{}'; ", format!("-I{at} ").repeat(10));
        }
        tail(size, &head)
    });
    assert_linear(
        "every spelling of a loader, past the count",
        shell,
        &windows(),
        |size| {
            let mut head = String::new();
            let mut at = 0;
            while head.len() < size / 2 {
                let _ = write!(head, "export RubyLib=v{at}; export RUBYLIB=w{at}; ");
                at += 1;
            }
            tail(size, &head)
        },
    );
    assert_linear("a library of many parts", shell, &paths, |size| {
        format!("ruby -r{}bundler/setup x.rb", filled("a/../", size, 32))
    });
}

/// Returns `head`, then as many `x; ` commands as fill the line.
fn tail(size: usize, head: &str) -> String {
    let mut line = head.to_string();
    line.push_str(&filled("x; ", size, head.len() + 8));
    line
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn traps_that_set_the_variables_ruby_loads_code_through_are_read_in_linear_time() {
    let _serial = serial();
    // The values a `DEBUG` trap gives are in the environment of each command
    // after it.
    //
    // The commands are given the distinct values, capped, once each. That holds
    // however many traps there are, and however deep they are nested.
    let (shell, paths) = (Shell::Posix, posix());
    for at in 0..3 {
        let what = common::lines::loader_trap_runs(64 * 1024)[at].0;
        assert_linear(what, shell, &paths, |size| {
            common::lines::loader_trap_runs(size)[at].1.clone()
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn rspec_patterns_of_many_braces_or_alternatives_are_read_in_linear_time() {
    let _serial = serial();
    // A value of rspec's patterns is bounded before its braces are expanded.
    //
    // A value of any of these shapes is only known when it runs, however long.
    // If each group's alternatives were copied before they were counted, it
    // would take up to 940 ms at the length limit, and 890 MB. A value of empty
    // alternatives, repeated, takes minutes when they are not counted at all.
    let (shell, paths) = (Shell::Posix, posix());
    for at in 0..common::lines::rspec_pattern_shapes(64 * 1024).len() {
        let what = common::lines::rspec_pattern_shapes(64 * 1024)[at].0;
        assert_linear(what, shell, &paths, |size| {
            common::lines::rspec_pattern_shapes(size)[at].1.clone()
        });
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_pattern_in_the_options_of_rspec_is_read_once_for_the_commands_after_it() {
    let _serial = serial();
    // A pattern in the options a line sets is expanded once for the line.
    //
    // Those options are in the environment of every command after it. A value
    // that expands to more than a few paths is only known when it runs. Take a
    // value of 64 paths of 400 bytes. Expanded again by each command, with each
    // path judged, it takes 1.8 s at the length limit. With groups of a single
    // alternative besides, it takes 4.7 s. A value with no pattern takes 0.2 s.
    //
    // The line grows with its commands, which the time follows. So it is held
    // to a fixed bound, with room for a machine several times slower, at 16 KB
    // and up to the length limit.
    //
    // A list of paths at its commas, outside any group, counts as that number
    // of paths. Counted as none, four lists of 64 take 1.4 s.
    let (shell, paths) = (Shell::Posix, posix());
    let long = "d".repeat(400);
    let groups = |count: usize| "{a,b}".repeat(count);
    let list =
        |name: &'static str, paths: usize| (name, format!("-P {}", vec!["a"; paths].join(",")));
    for (what, values, unit) in [
        (
            "SPEC_OPTS with a brace pattern of 64 paths, then many commands",
            vec![("SPEC_OPTS", format!("-P spec/{long}{}", groups(6)))],
            "x; ",
        ),
        (
            "SPEC_OPTS with a brace pattern of 64 paths and groups of one, then many commands",
            vec![(
                "SPEC_OPTS",
                format!("-P {long}{}{}", groups(6), "{c}".repeat(20)),
            )],
            "x; ",
        ),
        (
            "SPEC_OPTS with a brace pattern of the most paths read, then many commands",
            vec![("SPEC_OPTS", format!("-P spec/{long}{{a,b,c}}{}", groups(2)))],
            "x; ",
        ),
        (
            "RUBOCOP_OPTS with a brace pattern of 64 paths, then many commands",
            vec![("RUBOCOP_OPTS", format!("-P spec/{long}{}", groups(6)))],
            "x; ",
        ),
        (
            "TESTOPTS with a brace pattern of 64 paths, then many commands",
            vec![("TESTOPTS", format!("-P spec/{long}{}", groups(6)))],
            "x; ",
        ),
        (
            "four options with a list of 64 paths at its commas, then many commands",
            vec![
                list("SPEC_OPTS", 64),
                list("TESTOPTS", 64),
                list("TEST_OPTS", 64),
                list("TESTOPT", 64),
            ],
            "x;",
        ),
    ] {
        assert_within(
            what,
            Duration::from_secs(1),
            &[16, 64],
            |line| took(line, shell, &paths),
            |size| {
                let head: String = values
                    .iter()
                    .map(|(name, value)| ["export ", name, "='", value, "'; "].concat())
                    .collect();
                format!("{head}{}", filled(unit, size, head.len()))
            },
        );
    }
}
