//! The files `curl` and `wget` write besides the download: what they log, and
//! the state they keep; and what `aria2c` runs, reads its options from and
//! writes besides the download.

use super::send;
use crate::unit::{long_named, option_values, written_option, Arg};
use crate::Shell;

/// The short options of curl that take a value, so that a value's letters in
/// a cluster are not read as options.
const CURL_VALUED: &str = "AbcCdDeEFHKmoPQrtTuUwxXyYz";

/// The long options of curl that name a file it writes.
const CURL_LONG: [&str; 10] = [
    "dump-header",
    "cookie-jar",
    "trace",
    "trace-ascii",
    "stderr",
    "etag-save",
    "hsts",
    "alt-svc",
    "libcurl",
    "ssl-sessions",
];

/// The long option of curl whose format may write a file.
const CURL_WRITE_OUT: &str = "write-out";

/// The long options of wget (and of wget2) that name a file it writes.
const WGET_LONG: [&str; 8] = [
    "output-file",
    "append-output",
    "save-cookies",
    "rejected-log",
    "hsts-file",
    "hpkp-file",
    "tls-session-file",
    "ocsp-file",
];

/// The long options of wget2 that name the file it writes its statistics to,
/// `[FORMAT:]FILE`; `--stats-all` too, a file only after `=`.
const WGET_STATS: [&str; 6] = [
    "stats-dns",
    "stats-ocsp",
    "stats-server",
    "stats-site",
    "stats-tls",
    "stats-all",
];

/// The long options of wget2 that load a plugin, a library it runs.
pub(super) const WGET_PLUGINS: [&str; 3] = ["plugin", "plugin-dirs", "plugin-opt"];

/// The long option of wget that names the prefix of the archive it writes.
const WGET_WARC: &str = "warc-file";

