//! Reading a workflow line by line, and what could pick a Rust in it.

use crate::{CI, FUZZ, FUZZ_JOB, FUZZ_TOOLCHAIN, OLDEST_JOB};

/// One key of a workflow: the keys above it, its own, and its value.
///
/// The value has no comment and no quotes.
///
/// The keys above it are found by indentation. The keys of an item of a list
/// sit at the column after its `- `.
#[derive(Debug)]
pub(crate) struct Key {
    pub(super) above: Vec<String>,
    pub(super) key: String,
    pub(super) value: String,
}

/// A line of a workflow, as it is read here.
#[derive(Debug)]
pub(crate) enum Line {
    /// Blank, or a comment.
    Blank,
    /// A key written bare (`run:`), where it sits.
    Key(Key),
    /// Anything else, which no key reads.
    ///
    /// Such a line is a line of a block (`run: |`), a value continued from the
    /// line above, or a line whose key is not bare. Such keys are a quoted key,
    /// a flow mapping, and a plain list item. `label` is set when the line goes
    /// on a `name:`, a step's or a job's label.
    Text { text: String, label: bool },
}

/// Whether `key` is written bare, the one way a key is read here.
///
/// The `ci_jobs` test reads a key the same way.
pub(crate) fn bare(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Returns `line` without a comment after it.
///
/// A comment is a `#` at its start or after a space, outside quotes.
///
/// An unclosed quote keeps the rest of the line, so a line is never cut shorter
/// than it is.
pub(crate) fn uncommented(line: &str) -> &str {
    let mut quote = None;
    let mut previous = ' ';
    for (at, c) in line.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' && previous.is_whitespace() => return &line[..at],
            None => {}
        }
        previous = c;
    }
    line
}

/// Returns every line of `workflow`, read as the `ci_jobs` test reads a job.
///
/// A key starts at its own column, after any `- `. A key with a value on its
/// line makes every deeper line below it text: a block after `|` or `>`, and a
/// plain value continued otherwise. A line whose key is not bare is text.
pub(crate) fn lines(workflow: &str) -> Vec<(&str, Line)> {
    let mut found = Vec::new();
    let mut stack: Vec<(usize, String)> = Vec::new();
    // A key whose value is on its line: its column, and whether it is a
    // `name:`.
    let mut open: Option<(usize, bool)> = None;
    for raw in workflow.lines() {
        let text = uncommented(raw);
        let mut content = text.trim_start_matches(' ');
        let mut column = text.len() - content.len();
        if let Some((at, label)) = open {
            if content.trim().is_empty() || column > at {
                let line = if content.trim().is_empty() {
                    Line::Blank
                } else {
                    Line::Text {
                        text: content.trim().to_string(),
                        label,
                    }
                };
                found.push((raw, line));
                continue;
            }
            open = None;
        }
        if content.trim().is_empty() {
            found.push((raw, Line::Blank));
            continue;
        }
        while let Some(rest) = content.strip_prefix("- ") {
            let item = rest.trim_start_matches(' ');
            column += content.len() - item.len();
            content = item;
        }
        let content = content.trim_end();
        let (key, value) = match content.split_once(": ") {
            Some((key, value)) => (key, value.trim()),
            None => content
                .strip_suffix(':')
                .map_or(("", content), |key| (key, "")),
        };
        if !bare(key) {
            found.push((
                raw,
                Line::Text {
                    text: content.to_string(),
                    label: false,
                },
            ));
            continue;
        }
        stack.retain(|(at, _)| *at < column);
        if !value.is_empty() {
            open = Some((column, key == "name"));
        }
        let key = key.to_string();
        found.push((
            raw,
            Line::Key(Key {
                above: stack.iter().map(|(_, key)| key.clone()).collect(),
                key: key.clone(),
                value: value.trim_matches(['"', '\'']).to_string(),
            }),
        ));
        stack.push((column, key));
    }
    found
}

/// Returns how many steps of `workflow` install Rust.
///
/// It counts every line, a key or not, that names the install action.
pub(crate) fn install_steps(workflow: &str) -> usize {
    workflow
        .lines()
        .filter(|line| uncommented(line).contains("dtolnay/rust-toolchain@"))
        .count()
}

/// What `rustup` may do in a step.
///
/// It may add to the Rust the install step put in, or show it.
///
/// Anything else can install or select a Rust (`default`, `override`,
/// `toolchain`, `run`, `install`, `update`), which the install step's
/// `toolchain:` input and the job's `RUSTUP_TOOLCHAIN` do.
pub(crate) const RUSTUP_ALLOWED: [&str; 4] = [
    "rustup component add ",
    "rustup target add ",
    "rustup show",
    "rustup --version",
];

