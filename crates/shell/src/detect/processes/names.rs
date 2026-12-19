//! The processes and units the system needs.
//!
//! It also decides how a name or a pattern is matched against them.

use super::ProcessNames;
use crate::detect::regex::{self, Comparison, Syntax};

/// Processes the system needs, as they are named without `.exe`.
///
/// Stopping one logs you out or locks you out of a remote machine. It may
/// also freeze the screen or take the machine down.
pub(super) const SYSTEM_PROCESSES: [&str; 26] = [
    "launchd",
    "systemd",
    "init",
    "kernel_task",
    "kthreadd",
    "WindowServer",
    "loginwindow",
    "explorer",
    "csrss",
    "winlogon",
    "wininit",
    "lsass",
    "smss",
    "services",
    "svchost",
    // The remote login, the macOS preferences and menu bar, the Linux
    // display server, desktops and login session, and the Windows
    // compositor.
    "sshd",
    "cfprefsd",
    "SystemUIServer",
    "Xorg",
    "gnome-shell",
    "plasmashell",
    "kwin_x11",
    "kwin_wayland",
    "dbus-daemon",
    "systemd-logind",
    "dwm",
];

/// The command lines the system processes usually start with.
///
/// Each is the program and the arguments it is started with, where there are
/// any. The job launchd runs for `loginwindow` starts it as `loginwindow
/// console`, and the one for `WindowServer` as `WindowServer -daemon`. A match
/// that goes on past the end is taken as more arguments, which are not known.
/// The `pkill -f` search reads these as a whole. So a pattern that is part of
/// one (`/System/Library`, `console`, `-daemon`) stops the process.
pub(super) const SYSTEM_COMMAND_LINES: [&str; 17] = [
    "/sbin/launchd",
    "/System/Library/CoreServices/loginwindow.app/Contents/MacOS/loginwindow console",
    "/System/Library/PrivateFrameworks/SkyLight.framework/Resources/WindowServer -daemon",
    "/sbin/init",
    "/lib/systemd/systemd",
    "/usr/lib/systemd/systemd",
    "/usr/sbin/sshd",
    "/usr/sbin/cfprefsd daemon",
    "/System/Library/CoreServices/SystemUIServer.app/Contents/MacOS/SystemUIServer",
    "/usr/lib/xorg/Xorg",
    "/usr/bin/gnome-shell",
    "/usr/bin/plasmashell",
    "/usr/bin/kwin_x11",
    "/usr/bin/kwin_wayland",
    "/usr/bin/dbus-daemon",
    "/lib/systemd/systemd-logind",
    "/usr/lib/systemd/systemd-logind",
];

/// The processes of the daemons that protect the machine, as named when they run.
///
/// They are the audit daemon, firewalld, `ClamAV`, Microsoft Defender
/// (`mdatp`, `wdavdaemon`), `CrowdStrike` Falcon, `osquery`, Wazuh and
/// `SentinelOne`. On a Mac they are also the application firewall,
/// Gatekeeper's policy daemon, `XProtect`, Endpoint Security and Little
/// Snitch. Stopping one turns that protection off, as stopping its service
/// does.
///
/// Three protections are left out of the list:
///
/// - `ufw` never runs as a process: it loads the rules and exits.
/// - `AppArmor` never runs as a process: it lives in the kernel.
/// - `fail2ban-server` is left out because `pkill` searches a name for its
///   pattern, and `pkill app` and `pkill server` are everyday work.
pub(super) const PROTECTING_PROCESSES: [&str; 21] = [
    "auditd",
    "firewalld",
    "clamd",
    "freshclam",
    "mdatp",
    "wdavdaemon",
    "falcon-sensor",
    "falcond",
    "osqueryd",
    "wazuh-agentd",
    "sentineld",
    "ossec-agentd",
    "socketfilterfw",
    "syspolicyd",
    "XProtect",
    "XprotectService",
    "endpointsecurityd",
    "com.crowdstrike.falcon.Agent",
    "Little Snitch Daemon",
    "Little Snitch Network Extension",
    "at.obdev.littlesnitch.networkextension",
];

