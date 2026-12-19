//! What the firewall programs load and add beyond a flush or a policy.
//!
//! They load a ruleset from a file or from the program's input, which
//! replaces the rules, and a rule that lets everything in.

use super::filters::{nft_commands, NftWord};
use super::options::{getopt_operands, has_long, is_option, short_options, ShortOptionValue};
use crate::detect::data::feeding;
use crate::detect::Checker;
use crate::launch::is_stdin;
use crate::unit::{Arg, Unit};

/// The reason of a load that replaces the rules.
pub(in crate::detect) const REPLACES: &str = "replaces the firewall's rules";

/// The reason of a rule that opens the firewall.
pub(in crate::detect) const OPENS: &str = "lets everything through the firewall";

/// A value given to an option.
enum FirewallValue<'a> {
    /// None was given.
    Missing,
    /// It is dynamic.
    Unknown,
    /// Its text.
    Is(&'a str),
}

impl<'a> FirewallValue<'a> {
    fn of(arg: Option<&'a Arg>) -> Self {
        match arg {
            None => Self::Missing,
            Some(arg) => arg.known().map_or(Self::Unknown, Self::Is),
        }
    }

    /// Returns whether it is one of `names`, ignoring case, or dynamic.
    fn may_be(&self, names: &[&str]) -> bool {
        match self {
            Self::Missing => false,
            Self::Unknown => true,
            Self::Is(text) => names.iter().any(|name| name.eq_ignore_ascii_case(text)),
        }
    }
}

/// Returns whether an address list (`a,b`) matches every address.
///
/// It does with `any` or `anywhere`, or with an address whose mask keeps no
/// bit of it. Such a mask is a prefix length of 0 (`/0`, `/00`) or a mask of zeros
/// (`/0.0.0.0`), whatever the address before it says (`1.2.3.4/0`,
/// `::0/0`).
fn anywhere(text: &str) -> bool {
    text.split(',').any(|part| {
        part.eq_ignore_ascii_case("any")
            || part.eq_ignore_ascii_case("anywhere")
            || part.rsplit_once('/').is_some_and(|(_, mask)| {
                mask.chars().all(|c| matches!(c, '0' | '.' | ':')) && mask.contains(['0', ':'])
            })
    })
}

/// Returns whether a protocol, by name or number, reaches every service.
///
/// A protocol that means all of them does, and so do TCP and UDP. `icmp` and
/// the like do not.
fn every_service(protocol: &str) -> bool {
    ["all", "0", "tcp", "6", "udp", "17", "any"]
        .iter()
        .any(|name| name.eq_ignore_ascii_case(protocol))
}

/// What an `iptables` rule is, read from its options.
#[derive(Default)]
struct Added<'a> {
    /// The chain it is added to (`-A`, `-I`, `-R`).
    ///
    /// It is `Some(Unknown)` when dynamic.
    chain: Option<FirewallValue<'a>>,
    /// Its target (`-j`); a `-g` goes to a chain, which is not a verdict.
    target: Option<FirewallValue<'a>>,
    /// Whether anything narrows what it matches.
    narrowed: bool,
    /// How many dynamic words it holds that are no option's value.
    ///
    /// Each may be a match. While no target is named, each may also be the target
    /// (`-jACCEPT`).
    unknown: usize,
}

