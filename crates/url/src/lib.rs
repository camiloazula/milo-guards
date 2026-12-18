//! Reads a URL an agent is about to fetch and says whether it is safe.
//!
//! [`judge`] says whether a URL is safe to fetch without asking, or risky
//! and why. [`judge_address`] judges the address a fetch connected to, with
//! the same tables.
//!
//! A fetch is a read-only call a caller lets run unasked, and the shell guard
//! never sees it. What matters about one is few and well known:
//!
//! - the machine itself and its neighbours;
//! - the cloud metadata services that hand out credentials;
//! - a URL that carries a password;
//! - a scheme that is not the web.
//!
//! The classic way past such a check is a differently spelled address
//! (`http://2130706433/`, `http://0x7f.1/`, `http://[::ffff:127.0.0.1]/`), so
//! the guard judges the host a WHATWG URL parser reads, never the text.
//!
//! - **The parser decides the host**. All of these become one host before
//!   it is judged. They are decimal, octal, hex and shortened IPv4, IPv6 with
//!   an IPv4 inside, percent-escapes, full-width digits and the ideographic
//!   full stop, and international names. A spelling where another client
//!   could read another host is [`Rule::Unreadable`]. Examples are a
//!   backslash, `http:/host`, a percent sign in the host, and an IPv4 address
//!   spelled any way but four plain numbers.
//! - **The host is public only by a whitelist.** A public name, or an address
//!   in none of the special ranges. A host this cannot place is a finding,
//!   never safe.
//! - **No lookup.** A name is judged by its spelling alone. A public name
//!   whose own DNS points at a private address cannot be seen without one.
//!   So the caller, which makes the connection, judges the address it
//!   connected to with [`judge_address`]. It uses the same tables and the
//!   same reading.
//!
//! What cannot be read is risky: an empty URL, a control character, a URL too
//! long, one the parser rejects. Nothing here touches the network or the
//! file system. A `file:` URL's path is placed against the [`Paths`] the
//! caller passes, by its spelling, like any other path.
//!
//! ```
//! use milo_guards_url::{judge, Rule};
//! use milo_guards_core::Paths;
//!
//! let paths = Paths::new("/work/app", "/home/me", ["/work/app"]);
//!
//! assert!(judge("https://docs.rs/url", &paths).is_safe());
//!
//! let assessment = judge("http://2130706433:9090/admin", &paths);
//! let finding = &assessment.findings()[0];
//! assert_eq!(finding.rule, Rule::LocalAddress);
//! assert_eq!(finding.reason, "fetches your own machine");
//! assert_eq!(finding.target.as_deref(), Some("127.0.0.1"));
//!
//! // The password is never echoed.
//! let assessment = judge("https://me:hunter2@example.com/", &paths);
//! assert_eq!(assessment.findings()[0].rule, Rule::Credentials);
//! assert_eq!(assessment.findings()[0].target.as_deref(), Some("https://…@example.com/"));
//! ```
//!
//! A public name can still point at this machine or a metadata service. So
//! the caller judges the address the connection went to, with the same
//! rules. It does so once it has connected, and before it sends the
//! request. [`judge_address`] says where the address must come from:
//!
//! ```
//! use milo_guards_url::{judge, judge_address, Rule};
//! use milo_guards_core::Paths;
//!
//! let paths = Paths::new("/work/app", "/home/me", ["/work/app"]);
//!
//! // The name is public; its DNS answered with the metadata service.
//! assert!(judge("https://metadata.example.org/", &paths).is_safe());
//! let assessment = judge_address("169.254.169.254");
//! assert_eq!(assessment.findings()[0].rule, Rule::Metadata);
//! assert_eq!(assessment.findings()[0].target.as_deref(), Some("169.254.169.254"));
//! ```

mod address;
mod file;
mod host;
mod shape;
mod tables;

