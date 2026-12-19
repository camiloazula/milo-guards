//! Reading a workflow's jobs, steps and keys as plain block YAML.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

/// Returns a file at the repository root, or a message saying which one is
/// missing.
pub(crate) fn read(relative: &str) -> Result<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative);
    fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {relative} ({e}) at {}", path.display()))
}

/// Returns the recipes `recipe` depends on in `justfile`, in order.
pub(crate) fn dependencies(justfile: &str, recipe: &str) -> Result<Vec<String>, String> {
    let head = format!("{recipe}:");
    justfile
        .lines()
        .find_map(|line| line.strip_prefix(&head))
        .map(|rest| rest.split_whitespace().map(str::to_string).collect())
        .ok_or_else(|| format!("the justfile has no recipe `{recipe}`"))
}

/// Keys that skip or forgive a job, a step or a system.
///
/// Keys that change how or where a step runs are here too.
///
/// A held job runs what it shows, so these are refused in it. None of the held
/// jobs uses one.
pub(crate) const REFUSED: [&str; 7] = [
    "if",
    "continue-on-error",
    "needs",
    "shell",
    "include",
    "exclude",
    "working-directory",
];

/// One key of a job: the keys above it, its own, and its value.
///
/// The keys above it are inside the job, with `-N` for the Nth item of a list.
/// The value is unquoted.
#[derive(Debug)]
pub(crate) struct Entry {
    pub(super) path: Vec<String>,
    pub(super) value: String,
}

/// Returns how many spaces `line` starts with.
pub(crate) fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// Returns `line` without a comment after it.
pub(crate) fn uncommented(line: &str) -> &str {
    line.split_once(" #")
        .map_or(line, |(before, _)| before)
        .trim_end()
}

/// Whether `line` holds nothing: blank, or a comment.
pub(crate) fn blank(line: &str) -> bool {
    let text = line.trim();
    text.is_empty() || text.starts_with('#')
}

/// Returns the lines of the job `name`.
///
/// They are those below ` name:` inside `jobs:`, up to the next job or the end
/// of `jobs:`.
pub(crate) fn lines_of<'a>(workflow: &'a str, name: &str) -> Result<Vec<&'a str>, String> {
    let lines: Vec<&str> = workflow.lines().collect();
    let tops: Vec<usize> = (0..lines.len())
        .filter(|&i| uncommented(lines[i]) == "jobs:")
        .collect();
    let [top] = tops[..] else {
        return Err(format!(
            "ci.yml must have one line `jobs:`, at the start of the line, and has {}",
            tops.len()
        ));
    };
    let jobs: Vec<&str> = lines[top + 1..]
        .iter()
        .copied()
        .take_while(|line| blank(line) || indent(line) > 0)
        .collect();
    let head = format!("  {name}:");
    let heads: Vec<usize> = (0..jobs.len())
        .filter(|&i| uncommented(jobs[i]) == head)
        .collect();
    match heads[..] {
        [at] => Ok(jobs[at + 1..]
            .iter()
            .copied()
            .take_while(|line| blank(line) || indent(line) > 2)
            .collect()),
        [] => Err(format!(
            "ci.yml has no job `{name}` under `jobs:`, written `  {name}:` on a line of its own"
        )),
        _ => Err(format!("ci.yml has the job `{name}` twice")),
    }
}

/// Whether `key` is written the one way this reader reads a key: bare.
pub(crate) fn bare(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Returns `value` without its comment and its quotes.
pub(crate) fn plain(value: &str) -> String {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            if !inner.contains(quote) {
                return inner.to_string();
            }
        }
    }
    value
        .split_once(" #")
        .map_or(value, |(before, _)| before)
        .trim_end()
        .to_string()
}

/// Returns the keys of the job `name` in `workflow`, in order.
///
/// It returns why a line of it is refused instead.
pub(crate) fn job(workflow: &str, name: &str) -> Result<Vec<Entry>, String> {
    parse(workflow, name, false)
}

/// The step that keeps what a failed fuzz run found.
///
/// It is the one step of a held job an `if:` may be on.
pub(crate) const KEEPS_FOUND: &str = "${{ failure() }}";

/// Returns the key and the value of the content of a line.
///
/// The content is `key: value`, `key:`, or no key and the whole content as the
/// value.
fn key_and_value(content: &str) -> (&str, &str) {
    match content.split_once(": ") {
        Some((key, value)) => (key, value),
        None => match content.strip_suffix(':') {
            Some(key) => (key, ""),
            None => ("", content),
        },
    }
}