impl<'a> Added<'a> {
    /// Reads one option, `name`, given `value`.
    ///
    /// `name` is a long name or a letter. `value` is the rest of a bundle, an
    /// `=value`, or the next argument, taken only when used. It returns how many
    /// values it takes: `value` first, then the arguments after it.
    fn option(&mut self, name: &Opt<'_>, value: FirewallValue<'a>) -> usize {
        let is = |full: &str, least: usize, letter: Option<char>| match name {
            Opt::Long(long) => is_option(long, full, least),
            Opt::Short(short) => Some(*short) == letter,
        };
        if is("append", 2, Some('A')) || is("insert", 3, Some('I')) || is("replace", 3, Some('R')) {
            self.chain = Some(value);
        } else if is("jump", 1, Some('j')) {
            self.target = Some(value);
        } else if is("goto", 2, Some('g')) {
            self.target = Some(FirewallValue::Is("goto"));
        } else if is("source", 2, Some('s'))
            || is("src", 2, None)
            || is("destination", 3, Some('d'))
            || is("dst", 2, None)
        {
            self.narrowed |= !matches!(value, FirewallValue::Is(text) if anywhere(text));
        } else if is("in-interface", 3, Some('i')) || is("out-interface", 2, Some('o')) {
            // `+` names every interface.
            self.narrowed |= !matches!(value, FirewallValue::Is("+"));
        } else if is("set-counters", 3, Some('c')) {
            // Counters to start from, not a match: `-c PKTS BYTES`, or
            // `-c PKTS,BYTES` in one word.
            return match value {
                FirewallValue::Is(text) if text.contains(',') => 1,
                _ => 2,
            };
        } else if is("protocol", 2, Some('p')) {
            self.narrowed |= !matches!(value, FirewallValue::Is(text) if every_service(text));
        } else if is("match", 2, Some('m')) {
            // A comment matches every packet.
            self.narrowed |=
                !matches!(value, FirewallValue::Is(text) if text.eq_ignore_ascii_case("comment"));
        } else if is("table", 2, Some('t'))
            || is("wait-interval", 6, Some('W'))
            || is("modprobe", 2, Some('M'))
            || is("comment", 3, None)
        {
            return 1;
        } else if is("verbose", 1, Some('v'))
            || is("numeric", 2, Some('n'))
            || is("exact", 1, Some('x'))
            || is("line-numbers", 1, None)
            || is("ipv4", 4, Some('4'))
            || is("ipv6", 4, Some('6'))
            || is("wait", 4, Some('w'))
        {
            return 0;
        } else {
            // A match (`--dport 22`, `-f`), and anything not read.
            self.narrowed = true;
            return 0;
        }
        1
    }

    /// Returns whether the rule lets every packet into the machine or through it.
    fn opens(&self) -> bool {
        let into = self
            .chain
            .as_ref()
            .is_some_and(|chain| chain.may_be(&["INPUT", "FORWARD"]));
        // With no target named, one dynamic word may be it, and the others may
        // narrow the rule.
        let (accepts, matches) = match &self.target {
            Some(target) => (target.may_be(&["ACCEPT"]), self.unknown),
            None => (self.unknown > 0, self.unknown.saturating_sub(1)),
        };
        into && accepts && !self.narrowed && matches == 0
    }
}

/// An option as written: a long name, or one letter of a bundle.
enum Opt<'a> {
    Long(&'a str),
    Short(char),
}

/// Returns whether `args` for `iptables` add a rule that accepts everything coming in.
///
/// `ebtables` and `arptables` count too. The rule ACCEPTs on the input or
/// forward chain. It has no match, or only these:
/// - matches of everything (`-s 0.0.0.0/0`, `-i +`, a comment);
/// - matches of every service (`-p all`, `-p tcp`);
/// - counters to start from (`-c 0 0`).
///
/// A dynamic match is taken to narrow it, as a rule's other values are. But
/// while the rule names no target, a dynamic word may be the target (`iptables
/// -I INPUT $x`, with `$x` as `-jACCEPT`).
pub(super) fn opens_everything(args: &[Arg]) -> bool {
    let mut rule = Added::default();
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            // A dynamic word may be a match, or the target.
            rule.unknown += 1;
            continue;
        };
        if text == "--" {
            break;
        }
        if text == "!" {
            rule.narrowed = true;
            continue;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            let value = match attached {
                Some(value) => FirewallValue::Is(value),
                None => FirewallValue::of(iter.peek().copied()),
            };
            let used = rule.option(&Opt::Long(name), value);
            let after = if attached.is_some() {
                used.saturating_sub(1)
            } else {
                used
            };
            for _ in 0..after {
                iter.next();
            }
            continue;
        }
        let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) else {
            // A rule number, or an operand not read.
            continue;
        };
        for (at, letter) in bundle.char_indices() {
            let rest = &bundle[at + letter.len_utf8()..];
            let value = if rest.is_empty() {
                FirewallValue::of(iter.peek().copied())
            } else {
                FirewallValue::Is(rest)
            };
            let used = rule.option(&Opt::Short(letter), value);
            if used > 0 {
                let after = if rest.is_empty() { used } else { used - 1 };
                for _ in 0..after {
                    iter.next();
                }
                break;
            }
        }
    }
    rule.opens()
}