use address::Written;
use host::Verdict;
pub use milo_guards_core::{Link, Links, Paths, Protected, ProtectedKind, Secret};
use shape::HostKind;
use tables::MAX_URL;
use url::{Host, Url};

/// What [`judge`] concluded about a URL, or [`judge_address`] about an address.
///
/// It is safe, or risky with every finding.
pub type Assessment = milo_guards_core::Assessment<Rule>;

/// One reason a URL or an address is risky.
///
/// It holds:
///
/// - the rule that found it;
/// - what fetching it would do, in a few words a permission prompt can show
///   (`fetches your own machine`);
/// - the part of the URL it is about. That is the host or the address as the
///   parser reads it, the scheme, the file's path, or the URL with the
///   user-info replaced.
///
/// Never the password, and never a copy of an unreadable URL or address.
pub type Finding = milo_guards_core::Finding<Rule>;

/// The rules a URL is judged by.
///
/// Each finding names one.
///
/// This enum is exhaustive on purpose: a rule added here breaks every caller's
/// `match` at compile time. So each caller decides what to do with the new
/// rule, rather than meeting it as an unhandled case at run time. The list
/// [`Rule::ALL`] holds every rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rule {
    /// The host is not public.
    ///
    /// It is one of:
    ///
    /// - this machine: `127.0.0.0/8`, `::1`, `0.0.0.0`, `localhost` and what
    ///   is under it;
    /// - a machine on the local network: private, link-local, shared and
    ///   unique-local addresses, a name with no dot, a name under `.local`,
    ///   `.internal`, `.home.arpa`, `.lan` and the like;
    /// - a range no public host has: documentation, benchmarking, multicast,
    ///   reserved;
    /// - a name from a service that answers with the address it is asked for
    ///   (`nip.io`).
    ///
    /// An IPv4 address carried inside an IPv6 one (mapped, compatible, NAT64,
    /// 6to4) is judged by the IPv4 address inside it.
    LocalAddress,
    /// The host is a cloud metadata service, which hands out the machine's
    /// credentials.
    ///
    /// It wins over [`Rule::LocalAddress`], so the reason says what it is.
    Metadata,
    /// The URL carries a user name or a password.
    Credentials,
    /// A `file:` URL.
    ///
    /// A page fetch is not how a file is meant to be read; the reason says
    /// where the path lands.
    LocalFile,
    /// A scheme other than `http`, `https` and `file`.
    Scheme,
    /// The URL or the address cannot be read, or can be read as two hosts.
    ///
    /// That is a text that is empty, holds a control character, or is too
    /// long. It is also a text that is not a URL, or not an address (a name
    /// given to [`judge_address`]). And it is a host name no resolver reads
    /// one way, or a spelling another client would read differently.
    Unreadable,
}

impl Rule {
    /// Every rule, in the order the design page lists them.
    pub const ALL: [Self; 6] = [
        Self::LocalAddress,
        Self::Metadata,
        Self::Credentials,
        Self::LocalFile,
        Self::Scheme,
        Self::Unreadable,
    ];

    /// The rule's stable name on the wire.
    ///
    /// It never changes once a caller uses it, whatever the variant is called
    /// in code.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::LocalAddress => "local_address",
            Self::Metadata => "metadata",
            Self::Credentials => "credentials",
            Self::LocalFile => "local_file",
            Self::Scheme => "scheme",
            Self::Unreadable => "unreadable",
        }
    }
}

impl milo_guards_core::RuleName for Rule {
    const ALL: &'static [Self] = &Rule::ALL;

    fn name(self) -> &'static str {
        Rule::name(self)
    }
}

fn finding(rule: Rule, reason: impl Into<String>, target: Option<String>) -> Finding {
    Finding {
        rule,
        reason: reason.into(),
        target,
        instead: None,
    }
}

/// An answer that says the URL cannot be read, and never repeats it.
///
/// What cannot be read may hold a password.
fn unreadable(why: &str) -> Assessment {
    Assessment::Risky(vec![finding(Rule::Unreadable, why, None)])
}

