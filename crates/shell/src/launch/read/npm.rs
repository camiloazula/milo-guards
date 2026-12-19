//! How npm and npx read the options in front of the program they run.
//!
//! A value option that is missed turns its value into the program. So the
//! tables below are npm's own. They hold every setting of npm's config
//! definitions (`@npmcli/config`, npm 11), with its shorthands, and the option
//! parsers' rules for them.
//!
//! `npm exec` reads its options with nopt. A setting that is not a boolean
//! takes the next word, unless that looks like an option. A boolean takes a
//! following `true` or `false`. An option that is not known takes nothing. Any
//! option may be spelt as an unambiguous start of its name (`--ed vim` is
//! `--editor vim`).
//!
//! `npx` first runs a pass of its own that only decides where to put a `--`. In
//! it, every option takes the next word, unless it is a switch or the word
//! looks like an option, whatever its name. Then `npx` hands `npm exec` the
//! words before the `--`, to read with nopt. So a word that pass took for a
//! value, but nopt did not, is the program (`npx --foo prog` runs `prog`).

use super::option_readers::{after_options_by, WrapperWord};
use crate::unit::Arg;
use std::collections::VecDeque;

/// The settings of npm's config that are not booleans: each takes a value.
pub(super) const NPM_VALUES: &[&str] = &[
    "_auth",
    "access",
    "allow-directory",
    "allow-file",
    "allow-git",
    "allow-remote",
    "allow-scripts",
    "also",
    "audit-level",
    "auth-type",
    "before",
    "ca",
    "cache",
    "cache-max",
    "cache-min",
    "cafile",
    "call",
    "cert",
    "cidr",
    "cpu",
    "depth",
    "diff",
    "diff-dst-prefix",
    "diff-src-prefix",
    "diff-unified",
    "editor",
    "expect-result-count",
    "expires",
    "fetch-retries",
    "fetch-retry-factor",
    "fetch-retry-maxtimeout",
    "fetch-retry-mintimeout",
    "fetch-timeout",
    "git",
    "globalconfig",
    "heading",
    "https-proxy",
    "include",
    "init-author-email",
    "init-author-name",
    "init-author-url",
    "init-license",
    "init-module",
    "init-type",
    "init-version",
    "init.author.email",
    "init.author.name",
    "init.author.url",
    "init.license",
    "init.module",
    "init.version",
    "install-strategy",
    "key",
    "libc",
    "local-address",
    "location",
    "lockfile-version",
    "loglevel",
    "logs-dir",
    "logs-max",
    "name",
    "maxsockets",
    "message",
    "min-release-age",
    "min-release-age-exclude",
    "node-gyp",
    "node-options",
    "noproxy",
    "omit",
    "only",
    "orgs",
    "os",
    "otp",
    "package",
    "pack-destination",
    "packages",
    "prefix",
    "preid",
    "provenance-file",
    "proxy",
    "registry",
    "replace-registry-host",
    "save-prefix",
    "sbom-format",
    "sbom-type",
    "scope",
    "scopes",
    "packages-and-scopes-permission",
    "orgs-permission",
    "password",
    "token-description",
    "script-shell",
    "searchexclude",
    "searchlimit",
    "searchopts",
    "searchstaleness",
    "shell",
    "tag",
    "tag-version-prefix",
    "umask",
    "user-agent",
    "userconfig",
    "viewer",
    "which",
    "workspace",
];