/// Every other long option of curl (8.x), so that a name written as the start
/// of one is not read as the start of an option that writes a file: `--ssl`
/// is its own option, not `--ssl-sessions`.
const CURL_OTHER: &[&str] = &[
    "abstract-unix-socket",
    "anyauth",
    "append",
    "aws-sigv4",
    "basic",
    "ca-native",
    "cacert",
    "capath",
    "cert",
    "cert-status",
    "cert-type",
    "ciphers",
    "compressed",
    "compressed-ssh",
    "config",
    "connect-timeout",
    "connect-to",
    "continue-at",
    "cookie",
    "create-dirs",
    "create-file-mode",
    "crlf",
    "crlfile",
    "curves",
    "data",
    "data-ascii",
    "data-binary",
    "data-raw",
    "data-urlencode",
    "delegation",
    "digest",
    "digest-ie",
    "disable",
    "disable-eprt",
    "disable-epsv",
    "disallow-username-in-url",
    "dns-interface",
    "dns-ipv4-addr",
    "dns-ipv6-addr",
    "dns-servers",
    "doh-cert-status",
    "doh-insecure",
    "doh-url",
    "dump-ca-embed",
    "ech",
    "egd-file",
    "engine",
    "eprt",
    "epsv",
    "etag-compare",
    "expect100-timeout",
    "fail",
    "fail-early",
    "fail-with-body",
    "false-start",
    "follow",
    "form",
    "form-escape",
    "form-string",
    "ftp-account",
    "ftp-alternative-to-user",
    "ftp-create-dirs",
    "ftp-method",
    "ftp-pasv",
    "ftp-port",
    "ftp-pret",
    "ftp-skip-pasv-ip",
    "ftp-ssl-ccc",
    "ftp-ssl-ccc-mode",
    "ftp-ssl-control",
    "get",
    "globoff",
    "happy-eyeballs-timeout-ms",
    "haproxy-clientip",
    "haproxy-protocol",
    "head",
    "header",
    "help",
    "hostpubmd5",
    "hostpubsha256",
    "http0.9",
    "http1.0",
    "http1.1",
    "http2",
    "http2-prior-knowledge",
    "http3",
    "http3-only",
    "ignore-content-length",
    "insecure",
    "interface",
    "ip-tos",
    "ipfs-gateway",
    "ipv4",
    "ipv6",
    "json",
    "junk-session-cookies",
    "keepalive-cnt",
    "keepalive-time",
    "key",
    "key-type",
    "krb",
    "limit-rate",
    "list-only",
    "local-port",
    "location",
    "location-trusted",
    "login-options",
    "mail-auth",
    "mail-from",
    "mail-rcpt",
    "mail-rcpt-allowfails",
    "manual",
    "max-filesize",
    "max-redirs",
    "max-time",
    "metalink",
    "mptcp",
    "negotiate",
    "netrc",
    "netrc-file",
    "netrc-optional",
    "next",
    "no-alpn",
    "no-buffer",
    "no-clobber",
    "no-keepalive",
    "no-npn",
    "no-progress-meter",
    "no-sessionid",
    "noproxy",
    "ntlm",
    "ntlm-wb",
    "oauth2-bearer",
    "output",
    "output-dir",
    "parallel",
    "parallel-immediate",
    "parallel-max",
    "parallel-max-host",
    "pass",
    "path-as-is",
    "pinnedpubkey",
    "post301",
    "post302",
    "post303",
    "preproxy",
    "progress-bar",
    "proto",
    "proto-default",
    "proto-redir",
    "proxy",
    "proxy-anyauth",
    "proxy-basic",
    "proxy-ca-native",
    "proxy-cacert",
    "proxy-capath",
    "proxy-cert",
    "proxy-cert-type",
    "proxy-ciphers",
    "proxy-crlfile",
    "proxy-digest",
    "proxy-header",
    "proxy-http2",
    "proxy-insecure",
    "proxy-key",
    "proxy-key-type",
    "proxy-negotiate",
    "proxy-ntlm",
    "proxy-pass",
    "proxy-pinnedpubkey",
    "proxy-service-name",
    "proxy-ssl-allow-beast",
    "proxy-ssl-auto-client-cert",
    "proxy-tls13-ciphers",
    "proxy-tlsauthtype",
    "proxy-tlspassword",
    "proxy-tlsuser",
    "proxy-tlsv1",
    "proxy-user",
    "proxy1.0",
    "proxytunnel",
    "pubkey",
    "quote",
    "random-file",
    "range",
    "rate",
    "raw",
    "referer",
    "remote-header-name",
    "remote-name",
    "remote-name-all",
    "remote-time",
    "remove-on-error",
    "request",
    "request-target",
    "resolve",
    "retry",
    "retry-all-errors",
    "retry-connrefused",
    "retry-delay",
    "retry-max-time",
    "sasl-authzid",
    "sasl-ir",
    "service-name",
    "show-error",
    "show-headers",
    "silent",
    "skip-existing",
    "socks4",
    "socks4a",
    "socks5",
    "socks5-basic",
    "socks5-gssapi",
    "socks5-gssapi-nec",
    "socks5-gssapi-service",
    "socks5-hostname",
    "speed-limit",
    "speed-time",
    "ssl",
    "ssl-allow-beast",
    "ssl-auto-client-cert",
    "ssl-no-revoke",
    "ssl-reqd",
    "ssl-revoke-best-effort",
    "sslv2",
    "sslv3",
    "styled-output",
    "suppress-connect-headers",
    "tcp-fastopen",
    "tcp-nodelay",
    "telnet-option",
    "tftp-blksize",
    "tftp-no-options",
    "time-cond",
    "tls-earlydata",
    "tls-max",
    "tls13-ciphers",
    "tlsauthtype",
    "tlspassword",
    "tlsuser",
    "tlsv1",
    "tlsv1.0",
    "tlsv1.1",
    "tlsv1.2",
    "tlsv1.3",
    "tr-encoding",
    "trace-config",
    "trace-ids",
    "trace-time",
    "unix-socket",
    "upload-file",
    "upload-flags",
    "url",
    "url-query",
    "use-ascii",
    "user",
    "user-agent",
    "variable",
    "verbose",
    "version",
    "vlan-priority",
    "xattr",
];

