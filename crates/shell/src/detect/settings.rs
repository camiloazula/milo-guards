//! The settings of the machine on macOS and Linux: security switches, the
//! firewall, the services the system runs, backups, and machine-wide
//! preferences. Each is `system_settings`; what stays everyday work (reading
//! a setting, an application's own preferences, a user's own services) is
//! left alone.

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

/// The reason for a firewall program given an option only known when it
/// runs, said as what may happen (see [`hedged`]): only that option turns
/// it on.
const FIREWALL_UNKNOWN: &str = "may change the firewall with an option only known when it runs";

impl Checker<'_> {
    /// Machine settings of macOS and Linux.
    ///
    /// An argument of one of these programs that may split into words when it
    /// runs (`iptables $flag`) may be the option that changes a setting. So a
    /// line the program's own reading finds nothing in is a change all the
    /// same. Service managers such as `service` and `launchctl` take no option
    /// that changes what their words do. Their own
    /// reading judges their words one by one, an unknown one included.
    #[allow(clippy::too_many_lines, reason = "a table of programs, one arm each")]
    pub(super) fn macos_and_linux_settings(&mut self, at: usize, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        // pwsh on Linux and macOS runs a path under `/etc/init.d` as the
        // init script it is; cmd never does.
        if unit.shell != Shell::Cmd {
            self.init_script(unit, &unit.program, args, BareName::OnPath);
            self.shell_runs_init_script(unit, key);
        }
        let before = self.found.len();
        let name = base_name(key);
        match name {
            "spctl" => self.spctl(args),
            "csrutil" => self.csrutil(args),
            "setenforce" => self.setenforce(args),
            "nvram" => self.nvram(args),
            name if TABLES.contains(&name) => self.iptables(args),
            name if is_restore(name) => {
                if self.restore_loads(at, unit) {
                    self.add(Rule::SystemSettings, firewall::REPLACES, None);
                }
            }
            "nft" => self.nft(at, unit),
            "ufw" => self.ufw(args),
            "firewall-cmd" => self.firewall_cmd(args),
            "pfctl" => self.pfctl(args),
            "socketfilterfw" => self.socketfilterfw(args),
            "systemctl" => self.systemctl(args),
            // pwsh on Linux and macOS runs the native `service` and
            // `hostname`; cmd's `hostname` is Windows', which sets nothing.
            // FreeBSD's `service -j jail` and `-E var=value` take a value.
            "service" if unit.shell != Shell::Cmd => self.service(args, "Ej"),
            // `--query` only asks whether the action would be allowed.
            "invoke-rc.d" => {
                if !args.iter().any(|arg| arg.known() == Some("--query")) {
                    self.service(args, "");
                }
            }
            "rc-service" => self.rc_service(args),
            "rc-update" => self.rc_update(args),
            "update-rc.d" => self.update_rc(args),
            "chkconfig" => self.chkconfig(args),
            "sv" if unit.shell == Shell::Posix => self.sv(unit),
            "launchctl" => self.launchctl(unit),
            "rcctl" => self.rcctl(args),
            "sysrc" => self.sysrc(unit),
            "s6-svc" => self.s6_svc(unit),
            "s6-rc" => self.s6_rc(args),
            "dinitctl" => self.dinitctl(args),
            "insserv" => self.insserv(args),
            // Homebrew runs on macOS and Linux, never in cmd.
            "brew" if unit.shell != Shell::Cmd => self.brew_services(args),
            "tmutil" => self.tmutil(args),
            "defaults" => self.defaults(unit),
            "pmset" => self.pmset(args),
            "networksetup" => self.set_options(args, networksetup_valued),
            "systemsetup" => self.set_options(args, |_| false),
            "scutil" => {
                // What follows `--nc` is its own command and the service
                // it names, not options.
                let options = args
                    .iter()
                    .position(|arg| arg.known() == Some("--nc"))
                    .map_or(args, |at| &args[..at]);
                let reason = "changes the computer's name or network settings";
                if has_long(args, "set", 3) {
                    self.add(Rule::SystemSettings, reason, None);
                } else if unknown_option(options, scutil_valued) {
                    self.add(Rule::SystemSettings, hedged(reason), None);
                }
            }
            "hostnamectl" | "timedatectl" => self.set_commands(args, key),
            "hostname" if unit.shell != Shell::Cmd => self.hostname(args),
            "aa-disable" | "aa-complain" if !operands(args, &["-d", "--dir"]).is_empty() => {
                self.add(Rule::SystemSettings, "turns off an AppArmor profile", None);
            }
            "aa-teardown" if !has_flag(args, Some('h'), Some("help")) => {
                self.add(Rule::SystemSettings, "turns off AppArmor", None);
            }
            "apparmor_parser" => self.apparmor_parser(args),
            "auditctl" => self.auditctl(args),
            // Every boolean is a switch of the machine's policy.
            "setsebool" if !operands(args, &[]).is_empty() => {
                self.add(Rule::SystemSettings, SELINUX_CHANGES, None);
            }
            "semanage" => self.semanage(args),
            "semodule" => self.semodule(args),
            "sysctl" => self.sysctl(args),
            "grubby" => self.grubby(args),
            "efibootmgr" => self.efibootmgr(args),
            "grub-editenv" | "grub2-editenv" => self.grub_editenv(args),
            "bootctl" => self.bootctl(args),
            // The entry the computer starts next, or always.
            "grub-set-default" | "grub2-set-default" | "grub-reboot" | "grub2-reboot"
                if !operands(args, &["--boot-directory"]).is_empty() =>
            {
                self.add(Rule::SystemSettings, BOOT_CHANGES, None);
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
            self.add(
                Rule::SystemSettings,
                hedged("changes a machine setting"),
                None,
            );
        }
    }
}

/// The text an argument starts with that is the same however it expands. For a
/// known argument that is all of it. For one only known when it runs, it is
/// what comes before its first expansion, quote or wildcard (`gui/` of
/// `gui/$UID`).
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