/// The settings of npm's config that are booleans.
///
/// `browser` and `color` also take a word (see [`takes_word`]).
const NPM_FLAGS: &[&str] = &[
    "all",
    "allow-same-version",
    "audit",
    "bin-links",
    "browser",
    "bypass-2fa",
    "color",
    "commit-hooks",
    "dangerously-allow-all-scripts",
    "description",
    "dev",
    "diff-ignore-all-space",
    "diff-name-only",
    "diff-no-prefix",
    "diff-text",
    "dry-run",
    "engine-strict",
    "expect-results",
    "force",
    "foreground-scripts",
    "format-package-lock",
    "fund",
    "git-tag-version",
    "global",
    "global-style",
    "if-present",
    "ignore-scripts",
    "include-staged",
    "include-workspace-root",
    "include-attestations",
    "init-private",
    "install-links",
    "json",
    "legacy-bundling",
    "legacy-peer-deps",
    "link",
    "long",
    "offline",
    "omit-lockfile-registry-resolved",
    "optional",
    "package-lock",
    "package-lock-only",
    "parseable",
    "allow-scripts-pending",
    "allow-scripts-pin",
    "prefer-dedupe",
    "prefer-offline",
    "prefer-online",
    "production",
    "progress",
    "provenance",
    "read-only",
    "rebuild-bundle",
    "save",
    "save-bundle",
    "save-dev",
    "save-exact",
    "save-optional",
    "save-peer",
    "save-prod",
    "packages-all",
    "shrinkwrap",
    "sign-git-commit",
    "sign-git-tag",
    "strict-peer-deps",
    "strict-allow-scripts",
    "strict-ssl",
    "timing",
    "unicode",
    "update-notifier",
    "usage",
    "version",
    "versions",
    "workspaces",
    "workspaces-update",
    "yes",
];

/// The shorthands of npm's config: the words each one stands for.
const NPM_SHORTHANDS: &[(&str, &[&str])] = &[
    ("enjoy-by", &["--before"]),
    ("d", &["--loglevel", "info"]),
    ("dd", &["--loglevel", "verbose"]),
    ("ddd", &["--loglevel", "silly"]),
    ("quiet", &["--loglevel", "warn"]),
    ("q", &["--loglevel", "warn"]),
    ("s", &["--loglevel", "silent"]),
    ("silent", &["--loglevel", "silent"]),
    ("verbose", &["--loglevel", "verbose"]),
    ("desc", &["--description"]),
    ("help", &["--usage"]),
    ("local", &["--no-global"]),
    ("n", &["--no-yes"]),
    ("no", &["--no-yes"]),
    ("porcelain", &["--parseable"]),
    ("readonly", &["--read-only"]),
    ("reg", &["--registry"]),
    ("iwr", &["--include-workspace-root"]),
    ("ws", &["--workspaces"]),
    ("a", &["--all"]),
    ("c", &["--call"]),
    ("f", &["--force"]),
    ("g", &["--global"]),
    ("L", &["--location"]),
    ("l", &["--long"]),
    ("m", &["--message"]),
    ("p", &["--parseable"]),
    ("C", &["--prefix"]),
    ("S", &["--save"]),
    ("B", &["--save-bundle"]),
    ("D", &["--save-dev"]),
    ("E", &["--save-exact"]),
    ("O", &["--save-optional"]),
    ("P", &["--save-prod"]),
    ("?", &["--usage"]),
    ("H", &["--usage"]),
    ("h", &["--usage"]),
    ("v", &["--version"]),
    ("w", &["--workspace"]),
    ("y", &["--yes"]),
];

/// The options `npx` takes the next word for, whatever it looks like.
const NPX_VALUES: [&str; 10] = [
    "package",
    "p",
    "cache",
    "userconfig",
    "call",
    "c",
    "shell",
    "npm",
    "node-arg",
    "n",
];

/// The options `npx` has taken out, with their value if they take one.
const NPX_REMOVED: [&str; 6] = [
    "always-spawn",
    "ignore-existing",
    "shell-auto-fallback",
    "npm",
    "node-arg",
    "n",
];

/// What `npx` reads as a switch besides npm's booleans.
const NPX_SWITCHES: [&str; 10] = [
    "always-spawn",
    "ignore-existing",
    "shell-auto-fallback",
    "no-install",
    "quiet",
    "q",
    "version",
    "v",
    "help",
    "h",
];

/// Returns the most steps one word is read for.
///
/// A shorthand stands for words that are not shorthands. So a word of `n`
/// letters (`-yyyy`) is read as at most two words per letter, one more for a
/// value after `=`, and one to start with. The bound grows with the word, so
/// no word npm can read runs out of steps.
fn max_steps(word: &str) -> usize {
    4 * word.len() + 8
}

/// Returns the setting of npm's config that `name` stands for.
///
/// A start of a name that no other name starts with stands for it.
fn setting(name: &str) -> Option<&'static str> {
    let all = || NPM_VALUES.iter().chain(NPM_FLAGS.iter());
    if let Some(key) = all().find(|key| **key == name) {
        return Some(key);
    }
    let mut starts = all().filter(|key| key.starts_with(name));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