/// Every other long option of wget, as [`CURL_OTHER`] is curl's. `hsts` is
/// the boolean beside `hsts-file`.
const WGET_OTHER: &[&str] = &[
    "accept",
    "accept-regex",
    "adjust-extension",
    "ask-password",
    "auth-no-challenge",
    "backup-converted",
    "backups",
    "base",
    "bind-address",
    "bind-dns-address",
    "body-data",
    "body-file",
    "ca-certificate",
    "ca-directory",
    "cache",
    "certificate",
    "certificate-type",
    "check-certificate",
    "choose-config",
    "ciphers",
    "config",
    "connect-timeout",
    "content-disposition",
    "content-on-error",
    "continue",
    "convert-file-only",
    "convert-links",
    "cookies",
    "crl-file",
    "cut-dirs",
    "debug",
    "default-page",
    "delete-after",
    "directories",
    "directory-prefix",
    "dns-cache",
    "dns-servers",
    "domains",
    "dont-remove-listing",
    "egd-file",
    "exclude-directories",
    "exclude-domains",
    "execute",
    "follow-ftp",
    "follow-tags",
    "force-directories",
    "force-html",
    "ftp-password",
    "ftp-stmlf",
    "ftp-user",
    "ftps-clear-data-connection",
    "ftps-fallback-to-ftp",
    "ftps-implicit",
    "ftps-resume-ssl",
    "glob",
    "header",
    "help",
    "hsts",
    "html-extension",
    "http-keep-alive",
    "http-password",
    "http-user",
    "https-only",
    "ignore-case",
    "ignore-length",
    "ignore-tags",
    "include-directories",
    "inet4-only",
    "inet6-only",
    "input-file",
    "input-metalink",
    "iri",
    "keep-badhash",
    "keep-session-cookies",
    "level",
    "limit-rate",
    "load-cookies",
    "local-encoding",
    "max-redirect",
    "metalink-index",
    "metalink-over-http",
    "method",
    "mirror",
    "netrc",
    "output-document",
    "page-requisites",
    "passive-ftp",
    "password",
    "pinnedpubkey",
    "post-data",
    "post-file",
    "prefer-family",
    "preferred-location",
    "preserve-permissions",
    "private-key",
    "private-key-type",
    "progress",
    "proxy",
    "proxy-password",
    "proxy-user",
    "quiet",
    "quota",
    "random-file",
    "random-wait",
    "read-timeout",
    "recursive",
    "referer",
    "regex-type",
    "reject",
    "reject-regex",
    "relative",
    "remote-encoding",
    "remove-listing",
    "report-speed",
    "restrict-file-names",
    "retr-symlinks",
    "retry-connrefused",
    "retry-on-host-error",
    "retry-on-http-error",
    "save-headers",
    "secure-protocol",
    "server-response",
    "show-progress",
    "span-hosts",
    "spider",
    "start-pos",
    "strict-comments",
    "timeout",
    "timestamping",
    "tries",
    "trust-server-names",
    "unlink",
    "use-askpass",
    "use-server-timestamps",
    "user",
    "user-agent",
    "verbose",
    "version",
    "wait",
    "waitretry",
    "warc-cdx",
    "warc-compression",
    "warc-dedup",
    "warc-digests",
    "warc-header",
    "warc-keep-log",
    "warc-max-size",
    "warc-tempdir",
    "xattr",
];

/// How many words gcloud's release track takes: one for `alpha`, `beta` or
/// `preview` as the first operand of `gcloud`, which stands before the
/// command group (`gcloud beta storage cp`) and changes nothing of what the
/// command does; none for any other word or program. A global option before
/// it (`gcloud --project p alpha storage`) is not an operand, so the track
/// is still the first.
pub(super) fn gcloud_track(key: &str, first: Option<&str>) -> usize {
    usize::from(key == "gcloud" && matches!(first, Some("alpha" | "beta" | "preview")))
}

