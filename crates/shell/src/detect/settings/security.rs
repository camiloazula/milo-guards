//! The security switches of Linux and macOS.
//!
//! They are `SELinux`, `AppArmor`, audit rules, Gatekeeper, the boot loader
//! and kernel settings. So are the files that hold a system setting, the
//! account and sudoers files among them.

use super::options::{
    first_word, getopt_operands, getopt_walk, has_long, is_long_of, is_option, long_names,
    short_options, takes_value, unknown_option, FirstOperand, ShortOptionValue,
};
use super::valued::{APPARMOR_LONG, APPARMOR_SHORT, AUDITCTL_VALUED, SEMANAGE_VALUED, SPCTL_LONG};
use crate::detect::{hedged, Checker, CONTENTS};
use crate::path::DOTGLOB_ON;
use crate::unit::{has_flag, operands, Arg};
use crate::{Rule, Shell};
use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;

/// The reason for a change to `SELinux`'s mode, booleans or policy.
pub(super) const SELINUX_CHANGES: &str = "changes SELinux settings";

/// The reason for a change to the boot loader or the firmware's boot
/// entries.
pub(super) const BOOT_CHANGES: &str = "changes how the computer starts";

/// The reason for a change to the files that list users and groups.
const ACCOUNT_CHANGES: &str = "changes user accounts or groups";

/// The reason for a change to the files that say who may run as root.
const ROOT_CHANGES: &str = "changes who may run as root";

/// The files that hold a system setting, each with why a write matters.
///
/// Each is named from the root. One that ends in `/` stands for every file
/// below that folder. A write to `SELinux`'s files turns it off at boot.
const SETTINGS_FILES: [(&str, &str); 10] = [
    ("etc/selinux/config", SELINUX_CHANGES),
    ("etc/sysconfig/selinux", SELINUX_CHANGES),
    ("etc/passwd", ACCOUNT_CHANGES),
    ("etc/group", ACCOUNT_CHANGES),
    ("etc/shadow", ACCOUNT_CHANGES),
    ("etc/gshadow", ACCOUNT_CHANGES),
    ("etc/master.passwd", ACCOUNT_CHANGES),
    ("etc/sudoers", ROOT_CHANGES),
    ("etc/sudoers.d/", ROOT_CHANGES),
    ("etc/doas.conf", ROOT_CHANGES),
];

/// The folders whose files say who may run as root, each as it is written.
///
/// A dynamic name after one of them is still a file in it (`sudoers.d/$USER`).
const SUDOERS_FOLDERS: [&str; 2] = ["/etc/sudoers.d/", "/private/etc/sudoers.d/"];

/// Returns whether a dynamic `target` is written out as a file below `sudoers.d`.
fn names_sudoers_entry(target: &Arg) -> bool {
    let text = target.text().trim_start_matches(['"', '\'']);
    target.known().is_none()
        && !text.contains("..")
        && SUDOERS_FOLDERS
            .iter()
            .any(|folder| text.starts_with(folder))
}

/// Returns a file key's path below the root, as [`SETTINGS_FILES`] names it.
///
/// macOS keeps `/etc` below `/private`, so `private` is read as the root. A
/// key that is not below the root `/` has none.
fn below_root(key: &str) -> Option<&str> {
    let path = key.strip_prefix("/|")?;
    let (first, rest) = path.split_once('/').unwrap_or((path, ""));
    Some(if first.eq_ignore_ascii_case("private") {
        rest
    } else {
        path
    })
}

/// Returns the reason a write to the file at `path` changes a system setting.
fn setting_written(path: &str) -> Option<&'static str> {
    SETTINGS_FILES
        .iter()
        .find(|(file, _)| {
            if file.ends_with('/') {
                path.get(..file.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(file))
            } else {
                file.eq_ignore_ascii_case(path)
            }
        })
        .map(|&(_, reason)| reason)
}

