//! No type name is defined twice within one crate's source.
//!
//! A type is a `struct`, an `enum`, a `union`, a `trait` or a `type` alias.
//! Two types of one name in sibling modules read the same at every use, so a
//! reader must look up which one a file means. Each is named by its module
//! instead (`PosixWalker`, `PythonReader`).
//!
//! Every `.rs` file under `crates/<name>/src` is read, test modules included.
//! So is every `.rs` file of each package under `tools/`, its tests too, and
//! the package counts as one crate. A folder named `target` is left out. An associated type (`type Item` inside
//! an `impl` or a `trait`) belongs to its block, so it is not counted.
//!
//! A name in [`ALLOWED`] may repeat, each with its reason. An entry whose name
//! no longer repeats fails, so the list only shrinks.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// The names that may repeat within a crate: the crate, the name, and why.
///
/// It is empty: no name repeats.
const ALLOWED: [(&str, &str, &str); 0] = [];

/// Returns the repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Returns every `.rs` file under `dir`, but those in a folder named `target`.
///
/// An entry that cannot be read fails the walk rather than being skipped.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if kind.is_dir() {
            if entry.file_name() != "target" {
                sources(&path, found)?;
            }
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

/// Returns the name a line defines, when it starts a type.
///
/// The line may open with `pub` or `pub(…)`. A `type` line is left out when
/// `in_block` says it is inside an `impl` or a `trait`.
fn defined(line: &str, in_block: bool) -> Option<&str> {
    let rest = without_visibility(line)?;
    let (keyword, after) = rest.split_once(' ')?;
    if !matches!(keyword, "struct" | "enum" | "union" | "trait" | "type") {
        return None;
    }
    if keyword == "type" && in_block {
        return None;
    }
    let end = after
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(after.len());
    Some(&after[..end]).filter(|name| !name.is_empty())
}

/// Returns the text of `line` after its indent and any `pub` or `pub(…)`.
///
/// It is `None` when a `pub(` is not closed on the line.
fn without_visibility(line: &str) -> Option<&str> {
    let rest = line.trim_start();
    let Some(after) = rest.strip_prefix("pub") else {
        return Some(rest);
    };
    let after = match after.strip_prefix('(') {
        Some(scope) => scope.split_once(')')?.1,
        None => after,
    };
    Some(after.trim_start())
}

/// Whether `line` opens an `impl` or a `trait` block.
fn opens_block(line: &str) -> bool {
    let Some(rest) = without_visibility(line) else {
        return false;
    };
    rest.starts_with("impl ") || rest.starts_with("impl<") || rest.starts_with("trait ")
}

/// Returns the names `source` defines, each with its line number.
///
/// An `impl` or a `trait` block runs from its first line to the `}` at the
/// same indent, as `rustfmt` lays it out.
fn types_in(source: &str) -> Vec<(String, usize)> {
    let mut found = Vec::new();
    let mut blocks: Vec<usize> = Vec::new();
    for (at, line) in source.lines().enumerate() {
        let indent = line.len() - line.trim_start().len();
        if blocks.last() == Some(&indent) && line.trim() == "}" {
            blocks.pop();
            continue;
        }
        if let Some(name) = defined(line, !blocks.is_empty()) {
            found.push((name.to_string(), at + 1));
        }
        if opens_block(line) && !line.trim_end().ends_with('}') {
            blocks.push(indent);
        }
    }
    found
}

/// Returns a line for each name in `defined` that repeats and is not in `allowed`.
///
/// The `defined` map holds each name with the places that define it.
fn repeats(
    krate: &str,
    defined: &BTreeMap<String, Vec<String>>,
    allowed: &[(&str, &str, &str)],
) -> Vec<String> {
    defined
        .iter()
        .filter(|(name, places)| {
            places.len() > 1
                && !allowed
                    .iter()
                    .any(|(allowed, kept, _)| *allowed == krate && kept == name)
        })
        .map(|(name, places)| format!("{krate}: `{name}` in {}", places.join(", ")))
        .collect()
}

/// Returns the folders whose types are read as one crate's, each with its name.
///
/// A crate's folder is `crates/<name>/src`, named `<name>`. A tool's is the
/// whole package, `tools/<name>`, named `tools/<name>`.
fn checked_folders(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut found = Vec::new();
    for (parent, folder, prefix) in [("crates", "src", ""), ("tools", "", "tools/")] {
        let entries =
            fs::read_dir(root.join(parent)).map_err(|e| format!("cannot list {parent}: {e}"))?;
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if !path.join("Cargo.toml").is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            found.push((format!("{prefix}{name}"), path.join(folder)));
        }
    }
    found.sort();
    Ok(found)
}

#[test]
fn no_type_name_is_defined_twice_in_a_crate() -> Result<(), String> {
    let root = root();
    let folders = checked_folders(&root)?;
    assert!(
        folders.len() > 9,
        "found {} crates and tools: is the walk looking in the right place?",
        folders.len()
    );
    let mut wrong = Vec::new();
    let mut repeated = Vec::new();
    for (krate, dir) in &folders {
        let mut files = Vec::new();
        sources(dir, &mut files)?;
        files.sort();
        let mut defined: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for path in &files {
            let text = fs::read_to_string(path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            let shown = path.strip_prefix(dir).unwrap_or(path).display();
            for (name, line) in types_in(&text) {
                defined
                    .entry(name)
                    .or_default()
                    .push(format!("{shown}:{line}"));
            }
        }
        wrong.extend(repeats(krate, &defined, &ALLOWED));
        repeated.extend(
            defined
                .iter()
                .filter(|(_, places)| places.len() > 1)
                .map(|(name, _)| (krate.clone(), name.clone())),
        );
    }
    assert!(
        wrong.is_empty(),
        "name each of these types by its module (`PosixWalker`, not `Walker`):\n{}",
        wrong.join("\n")
    );
    let stale: Vec<String> = ALLOWED
        .iter()
        .filter(|(krate, name, _)| {
            !repeated
                .iter()
                .any(|(found, kept)| found == krate && kept == name)
        })
        .map(|(krate, name, _)| format!("{krate}: `{name}`"))
        .collect();
    assert!(
        stale.is_empty(),
        "these names no longer repeat: drop them from ALLOWED:\n{}",
        stale.join("\n")
    );
    Ok(())
}

#[test]
fn a_type_is_read_from_its_line_and_an_associated_type_is_not() {
    let source = "\
pub(crate) struct Walker<'a> {
    at: usize,
}
enum Kind { A }
pub type Alias = u8;
impl Iterator for Walker<'_> {
    type Item = u8;
}
pub(in crate::launch) trait Reader {
    type Out;
}
mod tests {
    struct Local;
}
";
    let names: Vec<String> = types_in(source).into_iter().map(|(name, _)| name).collect();
    assert_eq!(
        names,
        ["Walker", "Kind", "Alias", "Reader", "Local"].map(String::from)
    );
}

#[test]
fn a_name_repeats_only_past_one_place_and_outside_the_list() {
    let mut defined = BTreeMap::new();
    defined.insert("Once".to_string(), vec!["a.rs:1".to_string()]);
    defined.insert(
        "Twice".to_string(),
        vec!["a.rs:2".to_string(), "b.rs:3".to_string()],
    );
    defined.insert(
        "Last".to_string(),
        vec!["a.rs:4".to_string(), "b.rs:5".to_string()],
    );
    let allowed = [("code", "Last", "a reason")];
    assert_eq!(
        repeats("code", &defined, &allowed),
        ["code: `Twice` in a.rs:2, b.rs:3"]
    );
    assert_eq!(repeats("core", &defined, &allowed).len(), 2);
}
