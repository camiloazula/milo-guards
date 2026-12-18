//! The packet filters, and what empties or opens their rules.
//!
//! The filters are `iptables`, `nft`, `ufw`, `pfctl`, `firewall-cmd` and
//! `socketfilterfw`.

use super::options::{
    first_word, getopt_operands, has_long, is_option, short_options, takes_value, unknown_option,
    FirstOperand, ShortOptionValue,
};
use super::valued::{firewall_cmd_valued, socketfilterfw_valued, PFCTL_VALUED};
use super::{firewall, FIREWALL_UNKNOWN};
use crate::detect::Checker;
use crate::unit::{has_flag, operands, Arg, Unit};
use crate::Rule;

/// One word of an `nft` command: its text in lower case.
///
/// It is `None` when it is dynamic.
pub(super) type NftWord = Option<String>;

/// Returns the commands in the operands of `nft`.
///
/// `nft` joins its arguments with spaces and reads them as one line. A
/// command ends at `;` or a newline, whichever argument it is in.
pub(super) fn nft_commands(words: &[&Arg]) -> Vec<Vec<NftWord>> {
    let mut commands = Vec::new();
    let mut current = Vec::new();
    for arg in words {
        let text = match arg {
            Arg::Known(text) | Arg::Template { text, .. } => text.as_str(),
            Arg::Unknown(_) | Arg::Input | Arg::Null => {
                current.push(None);
                continue;
            }
        };
        for (n, part) in text.split([';', '\n']).enumerate() {
            if n > 0 {
                commands.push(std::mem::take(&mut current));
            }
            for word in part.split_whitespace() {
                let known = !word.contains(['$', '`']);
                current.push(known.then(|| word.to_ascii_lowercase()));
            }
        }
    }
    commands.push(current);
    commands
}

/// What `nft flush` empties without losing the ruleset.
///
/// The rest are `ruleset`, `table` and `chain`. A word that is none of these
/// is not read.
const NFT_FLUSH_OBJECTS: [&str; 3] = ["set", "map", "meter"];

/// What `nft delete` and `nft destroy` remove that is not a table or chain.
const NFT_DELETE_OBJECTS: [&str; 12] = [
    "rule",
    "set",
    "map",
    "element",
    "flowtable",
    "counter",
    "quota",
    "limit",
    "ct",
    "synproxy",
    "secmark",
    "meter",
];

/// Returns whether one `nft` command empties or removes the firewall's rules.
///
/// A dynamic command also counts.
fn nft_empties(command: &[NftWord]) -> bool {
    let Some(verb) = command.first() else {
        return false;
    };
    let Some(verb) = verb else { return true };
    let safe: &[&str] = match verb.as_str() {
        "flush" => &NFT_FLUSH_OBJECTS,
        "delete" | "destroy" => &NFT_DELETE_OBJECTS,
        _ => return false,
    };
    match command.get(1) {
        None => false,
        Some(None) => true,
        Some(Some(object)) => !safe.contains(&object.as_str()),
    }
}

/// Returns whether a `pfctl -F` modifier, which may be abbreviated, is `all`, `rules` or `nat`.
fn flushes(modifier: &str) -> bool {
    let modifier = modifier.to_ascii_lowercase();
    ["all", "rules", "nat"]
        .iter()
        .any(|name| name.starts_with(&modifier))
}

/// Returns the program's name without the suffix of its legacy and nftables builds.
pub(super) fn base_name(key: &str) -> &str {
    key.strip_suffix("-legacy")
        .or_else(|| key.strip_suffix("-nft"))
        .unwrap_or(key)
}

/// Returns whether `iptables` arguments name a command (`-A`, `-L`, `--flush`).
///
/// The program refuses a second one, so once a command is named a dynamic
/// argument cannot add one: without one, it may be any (`iptables $flag`). A
/// bundle is read up to its first letter that takes a value (`-nL`, but not
/// `-jACCEPT`).
fn names_tables_command(args: &[Arg]) -> bool {
    const COMMANDS: [&str; 13] = [
        "append",
        "check",
        "delete",
        "insert",
        "replace",
        "list",
        "list-rules",
        "flush",
        "zero",
        "new-chain",
        "delete-chain",
        "policy",
        "rename-chain",
    ];
    args.iter()
        .filter_map(Arg::known)
        .take_while(|text| *text != "--")
        .any(|text| match text.strip_prefix("--") {
            Some(name) => {
                let name = name.split('=').next().unwrap_or(name);
                COMMANDS.iter().any(|full| is_option(name, full, 3))
            }
            None => text.strip_prefix('-').is_some_and(|bundle| {
                bundle
                    .chars()
                    .take_while(|letter| !"tpsdiojgmcwW".contains(*letter))
                    .any(|letter| "ACDIRLSFZNXPE".contains(letter))
            }),
        })
}