/// Returns `text` with white space squeezed, so a command split over lines
/// reads as one.
///
/// Each run of white space becomes one space, and a backslash before a line
/// break goes.
pub(crate) fn normalised(text: &str) -> String {
    text.replace("\\\n", " ")
        .split_whitespace()
        .filter(|word| *word != "\\")
        .collect::<Vec<_>>()
        .join(" ")
}

/// Returns why `text`, what a workflow could run, is refused, if it is.
///
/// It is refused when it picks a Rust with `cargo +`, `rustc +` or a `rustup`
/// that is not allowed.
pub(crate) fn refused_command(text: &str) -> Option<String> {
    let text = normalised(text);
    let around = |at: usize| {
        let from = text[..at]
            .char_indices()
            .rev()
            .nth(30)
            .map_or(0, |(i, _)| i);
        let to = text[at..]
            .char_indices()
            .nth(40)
            .map_or(text.len(), |(i, _)| at + i);
        text[from..to].to_string()
    };
    for picks in ["cargo +", "rustc +"] {
        if let Some(at) = text.find(picks) {
            return Some(format!(
                "`…{}…` picks a Rust of its own with `{picks}…`",
                around(at)
            ));
        }
    }
    let mut start = 0;
    while let Some(found) = text[start..].find("rustup") {
        let at = start + found;
        if !RUSTUP_ALLOWED
            .iter()
            .any(|allowed| text[at..].starts_with(allowed))
        {
            return Some(format!(
                "`…{}…` runs rustup other than to add a component or a target or to show the \
                 toolchain, which can install or select another Rust",
                around(at)
            ));
        }
        start = at + "rustup".len();
    }
    None
}

/// Returns everything a step could run in `lines`, read whole, and the keys it
/// holds.
///
/// It returns the first line that names a Rust other than where it is read
/// instead.
fn scan_lines<'a>(file: &str, lines: &'a [(&str, Line)]) -> Result<(String, Vec<&'a Key>), String> {
    // Everything a step could run, read whole: every line but a blank, a
    // comment and a label, whether a key reads it or not.
    let mut runnable = String::new();
    let mut keys = Vec::new();
    for (raw, line) in lines {
        let label = match line {
            Line::Blank => continue,
            Line::Key(key) => {
                keys.push(key);
                key.key == "name"
            }
            Line::Text { label, .. } => *label,
        };
        if label {
            continue;
        }
        let text = uncommented(raw).trim();
        runnable.push_str(text);
        runnable.push('\n');
        let key = match line {
            Line::Key(key) => Some(key.key.as_str()),
            _ => None,
        };
        if text.contains("RUSTUP_TOOLCHAIN") && key != Some("RUSTUP_TOOLCHAIN") {
            return Err(format!(
                "{file}: `{text}` names RUSTUP_TOOLCHAIN other than as a bare key of an `env:`, \
                 where it is read"
            ));
        }
        let names_install = matches!(line, Line::Key(k) if k.key == "uses"
            && k.value.starts_with("dtolnay/rust-toolchain@"));
        if text.contains("toolchain") && key != Some("toolchain") && !names_install {
            return Err(format!(
                "{file}: `{text}` names a toolchain other than as the bare `toolchain:` input of \
                 an install step, where it is read"
            ));
        }
    }
    Ok((runnable, keys))
}

/// Returns the values of `RUSTUP_TOOLCHAIN` in the workflow's own `env:` and
/// the `held` job's.
///
/// It returns the first place it is set anywhere else instead.
fn env_toolchains<'a>(
    file: &str,
    keys: &[&'a Key],
    held: Option<&str>,
) -> Result<(Vec<&'a str>, Vec<&'a str>), String> {
    let mut global = Vec::new();
    let mut overrides = Vec::new();
    for key in keys.iter().filter(|key| key.key == "RUSTUP_TOOLCHAIN") {
        if key.under(&["env"]) {
            global.push(key.value.as_str());
        } else if held.is_some_and(|job| key.under(&["jobs", job, "env"])) {
            overrides.push(key.value.as_str());
        } else {
            return Err(format!(
                "{file} sets RUSTUP_TOOLCHAIN under `{}`: the workflow's `env:` names the pinned \
                 Rust, and only the `{OLDEST_JOB}` job of ci.yml overrides it, in its own `env:`",
                key.above.join(".")
            ));
        }
    }
    Ok((global, overrides))
}