/// Whether `url` is safe to fetch without asking, or risky and why.
///
/// `paths` is for a `file:` URL, whose path is placed like any other path,
/// and for nothing else.
///
/// Safe is a public host over `http` or `https`, whatever the port, path or
/// query, and however an address is spelled when it comes out public.
/// Anything else has a finding for each thing found, in the order the URL
/// reads: the scheme, the user-info, the host.
#[must_use = "the assessment is the answer: it says whether the URL is safe to fetch"]
pub fn judge(url: &str, paths: &Paths) -> Assessment {
    let text = match readable(url) {
        Ok(text) => text,
        Err(unread) => return unread,
    };
    let Ok(parsed) = Url::parse(text) else {
        return unreadable("cannot be read as a URL");
    };

    let mut findings = Vec::new();
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https" | "file") {
        findings.push(finding(
            Rule::Scheme,
            format!("uses the {scheme} scheme, which is not a web page"),
            Some(scheme.to_string()),
        ));
    }
    if let Some(masked) = credentials(&parsed) {
        findings.push(masked);
    }
    if scheme == "file" {
        let read = file::judge_file_url(&parsed, paths);
        findings.push(finding(Rule::LocalFile, read.reason, Some(read.path)));
    }
    let host_kind = judge_host(&parsed, &mut findings);
    // A name the parser and an IDNA2003 client read differently is judged as
    // both, and is unreadable itself.
    if let Some(older) = shape::written_host(text).and_then(shape::idna2003) {
        if let Ok(host) = Host::parse(&older) {
            push_verdict(&host, &mut findings);
        }
        findings.push(finding(
            Rule::Unreadable,
            "spells a name that older clients read differently",
            None,
        ));
    }
    if matches!(scheme, "http" | "https") {
        if let Some(why) = shape::odd(text, scheme, host_kind) {
            findings.push(finding(Rule::Unreadable, why.to_string(), None));
        }
    }

    findings.into_iter().collect()
}

/// Returns `text` trimmed of the white space around it.
///
/// When the text cannot be read, it returns that answer instead.
///
/// It cannot be read when it is empty, longer than a URL is read, or holds a
/// control character. Both [`judge`] and [`judge_address`] read their text
/// with it, so a host is read the same way by both.
fn readable(text: &str) -> Result<&str, Assessment> {
    // White space around a URL changes no host: the parser drops it, and a
    // client that does not fails to read the URL at all.
    let text = text.trim_matches([' ', '\t', '\n', '\r', '\x0c']);
    if text.is_empty() {
        return Err(unreadable("is empty"));
    }
    if text.len() > MAX_URL {
        return Err(unreadable("is too long to read"));
    }
    // A tab or a newline inside a URL is dropped by the parser and kept by a
    // client that does not; any other control character is no part of one.
    if text.chars().any(char::is_control) {
        return Err(unreadable("holds a control character"));
    }
    Ok(text)
}

