//! The units, labels and init scripts that protect the machine.
//!
//! It also decides what stops or disables a service.

use crate::detect::processes::unit_pattern_matches;

/// Units that protect the machine: stopping one turns protection off, as
/// disabling the firewall does.
///
/// The firewalls, the mandatory access control and audit daemons, and the
/// common antivirus and endpoint daemons, with the names their units have on
/// the usual distributions and BSDs.
pub(super) const PROTECTORS: [&str; 22] = [
    "firewalld",
    "ufw",
    "nftables",
    "iptables",
    "ip6tables",
    "netfilter-persistent",
    "pf",
    "ipfw",
    "apparmor",
    "auditd",
    "fail2ban",
    "clamav-daemon",
    "clamav-freshclam",
    "clamav-clamd",
    "clamd",
    "freshclam",
    "mdatp",
    "falcon-sensor",
    "sentinelone",
    "osqueryd",
    "wazuh-agent",
    "ossec",
];

/// The units that hold every system service.
///
/// The root slice holds all units. `system.slice` holds the system's
/// services, the ones that protect the machine among them. Stopping one stops
/// them all.
pub(super) const SYSTEM_SLICES: [&str; 2] = ["-.slice", "system.slice"];

/// The units the users' sessions, the virtual machines and containers, and
/// systemd itself run in.
///
/// Each kind of instance has a stand-in that a pattern is tested against
/// (`user-0.slice`, `user@0.service`, `session-1.scope`). Stopping one ends
/// what runs in it.
pub(super) const SESSION_UNITS: [&str; 7] = [
    "user.slice",
    "machine.slice",
    "init.scope",
    "user-0.slice",
    "user@0.service",
    "session-1.scope",
    "machine-0.scope",
];

/// The launchd labels of the daemons that protect a Mac.
///
/// They are the application firewall, the audit daemon, Gatekeeper's policy
/// daemon, `XProtect`, Endpoint Security, and the common endpoint agents. A
/// label is one of them, or starts with one and a dot
/// (`com.apple.XProtect.daemon.scan`,
/// `com.apple.XprotectFramework.PluginService`).
const PROTECTING_LABELS: [&str; 10] = [
    "com.apple.alf",
    "com.apple.auditd",
    "com.apple.syspolicyd",
    "com.apple.xprotect",
    "com.apple.xprotectframework",
    "com.apple.endpointsecurity",
    "com.crowdstrike",
    "com.microsoft.wdav",
    "com.sentinelone",
    "at.obdev.littlesnitchd",
];

/// The folders init scripts are run from.
///
/// They are System V's (`/etc/init.d/ufw stop`), Red Hat's older one, and the
/// BSDs'.
pub(super) const INIT_FOLDERS: [&str; 4] = [
    "etc/init.d",
    "etc/rc.d/init.d",
    "etc/rc.d",
    "usr/local/etc/rc.d",
];

/// Returns whether `text` is a path to an init script (`/etc/init.d/ufw`).
///
/// A shell runs such a script as the program it is (see
/// [`Checker::judge_init_script`]).
pub(crate) fn is_init_script(text: &str) -> bool {
    let below = text.trim_start_matches('/');
    text.starts_with('/')
        && INIT_FOLDERS.iter().any(|folder| {
            below
                .strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with('/'))
        })
}

/// Returns whether `folder`, a path below the root, is one of System V's runlevel folders.
///
/// Their links run the init scripts as the system enters or leaves a runlevel.
/// They are `etc/rc0.d` to `etc/rc6.d` and `etc/rcS.d`, and the same under Red
/// Hat's `etc/rc.d`.
pub(super) fn is_runlevel_folder(folder: &str) -> bool {
    let lower = folder.to_ascii_lowercase();
    let level = lower
        .strip_prefix("etc/rc.d/")
        .or_else(|| lower.strip_prefix("etc/"))
        .and_then(|rest| rest.strip_prefix("rc"))
        .and_then(|rest| rest.strip_suffix(".d"));
    matches!(level, Some("0" | "1" | "2" | "3" | "4" | "5" | "6" | "s"))
}

/// Returns the service a link of a runlevel folder runs.
///
/// It is the link's name without the `S` (start) or `K` (kill) and the number
/// that order it. So `K01ssh` is `ssh`.
pub(super) fn linked_name(name: &str) -> &str {
    name.strip_prefix(['S', 'K', 's', 'k'])
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        .map(|rest| rest.trim_start_matches(|c: char| c.is_ascii_digit()))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(name)
}

/// Returns whether an init script action stops the service or takes its protection down.
///
/// The action is one of an init script, `service`, `invoke-rc.d` or
/// `rc-service`. It does with `stop` and the BSD spellings of it. It also
/// does with the actions of the firewall and `AppArmor` scripts that empty
/// the rules or unload the profiles.
pub(super) fn stops(action: &str) -> bool {
    matches!(
        action.to_ascii_lowercase().as_str(),
        "stop"
            | "onestop"
            | "forcestop"
            | "faststop"
            | "quietstop"
            | "force-stop"
            | "kill"
            | "flush"
            | "teardown"
    )
}