/// Returns the values `args` give the long option `full`, up to `--`.
///
/// A prefix of it of at least `least` letters counts too. The forms are
/// `--name=value` and `--name value`.
fn long_values<'a>(args: &'a [Arg], full: &str, least: usize) -> Vec<FirewallValue<'a>> {
    let mut found = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        // `--name=$value` names the option, with a dynamic value.
        let (text, holes) = match arg {
            Arg::Known(text) => (text.as_str(), false),
            Arg::Template { text, .. } => (text.as_str(), true),
            Arg::Unknown(_) | Arg::Input | Arg::Null => continue,
        };
        if text == "--" {
            break;
        }
        let Some(long) = text.strip_prefix("--") else {
            continue;
        };
        let (name, attached) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        if name.contains(['$', '`']) || holes && attached.is_none() {
            continue;
        }
        if is_option(name, full, least) {
            found.push(match attached {
                None => FirewallValue::of(iter.next()),
                Some(_) if holes => FirewallValue::Unknown,
                Some(value) => FirewallValue::Is(value),
            });
        }
    }
    found
}

/// Returns the iptables arguments of `firewall-cmd --direct`:
///
/// - what `--passthrough FAMILY ARGS` (and `--add-passthrough`) hands iptables
/// - the rule `--add-rule FAMILY TABLE CHAIN PRIORITY ARGS` inserts, as `-t
///   TABLE -I CHAIN ARGS`
///
/// It is `None` when it has neither.
pub(super) fn direct_rule(args: &[Arg]) -> Option<Vec<Arg>> {
    for (at, arg) in args.iter().enumerate() {
        let Some(long) = arg.known().and_then(|text| text.strip_prefix("--")) else {
            continue;
        };
        let (name, attached) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        // The family is the value, or the next argument.
        let after = if attached.is_some() { at + 1 } else { at + 2 };
        let rest = args.get(after..).unwrap_or_default();
        if is_option(name, "passthrough", 4) || is_option(name, "add-passthrough", 7) {
            return Some(rest.to_vec());
        }
        if is_option(name, "add-rule", 6) {
            let (Some(table), Some(chain)) = (rest.first(), rest.get(1)) else {
                return Some(Vec::new());
            };
            let mut rule = vec![
                Arg::Known("-t".to_string()),
                table.clone(),
                Arg::Known("-I".to_string()),
                chain.clone(),
            ];
            rule.extend(rest.iter().skip(3).cloned());
            return Some(rule);
        }
    }
    None
}

/// Returns whether `firewall-cmd` lets everything in through a zone.
///
/// It does with a target of ACCEPT (`--set-target=ACCEPT`). It also does with
/// a source of anywhere added to the trusted zone. A dynamic value may be
/// either.
pub(super) fn zone_opens(args: &[Arg]) -> bool {
    let accepts = long_values(args, "set-target", 5)
        .iter()
        .any(|target| target.may_be(&["ACCEPT"]));
    let everyone = long_values(args, "add-source", 10)
        .iter()
        .any(|source| match source {
            FirewallValue::Missing => false,
            FirewallValue::Unknown => true,
            FirewallValue::Is(text) => anywhere(text),
        });
    let trusted = long_values(args, "zone", 2)
        .iter()
        .any(|zone| zone.may_be(&["trusted"]));
    accepts || everyone && trusted
}

