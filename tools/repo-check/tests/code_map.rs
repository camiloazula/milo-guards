//! The code map of the shell guard names every module of its crate.
//!
//! `docs/design/shell/code-map.md` has a row for each `mod x;` of
//! `crates/shell/src/lib.rs` under its heading "The modules", and no row for
//! a module that is not there.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// The modules `lib.rs` declares: each `mod x;`, public or not, with any
/// attribute on the lines above it ignored.
fn declared_modules(lib: &str) -> BTreeSet<String> {
    lib.lines()
        .filter_map(|line| {
            let line = line.trim();
            let line = line.strip_prefix("pub(crate) ").unwrap_or(line);
            let line = line.strip_prefix("pub ").unwrap_or(line);
            let name = line.strip_prefix("mod ")?.strip_suffix(';')?;
            Some(name.trim().to_string())
        })
        .collect()
}

/// The module of each row of the table under the heading `## The modules`
/// of `page`: the backticked first cell.
fn mapped_modules(page: &str) -> BTreeSet<String> {
    let mut inside = false;
    let mut found = BTreeSet::new();
    for line in page.lines() {
        if line.starts_with('#') {
            inside = line.trim_end() == "## The modules";
            continue;
        }
        if !inside {
            continue;
        }
        let Some(cell) = line
            .strip_prefix('|')
            .and_then(|rest| rest.split('|').next())
        else {
            continue;
        };
        if let Some(name) = cell
            .trim()
            .strip_prefix('`')
            .and_then(|c| c.strip_suffix('`'))
        {
            found.insert(name.to_string());
        }
    }
    found
}

#[test]
fn every_module_of_the_shell_guard_is_a_row_of_the_code_map_and_every_row_a_module(
) -> Result<(), String> {
    let root = root();
    let read = |path: &str| {
        fs::read_to_string(root.join(path)).map_err(|e| format!("cannot read {path}: {e}"))
    };
    let declared = declared_modules(&read("crates/shell/src/lib.rs")?);
    let mapped = mapped_modules(&read("docs/design/shell/code-map.md")?);
    assert!(
        !declared.is_empty(),
        "lib.rs declares no module: is it read right?"
    );
    let missing: Vec<_> = declared.difference(&mapped).collect();
    let stale: Vec<_> = mapped.difference(&declared).collect();
    assert!(
        missing.is_empty() && stale.is_empty(),
        "docs/design/shell/code-map.md, under `## The modules`, lacks a row for {missing:?} \
         and has a row for {stale:?}, which is no module of crates/shell/src/lib.rs"
    );
    Ok(())
}

#[test]
fn modules_and_rows_are_read() {
    let lib = "//! doc\n#[cfg(test)]\nmod a;\npub mod b;\npub(crate) mod c;\nmod d {\n}\nuse x;\n";
    assert_eq!(
        declared_modules(lib),
        ["a", "b", "c"].map(String::from).into()
    );
    let page = "## Other\n| `no` | x |\n## The modules\n\n| Module | What |\n| --- | --- |\n| `a` | x |\n| `b` | y |\n## After\n| `c` | z |\n";
    assert_eq!(mapped_modules(page), ["a", "b"].map(String::from).into());
}

/// Every `.rs` file under `dir`.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.is_dir() {
            sources(&path, found)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

/// The readers of `launch/read/` work on words alone. The code map says so,
/// and this keeps it true: no file there names `Split`, the walk's state.
#[test]
fn the_launch_readers_never_name_the_walks_state() -> Result<(), String> {
    let dir = root().join("crates/shell/src/launch/read");
    let mut files = Vec::new();
    sources(&dir, &mut files)?;
    assert!(!files.is_empty(), "no file under {}", dir.display());
    let naming: Vec<String> = files
        .iter()
        .filter(|file| {
            fs::read_to_string(file).is_ok_and(|text| {
                text.split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|word| word == "Split")
            })
        })
        .map(|file| file.display().to_string())
        .collect();
    assert!(naming.is_empty(), "these readers name Split: {naming:?}");
    Ok(())
}

/// Whether `path`, relative to `crates/shell/src`, is a file of the rules
/// or of the answers built on them: `detect`, `effect`, `located`,
/// `explain`, and `lib.rs`, which joins the stages.
fn judges(path: &Path) -> bool {
    let first = path
        .components()
        .next()
        .and_then(|part| part.as_os_str().to_str())
        .unwrap_or_default();
    let stem = first.strip_suffix(".rs").unwrap_or(first);
    matches!(stem, "detect" | "effect" | "located" | "explain" | "lib")
}

/// The split stage reads a line into units before any rule runs, so it never
/// imports from the rules. The code map says so, and this keeps it true: no
/// file outside `detect/`, `effect/`, `located/`, `explain.rs` and `lib.rs`
/// names `crate::detect`. What both stages need is in `programs/`.
#[test]
fn the_split_stage_never_names_the_rules() -> Result<(), String> {
    let src = root().join("crates/shell/src");
    let mut files = Vec::new();
    sources(&src, &mut files)?;
    assert!(!files.is_empty(), "no file under {}", src.display());
    let mut naming = Vec::new();
    for file in &files {
        let relative = file.strip_prefix(&src).map_err(|e| e.to_string())?;
        if judges(relative) {
            continue;
        }
        let text = fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        if text.contains("crate::detect") || text.contains("super::detect") {
            naming.push(relative.display().to_string());
        }
    }
    assert!(
        naming.is_empty(),
        "these files of the split stage name crate::detect; move what they need into \
         programs/: {naming:?}"
    );
    Ok(())
}

#[test]
fn the_rules_and_the_answers_are_told_from_the_split_stage() {
    for judging in [
        "detect.rs",
        "detect/judge.rs",
        "effect/reach.rs",
        "located.rs",
        "explain.rs",
        "lib.rs",
    ] {
        assert!(judges(Path::new(judging)), "{judging}");
    }
    for splitting in [
        "posix/command.rs",
        "launch/add/outcomes.rs",
        "programs/downloaders.rs",
        "words/dotglob.rs",
        "unit.rs",
    ] {
        assert!(!judges(Path::new(splitting)), "{splitting}");
    }
}
