//! The options of each machine-settings program that take a value, by program.

use super::options::is_option;

/// Short options of `systemctl` that take a value.
///
/// The value is the rest of the bundle or the next argument.
pub(super) const SYSTEMCTL_SHORT: &str = "tpsHMnoPC";

/// Long options of `systemctl` whose value is the next argument (or after
/// `=`).
pub(super) const SYSTEMCTL_LONG: [&str; 26] = [
    "type",
    "property",
    "signal",
    "host",
    "machine",
    "lines",
    "output",
    "root",
    "state",
    "job-mode",
    "kill-whom",
    "kill-value",
    "message",
    "capsule",
    "what",
    "timestamp",
    "preset-mode",
    "boot-loader-entry",
    "boot-loader-menu",
    "reboot-argument",
    "image",
    "image-policy",
    "drop-in",
    "when",
    "check-inhibitors",
    "legend",
];

/// Long options of `spctl` whose value is the next argument.
pub(super) const SPCTL_LONG: [&str; 4] = ["type", "label", "context", "priority"];

/// Short options of `pfctl` that take a value.
///
/// The value is the rest of the bundle or the next argument.
pub(super) const PFCTL_VALUED: &str = "aDfFikKopsTtxX";

/// Short options of `apparmor_parser` that take a value.
///
/// The value is the rest of the bundle or the next argument.
pub(super) const APPARMOR_SHORT: &str = "IbfmMoLODj";

/// Long options of `apparmor_parser` whose value is the next argument.
pub(super) const APPARMOR_LONG: [&str; 15] = [
    "Include",
    "base",
    "subdomainfs",
    "match-string",
    "features-file",
    "ofile",
    "cache-loc",
    "Optimize",
    "dump",
    "jobs",
    "max-jobs",
    "config-file",
    "kernel-features",
    "compile-features",
    "policy-features",
];

/// Short options of `auditctl` that take a value.
///
/// The value is the rest of the bundle or the next argument.
pub(super) const AUDITCTL_VALUED: &str = "aAbCdefFkmpqrRSwW";

/// Short options of `semanage`'s subcommands, but `module`, that take a value.
///
/// The value is the rest of the bundle or the next argument.
pub(super) const SEMANAGE_VALUED: &str = "tsrfpLRPeT";

/// Long options of `firewall-cmd` whose value is the next argument.
///
/// The value is the next argument unless it is written after `=`. The others take none
/// (`--permanent`, `--reload`, `--state`).
const FIREWALL_CMD_VALUED: [&str; 44] = [
    "zone",
    "policy",
    "service",
    "ipset",
    "icmptype",
    "helper",
    "get-zone-of-interface",
    "get-zone-of-source",
    "info-zone",
    "info-policy",
    "info-service",
    "info-ipset",
    "info-icmptype",
    "info-helper",
    "add-service",
    "remove-service",
    "query-service",
    "add-port",
    "remove-port",
    "query-port",
    "add-protocol",
    "remove-protocol",
    "query-protocol",
    "add-source-port",
    "remove-source-port",
    "query-source-port",
    "add-interface",
    "remove-interface",
    "query-interface",
    "change-interface",
    "add-source",
    "remove-source",
    "query-source",
    "change-source",
    "add-forward-port",
    "remove-forward-port",
    "query-forward-port",
    "add-icmp-block",
    "remove-icmp-block",
    "query-icmp-block",
    "add-rich-rule",
    "remove-rich-rule",
    "query-rich-rule",
    "set-description",
];

/// Returns whether a `firewall-cmd` option, as written, takes the next argument as its value.
///
/// It does when it is one of [`FIREWALL_CMD_VALUED`], or a prefix of one. The
/// parser takes a prefix as that option, or refuses it when it fits two.
pub(super) fn firewall_cmd_valued(text: &str) -> bool {
    text.strip_prefix("--").is_some_and(|name| {
        FIREWALL_CMD_VALUED
            .iter()
            .any(|full| is_option(name, full, 1))
    })
}

/// Returns whether a `socketfilterfw` option, as written, takes the next argument.
///
/// That value is the path of an application. A setting's value
/// (`--setstealthmode off`) is not skipped. When it is dynamic, it may turn a
/// protection off.
pub(super) fn socketfilterfw_valued(text: &str) -> bool {
    [
        "--getappblocked",
        "--add",
        "--remove",
        "--blockapp",
        "--unblockapp",
    ]
    .iter()
    .any(|name| name.eq_ignore_ascii_case(text))
}

/// Returns whether a `scutil` option, as written, takes the next argument as its value.
///
/// That value is the preference `--get` reads or the host `-r` reaches. It is
/// also the key and timeout of `-w` and `-t`.
pub(super) fn scutil_valued(text: &str) -> bool {
    matches!(text, "--get" | "-r" | "-w" | "-t")
}

/// Returns whether a `networksetup` option, as written, takes the next argument as its value.
///
/// The `-get` options read the setting of the service or port named next,
/// but not `-getcomputername` and `-getcurrentlocation`. A few `-list` and
/// `-show` options do the same. `systemsetup`'s `-get` options take none.
pub(super) fn networksetup_valued(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    (lower.starts_with("-get")
        && !matches!(lower.as_str(), "-getcomputername" | "-getcurrentlocation"))
        || matches!(
            lower.as_str(),
            "-listpreferredwirelessnetworks"
                | "-listvalidmturange"
                | "-listvalidmedia"
                | "-showpppoestatus"
        )
}
