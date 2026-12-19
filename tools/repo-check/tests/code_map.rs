//! Each code map names every module of its crate, and the paths it names
//! exist.
//!
//! A code map has a row for each `mod x;` of its crate's `lib.rs` under its
//! heading "The modules", and no row for a module that is not there. The maps
//! are in [`MAPS`]. The maps of the code reader and of core are also held to
//! name only source paths that exist.
//!
//! The shell guard's map is also checked in five more ways:
//! - each module is in one row of "The layers", and its files name only what
//!   that row allows;
//! - "The methods of `Checker` and `Judging` by file" names every method of
//!   each `impl` block, under `detect/`, of each type it names, and no other;
//! - the two tables of "The rules' entry points" name methods that exist,
//!   and the second names every rule method `judge_unit` calls;
//! - no file of `launch/read/` names `Split`;
//! - no file of the answers writes the line's `Split` or adds methods to it.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "this test reads the repository's own files, which no guard may do"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Each crate with a code map: its source folder, and the map.
const MAPS: [(&str, &str); 3] = [
    ("crates/shell/src", "docs/design/shell/code-map.md"),
    ("crates/code/src", "docs/design/code/code-map.md"),
    ("crates/core/src", "docs/design/core/code-map.md"),
];

/// Returns the repository's root, two folders above this crate.
fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Returns the modules `lib.rs` declares: each `mod x;`, public or not.
///
/// Any attribute on the lines above it is ignored.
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

/// Returns the module of each row of the table under `## The modules` of
/// `page`.
///
/// The module is the backticked first cell.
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

/// Returns the source paths `page` names in backticks.
///
/// Each is a code span with a `/` and no space that ends in `.rs` or `/`, such
/// as `python/walk.rs` or `read_whole/`. A span with no `/` names a file whose
/// folder the text gives, so it is not read.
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

/// Returns every `.rs` file under `dir`.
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

/// Checks that the readers of `launch/read/` work on words alone.
///
/// The code map says so, and this keeps it true: no file there names `Split`,
/// the walk's state.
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

/// Checks that the answers only read the line's `Split`.
///
/// The code map says so, and this keeps it true: no file of `detect`, `effect`,
/// `located` or `explain` takes a `&mut Split` or adds methods to `Split`.
#[test]
fn the_answers_never_write_the_walks_state() -> Result<(), String> {
    let src = root().join("crates/shell/src");
    let mut files = Vec::new();
    for module in ["detect", "effect", "located", "explain"] {
        let file = src.join(format!("{module}.rs"));
        if file.exists() {
            files.push(file);
        }
        let dir = src.join(module);
        if dir.is_dir() {
            sources(&dir, &mut files)?;
        }
    }
    assert!(
        files.len() > 4,
        "too few answer files under {}",
        src.display()
    );
    let mut writing = Vec::new();
    for file in &files {
        let text =
            fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
        if text.contains("&mut Split") || text.contains("impl Split") {
            writing.push(file.display().to_string());
        }
    }
    assert!(
        writing.is_empty(),
        "these answer files write Split; give it a `&self` method in `unit` instead: {writing:?}"
    );
    Ok(())
}

/// Returns the rows of the table under the heading `heading` of `page`.
///
/// Each row is a list of its cells, trimmed. The header row and the `---` row
/// are left out.
fn table_rows(page: &str, heading: &str) -> Vec<Vec<String>> {
    let mut inside = false;
    let mut rows = Vec::new();
    for line in page.lines() {
        if line.starts_with('#') {
            inside = line.trim_end() == heading;
            continue;
        }
        let Some(rest) = line.strip_prefix('|').filter(|_| inside) else {
            continue;
        };
        let cells: Vec<String> = rest
            .trim_end()
            .trim_end_matches('|')
            .split('|')
            .map(|cell| cell.trim().to_string())
            .collect();
        rows.push(cells);
    }
    // The first row is the header, and the second its `---` line.
    rows.into_iter().skip(2).collect()
}

