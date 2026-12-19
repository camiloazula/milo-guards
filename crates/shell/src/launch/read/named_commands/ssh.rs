//! Reads `ssh` and its relatives: what their options and settings name.
//!
//! Their options and configuration settings may name commands and files.

use super::{getopt_word, read_value, values_of, CommandValueKind};
use crate::unit;
use crate::unit::Arg;

/// Returns the short options of each of OpenSSH's programs that take a value.
pub(super) fn ssh_valued(key: &str) -> &'static str {
    match key {
        "scp" => "cDFiJloPSX",
        "sftp" => "BbcDFiJloPRsSX",
        "autossh" => "BbcDEeFIiJLlmMOoPpQRSWw",
        "ssh-copy-id" => "iopFt",
        "sshfs" => "oFp",
        _ => "BbcDEeFIiJLlmOoPpQRSWw",
    }
}

/// Returns the words of OpenSSH's programs and `sshfs` read as their own options, by stretch.
///
/// Each stretch of them is read apart:
/// - those of `ssh` are read before the host, and then again after it, up to
///   the command. So `ssh -- host -F f` reads `-F f` afresh, as `ssh host -F f`
///   does;
/// - those of `sshfs` anywhere;
/// - the others' before their operands.
///
/// `None` for any other program.
pub(super) fn ssh_stretches<'a>(key: &str, args: &'a [Arg]) -> Option<Vec<&'a [Arg]>> {
    let valued = ssh_valued(key);
    match key {
        "ssh" | "slogin" | "autossh" => {
            let first = after_ssh_options(args, valued).unwrap_or(args.len());
            let rest = args.get(first + 1..).unwrap_or_default();
            let end = after_ssh_options(rest, valued).unwrap_or(rest.len());
            Some(vec![&args[..first.min(args.len())], &rest[..end]])
        }
        "scp" | "sftp" | "ssh-copy-id" => {
            let first = after_ssh_options(args, valued).unwrap_or(args.len());
            Some(vec![&args[..first.min(args.len())]])
        }
        "sshfs" => Some(vec![args]),
        _ => None,
    }
}

/// Returns the place after the options OpenSSH's programs read as `getopt` does.
///
/// There a dynamic word that starts as an option (`-F$X`, `-oInclude="$X"`) is
/// an option, whose value is attached to it. It is not the host or an operand.
pub(super) fn after_ssh_options(args: &[Arg], valued: &str) -> Option<usize> {
    // Whether the word is the value of the option before it.
    let mut value = false;
    for (at, arg) in args.iter().enumerate() {
        if value {
            value = false;
            continue;
        }
        match arg.known() {
            Some("--") => return Some(at + 1),
            Some(text) if text.len() > 1 && text.starts_with('-') => {
                value = matches!(
                    getopt_word(text, valued, &[]),
                    super::super::option_readers::WrapperWord::Value
                );
            }
            None if unit::starts_as_option(arg) => {}
            _ => return Some(at),
        }
    }
    None
}

/// Returns the values of the options `short` (a letter) of OpenSSH's programs.
///
/// Each program reads them where it reads them.
pub(super) fn ssh_values(key: &str, args: &[Arg], short: &str) -> Vec<Arg> {
    let valued = ssh_valued(key);
    ssh_stretches(key, args)
        .unwrap_or_default()
        .into_iter()
        .flat_map(|stretch| unit::option_values(stretch, short, &[], valued))
        .collect()
}

/// Returns the configuration file OpenSSH's programs read.
///
/// It is the last one `-F` gives, setting apart `/dev/null` and `none`, which
/// hold none. Or it is a file an `-o Include` reads.
pub(crate) fn ssh_config_file(key: &str, args: &[Arg]) -> Option<Arg> {
    let file = ssh_values(key, args, "F")
        .into_iter()
        .next_back()
        .filter(|file| {
            file.known()
                .is_none_or(|text| text != "/dev/null" && !text.eq_ignore_ascii_case("none"))
        });
    // A file an `Include` setting reads is read as the configuration is.
    file.or_else(|| {
        ssh_values(key, args, "o").iter().find_map(|setting| {
            setting_values(key, setting, &["Include"])
                .into_iter()
                .next()
        })
    })
}

