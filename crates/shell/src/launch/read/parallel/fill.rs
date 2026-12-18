//! The jobs of `parallel`, each a line run with its values.
//!
//! Each line is its command filled with the values the job is given.

use super::{shell_word, JobValue, MAX_JOBS, MAX_SOURCES, TOO_LONG, UNREAD};

/// A job: for each source, the values it is given.
///
/// Each source gives one value, or all of them for the job that stands for
/// every job at once.
pub(super) type ParallelJob<'a> = Vec<Vec<&'a JobValue>>;

/// Returns every job: one value from each source, each source in turn.
///
/// It is `None` past [`MAX_JOBS`] or [`MAX_SOURCES`].
pub(super) fn jobs(sources: &[Vec<JobValue>]) -> Option<Vec<ParallelJob<'_>>> {
    if sources.len() > MAX_SOURCES {
        return None;
    }
    let mut jobs: Vec<ParallelJob<'_>> = vec![Vec::new()];
    for source in sources {
        if jobs.len().checked_mul(source.len().max(1))? > MAX_JOBS {
            return None;
        }
        if source.len() <= 1 {
            for job in &mut jobs {
                job.push(source.iter().collect());
            }
            continue;
        }
        jobs = jobs
            .iter()
            .flat_map(|job| {
                source.iter().map(move |value| {
                    let mut next = job.clone();
                    next.push(vec![value]);
                    next
                })
            })
            .collect();
    }
    Some(jobs)
}

/// Returns the line one job runs.
///
/// It is the command's `words` with each replacement string replaced by its
/// values, quoted. When there is none, the values come after the words. Each
/// word from the one at `quote` on (every word with `-q`) is one word of the
/// line, its text quoted around the values. A word before it is text the shell
/// reads as it is. A dynamic value stands as `"$1"`, which the shell's grammar
/// reads as one.
///
/// Why not, in these cases:
///
/// - a `{= … =}` expression, which is Perl
/// - a numbered string when `grouping` pairs values the guard does not
/// - a line longer than `budget`
pub(super) fn fill(
    words: &[&str],
    quote: usize,
    job: &[Vec<&JobValue>],
    replace: &str,
    grouping: bool,
    budget: usize,
) -> Result<String, &'static str> {
    let mut filling = Filling {
        job,
        replace,
        grouping,
        budget,
        line: String::with_capacity(budget.min(words.iter().map(|word| word.len() + 1).sum())),
        replaced: false,
    };
    for (index, word) in words.iter().enumerate() {
        if index > 0 {
            filling.line.push(' ');
        }
        // The text of a word between its values is quoted when the word is.
        filling.word(word, index >= quote)?;
    }
    if !filling.replaced {
        let all = filling.all("");
        filling.line.push(' ');
        filling.line.push_str(&all);
    }
    if filling.line.len() > budget {
        return Err(TOO_LONG);
    }
    Ok(filling.line)
}