/// A word of the line of a copy tool that names a place of this machine
/// written as a remote one, as the place: rclone's `:local:PATH` (the
/// `local` backend, with or without options before the second colon, which
/// may hold quoted colons: `:local,copy_links:PATH`), and the `file://PATH`
/// of `gsutil` and `gcloud storage`, whose path is what follows the scheme
/// (a `localhost` host is this machine's). `None` for any other word.
pub(super) fn local_form(key: &str, arg: &Arg) -> Option<Arg> {
    let text = arg.known()?;
    let path = match key {
        "rclone" => {
            let spec = text.strip_prefix(':')?;
            let mut quote = None;
            let end = spec.char_indices().find_map(|(at, c)| match (quote, c) {
                (Some(open), c) if c == open => {
                    quote = None;
                    None
                }
                (Some(_), _) => None,
                (None, '\'' | '"') => {
                    quote = Some(c);
                    None
                }
                (None, ':') => Some(at),
                _ => None,
            })?;
            let backend = spec[..end].split(',').next().unwrap_or_default();
            backend
                .eq_ignore_ascii_case("local")
                .then(|| spec[end + 1..].to_string())?
        }
        "gsutil" | "gcloud" => {
            let path = text.get(7..).filter(|_| {
                text.get(..7)
                    .is_some_and(|s| s.eq_ignore_ascii_case("file://"))
            })?;
            path.strip_prefix("localhost")
                .filter(|rest| rest.starts_with('/'))
                .unwrap_or(path)
                .to_string()
        }
        _ => return None,
    };
    Some(Arg::Known(if path.is_empty() {
        ".".to_string()
    } else {
        path
    }))
}

/// The short options of aria2c that take a value, so that a value's letters
/// in a cluster are not read as options.
pub(super) const ARIA2C_VALUED: &str = "dilojsxkmtUMTOu";

/// The long options of aria2c that run a program when a download starts,
/// stops, pauses, fails or completes.
const ARIA2C_HOOKS: [&str; 6] = [
    "on-bt-download-complete",
    "on-download-complete",
    "on-download-error",
    "on-download-pause",
    "on-download-start",
    "on-download-stop",
];

/// The long options of aria2c that name a file it takes options from: its
/// configuration (`--conf-path`), and the file of addresses (`--input-file`),
/// whose lines may carry options of their own.
const ARIA2C_OPTION_FILES: [&str; 2] = ["conf-path", "input-file"];

/// The long options of aria2c that name a file it writes besides the
/// download: its log, the cookies and the session it saves, the statistics of
/// its servers and the file of its DHT routing table.
const ARIA2C_LONG: [&str; 6] = [
    "log",
    "save-cookies",
    "save-session",
    "server-stat-of",
    "dht-file-path",
    "dht-file-path6",
];

/// The long options of aria2c that name where the download goes: the folder,
/// the name, and the names of the files of a torrent by their place in it.
const ARIA2C_WHERE: [&str; 3] = ["dir", "out", "index-out"];

/// The long options of aria2c that name a file it reads besides those it
/// takes options from: the cookies, the `netrc` and the keys and
/// certificates it presents.
const ARIA2C_READ: [&str; 6] = [
    "load-cookies",
    "netrc-path",
    "private-key",
    "certificate",
    "rpc-private-key",
    "rpc-certificate",
];

/// The options of aria2c the guard reads, in the order they are looked up
/// when a name is the start of more than one: an option that runs a program
/// before the files it takes options from, those before the ones that write.
fn aria2c_names() -> Vec<&'static str> {
    [
        ARIA2C_HOOKS.as_slice(),
        &ARIA2C_OPTION_FILES,
        &ARIA2C_LONG,
        &ARIA2C_WHERE,
        &ARIA2C_READ,
    ]
    .concat()
}

/// The options of aria2c with each long option written as the start of the
/// name of one the guard reads, as `getopt_long` reads it, read as the whole
/// name. The guard has not the table of every option of aria2c, so a start
/// of the name of more than one that it reads is the first of them, in the
/// order of [`aria2c_names`], the riskier reading: a name that is the start
/// of an option it does not read too is one aria2c refuses.
fn aria2c_expanded(args: &[Arg]) -> Vec<Arg> {
    let names = aria2c_names();
    let mut out = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg.known() == Some("--") {
            out.push(arg.clone());
            out.extend(iter.by_ref().cloned());
            break;
        }
        let Some(text) = arg.known().and_then(|text| text.strip_prefix("--")) else {
            // An option and a value only known when it runs, written as one
            // word (`--dir="$D"`, `-d"$D"`), is the option and its value.
            match attached_value("aria2c", arg) {
                Some((option, value)) => {
                    let full = option
                        .strip_prefix("--")
                        .and_then(|name| aria2c_full(name, &names));
                    out.push(Arg::Known(
                        full.map_or(option.clone(), |full| format!("--{full}")),
                    ));
                    out.push(value);
                }
                None => out.push(arg.clone()),
            }
            continue;
        };
        let (name, value) = text
            .split_once('=')
            .map_or((text, None), |(name, value)| (name, Some(value)));
        let full = aria2c_full(name, &names);
        out.push(match (full, value) {
            (Some(full), Some(value)) => Arg::Known(format!("--{full}={value}")),
            (Some(full), None) => Arg::Known(format!("--{full}")),
            (None, _) => arg.clone(),
        });
    }
    out
}

