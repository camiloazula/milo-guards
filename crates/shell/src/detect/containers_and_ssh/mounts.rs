//! Where a mount reads from.
//!
//! This reads the value of `-v` and `--mount`, and whether its source is a
//! path of this machine.

use super::build::{build_options, dynamic_long_option};
use super::{FolderWrites, MountOption};
use crate::detect::resources::{self, ENGINE_VALUES};
use crate::unit::{may_split, option_start, written_option, Arg, Unit};
use crate::Shell;

/// Returns the options of a command that mounts with no image or container first.
///
/// Such a command has no image or container before a command of its own. Its
/// options are read wherever they stand: a build (see [`build_options`]),
/// `pod create` and `service update`. It is `None` for any other command.
pub(super) fn scanned_options<'a>(key: &str, args: &'a [Arg]) -> Option<&'a [Arg]> {
    if let Some(options) = build_options(key, args) {
        return Some(options);
    }
    if !matches!(key, "docker" | "podman" | "nerdctl") {
        return None;
    }
    let (command, rest) = resources::command(args, ENGINE_VALUES)?;
    match command.known()? {
        "pod" => {
            let (sub, rest) = resources::command(rest, &[])?;
            (sub.known()? == "create").then_some(rest)
        }
        "service" => {
            let (sub, rest) = resources::command(rest, &[])?;
            (sub.known()? == "update").then_some(rest)
        }
        _ => None,
    }
}

/// Returns what the options of a command, wherever they stand, give to mount.
///
/// These are the value of `-v` and `--volume`, `--mount` and `--mount-add`. The
/// source of a file a build is given as a secret (`--secret id=k,src=PATH`) is
/// read as a mount is. A dynamic word that may be options, or that starts as
/// one, may be any of them. In a `build`, [`sent_to_build`] reads some words as
/// what the build is sent: one that does not start as an option, and `--ssh`
/// and `--file` written with an expansion.
pub(super) fn scanned_mounts(unit: &Unit, options: &[Arg], build: bool) -> Vec<MountOption> {
    let mut given = Vec::new();
    let mut at = 0;
    while let Some(arg) = options.get(at) {
        at += 1;
        let Some(text) = arg.known() else {
            let sent = build
                && (!starts_as_option(arg, unit.shell)
                    || dynamic_long_option(arg, unit.shell)
                        .is_some_and(|(name, _)| matches!(name, "ssh" | "file")));
            if !sent && (may_split(arg, unit.shell) || starts_as_option(arg, unit.shell)) {
                given.push(MountOption::Unread(arg.clone()));
            }
            continue;
        };
        if text == "--" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            if matches!(name, "volume" | "mount" | "mount-add" | "secret") {
                let (value, used) = value_of(unit, options, at - 1, attached.map(str::to_string));
                at += used - 1;
                match (name, value) {
                    ("volume", Some(value)) => given.push(MountOption::Volume(value)),
                    ("secret", Some(value)) => given.push(MountOption::Secret(value)),
                    (_, Some(value)) => given.push(MountOption::Mount(value)),
                    _ => {}
                }
            }
            continue;
        }
        let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) else {
            continue;
        };
        if let Some(index) = bundle.find('v') {
            let rest = &bundle[index + 1..];
            let attached = (!rest.is_empty()).then(|| rest.strip_prefix('=').unwrap_or(rest));
            let (value, used) = value_of(unit, options, at - 1, attached.map(str::to_string));
            at += used - 1;
            given.extend(value.map(MountOption::Volume));
        }
    }
    given
}

/// Returns a character of an option's name.
pub(super) fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

/// Returns the text of a dynamic one-word option, as it is written.
///
/// See [`written_option`]. `None` for a word that may be several (see
/// [`may_split`]), and for one that is not written so.
pub(super) fn dynamic_option_text(arg: &Arg, shell: Shell) -> Option<&str> {
    written_option(arg).filter(|_| !may_split(arg, shell))
}