/// Returns the backticked words of `cell`, in order.
fn backticked(cell: &str) -> Vec<String> {
    cell.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

/// What the modules of one row of "The layers" may name.
#[derive(Debug, PartialEq)]
enum MayName {
    /// Only these: a whole module (`arg`) or one item of one (`unit::Unit`).
    Only(BTreeSet<String>),
    /// Any module but these.
    AnyBut(BTreeSet<String>),
}

impl MayName {
    /// Whether a file of a row's module may name `item` of `module`.
    ///
    /// An `item` of `None` is the module itself (`crate::unit::{self, …}`).
    fn allows(&self, module: &str, item: Option<&str>) -> bool {
        match self {
            Self::Only(names) => {
                names.contains(module)
                    || item.is_some_and(|item| names.contains(&format!("{module}::{item}")))
            }
            Self::AnyBut(names) => !names.contains(module),
        }
    }
}

/// Returns the rows of the table under `## The layers` of `page`.
///
/// Each row holds its modules, and what they may name. A cell that starts with
/// "any module" allows every module but the backticked ones; any other allows
/// only those.
fn layers(page: &str) -> Vec<(Vec<String>, MayName)> {
    table_rows(page, "## The layers")
        .into_iter()
        .filter_map(|cells| {
            let modules = backticked(cells.get(1)?);
            let cell = cells.get(2)?;
            let named: BTreeSet<String> = backticked(cell).into_iter().collect();
            let may = if cell.starts_with("any module") {
                MayName::AnyBut(named)
            } else {
                MayName::Only(named)
            };
            Some((modules, may))
        })
        .collect()
}

/// Returns the paths a `use` tree or a path names, from the text after
/// `crate::`.
///
/// Examples are `unit::Arg`, `unit::{self, Arg}` and `{arg::Arg, unit::Unit}`.
/// Each path is its words, `self` included.
fn paths_after(text: &str) -> Vec<Vec<String>> {
    fn tree(text: &str, at: &mut usize, prefix: &[String], found: &mut Vec<Vec<String>>) {
        let bytes = text.as_bytes();
        let skip_blanks = |at: &mut usize| {
            while bytes.get(*at).is_some_and(u8::is_ascii_whitespace) {
                *at += 1;
            }
        };
        skip_blanks(at);
        if bytes.get(*at) == Some(&b'{') {
            *at += 1;
            loop {
                skip_blanks(at);
                match bytes.get(*at) {
                    None => return,
                    Some(b'}') => {
                        *at += 1;
                        return;
                    }
                    Some(b',') => *at += 1,
                    Some(_) => {
                        let before = *at;
                        tree(text, at, prefix, found);
                        if *at == before {
                            // Not a path: stop rather than loop.
                            return;
                        }
                    }
                }
            }
        }
        let start = *at;
        while bytes
            .get(*at)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            *at += 1;
        }
        let Some(word) = text.get(start..*at).filter(|word| !word.is_empty()) else {
            return;
        };
        let mut path = prefix.to_vec();
        path.push(word.to_string());
        if text.get(*at..).is_some_and(|rest| rest.starts_with("::")) {
            *at += 2;
            tree(text, at, &path, found);
        } else {
            found.push(path);
        }
    }
    let mut found = Vec::new();
    tree(text, &mut 0, &[], &mut found);
    found
}

/// Returns what `text` names of the crate's `modules`.
///
/// The text is a file of the module whose path is `module_path`. Each name is
/// the module and the item after it, if any. It reads paths that start with
/// `crate::`, and those whose `super::`s climb to the crate's root.
fn named_modules(
    text: &str,
    module_path: &[String],
    modules: &BTreeSet<String>,
) -> BTreeSet<(String, Option<String>)> {
    let mut named = BTreeSet::new();
    let mut add = |path: &[String]| {
        let Some(module) = path.first().filter(|first| modules.contains(*first)) else {
            return;
        };
        let item = path.get(1).filter(|item| *item != "self").cloned();
        named.insert((module.clone(), item));
    };
    for (at, _) in text.match_indices("crate::") {
        let before = text.get(..at).and_then(|b| b.chars().last());
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        for path in paths_after(text.get(at + "crate::".len()..).unwrap_or_default()) {
            add(&path);
        }
    }
    // `super::` as many times as the module is deep reaches the root.
    let to_root = "super::".repeat(module_path.len());
    for (at, _) in text.match_indices(&to_root) {
        let before = text.get(..at).and_then(|b| b.chars().last());
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':') {
            continue;
        }
        for path in paths_after(text.get(at + to_root.len()..).unwrap_or_default()) {
            add(&path);
        }
    }
    named
}