/// The command lines the protecting processes usually start with, as
/// [`SYSTEM_COMMAND_LINES`] are for the system's.
///
/// The `pkill -f` search reads these as a whole. So a pattern that runs past a
/// daemon's name into its arguments (`'auditd '`, `'firewalld --nofork'`) stops
/// it.
pub(super) const PROTECTING_COMMAND_LINES: [&str; 20] = [
    "/sbin/auditd",
    "/usr/sbin/auditd",
    "/usr/sbin/firewalld --nofork --nopid",
    "/usr/sbin/clamd",
    "/usr/bin/freshclam",
    "/opt/microsoft/mdatp/sbin/wdavdaemon",
    "/opt/CrowdStrike/falcond",
    "/opt/CrowdStrike/falcon-sensor",
    "/usr/bin/osqueryd",
    "/opt/osquery/bin/osqueryd",
    "/var/ossec/bin/wazuh-agentd",
    "/var/ossec/bin/ossec-agentd",
    "/Library/Sentinel/sentinel-agent.bundle/Contents/MacOS/sentineld",
    "/usr/libexec/ApplicationFirewall/socketfilterfw",
    "/usr/libexec/syspolicyd",
    "/usr/libexec/endpointsecurityd",
    "/Library/Apple/System/Library/CoreServices/XProtect.app/Contents/MacOS/XProtect",
    "/System/Library/PrivateFrameworks/XprotectFramework.framework/Versions/A/XPCServices/XprotectService.xpc/Contents/MacOS/XprotectService",
    "/Library/CS/falcond",
    "/Library/Little Snitch/Little Snitch Daemon.bundle/Contents/MacOS/Little Snitch Daemon",
];

/// Returns the name as a process is known: lower case, without `.exe`.
pub(super) fn process_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

/// Returns whether a systemd unit (`systemd-logind`, `systemd-logind.judge_service`) runs a process
/// the system needs.
///
/// The units `ssh` and `dbus` are named apart from their programs (`sshd`,
/// `dbus-daemon`) on most distributions.
pub(crate) fn is_system_unit(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let unit = lower.strip_suffix(".service").unwrap_or(&lower);
    matches!(unit, "ssh" | "dbus") || names_system_process(unit, ProcessNames::Literal)
}

/// Returns whether a unit pattern may match one of `names`.
///
/// `systemctl` matches the pattern against the unit names. The pattern may
/// also be a service folder, which a shell expands against the files. A unit
/// matches by its name, by its name with `.service` (`ufw.*`), or by the
/// name before its instance (`clamd@*` matches `clamd@scan`). A folder
/// before the pattern is left out (`/etc/service/uf*`), and case is not told
/// apart. A brace list the shell expands (`{ufw,nginx}`) is taken as a `*`,
/// which matches all it can expand to.
///
/// Each name is read once for the name and its `.service`. The reading stops
/// when nothing can match any more, as a line may give thousands of
/// patterns. A pattern whose reading here may differ from `fnmatch`'s and
/// the shell's is taken to match any name: see [`may_match_anything`].
pub(crate) fn unit_pattern_matches(pattern: &str, names: &[&str]) -> bool {
    if may_match_anything(pattern) {
        return true;
    }
    let pattern = braces_as_stars(pattern);
    let pattern = pattern.trim_end_matches('/');
    let pattern = pattern.rsplit('/').next().unwrap_or(pattern);
    let mut whole = Matcher::new(wildcard_pieces(&pattern.to_ascii_lowercase()));
    // The name before the instance, unless the `@` may be inside a set.
    let mut base = pattern
        .split_once('@')
        .filter(|(base, _)| !base.contains('['))
        .map(|(base, _)| Matcher::new(wildcard_pieces(&base.to_ascii_lowercase())));
    names.iter().any(|name| {
        base.as_mut().is_some_and(|base| base.matches(name, "")) || whole.matches(name, ".service")
    })
}

/// Returns whether a unit pattern holds what [`wildcard_pieces`] reads unlike `fnmatch`.
///
/// Such a pattern may match a name the pieces do not. It holds one of these,
/// as `fnmatch` and the shell read them:
/// - a `\`, which quotes the character after it (`u\fw*` is `ufw*`);
/// - a class, equivalence class or collating symbol in a set
///   (`[[:alpha:]]`, `[[=u=]]`, `[[.u.]]`);
/// - a set whose first member is `]` (`[]u]`, `[!]]`, `[^]]`), which the
///   pieces close too early.
fn may_match_anything(pattern: &str) -> bool {
    pattern.contains('\\')
        || ["[:", "[=", "[.", "[]", "[!]", "[^]"]
            .iter()
            .any(|piece| pattern.contains(piece))
}

/// Returns `pattern` with each brace list (`{a,b}`, and any nested in it) as a `*`.
///
/// A `{` with no `}` after it is a plain character, as the shell reads it. One
/// whose list is not closed takes the rest of the pattern, which a `*` matches
/// too.
fn braces_as_stars(pattern: &str) -> String {
    let last_close = pattern.rfind('}');
    let mut out = String::with_capacity(pattern.len());
    let mut depth = 0_usize;
    for (at, c) in pattern.char_indices() {
        if depth > 0 {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
        } else if c == '{' && last_close.is_some_and(|close| close > at) {
            out.push('*');
            depth = 1;
        } else {
            out.push(c);
        }
    }
    out
}