fn shorthand(name: &str) -> Option<&'static [&'static str]> {
    NPM_SHORTHANDS
        .iter()
        .find(|(short, _)| *short == name)
        .map(|(_, words)| *words)
}

/// Returns the words a name stands for when it is not a setting itself.
///
/// This is how nopt resolves one. It may be a shorthand, single-letter
/// shorthands run together (`-yg`), or an unambiguous start of a shorthand's
/// name.
fn expand(name: &str) -> Option<Vec<&'static str>> {
    if NPM_VALUES
        .iter()
        .chain(NPM_FLAGS.iter())
        .any(|key| *key == name)
    {
        return None;
    }
    if let Some(words) = shorthand(name) {
        return Some(words.to_vec());
    }
    let letters: Option<Vec<&[&str]>> = name
        .chars()
        .map(|letter| {
            let mut buffer = [0; 4];
            let letter: &str = letter.encode_utf8(&mut buffer);
            shorthand(letter).filter(|_| letter.len() == 1)
        })
        .collect();
    if let Some(letters) = letters {
        return Some(letters.concat());
    }
    if setting(name).is_some() {
        return None;
    }
    let mut starts = NPM_SHORTHANDS
        .iter()
        .filter(|(short, _)| short.starts_with(name));
    let (_, words) = starts.next()?;
    starts.next().is_none().then(|| words.to_vec())
}

/// Whether nopt leaves `word` out of the value of an option before it.
///
/// It does when the word looks like another option (`-x`, `--x`) or ends the
/// options (`--`).
fn looks_like_option(word: &str) -> bool {
    let rest = word.trim_start_matches('-');
    let dashes = word.len() - rest.len();
    (dashes == 1 || dashes == 2) && !rest.is_empty() || dashes >= 2 && rest.is_empty()
}

/// Whether the boolean `key` also takes the word after it.
///
/// `browser` takes any word, and `color` only `always`.
fn takes_word(key: &str, word: &str) -> bool {
    match key {
        "browser" => !looks_like_option(word),
        "color" => word == "always",
        _ => false,
    }
}

/// Returns how `npm` (and `npm exec`) read one word that starts with a dash.
///
/// The word after it is given too.
pub(super) fn npm_word(text: &str, next: Option<&Arg>) -> WrapperWord {
    read_npm(text, next, NpmReader::Npm, "call").word
}

/// Returns how `npm exec` reads one word `npx` hands it.
///
/// It reads it the same, after `npx` has rewritten some words and taken out
/// others.
///
/// - Rewritten: `-p` is `--package`, `--shell` is `--script-shell`,
///   `--no-install` is `--yes=false`.
/// - Taken out: `--npm x`, `-n x`, `--node-arg x`, `--always-spawn`,
///   `--ignore-existing` and `--shell-auto-fallback`.
fn npx_lead_word(text: &str, next: Option<&Arg>) -> WrapperWord {
    read_npm(text, next, NpmReader::Npx, "call").word
}

/// Which program a word that starts with a dash is given to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NpmReader {
    /// Marks `npm` or `npm exec`, which reads it as written.
    Npm,
    /// Marks `npx`, which rewrites some words and takes out others first.
    Npx,
}

impl NpmReader {
    /// Returns the reader [`Self::Npx`] when `npx`, otherwise [`Self::Npm`].
    fn of(npx: bool) -> Self {
        if npx {
            Self::Npx
        } else {
            Self::Npm
        }
    }
}

/// What reading one word that starts with a dash came to.
struct DashWordRead {
    word: WrapperWord,
    /// The value of the setting asked for, when the word is or stands for it.
    ///
    /// Examples are `--call`, `-c`, `-yc`, `--c`, `--call=x` and `-c=x`.
    call: Option<Arg>,
}

/// Returns the script `npm exec` and `npx` run for `--call` (`-c`).
///
/// It is looked for among `words`, the options before the program, read as
/// [`read_npm`] reads each one. The option may be anywhere in them, also before
/// `exec` (`npm -c 'x' exec`). It may be at the end of a bundle (`-yc`), spelt
/// `--c`, or given its value after `=`.
pub(super) fn call_script(words: &[Arg], npx: bool) -> Option<Arg> {
    setting_values(words, NpmReader::of(npx), "call")
        .into_iter()
        .next()
}

