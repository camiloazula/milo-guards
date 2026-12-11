//! The names and options the send rule reads by: the programs that send, the files that hold
//! secrets, and the options of each copier that take a value.

/// The ends of an `.env` file's name that say it is encrypted, made to be
/// committed or sent: `.env.gpg`, `.env.vault`.
pub(super) const ENCRYPTED: [&str; 5] = ["gpg", "pgp", "age", "enc", "vault"];

/// The files a shell or a prompt keeps every line typed into it in, a
/// secret typed on one among them, in lower case.
pub(super) const HISTORIES: [&str; 12] = [
    ".bash_history",
    ".zsh_history",
    ".zhistory",
    ".sh_history",
    ".ksh_history",
    ".history",
    "fish_history",
    "consolehost_history.txt",
    ".python_history",
    ".node_repl_history",
    ".psql_history",
    ".mysql_history",
];

/// Programs that print what they are given as a name, a listing, a count or
/// a hash, never what a file holds: `echo .env`, `ls ~/.ssh`,
/// `sha256sum .env`.
pub(super) const NAMES_ONLY: &[&str] = &[
    "echo",
    "printf",
    "ls",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "stat",
    "du",
    "file",
    "wc",
    "test",
    "[",
    "md5sum",
    "md5",
    "sha1sum",
    "sha224sum",
    "sha256sum",
    "sha384sum",
    "sha512sum",
    "shasum",
    "b2sum",
    "b3sum",
    "cksum",
    "sum",
];

/// The kinds of `socat` address that reach another machine.
pub(super) const SOCAT_NETWORK: [&str; 10] = [
    "tcp",
    "udp",
    "ssl",
    "openssl",
    "sctp",
    "socks",
    "proxy",
    "dccp",
    "ip-sendto",
    "vsock",
];

/// The kinds of `socat` address that open a file to read.
pub(super) const SOCAT_FILES: [&str; 4] = ["file", "open", "gopen", "readfile"];

/// The programs that read their attachments' names from `-a` and `-A`.
pub(super) const MAILERS: [&str; 5] = ["mail", "mailx", "s-nail", "mutt", "neomutt"];

/// Programs that send what they are given to another machine, so a secret
/// in their arguments, in a substitution they run or in a variable they
/// read has left.
pub(super) const NETWORK: &[&str] = &[
    "curl",
    "wget",
    "fetch",
    "http",
    "https",
    "xh",
    "aria2c",
    "invoke-webrequest",
    "invoke-restmethod",
    "start-bitstransfer",
    "send-mailmessage",
    "nc",
    "nc.openbsd",
    "nc.traditional",
    "ncat",
    "netcat",
    "socat",
    "telnet",
    "ssh",
    "scp",
    "sftp",
    "rsync",
    "rclone",
    "sshpass",
    "mosh",
    "mail",
    "mailx",
    "s-nail",
    "sendmail",
    "msmtp",
    "mutt",
    "neomutt",
];

/// Programs that send their input as they get it.
pub(super) const SINKS: &[&str] = &[
    "nc",
    "nc.openbsd",
    "nc.traditional",
    "ncat",
    "netcat",
    "socat",
    "telnet",
    "ssh",
    "sshpass",
    "mosh",
    "mail",
    "mailx",
    "s-nail",
    "sendmail",
    "msmtp",
    "mutt",
    "neomutt",
    "invoke-webrequest",
    "invoke-restmethod",
    "send-mailmessage",
];

/// Programs beside [`NETWORK`] and [`SINKS`] that this rule sends with: the
/// cloud copiers, which copy to a bucket, a TLS client, which sends its
/// input, and `gh gist create`, which posts files.
pub(super) const COPIERS: &[&str] = &["aws", "gsutil", "gcloud", "azcopy", "az", "openssl", "gh"];

/// Programs that name a key or a certificate they use to log in, which they
/// do not send: `ssh -i ~/.ssh/id_ed25519 host`.
pub(super) const KEY_USERS: &[&str] = &[
    "ssh", "scp", "sftp", "rsync", "curl", "wget", "http", "https", "xh", "git", "sshpass", "mosh",
    "rclone",
];

