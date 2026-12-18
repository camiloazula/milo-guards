//! The Redis commands a client is given.
//!
//! This finds what empties a database, and the Lua scripts it runs.

use super::SqlFindings;

/// Returns whether the Redis command `command` runs a script.
///
/// Its second word is the script, a digest of one, or the name of a function.
pub(crate) fn runs_script(command: &str) -> bool {
    matches!(
        command.to_ascii_lowercase().as_str(),
        "eval" | "evalsha" | "eval_ro" | "evalsha_ro" | "fcall" | "fcall_ro"
    )
}

/// Returns whether the Lua script `script` empties a database or deletes what it lists.
///
/// It does when it names `FLUSHALL` or `FLUSHDB`. It also does when it calls
/// `DEL` or `UNLINK` and also `KEYS` or `SCAN`. The commands are the strings
/// it calls. So `KEYS[1]`, the keys the script is given, is not a listing.
fn script_destroys(script: &str) -> bool {
    let lower = script.to_ascii_lowercase();
    if lower.contains("flushall") || lower.contains("flushdb") {
        return true;
    }
    let (mut deletes, mut lists) = (false, false);
    for text in lua_strings(&lower) {
        match text.trim() {
            "del" | "unlink" => deletes = true,
            "keys" | "scan" => lists = true,
            _ => {}
        }
    }
    deletes && lists
}

/// Returns the strings of a Lua script: `'…'`, `"…"` and `[[…]]`.
///
/// The long brackets may have any number of `=` between them.
fn lua_strings(script: &str) -> Vec<String> {
    let chars: Vec<char> = script.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        match c {
            '\'' | '"' => {
                let mut text = String::new();
                at += 1;
                while let Some(&next) = chars.get(at) {
                    at += 1;
                    match next {
                        '\\' => {
                            text.extend(chars.get(at));
                            at += 1;
                        }
                        next if next == c => break,
                        next => text.push(next),
                    }
                }
                found.push(text);
            }
            '[' => {
                let equals = chars
                    .get(at + 1..)
                    .map_or(0, |rest| rest.iter().take_while(|c| **c == '=').count());
                if chars.get(at + 1 + equals) == Some(&'[') {
                    let close: Vec<char> = std::iter::once(']')
                        .chain(std::iter::repeat_n('=', equals))
                        .chain(std::iter::once(']'))
                        .collect();
                    let body = chars.get(at + 2 + equals..).unwrap_or_default();
                    let end = body
                        .windows(close.len())
                        .position(|window| window == close.as_slice())
                        .unwrap_or(body.len());
                    found.push(body.get(..end).unwrap_or_default().iter().collect());
                    at += 2 + equals + end + close.len();
                } else {
                    at += 1;
                }
            }
            _ => at += 1,
        }
    }
    found
}

/// Returns what one Redis command, as its words, does:
///
/// - empties a database (`FLUSHALL`, `FLUSHDB`)
/// - deletes every function (`FUNCTION FLUSH`)
/// - stops the server without saving what it holds in memory (`SHUTDOWN
///   NOSAVE`)
///
/// A script (`EVAL`) that calls such a command does too.
pub(crate) fn redis(words: &[&str]) -> SqlFindings {
    let Some(command) = words.first() else {
        return SqlFindings::default();
    };
    let rest = || words.iter().skip(1);
    let destroys = match command.to_ascii_lowercase().as_str() {
        "flushall" | "flushdb" => true,
        "function" => words
            .get(1)
            .is_some_and(|word| word.eq_ignore_ascii_case("flush")),
        "shutdown" => rest().any(|word| word.eq_ignore_ascii_case("nosave")),
        _ if runs_script(command) => words.iter().any(|word| script_destroys(word)),
        _ => false,
    };
    SqlFindings {
        destroys,
        ..SqlFindings::default()
    }
}

/// Returns what the Redis commands in `text` do, one on each line.
pub(crate) fn redis_lines(text: &str, holes: bool) -> SqlFindings {
    let mut reading = SqlFindings::default();
    for row in text.lines() {
        let words = shell_words(row);
        if words
            .first()
            .is_some_and(|word| holes && (word.starts_with('$') || word.starts_with('`')))
        {
            return SqlFindings::UNREADABLE;
        }
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        // A dynamic script.
        if holes
            && words.first().is_some_and(|word| runs_script(word))
            && words
                .get(1)
                .is_some_and(|word| word.contains('$') || word.contains('`'))
        {
            return SqlFindings::UNREADABLE;
        }
        reading.merge(redis(&words));
    }
    reading
}

/// Returns a line cut into words the way redis-cli reads it.
///
/// Spaces separate words, and `'…'` and `"…"` hold spaces.
fn shell_words(row: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut open: Option<char> = None;
    let mut started = false;
    for c in row.chars() {
        match (open, c) {
            (Some(quote), c) if c == quote => open = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                open = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, c) => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}