/// Returns whether what `landing` copies into `folder` may replace `file`.
///
/// `file` is an entry of [`SETTINGS_FILES`], and `folder` a path below the
/// root, as [`below_root`] gives it. A copy straight into `/etc` must name
/// what it brings: `cp conf/* /etc/` is everyday work, while
/// `cp * /etc/sudoers.d/` may bring any file.
fn lands_on(file: &str, folder: &str, landing: Landing<'_>) -> bool {
    let Landing {
        leaves, recursive, ..
    } = landing;
    // Whatever lands in a folder of settings files, or below it, is one.
    if let Some(whole) = file.strip_suffix('/') {
        if folder == whole || folder.starts_with(file) {
            return !leaves.is_empty();
        }
    }
    let file = file.trim_end_matches('/');
    // The path of the file below the folder.
    let below = if folder.is_empty() {
        Some(file)
    } else {
        file.strip_prefix(folder)
            .and_then(|below| below.strip_prefix('/'))
    };
    let Some(below) = below else { return false };
    let name = match below.split_once('/') {
        None => below,
        Some((first, _)) if recursive => first,
        Some(_) => return false,
    };
    let named = folder.eq_ignore_ascii_case("etc");
    leaves.iter().any(|leaf| {
        *leaf == name
            || (!named
                && (*leaf == CONTENTS || glob::matches(leaf, name, Flavour::Posix, DOTGLOB_ON)))
    })
}

/// Files copied or moved into a folder: where they land, and what lands.
#[derive(Clone, Copy)]
pub(crate) struct Landing<'a> {
    /// The folder the files land in, as written.
    pub(crate) folder: &'a str,
    /// The names of what is copied.
    ///
    /// One that is a pattern, or a folder's contents ([`CONTENTS`]), may be
    /// any.
    pub(crate) leaves: &'a [&'a str],
    /// Whether folders are copied whole, so they replace what is below
    /// where they land.
    pub(crate) recursive: bool,
}

