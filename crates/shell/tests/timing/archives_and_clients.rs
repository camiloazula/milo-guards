//! Timing of archives, compressors, database clients and the text they get.

use crate::common::lines::{
    clients_after_a_big_group, dash_c_chain, nested_do_strings, numbered, too_much_said,
};
use crate::common::{assert_within, at, filled, head, posix, under, windows, Maker, STAGE_SIZES};
use crate::{assert_linear, serial, took};
use milo_guards_shell::Shell;
use std::fmt::Write as _;
use std::time::Duration;

// ---- archives ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_chain_of_dash_c_is_read_in_linear_time() {
    let _serial = serial();
    // Each `-C` is joined to the one before it; the chain must stay bounded,
    // not be copied onto every later member. At 64 KB the line holds the
    // counts written here (`at`), at 16 KB a quarter of them.
    assert!(dash_c_chain(8_000, 3_000).len() <= 64 * 1024);
    assert_linear(
        "tar -cf x.tar --remove-files -Ca … * …",
        Shell::Posix,
        &posix(),
        |size| dash_c_chain(at(8_000, size), at(3_000, size)),
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_options_and_folders_of_an_unpacker_are_read_in_linear_time() {
    let _serial = serial();
    // Each folder is judged once, and a run of `-H` looks one word ahead. At
    // 64 KB or less each line holds the counts written here (`at`), at a
    // quarter of the size a quarter of them.
    let lines: [(&str, Shell, Maker); 7] = [
        ("tar -xf x.tar -H …", Shell::Posix, &|size| {
            format!("tar -xf x.tar{}", " -H".repeat(at(6_000, size)))
        }),
        ("cpio -i -D build …", Shell::Posix, &|size| {
            format!("cpio -i{}", " -D build".repeat(at(3_000, size)))
        }),
        ("unrar x a.rar b/ …", Shell::Posix, &|size| {
            format!("unrar x a.rar{}", " b/".repeat(at(7_000, size)))
        }),
        ("unrar x a.rar b0/ b1/ …", Shell::Posix, &|size| {
            let folders = (0..at(1_500, size)).fold(String::new(), |mut folders, n| {
                folders.push_str(" b");
                folders.push_str(&n.to_string());
                folders.push('/');
                folders
            });
            format!("unrar x a.rar{folders}")
        }),
        ("jar xf a.jar -C b …", Shell::Posix, &|size| {
            format!("jar xf a.jar{}", " -C b".repeat(at(5_000, size)))
        }),
        ("pax -r -s ,a,b, …", Shell::Posix, &|size| {
            format!("pax -r{}", " -s ,a,b,".repeat(at(3_000, size)))
        }),
        (
            "[IO.Compression.ZipFile]::ExtractToDirectory(…); …",
            Shell::PowerShell,
            &|size| {
                "[IO.Compression.ZipFile]::ExtractToDirectory('x.zip', 'b'); ".repeat(at(300, size))
            },
        ),
    ];
    for (what, shell, line) in lines {
        assert!(line(64 * 1024).len() <= 64 * 1024, "{what}");
        let paths = if shell == Shell::Posix {
            posix()
        } else {
            windows()
        };
        assert_linear(what, shell, &paths, line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_archives_written_are_read_in_linear_time() {
    let _serial = serial();
    for (what, start, part) in [
        ("tar -c -f ~/a -f ~/b …", "tar -c", " -f ~/a"),
        ("cpio -o -F ~/a …", "cpio -o", " -F ~/a -O ~/b"),
        ("pax -w -f ~/a …", "pax -w", " -f ~/a"),
        ("jar cf … @a …", "jar c", " -f ~/a @x"),
        ("aunpack -X ~ \"$O\" …", "aunpack", " -X ~ \"$O\" a.zip"),
        ("zip x.zip -O ~/a …", "zip x.zip", " -O ~/a"),
    ] {
        assert_linear(what, Shell::Posix, &posix(), |size| {
            format!("{start}{}", filled(part, size, start.len()))
        });
    }
}

// ---- compressors ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_files_and_options_are_read_in_linear_time() {
    let _serial = serial();
    for (what, start, part) in [
        ("gzip ~/a ~/b …", "gzip", " ~/a"),
        ("gzip -d ~/x.gz ~/y.gz …", "gzip -d", " ~/x.gz ~/y.tgz"),
        ("zstd -S -o …", "zstd --rm", " -S x -o ~/o -D d ~/x"),
        ("lz4 \"-$L\" …", "lz4", " \"-$L\" ~/a"),
        ("xz --files=l …", "xz", " --files=l -k -T 4"),
    ] {
        assert_linear(what, Shell::Posix, &posix(), |size| {
            format!("{start}{}", filled(part, size, start.len()))
        });
    }
}

// ---- database clients and the text they get ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_where_is_found_for_every_verb_in_one_pass() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    // A verb that needs a `WHERE` is not looked for to the end of the text
    // each time, so a run of verbs in open parentheses stays linear.
    assert_linear("psql -c DELETE (DELETE (…", shell, &paths, |size| {
        format!("psql -c '{}'", filled("DELETE (", size, 20))
    });
    assert_linear("mysql -e DELETE (DELETE (…", shell, &paths, |size| {
        format!("mysql -e '{}'", filled("DELETE (", size, 20))
    });
    assert_linear("UPDATE (UPDATE (…", shell, &paths, |size| {
        format!("psql -c '{}'", filled("UPDATE (", size, 20))
    });
    // A group whose escapes make the shells read it differently.
    assert_linear("a piped group of escapes", shell, &paths, |size| {
        let part = filled("\\x41\\101 DELETE (", size, 100);
        format!("{{ echo -n '{part}'; echo -n '\\x41\\101 '; echo '\\x41\\101 '; }} | mysql")
    });
    // `THEN DELETE` looked back to a `WHEN` for each one.
    assert_linear("MERGE … THEN DELETE …", shell, &paths, |size| {
        format!("psql -c 'MERGE {}'", filled("THEN DELETE ", size, 20))
    });
    // A `WHERE` after each verb of a nest.
    assert_linear("DELETE (DELETE (… WHERE …", shell, &paths, |size| {
        let opens = filled("DELETE (", size / 2, 10);
        let closes = filled(") WHERE x ", size / 2, 10);
        format!("psql -c '{opens}{closes}'")
    });
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_clients_after_a_group_too_large_to_read_are_read_quickly() {
    let _serial = serial();
    // Many clients after a big group are not read over and over.
    let line = clients_after_a_big_group();
    let took = took(&line, Shell::Posix, &posix());
    assert!(
        under("clients after a big group", took, Duration::from_secs(5)),
        "took {took:?}"
    );
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn the_files_and_programs_a_client_names_are_read_in_linear_time() {
    let _serial = serial();
    let (shell, paths) = (Shell::Posix, posix());
    // Each program is a line of its own, judged in full: past a few the
    // rest are `unknown`, and so are the files past a few.
    assert_linear("\\! ls 0 \\n \\! ls 1 …", shell, &paths, |size| {
        format!(
            "psql <<'EOF'\n{}EOF",
            numbered(size - 20, |i| format!("\\! ls {i}\n"))
        )
    });
    assert_linear("\\o f0 \\o f1 …", shell, &paths, |size| {
        format!(
            "psql -c '{}'",
            numbered(size - 20, |i| format!("\\o /home/me/f{i} "))
        )
    });
    assert_linear(
        "psql -c '\\! ls 0'; psql -c '\\! ls 1'; …",
        shell,
        &paths,
        |size| numbered(size, |i| format!("psql -c '\\! ls {i}'; ")),
    );
    assert_linear(
        "echo '\\! ls' | { psql; psql; … }",
        shell,
        &paths,
        |size| format!("echo '\\! ls' | {{ {}}}", filled("psql; ", size, 20)),
    );
    assert_linear(
        "sqlite3 x.db '.shell ls 0' '.shell ls 1' …",
        shell,
        &paths,
        |size| {
            format!(
                "sqlite3 x.db {}",
                numbered(size - 20, |i| format!("'.shell ls {i}' "))
            )
        },
    );
    // One program as long as the line.
    assert_linear("psql -c '\\! echo a; echo a; …'", shell, &paths, |size| {
        format!("psql -c '\\! {}'", filled("echo a; ", size, 20))
    });
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn many_clients_on_one_line_are_read_in_linear_time() {
    let _serial = serial();
    // Each `redis-cli del` that is given keys asks whether the line lists
    // keys; each client asks for the text fed to it. Neither may walk every
    // unit or every text of the line again.
    for part in ["redis-cli del $x; ", "psql <<< x; "] {
        assert_linear(part, Shell::Posix, &posix(), |size| filled(part, size, 0));
    }
    // Many clients of a stage that backs up to many files.
    //
    // The files are read only to a count, reached between 16 and 24 KB. So the
    // line is held to a bound at each size up to and past it.
    assert_within(
        "a stage of backups to many clients",
        Duration::from_secs(1),
        &STAGE_SIZES,
        |line| took(line, Shell::Posix, &posix()),
        |size| {
            let mut said = String::new();
            for at in 0..size / 80 {
                let _ = write!(said, "echo '.backup /home/me/{at}.db'; ");
            }
            let clients = filled("sqlite3 ~/x.db; ", size / 2, 40);
            format!("{{ {said}}} | {{ {clients}}}")
        },
    );
    // Read naively, the time grows with the clients times the programs feeding
    // them.
    let args = "a ".repeat(1000);
    let printf = format!("printf '%s{}' {args}; ", "x".repeat(60));
    let clients = |count: usize| "psql; ".repeat(count);
    let lines = [
        // Fifteen printfs, each saying 63 KB: more than a stage may say.
        format!("{{ {}}} | {{ {}}}", printf.repeat(15), clients(1000)),
        format!(
            "{{ {}}} | {{ {}}}",
            "printf '%s' a b c; ".repeat(64),
            clients(1800)
        ),
        format!(
            "{{ echo '{}'; }} | {{ {}}}",
            "x".repeat(30_000),
            clients(5000)
        ),
        format!(
            "{{ echo '{}'; }} | {{ {}}}",
            "x".repeat(20_000),
            "sqlite3 ~/x.db; ".repeat(2500)
        ),
        format!(
            "{{ echo '{}'; }} | {{ {}}}",
            "x".repeat(20_000),
            "redis-cli; ".repeat(4000)
        ),
        // Risky: every client has a finding to give.
        format!(
            "{{ echo 'DROP TABLE t; {}'; }} | {{ {}}}",
            "x".repeat(20_000),
            "psql; ".repeat(5000)
        ),
    ];
    for line in &lines {
        let took = took(line, Shell::Posix, &posix());
        assert!(
            under(&head(line), took, Duration::from_millis(500)),
            "{} bytes took {took:?}",
            line.len()
        );
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_stage_that_says_too_much_stays_quick() {
    let _serial = serial();
    // Five printfs of 63 KB each are more than a stage may say, and are not
    // printed in full for each client.
    assert!(under(
        "a stage that says too much",
        took(&too_much_said(), Shell::Posix, &posix()),
        Duration::from_millis(500)
    ));
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_long_chain_of_nested_do_strings_is_read_quickly() {
    let _serial = serial();
    // It is read without going deep.
    assert!(under(
        "nested do strings",
        took(&nested_do_strings(), Shell::Posix, &posix()),
        Duration::from_millis(200)
    ));
}

// ---- deletes on another machine ----

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn what_ssh_runs_elsewhere_is_read_in_linear_time() {
    let _serial = serial();
    // Each command and each text is parsed once. Shells that are all given one
    // long text are worked out up to a count of bytes.
    let lines: [(&str, Maker); 6] = [
        ("ssh $OPTS sudo ssh \\$OPTS sudo ssh …", &|size| {
            nested_ssh(size, "$OPTS")
        }),
        ("ssh h rm x; …", &|size| filled("ssh h rm x; ", size, 0)),
        ("ssh h 'rm x; …'", &|size| {
            format!("ssh h '{}'", filled("rm x; ", size, 8))
        }),
        ("ssh a <<E\\nsh\\n…", &|size| {
            format!("ssh a <<E\n{}E\n", filled("sh\n", size, 16))
        }),
        ("ssh h 'sh; …' <<E\\nrm …", &|size| {
            format!(
                "ssh h '{}' <<E\n{}E\n",
                filled("sh; ", size / 2, 0),
                filled("rm /x\n", size / 2, 32)
            )
        }),
        ("exec <<E\\nrm …; ssh a sh; …", &|size| {
            format!(
                "exec <<E\n{}E\n{}",
                filled("rm /x\n", size / 2, 0),
                filled("ssh a sh; ", size / 2, 32)
            )
        }),
    ];
    for (what, line) in lines {
        assert!(line(64 * 1024).len() <= 64 * 1024, "{what}");
        assert_linear(what, Shell::Posix, &posix(), line);
    }
}

#[test]
#[cfg_attr(
    any(coverage, debug_assertions),
    ignore = "timing: `just timing` runs it in an optimized build"
)]
fn a_variable_before_each_nested_host_is_not_read_both_ways() {
    let _serial = serial();
    // Read both ways at each of eight layers, the line would be read hundreds of
    // times. Only the line's own `ssh` is, so it takes about twice as long as
    // with a plain host.
    let took_with = |word| took(&nested_ssh(16 * 1024, word), Shell::Posix, &posix());
    let plain = took_with("h").max(Duration::from_millis(5));
    assert!(under(
        "nested ssh $OPTS, against a plain host",
        took_with("$OPTS"),
        plain * 6
    ));
}

/// Returns eight nested `ssh WORD sudo`, then an `echo`, `size` bytes in all.
///
/// Each layer's `word` is escaped so that the shell of that layer reads it.
fn nested_ssh(size: usize, word: &str) -> String {
    let mut line = String::new();
    for layer in 0..8 {
        let escapes = "\\".repeat((1 << layer) - 1);
        let _ = write!(line, "ssh {escapes}{word} sudo ");
    }
    line.push_str("echo ");
    let tail = filled("abcdefg ", size, line.len());
    line + &tail
}