/// Returns the words of `values`, each through `transform`, as shell words.
///
/// A dynamic value is `"$1"`.
fn job_words(values: &[&JobValue], transform: &str) -> String {
    values
        .iter()
        .map(|value| match value {
            JobValue::Known(text) => shell_word(&transformed(text, transform)),
            JobValue::Later(_) | JobValue::Input => "\"$1\"".to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The line of one job as [`fill`] fills it in.
struct Filling<'j> {
    /// The values of each source, by number.
    job: &'j [Vec<&'j JobValue>],
    /// The string that stands for every value.
    replace: &'j str,
    /// Whether the values are paired in a way the guard does not read.
    grouping: bool,
    /// The longest the line may be.
    budget: usize,
    /// The line so far.
    line: String,
    /// Whether a replacement string was filled in.
    replaced: bool,
}

impl Filling<'_> {
    /// Returns every value of the job, each through `transform`.
    fn all(&self, transform: &str) -> String {
        let every: Vec<&JobValue> = self.job.iter().flatten().copied().collect();
        job_words(&every, transform)
    }

    /// Adds `text`, a word's text between its values, quoted when `quote`,
    /// and clears it.
    fn flush(&mut self, text: &mut String, quote: bool) {
        if quote && !text.is_empty() {
            self.line.push_str(&shell_word(text));
        } else {
            self.line.push_str(text);
        }
        text.clear();
    }

    /// Fills in `word`, its text quoted around its values when `quote`.
    fn word(&mut self, word: &str, quote: bool) -> Result<(), &'static str> {
        let mut text = String::new();
        let mut rest = word;
        if quote && rest.is_empty() {
            self.line.push_str("''");
        }
        while !rest.is_empty() {
            if self.line.len() + text.len() > self.budget {
                return Err(TOO_LONG);
            }
            if rest.starts_with("{=") {
                return Err(UNREAD);
            }
            if let Some(after) = rest.strip_prefix(self.replace) {
                self.flush(&mut text, quote);
                let all = self.all("");
                self.line.push_str(&all);
                self.replaced = true;
                rest = after;
                continue;
            }
            if let Some((number, transform, after)) = token(rest) {
                self.flush(&mut text, quote);
                self.replacement(number, transform)?;
                self.replaced = true;
                rest = after;
                continue;
            }
            let mut chars = rest.chars();
            text.extend(chars.next());
            rest = chars.as_str();
        }
        self.flush(&mut text, quote);
        Ok(())
    }

    /// Fills in the replacement string of source `number` (`None`: every
    /// source) and `transform`.
    fn replacement(&mut self, number: Option<usize>, transform: &str) -> Result<(), &'static str> {
        match number {
            Some(_) if self.grouping => return Err(UNREAD),
            Some(number) => match self.job.get(number - 1) {
                Some(given) if !given.is_empty() => {
                    let words = job_words(given, transform);
                    self.line.push_str(&words);
                }
                _ => self.line.push_str("''"),
            },
            None if matches!(transform, "#" | "%") => self.line.push('1'),
            None => {
                let all = self.all(transform);
                self.line.push_str(&all);
            }
        }
        Ok(())
    }
}

/// Returns a replacement string at the start of `text`, other than the whole value.
///
/// The strings are `{.}`, `{/}`, `{//}`, `{/.}`, `{#}` and `{%}`, each also
/// with a source's number in front (`{1}`, `{2.}`). It gives its number, its
/// transform and the text after it. Only the few bytes a transform takes are
/// looked at past the number. So a `{` that never closes costs no more than
/// itself.
fn token(text: &str) -> Option<(Option<usize>, &str, &str)> {
    let inner = text.strip_prefix('{')?;
    let digits = inner.len() - inner.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (number, rest) = inner.split_at(digits);
    let close = rest.bytes().take(3).position(|byte| byte == b'}')?;
    let (transform, after) = (&rest[..close], &rest[close + 1..]);
    let number = if number.is_empty() {
        None
    } else {
        Some(number.parse().ok().filter(|number| *number > 0)?)
    };
    match transform {
        "" if number.is_some() => Some((number, transform, after)),
        "." | "/" | "//" | "/." => Some((number, transform, after)),
        "#" | "%" if number.is_none() => Some((None, transform, after)),
        _ => None,
    }
}

/// Returns a value with the spaces on the sides `--trim` names taken off.
pub(super) fn trimmed<'a>(value: &'a str, sides: &str) -> &'a str {
    let value = if sides.contains('l') {
        value.trim_start_matches([' ', '\t'])
    } else {
        value
    };
    if sides.contains('r') {
        value.trim_end_matches([' ', '\t'])
    } else {
        value
    }
}

/// Returns a value as a replacement string gives it.
///
/// `{.}` gives it without its extension, `{/}` its last part, `{//}` its
/// folder, and `{/.}` its last part without the extension.
fn transformed(value: &str, transform: &str) -> String {
    match transform {
        "." => without_extension(value).to_string(),
        "/" => basename(value).to_string(),
        "//" => dirname(value),
        "/." => without_extension(basename(value)).to_string(),
        _ => value.to_string(),
    }
}

/// Returns `value` without the last `.` and what follows it in its last part.
fn without_extension(value: &str) -> &str {
    match value.rfind('.') {
        Some(dot) if !value[dot..].contains('/') => &value[..dot],
        _ => value,
    }
}

/// Returns what follows the last `/` of `value`.
fn basename(value: &str) -> &str {
    value.rsplit('/').next().unwrap_or(value)
}

/// Returns the folder `value` is in, as Perl's `dirname` gives it.
fn dirname(value: &str) -> String {
    let trimmed = value.trim_end_matches('/');
    if trimmed.is_empty() {
        return if value.is_empty() { "." } else { "/" }.to_string();
    }
    match trimmed.rfind('/') {
        None => ".".to_string(),
        Some(at) => {
            let folder = trimmed[..at].trim_end_matches('/');
            if folder.is_empty() { "/" } else { folder }.to_string()
        }
    }
}