/// Returns whether a dynamic word starts as an option.
///
/// The dash may be hidden by a quote or an escape.
pub(super) fn starts_as_option(arg: &Arg, shell: Shell) -> bool {
    option_start(arg, shell).is_some_and(|start| start.starts_with('-'))
}

/// Returns the value of the option at `at`, and how many words the two take.
///
/// The value is `attached` when it is written with the word: after the `=` of
/// `--volume=`, or the rest of a cluster. Otherwise it is the next word. In
/// PowerShell, a comma list with no quotes (`--mount type=bind,src=C:\,dst=/h`)
/// is one word for a native program, joined by commas.
pub(super) fn value_of(
    unit: &Unit,
    options: &[Arg],
    at: usize,
    attached: Option<String>,
) -> (Option<Arg>, usize) {
    let start = if attached.is_some() { at } else { at + 1 };
    let Some(word) = options.get(start) else {
        return (None, 1);
    };
    // The words of the comma list the value starts, when it is one.
    let list: Vec<&Arg> = (unit.shell == Shell::PowerShell)
        .then(|| unit.list(word))
        .flatten()
        .unwrap_or_else(|| vec![word]);
    let used = start - at + list.len();
    let known = list.iter().all(|item| item.known().is_some());
    let mut parts: Vec<String> = list.iter().map(|item| item.text().to_string()).collect();
    match (attached, parts.first_mut()) {
        // What follows the `=` or the letter replaces the option's own text.
        (Some(text), Some(first)) => *first = text,
        (None, _) if list.len() == 1 => return (Some(word.clone()), used),
        _ => {}
    }
    (Some(joined(&parts, known)), used)
}

/// Returns the words of a comma list as the one word a native program gets.
fn joined(parts: &[String], known: bool) -> Arg {
    let text = parts.join(",");
    if known {
        Arg::Known(text)
    } else {
        Arg::Unknown(text)
    }
}

/// Returns the path of this machine that the value of `-v` (`SOURCE:TARGET[:OPTIONS]`) mounts.
///
/// A value with no target is a volume of the container's own, and a source that
/// is a plain name is a named volume. A dynamic value may be any path.
pub(super) fn volume_source(value: &Arg, folders: FolderWrites) -> Option<Arg> {
    let Some(text) = value.known() else {
        return Some(unknown_source(value, folders));
    };
    let source = first_field(text);
    (source.len() < text.len() && is_path(source)).then(|| Arg::Known(source.to_string()))
}

/// The option whose value [`mount_source`] reads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MountedBy {
    /// Marks `--mount`.
    Mount,
    /// Marks `--secret`, which may name a file of the machine with `type=file`.
    Secret,
}

