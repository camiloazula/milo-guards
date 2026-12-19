//! What a literal in the code stands for.
//!
//! These are environment names, modes, signals and the modules a load names.

use crate::arg::Arg;
use crate::source::shorten;
use crate::Act;

/// Variables that make a program load other code or run other than it says.
///
/// The code a program loads is not its own. They are listed by name.
pub(crate) const LOADING: [&str; 17] = [
    "PYTHONPATH",
    "NODE_OPTIONS",
    "NODE_PATH",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "BASH_ENV",
    "ENV",
    "PATH",
    "PYTHONSTARTUP",
    "SHELLOPTS",
    "PROMPT_COMMAND",
    "PS4",
    "IFS",
    "CDPATH",
    "HOME",
];

/// Whether the variable `name` is one a caller judges.
///
/// Such a variable is one of [`LOADING`], or one of a family that loads code
/// (`LD_*`, `DYLD_*`, `PYTHON*`, `NODE_*`, `BASH_FUNC_*`, `GIT_*`).
pub(crate) fn judged_variable(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    LOADING.contains(&name.as_str())
        || matches!(name.as_str(), "PERLLIB")
        || [
            "LD_",
            "DYLD_",
            "PYTHON",
            "NODE_",
            "BASH_FUNC_",
            "GIT_",
            "PERL5",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

/// Marks the programs `acts` start as given an environment.
///
/// It marks them when the code writes to its own environment anywhere.
///
/// Where the write is does not matter. A function may be called after the
/// write, and a loop's second pass follows the first.
pub(crate) fn mark_environment(acts: Vec<Act>) -> Vec<Act> {
    fn writes(act: &Act) -> bool {
        match act {
            Act::Environment => true,
            Act::In(_, acts) | Act::Started(acts) => acts.iter().any(writes),
            _ => false,
        }
    }
    fn mark(act: Act) -> Act {
        match act {
            Act::Program(_) | Act::Script(_) => Act::Started(vec![act]),
            Act::In(dir, acts) => Act::In(dir, acts.into_iter().map(mark).collect()),
            other => other,
        }
    }
    if acts.iter().any(writes) {
        acts.into_iter().map(mark).collect()
    } else {
        acts
    }
}

/// Joins `next` to `base` as `os.path.join` and `path.join` do.
///
/// An absolute `next` stands alone. A `~` is the home directory wherever it
/// comes in the code, as the shell reads it. Code in a double-quoted argument
/// had `$HOME` put in as `~`, so a literal tilde cannot be told from it.
pub(crate) fn join(base: &str, next: &str) -> String {
    if next.starts_with(['/', '~']) || base.is_empty() {
        next.to_string()
    } else if base.ends_with('/') {
        format!("{base}{next}")
    } else {
        format!("{base}/{next}")
    }
}

/// Returns the directory an environment variable names, where one is known.
///
/// The known ones are the home folder, the working folder, and the temporary
/// one.
pub(crate) fn environment(name: &str) -> Option<String> {
    match name {
        "HOME" | "USERPROFILE" => Some("~".to_string()),
        "PWD" => Some(".".to_string()),
        "TMPDIR" | "TEMP" | "TMP" => Some("/tmp".to_string()),
        _ => None,
    }
}

/// Returns an integer literal as the octal digits `chmod` takes: `0o755`,
/// `0755`, `493`, `0x1ED`.
pub(crate) fn mode(literal: &str) -> Option<String> {
    let text = literal.replace('_', "");
    let lower = text.to_ascii_lowercase();
    let number = if let Some(digits) = lower.strip_prefix("0o") {
        u32::from_str_radix(digits, 8)
    } else if let Some(digits) = lower.strip_prefix("0x") {
        u32::from_str_radix(digits, 16)
    } else if let Some(digits) = lower.strip_prefix("0b") {
        u32::from_str_radix(digits, 2)
    } else if lower.len() > 1 && lower.starts_with('0') {
        u32::from_str_radix(&lower[1..], 8)
    } else {
        lower.parse()
    };
    number.ok().map(|number| format!("{number:o}"))
}

/// Returns the process id a literal gives, as the decimal text `kill` takes.
///
/// The literal may be `9`, `-1`, `(-1)`, `0x1`, `- 1` or `1_0`. It is `None`
/// for a dynamic value, and for a float. It is `None` too for a number with a
/// leading zero, an octal in one language and no number in the other.
pub(crate) fn pid(literal: &str) -> Option<String> {
    let mut text: String = literal.chars().filter(|c| !c.is_whitespace()).collect();
    while text.len() > 1 && text.starts_with('(') && text.ends_with(')') {
        text = text[1..text.len() - 1].to_string();
    }
    let mut negative = false;
    while let Some(rest) = text.strip_prefix(['-', '+']) {
        negative ^= text.starts_with('-');
        text = rest.to_string();
    }
    let lower = text.replace('_', "").to_ascii_lowercase();
    let number = if let Some(digits) = lower.strip_prefix("0x") {
        i64::from_str_radix(digits, 16)
    } else if let Some(digits) = lower.strip_prefix("0o") {
        i64::from_str_radix(digits, 8)
    } else if let Some(digits) = lower.strip_prefix("0b") {
        i64::from_str_radix(digits, 2)
    } else if lower.len() > 1 && lower.starts_with('0')
        || !lower.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    } else {
        lower.parse()
    };
    let number = number.ok()?;
    Some(if negative { -number } else { number }.to_string())
}

/// Returns what `os.kill(PID, …)` and `process.kill(PID, …)` do: the `kill`
/// command with that process id.
///
/// A dynamic process id may be every process (`-1`) or the first (`1`). So it
/// comes back as code the reader does not follow.
pub(crate) fn kill(literal: &str) -> Act {
    match pid(literal) {
        Some(pid) => Act::Program(vec![
            Arg::Known("kill".to_string()),
            Arg::Known("--".to_string()),
            Arg::Known(pid),
        ]),
        None => Act::Unread(shorten(literal)),
    }
}

/// Whether the value of a quoted-style mode argument writes.
///
/// Examples are `open`'s `'w'` and `fs.openSync`'s flags. A `None` mode is the
/// default, which reads.
pub(crate) fn writes(mode: Option<&str>) -> bool {
    mode.is_some_and(|mode| mode.contains(['w', 'a', 'x', '+']))
}

/// Whether a module specifier is a `data:` URL, whose code runs where it is
/// written.
///
/// It is read as the URL parser reads it. Leading control characters and
/// spaces are dropped, and so is any tab or newline. The scheme has no case.
pub(crate) fn data_url(specifier: &str) -> bool {
    let cleaned: String = specifier
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .take(5)
        .collect();
    cleaned.eq_ignore_ascii_case("data:")
}

/// Where a module a specifier names is loaded from, if not the workspace's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Foreign {
    /// From the network (`https:`, `http:`) or a registry that downloads it
    /// (`jsr:`, `npm:`).
    Downloaded,
    /// From a file outside the workspace.
    ///
    /// Such a file has an absolute path, a `file:` URL, or a path that goes up
    /// from where the code runs (`../x.js`).
    Outside,
}

