//! Reading Cargo.toml dependencies, and the direction of a guard's dependencies.

use crate::{crates, root};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

// ---- Cargo.toml ----

/// One dependency a manifest declares, as it is written.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Dependency {
    /// The key it is declared under.
    pub(super) name: String,
    /// The crate it really is, when the key renames it with `package = "…"`.
    pub(super) package: Option<String>,
    /// The folder it lives in, from `path = "…"`.
    pub(super) path: Option<String>,
    /// Whether `workspace = true` declares it in the root manifest's
    /// `[workspace.dependencies]` instead.
    pub(super) workspace: bool,
    /// Declared in a `dev-dependencies` table, which no published build reads.
    pub(super) dev: bool,
}

/// Returns the text of a quoted TOML string.
pub(crate) fn unquote(value: &str) -> Option<String> {
    let value = value.trim();
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let rest = &value[1..];
    rest.find(quote).map(|end| rest[..end].to_string())
}

/// Returns where `key` stands as a key in the inline table `table`.
///
/// An example is `a = 1, key = "x"`. It returns the text after its `=`.
pub(crate) fn inline_value<'a>(table: &'a str, key: &str) -> Option<&'a str> {
    table.match_indices(key).find_map(|(at, _)| {
        let before = table[..at].chars().next_back();
        let after = table[at + key.len()..].trim_start();
        let key_start = before.is_none_or(|c| c.is_whitespace() || matches!(c, '{' | ','));
        (key_start && after.starts_with('=')).then(|| after[1..].trim_start())
    })
}

/// Returns the string `key` is set to in the inline table `table`.
pub(crate) fn inline(table: &str, key: &str) -> Option<String> {
    unquote(inline_value(table, key)?)
}

/// Whether `key` is set to `true` in the inline table `table`.
pub(crate) fn inline_is_true(table: &str, key: &str) -> bool {
    inline_value(table, key).is_some_and(|rest| rest.starts_with("true"))
}

/// Returns the dependencies a manifest declares.
///
/// They are read from `[dependencies]`, `[dev-dependencies]`,
/// `[build-dependencies]`, `[workspace.dependencies]` and their `target` forms.
/// Each may be written as `name = "1"`, `name = { … }`,
/// `name.workspace = true`, or a table of its own.
pub(crate) fn dependencies(manifest: &str) -> Vec<Dependency> {
    let mut found: Vec<Dependency> = Vec::new();
    let mut in_deps = false;
    let mut own_table = false;
    let mut dev = false;
    for line in manifest.lines() {
        let line = strip_comment(line).trim();
        if let Some(header) = line.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
            let header = header.trim_matches(['[', ']']).trim();
            // `[dependencies]`, `[target.'cfg(unix)'.dev-dependencies]`, or a
            // dependency of its own: `[dependencies.name]`.
            let (table, own) = match header.split_once("dependencies.") {
                Some((before, name))
                    if before.is_empty() || before.ends_with('-') || before.ends_with('.') =>
                {
                    (true, Some(name.trim_matches('"').to_string()))
                }
                _ => (header.ends_with("dependencies"), None),
            };
            dev = header.contains("dev-dependencies");
            in_deps = table && own.is_none();
            own_table = own.is_some();
            if let Some(name) = own {
                found.push(Dependency {
                    name,
                    dev,
                    ..Dependency::default()
                });
            }
        } else if let Some((key, value)) = line.split_once('=') {
            let key = key.trim().trim_matches('"');
            if in_deps {
                // `name.workspace = true` and `name = { … }`.
                let (name, field) = key.split_once('.').unwrap_or((key, ""));
                if found.last().is_none_or(|last| last.name != name) {
                    found.push(Dependency {
                        name: name.to_string(),
                        dev,
                        ..Dependency::default()
                    });
                }
                if let Some(last) = found.last_mut() {
                    last.read(field, value);
                }
            } else if own_table {
                if let Some(last) = found.last_mut() {
                    last.read(key, value);
                }
            }
        }
    }
    found
}

/// Returns `line` without a trailing `# comment` (a `#` inside a quoted string
/// stays).
pub(crate) fn strip_comment(line: &str) -> &str {
    let mut quote = None;
    for (at, c) in line.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), c) if c == open => quote = None,
            (None, '#') => return &line[..at],
            _ => {}
        }
    }
    line
}

/// Returns the folder name a `path = "…"` ends in: `../shell` and
/// `crates/shell/` are `shell`.
pub(crate) fn folder_of(path: &str) -> Option<&str> {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty() && *part != ".")
}

