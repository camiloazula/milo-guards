//! Reads the case files: plain text, one case to a line.
//!
//! A guard's tests read them instead of tables in Rust.
//!
//! This module reads the format every guard shares. Each guard's `tests/common`
//! says what the words of a case mean for it, and checks the cases.
//! CONTRIBUTING.md describes the format.
//!
//! A line of a case file is one of:
//!
//! - blank, or a comment (its first character is `#`): skipped;
//! - words, then ` | ` and the text the case is about (a command line, a path):
//!   a case;
//! - words alone: a declaration, such as a named set of paths.
//!
//! Words are separated by spaces. A word is bare (`posix`, `safe`) or a field
//! (`finds=delete`, `reason="deletes your home directory"`). A field's value is
//! quoted when it holds a space. A text runs from one space after the `|` to
//! the end of the line.
//!
//! A text and a value hold any character. A backslash starts one of these
//! escapes: `\\`, `\n`, `\t`, `\r`, `\s` (a space), `\u{HEX}`, and in a quoted
//! value `\"`. These are refused, so what a case holds is what its line shows:
//! - a raw control character, a raw tab, or a carriage return;
//! - a space at the start or the end of a text;
//! - a space at the end of a line.
//!
//! Every guard's tests use this module as `milo_guards_testkit::cases`. It uses
//! only `std`.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::disallowed_types,
    reason = "a test reads its case files from the crate's `tests/cases`"
)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::Hash;
use std::path::{Path, PathBuf};

/// One line of a case file that is not blank or a comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Where it is: `tests/cases/NAME.cases:LINE`.
    pub origin: String,
    /// The words before the `|`, in order.
    pub words: Vec<Word>,
    /// The text after the `|`, decoded; `None` for a declaration.
    pub text: Option<String>,
}

/// A word of a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Word {
    /// A word with no `=`: `posix`, `safe`.
    Bare(String),
    /// `name=value`, the value decoded.
    Field(String, String),
}

/// Returns where the crate that runs the test keeps its case files.
pub fn folder() -> PathBuf {
    // Read when the test runs: cargo sets it to the crate under test, while
    // `env!` would name this package.
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| ".".into());
    Path::new(&manifest).join("tests/cases")
}

/// Returns the file of the cases named `name`: `tests/cases/NAME.cases`.
pub fn file(name: &str) -> PathBuf {
    folder().join(format!("{name}.cases"))
}

/// Returns the names of every case file in [`folder`], sorted.
pub fn names() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder()) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "cases"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
        .collect();
    names.sort();
    names
}

/// Returns the records of the case file named `name`, or every reason it is
/// refused.
///
/// A file that is not there is refused too.
pub fn read(name: &str) -> Result<Vec<Record>, Vec<String>> {
    let shown = format!("tests/cases/{name}.cases");
    match std::fs::read_to_string(file(name)) {
        Ok(source) => parse(&shown, &source),
        Err(error) => Err(vec![format!("{shown}: no case file ({error})")]),
    }
}

/// Returns the records of `source`, the text of the file `file`.
///
/// It returns every line that is refused instead, each named by its file and
/// line.
pub fn parse(file: &str, source: &str) -> Result<Vec<Record>, Vec<String>> {
    let mut records = Vec::new();
    let mut refused = Vec::new();
    for (index, line) in source.split('\n').enumerate() {
        let origin = format!("{file}:{}", index + 1);
        match record(line) {
            Ok(Some((words, text))) => records.push(Record {
                origin,
                words,
                text,
            }),
            Ok(None) => {}
            Err(why) => refused.push(format!("{origin}: {why}")),
        }
    }
    if refused.is_empty() {
        Ok(records)
    } else {
        Err(refused)
    }
}

type Parsed = (Vec<Word>, Option<String>);

