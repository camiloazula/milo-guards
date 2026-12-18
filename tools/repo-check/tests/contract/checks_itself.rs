//! The checker checks itself on samples.

use crate::code_text::code_of;
use crate::crate_sources;
use crate::dependencies::{dependencies, is_guard_package, is_reader_package, wrong_dependencies};
use crate::rules::violations;
use std::fs;
use std::path::{Path, PathBuf};

// ---- the checker checks itself ----

#[test]
fn comments_and_strings_are_not_code() {
    let source = "// std::fs::read\n/* std::env::var /* nested */ std::process */ let a = \"std::net\"; \
         let b = r#\"std::thread\"#; let c = '\"'; let d: &'static str = \"\\\"std::fs\";\nlet e = 1;";
    let code = code_of(source);
    assert!(violations(&code).is_empty(), "{code}");
    assert_eq!(
        code.lines().count(),
        source.lines().count(),
        "lines are kept"
    );
}

#[test]
fn every_forbidden_use_is_found() {
    for (source, expected) in [
        ("let a = std::fs::read(p);", "std::fs::read"),
        ("use std::{env, path::Path};", "std::env"),
        ("use std::{io::{self, stdin}, fs};", "std::fs"),
        ("use std::io::{stdout, Write};", "std::io::stdout"),
        ("let a = ::std::process::exit(1);", "std::process::exit"),
        ("use std::net::TcpStream;", "std::net::TcpStream"),
        ("std::thread::spawn(f);", "std::thread::spawn"),
        ("use std::time::{Duration, Instant};", "std::time::Instant"),
        (
            "let t = std::time::SystemTime::now();",
            "std::time::SystemTime::now",
        ),
        ("use std::io::stdin;", "std::io::stdin"),
        ("use std::time;", "std::time"),
        ("use std::io::*;", "std::io::*"),
        ("use std::*;", "std"),
        ("println!(\"x\");", "println!"),
        ("eprintln!(\"x\")", "eprintln!"),
        // The terminal's third stream, and the operating system's own APIs.
        ("let e = std::io::stderr();", "std::io::stderr"),
        ("use std::io::{stderr, Write};", "std::io::stderr"),
        (
            "use std::os::unix::fs::symlink;",
            "std::os::unix::fs::symlink",
        ),
        (
            "let p = std::os::unix::process::parent_id();",
            "std::os::unix::process",
        ),
        ("use std::os;", "std::os"),
        ("use std::{os::fd::AsRawFd, fmt};", "std::os::fd::AsRawFd"),
        // `self` in a group is the module itself, however it is renamed.
        ("use std::io::{self, Read};", "std::io"),
        ("use std::io::{self as sio};", "std::io"),
        ("use std::time::{self};", "std::time"),
        ("use std::{io::{self}, fmt};", "std::io"),
        ("use std::{self};", "std"),
        ("use std::fs as files;", "std::fs"),
        ("use std::{fs as files, fmt};", "std::fs"),
    ] {
        let found = violations(&code_of(source));
        assert!(
            found.iter().any(|why| why.contains(expected)),
            "{source}: expected {expected}, found {found:?}"
        );
    }
}

#[test]
fn pure_code_passes() {
    for source in [
        "use std::collections::HashMap; use std::io::Error; use std::time::Duration;",
        "use std::{fmt::Debug, hash::Hash, path::PathBuf};",
        "let a = x != y; let b = !c; assert!(a, \"print! is fine in a string\");",
        "fn f<'a>(x: &'a str) -> char { 'x' }",
        "let io = 1; let fs = io; let env = fs;",
        // An alias is a name, not a path: it does not read as `std::io::stdin`.
        "use std::io::{Error as stdin, Read as stdout};",
        "use std::fmt::{self, Debug}; use std::collections::{self as c};",
    ] {
        assert!(
            violations(&code_of(source)).is_empty(),
            "{source}: {:?}",
            violations(&code_of(source))
        );
    }
}

