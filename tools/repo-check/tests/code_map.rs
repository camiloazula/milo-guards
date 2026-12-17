//! Each code map names every module of its crate, and the paths it names
//! exist.
//!
//! A code map has a row for each `mod x;` of its crate's `lib.rs` under its
//! heading "The modules", and no row for a module that is not there. The maps
//! are in [`MAPS`]. The maps of the code reader and of core are also held to
//! name only source paths that exist.
//!
//! The shell guard's map makes promises about its layers, and the tests at
//! the end of this file keep them.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Each crate with a code map: its source folder, and the map.
const MAPS: [(&str, &str); 3] = [
    ("crates/shell/src", "docs/design/shell/code-map.md"),
    ("crates/code/src", "docs/design/code/code-map.md"),
    ("crates/core/src", "docs/design/core/code-map.md"),
];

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
fn every_module_is_a_row_of_its_code_map_and_every_row_a_module() -> Result<(), String> {
    let root = root();
    let read = |path: &str| {
        fs::read_to_string(root.join(path)).map_err(|e| format!("cannot read {path}: {e}"))
    };
    let mut problems = Vec::new();
    for (src, map) in MAPS {
        let declared = declared_modules(&read(&format!("{src}/lib.rs"))?);
        let mapped = mapped_modules(&read(map)?);
        assert!(
            !declared.is_empty(),
            "{src}/lib.rs declares no module: is it read right?"
        );
        let missing: Vec<_> = declared.difference(&mapped).collect();
        let stale: Vec<_> = mapped.difference(&declared).collect();
        if !missing.is_empty() || !stale.is_empty() {
            problems.push(format!(
                "{map}, under `## The modules`, lacks a row for {missing:?} and has a row \
                 for {stale:?}, which is no module of {src}/lib.rs"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

/// The source paths `page` names in backticks: each code span with a `/`
/// and no space that ends in `.rs` or `/`, such as `python/walk.rs` or
/// `read_whole/`. A span with no `/` names a file whose folder the text
/// gives, so it is not read.
fn source_paths(page: &str) -> BTreeSet<String> {
    page.split('`')
        .skip(1)
        .step_by(2)
        .filter(|span| {
            span.contains('/')
                && !span.contains(char::is_whitespace)
                && (span.ends_with('/')
                    || Path::new(span)
                        .extension()
                        .is_some_and(|extension| extension == "rs"))
        })
        .map(str::to_string)
        .collect()
}

#[test]
fn every_source_path_the_code_and_core_maps_name_exists() -> Result<(), String> {
    let root = root();
    let mut missing = Vec::new();
    for (src, map) in &MAPS[1..] {
        let page =
            fs::read_to_string(root.join(map)).map_err(|e| format!("cannot read {map}: {e}"))?;
        let paths = source_paths(&page);
        assert!(
            paths.len() > 5,
            "{map} names few source paths: is it read right?"
        );
        missing.extend(
            paths
                .into_iter()
                .filter(|path| !path.starts_with("crates/"))
                .filter(|path| !root.join(src).join(path).exists())
                .map(|path| format!("{map}: `{path}` is not in {src}")),
        );
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
    Ok(())
}

#[test]
fn source_paths_are_spans_with_a_folder() {
    let page = "`lib.rs`, `python/walk.rs`, `read_whole/`, `a b/c.rs`, `x/y`, `crates/code/tests/cases/acts.cases`";
    assert_eq!(
        source_paths(page),
        ["python/walk.rs", "read_whole/"].map(String::from).into()
    );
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
