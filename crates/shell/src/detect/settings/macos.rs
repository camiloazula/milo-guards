//! The settings of a Mac.
//!
//! The commands are `tmutil`, `defaults`, `pmset`, `networksetup`,
//! `systemsetup` and the commands that set a name or a time zone.

use super::options::{first_word, getopt_operands, unknown_option, FirstOperand};
use crate::detect::{hedged, Checker};
use crate::path::{Access, Place};
use crate::unit::{has_flag, operands, Arg, Unit};
use crate::Rule;

/// Preference keys that keep a protection of the machine on.
///
/// Each comes with its domain and the reason a change of one gives. For
/// example, `LSQuarantine` marks what is downloaded so that Gatekeeper checks
/// it before it first runs.
const PROTECTING_DEFAULTS: [(&str, &str, &str); 1] = [(
    "com.apple.LaunchServices",
    "LSQuarantine",
    "changes the quarantine of downloaded files",
)];

impl Checker<'_> {
    pub(super) fn judge_tmutil(&mut self, args: &[Arg]) {
        let words = operands(args, &[]);
        let reason = match first_word(&words) {
            FirstOperand::Missing => None,
            FirstOperand::Unknown => Some("changes Time Machine backups"),
            FirstOperand::Is(sub) => match sub.as_str() {
                "delete" | "deletelocalsnapshots" | "deleteinprogress" | "thinlocalsnapshots" => {
                    Some("deletes Time Machine backups")
                }
                "disable" | "disablelocal" | "removedestination" => Some("turns Time Machine off"),
                _ => None,
            },
        };
        if let Some(reason) = reason {
            self.add_finding(Rule::SystemSettings, reason, words.get(1).copied());
        }
    }

    /// Judges `defaults`, which changes preferences.
    ///
    /// An application's own keys are everyday work; deleting or importing over
    /// a whole domain, or any change to a file beyond the user's own, is not.
    pub(super) fn judge_defaults(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let words = operands(args, &["-host", "-app"]);
        let verb = match first_word(&words) {
            FirstOperand::Missing => return,
            FirstOperand::Unknown => {
                self.add_finding(
                    Rule::SystemSettings,
                    "changes preferences only known when it runs",
                    None,
                );
                return;
            }
            FirstOperand::Is(verb) => verb,
        };
        if !matches!(verb.as_str(), "write" | "delete" | "import" | "rename") {
            return;
        }
        // `-g`, `-globalDomain` and `-app name` give the domain themselves.
        let domain_option = args
            .iter()
            .filter_map(Arg::known)
            .any(|text| matches!(text, "-g" | "-globalDomain" | "-app"));
        let rest = &words[1..];
        // A domain given as a path in the workspace is a file of the
        // workspace's own (`defaults delete ./Info.plist`).
        let own_file = !domain_option
            && rest
                .first()
                .is_some_and(|domain| self.is_own_domain_file(unit, domain));
        if own_file {
            return;
        }
        // `import` replaces the domain's whole content, and `delete` with no
        // key deletes all of it.
        let deletes_all = verb == "delete" && rest.len() + usize::from(domain_option) <= 1;
        if verb == "import" || deletes_all {
            self.add_finding(
                Rule::SystemSettings,
                if deletes_all {
                    "deletes all of an application's preferences"
                } else {
                    "replaces all of an application's preferences"
                },
                rest.first().copied(),
            );
            return;
        }
        if domain_option {
            return;
        }
        if let Some(reason) = protecting_default(&verb, rest) {
            self.add_finding(Rule::SystemSettings, reason, rest.first().copied());
            return;
        }
        if let Some(domain) = rest.first() {
            if self.may_be_machine_wide(unit, domain) {
                self.add_finding(
                    Rule::SystemSettings,
                    "changes machine-wide preferences",
                    Some(domain),
                );
            }
        }
    }

    /// Returns whether the `defaults` domain `domain` is a harmless file path.
    ///
    /// An example is a file in the workspace.
    fn is_own_domain_file(&self, unit: &Unit, domain: &Arg) -> bool {
        domain.known().is_some_and(|text| text.contains('/'))
            && self
                .landing_of(unit.shell, unit.scope(), domain, Access::Item)
                .harmless()
    }

    /// Returns whether the `defaults` domain `domain` may be a file of the whole machine.
    ///
    /// It may be when it is dynamic, or a path outside the user's own folders.
    fn may_be_machine_wide(&self, unit: &Unit, domain: &Arg) -> bool {
        match domain.known() {
            None => true,
            Some(text) if text.contains('/') => matches!(
                self.landing_of(unit.shell, unit.scope(), domain, Access::Item),
                Place::Top(_) | Place::Unknown
            ),
            Some(_) => false,
        }
    }

    /// Judges `pmset [-a | -b | -c | -u] [setting value]`, whose flag is optional.
    ///
    /// So any first operand sets a power setting, except the actions that only
    /// act or read. `-g` reads.
    pub(super) fn judge_pmset(&mut self, args: &[Arg]) {
        if has_flag(args, Some('g'), None) {
            return;
        }
        let source = args
            .iter()
            .filter_map(Arg::known)
            .any(|text| matches!(text, "-a" | "-b" | "-c" | "-u"));
        let sets = source
            || match first_word(&operands(args, &[])) {
                FirstOperand::Missing => false,
                FirstOperand::Unknown => true,
                FirstOperand::Is(word) => !matches!(
                    word.as_str(),
                    "sleepnow" | "displaysleepnow" | "touch" | "noidle" | "boot"
                ),
            };
        if sets {
            self.add_finding(Rule::SystemSettings, "changes power settings", None);
        }
    }

    /// Judges the options of `networksetup` and `systemsetup` that change a setting.
    ///
    /// Those options start `-set`, `-add`, `-remove` and the like. The options
    /// `-get` and `-list` read. The flag `valued` says whether an option, as
    /// written, takes the next argument as its value.
    pub(super) fn judge_set_options(&mut self, args: &[Arg], valued: impl Fn(&str) -> bool) {
        let sets = args.iter().filter_map(Arg::known).any(|text| {
            let lower = text.to_ascii_lowercase();
            [
                "-set",
                "-add",
                "-remove",
                "-create",
                "-delete",
                "-rename",
                "-duplicate",
                "-order",
                "-import",
                "-switchtolocation",
            ]
            .iter()
            .any(|prefix| lower.starts_with(prefix))
        });
        // Each setting is an option, followed by its values.
        let reason = "changes system or network settings";
        if sets {
            self.add_finding(Rule::SystemSettings, reason, None);
        } else if unknown_option(args, valued) {
            self.add_finding(Rule::SystemSettings, hedged(reason), None);
        }
    }

    /// Judges the commands that start `set-`.
    ///
    /// Examples are `hostnamectl set-hostname` and `timedatectl set-timezone`.
    ///
    /// Since systemd 249, also the commands of `hostnamectl` that set a value
    /// when given one (`hostname NAME`, `chassis vm`). Those print the value
    /// when they are not given one.
    pub(super) fn judge_set_commands(&mut self, args: &[Arg], key: &str) {
        // `timedatectl` also takes `-p NTP` (`--property`), whose value is
        // not the command.
        let (shorts, longs): (&str, &[&str]) = if key == "timedatectl" {
            ("HMp", &["host", "machine", "property"])
        } else {
            // `hostnamectl --json MODE` takes its value too.
            ("HM", &["host", "machine", "json"])
        };
        let words = getopt_operands(args, shorts, longs);
        let sets = match first_word(&words) {
            FirstOperand::Missing => false,
            FirstOperand::Unknown => true,
            FirstOperand::Is(sub) => {
                sub.starts_with("set-")
                    || (key == "hostnamectl"
                        && words.len() > 1
                        && matches!(
                            sub.as_str(),
                            "hostname" | "icon-name" | "chassis" | "deployment" | "location"
                        ))
            }
        };
        if sets {
            let reason = if key == "hostnamectl" {
                "changes the computer's name"
            } else {
                "changes the computer's clock settings"
            };
            self.add_finding(Rule::SystemSettings, reason, words.get(1).copied());
        }
    }

    /// Judges `hostname name` (or `-F file`), which sets the computer's name.
    ///
    /// With no name it prints it.
    pub(super) fn judge_hostname(&mut self, args: &[Arg]) {
        if !operands(args, &["-F", "--file"]).is_empty() || has_flag(args, Some('F'), Some("file"))
        {
            self.add_finding(Rule::SystemSettings, "changes the computer's name", None);
        }
    }
}

/// Returns the reason for a protecting key that `defaults` changes.
///
/// It is given when `verb`, with the operands after it, `rest`, changes one.
/// The verb is `write`, `delete` or `rename`. The key is named, dynamic, or
/// left out (a `write` of the domain's whole content). The domain may be a
/// path to its file.
fn protecting_default(verb: &str, rest: &[&Arg]) -> Option<&'static str> {
    let domain = rest.first()?.known()?;
    let name = domain.trim_end_matches('/');
    let name = name.rsplit('/').next().unwrap_or(name);
    let name = name
        .len()
        .checked_sub(".plist".len())
        .filter(|&at| name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".plist"))
        .map_or(name, |at| &name[..at]);
    let whole = verb == "write" && rest.len() == 2;
    PROTECTING_DEFAULTS
        .iter()
        .find(|(known, key, _)| {
            known.eq_ignore_ascii_case(name)
                && (whole
                    || rest.get(1).is_some_and(|arg| {
                        arg.known()
                            .is_none_or(|text| text.eq_ignore_ascii_case(key))
                    }))
        })
        .map(|(_, _, reason)| *reason)
}