/// Returns the files `crate_sources` finds in a crate with a `src` folder.
///
/// It returns them before and after a `build.rs` is added.
pub(crate) fn sample_crate(dir: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    let io = |e: std::io::Error| e.to_string();
    fs::create_dir_all(dir.join("src")).map_err(io)?;
    fs::write(dir.join("src/lib.rs"), "").map_err(io)?;
    let without = crate_sources(dir)?;
    fs::write(dir.join("build.rs"), "fn main() {}").map_err(io)?;
    Ok((without, crate_sources(dir)?))
}

#[test]
fn a_crates_build_script_is_read_with_its_source() -> Result<(), String> {
    // A name no other run shares: the clock's nanoseconds and this thread.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let thread = format!("{:?}", std::thread::current().id()).replace(['(', ')'], "");
    let dir = std::env::temp_dir().join(format!("milo-contract-{nanos}-{thread}"));
    let result = sample_crate(&dir);
    let _ = fs::remove_dir_all(&dir);
    let (without, with) = result?;
    assert_eq!(without, [dir.join("src/lib.rs")]);
    assert_eq!(with, [dir.join("src/lib.rs"), dir.join("build.rs")]);
    // And what is in it counts: a build script reading the environment is
    // found the same way as any source.
    assert!(!violations(&code_of("fn main() { let _ = std::env::var(\"X\"); }")).is_empty());
    Ok(())
}