/// Whether an IP address a fetch connects to is safe to fetch from.
///
/// The `address` is safe to fetch from without asking, or risky and why.
///
/// A risky address is [`Rule::LocalAddress`] or [`Rule::Metadata`]. The
/// tables, the rules and the reasons are those [`judge`] gives the same
/// address as a URL's host. The finding's target is the address as the
/// parser writes it (`127.0.0.1`, `[::1]`).
///
/// It is for what [`judge`] cannot see: a public name whose own DNS points at
/// this machine, the local network or a metadata service.
///
/// 1. Judge the URL with [`judge`].
/// 2. Then judge the address of the connection actually used. Do it after
///    the connection is made, and before any byte of the request is sent.
///    After the response is too late.
///
/// Where a client tries several addresses (IPv4 and IPv6 raced), it is the
/// one the connection was made to. A redirect's URL goes through [`judge`]
/// again, and the address of each connection it opens through this.
///
/// An address the caller resolved itself is the address of the connection
/// only with pinning:
///
/// - resolve the name once;
/// - judge every address the lookup gave;
/// - connect to a judged address as a literal, never to the name again.
///
/// A second lookup, the client's own or a library's, can answer another
/// address (DNS rebinding). Behind an HTTP or SOCKS proxy this check cannot
/// help: the connection's peer is the proxy, and the proxy resolves the
/// destination unseen. There, enforce it at the proxy, or resolve, judge and
/// hand the proxy the judged literal.
///
/// The address is text, read by the URL parser as a URL's host is read. So
/// every spelling of an address [`judge`] reads in a host is read here, and
/// gets the same answer. `judge_address("0x7f.1:80")` is what
/// `judge("http://0x7f.1:80/")` is, and `judge_address("::1")` what
/// `judge("http://[::1]/")` is.
///
/// The two part on the cautious side only:
///
/// - A text that holds what a URL holds around its host is not an address:
///   `/`, `?`, `#`, `\`, `@` (`8.8.8.8/32`, `user@127.0.0.1`).
/// - A zone is no part of a URL.
///
/// Some IPv4 addresses are spelled any way but four plain decimal numbers:
/// `0x7f.1`, `2130706433`, `127.1`, `127.0.0.1.`, leading zeros, full-width
/// digits, percent-escapes. Such an address is judged by the address the
/// parser reads. It is [`Rule::Unreadable`] as well, as other clients read
/// it differently. An IPv4 address carried in an IPv6 one (mapped,
/// compatible, NAT64, 6to4) is judged by the IPv4 address inside. Teredo is
/// not public.
///
/// Around the address, these are read:
///
/// - the white space [`judge`] trims;
/// - a port after an IPv4 address or an IPv6 one in brackets
///   (`127.0.0.1:80`, `[::1]:443`);
/// - brackets (`[::1]`);
/// - an IPv6 zone (`fe80::1%eth0`), which names a link of this machine and
///   is not judged.
///
/// A zone is read on an address that is a finding. On a public address it
/// is [`Rule::Unreadable`]: a text with a `%` is never safe. An IPv6 address
/// with no brackets has no port: every colon is part of it. A port is not
/// judged.
///
/// Anything else is [`Rule::Unreadable`], never safe, with no target:
///
/// - an empty text;
/// - a name (`localhost`, `example.com`);
/// - a URL;
/// - a port over 65535;
/// - a zone that is not letters, digits, `-`, `_` and `.`;
/// - a control character;
/// - a digit the parser does not read as an ASCII one (it reads full-width
///   digits, not Arabic-Indic ones);
/// - a text longer than a URL is read (8 192 bytes).
///
/// ```
/// use milo_guards_url::{judge_address, Rule};
///
/// assert!(judge_address("93.184.216.34").is_safe());
/// assert!(judge_address("2606:2800:220:1:248:1893:25c8:1946").is_safe());
///
/// let assessment = judge_address("169.254.169.254");
/// assert_eq!(assessment.findings()[0].rule, Rule::Metadata);
///
/// let assessment = judge_address("[::ffff:127.0.0.1]:8080");
/// let finding = &assessment.findings()[0];
/// assert_eq!(finding.rule, Rule::LocalAddress);
/// assert_eq!(finding.reason, "fetches your own machine");
/// assert_eq!(finding.target.as_deref(), Some("[::ffff:7f00:1]"));
///
/// // A name is not an address: it is judged as a URL's host by `judge`.
/// assert_eq!(judge_address("localhost").findings()[0].rule, Rule::Unreadable);
/// ```
#[must_use = "the assessment is the answer: it says whether the address is safe to connect to"]
pub fn judge_address(address: &str) -> Assessment {
    let text = match readable(address) {
        Ok(text) => text,
        Err(unread) => return unread,
    };
    let host = match address::split(text) {
        Some(Written::V4(written)) => match Host::parse(written) {
            Ok(host @ Host::Ipv4(_)) => Some((host, written, false)),
            _ => None,
        },
        Some(Written::V6 { address, zoned }) => match Host::parse(&format!("[{address}]")) {
            Ok(host @ Host::Ipv6(_)) => Some((host, address, zoned)),
            _ => None,
        },
        None => None,
    };
    let Some((host, written, zoned)) = host else {
        return unreadable("is not an address");
    };
    let mut findings = Vec::new();
    let host_kind = push_verdict(&host, &mut findings);
    if let Some(why) = shape::odd_host(written, host_kind) {
        findings.push(finding(Rule::Unreadable, why, None));
    }
    // A zone is read only on an address that is already a finding. On a
    // public one it names no link. A `%` in a host is what `judge` calls
    // unreadable, since a reader that undoes escapes reads `%40` as `@`. A
    // text with a `%` is never safe.
    if zoned && findings.is_empty() {
        findings.push(finding(Rule::Unreadable, shape::ODD, None));
    }
    findings.into_iter().collect()
}

