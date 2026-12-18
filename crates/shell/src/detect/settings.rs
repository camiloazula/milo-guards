//! The settings of the machine on macOS and Linux.
//!
//! They are security switches, the firewall, the services the system runs,
//! backups, and machine-wide preferences. Each is `system_settings`. What
//! stays everyday work is left alone: reading a setting, an application's own
//! preferences, or a user's own services.

pub(super) mod firewall;
mod services;

use super::{hedged, Checker};
use crate::unit::{has_flag, operands, unread_option, Arg, Unit};
use crate::{Rule, Shell};

mod daemons;
mod filters;
mod macos;
mod options;
mod security;
mod units;
mod valued;

use daemons::BareName;
use filters::{base_name, is_restore, TABLES};
use options::{has_long, unknown_option};
pub(super) use security::Landing;
use security::{BOOT_CHANGES, SELINUX_CHANGES};
pub(super) use units::is_init_script;
use valued::{networksetup_valued, scutil_valued};

/// The reason for a firewall program given a dynamic option.
///
/// It is worded as what may happen (see [`hedged`]), since only that option
/// turns it on.
const FIREWALL_UNKNOWN: &str = "may change the firewall with an option only known when it runs";

impl Checker<'_> {
    /// Judges the machine settings of macOS and Linux.
    ///
    /// An argument of one of these programs that may split into words when it
    /// runs (`iptables $flag`) may be the option that changes a setting. So a
    /// line the program's own reading finds nothing in is a change all the
    /// same. Service managers such as `service` and `launchctl` take no option
    /// that changes what their words do. Their own
    /// reading judges their words one by one, an unknown one included.
    #[allow(clippy::too_many_lines, reason = "a table of programs, one arm each")]
    pub(super) fn judge_macos_and_linux_settings(&mut self, at: usize, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        // pwsh on Linux and macOS runs a path under `/etc/init.d` as the
        // init script it is; cmd never does.
        if unit.shell != Shell::Cmd {
            self.judge_init_script(unit, &unit.program, args, BareName::OnPath);
            self.judge_init_script_run(unit, key);
        }
        let before = self.found.len();
        let name = base_name(key);
        match name {
            "spctl" => self.judge_spctl(args),
            "csrutil" => self.judge_csrutil(args),
            "setenforce" => self.judge_setenforce(args),
            "nvram" => self.judge_nvram(args),
            name if TABLES.contains(&name) => self.judge_iptables(args),
            name if is_restore(name) => {
                if self.restore_may_load_rules(at, unit) {
                    self.add_finding(Rule::SystemSettings, firewall::REPLACES, None);
                }
            }
            "nft" => self.judge_nft(at, unit),
            "ufw" => self.judge_ufw(args),
            "firewall-cmd" => self.judge_firewall_cmd(args),
            "pfctl" => self.judge_pfctl(args),
            "socketfilterfw" => self.judge_socketfilterfw(args),
            "systemctl" => self.judge_systemctl(args),
            // pwsh on Linux and macOS runs the native `service` and
            // `hostname`; cmd's `hostname` is Windows', which sets nothing.
            // FreeBSD's `service -j jail` and `-E var=value` take a value.
            "service" if unit.shell != Shell::Cmd => self.judge_service(args, "Ej"),
            // `--query` only asks whether the action would be allowed.
            "invoke-rc.d" => {
                if !args.iter().any(|arg| arg.known() == Some("--query")) {
                    self.judge_service(args, "");
                }
            }
            "rc-service" => self.judge_rc_service(args),
            "rc-update" => self.judge_rc_update(args),
            "update-rc.d" => self.judge_update_rc(args),
            "chkconfig" => self.judge_chkconfig(args),
            "sv" if unit.shell == Shell::Posix => self.judge_sv(unit),
            "launchctl" => self.judge_launchctl(unit),
            "rcctl" => self.judge_rcctl(args),
            "sysrc" => self.judge_sysrc(unit),
            "s6-svc" => self.judge_s6_svc(unit),
            "s6-rc" => self.judge_s6_rc(args),
            "dinitctl" => self.judge_dinitctl(args),
            "insserv" => self.judge_insserv(args),
            // Homebrew runs on macOS and Linux, never in cmd.
            "brew" if unit.shell != Shell::Cmd => self.judge_brew_services(args),
            "tmutil" => self.judge_tmutil(args),
            "defaults" => self.judge_defaults(unit),
            "pmset" => self.judge_pmset(args),
            "networksetup" => self.judge_set_options(args, networksetup_valued),
            "systemsetup" => self.judge_set_options(args, |_| false),
            "scutil" => {
                // What follows `--nc` is its own command and the service
                // it names, not options.
                let options = args
                    .iter()
                    .position(|arg| arg.known() == Some("--nc"))
                    .map_or(args, |at| &args[..at]);
                let reason = "changes the computer's name or network settings";
                if has_long(args, "set", 3) {
                    self.add_finding(Rule::SystemSettings, reason, None);
                } else if unknown_option(options, scutil_valued) {
                    self.add_finding(Rule::SystemSettings, hedged(reason), None);
                }
            }
            "hostnamectl" | "timedatectl" => self.judge_set_commands(args, key),
            "hostname" if unit.shell != Shell::Cmd => self.judge_hostname(args),
            "aa-disable" | "aa-complain" if !operands(args, &["-d", "--dir"]).is_empty() => {
                self.add_finding(Rule::SystemSettings, "turns off an AppArmor profile", None);
            }
            "aa-teardown" if !has_flag(args, Some('h'), Some("help")) => {
                self.add_finding(Rule::SystemSettings, "turns off AppArmor", None);
            }
            "apparmor_parser" => self.judge_apparmor_parser(args),
            "auditctl" => self.judge_auditctl(args),
            // Every boolean is a switch of the machine's policy.
            "setsebool" if !operands(args, &[]).is_empty() => {
                self.add_finding(Rule::SystemSettings, SELINUX_CHANGES, None);
            }
            "semanage" => self.judge_semanage(args),
            "semodule" => self.judge_semodule(args),
            "sysctl" => self.judge_sysctl(args),
            "grubby" => self.judge_grubby(args),
            "efibootmgr" => self.judge_efibootmgr(args),
            "grub-editenv" | "grub2-editenv" => self.judge_grub_editenv(args),
            "bootctl" => self.judge_bootctl(args),
            // The entry the computer starts next, or always.
            "grub-set-default" | "grub2-set-default" | "grub-reboot" | "grub2-reboot"
                if !operands(args, &["--boot-directory"]).is_empty() =>
            {
                self.add_finding(Rule::SystemSettings, BOOT_CHANGES, None);
            }
            _ => return,
        }
        if self.found.len() == before
            && !matches!(
                name,
                "service"
                    | "invoke-rc.d"
                    | "rc-service"
                    | "rc-update"
                    | "update-rc.d"
                    | "chkconfig"
                    | "sv"
                    | "launchctl"
                    | "rcctl"
                    | "sysrc"
                    | "s6-svc"
                    | "s6-rc"
                    | "dinitctl"
                    | "insserv"
                    | "brew"
            )
            && unread_option(args, unit.shell)
        {
            self.add_finding(
                Rule::SystemSettings,
                hedged("changes a machine setting"),
                None,
            );
        }
    }
}

/// Returns the text an argument starts with that is the same however it expands.
///
/// For a known argument that is all of it. For a dynamic one, it is what comes
/// before its first expansion, quote or wildcard (`gui/` of `gui/$UID`).
fn literal_start(arg: &Arg) -> &str {
    let text = match arg {
        Arg::Template { text, .. } => text.as_str(),
        _ => arg.text(),
    };
    let end = text
        .find(['$', '`', '"', '\'', '\\', '%', '(', '{', '*', '?', '[', '~'])
        .unwrap_or(text.len());
    &text[..end]
}