#[test]
fn dependencies_are_read_from_every_table() {
    let manifest = "\
[package]
name = \"x\"
[dependencies]
a = \"1\"
b.workspace = true
c = { workspace = true, features = [\"testing\"] } # comment
[dev-dependencies]
d = \"1\"
[target.'cfg(unix)'.dependencies]
e = \"1\"
[dependencies.f]
version = \"1\"
[features]
g = [\"dep:a\"]
";
    let names: Vec<String> = dependencies(manifest)
        .into_iter()
        .map(|dep| dep.name)
        .collect();
    assert_eq!(names, ["a", "b", "c", "d", "e", "f"]);
}

#[test]
fn package_path_and_workspace_are_read_in_every_form() {
    let manifest = "\
[dependencies]
a = { package = \"milo-guards-shell\", version = \"1\" }
b = { path = \"../shell\" } # comment with path = \"nope\"
c.package = \"milo-guards\"
d.path = \"../guards\"
e = { workspace = true }
f = { features = [\"path\"], version = \"1\" }
[dev-dependencies.g]
package = \"milo-guards-shell\"
[target.'cfg(unix)'.build-dependencies.h]
path = \"../../crates/shell/\"
";
    let found = dependencies(manifest);
    let summary: Vec<_> = found
        .iter()
        .map(|dep| {
            (
                dep.name.as_str(),
                dep.package.as_deref(),
                dep.path.as_deref(),
                dep.workspace,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("a", Some("milo-guards-shell"), None, false),
            ("b", None, Some("../shell"), false),
            ("c", Some("milo-guards"), None, false),
            ("d", None, Some("../guards"), false),
            ("e", None, None, true),
            ("f", None, None, false),
            ("g", Some("milo-guards-shell"), None, false),
            ("h", None, Some("../../crates/shell/"), false),
        ]
    );
}

#[test]
fn another_guard_is_found_however_the_manifest_names_it() {
    let folders: Vec<String> = ["core", "guards", "shell", "files"]
        .map(String::from)
        .to_vec();
    let root = "\
[workspace.dependencies]
milo-guards-core = { path = \"crates/core\" }
milo-guards-shell = { path = \"crates/shell\" }
sneaky = { package = \"milo-guards-shell\", path = \"crates/shell\" }
";
    let wrong = |manifest: &str| wrong_dependencies("files", manifest, root, &folders);
    for dep in [
        "milo-guards-shell.workspace = true",
        "milo-guards = \"1\"",
        "renamed = { package = \"milo-guards-shell\", version = \"1\" }",
        "renamed = { path = \"../shell\" }",
        "renamed = { path = \"../../crates/guards/\" }",
        "sneaky.workspace = true",
        "other = { git = \"https://example.com/x\", package = \"milo-guards\" }",
    ] {
        assert_eq!(wrong(&format!("[dependencies]\n{dep}\n")).len(), 1, "{dep}");
        assert_eq!(
            wrong(&format!("[dev-dependencies]\n{dep}\n")).len(),
            1,
            "{dep} (dev)"
        );
    }
    let table = "[dependencies.renamed]\npath = \"../shell\"\n";
    assert_eq!(wrong(table).len(), 1, "{table}");
}

#[test]
fn the_core_and_a_guards_own_parsers_are_allowed() {
    let folders: Vec<String> = ["core", "guards", "shell", "files"]
        .map(String::from)
        .to_vec();
    let root = "[workspace.dependencies]\nmilo-guards-core = { path = \"crates/core\" }\n";
    let manifest = "\
[dependencies]
milo-guards-core.workspace = true
tree-sitter = \"0.26\"
renamed-core = { path = \"../core\" }
vendored = { path = \"../../vendor/parser\" }
[dev-dependencies]
milo-guards-core = { workspace = true, features = [\"testing\"] }
milo-guards-files = { path = \".\", default-features = false, features = [\"testing\"] }
";
    assert!(wrong_dependencies("files", manifest, root, &folders).is_empty());
    // The core depends on nothing at all.
    let core = wrong_dependencies("core", "[dependencies]\nserde = \"1\"\n", root, &folders);
    assert_eq!(core.len(), 1, "{core:?}");
    assert!(wrong_dependencies("core", "[package]\nname = \"x\"\n", root, &folders).is_empty());
}

#[test]
fn a_guard_may_build_on_a_code_reader_and_a_reader_on_no_guard() {
    let folders: Vec<String> = ["core", "guards", "shell", "code", "files"]
        .map(String::from)
        .to_vec();
    let root = "\
[workspace.dependencies]
milo-guards-core = { path = \"crates/core\" }
milo-guards-code = { path = \"crates/code\" }
milo-guards-shell = { path = \"crates/shell\" }
sneaky = { package = \"milo-guards-code\", path = \"crates/code\" }
";
    // A guard builds on a reader, in every form the manifest can name it.
    for dep in [
        "milo-guards-code = { workspace = true, optional = true }",
        "milo-guards-code.workspace = true",
        "renamed = { package = \"milo-guards-code\", version = \"1\" }",
        "renamed = { path = \"../code\" }",
        "sneaky.workspace = true",
    ] {
        let manifest = format!("[dependencies]\n{dep}\n");
        assert!(
            wrong_dependencies("files", &manifest, root, &folders).is_empty(),
            "{dep}"
        );
    }
    // A reader builds on the core and its parsers, and on no guard, no other
    // reader and not the front door.
    let parsers = "[dependencies]\nmilo-guards-core.workspace = true\ntree-sitter = \"0.26\"\n";
    assert!(wrong_dependencies("code", parsers, root, &folders).is_empty());
    for dep in [
        "milo-guards-shell.workspace = true",
        "milo-guards = \"1\"",
        "renamed = { path = \"../shell\" }",
        "renamed = { package = \"milo-guards-shell\", version = \"1\" }",
        "renamed = { path = \"../files\" }",
    ] {
        let manifest = format!("[dependencies]\n{dep}\n");
        assert_eq!(
            wrong_dependencies("code", &manifest, root, &folders).len(),
            1,
            "{dep}"
        );
    }
    assert!(is_reader_package("milo-guards-code"));
    assert!(!is_reader_package("milo-guards-shell"));
    assert!(!is_guard_package("milo-guards-code"));
}