/// Returns the words and text of one line.
///
/// It is `None` when the line is blank or a comment.
fn record(line: &str) -> Result<Option<Parsed>, String> {
    if let Some(c) = line.chars().find(|c| c.is_control()) {
        return Err(format!(
            "a raw {} (write it as an escape)",
            c.escape_debug()
        ));
    }
    if line.ends_with(' ') {
        return Err("a space at the end of the line (write `\\s` in a text)".to_string());
    }
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    if line.starts_with(' ') {
        return Err("a space at the start of the line".to_string());
    }
    let mut words = Vec::new();
    let mut rest = line;
    loop {
        rest = rest.trim_start_matches(' ');
        if rest.is_empty() {
            return Ok(Some((words, None)));
        }
        if rest == "|" {
            return Ok(Some((words, Some(String::new()))));
        }
        if let Some(text) = rest.strip_prefix("| ") {
            if text.starts_with(' ') {
                return Err("a space at the start of the text (write it as `\\s`)".to_string());
            }
            return Ok(Some((words, Some(decode(text, Quoting::Unquoted)?))));
        }
        let (word, after) = take_word(rest)?;
        words.push(word);
        rest = after;
    }
}

/// Returns the first word of `text`, and what follows it.
fn take_word(text: &str) -> Result<(Word, &str), String> {
    let end = text.find(' ').unwrap_or(text.len());
    let Some((name, value)) = text.split_once('=').filter(|(name, _)| name.len() < end) else {
        let word = &text[..end];
        if word.contains(['"', '\\', '|']) {
            return Err(format!("a malformed word `{word}`"));
        }
        return Ok((Word::Bare(word.to_string()), &text[end..]));
    };
    if name.is_empty() || name.contains(['"', '\\', '|']) {
        return Err(format!("a malformed field name `{name}`"));
    }
    if let Some(quoted) = value.strip_prefix('"') {
        let close = closing_quote(quoted)
            .ok_or_else(|| format!("the value of `{name}` has no closing quote"))?;
        let after = &quoted[close + 1..];
        if !(after.is_empty() || after.starts_with(' ')) {
            return Err(format!("a space must follow the quoted value of `{name}`"));
        }
        let value = decode(&quoted[..close], Quoting::Quoted)?;
        return Ok((Word::Field(name.to_string(), value), after));
    }
    let end = value.find(' ').unwrap_or(value.len());
    let raw = &value[..end];
    if raw.contains(['"', '|']) {
        return Err(format!("the value of `{name}` must be quoted: `{raw}`"));
    }
    let value_text = decode(raw, Quoting::Unquoted)?;
    Ok((Word::Field(name.to_string(), value_text), &value[end..]))
}

/// Returns the byte index of the quote that closes a quoted value, past
/// escapes.
fn closing_quote(text: &str) -> Option<usize> {
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        match (escaped, c) {
            (true, _) => escaped = false,
            (false, '\\') => escaped = true,
            (false, '"') => return Some(at),
            _ => {}
        }
    }
    None
}

/// Where a text that [`decode`] reads stands: inside a quoted value or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quoting {
    /// A bare word, a bare field value or the line's text: `\"` is refused.
    Unquoted,
    /// The text between a field value's quotes: `\"` is a quote.
    Quoted,
}

/// Returns `text` with its escapes read.
///
/// The escapes are `\\`, `\n`, `\t`, `\r`, `\s`, `\u{HEX}`, and `\"` when `quoting`
/// is [`Quoting::Quoted`]. Any other backslash is refused.
pub fn decode(text: &str, quoting: Quoting) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('s') => out.push(' '),
            Some('"') if quoting == Quoting::Quoted => out.push('"'),
            Some('u') => {
                let rest = chars.as_str();
                let hex = rest
                    .strip_prefix('{')
                    .and_then(|rest| rest.split_once('}'))
                    .map(|(hex, _)| hex)
                    .filter(|hex| (1..=6).contains(&hex.len()))
                    .ok_or("`\\u` must be `\\u{HEX}`, one to six digits")?;
                let c = u32::from_str_radix(hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| format!("`\\u{{{hex}}}` is not a character"))?;
                out.push(c);
                chars = rest[hex.len() + 2..].chars();
            }
            Some(other) => {
                return Err(format!(
                    "an unknown escape `\\{other}` (a backslash is `\\\\`)"
                ))
            }
            None => return Err("a backslash at the end (a backslash is `\\\\`)".to_string()),
        }
    }
    Ok(out)
}