impl Checker<'_> {
    /// Judges a write to a file that holds a system setting.
    pub(crate) fn judge_settings_file(&mut self, shell: Shell, dir: Option<&Arg>, target: &Arg) {
        let key = self.resolver.file_key(dir, target, shell);
        let reason = key
            .as_deref()
            .and_then(below_root)
            .and_then(setting_written)
            .or_else(|| names_sudoers_entry(target).then_some(ROOT_CHANGES));
        if let Some(reason) = reason {
            self.add_finding(Rule::SystemSettings, reason, Some(target));
        }
    }

    /// Judges a file copied or moved into a folder, landing there at its own name.
    ///
    /// An example is `cp config /etc/selinux/`. A folder copied whole
    /// replaces what is below where it lands (`cp -r selinux /etc/`). Either
    /// may be a file that holds a system setting. The folder is placed once,
    /// however many names there are.
    pub(crate) fn judge_settings_landing(
        &mut self,
        shell: Shell,
        dir: Option<&Arg>,
        landing: Landing<'_>,
        destination: &Arg,
    ) {
        let folder = Arg::Known(landing.folder.to_string());
        let Some(key) = self.resolver.file_key(dir, &folder, shell) else {
            return;
        };
        let Some(folder) = below_root(&key) else {
            return;
        };
        for (file, reason) in SETTINGS_FILES {
            if lands_on(file, folder, landing) {
                self.add_finding_once(Rule::SystemSettings, reason.to_string(), destination);
            }
        }
    }

    /// Judges `spctl`:
    ///
    /// - turning Gatekeeper off
    /// - adding a rule that lets what it names pass Gatekeeper's check
    ///   (`--add`)
    /// - letting kernel extensions load without the user's consent
    ///   (`kext-consent disable`, or `add` of a team)
    /// - letting the terminal's programs skip Gatekeeper (`developer-mode
    ///   enable-terminal`)
    ///
    /// A dynamic option or command word may be any of them.
    pub(super) fn judge_spctl(&mut self, args: &[Arg]) {
        let reason = if has_long(args, "master-disable", 8)
            || has_long(args, "global-disable", 8)
            || has_long(args, "disable", 1)
        {
            Some("turns off Gatekeeper".to_string())
        } else if has_long(args, "add", 2) {
            // A rule that lets what it names pass Gatekeeper's check.
            Some("lets programs skip Gatekeeper".to_string())
        } else {
            let walk = getopt_walk(args, "t", &SPCTL_LONG);
            // The action after the command word, in lower case, or `None` when
            // it is dynamic.
            let action = walk
                .operands
                .get(1)
                .map(|arg| arg.known().map(str::to_ascii_lowercase));
            let named = match (first_word(&walk.operands), action) {
                (FirstOperand::Is(sub), Some(action)) if sub == "kext-consent" => action
                    .is_none_or(|action| matches!(action.as_str(), "disable" | "add"))
                    .then_some("lets kernel extensions load without consent"),
                (FirstOperand::Is(sub), Some(action)) if sub == "developer-mode" => action
                    .is_none_or(|action| action.starts_with("enable"))
                    .then_some("lets programs skip Gatekeeper"),
                _ => None,
            };
            named
                .map(str::to_string)
                .or_else(|| walk.unknown.then(|| hedged("changes Gatekeeper")))
        };
        if let Some(reason) = reason {
            self.add_finding(Rule::SystemSettings, reason, None);
        }
    }

    pub(super) fn judge_csrutil(&mut self, args: &[Arg]) {
        let off = args.iter().any(|arg| match arg.known() {
            Some(text) => matches!(text.to_ascii_lowercase().as_str(), "disable" | "--without"),
            None => true,
        });
        if off {
            self.add_finding(
                Rule::SystemSettings,
                "turns off System Integrity Protection",
                None,
            );
        }
    }

    pub(super) fn judge_setenforce(&mut self, args: &[Arg]) {
        // The mode is the only operand: `1` and `Enforcing` keep SELinux on.
        let words = operands(args, &[]);
        let on = words.first().is_some_and(|mode| {
            mode.known()
                .is_some_and(|text| text == "1" || text.eq_ignore_ascii_case("enforcing"))
        });
        if !on && !words.is_empty() {
            self.add_finding(Rule::SystemSettings, "turns off SELinux enforcement", None);
        }
    }

    pub(super) fn judge_nvram(&mut self, args: &[Arg]) {
        // Setting a variable (`name=value`), deleting one, clearing them
        // all, or setting them from a file; printing is everyday work.
        let writes = has_flag(args, Some('d'), None)
            || has_flag(args, Some('c'), None)
            || has_flag(args, Some('f'), None)
            || args.iter().any(|arg| match arg.known() {
                Some(text) => text.contains('='),
                None => true,
            });
        if writes {
            self.add_finding(
                Rule::SystemSettings,
                "changes the computer's startup settings",
                None,
            );
        }
    }

    /// Judges `apparmor_parser`.
    ///
    /// `-R` removes a profile. `-C` loads it in complain mode, where it no
    /// longer enforces anything.
    pub(super) fn judge_apparmor_parser(&mut self, args: &[Arg]) {
        let off = short_options(args, APPARMOR_SHORT)
            .iter()
            .any(|(letter, _)| matches!(letter, 'R' | 'C'))
            || has_long(args, "remove", 3)
            || has_long(args, "complain", 5);
        if off {
            self.add_finding(Rule::SystemSettings, "turns off an AppArmor profile", None);
        } else if unknown_option(args, |text| {
            takes_value(text, APPARMOR_SHORT, &APPARMOR_LONG)
        }) {
            self.add_finding(Rule::SystemSettings, hedged("changes AppArmor"), None);
        }
    }

    /// Judges the `auditctl` options that turn auditing off or delete its rules.
    ///
    /// - `-D` deletes every audit rule.
    /// - `-e` with anything but `1` (on) or `2` (on and locked) turns auditing
    ///   off.
    /// - A rule `-a` or `-A` adds turns it off too, when its action is
    ///   `never` or its list is `exclude` (`-a never,task`, `-a
    ///   always,exclude -F msgtype=SYSCALL`).
    /// - `-d` and `-W` delete a rule or a watch.
    /// - `-R` loads rules from a file the line does not show, which may delete
    ///   them all.
    pub(super) fn judge_auditctl(&mut self, args: &[Arg]) {
        let keeps_on = |mode: &str| matches!(mode, "1" | "2");
        // The action and list of a rule, in either order (`exit,never`).
        let silences = |rule: &str| {
            rule.split(',').any(|part| {
                part.eq_ignore_ascii_case("never") || part.eq_ignore_ascii_case("exclude")
            })
        };
        let mut off = false;
        let mut deletes = false;
        let mut loads = false;
        for (letter, given) in short_options(args, AUDITCTL_VALUED) {
            let value = match given {
                ShortOptionValue::Nothing => None,
                ShortOptionValue::Attached(text) => Some(Some(text)),
                ShortOptionValue::Next(arg) => Some(arg.known()),
            };
            match (letter, value) {
                ('D', _) => off = true,
                ('e', Some(mode)) => off |= mode.is_none_or(|mode| !keeps_on(mode)),
                ('a' | 'A', Some(rule)) => off |= rule.is_none_or(silences),
                ('d' | 'W', _) => deletes = true,
                ('R', _) => loads = true,
                _ => {}
            }
        }
        let reason = if off {
            "turns off auditing"
        } else if loads {
            "replaces the audit rules"
        } else if deletes {
            "changes the audit rules"
        } else if unknown_option(args, |text| takes_value(text, AUDITCTL_VALUED, &[])) {
            self.add_finding(Rule::SystemSettings, hedged("changes auditing"), None);
            return;
        } else {
            return;
        };
        self.add_finding(Rule::SystemSettings, reason, None);
    }

    /// Judges `semanage`.
    ///
    /// A subcommand that adds, deletes or modifies a piece of `SELinux`'s policy
    /// changes it (`permissive -a`, `boolean -m`, `module -r`). So does
    /// `import`. Listing and `export` do not. A dynamic word may be any of them.
    pub(super) fn judge_semanage(&mut self, args: &[Arg]) {
        let Some(first) = args.first() else { return };
        let changes = match first.known().map(str::to_ascii_lowercase) {
            None => true,
            // `-i FILE` (`--input`) is the older spelling of `import`.
            Some(sub) if sub == "import" || sub == "-i" || is_long_of(&sub, "input", 3) => true,
            Some(sub) if sub == "export" || sub.starts_with('-') => false,
            Some(sub) => {
                let module = sub == "module";
                let (letters, longs, valued): (&str, &[&str], &str) = if module {
                    ("ard", &["add", "remove", "disable"], "")
                } else {
                    (
                        "admD",
                        &["add", "delete", "modify", "deleteall"],
                        SEMANAGE_VALUED,
                    )
                };
                let rest = &args[1..];
                short_options(rest, valued)
                    .iter()
                    .any(|(letter, _)| letters.contains(*letter))
                    || long_names(rest)
                        .any(|name| longs.iter().any(|full| is_option(name, full, 3)))
            }
        };
        if changes || args.iter().any(|arg| arg.known().is_none()) {
            self.add_finding(Rule::SystemSettings, SELINUX_CHANGES, None);
        }
    }

    /// Judges `sysctl`.
    ///
    /// It sets a kernel setting with `-w` or a `name=value` operand. It loads
    /// them from a file with `-p` (`-f` on the BSDs) or `--system`. A name alone
    /// reads it.
    pub(super) fn judge_sysctl(&mut self, args: &[Arg]) {
        let walk = getopt_walk(args, "r", &["pattern"]);
        let writes = short_options(args, "r")
            .iter()
            .any(|(letter, _)| matches!(letter, 'w' | 'p' | 'f'))
            || walk.longs.iter().any(|name| {
                is_option(name, "write", 2)
                    || is_option(name, "load", 2)
                    || is_option(name, "system", 2)
            })
            || walk
                .operands
                .iter()
                .any(|arg| arg.known().is_none_or(|text| text.contains('=')));
        if writes {
            self.add_finding(Rule::SystemSettings, "changes kernel settings", None);
        }
    }

    /// Judges `grubby`.
    ///
    /// It reads the boot entries with `--info` and the `--default-…` options. Any
    /// other option changes them (`--update-kernel ALL --args selinux=0`,
    /// `--set-default`).
    pub(super) fn judge_grubby(&mut self, args: &[Arg]) {
        let mut iter = args.iter();
        let mut reads = true;
        while let Some(arg) = iter.next() {
            match arg.known() {
                Some("--info") => {
                    iter.next();
                }
                Some(text) => {
                    let name = text.split('=').next().unwrap_or(text);
                    reads &= matches!(
                        name,
                        "--info"
                            | "--default-kernel"
                            | "--default-index"
                            | "--default-title"
                            | "--bootloader-probe"
                            | "--help"
                            | "--usage"
                            | "--version"
                            | "-h"
                            | "-?"
                    );
                }
                None => reads = false,
            }
        }
        if !reads {
            self.add_finding(Rule::SystemSettings, BOOT_CHANGES, None);
        }
    }

    /// Judges `efibootmgr`.
    ///
    /// It lists the boot entries alone or with `-v` or `-q`. Any other option
    /// changes them: `-B` deletes one, `-o` sets the order and `-n` the next.
    pub(super) fn judge_efibootmgr(&mut self, args: &[Arg]) {
        let reads = args.iter().all(|arg| {
            arg.known().is_some_and(|text| {
                matches!(text, "--verbose" | "--quiet" | "--version" | "--help")
                    || text.strip_prefix('-').is_some_and(|bundle| {
                        !bundle.is_empty() && bundle.chars().all(|c| "vqVh".contains(c))
                    })
            })
        });
        if !reads {
            self.add_finding(Rule::SystemSettings, BOOT_CHANGES, None);
        }
    }

    /// Judges `semodule`.
    ///
    /// It installs, upgrades, enables, disables and removes the modules of
    /// `SELinux`'s policy. Its `-r` is what `semanage module -r` runs. Listing
    /// them does not change them. A dynamic option may be any of them.
    pub(super) fn judge_semodule(&mut self, args: &[Arg]) {
        // The short options that take a value; `-l` takes one only in its
        // bundle (`-lfull`).
        const VALUED: &str = "sbiruXedpSE";
        const LONGS: [&str; 11] = [
            "store",
            "base",
            "install",
            "remove",
            "upgrade",
            "priority",
            "enable",
            "disable",
            "path",
            "store-path",
            "extract",
        ];
        const CHANGES: [&str; 5] = ["install", "upgrade", "remove", "disable", "enable"];
        let named = args
            .iter()
            .filter_map(Arg::known)
            .take_while(|text| *text != "--")
            .any(|text| match text.strip_prefix("--") {
                Some(name) => {
                    let name = name.split('=').next().unwrap_or(name);
                    CHANGES.iter().any(|full| is_option(name, full, 3))
                }
                None => text.strip_prefix('-').is_some_and(|bundle| {
                    bundle
                        .chars()
                        .take_while(|letter| *letter != 'l')
                        .scan(false, |valued, letter| {
                            // The rest of a bundle after a letter that
                            // takes a value is that value.
                            let read = (!*valued).then_some(letter);
                            *valued |= VALUED.contains(letter);
                            read
                        })
                        .any(|letter| "iurde".contains(letter))
                }),
            });
        if named {
            self.add_finding(Rule::SystemSettings, SELINUX_CHANGES, None);
        } else if unknown_option(args, |text| takes_value(text, VALUED, &LONGS)) {
            self.add_finding(Rule::SystemSettings, hedged(SELINUX_CHANGES), None);
        }
    }

    /// Judges `grub-editenv FILE set NAME=VALUE`, and `unset`.
    ///
    /// They change the boot loader's variables. Among them is the entry it starts
    /// next (`next_entry`, what `grub-reboot` sets) or always (`saved_entry`).
    /// `list` and `create` do not change them. A dynamic command may be `set`.
    pub(super) fn judge_grub_editenv(&mut self, args: &[Arg]) {
        let words = operands(args, &[]);
        let sets = words.get(1).is_some_and(|command| {
            command
                .known()
                .is_none_or(|text| matches!(text.to_ascii_lowercase().as_str(), "set" | "unset"))
        });
        if sets {
            self.add_finding(Rule::SystemSettings, BOOT_CHANGES, None);
        }
    }

    /// Judges `bootctl`.
    ///
    /// It installs, updates and removes the boot loader. It also sets the entry
    /// the computer starts always or next. `status` and `list` read. A dynamic
    /// command may be any of them.
    pub(super) fn judge_bootctl(&mut self, args: &[Arg]) {
        const LONGS: [&str; 12] = [
            "esp-path",
            "boot-path",
            "root",
            "image",
            "image-policy",
            "install-source",
            "efi-boot-option-description",
            "make-entry-directory",
            "entry-token",
            "random-seed",
            "variables",
            "json",
        ];
        let words = getopt_operands(args, "", &LONGS);
        let changes = match first_word(&words) {
            FirstOperand::Missing => false,
            FirstOperand::Unknown => true,
            FirstOperand::Is(command) => matches!(
                command.as_str(),
                "install"
                    | "update"
                    | "remove"
                    | "set-default"
                    | "set-oneshot"
                    | "unlink"
                    | "cleanup"
            ),
        };
        if changes {
            self.add_finding(Rule::SystemSettings, BOOT_CHANGES, None);
        }
    }
}