/// Returns the path of this machine that the value of `--mount` mounts.
///
/// The value looks like `type=bind,source=PATH,target=PATH`. It mounts a
/// path in these cases:
/// - a bind, or a glob (podman's), from a source that is a path;
/// - a mount given no type, from a source that is a path;
/// - a volume of the local driver that is told to bind a path
///   (`volume-opt=device=PATH`).
///
/// The value is read as docker reads it, as CSV with the names and the type
/// in any case. A `--secret` is a file of the machine too when it says
/// `type=file`. `type=file` is docker's own name for one, which no `--mount` has.
pub(super) fn mount_source(value: &Arg, folders: FolderWrites, option: MountedBy) -> Option<Arg> {
    let Some(text) = value.known() else {
        return Some(unknown_mount(value, folders));
    };
    let mut kind = String::new();
    let mut source = None;
    let mut device = None;
    let mut volume_type = None;
    let mut options = String::new();
    for field in csv_fields(text) {
        let (name, setting) = field.split_once('=').unwrap_or((field.as_str(), ""));
        let setting = setting.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "type" => kind = setting.to_ascii_lowercase(),
            "source" | "src" => source = Some(setting.to_string()),
            "volume-opt" => {
                let (option, given) = setting.split_once('=').unwrap_or((setting, ""));
                match option.trim().to_ascii_lowercase().as_str() {
                    "device" => device = Some(given.trim().to_string()),
                    "type" => volume_type = Some(given.trim().to_ascii_lowercase()),
                    "o" => options = given.to_ascii_lowercase(),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if matches!(kind.as_str(), "" | "bind" | "glob")
        || (option == MountedBy::Secret && kind == "file")
    {
        if let Some(source) = source {
            // A quote left in a source (a Windows `\"` is one) is no name of a
            // path the guard can place.
            if source.contains('"') {
                return Some(Arg::Unknown(source));
            }
            if is_path(&source) {
                return Some(Arg::Known(source));
            }
        }
    }
    // A local volume of type none, bound to a device, is a bind of it.
    if matches!(kind.as_str(), "" | "volume") {
        let binds = options
            .split(',')
            .any(|option| option.trim().ends_with("bind"))
            || volume_type
                .as_deref()
                .is_none_or(|kind| matches!(kind, "none" | "bind" | "rbind"));
        return device
            .filter(|device| binds && is_path(device))
            .map(Arg::Known);
    }
    None
}

/// Returns the source of a `--mount` whose value is dynamic.
///
/// An example is `type=bind,source="$(pwd)",target=/app`. The source is the
/// workspace when its one source is the folder the line is in and no other
/// field holds an expansion. Any of them may add a source of its own, and
/// docker takes the last. Otherwise it is any dynamic path. The value is read
/// from the word as it is written. So it is only read when nothing in it is a
/// quote or an escape that the shell or the program takes out before CSV reads
/// it ([`plain_mount`]).
fn unknown_mount(value: &Arg, folders: FolderWrites) -> Arg {
    // The word's own quotes are the shell's, not CSV's.
    let text = value.text();
    let text = ['"', '\'']
        .iter()
        .find_map(|quote| {
            text.strip_prefix(*quote)
                .and_then(|inner| inner.strip_suffix(*quote))
                .filter(|inner| !inner.contains(*quote))
        })
        .unwrap_or(text);
    if !plain_mount(text, folders.shell) {
        return value.clone();
    }
    let mut sources = Vec::new();
    for field in csv_fields(text) {
        let name = field
            .split_once('=')
            .map_or(field.as_str(), |(name, _)| name);
        if matches!(name.trim().to_ascii_lowercase().as_str(), "source" | "src") {
            let setting = field.split_once('=').map_or("", |(_, setting)| setting);
            sources.push(setting.trim().trim_matches(['"', '\'']).to_string());
        } else if holds_expansion(&field, folders.shell) {
            return value.clone();
        }
    }
    match sources.as_slice() {
        [source] => match unknown_source(&Arg::Unknown(source.clone()), folders) {
            workspace @ Arg::Known(_) => workspace,
            _ => value.clone(),
        },
        _ => value.clone(),
    }
}

/// Returns whether a `--mount` value, as the word is spelt, is what CSV reads.
///
/// A quote or a backslash in it (`"dst=/h,src"=/`, `'src=/'`, `src\=/`,
/// `s\rc=/`, `sr''c=/`), and cmd's `^`, is taken out by the shell. Or it is
/// part of the line the program reads its own way. Either way the CSV it is
/// given is not the text. Only the source's own value may hold them:
/// - one pair of double quotes around all of it (`src="$(pwd)"`);
/// - in PowerShell and cmd, the backslash of a path, but not at its end,
///   where it would escape a quote.
fn plain_mount(text: &str, shell: Shell) -> bool {
    let odd = |c: char| matches!(c, '"' | '\'' | '\\') || (shell == Shell::Cmd && c == '^');
    text.split(',').all(|piece| {
        if !piece.contains(odd) {
            return true;
        }
        let Some((name, setting)) = piece.split_once('=') else {
            return false;
        };
        if !matches!(name.trim().to_ascii_lowercase().as_str(), "source" | "src") {
            return false;
        }
        let setting = setting.trim();
        let inner = setting
            .strip_prefix('"')
            .and_then(|inner| inner.strip_suffix('"'))
            .unwrap_or(setting);
        !inner.contains(['"', '\''])
            && (shell != Shell::Posix || !inner.contains('\\'))
            && !inner.ends_with('\\')
    })
}

/// Returns whether a field of a mount may hold an expansion.
///
/// An expansion is a variable or a command in any shell, cmd's `%` and `!`,
/// or PowerShell's parenthesis.
fn holds_expansion(field: &str, shell: Shell) -> bool {
    field.contains(['$', '`', '%', '!']) || (shell == Shell::PowerShell && field.contains('('))
}

/// Returns the fields of one line of CSV, as Go's `encoding/csv` reads them.
///
/// A field that starts with a quote ends at the next one that is not doubled. A
/// quote anywhere else is kept.
pub(super) fn csv_fields(text: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut start = true;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            }
            _ if quoted => field.push(c),
            ',' => {
                fields.push(std::mem::take(&mut field));
                start = true;
                continue;
            }
            '"' if start => quoted = true,
            _ => field.push(c),
        }
        start = false;
    }
    fields.push(field);
    fields
}