/// Returns each `.rs` file of the module `module`, under `src`, with its
/// module's path.
///
/// For example, `unit.rs` is `[unit]`, and `unit/split.rs` is `[unit, split]`.
fn module_files(src: &Path, module: &str) -> Result<Vec<(PathBuf, Vec<String>)>, String> {
    let mut files = vec![src.join(format!("{module}.rs"))];
    let folder = src.join(module);
    if folder.is_dir() {
        sources(&folder, &mut files)?;
    }
    files.retain(|file| file.is_file());
    files
        .into_iter()
        .map(|file| {
            let relative = file.strip_prefix(src).map_err(|e| e.to_string())?;
            let path = relative
                .with_extension("")
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            Ok((file.clone(), path))
        })
        .collect()
}

#[test]
fn each_module_names_only_what_its_layer_allows() -> Result<(), String> {
    let root = root();
    let read = |path: &Path| {
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
    };
    let src = root.join("crates/shell/src");
    let modules = declared_modules(&read(&src.join("lib.rs"))?);
    let layers = layers(&read(&root.join("docs/design/shell/code-map.md"))?);
    let placed: Vec<&String> = layers.iter().flat_map(|(names, _)| names).collect();
    let unplaced: Vec<&String> = modules.iter().filter(|m| !placed.contains(m)).collect();
    let twice: BTreeSet<&&String> = placed
        .iter()
        .filter(|m| placed.iter().filter(|other| other == m).count() > 1)
        .collect();
    let stale: Vec<&&String> = placed.iter().filter(|m| !modules.contains(**m)).collect();
    assert!(
        unplaced.is_empty() && twice.is_empty() && stale.is_empty(),
        "docs/design/shell/code-map.md, under `## The layers`: {unplaced:?} are in no row, \
         {twice:?} are in more than one, and {stale:?} are no module of lib.rs"
    );
    let mut wrong = Vec::new();
    for (names, may) in &layers {
        for module in names {
            for (file, path) in module_files(&src, module)? {
                let text = read(&file)?;
                for (other, item) in named_modules(&text, &path, &modules) {
                    if other != *module && !may.allows(&other, item.as_deref()) {
                        let name = item.map_or(other.clone(), |item| format!("{other}::{item}"));
                        let file = file.strip_prefix(&src).unwrap_or(&file).display();
                        wrong.push(format!("{file} names {name}"));
                    }
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "these files name what their layer does not allow (docs/design/shell/code-map.md, \
         `## The layers`); move what they need down a layer: {wrong:#?}"
    );
    Ok(())
}

#[test]
fn layers_and_the_paths_files_name_are_read() {
    let page = "## The layers\n\n| Layer | Modules | May name |\n| --- | --- | --- |\n\
                | The word | `a` | no other module |\n\
                | Leaves | `b`, `c` | `a`, and `d::Item` |\n\
                | Top | `d` | any module but `e` |\n## Next\n| x | `f` | `g` |\n";
    let read = layers(page);
    assert_eq!(read.len(), 3);
    assert_eq!(
        read[0],
        (vec!["a".to_string()], MayName::Only(BTreeSet::new()))
    );
    let (leaves, may) = &read[1];
    assert_eq!(leaves, &["b", "c"]);
    assert!(may.allows("a", None) && may.allows("a", Some("X")));
    assert!(may.allows("d", Some("Item")) && !may.allows("d", Some("Other")));
    assert!(!may.allows("d", None) && !may.allows("e", None));
    assert!(read[2].1.allows("a", None) && !read[2].1.allows("e", Some("X")));

    let modules: BTreeSet<String> = ["arg", "unit", "posix"].map(String::from).into();
    let text = "use crate::arg::Arg;\nuse crate::unit::{self, Split, Unit};\n\
                use crate::{posix::OPAQUE, Shell};\nfn f() { super::super::arg::x(); }\n\
                // [`crate::unit::Split`]\nmy_crate::posix::no;\n";
    let named = named_modules(text, &["words".to_string(), "x".to_string()], &modules);
    let named: Vec<(&str, Option<&str>)> = named
        .iter()
        .map(|(module, item)| (module.as_str(), item.as_deref()))
        .collect();
    assert_eq!(
        named,
        [
            ("arg", Some("Arg")),
            ("arg", Some("x")),
            ("posix", Some("OPAQUE")),
            ("unit", None),
            ("unit", Some("Split")),
            ("unit", Some("Unit")),
        ]
    );
}

/// Returns the type an `impl` line opens a block of, unless it implements a
/// trait.
///
/// `impl<'a> Checker<'a> {` gives `Checker`, and `impl Debug for X {` gives
/// `None`.
fn impl_type(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("impl")?;
    if !line.ends_with('{') || line.contains(" for ") {
        return None;
    }
    let rest = match rest.strip_prefix('<') {
        Some(generics) => generics.split_once('>')?.1,
        None => rest,
    };
    let rest = rest.trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    rest.get(..end).filter(|name| !name.is_empty())
}

/// Returns the methods of each `impl` block of the type `type_name` in `text`.
///
/// A method is a `fn` one level inside the block.
fn impl_methods(text: &str, type_name: &str) -> Vec<String> {
    let mut inside = false;
    let mut methods = Vec::new();
    for line in text.lines() {
        if line.starts_with("impl") {
            inside = impl_type(line) == Some(type_name);
            continue;
        }
        if line == "}" {
            inside = false;
            continue;
        }
        let Some(rest) = line.strip_prefix("    ").filter(|_| inside) else {
            continue;
        };
        let rest = match rest.strip_prefix("pub") {
            Some(after) if after.starts_with('(') => {
                after.split_once(") ").map_or(after, |(_, tail)| tail)
            }
            Some(after) => after.trim_start(),
            None => rest,
        };
        let rest = rest.strip_prefix("const ").unwrap_or(rest);
        if let Some(name) = rest.strip_prefix("fn ") {
            let name: String = name
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            methods.push(name);
        }
    }
    methods
}

/// The heading of the table of methods by file in the shell's code map.
const METHODS_HEADING: &str = "## The methods of `Checker` and `Judging` by file";

/// Returns the shell's code map, and each file of `detect` by its path under
/// `src`.
fn detect_sources() -> Result<(String, BTreeMap<String, String>), String> {
    let root = root();
    let src = root.join("crates/shell/src");
    let mut files = vec![src.join("detect.rs")];
    sources(&src.join("detect"), &mut files)?;
    let mut texts = BTreeMap::new();
    for file in &files {
        let text = fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let relative = file.strip_prefix(&src).map_err(|e| e.to_string())?;
        texts.insert(relative.to_string_lossy().replace('\\', "/"), text);
    }
    let page = fs::read_to_string(root.join("docs/design/shell/code-map.md"))
        .map_err(|e| format!("cannot read the code map: {e}"))?;
    Ok((page, texts))
}

/// Returns the methods of `type_name` in each file of `texts` that implements
/// it.
fn methods_by_file(
    texts: &BTreeMap<String, String>,
    type_name: &str,
) -> BTreeMap<String, BTreeSet<String>> {
    texts
        .iter()
        .filter_map(|(file, text)| {
            let methods = impl_methods(text, type_name);
            (!methods.is_empty()).then(|| (file.clone(), methods.into_iter().collect()))
        })
        .collect()
}

#[test]
fn the_index_of_methods_names_each_method_in_its_file() -> Result<(), String> {
    let (page, texts) = detect_sources()?;
    let mut indexed: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for cells in table_rows(&page, METHODS_HEADING) {
        let (Some(file), Some(type_name), Some(methods)) = (
            cells
                .first()
                .and_then(|cell| backticked(cell).into_iter().next()),
            cells
                .get(1)
                .and_then(|cell| backticked(cell).into_iter().next()),
            cells.get(2),
        ) else {
            continue;
        };
        indexed
            .entry((file, type_name))
            .or_default()
            .extend(backticked(methods));
    }
    let types: BTreeSet<&String> = indexed.keys().map(|(_, type_name)| type_name).collect();
    assert!(
        types.len() > 1 && indexed.len() > 10,
        "few rows under {METHODS_HEADING}: is it read right?"
    );
    let mut found = BTreeMap::new();
    for type_name in types {
        for (file, methods) in methods_by_file(&texts, type_name) {
            found.insert((file, type_name.clone()), methods);
        }
    }
    if indexed != found {
        let rows: Vec<String> = found
            .iter()
            .map(|((file, type_name), methods)| {
                let methods: Vec<String> = methods.iter().map(|m| format!("`{m}`")).collect();
                format!("| `{file}` | `{type_name}` | {} |", methods.join(", "))
            })
            .collect();
        return Err(format!(
            "docs/design/shell/code-map.md, under {METHODS_HEADING}, is out of date. Its rows \
             should be:\n{}",
            rows.join("\n")
        ));
    }
    Ok(())
}

/// Returns the methods `self` calls in the body of the method `name` of `text`.
fn called_in(text: &str, name: &str) -> BTreeSet<String> {
    let opening = format!("fn {name}(");
    let Some(start) = text.find(&opening) else {
        return BTreeSet::new();
    };
    let body = text.get(start..).unwrap_or_default();
    let end = body.find("\n    }\n").unwrap_or(body.len());
    let body = body.get(..end).unwrap_or_default();
    body.match_indices("self.")
        .filter_map(|(at, _)| {
            let rest = body.get(at + "self.".len()..)?;
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_')?;
            let (name, after) = rest.split_at(end);
            after.starts_with('(').then(|| name.to_string())
        })
        .collect()
}

#[test]
fn the_entry_points_name_methods_that_exist() -> Result<(), String> {
    let (page, texts) = detect_sources()?;
    let has = |file: &str, type_name: &str, method: &str| {
        texts
            .get(file)
            .is_some_and(|text| impl_methods(text, type_name).iter().any(|m| m == method))
    };
    let mut wrong = Vec::new();
    let steps = table_rows(&page, "### The steps of `findings`");
    assert!(
        steps.len() > 4,
        "few steps of `findings`: is it read right?"
    );
    for cells in steps {
        let words: Vec<String> = cells.iter().take(3).flat_map(|c| backticked(c)).collect();
        if let [method, type_name, file] = words.as_slice() {
            if !has(file, type_name, method) {
                wrong.push(format!("`{type_name}::{method}` is not in `{file}`"));
            }
        }
    }
    let rules = table_rows(&page, "### The rules `judge_unit` calls");
    let mut listed = BTreeSet::new();
    for cells in &rules {
        let words: Vec<String> = cells.iter().take(2).flat_map(|c| backticked(c)).collect();
        if let [method, file] = words.as_slice() {
            if !has(file, "Checker", method) {
                wrong.push(format!("`Checker::{method}` is not in `{file}`"));
            }
            listed.insert(method.clone());
        }
    }
    let called = texts
        .get("detect.rs")
        .map(|text| called_in(text, "judge_unit"))
        .unwrap_or_default();
    assert!(
        called.len() > 10,
        "`judge_unit` calls few methods: is it read right?"
    );
    for method in called.difference(&listed) {
        wrong.push(format!(
            "`judge_unit` calls `{method}`, which the table leaves out"
        ));
    }
    for method in listed.difference(&called) {
        wrong.push(format!(
            "the table names `{method}`, which `judge_unit` does not call"
        ));
    }
    assert!(
        wrong.is_empty(),
        "docs/design/shell/code-map.md, under \"The rules' entry points\": {wrong:#?}"
    );
    Ok(())
}

#[test]
fn impl_methods_are_read() {
    let text = "impl Checker<'_> {\n    /// doc\n    pub(super) fn a(&self) {\n        \
                fn inner() {}\n    }\n\n    fn b(&self) {}\n    pub(crate) const fn c() {}\n}\n\
                impl Other {\n    fn d(&self) {}\n}\nimpl<'a> Checker<'a> {\n    fn e() {}\n}\n\
                impl Debug for Checker<'_> {\n    fn fmt() {}\n}\n";
    assert_eq!(impl_methods(text, "Checker"), ["a", "b", "c", "e"]);
    assert_eq!(impl_methods(text, "Other"), ["d"]);
    assert_eq!(impl_type("impl<'a> Judging<'a> {"), Some("Judging"));
    assert_eq!(impl_type("impl Owners {"), Some("Owners"));
    assert_eq!(impl_type("impl Debug for Owners {"), None);
    let body = "    fn judge_unit(&mut self) {\n        self.a(1);\n        self.b.c();\n        \
                self.d(\n    }\n    fn other(&self) {\n        self.e();\n    }\n";
    assert_eq!(
        called_in(body, "judge_unit"),
        ["a", "d"].map(String::from).into()
    );
}