/// A piece of an `nft` command line, read for the chains it sets.
#[derive(Clone, Copy)]
enum RulePiece<'a> {
    /// A word: its text, or `None` when it is dynamic.
    Word(Option<&'a str>),
    /// Marks `{`, which opens a block.
    Open,
    /// Marks `}`, which closes one.
    Close,
    /// The end of a command (`;`, a newline).
    ///
    /// Inside a block it ends one of its statements.
    End,
}

/// Returns the pieces of `commands`.
///
/// A brace is a piece of its own wherever it is in a word (`{policy`,
/// `accept}`).
fn pieces(commands: &[Vec<NftWord>]) -> Vec<RulePiece<'_>> {
    let mut pieces = Vec::new();
    for command in commands {
        for word in command {
            let Some(word) = word else {
                pieces.push(RulePiece::Word(None));
                continue;
            };
            let mut rest = word.as_str();
            while let Some(at) = rest.find(['{', '}']) {
                if at > 0 {
                    pieces.push(RulePiece::Word(Some(&rest[..at])));
                }
                pieces.push(if rest[at..].starts_with('{') {
                    RulePiece::Open
                } else {
                    RulePiece::Close
                });
                rest = &rest[at + 1..];
            }
            if !rest.is_empty() {
                pieces.push(RulePiece::Word(Some(rest)));
            }
        }
        pieces.push(RulePiece::End);
    }
    pieces
}

/// Returns whether an `nft` command line lets everything in.
///
/// It does with a chain whose policy is accept. It also does with a rule that
/// accepts everything on the input chain.
pub(super) fn nft_opens(commands: &[Vec<NftWord>]) -> bool {
    commands.iter().any(|command| nft_rule_opens(command)) || policy_opens(&pieces(commands))
}

/// Returns whether a chain's policy accepts on a hook that lets things in.
///
/// A dynamic policy counts as accepting. The hook is the one named in the same
/// chain, unless that is `output` or `postrouting`. The chain's type must not
/// be `nat` or `route`, which do not filter. What a chain sets ends with the
/// command it is in, or at the next `chain` word. So a hook of one chain does
/// not carry over to another.
fn policy_opens(pieces: &[RulePiece<'_>]) -> bool {
    let mut depth = 0_usize;
    let mut hook: Option<Option<&str>> = None;
    let mut kind: Option<Option<&str>> = None;
    for (at, piece) in pieces.iter().enumerate() {
        let next = match pieces.get(at + 1) {
            Some(RulePiece::Word(word)) => Some(*word),
            _ => None,
        };
        match piece {
            RulePiece::Open => depth += 1,
            RulePiece::Close => depth = depth.saturating_sub(1),
            RulePiece::End if depth > 0 => {}
            RulePiece::End | RulePiece::Word(Some("chain")) => {
                hook = None;
                kind = None;
            }
            RulePiece::Word(Some("hook")) => hook = next,
            RulePiece::Word(Some("type")) => kind = next,
            RulePiece::Word(Some("policy")) => {
                let accepts = match next {
                    None => false,
                    Some(None) => true,
                    Some(Some(policy)) => policy == "accept",
                };
                let leaves = matches!(hook, Some(Some("output" | "postrouting")));
                let filters = !matches!(kind, Some(Some("nat" | "route")));
                if accepts && !leaves && filters {
                    return true;
                }
            }
            RulePiece::Word(_) => {}
        }
    }
    false
}

/// The families `nft` names a table with.
const NFT_FAMILIES: [&str; 6] = ["ip", "ip6", "inet", "arp", "bridge", "netdev"];

/// Skips the value of a statement's option in `words`.
///
/// The value is one word, or a string in double quotes split across words
/// (`comment "let in"`).
fn skip_value<'a>(words: &mut impl Iterator<Item = Option<&'a str>>) {
    let Some(Some(first)) = words.next() else {
        return;
    };
    let Some(open) = first.strip_prefix('"') else {
        return;
    };
    if open.ends_with('"') {
        return;
    }
    for word in words.by_ref() {
        if word.is_some_and(|word| word.ends_with('"')) {
            return;
        }
    }
}