/// Returns the values of the settings `keys` that an `-o` option gives.
///
/// The option is `setting`, of OpenSSH's programs (`sshfs`'s is a list of
/// them). A dynamic setting may be one. Then its value counts when its key is
/// written out and is one of `keys`. The whole of it counts when its key is not
/// written out.
pub(super) fn setting_values(key: &str, setting: &Arg, keys: &[&str]) -> Vec<Arg> {
    let list = |text: &str| -> Vec<String> {
        if key == "sshfs" {
            text.split(',').map(str::to_string).collect()
        } else {
            vec![text.to_string()]
        }
    };
    if let Some(text) = setting.known() {
        return list(text)
            .iter()
            .filter_map(|one| setting_of(one, keys).map(|value| Arg::Known(value.to_string())))
            .collect();
    }
    // What the setting is decided on is its text; what is shown of it is as
    // written, each piece of a list as it was.
    let text = match setting {
        Arg::Template { text, .. } => text.as_str(),
        other => other.text().trim_start_matches(['"', '\'']),
    };
    let written = list(setting.text());
    let mut values = Vec::new();
    for (index, piece) in list(text).iter().enumerate() {
        let one = piece.trim_start();
        let name = one
            .split(|c: char| c == '=' || c.is_whitespace())
            .next()
            .unwrap_or_default();
        // A key written out is one of `keys` or no setting of theirs; one
        // that is not may be any.
        let shown = if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()) {
            let Some(value) = setting_of(one, keys) else {
                continue;
            };
            piece.len() - value.len()
        } else {
            piece.len() - one.len()
        };
        let source = written.get(index).unwrap_or(piece);
        values.push(unit::written_after(&Arg::Unknown(source.clone()), shown));
    }
    values
}

/// Returns the files OpenSSH's programs write.
///
/// They are the log `ssh -E` appends to, and the known hosts files a host is
/// added to. Those are named by `-o UserKnownHostsFile`, a list of files in
/// white space, where `none` is none.
pub(crate) fn ssh_written_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    let mut files = Vec::new();
    if matches!(key, "ssh" | "slogin" | "autossh") {
        files.extend(ssh_values(key, args, "E"));
    }
    for setting in ssh_values(key, args, "o") {
        for value in setting_values(key, &setting, &["UserKnownHostsFile"]) {
            let known = value.known().is_some();
            // A list of files in white space. A dynamic one may be any number
            // of them, so it is read as one.
            let words: Vec<&str> = if known {
                value.text().split_whitespace().collect()
            } else {
                vec![value.text()]
            };
            files.extend(
                words
                    .into_iter()
                    .map(|file| file.trim_matches(['"', '\'']))
                    .filter(|file| !file.is_empty() && !file.eq_ignore_ascii_case("none"))
                    .map(|file| {
                        if known {
                            Arg::Known(file.to_string())
                        } else {
                            Arg::Unknown(file.to_string())
                        }
                    }),
            );
        }
    }
    files
}

/// Returns the commands OpenSSH's programs run here, through the user's shell:
///
/// - the `-o` settings `ProxyCommand`, `LocalCommand` and `KnownHostsCommand`,
///   the name in any case and its value after `=` or white space (`none` runs
///   nothing)
/// - the program `scp -S` and `sftp -S` connect with
/// - the command `sftp -D` runs as its server
///
/// Every word is read, after the host too: OpenSSH reads its options there as
/// well.
pub(super) fn ssh_options(key: &str, args: &[Arg]) -> Vec<Arg> {
    let valued = ssh_valued(key);
    let mut commands: Vec<Arg> = values_of(args, Some('o'), |_| false, valued, &[])
        .iter()
        .filter_map(|setting| {
            if let Some(text) = setting.known() {
                return ssh_setting(text).map(|command| Arg::Known(command.to_string()));
            }
            // A dynamic setting is a dynamic command, unless its key is written
            // out and is none of them.
            let text = match setting {
                Arg::Template { text, .. } => text.as_str(),
                other => other.text(),
            };
            let text = text.trim_start_matches(['"', '\'']).trim_start();
            let key = text
                .split(|c: char| c == '=' || c.is_whitespace())
                .next()
                .unwrap_or_default();
            let written = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric());
            (!written || ssh_setting(&format!("{key}=x")).is_some()).then(|| setting.clone())
        })
        .collect();
    if matches!(key, "scp" | "sftp") {
        commands.extend(
            values_of(args, Some('S'), |_| false, valued, &[])
                .iter()
                .map(|program| read_value(program, CommandValueKind::Program)),
        );
    }
    if key == "sftp" {
        commands.extend(values_of(args, Some('D'), |_| false, valued, &[]));
    }
    commands
}