/// Returns the text `text` as a case file writes it after the `|`.
///
/// The function [`decode`] gives `text` back.
///
/// A backslash is doubled. A line break, tab or carriage return is written as
/// its escape. A space at either end is `\s`. Any other control or invisible
/// character is `\u{HEX}`.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let last = text.chars().count().saturating_sub(1);
    for (at, c) in text.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ' ' if at == 0 || at == last => out.push_str("\\s"),
            ' ' => out.push(' '),
            c if c.is_control() || c.is_whitespace() || invisible(c) => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out
}

/// Whether `c` shows as nothing, or as a space that is not one.
fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{feff}'
    )
}

/// Returns the first word of a case, `KIND[@PATHS]`, as its two parts.
///
/// The parts are what the case is (a shell, an access, a language), and the
/// name of the paths it is judged on. That name is `None` when it names none.
/// The whole is `None` for a case whose first word is a field, or whose `@` has
/// nothing on one side.
pub fn head(words: &[Word]) -> Option<(&str, Option<&str>)> {
    let Some(Word::Bare(first)) = words.first() else {
        return None;
    };
    match first.split_once('@') {
        Some((kind, machine)) if kind.is_empty() || machine.is_empty() => None,
        Some((kind, machine)) => Some((kind, Some(machine))),
        None => Some((first.as_str(), None)),
    }
}

/// What a `paths` line declares, as its words say it.
///
/// Each guard's runner makes its `Paths` of it, from `base` or from `cwd` and
/// `home`. `base` is looked up among the paths the runner knows. The workspaces
/// are added, then each named path in order, the drive mounts, the Windows home
/// and the links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    /// The name a case gives after an `@`.
    pub name: String,
    /// The paths it starts from, given as `base=`.
    ///
    /// It is set exactly when `cwd` and `home` are not.
    pub base: Option<String>,
    /// `cwd=`, set with `home`.
    pub cwd: Option<PathBuf>,
    /// `home=`, set with `cwd`.
    pub home: Option<PathBuf>,
    /// Each `workspace=`, added to the base's.
    pub workspaces: Vec<PathBuf>,
    /// Each `folder=`, `file=`, `secret_folder=` and `secret_file=`, with
    /// its `words=`, in order.
    pub named: Vec<Named>,
    /// Each `drive_mount=` (`Paths::drive_mounts`).
    pub drive_mounts: Vec<PathBuf>,
    /// `windows_home=` (`Paths::windows_home`).
    pub windows_home: Option<PathBuf>,
    /// Each `link=` and the `to=` that follows it (`Paths::links`).
    ///
    /// Each is the link and its target, in order.
    pub links: Vec<(PathBuf, PathBuf)>,
}

/// A path a `paths` line names, and the `words=` that follow it.
///
/// It is protected (`folder=`, `file=`) or secret (`secret_folder=`,
/// `secret_file=`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// Whether it is a protected or a secret path, and a folder or a file.
    pub kind: NamedKind,
    /// The path.
    pub path: PathBuf,
    /// What a reason calls it.
    pub words: String,
}

/// What a path a `paths` line names is, by the field that names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedKind {
    /// A protected folder, `folder=`.
    ProtectedFolder,
    /// A protected file, `file=`.
    ProtectedFile,
    /// A secret folder, `secret_folder=`.
    SecretFolder,
    /// A secret file, `secret_file=`.
    SecretFile,
}

/// The fields of a `paths` line that name a path.
pub const PATH_FIELDS: [&str; 11] = [
    "cwd",
    "home",
    "workspace",
    "folder",
    "file",
    "secret_folder",
    "secret_file",
    "drive_mount",
    "windows_home",
    "link",
    "to",
];

