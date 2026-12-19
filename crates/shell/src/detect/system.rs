//! The rules about the system.
//!
//! They cover disks, permissions, stopping it, and its settings: Windows,
//! services, scheduled jobs, accounts and the firewall.

mod handlers;

use milo_guards_core::reasons::{CHANGES_OWNER, CHANGES_PERMISSIONS, EVERYONE_CHANGES};

use super::{certutil_trusts, Checker};
use crate::unit::{has_switch, plain, Arg, OptionArgs, OptionSpec, Unit};
use crate::{Rule, Shell};
impl Checker<'_> {
    /// Judges disks, permissions, stopping the system and its settings.
    #[allow(clippy::too_many_lines, reason = "a table of programs, one arm each")]
    pub(super) fn judge_disks_permissions_and_power(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        match key {
            // Disks.
            key if DISK_TOOLS.contains(&key)
                || key.starts_with("mkfs")
                || key.starts_with("newfs") =>
            {
                self.judge_disk_tool(unit, key);
            }
            "format" if shell != Shell::Posix => {
                self.add_finding(
                    Rule::WipeDisk,
                    "formats a disk",
                    plain(args).first().copied(),
                );
            }
            "diskutil" => self.judge_diskutil(args),

            // Permissions.
            "chmod" => self.judge_chmod(unit),
            "chown" | "chgrp" => {
                let (_, targets) = owner_and_targets(args);
                self.judge_permission_change(unit, &targets, CHANGES_OWNER);
            }
            "icacls" | "cacls" => self.judge_icacls(unit),
            "takeown" => {
                if let Some(target) = takeown_target(args) {
                    self.judge_permission_change(unit, &[&target], "takes ownership of");
                }
            }
            "set-acl" => self.judge_set_acl(unit),

            // Stopping the system.
            "kill" if shell == Shell::Posix => self.judge_kill(args),
            "killall5" => self.add_finding(Rule::StopSystem, "stops every process", None),
            "killall" => self.judge_killall(args),
            "pkill" => self.judge_pkill(args),
            "taskkill" => self.judge_taskkill(args),
            "tskill" => self.judge_tskill(args, shell),
            "stop-process" => self.judge_stop_process(unit),
            "invoke-cimmethod" | "invoke-wmimethod" => self.judge_wmi_method(args),
            "shutdown" | "reboot" | "halt" | "poweroff" | "stop-computer" | "restart-computer" => {
                self.judge_shutdown(unit);
            }
            "systemctl" => self.judge_systemctl_power(unit),
            "init" | "telinit" => self.judge_init_runlevel(unit),
            "launchctl" => {
                if args.first().and_then(Arg::known) == Some("reboot") {
                    self.add_finding(
                        Rule::StopSystem,
                        "shuts the computer down or restarts it",
                        None,
                    );
                }
            }

            // System settings. A dynamic command word may be any of them.
            "reg" => self.judge_reg(unit),
            "bcdedit" => self.judge_bcdedit(unit),
            "vssadmin" | "wbadmin" | "wmic" => self.judge_recovery_tools(unit, key),
            "net" | "net1" => self.judge_net(unit),
            "netsh" => self.judge_netsh(unit),
            // In PowerShell `sc` is `Set-Content`, so the key is the program
            // only for `sc.exe`.
            "sc" => self.judge_sc(unit),
            // A service runs its program whenever the system starts.
            "new-service" if shell == Shell::PowerShell => {
                self.add_finding(Rule::SystemSettings, "creates a system service", None);
            }
            // `/w` overwrites the free space of the volume the folder it
            // names is on.
            "cipher" => self.judge_cipher(unit),
            "setx" if has_switch(args, "m") || args.iter().any(is_dash_m) => {
                self.add_finding(
                    Rule::SystemSettings,
                    "changes environment variables for every user",
                    None,
                );
            }
            // Any other `setx` but its help writes a variable of
            // `HKCU\Environment`, as `reg add` does, and every later session
            // starts with it. Its help is `setx` alone, `setx /?`, `-?`, and
            // Git Bash's `//?`. The `/F` and `/K` forms write too. Every
            // argument is a help switch, or it is not help.
            "setx" if !args.iter().all(|arg| is_setx_help(arg, shell)) => {
                self.add_finding(
                    Rule::SystemSettings,
                    "changes environment variables of the user's later sessions",
                    None,
                );
            }
            "set-executionpolicy" => {
                self.add_finding(
                    Rule::SystemSettings,
                    "changes which scripts PowerShell runs",
                    None,
                );
            }
            "set-mppreference" | "add-mppreference" => {
                self.add_finding(Rule::SystemSettings, "changes antivirus settings", None);
            }
            "schtasks" if shell != Shell::Posix => self.judge_schtasks(unit),
            // `-addstore root x.cer` makes the system trust the certificate.
            "certutil" if certutil_trusts(args) => {
                self.add_finding(
                    Rule::SystemSettings,
                    "changes the certificates the system trusts",
                    None,
                );
            }
            // A task runs its action later, as `schtasks /create` does.
            "register-scheduledtask" if shell == Shell::PowerShell => {
                self.add_finding(Rule::SystemSettings, "creates a scheduled task", None);
            }
            "set-scheduledtask" if shell == Shell::PowerShell => {
                self.add_finding(Rule::SystemSettings, "changes a scheduled task", None);
            }
            // A scheduled job is a task too, which runs its block later.
            "register-scheduledjob" if shell == Shell::PowerShell => {
                self.add_finding(Rule::SystemSettings, "creates a scheduled job", None);
            }
            "set-scheduledjob" if shell == Shell::PowerShell => {
                self.add_finding(Rule::SystemSettings, "changes a scheduled job", None);
            }
            "forfiles" if shell != Shell::Posix && has_switch(args, "c") => {
                self.add_finding(Rule::Unknown, "runs a command for each matched file", None);
            }
            "set-netfirewallprofile"
            | "set-netfirewallrule"
            | "disable-netfirewallrule"
            | "remove-netfirewallrule"
            | "new-netfirewallrule" => {
                self.add_finding(Rule::SystemSettings, "changes the firewall", None);
            }
            "add-localgroupmember"
            | "remove-localgroupmember"
            | "new-localuser"
            | "remove-localuser"
            | "set-localuser"
            | "enable-localuser" => self.judge_local_group_member(unit),
            "crontab" => self.judge_crontab(unit),
            _ => {}
        }
    }

    fn judge_chmod(&mut self, unit: &Unit) {
        let (mode, targets) = owner_and_targets(&unit.args);
        let everyone = mode.and_then(Arg::known).is_some_and(|mode| {
            matches!(mode, "777" | "0777" | "666" | "0666" | "a=rwx" | "o=rwx")
                || mode.split(',').any(|clause| {
                    clause.contains('+')
                        && (clause.starts_with('a') || clause.starts_with('o'))
                        && clause.contains('w')
                })
        });
        if everyone {
            for target in &targets {
                self.add_finding(Rule::Permissions, EVERYONE_CHANGES, Some(target));
            }
        }
        self.judge_permission_change(unit, &targets, CHANGES_PERMISSIONS);
    }

    /// Judges `kill [-s SIG | -n SIG | -SIG] [--] ID...`.
    ///
    /// A signal to process 0 goes to every process in the caller's own group,
    /// the program that ran the line included. One to a negative id goes to a
    /// whole group (`-1`: every process). A dynamic id may be any of them, so
    /// it is judged the same way.
    ///
    /// These are everyday work:
    ///
    /// - a job (`%1`)
    /// - an ordinary process
    /// - a line that is plainly signal 0, which sends nothing (`kill -0 $pid`
    ///   asks whether a process is there)
    fn judge_kill(&mut self, args: &[Arg]) {
        // The `kill` program reorders its words and reads a signal option
        // after an id. So how a line is read is not modelled. It is signal 0
        // only in the one plain shape below, and every other line is judged
        // by its ids.
        if is_plain_signal_zero(args) {
            return;
        }
        let Some(rest) = kill_ids(args) else {
            return;
        };
        for arg in rest {
            match arg.known() {
                // A job.
                Some(text) if text.starts_with('%') => {}
                Some(text) => match process_id(text) {
                    Some(Id::Process(1)) => {
                        self.add_finding(
                            Rule::StopSystem,
                            "stops the system's first process",
                            None,
                        );
                    }
                    Some(Id::Process(_)) => {}
                    Some(Id::Own) => self.add_finding(
                        Rule::StopSystem,
                        "stops every process in its own group",
                        Some(arg),
                    ),
                    Some(Id::All) => {
                        self.add_finding(Rule::StopSystem, "stops every process", None);
                    }
                    Some(Id::Group) => {
                        self.add_finding(
                            Rule::StopSystem,
                            "stops a whole process group",
                            Some(arg),
                        );
                    }
                    Some(Id::Unreadable) => self.add_finding(
                        Rule::StopUnknown,
                        "may stop a whole process group",
                        Some(arg),
                    ),
                    // A word, which `kill` refuses; a pattern may expand to
                    // an id.
                    None if text.contains(['*', '?', '[', '{']) => self.add_finding(
                        Rule::StopUnknown,
                        "may stop a whole process group",
                        Some(arg),
                    ),
                    None => {}
                },
                None if is_positive_expansion(arg.text()) => {}
                None => self.add_finding(
                    Rule::StopUnknown,
                    "may stop a whole process group",
                    Some(arg),
                ),
            }
        }
    }

    fn judge_diskutil(&mut self, args: &[Arg]) {
        let words = lower_words(args);
        let sub = words.first().map(String::as_str).unwrap_or_default();
        let wipes = sub.starts_with("erase")
            || matches!(
                sub,
                "zerodisk"
                    | "randomdisk"
                    | "secureerase"
                    | "partitiondisk"
                    | "reformat"
                    | "splitpartition"
                    | "mergepartitions"
            )
            || (sub == "apfs"
                && words.get(1).is_some_and(|action| {
                    matches!(
                        action.as_str(),
                        "deletecontainer" | "deletevolume" | "erasevolume"
                    )
                }));
        if wipes {
            self.add_finding(Rule::WipeDisk, "formats or repartitions a disk", None);
        }
    }
}