/// The option of `names` that `name`, a long option written without its `--`
/// and its value, is the whole or the start of: exactly, or the first of
/// those it starts.
fn aria2c_full<'a>(name: &str, names: &[&'a str]) -> Option<&'a str> {
    names
        .iter()
        .copied()
        .find(|full| *full == name)
        .or_else(|| {
            names
                .iter()
                .copied()
                .find(|full| !name.is_empty() && full.starts_with(name))
        })
}

/// The programs `aria2c` runs when a download starts, stops, pauses, fails
/// or completes (`--on-download-complete` and the others), by the value of
/// each of those options: aria2c runs the program with the download's number
/// and files as its arguments.
pub(crate) fn aria2c_hooks(args: &[Arg]) -> Vec<Arg> {
    let args = aria2c_expanded(args);
    option_values(&args, "", &ARIA2C_HOOKS, ARIA2C_VALUED)
        .into_iter()
        .filter(|hook| hook.known() != Some(""))
        .collect()
}

/// The files `aria2c` takes options from that the line does not show: its
/// `--conf-path` and `-i` (`--input-file`), `-` the input.
pub(super) fn aria2c_option_files(args: &[Arg]) -> Vec<Arg> {
    let args = aria2c_expanded(args);
    option_values(&args, "i", &ARIA2C_OPTION_FILES, ARIA2C_VALUED)
}

/// The files `aria2c` reads: those it takes options from, the cookies, the
/// `netrc` and the keys and certificates it presents; `-` is the input.
pub(super) fn aria2c_read_files(args: &[Arg]) -> Vec<Arg> {
    let args = aria2c_expanded(args);
    let mut files = option_values(&args, "i", &ARIA2C_OPTION_FILES, ARIA2C_VALUED);
    files.extend(option_values(&args, "", &ARIA2C_READ, ARIA2C_VALUED));
    files.retain(|file| file.known() != Some("-"));
    files
}

/// Whether `aria2c` is told not to read its configuration file (`--no-conf`).
pub(super) fn aria2c_no_conf(args: &[Arg]) -> bool {
    aria2c_expanded(args).iter().any(|arg| {
        arg.known()
            .is_some_and(|text| text == "--no-conf" || text.eq_ignore_ascii_case("--no-conf=true"))
    })
}

/// The files `aria2c` writes besides the download: its log (`-l`), the
/// cookies (`--save-cookies`) and the session (`--save-session`) it saves,
/// the statistics of its servers and the file of its DHT routing table.
/// `-`, the output a program writes to, is no file.
pub(super) fn aria2c_logged_to(args: &[Arg]) -> Vec<Arg> {
    let args = aria2c_expanded(args);
    let mut files = option_values(&args, "l", &ARIA2C_LONG, ARIA2C_VALUED);
    files.retain(|file| file.known() != Some("-"));
    files
}

/// The folder, the name and the names by place in a torrent (`INDEX=PATH`)
/// aria2c saves the download as: each of `--dir`, `--out` and `--index-out`
/// by the last value it is given, read as its option reads it.
pub(super) fn aria2c_where(args: &[Arg]) -> (Option<Arg>, Option<Arg>, Vec<Arg>) {
    let args = aria2c_expanded(args);
    let last = |short: &str, long: &str| option_values(&args, short, &[long], ARIA2C_VALUED).pop();
    // `-O 1=PATH`: the name is after the first `=`.
    let indexed = option_values(&args, "O", &["index-out"], ARIA2C_VALUED)
        .into_iter()
        .map(|value| match value.known() {
            Some(text) => Arg::Known(
                text.split_once('=')
                    .map_or(text, |(_, path)| path)
                    .to_string(),
            ),
            None => value,
        })
        .collect();
    (last("d", "dir"), last("o", "out"), indexed)
}