/// The programs that read the rules of a firewall as `iptables` does.
pub(super) const TABLES: [&str; 4] = ["iptables", "ip6tables", "ebtables", "arptables"];

/// Returns whether `key` is the `-restore` of one of [`TABLES`].
///
/// Such a program loads a whole ruleset (`iptables-restore`,
/// `iptables-legacy-restore`).
pub(super) fn is_restore(key: &str) -> bool {
    key.strip_suffix("-restore")
        .is_some_and(|name| TABLES.contains(&base_name(name)))
}

impl Checker<'_> {
    /// Judges `iptables`, and `ebtables` and `arptables`, which take the same commands.
    ///
    /// It finds these:
    /// - emptying the rules (`ebtables --init-table` too);
    /// - deleting a chain;
    /// - an ACCEPT policy;
    /// - a rule that lets everything in.
    pub(super) fn judge_iptables(&mut self, args: &[Arg]) {
        let flushes = has_flag(args, Some('F'), None)
            || has_long(args, "flush", 2)
            || has_long(args, "init-table", 2);
        let deletes = has_flag(args, Some('X'), None) || has_long(args, "delete-chain", 8);
        let accepts = self.accepts_by_default(args);
        if flushes || deletes || accepts {
            self.add_finding(Rule::SystemSettings, "changes the firewall", None);
        } else if firewall::opens_everything(args) {
            self.add_finding(Rule::SystemSettings, firewall::OPENS, None);
        } else if !names_tables_command(args) && args.iter().any(|arg| arg.known().is_none()) {
            self.add_finding(Rule::SystemSettings, FIREWALL_UNKNOWN, None);
        }
    }

    /// Judges `firewall-cmd`.
    ///
    /// It finds panic mode, the default zone and a zone that accepts everything.
    /// It also reads the direct interface, whose pass-through and rules are
    /// iptables arguments.
    pub(super) fn judge_firewall_cmd(&mut self, args: &[Arg]) {
        if has_long(args, "panic-on", 8) || has_long(args, "set-default-zone", 7) {
            self.add_finding(Rule::SystemSettings, "changes the firewall", None);
            return;
        }
        if let Some(rule) = firewall::direct_rule(args) {
            self.judge_iptables(&rule);
            return;
        }
        if firewall::zone_opens(args) {
            self.add_finding(Rule::SystemSettings, firewall::OPENS, None);
        } else if unknown_option(args, firewall_cmd_valued) {
            self.add_finding(Rule::SystemSettings, FIREWALL_UNKNOWN, None);
        }
    }

    /// Returns whether `-P chain ACCEPT` (or `--policy`) lets everything in by default.
    ///
    /// A dynamic policy counts too. The chain may be attached (`-PINPUT`,
    /// `-nPINPUT`, `--policy=INPUT`). The policy is then the next argument, not
    /// the one after. `OUTPUT` accepting is the default, so it is not read.
    fn accepts_by_default(&self, args: &[Arg]) -> bool {
        let args: Vec<&Arg> = args
            .iter()
            .take_while(|arg| arg.known() != Some("--"))
            .collect();
        for (at, arg) in args.iter().enumerate() {
            let Some(text) = arg.known() else { continue };
            let attached = if let Some(name) = text.strip_prefix("--") {
                let (name, value) = name
                    .split_once('=')
                    .map_or((name, None), |(name, value)| (name, Some(value)));
                if !is_option(name, "policy", 2) {
                    continue;
                }
                value
            } else {
                let Some(bundle) = text.strip_prefix('-') else {
                    continue;
                };
                let Some(p) = bundle.find('P') else { continue };
                Some(&bundle[p + 1..]).filter(|rest| !rest.is_empty())
            };
            let (chain, policy) = match attached {
                Some(chain) => (Some(chain), args.get(at + 1)),
                None => (
                    args.get(at + 1).and_then(|arg| arg.known()),
                    args.get(at + 2),
                ),
            };
            if chain.is_some_and(|chain| chain.eq_ignore_ascii_case("output")) {
                return false;
            }
            return policy.is_some_and(|policy| {
                policy
                    .known()
                    .is_none_or(|text| text.eq_ignore_ascii_case("accept"))
            });
        }
        false
    }

    /// Judges `nft`, which reads its joined arguments as one command line.
    ///
    /// So `nft 'flush ruleset'` and `nft flush ruleset` are the same, and `;`
    /// starts another command. A command that empties the ruleset, removes a
    /// table or chain, or names something not read, is risky. So is a chain
    /// whose policy lets everything in. So is a ruleset loaded with `-f` or `-i`
    /// that may add anything.
    pub(super) fn judge_nft(&mut self, at: usize, unit: &Unit) {
        let args = unit.args.as_slice();
        let words = getopt_operands(args, "fIDd", &["file", "includepath", "define", "debug"]);
        // Under `-j` the operands are JSON, which is not read: any object or
        // array in them could hold a flush.
        let json = short_options(args, "fIDd")
            .iter()
            .any(|(letter, _)| *letter == 'j')
            || has_long(args, "json", 1);
        let holds_json = json
            && words.iter().any(|arg| match arg {
                Arg::Known(text) | Arg::Template { text, .. } => text.contains(['{', '[']),
                Arg::Unknown(_) | Arg::Input | Arg::Null => false,
            });
        let commands = nft_commands(&words);
        if holds_json || commands.iter().any(|command| nft_empties(command)) {
            self.add_finding(Rule::SystemSettings, "changes the firewall", None);
        } else if firewall::nft_opens(&commands) {
            self.add_finding(Rule::SystemSettings, firewall::OPENS, None);
        } else if self.nft_may_load_rules(at, unit) {
            self.add_finding(Rule::SystemSettings, firewall::REPLACES, None);
        }
    }

    pub(super) fn judge_ufw(&mut self, args: &[Arg]) {
        let words = operands(args, &[]);
        let reason = match first_word(&words) {
            FirstOperand::Missing => None,
            FirstOperand::Unknown => Some("changes the firewall"),
            FirstOperand::Is(sub) => match sub.as_str() {
                "disable" => Some("turns the firewall off"),
                "reset" => Some("resets the firewall's rules"),
                // `default allow` opens incoming traffic unless it names
                // `outgoing`, which is ufw's own default.
                "default" => {
                    let allows = words.get(1).is_none_or(|arg| {
                        arg.known()
                            .is_none_or(|text| text.eq_ignore_ascii_case("allow"))
                    });
                    let outgoing = words.get(2).is_some_and(|arg| {
                        arg.known()
                            .is_some_and(|text| text.eq_ignore_ascii_case("outgoing"))
                    });
                    (allows && !outgoing).then_some(firewall::OPENS)
                }
                _ => firewall::ufw_opens(&words).then_some(firewall::OPENS),
            },
        };
        if let Some(reason) = reason {
            self.add_finding(Rule::SystemSettings, reason, None);
        }
    }

    /// Judges `pfctl`.
    ///
    /// `pfctl -d` turns the firewall off. `-F` flushes what its modifier names:
    /// all, the rules or the translation rules. The modifier may be abbreviated
    /// and attached (`-Fa`, `-qFrules`). `-f` replaces the rules with what it
    /// loads, unless `-n` only parses it.
    pub(super) fn judge_pfctl(&mut self, args: &[Arg]) {
        let mut risky = false;
        let mut loads = false;
        let mut parses = false;
        for (letter, given) in short_options(args, PFCTL_VALUED) {
            risky |= match (letter, given) {
                ('d', _) => true,
                ('F', ShortOptionValue::Attached(modifier)) => flushes(modifier),
                ('F', ShortOptionValue::Next(modifier)) => modifier.known().is_none_or(flushes),
                _ => false,
            };
            loads |= letter == 'f';
            parses |= letter == 'n';
        }
        if risky {
            self.add_finding(Rule::SystemSettings, "changes the firewall", None);
        } else if loads && !parses {
            self.add_finding(Rule::SystemSettings, firewall::REPLACES, None);
        } else if unknown_option(args, |text| takes_value(text, PFCTL_VALUED, &[])) {
            self.add_finding(Rule::SystemSettings, FIREWALL_UNKNOWN, None);
        }
    }

    pub(super) fn judge_socketfilterfw(&mut self, args: &[Arg]) {
        let off = args
            .iter()
            .position(|arg| {
                arg.known()
                    .is_some_and(|text| text.eq_ignore_ascii_case("--setglobalstate"))
            })
            .is_some_and(|at| match args.get(at + 1) {
                Some(state) => state.known().is_none_or(|text| {
                    ["off", "0", "no", "false"]
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(text))
                }),
                None => false,
            });
        if off {
            self.add_finding(Rule::SystemSettings, "turns the firewall off", None);
        } else if unknown_option(args, socketfilterfw_valued) {
            self.add_finding(Rule::SystemSettings, FIREWALL_UNKNOWN, None);
        }
    }
}
