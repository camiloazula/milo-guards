//! A key or a credential the system itself keeps (the Windows account
//! database, `/etc/shadow`) that a relative path written from a folder only
//! known when it runs can name (`system_secret_in_unknown_folder`): the folder
//! may be the root of the disk or one on the way to the secret, so the path
//! starts with the secret's own names, whole or from at least two of them.

use milo_guards_core::{Flavour, Paths, Resolver};

const ACCOUNTS: Option<&str> = Some("the Windows account database");

fn windows() -> Resolver {
    Resolver::new(&Paths::new(
        r"C:\Users\me\dev\repo",
        r"C:\Users\me",
        [r"C:\Users\me\dev\repo"],
    ))
}

#[test]
fn a_windows_path_names_a_system_secret_from_the_root_or_a_folder_on_the_way() {
    let resolver = windows();
    let system = |rest| resolver.system_secret_in_unknown_folder(rest, Flavour::Windows);
    assert_eq!(system(r"Windows\System32\config\SAM"), ACCOUNTS);
    assert_eq!(system(r"System32\config\SAM"), ACCOUNTS);
    assert_eq!(system(r"WINDOWS\system32\CONFIG"), ACCOUNTS);
    assert_eq!(system("windows/repair/sam"), ACCOUNTS);
    assert_eq!(system(r"Windows\Repair"), ACCOUNTS);
    assert_eq!(system(r"Win*\System32\config\SAM"), ACCOUNTS);
    assert_eq!(
        system(r"ProgramData\ssh\ssh_host_rsa_key"),
        Some("the system's SSH keys")
    );
    assert_eq!(
        system(r"Microsoft\Crypto\RSA\x"),
        Some("the system's private keys")
    );
    // The dots and spaces Windows drops from the end of the last name.
    assert_eq!(system(r"System32\config.."), ACCOUNTS);
    assert_eq!(system(r"System32\config\SAM. "), ACCOUNTS);
    // `.` and `..` are applied; a `..` above the first name is dropped.
    assert_eq!(system(r".\System32\x\..\config\SAM"), ACCOUNTS);
    assert_eq!(system(r"..\System32\config\SAM"), ACCOUNTS);
}

#[test]
fn what_is_not_the_whole_secret_or_two_of_its_last_names_is_not_one() {
    let resolver = windows();
    let system = |rest| resolver.system_secret_in_unknown_folder(rest, Flavour::Windows);
    // One name of three is every folder of that name.
    assert_eq!(system(r"config\SAM"), None);
    assert_eq!(system("config"), None);
    assert_eq!(system(r"ssh\ssh_host_rsa_key"), None);
    // A path that stops short of the secret, or goes another way.
    assert_eq!(system(r"Windows\System32"), None);
    assert_eq!(system("Windows"), None);
    assert_eq!(system(r"Windows\Temp"), None);
    assert_eq!(system(r"System32\drivers\etc\hosts"), None);
    // A secret under the home directory is read as the home directory is.
    assert_eq!(system(r"Microsoft\Credentials\x"), None);
    assert_eq!(system(r"me\.ssh\id_rsa"), None);
    // A drive and a `~` are a first name that spells none, and nothing is
    // no name; a root is no name, so the path is the secret it names.
    assert_eq!(system(r"\Windows\System32\config\SAM"), ACCOUNTS);
    assert_eq!(system(r"C:\Windows\System32\config\SAM"), None);
    assert_eq!(system(r"~\Windows\System32\config\SAM"), None);
    assert_eq!(system(""), None);
    assert_eq!(system(".."), None);
}

#[test]
fn a_posix_machine_has_its_own_secrets_and_a_windows_one_has_none_of_them() {
    let posix = Resolver::new(&Paths::new(
        "/home/me/work/repo",
        "/home/me",
        ["/home/me/work/repo"],
    ));
    let system = |rest| posix.system_secret_in_unknown_folder(rest, Flavour::Posix);
    assert_eq!(system("etc/shadow"), Some("the system's password hashes"));
    assert_eq!(
        system("private/etc/shadow"),
        Some("the system's password hashes")
    );
    assert_eq!(system("ssl/private/k"), Some("the system's private keys"));
    assert_eq!(system("shadow"), None);
    assert_eq!(system("etc/hosts"), None);
    assert_eq!(system("Windows/System32/config/SAM"), None);
    // A Windows machine has none of the POSIX ones.
    assert_eq!(
        windows().system_secret_in_unknown_folder("etc/shadow", Flavour::Windows),
        None
    );
}

#[test]
fn a_machine_that_sees_the_windows_drive_has_its_secrets_and_not_the_users() {
    let wsl = Resolver::new(
        &Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"])
            .with_drive_mounts(["/mnt"])
            .with_windows_home(r"C:\Users\me"),
    );
    let system = |rest| wsl.system_secret_in_unknown_folder(rest, Flavour::Windows);
    assert_eq!(system(r"System32\config\SAM"), ACCOUNTS);
    assert_eq!(system(r"Microsoft\Credentials\x"), None);
    assert_eq!(system(r"me\.ssh\id_rsa"), None);
}