/// The options of `key` as the program reads them, written one way: the
/// option and its value as two words, the value only known when it runs
/// where it is written as one word with the option (see [`attached_value`]).
///
/// For curl, `--expand-NAME` is `--NAME`, whose value (curl 8.3 and later) has
/// each `{{variable}}` in it replaced where the line runs, so a value that
/// holds one is only known when it runs; a form with `=` is split into the
/// option and its value. For wget, each long option written as the start of
/// its name is the option it names, as getopt reads it: by any start of its
/// name that no other long option of wget is, and by its own name before any
/// longer one it starts; options end at `--`. Anything else is as it was.
pub(super) fn expanded(key: &str, args: &[Arg]) -> Vec<Arg> {
    match key {
        "curl" => curl_expanded(args),
        "wget" => wget_expanded(args),
        "aria2c" => aria2c_expanded(args),
        _ => args.to_vec(),
    }
}

/// The long options of curl that start with the name of one it reads a file
/// with, and that it has added since 8.5, the last version that takes any
/// start of the name of an option: a start of such a name is read as the
/// older option, which the older curl takes it for.
const CURL_NEWER: [&str; 1] = ["upload-flags"];

/// Every long option of curl whose start curl 8.5 and before take for it: the
/// whole of its names the guard knows, but the options added since.
pub(crate) fn curl_long_names() -> Vec<&'static str> {
    [CURL_LONG.as_slice(), &[CURL_WRITE_OUT], CURL_OTHER]
        .concat()
        .into_iter()
        .filter(|name| !CURL_NEWER.contains(name))
        .collect()
}

/// The options of curl, with each `--expand-NAME` read as `--NAME`.
fn curl_expanded(args: &[Arg]) -> Vec<Arg> {
    let mut out = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(rest) = arg.known().and_then(|text| text.strip_prefix("--expand-")) else {
            match attached_value("curl", arg) {
                Some((option, value)) => {
                    out.push(Arg::Known(option));
                    out.push(value);
                }
                None => out.push(arg.clone()),
            }
            continue;
        };
        let value = |text: &str| {
            if text.contains("{{") {
                Arg::Unknown(text.to_string())
            } else {
                Arg::Known(text.to_string())
            }
        };
        if let Some((name, attached)) = rest.split_once('=') {
            out.push(Arg::Known(format!("--{name}")));
            out.push(value(attached));
        } else {
            out.push(Arg::Known(format!("--{rest}")));
            match iter.next() {
                Some(Arg::Known(next)) => out.push(value(next)),
                Some(other) => out.push(other.clone()),
                None => {}
            }
        }
    }
    out
}

/// Every long option of wget, by name.
fn wget_names() -> Vec<&'static str> {
    [
        WGET_LONG.as_slice(),
        &[WGET_WARC],
        &WGET_STATS,
        &WGET_PLUGINS,
        WGET_OTHER,
    ]
    .concat()
}

/// The options of wget, each long option by its whole name and each value
/// attached to its option split from it.
fn wget_expanded(args: &[Arg]) -> Vec<Arg> {
    let names = wget_names();
    let mut out = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg.known() == Some("--") {
            out.push(arg.clone());
            out.extend(iter.by_ref().cloned());
            break;
        }
        if let Some(text) = arg.known().and_then(|text| text.strip_prefix("--")) {
            let (name, value) = text
                .split_once('=')
                .map_or((text, None), |(name, value)| (name, Some(value)));
            out.push(match (long_named(name, &names), value) {
                (Some(full), Some(value)) => Arg::Known(format!("--{full}={value}")),
                (Some(full), None) => Arg::Known(format!("--{full}")),
                (None, _) => arg.clone(),
            });
            continue;
        }
        match attached_value("wget", arg) {
            Some((option, value)) => {
                let name = option.strip_prefix("--");
                let full = name.and_then(|name| long_named(name, &names));
                out.push(Arg::Known(
                    full.map_or(option.clone(), |full| format!("--{full}")),
                ));
                out.push(value);
            }
            None => out.push(arg.clone()),
        }
    }
    out
}