/// Returns whether an `nft` command adds a rule that accepts everything on the input chain.
///
/// The command is `add`, `insert` or `replace rule [FAMILY] TABLE CHAIN`. The
/// chain is named `input` or `forward` (in any case), or is dynamic. Its
/// statements are `accept`, and only `counter`, `log`, a `comment` or an
/// address match of anywhere (`ip saddr 0.0.0.0/0`). Any other statement
/// narrows it, and so does a dynamic word, as for `iptables`.
fn nft_rule_opens(command: &[NftWord]) -> bool {
    let mut words = command.iter().map(Option::as_deref).peekable();
    if !matches!(words.next(), Some(Some("add" | "insert" | "replace")))
        || words.next() != Some(Some("rule"))
    {
        return false;
    }
    if matches!(words.peek(), Some(Some(family)) if NFT_FAMILIES.contains(family)) {
        words.next();
    }
    let into = match (words.next(), words.next()) {
        (Some(_), Some(None)) => true,
        (Some(_), Some(Some(chain))) => matches!(chain, "input" | "forward"),
        _ => false,
    };
    if !into {
        return false;
    }
    let mut accepts = false;
    while let Some(word) = words.next() {
        match word {
            // Where the rule goes.
            Some("handle" | "position" | "index") => {
                words.next();
            }
            Some("accept") => accepts = true,
            Some("counter") => {
                while matches!(words.peek(), Some(Some("packets" | "bytes"))) {
                    words.next();
                    words.next();
                }
            }
            Some("log") => {
                while matches!(
                    words.peek(),
                    Some(Some(
                        "prefix" | "level" | "group" | "snaplen" | "queue-threshold" | "flags"
                    ))
                ) {
                    words.next();
                    skip_value(&mut words);
                }
            }
            Some("comment") => skip_value(&mut words),
            Some("ip" | "ip6") => {
                let address = matches!(words.next(), Some(Some("saddr" | "daddr")));
                let everywhere = matches!(words.next(), Some(Some(text)) if anywhere(text));
                if !address || !everywhere {
                    return false;
                }
            }
            _ => return false,
        }
    }
    accepts
}

/// Returns whether `ufw` operands (`allow from any`) let everything in.
///
/// They do with an `allow`, also after `insert N`, `prepend` or `route`. It
/// must be from anywhere to anywhere, in, over every protocol or TCP or UDP.
/// Nothing else may narrow it: a port, an interface, an application. A dynamic
/// source or protocol may be any.
pub(super) fn ufw_opens(words: &[&Arg]) -> bool {
    let lower = |arg: &&Arg| arg.known().map(str::to_ascii_lowercase);
    let mut words = words.iter().map(lower).peekable();
    loop {
        match words.next().flatten().as_deref() {
            Some("insert") => {
                words.next();
            }
            Some("prepend" | "route") => {}
            Some("allow") => break,
            _ => return false,
        }
    }
    let mut extended = false;
    while let Some(word) = words.next() {
        match word.as_deref() {
            Some("in" | "log" | "log-all") => {}
            Some("comment") => {
                words.next();
            }
            Some("proto") => match words.next() {
                Some(Some(protocol)) if every_service(&protocol) => {}
                Some(None) => {}
                _ => return false,
            },
            Some("from" | "to") => {
                extended = true;
                match words.next() {
                    Some(Some(address)) if anywhere(&address) => {}
                    Some(None) => {}
                    _ => return false,
                }
            }
            _ => return false,
        }
    }
    extended
}