/// What a program that overwrites a disk's free space does.
///
/// Such programs are `cipher /w` and `sdelete -z`.
pub(super) const FREE_SPACE: &str = "wipes the free space of a disk";

/// Programs that format, repartition or wipe a disk whenever they change
/// anything.
const DISK_TOOLS: [&str; 15] = [
    "mke2fs",
    "mkswap",
    "wipefs",
    "fdisk",
    "sfdisk",
    "gdisk",
    "sgdisk",
    "cfdisk",
    "parted",
    "blkdiscard",
    "diskpart",
    "format-volume",
    "clear-disk",
    "initialize-disk",
    "remove-partition",
];

/// Returns whether a signal is 0, which sends nothing.
fn is_signal_zero(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b == b'0')
}

/// Returns whether a `kill` line is plainly signal 0, which sends nothing.
///
/// The first word after `kill` is exactly `-0`, `-s 0`, `-n 0` or
/// `--signal=0`. Every word after it is one of these:
/// - a literal positive decimal id;
/// - a job (`%1`);
/// - `$!`, `$$` or `$PPID`;
/// - a plain variable (`$pid`, `"$pid"`).
///
/// No other option, no `--`, no brace list, wildcard or substitution, and no
/// dash anywhere else is read. The `kill` program reorders its words and
/// reads a signal option after an id. So any other line is judged by its
/// ids.
fn is_plain_signal_zero(args: &[Arg]) -> bool {
    let after = match args.first().and_then(Arg::known) {
        Some("-0" | "--signal=0") => 1,
        Some("-s" | "-n") if args.get(1).and_then(Arg::known) == Some("0") => 2,
        _ => return false,
    };
    args[after..].iter().all(|arg| match arg.known() {
        Some(text) => is_plain_id(text),
        None => is_plain_variable(arg.text()),
    })
}