/// The options of those programs whose value is such a file.
pub(super) const LOGIN_OPTIONS: &[&str] = &[
    "-i",
    "-F",
    "-o",
    "-E",
    "-K",
    "--key",
    "--cert",
    "--cacert",
    "--identity-file",
    "--netrc-file",
    "--config",
];

/// `curl`'s short options that take a value and send none of it from a file.
pub(crate) const CURL_VALUES: &str = "AbcCDeEKmoPQrtuUwxXyYz";

/// wget's short options that take a value.
pub(crate) const WGET_VALUES: &str = "oOaAiBTtwQPUDIlReX";

/// The options that take a value, for each program that copies to another
/// machine, so a value is not read as a file to send.
pub(super) const SCP_VALUES: [&str; 9] = ["-c", "-D", "-F", "-i", "-J", "-l", "-o", "-P", "-S"];

pub(super) const SFTP_VALUES: [&str; 13] = [
    "-B", "-b", "-c", "-D", "-F", "-i", "-J", "-l", "-o", "-P", "-R", "-S", "-s",
];

pub(super) const RSYNC_VALUES: [&str; 25] = [
    "-e",
    "--rsh",
    "--exclude",
    "--include",
    "--filter",
    "-f",
    "--files-from",
    "--exclude-from",
    "--include-from",
    "--log-file",
    "--password-file",
    "--port",
    "--backup-dir",
    "--suffix",
    "-T",
    "--temp-dir",
    "--chmod",
    "--chown",
    "--compare-dest",
    "--copy-dest",
    "--link-dest",
    "--partial-dir",
    "--timeout",
    "--bwlimit",
    "-M",
];

/// The global options of gcloud that take a value, with the ones of
/// [`CLOUD_VALUES`] that it shares: its operands are read past them, as the
/// write side reads them (`GCLOUD_VALUED`).
const GCLOUD_GLOBAL_VALUES: [&str; 9] = [
    "--project",
    "--account",
    "--configuration",
    "--verbosity",
    "--billing-project",
    "--impersonate-service-account",
    "--format",
    "--flags-file",
    "--trace-token",
];

/// The options of `key`, a copier of the clouds, that take a value as the
/// next word.
pub(super) fn cloud_values(key: &str) -> Vec<&'static str> {
    let own: &[&str] = if key == "gcloud" {
        &GCLOUD_GLOBAL_VALUES
    } else {
        &[]
    };
    CLOUD_VALUES.iter().chain(own).copied().collect()
}

const CLOUD_VALUES: [&str; 31] = [
    "--exclude",
    "--include",
    "--filter",
    "--exclude-from",
    "--include-from",
    "--filter-from",
    "--files-from",
    "--config",
    "--profile",
    "--region",
    "--endpoint-url",
    "--acl",
    "--storage-class",
    "--sse",
    "--sse-kms-key-id",
    "--cache-control",
    "--content-type",
    "--content-encoding",
    "--metadata",
    "--bwlimit",
    "--transfers",
    "--checkers",
    "--retries",
    "--log-file",
    "--log-level",
    "--backup-dir",
    "--suffix",
    "--max-age",
    "--min-age",
    "--max-size",
    "--min-size",
];

pub(super) const GSUTIL_VALUES: [&str; 3] = ["-h", "-o", "-x"];

/// The options of `azcopy` that take a value as the next word.
pub(super) const AZCOPY_VALUES: [&str; 21] = [
    "--from-to",
    "--include-pattern",
    "--exclude-pattern",
    "--include-path",
    "--exclude-path",
    "--include-regex",
    "--exclude-regex",
    "--include-after",
    "--include-before",
    "--log-level",
    "--overwrite",
    "--cap-mbps",
    "--block-size-mb",
    "--output-type",
    "--list-of-files",
    "--blob-type",
    "--block-blob-tier",
    "--page-blob-tier",
    "--check-md5",
    "--delete-destination",
    "--trusted-microsoft-suffixes",
];