/// Returns the folder `npm exec` and `npx` run the program in, given by `--prefix`.
///
/// `--prefix` (`-C`) is looked for among `words`, the options before the
/// program. It is read as [`call_script`] reads `--call`, and the last one
/// given counts.
pub(super) fn prefix_folder(words: &[Arg], npx: bool) -> Option<Arg> {
    setting_values(words, NpmReader::of(npx), "prefix").pop()
}

/// Returns the values the setting `wanted` is given among `words`, in order.
///
/// Each word is read as [`read_npm`] reads it.
fn setting_values(words: &[Arg], reader: NpmReader, wanted: &str) -> Vec<Arg> {
    let mut values = Vec::new();
    let mut at = 0;
    while let Some(arg) = words.get(at) {
        let text = arg.known().unwrap_or_default();
        if text == "--" {
            break;
        }
        if text.len() < 2 || !text.starts_with('-') {
            at += 1;
            continue;
        }
        let read = read_npm(text, words.get(at + 1), reader, wanted);
        values.extend(read.call);
        at += if matches!(read.word, WrapperWord::Value) {
            2
        } else {
            1
        };
    }
    values
}

/// Reads one word `text` that starts with a dash, as npm does.
///
/// The word `next` after it is given too. When `reader` says, it is read as
/// `npx` hands it. It keeps the value of the setting `wanted` when the word
/// gives it one.
fn read_npm(text: &str, next: Option<&Arg>, reader: NpmReader, wanted: &str) -> DashWordRead {
    let mut read = NpmRead {
        queue: VecDeque::from([text.to_string()]),
        used: false,
        call: None,
        next,
        wanted,
    };
    for _ in 0..max_steps(text) {
        let Some(word) = read.queue.pop_front() else {
            let word = if read.used {
                WrapperWord::Value
            } else {
                WrapperWord::Flag
            };
            return read.of(word);
        };
        let (option, attached) = match word.split_once('=') {
            Some((option, value)) => (option.to_string(), Some(value.to_string())),
            None => (word, None),
        };
        // A word that is no option: a value nothing took.
        if option.len() < 2 || !option.starts_with('-') {
            return read.of(WrapperWord::Operand);
        }
        let mut name = option.trim_start_matches('-');
        if reader == NpmReader::Npx {
            match npx_option(name) {
                NpxOption::Npm(npm_name) => name = npm_name,
                NpxOption::Own => continue,
                NpxOption::OwnWithWord => {
                    // The word after it is the queue's next word, or else
                    // the line's next word, which is then used. A value
                    // after `=` is the word itself.
                    if attached.is_none() && read.queue.pop_front().is_none() && next.is_some() {
                        read.used = true;
                    }
                    continue;
                }
            }
        }
        // A value written after `=` stands where the next word would.
        if let Some(value) = &attached {
            read.queue.push_front(value.clone());
        }
        if let Some(words) = expand(name) {
            for word in words.iter().rev() {
                read.queue.push_front((*word).to_string());
            }
            continue;
        }
        read.option(name, attached.is_some());
    }
    read.of(WrapperWord::Operand)
}

/// One word being read by [`read_npm`], with the words its options expand
/// to.
struct NpmRead<'n> {
    /// The words still to read, from the word and what it expands to.
    queue: VecDeque<String>,
    /// Whether the line's next word was taken as a value.
    used: bool,
    /// The value of the setting `wanted`, once given.
    call: Option<Arg>,
    /// The line's word after the one read.
    next: Option<&'n Arg>,
    /// The setting whose value is kept.
    wanted: &'n str,
}