/// Returns the libraries OpenSSH's programs are told to load.
///
/// They are native code the guard does not read:
///
/// - `ssh -I LIB` (a PKCS#11 provider)
/// - the `PKCS11Provider` and `SecurityKeyProvider` settings of `-o`, the key
///   in any case (`none` loads none)
///
/// A dynamic setting may be one.
pub(super) fn ssh_libraries(key: &str, args: &[Arg]) -> Vec<Arg> {
    let valued = if key == "ssh" || key == "slogin" || key == "autossh" {
        "BbcDEeFIiJLlmMOoPpQRSWw"
    } else {
        "cDFiJloPSX"
    };
    let mut found = Vec::new();
    if key == "ssh" || key == "slogin" || key == "autossh" {
        found.extend(values_of(args, Some('I'), |_| false, valued, &[]));
    }
    for setting in values_of(args, Some('o'), |_| false, valued, &[]) {
        let Some(text) = setting.known() else {
            continue;
        };
        let text = text.trim_start();
        let end = text
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(text.len());
        let (name, rest) = text.split_at(end);
        let value = rest.trim_start();
        let value = value.strip_prefix('=').unwrap_or(value).trim_start();
        let loads = ["PKCS11Provider", "SecurityKeyProvider"]
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name));
        if loads && !value.is_empty() && !value.eq_ignore_ascii_case("none") {
            found.push(Arg::Known(value.to_string()));
        }
    }
    found
}

/// Returns the commands `sshfs -o` names in its comma-separated options.
///
/// They are `ssh_command=CMD`, which it runs in place of ssh, and the ssh
/// settings it passes on (`ProxyCommand=CMD`).
pub(super) fn sshfs_options(args: &[Arg]) -> Vec<Arg> {
    let mut commands = Vec::new();
    for options in values_of(args, Some('o'), |_| false, "pF", &[]) {
        let Some(text) = options.known() else {
            commands.push(options.clone());
            continue;
        };
        for option in text.split(',') {
            if let Some(command) = option.trim().strip_prefix("ssh_command=") {
                commands.push(Arg::Known(command.to_string()));
            } else if let Some(command) = ssh_setting(option) {
                commands.push(Arg::Known(command.to_string()));
            }
        }
    }
    commands
}

/// Returns the command an ssh setting runs, when its key names a command.
///
/// The setting is `KEY=VALUE` or `KEY VALUE`.
pub(super) fn ssh_setting(text: &str) -> Option<&str> {
    setting_of(text, &["ProxyCommand", "LocalCommand", "KnownHostsCommand"])
}

/// Returns the value of an ssh setting whose key is one of `keys`.
///
/// The key may be written in any case.
///
/// The setting is `KEY=VALUE` or `KEY VALUE`. It is `None` when the value is
/// empty or `none`.
pub(super) fn setting_of<'a>(text: &'a str, keys: &[&str]) -> Option<&'a str> {
    let text = text.trim_start();
    let end = text
        .find(|c: char| c == '=' || c.is_whitespace())
        .unwrap_or(text.len());
    let (name, rest) = text.split_at(end);
    let value = rest.trim_start();
    let value = value.strip_prefix('=').unwrap_or(value).trim_start();
    let named = keys.iter().any(|key| key.eq_ignore_ascii_case(name));
    (named && !value.is_empty() && !value.eq_ignore_ascii_case("none")).then_some(value)
}
