//! The handlers of the system table that take more than a few lines.
//!
//! They cover disks, permissions, power, the registry, boot settings,
//! services and scheduled jobs.

use milo_guards_core::reasons::{CHANGES_PERMISSIONS, EVERYONE_CHANGES};

use super::{lower_words, FREE_SPACE};
use crate::detect::files::item_paths;
use crate::detect::settings::firewall;
use crate::detect::Checker;
use crate::path::{Access, Place};
use crate::powershell::{Params, SET_ACL};
use crate::unit::{has_flag, has_switch, operands, plain, Arg, Unit};
use crate::{Rule, Shell};
impl Checker<'_> {
    /// Judges a change of owner or permissions, which `verb` names, to each of `targets`.
    pub(super) fn judge_permission_change(&mut self, unit: &Unit, targets: &[&Arg], verb: &str) {
        // `chown -RL` and `chmod -RL` follow the links they meet: a folder
        // holds what the links below it land on. Without `-L` they change
        // the links, not what they point to.
        let follows = unit.shell == Shell::Posix
            && crate::effect::flagged(&unit.args, 'L', &["dereference"])
            && crate::effect::flagged(&unit.args, 'R', &["recursive"]);
        for target in targets {
            if follows {
                if let Some(words) = self
                    .resolver
                    .linked(unit.dir.as_deref(), target, unit.shell)
                {
                    self.add_finding(Rule::Permissions, format!("{verb} {words}"), Some(target));
                    continue;
                }
            }
            match self.landing_of(unit.shell, unit.scope(), target, Access::Item) {
                Place::Inside | Place::Temp { exact: false } | Place::Null | Place::Session(_) => {}
                Place::Workspace { exact: true } => {}
                Place::Registry => {
                    self.add_finding(Rule::SystemSettings, "changes the registry", Some(target));
                }
                place @ (Place::Temp { exact: true }
                | Place::Workspace { exact: false }
                | Place::Home { .. }
                | Place::Top(_)
                | Place::Sensitive(..)
                | Place::Protected(_)
                | Place::Disk
                | Place::Outside
                | Place::Unknown) => self.add_finding(
                    Rule::Permissions,
                    format!("{verb} {}", place.words()),
                    Some(target),
                ),
            }
        }
    }

    /// Judges a disk tool: format or repartition a disk, unless it only lists.
    pub(super) fn judge_disk_tool(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let listing = matches!(key, "fdisk" | "sfdisk" | "parted" | "gdisk")
            && has_flag(args, Some('l'), Some("list"));
        if !listing {
            self.add_finding(Rule::WipeDisk, "formats or repartitions a disk", None);
        }
    }

    /// Judges `icacls` and `cacls`, which change who may use a path.
    ///
    /// They may also open it to everyone.
    pub(super) fn judge_icacls(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        if let Some(target) = plain(args).first() {
            let everyone = args.iter().filter_map(Arg::known).any(|text| {
                let lower = text.to_ascii_lowercase();
                (lower.contains("everyone:") || lower.contains("*s-1-1-0:"))
                    && ["(f)", "(m)", "(w)"]
                        .iter()
                        .any(|right| lower.contains(right))
            });
            if everyone {
                self.add_finding(Rule::Permissions, EVERYONE_CHANGES, Some(target));
            }
            self.judge_permission_change(unit, &[target], CHANGES_PERMISSIONS);
        }
    }

    /// Judges `Set-Acl`, which changes who may use the items it names.
    pub(super) fn judge_set_acl(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        // `-InputObject` is the item itself, given as an object:
        // its permissions change as a path's do.
        let params = Params::cmdlet(args, &SET_ACL);
        let targets = item_paths(unit, &params, &["path", "literalpath", "inputobject"]);
        let targets = self.listed_paths(unit, targets);
        self.judge_permission_change(
            unit,
            &targets.iter().collect::<Vec<_>>(),
            CHANGES_PERMISSIONS,
        );
    }

    /// Judges `shutdown` and the commands that stop or restart the computer.
    pub(super) fn judge_shutdown(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let cancels = args.iter().filter_map(Arg::known).any(|text| {
            matches!(
                text.to_ascii_lowercase().as_str(),
                "-c" | "/a" | "-a" | "--help" | "/?" | "-?"
            )
        });
        if !cancels {
            self.add_finding(
                Rule::StopSystem,
                "shuts the computer down or restarts it",
                None,
            );
        }
    }

    /// Judges `systemctl` given a command that stops or restarts the computer.
    pub(super) fn judge_systemctl_power(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let sub = operands(args, &[])
            .first()
            .and_then(|arg| arg.known())
            .map(str::to_string);
        if matches!(
            sub.as_deref(),
            Some("poweroff" | "reboot" | "halt" | "kexec" | "emergency" | "rescue")
        ) {
            self.add_finding(
                Rule::StopSystem,
                "shuts the computer down or restarts it",
                None,
            );
        }
    }

    /// Judges `init` and `telinit`, which stop or restart the computer by a runlevel.
    pub(super) fn judge_init_runlevel(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        if args
            .iter()
            .any(|arg| matches!(arg.known(), Some("0" | "6" | "1" | "s" | "S")))
        {
            self.add_finding(
                Rule::StopSystem,
                "shuts the computer down or restarts it",
                None,
            );
        }
    }

    /// Judges `reg`, which changes the registry.
    pub(super) fn judge_reg(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let first = plain(args).first().copied();
        let sub = first.and_then(Arg::known).map(str::to_ascii_lowercase);
        if first.is_some_and(|arg| arg.known().is_none())
            || matches!(
                sub.as_deref(),
                Some("delete" | "add" | "import" | "restore" | "load" | "unload" | "copy")
            )
        {
            self.add_finding(
                Rule::SystemSettings,
                "changes the registry",
                plain(args).get(1).copied(),
            );
        }
    }

    /// Judges `bcdedit`, which changes the boot configuration unless it only reads it.
    pub(super) fn judge_bcdedit(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let reads = args.iter().all(|arg| {
            arg.known().is_some_and(|text| {
                matches!(
                    text.to_ascii_lowercase().as_str(),
                    "/enum" | "/v" | "/?" | "all" | "active"
                )
            })
        });
        if !reads {
            self.add_finding(
                Rule::SystemSettings,
                "changes how the computer starts",
                None,
            );
        }
    }

    /// Judges `vssadmin`, `wbadmin` and `wmic`, which delete shadow copies and backups.
    pub(super) fn judge_recovery_tools(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let words = lower_words(args);
        let deletes = words
            .iter()
            .any(|word| word == "delete" || word == "resize");
        let shadow = key != "wmic" || words.iter().any(|word| word == "shadowcopy");
        if deletes && shadow {
            self.add_finding(
                Rule::SystemSettings,
                "deletes the system's restore points or backups",
                None,
            );
        }
        // `process` is the alias of the class `path win32_process`
        // (and of its base class `cim_process`) names.
        let process = key == "wmic"
            && (words.iter().any(|word| word == "process")
                || words.windows(2).any(|pair| {
                    pair[0] == "path" && matches!(pair[1].as_str(), "win32_process" | "cim_process")
                }));
        // `wmic process call create "cmdline"` starts a program.
        if process && words.iter().any(|word| word == "create") {
            self.add_finding(Rule::Unknown, "starts a program through wmic", None);
        }
        // `wmic process … call terminate` and `… delete` stop them.
        if process {
            self.judge_wmic_process(args, shell);
        }
    }

    /// Judges `net`, which changes user accounts, groups or shares.
    pub(super) fn judge_net(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let words = lower_words(args);
        let accounts = words.first().is_some_and(|sub| {
            matches!(sub.as_str(), "user" | "localgroup" | "group" | "accounts")
        });
        if accounts
            && words
                .iter()
                .any(|word| word == "/add" || word == "/delete" || word == "/del")
        {
            self.add_finding(
                Rule::SystemSettings,
                "changes user accounts or groups",
                None,
            );
        }
    }

    /// Judges `netsh`, which replaces the firewall policy or opens the firewall.
    pub(super) fn judge_netsh(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let words = lower_words(args);
        let about_firewall = words.iter().any(|word| word.contains("firewall"));
        // `advfirewall import` replaces the whole policy with a file's.
        if about_firewall && words.iter().any(|word| word == "import") {
            self.add_finding(Rule::SystemSettings, firewall::REPLACES, None);
        } else if about_firewall
            && words
                .iter()
                .any(|word| matches!(word.as_str(), "off" | "disable" | "reset" | "delete"))
        {
            self.add_finding(Rule::SystemSettings, "changes the firewall", None);
        } else if about_firewall && firewall::netsh_opens(args) {
            self.add_finding(Rule::SystemSettings, firewall::OPENS, None);
        }
    }

    /// Judges `sc`, which changes a system service.
    ///
    /// In PowerShell `sc` is `Set-Content`, so the key is the program
    /// only for `sc.exe`.
    pub(super) fn judge_sc(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let first = plain(args).first().copied();
        let sub = first.and_then(Arg::known).map(str::to_ascii_lowercase);
        if first.is_some_and(|arg| arg.known().is_none())
            || matches!(sub.as_deref(), Some("delete" | "config" | "create"))
        {
            self.add_finding(
                Rule::SystemSettings,
                "changes a system service",
                plain(args).get(1).copied(),
            );
        }
    }

    /// Judges `cipher`, which overwrites the free space of a volume.
    ///
    /// `/w` overwrites the free space of the volume the folder it
    /// names is on.
    pub(super) fn judge_cipher(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let wipe = args.iter().find(|arg| {
            arg.known().is_some_and(|text| {
                let lower = text.to_ascii_lowercase();
                lower == "/w" || lower.starts_with("/w:")
            })
        });
        if let Some(wipe) = wipe {
            self.add_finding(Rule::WipeDisk, FREE_SPACE, Some(wipe));
        }
    }

    /// Judges `schtasks`, which creates, changes, runs or deletes a scheduled task.
    pub(super) fn judge_schtasks(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        // The verbs of `schtasks` that change, run or remove a task
        // (`/query` only lists them).
        for (verb, reason) in [
            ("create", "creates a scheduled task"),
            ("change", "changes a scheduled task"),
            ("run", "runs a scheduled task"),
            ("delete", "deletes a scheduled task"),
        ] {
            if has_switch(args, verb) {
                self.add_finding(Rule::SystemSettings, reason, None);
                break;
            }
        }
    }

    /// Judges adding a member to a local group, which changes user accounts.
    pub(super) fn judge_local_group_member(&mut self, _unit: &Unit) {
        self.add_finding(
            Rule::SystemSettings,
            "changes user accounts or groups",
            None,
        );
    }

    /// Judges `crontab`, which deletes or replaces the scheduled jobs.
    pub(super) fn judge_crontab(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        if has_flag(args, Some('r'), Some("remove")) {
            self.add_finding(Rule::Delete, "deletes your scheduled jobs", None);
        } else if let Some(table) = operands(args, &["-u"]).first() {
            self.add_finding(
                Rule::SystemSettings,
                "replaces your scheduled jobs",
                Some(table),
            );
        }
    }
}