/// Whether `workflow`, the file `file`, names the right Rust everywhere.
///
/// It returns the first place it does not instead.
///
/// It must name the pinned Rust everywhere but in two jobs. The oldest-rust job
/// of ci.yml names the oldest supported one. The fuzz job of fuzz.yml installs
/// the fuzzing nightly too, beside the pinned one. Nothing else may pick a
/// toolchain.
pub(crate) fn check_workflow(
    file: &str,
    workflow: &str,
    pinned: &str,
    oldest: &str,
    nightly: &str,
) -> Result<(), String> {
    let installs = install_steps(workflow);
    let held = (file == CI).then_some(OLDEST_JOB);
    let fuzzing = (file == FUZZ).then_some(FUZZ_JOB);
    let lines = lines(workflow);
    let (runnable, keys) = scan_lines(file, &lines)?;
    if let Some(why) = refused_command(&runnable) {
        return Err(format!(
            "{file}: {why}; a job's Rust is its RUSTUP_TOOLCHAIN and its install step's \
             `toolchain:` input"
        ));
    }
    let inputs: Vec<&&Key> = keys.iter().filter(|key| key.key == "toolchain").collect();
    if inputs.len() != installs {
        return Err(format!(
            "every Rust install step in {file} (dtolnay/rust-toolchain) needs a `toolchain:` \
             input, and only those do: found {} inputs and {installs} steps",
            inputs.len()
        ));
    }
    let (global, overrides) = env_toolchains(file, &keys, held)?;
    if installs == 0 && global.is_empty() && held.is_none() {
        return Ok(());
    }
    if global != [pinned] {
        return Err(format!(
            "{file} installs Rust, so its `env:` sets RUSTUP_TOOLCHAIN once, to `{pinned}` as \
             rust-toolchain.toml pins: found {global:?}"
        ));
    }
    let mut oldest_inputs = 0;
    let mut nightly_inputs = 0;
    for input in inputs {
        if fuzzing.is_some() && input.job() == fuzzing && input.value == nightly {
            nightly_inputs += 1;
            continue;
        }
        let (want, what) = if held.is_some() && input.job() == held {
            oldest_inputs += 1;
            (
                oldest,
                "the oldest supported Rust (rust-version in Cargo.toml)",
            )
        } else {
            (pinned, "the pinned Rust (rust-toolchain.toml)")
        };
        if input.value != want {
            return Err(format!(
                "a `toolchain:` input in {file}, in the job `{}`, installs `{}` but {what} is \
                 `{want}`",
                input.job().unwrap_or("none"),
                input.value
            ));
        }
    }
    if let Some(job) = held {
        check_held_job(file, job, &keys, &overrides, oldest, oldest_inputs)?;
    }
    if let Some(job) = fuzzing {
        if nightly_inputs != 1 {
            return Err(format!(
                "{file} has a job `{job}` that installs the fuzzing nightly, `{nightly}` \
                 ({FUZZ_TOOLCHAIN}), in one install step of its own: found {nightly_inputs}"
            ));
        }
    }
    Ok(())
}

/// Whether `job`, the oldest-rust job of `file`, installs `oldest` in one
/// install step.
///
/// It must also set `RUSTUP_TOOLCHAIN` to it, alone, in its own `env:`.
fn check_held_job(
    file: &str,
    job: &str,
    keys: &[&Key],
    overrides: &[&str],
    oldest: &str,
    oldest_inputs: usize,
) -> Result<(), String> {
    if overrides != [oldest] || oldest_inputs != 1 {
        return Err(format!(
            "{file} has a job `{job}` that installs the oldest supported Rust, `{oldest}` \
             (rust-version in Cargo.toml), with one install step and RUSTUP_TOOLCHAIN set to \
             it in its own `env:`: found RUSTUP_TOOLCHAIN {overrides:?} and {oldest_inputs} \
             install steps"
        ));
    }
    let env: Vec<&str> = keys
        .iter()
        .filter(|key| key.under(&["jobs", job, "env"]))
        .map(|key| key.key.as_str())
        .collect();
    if env != ["RUSTUP_TOOLCHAIN"] {
        return Err(format!(
            "the `env:` of the job `{job}` in {file} holds RUSTUP_TOOLCHAIN alone: found {env:?}"
        ));
    }
    Ok(())
}