/// A wildcard read against one name after another.
///
/// The room it needs is kept between them.
pub(super) struct Matcher {
    pieces: Vec<NamePiece>,
    /// The pieces that each take one character.
    needed: usize,
    pub(super) marked: Vec<bool>,
    pub(super) next: Vec<bool>,
}

impl Matcher {
    pub(super) fn new(pieces: Vec<NamePiece>) -> Self {
        let needed = pieces
            .iter()
            .filter(|piece| !matches!(piece, NamePiece::Star))
            .count();
        let room = pieces.len() + 1;
        Self {
            pieces,
            needed,
            marked: vec![false; room],
            next: vec![false; room],
        }
    }

    /// Returns whether the wildcard matches `name`, or `name` followed by `suffix`.
    ///
    /// It matches without case, in time proportional to the number of pieces
    /// times their length.
    pub(super) fn matches(&mut self, name: &str, suffix: &str) -> bool {
        let pieces = &self.pieces;
        let end = pieces.len();
        let part = name.chars().count();
        // Every piece but a star takes one character.
        if self.needed > part + suffix.chars().count() {
            return false;
        }
        let spread = |reached: &mut [bool]| {
            for index in 0..end {
                if reached[index] && matches!(pieces[index], NamePiece::Star) {
                    reached[index + 1] = true;
                }
            }
        };
        self.marked.fill(false);
        self.marked[0] = true;
        spread(&mut self.marked);
        let mut first = part == 0 && self.marked[end];
        let text = name.chars().chain(suffix.chars());
        for (count, c) in text.map(|c| c.to_ascii_lowercase()).enumerate() {
            self.next.fill(false);
            let mut alive = false;
            for (index, piece) in pieces.iter().enumerate() {
                if !self.marked[index] {
                    continue;
                }
                let to = match piece {
                    NamePiece::Star => index,
                    NamePiece::One => index + 1,
                    NamePiece::Char(p) if *p == c => index + 1,
                    NamePiece::Char(_) => continue,
                };
                self.next[to] = true;
                alive = true;
            }
            if !alive {
                return first;
            }
            spread(&mut self.next);
            std::mem::swap(&mut self.marked, &mut self.next);
            if count + 1 == part {
                first = self.marked[end];
            }
        }
        first || self.marked[end]
    }
}

/// Returns whether a unit pattern may match a unit that runs a needed process.
///
/// The processes are those the system needs, as [`is_system_unit`] names
/// them.
pub(crate) fn unit_pattern_stops_system(pattern: &str) -> bool {
    unit_pattern_matches(pattern, &SYSTEM_PROCESSES)
        || unit_pattern_matches(pattern, &["ssh", "dbus"])
}

/// Returns whether a launchd label or target runs a process the system needs.
///
/// Examples are `com.apple.WindowServer`, `system/com.apple.WindowServer` and
/// `gui/501/com.apple.cfprefsd.xpc.agent`. It does when the process's name is
/// a part of the label.
pub(crate) fn is_system_label(target: &str) -> bool {
    let label = target.rsplit('/').next().unwrap_or(target);
    label
        .split('.')
        .any(|part| names_system_process(part, ProcessNames::Literal))
}

/// Returns whether `text` names or matches a process the system needs.
///
/// A wildcard or a regular expression matches one.
fn names_system_process(text: &str, kind: ProcessNames) -> bool {
    let [system] = names_process(
        text,
        kind,
        [(&SYSTEM_PROCESSES[..], &SYSTEM_COMMAND_LINES[..])],
    );
    system
}

/// Returns which of `tables` hold a process `text` names or matches.
///
/// A wildcard or a regular expression matches one. Each table is the names
/// of processes, as they run and without `.exe`. It also holds the command
/// lines they usually run with, which `pkill -f` also searches. A pattern is
/// read once for all the tables, as a line may give thousands of them.
pub(super) fn names_process<const N: usize>(
    text: &str,
    kind: ProcessNames,
    tables: [(&[&str], &[&str]); N],
) -> [bool; N] {
    let names = tables.map(|(names, _)| names);
    match kind {
        // `killall` picks a process by its file when the name has a folder in
        // it (`/sbin/init`): the last part is the name.
        ProcessNames::Literal => {
            let name = process_name(text.rsplit('/').next().unwrap_or(text));
            names.map(|processes| is_one_of(&name, processes))
        }
        ProcessNames::Regex {
            exact,
            ignore_case,
            full,
            dotnet,
        } => {
            // Each alternative of a pattern, without its anchors and brackets,
            // compared whole (`Explorer`, `explorer.exe`). Its folder is kept
            // too when it is a command line's program. Also the expression
            // itself, which may match the name in part.
            let alternatives: Vec<String> = text
                .split('|')
                .map(|alternative| {
                    let bare = alternative.trim_matches(['^', '$', '(', ')']);
                    process_name(bare.rsplit('/').next().unwrap_or(bare))
                })
                .collect();
            let mut found =
                names.map(|processes| alternatives.iter().any(|name| is_one_of(name, processes)));
            if found.contains(&false) {
                let matched = regex::matches_any(
                    text,
                    names,
                    Comparison { exact, ignore_case },
                    if dotnet {
                        Syntax::DotNet
                    } else {
                        Syntax::Posix
                    },
                );
                found = std::array::from_fn(|at| found[at] || matched[at]);
            }
            // `-f` searches the whole command line, whose program is not
            // the last part of a path the pattern spells.
            if full && found.contains(&false) {
                let lines = tables.map(|(_, lines)| lines);
                let matched =
                    regex::matches_command_line(text, lines, Comparison { exact, ignore_case });
                found = std::array::from_fn(|at| found[at] || matched[at]);
            }
            found
        }
        ProcessNames::Wildcard => {
            let pieces = wildcard_pieces(&process_name(text));
            let mut name = Vec::new();
            names.map(|processes| {
                processes.iter().any(|known| {
                    name.clear();
                    name.extend(known.chars().map(|c| c.to_ascii_lowercase()));
                    wildcard_matches(&pieces, &name)
                })
            })
        }
    }
}

