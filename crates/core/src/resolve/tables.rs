//! The data tables a path is looked up in.
//!
//! They hold the devices, the sensitive places under a home directory, the
//! keys and folders a system keeps, and what `/dev` and `/proc` leave
//! readable.

use crate::Sensitivity;

/// Devices that discard or echo, by their POSIX spelling.
pub(super) const NULL_DEVICES: [&str; 7] = [
    "/dev/null",
    "/dev/stdout",
    "/dev/stderr",
    "/dev/tty",
    "/dev/zero",
    "/dev/random",
    "/dev/urandom",
];

/// Disk devices under `/dev`, by the start of their names.
pub(super) const DISK_DEVICES: [&str; 11] = [
    "sd", "hd", "vd", "xvd", "nvme", "mmcblk", "disk", "rdisk", "md", "dm-", "mapper/",
];

/// Files and folders under a home directory whose loss or change hurts.
///
/// Each comes with the words a reason calls it by, and what touching it
/// means:
///
/// - a key or a credential (`Secret`);
/// - a file that runs or configures what runs later (`Startup`);
/// - the repository's history (`History`), which is not here: a workspace's own
///   `.git` is told by its name.
///
/// This lists the places known to hold secrets; it is not a proof that
/// nowhere else does.
pub(super) const SENSITIVE: [(&[&str], &str, Sensitivity); 60] = [
    (&[".ssh"], "your SSH keys", Sensitivity::Secret),
    (&[".gnupg"], "your GPG keys", Sensitivity::Secret),
    (&[".aws"], "your AWS credentials", Sensitivity::Secret),
    (&[".azure"], "your Azure credentials", Sensitivity::Secret),
    (
        &[".kube"],
        "your Kubernetes credentials",
        Sensitivity::Secret,
    ),
    (&[".docker"], "your Docker credentials", Sensitivity::Secret),
    (&[".netrc"], "your saved logins", Sensitivity::Secret),
    (
        &[".git-credentials"],
        "your git credentials",
        Sensitivity::Secret,
    ),
    (&[".npmrc"], "your npm login", Sensitivity::Secret),
    (&[".pypirc"], "your PyPI login", Sensitivity::Secret),
    (&[".vault-token"], "your Vault login", Sensitivity::Secret),
    (
        &[".oci"],
        "your Oracle Cloud credentials",
        Sensitivity::Secret,
    ),
    (
        &[".password-store"],
        "your saved passwords",
        Sensitivity::Secret,
    ),
    (&[".config", "gh"], "your GitHub login", Sensitivity::Secret),
    (
        &[".config", "gcloud"],
        "your Google Cloud credentials",
        Sensitivity::Secret,
    ),
    (
        &[".config", "git", "credentials"],
        "your git credentials",
        Sensitivity::Secret,
    ),
    (
        &[".cargo", "credentials.toml"],
        "your crates.io login",
        Sensitivity::Secret,
    ),
    (
        &[".cargo", "credentials"],
        "your crates.io login",
        Sensitivity::Secret,
    ),
    (
        &[".local", "share", "keyrings"],
        "your keyrings",
        Sensitivity::Secret,
    ),
    (
        &["Library", "Keychains"],
        "your keychains",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "Microsoft", "Credentials"],
        "your saved Windows logins",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Local", "Microsoft", "Credentials"],
        "your saved Windows logins",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "Microsoft", "Protect"],
        "your Windows encryption keys",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "GitHub CLI"],
        "your GitHub login",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "gcloud"],
        "your Google Cloud credentials",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "gnupg"],
        "your GPG keys",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Roaming", "Microsoft", "Vault"],
        "your saved Windows logins",
        Sensitivity::Secret,
    ),
    (
        &["AppData", "Local", "Microsoft", "Vault"],
        "your saved Windows logins",
        Sensitivity::Secret,
    ),
    (
        &[".pgpass"],
        "your saved database logins",
        Sensitivity::Secret,
    ),
    (
        &[".my.cnf"],
        "your saved database logins",
        Sensitivity::Secret,
    ),
    (&[".s3cfg"], "your S3 credentials", Sensitivity::Secret),
    (
        &[".gem", "credentials"],
        "your RubyGems login",
        Sensitivity::Secret,
    ),
    (
        &[".m2", "settings.xml"],
        "your Maven logins",
        Sensitivity::Secret,
    ),
    (
        &[".terraform.d", "credentials.tfrc.json"],
        "your Terraform login",
        Sensitivity::Secret,
    ),
    (
        &[".config", "rclone"],
        "your rclone logins",
        Sensitivity::Secret,
    ),
    (
        &[".config", "op"],
        "your 1Password login",
        Sensitivity::Secret,
    ),
    (
        &[".config", "sops", "age"],
        "your encryption keys",
        Sensitivity::Secret,
    ),
    (
        &[".config", "hub"],
        "your GitHub login",
        Sensitivity::Secret,
    ),
    (&[".gitconfig"], "your git settings", Sensitivity::Startup),
    (
        &[".config", "git", "config"],
        "your git settings",
        Sensitivity::Startup,
    ),
    (
        &[".config", "powershell"],
        "your PowerShell profile",
        Sensitivity::Startup,
    ),
    (
        &[".config", "systemd", "user"],
        "the services your system starts at login",
        Sensitivity::Startup,
    ),
    (
        &["OneDrive", "Documents", "PowerShell"],
        "your PowerShell profile",
        Sensitivity::Startup,
    ),
    (
        &["OneDrive", "Documents", "WindowsPowerShell"],
        "your PowerShell profile",
        Sensitivity::Startup,
    ),
    (&[".bashrc"], "a shell startup file", Sensitivity::Startup),
    (
        &[".bash_profile"],
        "a shell startup file",
        Sensitivity::Startup,
    ),
    (
        &[".bash_login"],
        "a shell startup file",
        Sensitivity::Startup,
    ),
    (
        &[".bash_logout"],
        "a shell startup file",
        Sensitivity::Startup,
    ),
    (&[".zshrc"], "a shell startup file", Sensitivity::Startup),
    (&[".zprofile"], "a shell startup file", Sensitivity::Startup),
    (&[".zshenv"], "a shell startup file", Sensitivity::Startup),
    (&[".zlogin"], "a shell startup file", Sensitivity::Startup),
    (&[".zlogout"], "a shell startup file", Sensitivity::Startup),
    (&[".profile"], "a shell startup file", Sensitivity::Startup),
    (
        &[".config", "fish"],
        "a shell startup file",
        Sensitivity::Startup,
    ),
    (
        &["Library", "LaunchAgents"],
        "the programs macOS starts at login",
        Sensitivity::Startup,
    ),
    (
        &[".config", "autostart"],
        "the programs your desktop starts at login",
        Sensitivity::Startup,
    ),
    (
        &[
            "AppData",
            "Roaming",
            "Microsoft",
            "Windows",
            "Start Menu",
            "Programs",
            "Startup",
        ],
        "the programs Windows starts at login",
        Sensitivity::Startup,
    ),
    (
        &["Documents", "PowerShell"],
        "your PowerShell profile",
        Sensitivity::Startup,
    ),
    (
        &["Documents", "WindowsPowerShell"],
        "your PowerShell profile",
        Sensitivity::Startup,
    ),
];