/// Returns the declaration a `paths` line's words make, or why they are
/// refused.
///
/// The words are those after `paths`.
pub fn declaration(words: &[Word]) -> Result<Declaration, String> {
    let Some(Word::Bare(name)) = words.first() else {
        return Err("`paths` takes a name first".to_string());
    };
    let mut declared = Declaration {
        name: name.clone(),
        base: None,
        cwd: None,
        home: None,
        workspaces: Vec::new(),
        named: Vec::new(),
        drive_mounts: Vec::new(),
        windows_home: None,
        links: Vec::new(),
    };
    let mut pending: Vec<PendingNamed> = Vec::new();
    let mut links: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for word in &words[1..] {
        let (field, value) = match word {
            Word::Field(field, value) => (field, value),
            Word::Bare(bare) => {
                return Err(format!("an unknown word `{bare}` in a `paths` declaration"))
            }
        };
        read_field(&mut declared, &mut pending, &mut links, field, value)?;
    }
    let whole = matches!(
        (&declared.base, &declared.cwd, &declared.home),
        (Some(_), None, None) | (None, Some(_), Some(_))
    );
    if !whole {
        return Err("a `paths` declaration takes `base`, or `cwd` and `home`".to_string());
    }
    for (kind, path, words) in pending {
        let words = words.ok_or(
            "each `folder` and `file` takes its `words`, \
             as each `secret_folder` and `secret_file` does",
        )?;
        declared.named.push(Named { kind, path, words });
    }
    for (link, target) in links {
        let target = target.ok_or("each `link` takes its `to`")?;
        declared.links.push((link, target));
    }
    Ok(declared)
}

/// A protected path a declaration names, before its `words`.
///
/// It holds its kind, the path and the words.
type PendingNamed = (NamedKind, PathBuf, Option<String>);

/// Reads one `field=value` of a `paths` declaration into `declared`.
///
/// It reads into `pending` and `links` instead when it waits for the field
/// after it.
fn read_field(
    declared: &mut Declaration,
    pending: &mut Vec<PendingNamed>,
    links: &mut Vec<(PathBuf, Option<PathBuf>)>,
    field: &str,
    value: &str,
) -> Result<(), String> {
    match field {
        "base" => declared.base = Some(value.to_string()),
        "cwd" => declared.cwd = Some(PathBuf::from(value)),
        "home" => declared.home = Some(PathBuf::from(value)),
        "workspace" => declared.workspaces.push(PathBuf::from(value)),
        "folder" => pending.push((NamedKind::ProtectedFolder, PathBuf::from(value), None)),
        "file" => pending.push((NamedKind::ProtectedFile, PathBuf::from(value), None)),
        "secret_folder" => pending.push((NamedKind::SecretFolder, PathBuf::from(value), None)),
        "secret_file" => pending.push((NamedKind::SecretFile, PathBuf::from(value), None)),
        "words" => match pending.last_mut() {
            Some((.., words @ None)) => *words = Some(value.to_string()),
            _ => {
                return Err("`words` must follow its `folder` or `file` \
                     (or `secret_folder` or `secret_file`)"
                    .to_string())
            }
        },
        "drive_mount" => declared.drive_mounts.push(PathBuf::from(value)),
        "windows_home" if declared.windows_home.is_some() => {
            return Err("`windows_home` twice in a `paths` declaration".to_string())
        }
        "windows_home" => declared.windows_home = Some(PathBuf::from(value)),
        "link" => links.push((PathBuf::from(value), None)),
        "to" => match links.last_mut() {
            Some((_, target @ None)) => *target = Some(PathBuf::from(value)),
            _ => return Err("`to` must follow its `link`".to_string()),
        },
        other => {
            return Err(format!(
                "an unknown field `{other}` in a `paths` declaration"
            ))
        }
    }
    Ok(())
}

/// Returns the cases that repeat an earlier one, each with where the first one is.
///
/// Each item is `(origin, key)`. A case repeats an earlier one when an
/// earlier item has its key.
pub fn repeated<K: Eq + Hash>(items: impl IntoIterator<Item = (String, K)>) -> Vec<String> {
    let mut seen: HashMap<K, String> = HashMap::new();
    let mut repeats = Vec::new();
    for (origin, key) in items {
        match seen.get(&key) {
            Some(first) => repeats.push(format!("{origin}: repeats the case at {first}")),
            None => {
                seen.insert(key, origin);
            }
        }
    }
    repeats
}