/// Returns whether a `service` or init script action takes the service out of boot.
///
/// These are FreeBSD's `disable` and `delete`, alone or after a prefix
/// `rc.subr` reads (`one`, `force`, `fast`, `quiet`). They write `rc.conf`
/// as `sysrc NAME_enable=NO` and `sysrc -x NAME_enable` do.
pub(super) fn disables(action: &str) -> bool {
    let lower = action.to_ascii_lowercase();
    let verb = ["one", "force", "fast", "quiet"]
        .iter()
        .find_map(|prefix| lower.strip_prefix(prefix))
        .unwrap_or(&lower);
    matches!(verb, "disable" | "delete")
}

/// Returns whether a command of runit's `sv` takes the service down.
///
/// `sv` reads most commands by their first letter:
/// - `d` (down);
/// - `x` and `e` (exit);
/// - `p` (pause, which freezes it);
/// - `D`, `X` and `E`, the same, killing it if it does not stop.
///
/// `stop`, `shutdown`, `force-stop` and `force-shutdown` are its spelled-out
/// ones.
pub(super) fn sv_stops(command: &str) -> bool {
    matches!(
        command,
        "stop" | "shutdown" | "force-stop" | "force-shutdown"
    ) || command.starts_with(['d', 'D', 'x', 'X', 'e', 'E', 'p'])
}

/// Returns whether a launchd label or target (`system/com.apple.alf`) names a daemon that protects
/// the machine.
pub(super) fn is_protecting_label(target: &str) -> bool {
    let label = target
        .rsplit('/')
        .next()
        .unwrap_or(target)
        .to_ascii_lowercase();
    PROTECTING_LABELS.iter().any(|known| {
        label
            .strip_prefix(known)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    })
}

/// Returns whether a `systemctl` target is one the system boots into for everyday work.
///
/// Those are the graphical and the multi-user one, and the System V runlevels
/// that are their aliases (`runlevel2` to `runlevel4` are multi-user,
/// `runlevel5` graphical).
pub(super) fn is_everyday_target(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let target = lower.strip_suffix(".target").unwrap_or(&lower);
    matches!(
        target,
        "graphical" | "multi-user" | "runlevel2" | "runlevel3" | "runlevel4" | "runlevel5"
    )
}

/// Returns whether a `systemctl` target shuts down, restarts or leaves only a rescue shell.
///
/// `systemctl poweroff` and `rescue` do so. The System V runlevels that are
/// their aliases count too (`runlevel0` is poweroff, `runlevel1` rescue,
/// `runlevel6` reboot).
pub(super) fn is_stopping_target(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let target = lower.strip_suffix(".target").unwrap_or(&lower);
    matches!(
        target,
        "poweroff"
            | "reboot"
            | "halt"
            | "kexec"
            | "rescue"
            | "emergency"
            | "soft-reboot"
            | "shutdown"
            | "exit"
            | "final"
            | "runlevel0"
            | "runlevel1"
            | "runlevel6"
    )
}

/// Returns whether a unit name is a pattern or holds a brace list.
///
/// `systemctl` matches a pattern against the loaded units. The shell expands
/// a brace list to several names (`{ufw,nginx}`).
pub(super) fn is_pattern(name: &str) -> bool {
    name.contains(['*', '?', '[', '{'])
}

/// Returns a unit's name without its `.service` suffix and its instance (`clamd@scan`).
///
/// For a runit service it is the name without its folder (`/etc/service/ufw`).
pub(super) fn unit_name(name: &str) -> &str {
    let name = name.trim_end_matches('/');
    let name = name.rsplit('/').next().unwrap_or(name);
    let name = name.strip_suffix(".service").unwrap_or(name);
    name.split('@').next().unwrap_or(name)
}

/// Returns whether `name` is one of the units that protect the machine.
pub(super) fn protects(name: &str) -> bool {
    PROTECTORS.contains(&unit_name(&name.to_ascii_lowercase()))
}

/// Returns whether `name`, a unit as written, is a slice that holds every system service.
///
/// See [`SYSTEM_SLICES`].
pub(super) fn holds_system(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SYSTEM_SLICES.contains(&lower.as_str())
}

/// Returns whether the unit `name` is one that sessions, machines or systemd run in.
///
/// That covers the users' sessions, the virtual machines and containers,
/// and systemd itself (see [`SESSION_UNITS`]). `name` is as written. Such
/// units are:
/// - `user.slice`, and a user's slice (`user-1000.slice`);
/// - a user's manager (`user@1000.service`, `user@1000`);
/// - a session (`session-3.scope`);
/// - a machine's scope;
/// - `init.scope`.
pub(super) fn holds_sessions(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let instance = |start: &str, end: &str| {
        lower
            .strip_prefix(start)
            .and_then(|rest| rest.strip_suffix(end))
            .is_some_and(|rest| !rest.is_empty())
    };
    matches!(
        lower.as_str(),
        "user.slice" | "machine.slice" | "init.scope"
    ) || instance("user-", ".slice")
        || instance("session-", ".scope")
        || instance("machine-", ".scope")
        || lower.strip_prefix("user@").is_some_and(|rest| {
            let id = rest.strip_suffix(".service").unwrap_or(rest);
            !id.is_empty() && !id.contains('.')
        })
}

/// Returns whether `name` is one of the units that protect the machine.
///
/// A pattern that may match one counts too.
pub(super) fn may_protect(name: &str) -> bool {
    if is_pattern(name) {
        unit_pattern_matches(name, &PROTECTORS)
    } else {
        protects(name)
    }
}