/// An option of curl or wget written as one word that is only known when it
/// runs (`-d@"$F"`, `--upload-file="$F"`, `-sT"$F"`, `"-T$F"`, wget's
/// `-O"$F"`, `-qo"$F"`, `--output-file="$F"`), as the option and its value as
/// two words, the value as it is written and only known when it runs: the
/// option is the same whether its value is a word of its own or attached to
/// it. `None` for a word that is not an option with a value attached to it,
/// or whose name is not all written.
fn attached_value(key: &str, arg: &Arg) -> Option<(String, Arg)> {
    let text = written_option(arg)?;
    if let Some(long) = text.strip_prefix("--") {
        let (name, value) = long.split_once('=')?;
        let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        return plain.then(|| (format!("--{name}"), Arg::Unknown(value.to_string())));
    }
    let (valued, sent) = match key {
        "curl" => (send::CURL_VALUES, "dFTH"),
        "aria2c" => (ARIA2C_VALUED, ""),
        _ => (send::WGET_VALUES, ""),
    };
    for (at, letter) in text.char_indices().skip(1) {
        if !letter.is_ascii_alphanumeric() {
            return None;
        }
        if valued.contains(letter) || sent.contains(letter) {
            let end = at + letter.len_utf8();
            let value = &text[end..];
            return (!value.is_empty())
                .then(|| (text[..end].to_string(), Arg::Unknown(value.to_string())));
        }
    }
    None
}

/// The options of `key` with each long option of the files it writes that is
/// written as the start of its name read as the whole, as getopt reads it:
/// by any start of its name that no other option of the program is, and by
/// its own name before any longer one it starts.
fn whole_names(key: &str, args: &[Arg]) -> Vec<Arg> {
    let curl = key == "curl";
    let (writers, others) = if curl {
        (
            [CURL_LONG.as_slice(), &[CURL_WRITE_OUT]].concat(),
            CURL_OTHER.to_vec(),
        )
    } else {
        (
            [WGET_LONG.as_slice(), &[WGET_WARC], &WGET_STATS[..5]].concat(),
            [WGET_OTHER, &WGET_PLUGINS, &["stats-all"]].concat(),
        )
    };
    args.iter()
        .map(|arg| {
            let Some(rest) = arg.known().and_then(|text| text.strip_prefix("--")) else {
                return arg.clone();
            };
            let (name, value) = rest
                .split_once('=')
                .map_or((rest, None), |(name, value)| (name, Some(value)));
            // An option of its own, or the start of more than the one.
            if name.is_empty() || others.iter().any(|other| other.starts_with(name)) {
                return arg.clone();
            }
            match (long_named(name, &writers), value) {
                (Some(full), Some(value)) => Arg::Known(format!("--{full}={value}")),
                (Some(full), None) => Arg::Known(format!("--{full}")),
                (None, _) => arg.clone(),
            }
        })
        .collect()
}

/// The files `curl` and `wget` write besides the download: what they log,
/// and the state they keep. curl's `-D` (`--dump-header`), `-c`
/// (`--cookie-jar`), `--trace`, `--trace-ascii`, `--stderr`, `--etag-save`,
/// `--hsts`, `--alt-svc`, `--libcurl`, `--ssl-sessions` and the `%output{FILE}`
/// of `-w`; wget's `-o` (`--output-file`), `-a` (`--append-output`),
/// `--save-cookies`, `--rejected-log`, `--hsts-file` and `--warc-file`, which
/// writes the archive `PREFIX.warc.gz`. Each value is read as the option's
/// value is: after `=`, attached, at the end of a cluster of flags, and a
/// long option by any start of its name that no other option of the program
/// is (curl's `--expand-NAME` options by their value only known when it runs
/// when it holds `{{`). A `-w` format only known when it runs may write any
/// file. `-`, the output a program writes to, is no file.
pub(crate) fn logged_to(key: &str, args: &[Arg], shell: Shell) -> Vec<Arg> {
    let curl = key == "curl";
    let (short, long, valued) = if curl {
        ("Dc", CURL_LONG.as_slice(), CURL_VALUED)
    } else {
        ("oa", WGET_LONG.as_slice(), send::WGET_VALUES)
    };
    let args = whole_names(key, &expanded(key, args));
    let mut files = option_values(&args, short, long, valued);
    if curl {
        // `-w '%output{FILE}'` (`%output{>>FILE}` appends) writes a file.
        for format in write_outs(&args) {
            match format.known() {
                Some(text) => files.extend(written_by_format(text)),
                None if holds_expansion(format.text(), shell) => files.push(format),
                None => {}
            }
        }
    } else {
        // wget2's statistics files, `[FORMAT:]FILE`, and `--stats-all`'s, a file
        // only when it is written after `=`.
        let unformatted = |value: &str| -> String {
            match value.split_once(':') {
                Some(("human" | "csv" | "json" | "html" | "tsv", file)) => file.to_string(),
                _ => value.to_string(),
            }
        };
        for value in option_values(&args, "", &WGET_STATS[..5], valued) {
            files.push(match value.known() {
                Some(text) => Arg::Known(unformatted(text)),
                None => value,
            });
        }
        files.extend(args.iter().filter_map(Arg::known).filter_map(|text| {
            let file = text.strip_prefix("--stats-all=")?;
            Some(Arg::Known(unformatted(file)))
        }));
        // wget writes the archive `PREFIX.warc.gz`, not the prefix.
        files.extend(
            option_values(&args, "", &[WGET_WARC], valued)
                .into_iter()
                .map(|prefix| match prefix.known() {
                    Some(text) => Arg::Known(format!("{text}.warc.gz")),
                    None => Arg::Unknown(format!("{}.warc.gz", prefix.text())),
                }),
        );
    }
    files.retain(|file| file.known() != Some("-"));
    files
}