/// Returns the source of a mount whose value is dynamic.
///
/// It is below the folder the line is in when the value starts with that
/// (`$PWD`, `$(pwd)`). No more than a path written out may follow (`$(pwd)/out`
/// is `./out`). Otherwise it is a dynamic path. In a POSIX shell a backslash is
/// no separator, so it leaves the path dynamic.
pub(super) fn unknown_source(value: &Arg, folders: FolderWrites) -> Arg {
    let text = value.text();
    // A source written in quotes (`"$PWD":/app`) ends before the colon.
    let source = first_field(text.trim_start_matches(['"', '\''])).trim_end_matches(['"', '\'']);
    let rest = folders
        .rest(source)
        .map(|rest| rest.replace(['"', '\''], ""));
    match rest {
        Some(rest)
            if (rest.is_empty() || rest.starts_with(['/', '\\']))
                && !rest.contains("..")
                && !rest.contains(['$', '`', '%', '!'])
                && (folders.shell != Shell::Posix || !rest.contains('\\')) =>
        {
            Arg::Known(format!(".{rest}"))
        }
        _ => value.clone(),
    }
}

impl FolderWrites {
    /// Returns what follows the folder the line is in, when `source` starts with it.
    ///
    /// A POSIX shell's names are in the case they are written in. PowerShell
    /// and cmd read them in any case, and cmd's `^` is an escape that is not
    /// there when the line runs.
    pub(super) fn rest(self, source: &str) -> Option<String> {
        let (text, variable_forms, command_forms): (String, &[&str], &[&str]) = match self.shell {
            Shell::Posix => (
                source.to_string(),
                &["$PWD", "${PWD}", "~+"],
                &["$(pwd)", "`pwd`"],
            ),
            Shell::PowerShell => (
                source.to_ascii_lowercase(),
                &["$pwd", "${pwd}"],
                &["$(pwd)"],
            ),
            Shell::Cmd => (source.to_ascii_lowercase().replace('^', ""), &["%cd%"], &[]),
        };
        let variable_forms = variable_forms.iter().filter(|_| self.variable);
        let command_forms = command_forms.iter().filter(|_| self.command);
        variable_forms
            .chain(command_forms)
            .find_map(|form| text.strip_prefix(form))
            .map(str::to_string)
    }
}

/// Returns whether a path below a temporary folder is a plain one the agent made.
///
/// An example is `/tmp/build`. It is not one of what other programs keep
/// there:
/// - the sockets of the display, the terminal multiplexer, the SSH, GPG and
///   keyring agents and the session bus;
/// - a name that starts with a dot;
/// - a pattern.
pub(super) fn plain_temporary(source: &Arg) -> bool {
    let Some(text) = source.known() else {
        return false;
    };
    text.split(['/', '\\'])
        .filter(|part| !matches!(*part, "" | "." | ".."))
        .all(|part| {
            let part = part.to_ascii_lowercase();
            !part.starts_with('.')
                && !part.contains(['*', '?', '['])
                && ![
                    "tmux", "ssh", "gpg", "keyring", "dbus", "systemd", "snap", "agent",
                ]
                .iter()
                .any(|name| part.starts_with(name))
        })
}