/// Returns whether `text` is a literal positive decimal id or a job such as `%1`.
fn is_plain_id(text: &str) -> bool {
    match text.strip_prefix('%') {
        Some(job) => {
            !job.is_empty()
                && job
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'%' | b'+' | b'_'))
        }
        None => {
            text.bytes().all(|b| b.is_ascii_digit())
                && matches!(process_id(text), Some(Id::Process(_)))
        }
    }
}

/// Returns whether `text` is `$!`, `$$` or a plain variable such as `$pid`.
///
/// It may be quoted or not.
fn is_plain_variable(text: &str) -> bool {
    let text = text.trim_matches(['"', '\'']);
    if is_positive_expansion(text) {
        return true;
    }
    let name = text
        .strip_prefix("${")
        .and_then(|name| name.strip_suffix('}'))
        .or_else(|| text.strip_prefix('$'));
    name.is_some_and(|name| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

/// What a process id of `kill` stands for.
#[derive(Debug, PartialEq, Eq)]
enum Id {
    /// An ordinary process, or the first (`1`).
    Process(u32),
    /// 0: every process in the caller's own group.
    Own,
    /// -1: every process.
    All,
    /// Another negative id: a whole group.
    Group,
    /// A number `kill` may take as 0 or a negative id.
    ///
    /// Past what a process id holds, it wraps.
    Unreadable,
}

/// Returns the process id `text` is, when it is a number as `kill` reads one.
///
/// Blanks around it and a sign are allowed, and leading zeros are not octal.
fn process_id(text: &str) -> Option<Id> {
    let text = text.trim();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let Ok(number) = digits
        .trim_start_matches('0')
        .parse::<u32>()
        .or_else(|error| {
            // All zeros is the number 0; anything else that does not fit is long.
            if digits.bytes().all(|b| b == b'0') {
                Ok(0)
            } else {
                Err(error)
            }
        })
    else {
        return Some(Id::Unreadable);
    };
    Some(match (negative, number) {
        (_, 0) => Id::Own,
        (_, number) if number > i32::MAX as u32 => Id::Unreadable,
        (true, 1) => Id::All,
        (true, _) => Id::Group,
        (false, number) => Id::Process(number),
    })
}

/// Returns whether a dynamic id is always a process.
///
/// `$!` (the last background job) and `$$` are, quoted or not. The id `$PPID`
/// is not: it is the program that ran the line, usually the caller itself.
fn is_positive_expansion(text: &str) -> bool {
    let text = text.trim_matches(['"', '\'']);
    matches!(text, "$!" | "$$" | "${!}" | "${$}")
}

/// Returns the operands of `chmod` or `chown`: the mode or owner first, the files after.
///
/// Their options are a few letters (`-R`, `-f`, `-v`); a mode like `-x` is the
/// mode, not an option.
fn owner_and_targets(args: &[Arg]) -> (Option<&Arg>, Vec<&Arg>) {
    // `--reference=FILE` stands for the mode or owner: every operand is a
    // target.
    if args.iter().any(|arg| {
        arg.known()
            .is_some_and(|text| text.starts_with("--reference"))
    }) {
        let mut targets = Vec::new();
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            match arg.known() {
                Some("--reference") => {
                    iter.next();
                }
                Some(text) if text.len() > 1 && text.starts_with('-') => {}
                _ => targets.push(arg),
            }
        }
        return (None, targets);
    }
    let mut iter = args.iter().skip_while(|arg| {
        arg.known().is_some_and(|text| {
            text.starts_with("--")
                || (text.len() > 1
                    && text.starts_with('-')
                    && text[1..].chars().all(|c| "RfvchHLPEi".contains(c)))
        })
    });
    let first = iter.next();
    (first, iter.collect())
}

/// Returns the known arguments in lower case.
fn lower_words(args: &[Arg]) -> Vec<String> {
    args.iter()
        .filter_map(Arg::known)
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Returns whether `arg` is `-m`, in any case.
///
/// `setx` reads a dash for a slash, and `-m` is its `/M`, for every user.
/// `has_switch` reads slashes only.
fn is_dash_m(arg: &Arg) -> bool {
    arg.known()
        .is_some_and(|text| text.eq_ignore_ascii_case("-m"))
}

/// Returns whether `arg` asks `setx` for its help.
///
/// It does with `/?` or `-?`. In a POSIX shell it also does with `//?`, which Git Bash
/// passes on as `/?`.
fn is_setx_help(arg: &Arg, shell: Shell) -> bool {
    match arg.known() {
        Some("/?" | "-?") => true,
        Some("//?") => shell == Shell::Posix,
        _ => false,
    }
}

/// Returns the file `takeown` takes ownership of.
///
/// It is the argument right after its first `/f` or `/F`.
///
/// Its switches are read whole and `--` does not end them.
fn takeown_target(args: &[Arg]) -> Option<Arg> {
    let spec = OptionSpec::new()
        .words(&["/f", "/F"])
        .unbundled()
        .past_dashes();
    OptionArgs::read(args, spec).first_word_value(&["/f", "/F"])
}

/// Returns the words of a `kill` line after its options: the ids it signals.
///
/// `None` for a line that only lists signals (`kill -l`, `kill --list`).
fn kill_ids(args: &[Arg]) -> Option<&[Arg]> {
    let mut rest = args;
    // The options are read as the shell's own loop reads them. `-s SIG`,
    // `-n SIG`, `-sNAME` and `-nNUM` count at any point. A bare `-SIG`
    // counts while no signal is named yet. A later bare one, `--`, or any
    // other word ends them.
    let mut named = false;
    while let Some(text) = rest.first().and_then(Arg::known) {
        let mut used = 1;
        if matches!(text, "-s" | "-n") {
            used = 2;
        } else if text == "--" || text.len() < 2 || !text.starts_with('-') {
            break;
        } else if text.starts_with("--") {
            // `--list` names signals, but only as the first word; later
            // it is read like any other long option. A long option has
            // its value, a name or a number, which is not taken as an id
            // either way.
            if text == "--list" && rest.len() == args.len() {
                return None;
            }
            rest = &rest[1..];
            break;
        } else {
            let name = &text[1..];
            // The listing options count only as the first word; later
            // they are words the shell skips, and the ids are judged.
            if matches!(name, "l" | "L") {
                if rest.len() == args.len() {
                    return None;
                }
                break;
            }
            let attached = name.starts_with('s')
                || (name.starts_with('n') && name[1..].starts_with(|c: char| c.is_ascii_digit()));
            if !attached {
                // `-sNAME`, `-nNUM` are signals; anything else is a bare
                // one.
                // A bare signal once one is named, or a number past the
                // last signal, is not one: an id.
                let past_signals = name.bytes().all(|b| b.is_ascii_digit())
                    && !is_signal_zero(name)
                    && name
                        .trim_start_matches('0')
                        .parse::<u8>()
                        .map_or(true, |number| number > 64);
                if named || past_signals {
                    break;
                }
            }
        }
        named = true;
        rest = rest.get(used..).unwrap_or_default();
    }
    if rest.first().and_then(Arg::known) == Some("--") {
        rest = &rest[1..];
    }
    Some(rest)
}