impl NpmRead<'_> {
    /// Returns what was read, as the `word` it is.
    fn of(self, word: WrapperWord) -> DashWordRead {
        DashWordRead {
            word,
            call: self.call,
        }
    }

    /// Reads the option `name`, which may take the next word as its value.
    ///
    /// It takes it when it takes one. `attached` says that its value was
    /// written after `=`.
    fn option(&mut self, name: &str, attached: bool) {
        let (name, negated) = without_negations(name);
        let key = setting(name);
        let value_kind = key.is_some_and(|key| NPM_VALUES.contains(&key));
        let boolean = negated || (key.is_some() && !value_kind) || (key.is_none() && !attached);
        let after = match self.queue.front() {
            Some(front) => Some(front.clone()),
            None if self.used => None,
            None => self.next.map(|arg| arg.text().to_string()),
        };
        let Some(after) = after else { return };
        let calls = key == Some("call") && !boolean;
        let takes = if boolean {
            after == "true"
                || after == "false"
                || key.is_some_and(|key| !negated && takes_word(key, &after))
        } else {
            // A value written after `=` is the value, whatever it looks like.
            calls && attached || !looks_like_option(&after)
        };
        if takes {
            let value = self.queue.pop_front();
            if key == Some(self.wanted) && !boolean {
                self.call = Some(value.as_ref().map_or_else(
                    || self.next.cloned().unwrap_or(Arg::Known(String::new())),
                    |value| Arg::Known(value.clone()),
                ));
            }
            if value.is_none() {
                self.used = true;
            }
        }
    }
}

/// Who reads an option `npx` is given, for [`npx_option`].
enum NpxOption<'a> {
    /// Marks a word `npx` reads itself and takes out.
    Own,
    /// Marks a word `npx` reads itself and takes out with the word after it.
    OwnWithWord,
    /// npm reads it, by this name.
    Npm(&'a str),
}

/// Returns who reads the option `name` that `npx` is given.
///
/// `npm`, `node-arg` and `n` take the word after them.
fn npx_option(name: &str) -> NpxOption<'_> {
    match name {
        "always-spawn" | "ignore-existing" | "shell-auto-fallback" | "no-install" => NpxOption::Own,
        "npm" | "node-arg" | "n" => NpxOption::OwnWithWord,
        "p" => NpxOption::Npm("package"),
        "shell" => NpxOption::Npm("script-shell"),
        _ => NpxOption::Npm(name),
    }
}

/// Returns `name` without each `no-` it starts with, and whether they negate
/// it.
fn without_negations(mut name: &str) -> (&str, bool) {
    let mut negated = false;
    while name
        .get(..3)
        .is_some_and(|start| start.eq_ignore_ascii_case("no-"))
    {
        negated = !negated;
        name = &name[3..];
    }
    (name, negated)
}

/// Returns where the program of `npx` starts in `args`.
///
/// It is the first word `npm exec` leaves unread, when `npx` has put its `--`
/// before the word its own pass takes for the program.
pub(super) fn npx_start(args: &[Arg]) -> Option<usize> {
    let end = after_options_by(args, npx_word)?;
    Some(after_options_by(&args[..end], npx_lead_word).unwrap_or(end))
}

/// Returns how `npx`'s own pass reads one word that starts with a dash.
///
/// The word after it is given too.
fn npx_word(text: &str, next: Option<&Arg>) -> WrapperWord {
    let mut queue: VecDeque<String> = VecDeque::from([text.to_string()]);
    let mut used = false;
    for _ in 0..max_steps(text) {
        let Some(word) = queue.pop_front() else {
            return if used {
                WrapperWord::Value
            } else {
                WrapperWord::Flag
            };
        };
        if !word.starts_with('-') {
            return WrapperWord::Operand;
        }
        let body = word.trim_start_matches('-');
        let (key, value) = match body.split_once('=') {
            Some((key, value)) => (key, Some(value)),
            None => (body, None),
        };
        if !matches!(key, "p" | "shell" | "no-install") && !NPX_REMOVED.contains(&key) {
            if let Some(words) = shorthand(key) {
                if let Some(value) = value {
                    queue.push_front(value.to_string());
                }
                for word in words.iter().rev() {
                    queue.push_front((*word).to_string());
                }
                continue;
            }
        }
        let switch = NPM_FLAGS.contains(&key) || NPX_SWITCHES.contains(&key);
        if value.is_some() || switch {
            continue;
        }
        let after = match queue.front() {
            Some(front) => Some(front.clone()),
            None if used => None,
            None => next.map(|arg| arg.text().to_string()),
        };
        let Some(after) = after else { continue };
        if (NPX_VALUES.contains(&key) || !after.starts_with('-')) && queue.pop_front().is_none() {
            used = true;
        }
    }
    WrapperWord::Operand
}