/// A finding when the URL carries a user name or a password.
///
/// Its target is the URL with the user-info replaced by `…`. It is built from
/// what the parser read, so that no spelling of the password is left in it.
/// With nothing safe to show, it has no target.
fn credentials(parsed: &Url) -> Option<Finding> {
    if parsed.username().is_empty() && parsed.password().is_none() {
        return None;
    }
    let mut bare = parsed.clone();
    let cleared = bare.set_username("").is_ok() && bare.set_password(None).is_ok();
    let target = cleared
        .then(|| {
            let text = bare.as_str();
            let at = text.find("://")? + 3;
            Some(format!("{}…@{}", &text[..at], &text[at..]))
        })
        .flatten();
    Some(finding(
        Rule::Credentials,
        "sends a user name or a password in the URL",
        target,
    ))
}

/// Judges the host of `parsed`, and returns whether it is an IPv4 address.
///
/// It pushes what it finds to `findings`.
fn judge_host(parsed: &Url, findings: &mut Vec<Finding>) -> HostKind {
    let Some(host) = parsed.host() else {
        return HostKind::Other;
    };
    // A host of a scheme the parser does not know is kept as text; read it
    // the way a web host is read.
    let host: Host<String> = match host {
        Host::Domain(name) => {
            let Ok(host) = Host::parse(name) else {
                findings.push(finding(
                    Rule::Unreadable,
                    "has a host name that cannot be read",
                    None,
                ));
                return HostKind::Other;
            };
            host
        }
        other => other.to_owned(),
    };
    push_verdict(&host, findings)
}

/// Judges `host`, and returns whether it is an IPv4 address.
///
/// It pushes what it finds to `findings`.
fn push_verdict(host: &Host<String>, findings: &mut Vec<Finding>) -> HostKind {
    let (verdict, kind) = match host {
        Host::Domain(name) => (host::name(name), HostKind::Other),
        Host::Ipv4(address) => (host::v4(address.octets()), HostKind::Ipv4),
        Host::Ipv6(address) => (host::v6(address.segments()), HostKind::Other),
    };
    let target = Some(host.to_string());
    match verdict {
        Verdict::Public => {}
        Verdict::Local(reach) => findings.push(finding(Rule::LocalAddress, reach.reason(), target)),
        Verdict::Metadata(provider) => findings.push(finding(
            Rule::Metadata,
            format!("fetches the cloud metadata service ({provider}), which hands out credentials"),
            target,
        )),
        Verdict::Unreadable(why) => findings.push(finding(Rule::Unreadable, why, None)),
    }
    kind
}

/// The README's example, compiled and run with the doctests.
///
/// So the example cannot drift from the code. Only rustdoc's doctest pass reads
/// the file, so building this crate never needs the README.
#[cfg(doctest)]
#[allow(
    clippy::disallowed_macros,
    reason = "the README include is read by rustdoc's doctest pass only"
)]
#[doc = include_str!("../README.md")]
mod readme {}