/// The crates that read code of another language for a guard (`code`): readers,
/// not guards.
///
/// A reader says what the code does, never whether that is risky. A guard may
/// build on one, as it does on its other parsers. A reader builds on the core
/// and its own parsers, like a guard does. It builds on no guard and no other
/// reader.
pub(crate) const READERS: [&str; 1] = ["code"];

/// Whether `package` names a reader's crate (`milo-guards-code`).
pub(crate) fn is_reader_package(package: &str) -> bool {
    package
        .strip_prefix("milo-guards-")
        .is_some_and(|folder| READERS.contains(&folder))
}

/// Whether `package` names a guard's own crate or the front door.
pub(crate) fn is_guard_package(package: &str) -> bool {
    (package.starts_with("milo-guards-")
        && package != "milo-guards-core"
        && !is_reader_package(package))
        || package == "milo-guards"
}

/// Returns why `dep`, declared by crate `owner`, breaks the direction of the
/// crates.
///
/// It does when it is another guard or the front door, or, for a reader,
/// another reader.
///
/// It is found by its key, by the crate it renames, or by the folder it points
/// to. `workspace` holds the root manifest's `[workspace.dependencies]`.
pub(crate) fn other_guard(
    dep: &Dependency,
    owner: &str,
    folders: &[String],
    workspace: &HashMap<&str, &Dependency>,
) -> Option<String> {
    // A path to the manifest's own folder is the crate itself, turning on a
    // feature of its own for its tests.
    //
    // Cargo refuses a path that holds another crate than the one named.
    if !dep.workspace && dep.path.as_deref().map(|path| path.trim_end_matches('/')) == Some(".") {
        return None;
    }
    let mut declared = vec![dep];
    if dep.workspace {
        declared.extend(workspace.get(dep.name.as_str()));
    }
    // A guard may build on a reader; a reader may build on none.
    let owner_reads = READERS.contains(&owner);
    for dep in declared {
        for name in std::iter::once(dep.name.as_str()).chain(dep.package.as_deref()) {
            if is_guard_package(name) || (owner_reads && is_reader_package(name)) {
                return Some(format!("`{name}`"));
            }
        }
        if let Some(folder) = dep.path.as_deref().and_then(folder_of) {
            let reader = READERS.contains(&folder) && !owner_reads;
            if folder != owner
                && folder != "core"
                && !reader
                && folders.iter().any(|name| name == folder)
            {
                return Some(format!(
                    "the crate in `crates/{folder}` (path `{}`)",
                    dep.path.as_deref().unwrap_or_default()
                ));
            }
        }
    }
    None
}

/// Returns the dependencies of crate `name` that break the direction of the
/// crates.
///
/// Each comes as one line.
pub(crate) fn wrong_dependencies(
    name: &str,
    manifest: &str,
    root_manifest: &str,
    folders: &[String],
) -> Vec<String> {
    // A crate's tests may name a support package in `[dev-dependencies]`.
    let mut deps = dependencies(manifest);
    deps.retain(|dep| !crate::tools::is_support_dev(dep));
    let root_deps = dependencies(root_manifest);
    let workspace: HashMap<&str, &Dependency> = root_deps
        .iter()
        .map(|dep| (dep.name.as_str(), dep))
        .collect();
    match name {
        "core" if !deps.is_empty() => {
            let names: Vec<&str> = deps.iter().map(|dep| dep.name.as_str()).collect();
            vec![format!(
                "crates/core depends on {names:?}: it depends on nothing but std"
            )]
        }
        "core" | "guards" => Vec::new(),
        _ => deps
            .iter()
            .filter_map(|dep| {
                let other = other_guard(dep, name, folders, &workspace)?;
                Some(format!(
                    "crates/{name} depends on `{}`, which is {other}: a guard depends on \
                     `milo-guards-core`, its own parsers and a code reader only (a reader \
                     on the core and its parsers), and the front door depends on the \
                     guards, never the other way",
                    dep.name
                ))
            })
            .collect(),
    }
}

#[test]
fn a_guard_builds_on_the_core_and_never_on_another_guard() -> Result<(), String> {
    let read = |path: PathBuf| {
        fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))
    };
    let root_manifest = read(root().join("Cargo.toml"))?;
    let folders = crates()?;
    let mut wrong = Vec::new();
    let mut guards = 0;
    for name in &folders {
        let manifest = read(root().join("crates").join(name).join("Cargo.toml"))?;
        if !matches!(name.as_str(), "core" | "guards") {
            guards += 1;
        }
        wrong.extend(wrong_dependencies(
            name,
            &manifest,
            &root_manifest,
            &folders,
        ));
    }
    assert!(
        guards > 0,
        "found no guard crates: is the walk looking in the right place?"
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