/// Whether `value` opens a block scalar: `|` or `>` and its indicators.
fn block_scalar(value: &str) -> bool {
    value.starts_with(['|', '>'])
        && value[1..]
            .chars()
            .all(|c| matches!(c, '+' | '-' | '0'..='9'))
}

/// Returns why a key and its value are refused, or `None` when they are read.
fn refused_pair(key: &str, value: &str, failure_step: bool) -> Option<&'static str> {
    if key.is_empty() {
        return Some(
            "a line with no key (a plain list item, an explicit `? key` or its `: value`) \
             is refused, not read",
        );
    }
    if !bare(key) {
        return Some(
            "a key is written bare, as `run:`: a quoted key, a flow mapping `{…}` and a \
             merge `<<` are refused, not read",
        );
    }
    let kept = failure_step && key == "if" && plain(value) == KEEPS_FOUND;
    if REFUSED.contains(&key) && !kept {
        return Some("this key can keep the job from running what it shows, so it is refused here");
    }
    let value = value.trim();
    if value.starts_with(['{', '&', '*', '!'])
        || value.starts_with('[') && key != "os" && key != "target"
    {
        return Some("a flow mapping or list, an anchor, an alias and a tag are refused, not read");
    }
    if block_scalar(value) && key == "run" {
        return Some("a `run:` is written on its line, not as a block");
    }
    None
}

/// Returns the keys of a job as [`job`] does, with one `if:` read.
///
/// When `failure_step` is set, `if: ${{ failure() }}` is read rather than
/// refused. The test [`fuzz_job`] holds where it is.
pub(crate) fn parse(workflow: &str, name: &str, failure_step: bool) -> Result<Vec<Entry>, String> {
    let refuse = |line: &str, why: &str| Err(format!("job `{name}`, `{}`: {why}", line.trim()));
    let mut entries: Vec<Entry> = Vec::new();
    let mut seen = HashSet::new();
    // The open keys and list items, each with the column it starts at.
    //
    // Each also says whether it is a key with no value on its line. A list may
    // sit under such a key at the key's own column: `steps:` then `- run:`
    // below it, unindented.
    let mut stack: Vec<(usize, String, bool)> = Vec::new();
    let mut items: HashMap<Vec<String>, usize> = HashMap::new();
    // A key whose value is on its line: a deeper line is that value going
    // on, read as text after a block's `|` or `>` and refused otherwise.
    let mut open: Option<(usize, bool)> = None;
    for line in lines_of(workflow, name)? {
        if line.contains('\t') {
            return refuse(line, "a tab anywhere in a held job is refused, not read");
        }
        if line.trim().is_empty() {
            continue;
        }
        let mut column = indent(line);
        if let Some((key, block)) = open {
            if column > key {
                if block {
                    continue;
                }
                return refuse(
                    line,
                    "a value continued on the next line is refused, not read",
                );
            }
            open = None;
        }
        if blank(line) {
            continue;
        }
        let mut content = &line[column..];
        let item = content.starts_with("- ");
        stack.retain(|(at, _, parent)| *at < column || (item && *at == column && *parent));
        while let Some(rest) = content.strip_prefix('-') {
            if !rest.starts_with(' ') {
                break;
            }
            let parent: Vec<String> = stack.iter().map(|(_, key, _)| key.clone()).collect();
            let index = items.entry(parent).or_insert(0);
            stack.push((column, format!("-{index}"), false));
            *index += 1;
            let text = rest.trim_start_matches(' ');
            column += 1 + rest.len() - text.len();
            content = text;
        }
        let (key, value) = key_and_value(content);
        if let Some(why) = refused_pair(key, value, failure_step) {
            return refuse(line, why);
        }
        let value = value.trim();
        let is_block = block_scalar(value);
        if !value.is_empty() {
            open = Some((column, is_block));
        }
        stack.push((column, key.to_string(), value.is_empty()));
        let path: Vec<String> = stack.iter().map(|(_, key, _)| key.clone()).collect();
        if !seen.insert(path.clone()) {
            return refuse(line, "a key written twice in one place");
        }
        entries.push(Entry {
            path,
            value: plain(value),
        });
    }
    Ok(entries)
}