/// Returns whether `netsh advfirewall firewall` operands add a rule that lets everything in.
///
/// They add one with `add rule`, `dir=in` and `action=allow`, not disabled
/// (`enable=no`). Nothing may narrow it:
/// - no program;
/// - no service, port, address or interface type but `any`;
/// - no remote computers or users;
/// - no security asked for;
/// - a protocol that reaches every service.
///
/// A dynamic operand may narrow it, as for `iptables`.
pub(in crate::detect) fn netsh_opens(args: &[Arg]) -> bool {
    let Some(words) = args
        .iter()
        .map(|arg| arg.known().map(str::to_ascii_lowercase))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    if !words
        .windows(2)
        .any(|pair| pair[0] == "add" && pair[1] == "rule")
    {
        return false;
    }
    let mut inbound = false;
    let mut allows = false;
    for word in &words {
        let Some((key, value)) = word.split_once('=') else {
            continue;
        };
        let narrows = match key {
            "dir" => {
                inbound = value == "in";
                false
            }
            "action" => {
                allows = value == "allow";
                false
            }
            "enable" => value == "no",
            "protocol" => !every_service(value),
            "localport" | "remoteport" | "service" | "interfacetype" => value != "any",
            "localip" | "remoteip" => !anywhere(value),
            "security" => value != "notrequired",
            "program" | "rmtcomputergrp" | "rmtusrgrp" => true,
            _ => false,
        };
        if narrows {
            return false;
        }
    }
    inbound && allows
}

/// Returns whether a ruleset `nft` loads adds nothing.
///
/// It adds nothing when every command lists. A `#` that starts a word comments
/// out the rest of its line, but only on a line with no quote, where it may be
/// inside a string.
fn nft_lists_only(text: &str) -> bool {
    let mut stripped = String::new();
    for line in text.lines() {
        let line = match line.find('#') {
            Some(at)
                if !line.contains(['"', '\''])
                    && line[..at].chars().last().is_none_or(char::is_whitespace) =>
            {
                &line[..at]
            }
            _ => line,
        };
        stripped.push_str(line);
        stripped.push('\n');
    }
    nft_commands(&[&Arg::Known(stripped)])
        .iter()
        .all(|command| match command.first() {
            None => true,
            Some(verb) => verb.as_deref() == Some("list"),
        })
}

/// Returns whether a ruleset `iptables-restore` loads adds nothing.
///
/// It holds blank and comment lines only. A table named, even empty, is
/// flushed.
fn restore_adds_nothing(text: &str) -> bool {
    text.lines().all(|line| {
        let line = line.trim();
        line.is_empty() || line.starts_with('#')
    })
}

/// Returns whether a `cat` reads its input and nothing else.
///
/// None of its arguments is a file but `-` and the input's own names.
fn reads_only_input(unit: &Unit) -> bool {
    unit.args.iter().all(|arg| {
        arg.known()
            .is_some_and(|text| is_stdin(text) || text.starts_with('-'))
    })
}

/// What a load reads.
#[derive(Clone, Copy, PartialEq)]
enum LoadSource {
    /// Nothing is loaded.
    Nothing,
    /// The program's input.
    Input,
    /// A file, which is not read (or a dynamic file).
    File,
}

impl LoadSource {
    /// Returns the source of a load from `file`, after loads from `self`.
    ///
    /// A file outweighs the input.
    fn and(self, file: &FirewallValue<'_>) -> Self {
        let source = match file {
            FirewallValue::Missing => return self,
            FirewallValue::Is(name) if is_stdin(name) => Self::Input,
            FirewallValue::Is(_) | FirewallValue::Unknown => Self::File,
        };
        if self == Self::File {
            self
        } else {
            source
        }
    }
}