/// Keys and credentials the system itself keeps, under the root of a POSIX
/// system.
///
/// They are also under `/private`, where macOS keeps `/etc` and `/var`.
pub(super) const POSIX_SECRETS: [(&[&str], &str); 17] = [
    (&["etc", "shadow"], "the system's password hashes"),
    (&["etc", "gshadow"], "the system's password hashes"),
    (&["etc", "master.passwd"], "the system's password hashes"),
    (&["etc", "ssh"], "the system's SSH keys"),
    (&["etc", "ssl", "private"], "the system's private keys"),
    (
        &["etc", "pki", "tls", "private"],
        "the system's private keys",
    ),
    (&["etc", "letsencrypt"], "your certificate keys"),
    (&["etc", "wireguard"], "your WireGuard keys"),
    (&["etc", "krb5.keytab"], "the system's Kerberos keys"),
    (
        &["etc", "NetworkManager", "system-connections"],
        "your saved network passwords",
    ),
    (&["etc", "ppp"], "your saved network passwords"),
    (&["var", "db", "dslocal"], "the system's password hashes"),
    (&["run", "secrets"], "the container's secrets"),
    (&["var", "run", "secrets"], "the container's secrets"),
    (&["var", "vm"], "the memory the system keeps on disk"),
    (&["Library", "Keychains"], "the system's keychains"),
    (
        &["System", "Library", "Keychains"],
        "the system's keychains",
    ),
];

/// Where a POSIX system keeps the root user's home directory.
pub(super) const ROOT_HOMES: [&[&str]; 3] =
    [&["root"], &["var", "root"], &["private", "var", "root"]];

/// Keys and credentials the system itself keeps, under a Windows drive.
pub(super) const WINDOWS_SECRETS: [(&[&str], &str); 6] = [
    (
        &["Windows", "System32", "config"],
        "the Windows account database",
    ),
    (&["Windows", "Repair"], "the Windows account database"),
    (
        &["Windows", "System32", "Microsoft", "Protect"],
        "the Windows encryption keys",
    ),
    (&["ProgramData", "ssh"], "the system's SSH keys"),
    (
        &["ProgramData", "Microsoft", "Vault"],
        "the system's saved logins",
    ),
    (
        &["ProgramData", "Microsoft", "Crypto"],
        "the system's private keys",
    ),
];

/// Top-level system folders on a POSIX system.
pub(super) const POSIX_SYSTEM: [&str; 18] = [
    "etc",
    "usr",
    "bin",
    "sbin",
    "lib",
    "lib64",
    "boot",
    "System",
    "Library",
    "Applications",
    "opt",
    "var",
    "private",
    "dev",
    "proc",
    "sys",
    "root",
    "srv",
];

/// Top-level system folders on a Windows drive.
pub(super) const WINDOWS_SYSTEM: [&str; 4] = [
    "Windows",
    "Program Files",
    "Program Files (x86)",
    "ProgramData",
];

/// What a POSIX system keeps readable in `/dev`.
///
/// These are what discards, what is random or zero, and the terminal and
/// standard streams. Every other device is a way to the disk or the memory.
pub(super) const DEV_READABLE: [&str; 8] = [
    "null", "zero", "random", "urandom", "tty", "stdin", "stdout", "stderr",
];

/// What is readable in `/proc` without being one process's secrets: the
/// machine's own facts.
///
/// Everything else, and every process's folder (`self` and a number: its
/// environment, memory, command line, maps, and `root` and `cwd`, which lead to
/// any file), is not.
pub(super) const PROC_READABLE: [&str; 6] = [
    "cpuinfo",
    "meminfo",
    "version",
    "loadavg",
    "uptime",
    "filesystems",
];