/// Returns the commands of every `run:` step of the job `name` in `workflow`,
/// in order.
///
/// A `run:` anywhere but on a step is refused.
pub(crate) fn runs(workflow: &str, name: &str) -> Result<Vec<String>, String> {
    let entries = job(workflow, name)?;
    let mut found = Vec::new();
    for entry in &entries {
        if entry.path.last().is_some_and(|key| key == "run") {
            if !entry.at(&["steps", "-", "run"]) {
                return Err(format!(
                    "job `{name}`: a `run:` at `{}` is not on a step (`steps:`, then `- run:`), and is refused",
                    entry.path.join(".")
                ));
            }
            found.push(entry.value.clone());
        }
    }
    Ok(found)
}

/// Returns the value at `path` in the job `name` of `workflow`.
pub(crate) fn setting(workflow: &str, name: &str, path: &[&str]) -> Result<String, String> {
    job(workflow, name)?
        .into_iter()
        .find(|entry| entry.at(path))
        .map(|entry| entry.value)
        .ok_or_else(|| format!("the job `{name}` of ci.yml has no `{}:`", path.join(".")))
}

/// Returns the systems the job `name` runs on: its `strategy.matrix.os: [a,
/// b]`, in order.
pub(crate) fn systems(workflow: &str, name: &str) -> Result<Vec<String>, String> {
    matrix(workflow, name, "os")
}

/// Returns the list `strategy.matrix.KEY: [a, b]` of the job `name`, in order.
pub(crate) fn matrix(workflow: &str, name: &str, key: &str) -> Result<Vec<String>, String> {
    let list = setting(workflow, name, &["strategy", "matrix", key])?;
    let inner = list
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .ok_or_else(|| {
            format!("the job `{name}` names its matrix `{key}: [a, b]`, not `{key}: {list}`")
        })?;
    Ok(inner
        .split(',')
        .map(|item| item.trim().to_string())
        .collect())
}

/// Returns the fuzz job's keys, with its one `if:` read, or why not.
///
/// The `if:` may be only on its last step, which uses `actions/upload-artifact`
/// and runs nothing.
pub(crate) fn fuzz_job(workflow: &str, name: &str) -> Result<Vec<Entry>, String> {
    let entries = parse(workflow, name, true)?;
    let step = |entry: &Entry| entry.path.get(1).cloned();
    let last = entries
        .iter()
        .filter(|entry| entry.path.first().is_some_and(|key| key == "steps"))
        .filter_map(step)
        .next_back();
    for entry in entries
        .iter()
        .filter(|entry| entry.path.last().is_some_and(|key| key == "if"))
    {
        let on_last = entry.at(&["steps", "-", "if"]) && step(entry) == last;
        let uploads = entries.iter().any(|other| {
            step(other) == step(entry)
                && other.at(&["steps", "-", "uses"])
                && other.value.starts_with("actions/upload-artifact@")
        });
        let runs = entries
            .iter()
            .any(|other| step(other) == step(entry) && other.at(&["steps", "-", "run"]));
        if !on_last || !uploads || runs {
            return Err(format!(
                "job `{name}`: `if: {KEEPS_FOUND}` is on its last step alone, which keeps what a \
                 failed run found with actions/upload-artifact and runs nothing: found it at `{}`",
                entry.path.join(".")
            ));
        }
    }
    Ok(entries)
}

/// Returns the names of the keys right under the top-level key `top` of
/// `workflow`.
///
/// They are its `on:` triggers, in order.
pub(crate) fn under_top(workflow: &str, top: &str) -> Vec<String> {
    let head = format!("{top}:");
    workflow
        .lines()
        .skip_while(|line| uncommented(line) != head)
        .skip(1)
        .take_while(|line| blank(line) || indent(line) > 0)
        .filter(|line| !blank(line) && indent(line) == 2)
        .filter_map(|line| {
            line.trim()
                .strip_suffix(':')
                .or_else(|| line.trim().split_once(": ").map(|(key, _)| key))
        })
        .map(str::to_string)
        .collect()
}

/// Returns the names of the `[[bin]]` programs `manifest` names, in order.
pub(crate) fn programs(manifest: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_bin = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_bin = line == "[[bin]]";
            continue;
        }
        if let Some(name) = in_bin
            .then(|| line.strip_prefix("name"))
            .flatten()
            .and_then(|rest| rest.trim_start().strip_prefix('='))
        {
            found.push(name.trim().trim_matches('"').to_string());
        }
    }
    found
}