/// Returns the part of a `-v` value before the target.
///
/// A drive letter and its colon are part of the source (`C:\x:/target`).
pub(super) fn first_field(text: &str) -> &str {
    let drive = text.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && text
            .get(1..3)
            .is_some_and(|rest| matches!(rest, ":\\" | ":/"));
    let from = if drive { 2 } else { 0 };
    let end = text[from..].find(':').map_or(text.len(), |at| from + at);
    &text[..end]
}

/// Returns whether a mount's source is a path of this machine.
///
/// A name is a volume.
fn is_path(source: &str) -> bool {
    source.starts_with(['/', '\\', '~', '.'])
        || source
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
            && source
                .get(1..3)
                .is_some_and(|rest| matches!(rest, ":\\" | ":/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSIX: FolderWrites = FolderWrites {
        shell: Shell::Posix,
        variable: true,
        command: true,
    };

    #[test]
    fn a_volume_source_is_a_path_of_the_machine_or_a_name() {
        let known = |text: &str| volume_source(&Arg::Known(text.to_string()), POSIX);
        assert_eq!(known("/:/h"), Some(Arg::Known("/".to_string())));
        assert_eq!(known("~:/h:ro"), Some(Arg::Known("~".to_string())));
        assert_eq!(known("C:\\x:/h"), Some(Arg::Known("C:\\x".to_string())));
        assert_eq!(known("data:/h"), None);
        assert_eq!(known("/data"), None);
        assert_eq!(known("C:/x"), None);
    }

    #[test]
    fn a_mount_source_is_the_source_of_a_bind() {
        let known =
            |text: &str| mount_source(&Arg::Known(text.to_string()), POSIX, MountedBy::Mount);
        assert_eq!(
            known("type=bind,source=/etc,target=/h"),
            Some(Arg::Known("/etc".to_string()))
        );
        assert_eq!(
            known("src=/etc,dst=/h"),
            Some(Arg::Known("/etc".to_string()))
        );
        assert_eq!(
            known("TYPE=BIND,Source=/etc,target=/h"),
            Some(Arg::Known("/etc".to_string()))
        );
        assert_eq!(
            known("type=bind,\"source=/etc\",target=/h"),
            Some(Arg::Known("/etc".to_string()))
        );
        assert_eq!(known("type=volume,source=/etc,target=/h"), None);
        assert_eq!(known("type=bind,source=data,target=/h"), None);
        assert_eq!(known("type=tmpfs,target=/h"), None);
    }

    #[test]
    fn a_local_volume_told_to_bind_a_device_mounts_it() {
        let known =
            |text: &str| mount_source(&Arg::Known(text.to_string()), POSIX, MountedBy::Mount);
        let bind = "type=volume,dst=/h,volume-opt=type=none,volume-opt=o=bind,volume-opt=device=/";
        assert_eq!(known(bind), Some(Arg::Known("/".to_string())));
        assert_eq!(
            known("type=volume,dst=/h,volume-opt=device=/srv,volume-opt=o=bind"),
            Some(Arg::Known("/srv".to_string()))
        );
        assert_eq!(
            known("type=volume,dst=/h,volume-opt=type=nfs,volume-opt=device=/srv"),
            None
        );
        assert_eq!(known("type=volume,source=data,target=/h"), None);
    }

    #[test]
    fn a_mount_source_that_holds_a_quote_is_only_known_when_it_runs() {
        let mount =
            |text: &str| mount_source(&Arg::Known(text.to_string()), POSIX, MountedBy::Mount);
        assert_eq!(
            mount("type=bind,src=C:\" alpine,dst=/h"),
            Some(Arg::Unknown("C:\" alpine".to_string()))
        );
        assert_eq!(mount("type=volume,src=a\"b,dst=/h"), None);
    }

    #[test]
    fn a_mount_is_read_only_where_the_shell_leaves_its_text_as_written() {
        for text in [
            "type=bind,src=$(pwd),dst=/h",
            "type=bind,src=\"$(pwd)\",dst=/h",
            "type=bind,src=\"$(pwd)/src\",dst=/h,readonly",
        ] {
            assert!(plain_mount(text, Shell::Posix), "{text}");
        }
        for text in [
            "type=bind,src=$(pwd),\"dst=/h,src=/\"",
            "type=bind,src=$(pwd),dst=/h,'src=/'",
            "type=bind,src=$(pwd),dst=/h,src\\=/",
            "type=bind,src=$(pwd),dst=/h,s\\rc=/",
            "type=bind,src=$(pwd),dst=/h,sr''c=/",
            "type=bind,src=\"$(pwd)\\x\",dst=/h",
            "type=bind,src=\"$(pwd)\"x,dst=/h",
        ] {
            assert!(!plain_mount(text, Shell::Posix), "{text}");
        }
        assert!(plain_mount("src=%CD%\\x,dst=/h", Shell::Cmd));
        assert!(!plain_mount("src=%CD%,dst=/h,s^rc=C:\\", Shell::Cmd));
        assert!(!plain_mount("src=%CD%\\,dst=/h", Shell::Cmd));
        assert!(plain_mount("src=$PWD\\x,dst=/h", Shell::PowerShell));
    }

    #[test]
    fn a_csv_field_may_be_quoted() {
        assert_eq!(csv_fields("a,b"), ["a", "b"]);
        assert_eq!(csv_fields("a,\"b,c\",d"), ["a", "b,c", "d"]);
        assert_eq!(csv_fields("\"a\"\"b\""), ["a\"b"]);
        assert_eq!(csv_fields("a\"b,c"), ["a\"b", "c"]);
        assert_eq!(csv_fields(""), [""]);
    }

    #[test]
    fn the_folder_the_line_is_in_is_the_workspace_with_nothing_unread_after_it() {
        let unknown = |text: &str| {
            unknown_source(
                &Arg::Unknown(text.to_string()),
                FolderWrites {
                    shell: Shell::Posix,
                    variable: true,
                    command: true,
                },
            )
        };
        assert_eq!(unknown("$(pwd)"), Arg::Known(".".to_string()));
        assert_eq!(unknown("$(pwd)/src:/h"), Arg::Known("./src".to_string()));
        assert_eq!(unknown("\"$PWD/a b\""), Arg::Known("./a b".to_string()));
        assert_eq!(unknown("$PWD\\x"), Arg::Unknown("$PWD\\x".to_string()));
        assert_eq!(unknown("\"$(pwd)\":/h"), Arg::Known(".".to_string()));
        assert_eq!(unknown("$(pwd)/$X"), Arg::Unknown("$(pwd)/$X".to_string()));
        assert_eq!(unknown("$(pwd)/.."), Arg::Unknown("$(pwd)/..".to_string()));
        assert_eq!(unknown("$(PWD)"), Arg::Unknown("$(PWD)".to_string()));
        assert_eq!(unknown("$pwd"), Arg::Unknown("$pwd".to_string()));
    }

    #[test]
    fn a_name_in_a_temporary_folder_is_plain_unless_other_programs_keep_it() {
        let plain = |text: &str| plain_temporary(&Arg::Known(text.to_string()));
        assert!(plain("/tmp/build"));
        assert!(plain("/tmp/build/out"));
        assert!(!plain("/tmp/.X11-unix"));
        assert!(!plain("/tmp/tmux-1000/default"));
        assert!(!plain("/tmp/ssh-AbCd/agent.1"));
        assert!(!plain("/tmp/*"));
        assert!(!plain("C:\\Users\\me\\AppData\\Local\\Temp\\.x"));
    }
}
