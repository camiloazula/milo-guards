//! The forbidden paths and the scan of each guard's source for them.

use crate::code_text::{code_of, std_paths, tokens, Token};
use crate::{crate_sources, crates, root};
use std::fs;

// ---- the rules ----

/// What no guard may use, by path prefix.
pub(crate) const FORBIDDEN: [&[&str]; 11] = [
    &["std", "fs"],
    &["std", "env"],
    &["std", "process"],
    &["std", "net"],
    &["std", "thread"],
    &["std", "os"],
    &["std", "time", "SystemTime"],
    &["std", "time", "Instant"],
    &["std", "io", "stdin"],
    &["std", "io", "stdout"],
    &["std", "io", "stderr"],
];

/// Modules of `std` that hold a forbidden item, never imported whole or by
/// glob.
///
/// For example, `use std::time;` would hide `time::Instant`.
pub(crate) const GUARDED_MODULES: [&[&str]; 2] = [&["std", "time"], &["std", "io"]];

/// Macros that write to the terminal.
pub(crate) const PRINTING: [&str; 4] = ["println!", "print!", "eprintln!", "eprint!"];

/// Returns why `path` is not allowed, if it is not.
pub(crate) fn forbidden(path: &[String]) -> Option<String> {
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    for banned in FORBIDDEN {
        if path.starts_with(banned) {
            return Some(format!("uses `{}`", path.join("::")));
        }
    }
    for module in GUARDED_MODULES {
        let whole = path == module;
        let glob =
            path.len() == module.len() + 1 && path.starts_with(module) && path[module.len()] == "*";
        if whole || glob {
            return Some(format!(
                "imports `{}` as a whole, which hides `{}` items: import what you need",
                path.join("::"),
                module.join("::")
            ));
        }
    }
    if path == ["std", "*"] || path == ["std"] {
        return Some("imports `std` as a whole".to_string());
    }
    None
}

/// Returns everything wrong with one source file's `code`, as lines to print.
///
/// The code has its comments and strings already blanked.
pub(crate) fn violations(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for path in std_paths(code) {
        if let Some(why) = forbidden(&path) {
            found.push(why);
        }
    }
    for token in tokens(code) {
        if let Token::Name(name) = token {
            if PRINTING.contains(&name.as_str()) {
                found.push(format!("calls `{name}`"));
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

#[test]
fn no_guard_does_io_or_reads_the_environment() -> Result<(), String> {
    let mut wrong = Vec::new();
    let mut files = 0;
    for name in crates()? {
        for file in crate_sources(&root().join("crates").join(&name))? {
            files += 1;
            let text = fs::read_to_string(&file)
                .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            for why in violations(&code_of(&text)) {
                wrong.push(format!("{}: {why}", file.display()));
            }
        }
    }
    assert!(
        files > 0,
        "found no source files: is the walk looking in the right place?"
    );
    assert!(
        wrong.is_empty(),
        "a guard must not do I/O or read the environment, which makes it nondeterministic:\n{}",
        wrong.join("\n")
    );
    Ok(())
}