/// Returns where the module `specifier` is loaded from, if not the workspace's
/// own.
///
/// The workspace's own is a file of it (a relative `./x.js`) or a package it
/// installed (`fs`, `node:fs`, `lodash`). The specifier is read as the URL
/// parser reads it: leading control characters and spaces, and any tab or
/// newline, are dropped, and the scheme has no case.
pub(crate) fn foreign_module(specifier: &str) -> Option<Foreign> {
    let cleaned: String = specifier
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let lower = cleaned.to_ascii_lowercase();
    if ["http:", "https:", "jsr:", "npm:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return Some(Foreign::Downloaded);
    }
    let drive = {
        let mut chars = cleaned.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':')
    };
    (lower.starts_with("file:")
        || cleaned.starts_with(['/', '\\', '~'])
        || cleaned == ".."
        || cleaned.starts_with("../")
        || cleaned.starts_with("..\\")
        || drive)
        .then_some(Foreign::Outside)
}

/// Whether the module `specifier` is a `data:` URL.
///
/// The code in such a URL runs where it is written, so no one reads it
/// elsewhere. The specifier is read as the URL parser reads it: leading control
/// characters and spaces, and any tab or newline, are dropped, and the scheme
/// has no case.
#[must_use]
pub fn is_data_url(specifier: &str) -> bool {
    data_url(specifier)
}

/// Whether the module `specifier` is loaded from outside the workspace.
///
/// A module comes from outside when it comes from the network (`https:`,
/// `http:`), or from a registry that downloads it (`jsr:`, `npm:`). It also
/// does when it comes from a file that is not the workspace's own. Such a file
/// has an absolute path, one in the home folder, a `file:` URL, or one that
/// goes up from where the code runs. A relative `./x.js` and an installed
/// package (`fs`, `node:fs`, `lodash`) are not. The reader finds code that
/// loads one as an [`Act::Downloaded`] or an [`Act::Loads`]. This gives the
/// same answer for a specifier a caller meets outside the code, such as a
/// `--import` option.
#[must_use]
pub fn is_foreign_module(specifier: &str) -> bool {
    foreign_module(specifier).is_some()
}

/// Returns what loading the module `specifier` does when it is not the
/// workspace's own.
///
/// It is downloaded and run, or it is a file outside the workspace.
pub(crate) fn loads(specifier: &str, code: &str) -> Option<Act> {
    Some(match foreign_module(specifier)? {
        Foreign::Downloaded => Act::Downloaded(shorten(code)),
        Foreign::Outside => Act::Loads(shorten(code)),
    })
}