/// Returns whether `name` is one of `processes`, written without `.exe`.
///
/// `name` is already in the form [`process_name`] gives.
fn is_one_of(name: &str, processes: &[&str]) -> bool {
    processes
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
}

/// One piece of a wildcard.
#[derive(Clone, Copy)]
pub(super) enum NamePiece {
    /// Marks `*`, any run of characters.
    ///
    /// Runs of them are one.
    Star,
    /// Marks `?`, or a `[…]` set, which counts as any one character.
    ///
    /// That can only make a pattern match more.
    One,
    Char(char),
}

/// Returns a wildcard as pieces.
///
/// A `[` with no `]` after it is a plain character.
fn wildcard_pieces(pattern: &str) -> Vec<NamePiece> {
    let chars: Vec<char> = pattern.chars().collect();
    // A `[` has a `]` after it only before the last one, so the scan for
    // its close runs only when there is one and the set is skipped.
    let last_close = chars.iter().rposition(|c| *c == ']');
    let mut pieces = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        at += 1;
        match c {
            '*' => {
                if !matches!(pieces.last(), Some(NamePiece::Star)) {
                    pieces.push(NamePiece::Star);
                }
            }
            '?' => pieces.push(NamePiece::One),
            '[' if last_close.is_some_and(|close| close >= at) => {
                if let Some(close) = chars[at..].iter().position(|c| *c == ']') {
                    at += close + 1;
                }
                pieces.push(NamePiece::One);
            }
            c => pieces.push(NamePiece::Char(c)),
        }
    }
    pieces
}

/// Returns whether the wildcard `pieces` match `name`.
///
/// It takes time proportional to their number times the name's length.
fn wildcard_matches(pieces: &[NamePiece], name: &[char]) -> bool {
    // Every piece but a star takes one character, so a name shorter than that
    // many pieces is not matched. This also keeps the work below to the name's
    // length, however long the wildcard is.
    let needed = pieces
        .iter()
        .filter(|piece| !matches!(piece, NamePiece::Star))
        .count();
    // Without a star, it takes exactly that many.
    if needed > name.len() || (needed == pieces.len() && needed != name.len()) {
        return false;
    }
    // The positions in `pieces` the matching has reached, after the name so
    // far; a star can also match nothing.
    let spread = |reached: &mut [bool]| {
        for index in 0..pieces.len() {
            if reached[index] && matches!(pieces[index], NamePiece::Star) {
                reached[index + 1] = true;
            }
        }
    };
    let mut reached = vec![false; pieces.len() + 1];
    let mut next = vec![false; pieces.len() + 1];
    reached[0] = true;
    spread(&mut reached);
    for &c in name {
        next.fill(false);
        for (index, piece) in pieces.iter().enumerate() {
            if !reached[index] {
                continue;
            }
            match piece {
                NamePiece::Star => next[index] = true,
                NamePiece::One => next[index + 1] = true,
                NamePiece::Char(p) => next[index + 1] |= *p == c,
            }
        }
        spread(&mut next);
        std::mem::swap(&mut reached, &mut next);
    }
    reached[pieces.len()]
}

/// Returns whether a wildcard holds a letter or digit outside its `[…]` sets.
///
/// With none, it matches every name.
pub(super) fn wildcard_needs_literal(pattern: &str) -> bool {
    let mut in_set = false;
    for c in pattern.chars() {
        match c {
            '[' => in_set = true,
            ']' => in_set = false,
            c if !in_set && c.is_alphanumeric() => return true,
            _ => {}
        }
    }
    false
}