impl Checker<'_> {
    /// Returns the text the unit at `at` reads from its input.
    ///
    /// It is given when the line shows all of it.
    ///
    /// The text is a here-string or here-document of plain text, or what the
    /// `echo` and `printf` of the stage before it say.
    ///
    /// `None` when any of it is a file, is dynamic, or nothing on the line
    /// feeds it.
    fn texts_fed_to(&mut self, at: usize, unit: &Unit) -> Option<Vec<String>> {
        if matches!(unit.stdin, Some(ref arg) if arg.known().is_none()) {
            return None;
        }
        if self
            .split
            .redirects()
            .iter()
            .any(|redirect| redirect.input && redirect.units.contains(&at))
        {
            return None;
        }
        let mut texts = Vec::new();
        for text in self.split.text_fed_to(at) {
            texts.push(text.known()?.to_string());
        }
        if let Some(key) = feeding(unit) {
            let producers = self.pipeline_index.units_at(key).to_vec();
            for producer in producers {
                let unit = self.split.unit(producer)?;
                let says = match unit.key().as_deref() {
                    Some("echo" | "printf" | "write-output") => true,
                    // A `cat` passes on only the plain text fed to it.
                    Some("cat") => {
                        reads_only_input(unit)
                            && matches!(unit.stdin, Some(Arg::Known(_)))
                            && !self.split.redirects().iter().any(|redirect| {
                                redirect.input && redirect.units.contains(&producer)
                            })
                    }
                    _ => false,
                };
                if !says {
                    return None;
                }
            }
            for text in self.stage_output(key).iter() {
                texts.push(text.known()?.to_string());
            }
        }
        (!texts.is_empty()).then_some(texts)
    }

    /// Returns whether what the unit at `at` loads from `source` may add rules.
    ///
    /// `adds_nothing` reads text that is on the line.
    fn loads_may_add_rules(
        &mut self,
        at: usize,
        unit: &Unit,
        source: LoadSource,
        adds_nothing: fn(&str) -> bool,
    ) -> bool {
        match source {
            LoadSource::Nothing => false,
            LoadSource::File => true,
            LoadSource::Input => self
                .texts_fed_to(at, unit)
                .is_none_or(|texts| !texts.iter().all(|text| adds_nothing(text))),
        }
    }

    /// Returns whether `nft -f FILE` or `nft -i` may add firewall rules.
    ///
    /// They load a ruleset from a file or the input. `-c` only checks it.
    pub(super) fn nft_may_load_rules(&mut self, at: usize, unit: &Unit) -> bool {
        let args = unit.args.as_slice();
        let shorts = short_options(args, "fIDd");
        if shorts.iter().any(|(letter, _)| *letter == 'c') || has_long(args, "check", 2) {
            return false;
        }
        let mut source = LoadSource::Nothing;
        for (letter, given) in &shorts {
            source = match (letter, given) {
                ('f', ShortOptionValue::Attached(file)) => source.and(&FirewallValue::Is(file)),
                ('f', ShortOptionValue::Next(file)) => source.and(&FirewallValue::of(Some(file))),
                ('i', _) => source.and(&FirewallValue::Is("-")),
                _ => source,
            };
        }
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            let Some(text) = arg.known() else { continue };
            if text == "--" {
                break;
            }
            let Some(long) = text.strip_prefix("--") else {
                continue;
            };
            let (name, attached) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            if is_option(name, "file", 2) {
                let file =
                    attached.map_or_else(|| FirewallValue::of(iter.next()), FirewallValue::Is);
                source = source.and(&file);
            } else if is_option(name, "interactive", 3) {
                source = source.and(&FirewallValue::Is("-"));
            }
        }
        self.loads_may_add_rules(at, unit, source, nft_lists_only)
    }

    /// Returns whether `iptables-restore` or its kin may add firewall rules.
    ///
    /// They load the ruleset in a file operand, or else their input. `-t` only
    /// tests it, and `-h` and `-V` print its help and version.
    pub(super) fn restore_may_load_rules(&mut self, at: usize, unit: &Unit) -> bool {
        let args = unit.args.as_slice();
        let loads_nothing = short_options(args, "TWM")
            .iter()
            .any(|(letter, _)| matches!(letter, 't' | 'h' | 'V'))
            || has_long(args, "test", 2)
            || has_long(args, "help", 1)
            || has_long(args, "version", 4);
        if loads_nothing {
            return false;
        }
        let files = getopt_operands(args, "TWM", &["table", "wait-interval", "modprobe"]);
        let source = if files.iter().all(|file| file.known().is_some_and(is_stdin)) {
            LoadSource::Input
        } else {
            LoadSource::File
        };
        self.loads_may_add_rules(at, unit, source, restore_adds_nothing)
    }
}