/// The option of wget2 that loads a plugin (`--plugin`, `--plugin-dirs`,
/// `--plugin-opt`), each by any start of its name no other option of the
/// program shares: a library it runs, which the guard does not read.
pub(super) fn plugin_option(args: &[Arg]) -> Option<Arg> {
    expanded("wget", args).into_iter().find(|arg| {
        arg.known()
            .and_then(|text| text.strip_prefix("--"))
            .is_some_and(|rest| {
                let name = rest.split('=').next().unwrap_or(rest);
                WGET_PLUGINS.contains(&name)
            })
    })
}

/// Whether the text of a format only known when it runs holds an expansion
/// that may be, or hold, a `%output{FILE}`: its own `%output`, a `$` or a
/// backtick (a variable or a command), a `{{` (a variable of curl's own, which
/// an `--expand-…` option puts in where it runs), or a name between two `%` or
/// two `!` (cmd's, with the `:` and what follows it that cmd gives a name:
/// `%F:x=y%`, `%F:~0,40%`); in PowerShell too a `(` (an expression) and a
/// leading `@` (a splat). A cmd line's `%{http_code}` has none: curl's own
/// `%{…}` is no name.
fn holds_expansion(text: &str, shell: Shell) -> bool {
    let named = |mark: char| {
        let mut parts = text.split(mark).skip(1).peekable();
        while let Some(name) = parts.next() {
            // A name, and after it a `:` and anything: cmd's substitution
            // and slice of a variable.
            let name = name.split_once(':').map_or(name, |(name, _)| name);
            if parts.peek().is_some()
                && !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return true;
            }
        }
        false
    };
    text.contains("%output")
        || text.contains(['$', '`'])
        || text.contains("{{")
        || named('%')
        || named('!')
        || (shell == Shell::PowerShell && (text.contains('(') || text.starts_with('@')))
}

/// The formats `curl -w` (`--write-out`) is given.
fn write_outs(args: &[Arg]) -> Vec<Arg> {
    option_values(args, "w", &[CURL_WRITE_OUT], CURL_VALUED)
}

/// The formats curl takes from a file or its input (`-w @FILE`, `-w @-`):
/// options the guard does not read, as the file of `-K` is.
pub(crate) fn formats_from_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    if key != "curl" {
        return Vec::new();
    }
    write_outs(&whole_names(key, &expanded(key, args)))
        .into_iter()
        .filter(|format| format.known().is_some_and(|text| text.starts_with('@')))
        .collect()
}

/// The files the `%output{FILE}` and `%output{>>FILE}` of a `curl --write-out`
/// format write.
fn written_by_format(format: &str) -> Vec<Arg> {
    format
        .split("%output{")
        .skip(1)
        .filter_map(|rest| {
            let name = rest.split_once('}')?.0;
            let name = name.strip_prefix(">>").unwrap_or(name);
            (!name.is_empty() && name != "-").then(|| Arg::Known(name.to_string()))
        })
        .collect()
}
