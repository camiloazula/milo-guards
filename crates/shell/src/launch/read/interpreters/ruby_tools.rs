//! The Ruby tools that load files of their own: `rspec` and `rubocop`.
//!
//! This file also reads the brace patterns of the paths they are given.

use super::{is_ruby, options, own_args};
use crate::unit::Arg;

/// What the test and lint tools of Ruby load, from their options.
#[derive(Default)]
pub(crate) struct ToolLoads {
    /// The libraries `-r` (`--require`) names, a library by name or a path.
    pub(crate) libraries: Vec<Arg>,
    /// The paths of the folders and files the options name.
    ///
    /// They are the folders `-I` adds to the load path, and the file of options
    /// `-O` (`--options`) reads, each a list of paths.
    pub(crate) paths: Vec<Arg>,
    /// The spec files and folders rspec is told to run.
    pub(crate) files: Vec<Arg>,
    /// What each tool reads, judged by where it is, a temporary folder too.
    ///
    /// These are rspec's default path and its patterns, and rubocop's
    /// configuration file and the files and folders it inspects. The rubocop
    /// tool reads their own configuration, which may load code, from the folder
    /// each is in and those above it.
    pub(crate) places: Vec<Arg>,
}

/// The options of rspec that take the next word as their value.
///
/// They come from its option parser (`rspec-core`'s `option_parser.rb`).
/// `-I`, `-r`, `-O`, the patterns and the default path are read apart. These
/// take none:
/// - `-w` and `--warnings`;
/// - `-p` and `--profile`, which take a count only when the next word does
///   not start with a dash, so the word may be a spec file;
/// - `--bisect` and `--fail-fast`, which take a value only after `=`.
pub(super) const RSPEC_VALUES: [&str; 16] = [
    "-e",
    "--example",
    "-E",
    "--example-matches",
    "-f",
    "--format",
    "-o",
    "--out",
    "-t",
    "--tag",
    "--seed",
    "--order",
    "--failure-exit-code",
    "--error-exit-code",
    "--deprecation-out",
    "--drb-port",
];

/// The options of rspec that name where it looks for its examples.
///
/// They are the default path and the patterns of the files it loads. A pattern
/// is a list at its commas. Each part is joined to the default path unless it
/// is absolute.
pub(super) const RSPEC_PLACES: [&str; 3] = ["default-path", "pattern", "exclude-pattern"];

/// The most paths a value of rspec's patterns is expanded to.
///
/// A value with more is read as a dynamic one.
pub(super) const MOST_PLACES: usize = 64;

/// The most steps the expansion of one value takes.
///
/// A step is a path whose first group is expanded, or a path that has none. The
/// limit is a multiple of [`MOST_PLACES`] that holds every pattern of a few
/// groups of a few alternatives, with room to spare. Past it, the value is
/// dynamic. Each step scans a path no longer than the value. So the work a
/// value costs is bounded by this and by the value's length, however its groups
/// nest or how many alternatives are empty.
pub(super) const MOST_STEPS: usize = 8 * MOST_PLACES;

/// The most bytes a value of rspec's patterns has to be expanded.
///
/// [`MOST_GROUPS`] and [`MOST_NESTED`] below bound its brace groups and the
/// levels of braces inside one another. A longer value, or one with more, is
/// dynamic. So what a line makes the guard copy and rescan is bounded by these,
/// not by the length of the line.
pub(super) const MOST_PATTERN: usize = 4096;

pub(super) const MOST_GROUPS: usize = 64;

pub(super) const MOST_NESTED: usize = 8;

/// Returns the places a value of rspec's path or pattern options names.
///
/// The options are `--default-path`, `--pattern` and `--exclude-pattern`.
/// rspec hands the patterns to `Dir.glob` as one group of alternatives
/// (`{a,b}`), a comma and the spaces around it being the separator. So the
/// value is expanded the way a glob expands it: each brace group into its
/// alternatives, nested ones too. Each path it makes is a place
/// (`spec/{..,y}/../x/*.rb` names `spec/../../x/*.rb`).
///
/// A value is dynamic if it:
/// - has an escape, since a glob drops a backslash (`spec/.\./x` is
///   `spec/../x`);
/// - has braces that do not pair;
/// - is longer than [`MOST_PATTERN`];
/// - has more than [`MOST_GROUPS`] groups or [`MOST_NESTED`] levels of them;
/// - expands to more than [`MOST_PLACES`].
pub(super) fn place_parts(value: Arg) -> Vec<Arg> {
    let Some(text) = value.known() else {
        return vec![value];
    };
    match expand_braces(text) {
        Some(paths) => paths.into_iter().map(Arg::Known).collect(),
        None => vec![Arg::Unknown(
            "a pattern of files whose braces are not read".to_string(),
        )],
    }
}

/// Returns the paths a glob makes of the patterns `text`.
///
/// `text` is a list at its commas, as rspec reads it. The result is each of
/// the paths its braces expand to, or `None` when they cannot be read (see
/// [`place_parts`]). The work is bounded in three ways:
/// - the text is bounded before any of it is copied;
/// - the paths are counted before each group's alternatives are made, the
///   empty ones too, which are dropped but still a leaf of the expansion;
/// - the steps are counted as they are taken.
///
/// So at most [`MOST_STEPS`] paths are scanned, none longer than the text,
/// whatever the groups hold.
pub(super) fn expand_braces(text: &str) -> Option<Vec<String>> {
    if text.len() > MOST_PATTERN || text.contains('\\') {
        return None;
    }
    if !groups_fit(text) {
        return None;
    }
    // rspec strips the spaces around each comma and wraps the list in braces.
    let list = text.split(',').map(str::trim).collect::<Vec<_>>().join(",");
    let mut pending = vec![format!("{{{list}}}")];
    let mut found = Vec::new();
    let mut empty = 0usize;
    let mut steps = 0usize;
    while let Some(path) = pending.pop() {
        steps += 1;
        if steps > MOST_STEPS {
            return None;
        }
        let Some(open) = path.find('{') else {
            if path.contains('}') {
                return None;
            }
            if path.is_empty() {
                empty += 1;
            } else {
                found.push(path);
            }
            continue;
        };
        let cuts = group_cuts(&path, open)?;
        let close = *cuts.last()?;
        // The alternatives are counted before any is made, the empty paths
        // dropped from the result among them.
        if pending.len() + found.len() + empty + cuts.len() > MOST_PLACES {
            return None;
        }
        let (before, after) = (&path[..open], &path[close + 1..]);
        let mut start = open + 1;
        for cut in cuts {
            pending.push(format!("{before}{}{after}", &path[start..cut]));
            start = cut + 1;
        }
    }
    Some(found)
}

/// Whether the braces of `text` pair up, within the limits.
///
/// The limits are [`MOST_GROUPS`] groups and [`MOST_NESTED`] levels of them.
fn groups_fit(text: &str) -> bool {
    let mut depth = 0usize;
    let mut groups = 0usize;
    for c in text.chars() {
        match c {
            '{' => {
                depth += 1;
                groups += 1;
                if depth > MOST_NESTED || groups > MOST_GROUPS {
                    return false;
                }
            }
            '}' => match depth.checked_sub(1) {
                Some(less) => depth = less,
                None => return false,
            },
            _ => {}
        }
    }
    depth == 0
}

/// Returns where the group that opens at `open` in `path` is cut into its alternatives.
///
/// It is cut at each of its own commas, and last where it closes.
///
/// The answer is `None` when it does not close.
fn group_cuts(path: &str, open: usize) -> Option<Vec<usize>> {
    let mut depth = 0usize;
    let mut close = None;
    let mut cuts = Vec::new();
    for (at, c) in path.char_indices().skip_while(|(at, _)| *at < open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(at);
                    break;
                }
            }
            ',' if depth == 1 => cuts.push(at),
            _ => {}
        }
    }
    cuts.push(close?);
    Some(cuts)
}

/// Returns how many paths the patterns in the options `text` of rspec may expand to.
///
/// The same holds for the options of rubocop, or of rake's test task. The
/// count is an upper bound, and none for a word with no group and no comma.
/// Each word of the options is read as [`expand_braces`] reads a value, as
/// one group of alternatives (`{word}`). The counts combine like this:
/// - the groups of an alternative multiply;
/// - the alternatives of a group add, and a comma outside the groups of a
///   word separates patterns, as one inside a group separates alternatives;
/// - the words add too.
///
/// A space is no separator inside a group. But the options are split into
/// words before a value is read, so no word holds one. An empty alternative
/// is counted, as [`expand_braces`] counts it.
///
/// It is worked out in one scan of the text, without expanding anything. So
/// what a line holds can be counted against what is judged for every
/// command. The count saturates. It is never less than the paths
/// [`expand_braces`] makes of a word.
pub(crate) fn pattern_places(text: &str) -> usize {
    // Each open group, the text itself first.
    let mut frames = vec![PatternGroup::new()];
    // The group that closes is one more factor of the alternative it is in.
    let fold = |frames: &mut Vec<PatternGroup>| {
        let PatternGroup { sum, product, .. } = frames.pop().unwrap_or_default();
        if let Some(outer) = frames.last_mut() {
            outer.product = outer.product.saturating_mul(sum.saturating_add(product));
            outer.grouped = true;
        }
    };
    for c in text.chars() {
        match c {
            '{' => frames.push(PatternGroup::new()),
            '}' if frames.len() > 1 => fold(&mut frames),
            ',' | ' ' | '\t' | '\n' | '\r' => {
                let inside = frames.len() > 1;
                if let Some(PatternGroup {
                    sum,
                    product,
                    grouped,
                }) = frames.last_mut()
                {
                    if c == ',' {
                        // An alternative ends, of a group or of the word, and
                        // a word with a comma is a list however it ends.
                        *sum = sum.saturating_add(*product);
                        (*product, *grouped) = (1, !inside);
                    } else if !inside {
                        // A word ends; a space inside a group is no separator.
                        if *grouped {
                            *sum = sum.saturating_add(*product);
                        }
                        (*product, *grouped) = (1, false);
                    }
                }
            }
            _ => {}
        }
    }
    // Groups left open are counted as they stand.
    while frames.len() > 1 {
        fold(&mut frames);
    }
    frames.first().map_or(0, |group| {
        group
            .sum
            .saturating_add(if group.grouped { group.product } else { 0 })
    })
}

/// One open group of a pattern that [`pattern_places`] counts the places of.
#[derive(Default)]
struct PatternGroup {
    /// The places of its alternatives before the one it is in.
    sum: usize,
    /// The places of the alternative it is in, so far.
    product: usize,
    /// Whether that alternative has a group (for the text, a group or a comma).
    grouped: bool,
}

impl PatternGroup {
    /// Returns a group with no alternative read yet.
    const fn new() -> Self {
        Self {
            sum: 0,
            product: 1,
            grouped: false,
        }
    }
}

/// The options of rubocop that take the next word as their value.
///
/// The ones that take a list of cops, or a revision, take it only when it
/// does not start with a dash. So that word is let be a file the guard
/// judges. `-c`, `-r`, `--plugin`, `--stdin` and `--list-enabled-cops-for`
/// are read apart.
pub(super) const RUBOCOP_VALUES: [&str; 11] = [
    "-f",
    "--format",
    "-o",
    "--out",
    "-C",
    "--cache",
    "--cache-root",
    "--fail-level",
    "--max-offenses-per-cop",
    "--exclude-limit",
    "--explain",
];

/// The options of rubocop that take a file or folder, as its operands do.
///
/// `--stdin` names the file it reads as, and `--list-enabled-cops-for` the
/// one it lists the cops of. Each is judged by the configuration of the
/// folder it is in and those above it.
pub(super) const RUBOCOP_FILES: [&str; 2] = ["stdin", "list-enabled-cops-for"];

/// The long options of rspec and of rubocop that load code.
///
/// Each is read as `OptionParser` reads it, so any start of the name that is
/// no other's counts (`--req`). They name the libraries, rubocop's plugins
/// and the lists of paths. rubocop's configuration file, which may name
/// libraries to load, is read by where it is.
pub(super) const RSPEC_LIBRARIES: [&str; 1] = ["require"];

pub(super) const RSPEC_LISTS: [&str; 2] = ["include", "options"];

pub(super) const RUBOCOP_LIBRARIES: [&str; 2] = ["require", "plugin"];

pub(super) const RUBOCOP_CONFIG: [&str; 1] = ["config"];

/// The short options of rspec and rubocop that take a value, with exceptions.
///
/// The exceptions are `-r`, `-I`, `-O` and rubocop's `-c`. In a bundle of flags
/// (`-wf doc`), the rest of the bundle, or the next word, is theirs.
pub(super) const RSPEC_SHORT_VALUES: [char; 6] = ['e', 'E', 'f', 'o', 't', 'P'];

pub(super) const RUBOCOP_SHORT_VALUES: [char; 4] = ['f', 'o', 's', 'C'];

/// Returns the script the Ruby `key` runs, and the words after it, for a
/// binstub.
///
/// A binstub is a tool's script by name (`ruby bin/rspec`). The name comes back
/// in lower case.
pub(super) fn ruby_script<'a>(key: &str, args: &'a [Arg]) -> Option<(String, &'a [Arg])> {
    let read = options(key, own_args(key, args));
    let at = read.script.filter(|_| !read.searches)?;
    let name = args.get(at)?.known()?;
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    Some((name.to_ascii_lowercase(), args.get(at + 1..)?))
}

/// Returns what `rspec` and `rubocop` load, or `None` for any other program.
///
/// They load:
/// - `-r` and `--require`, as `OptionParser` reads them: the value joined,
///   after `=`, or as the next word. They are also read in a bundle of flags,
///   and as any start of the long name;
/// - rubocop's `--plugin` and `-c`/`--config`, a file that names libraries
///   to load, judged by where it is;
/// - rspec's `-I` and `-O` (`--options`), and its default path and patterns;
/// - the spec files rspec runs and the files and folders rubocop inspects: the
///   words that are no option and no option's value. The rubocop tool reads the
///   configuration of the folders each is in.
///
/// `ruby bin/rspec` is rspec.
pub(crate) fn tool_loads(key: &str, args: &[Arg]) -> Option<ToolLoads> {
    let (tool, args) = match key {
        "rspec" | "rubocop" => (key.to_string(), args),
        key if is_ruby(key) => {
            let (name, rest) = ruby_script(key, args)?;
            (name, rest)
        }
        _ => return None,
    };
    let mut reading = match tool.as_str() {
        "rspec" => ToolReading::rspec(args),
        "rubocop" => ToolReading::rubocop(args),
        _ => return None,
    };
    while let Some(arg) = reading.words.next() {
        let Some(text) = arg.known() else {
            // A dynamic word may be a file the tool is given.
            reading.found.files.push(arg.clone());
            continue;
        };
        if text == "--" {
            reading.found.files.extend(reading.words.by_ref().cloned());
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            reading.long_option(text, long);
        } else if let Some(letters) = text.strip_prefix('-').filter(|l| !l.is_empty()) {
            reading.bundle(letters);
        } else {
            reading.found.files.push(arg.clone());
        }
    }
    Some(reading.found)
}

/// The options of an `rspec` or `rubocop` line being read, one word at a time.
///
/// It also holds the names the tool reads its options by.
struct ToolReading<'a> {
    words: std::slice::Iter<'a, Arg>,
    found: ToolLoads,
    rspec: bool,
    /// The long options that name a library to load.
    ///
    /// Those that name a list of paths are among them too.
    libraries: &'static [&'static str],
    lists: &'static [&'static str],
    /// The long options that name a place, and a file.
    places: &'static [&'static str],
    files: &'static [&'static str],
}

impl<'a> ToolReading<'a> {
    fn rspec(args: &'a [Arg]) -> Self {
        Self {
            words: args.iter(),
            found: ToolLoads::default(),
            rspec: true,
            libraries: &RSPEC_LIBRARIES,
            lists: &RSPEC_LISTS,
            places: &RSPEC_PLACES,
            files: &[],
        }
    }

    fn rubocop(args: &'a [Arg]) -> Self {
        Self {
            words: args.iter(),
            found: ToolLoads::default(),
            rspec: false,
            libraries: &RUBOCOP_LIBRARIES,
            lists: &[],
            places: &RUBOCOP_CONFIG,
            files: &RUBOCOP_FILES,
        }
    }

    /// Reads the long option `long`, the word `text` without its `--`.
    fn long_option(&mut self, text: &str, long: &str) {
        let (name, joined) = long
            .split_once('=')
            .map_or((long, None), |(name, joined)| (name, Some(joined)));
        let starts = |names: &[&str]| {
            !name.is_empty() && names.iter().any(|loader| loader.starts_with(name))
        };
        let known = |value: &str| Arg::Known(value.to_string());
        let target = if starts(self.libraries) {
            Some(&mut self.found.libraries)
        } else if starts(self.lists) {
            Some(&mut self.found.paths)
        } else {
            None
        };
        if let Some(target) = target {
            target.extend(joined.map(known).or_else(|| self.words.next().cloned()));
        } else if starts(self.places) || starts(self.files) {
            let value = joined.map(known).or_else(|| self.words.next().cloned());
            if starts(self.files) {
                self.found.files.extend(value);
            } else if self.rspec {
                self.found
                    .places
                    .extend(value.map(place_parts).unwrap_or_default());
            } else {
                self.found.places.extend(value);
            }
        } else if joined.is_none() {
            let takes = if self.rspec {
                RSPEC_VALUES.contains(&text)
            } else {
                RUBOCOP_VALUES.contains(&text)
            };
            if takes {
                self.words.next();
            }
        }
    }

    /// Reads the bundle of flags `letters`: each letter is read until one takes
    /// a value.
    fn bundle(&mut self, letters: &str) {
        for (at, letter) in letters.char_indices() {
            let rest = &letters[at + letter.len_utf8()..];
            let target = match letter {
                'r' => Some(&mut self.found.libraries),
                'c' if !self.rspec => Some(&mut self.found.places),
                's' if !self.rspec => Some(&mut self.found.files),
                'I' | 'O' if self.rspec => Some(&mut self.found.paths),
                'P' if self.rspec => Some(&mut self.found.places),
                _ => None,
            };
            let takes = target.is_some()
                || if self.rspec {
                    RSPEC_SHORT_VALUES.contains(&letter)
                } else {
                    RUBOCOP_SHORT_VALUES.contains(&letter)
                };
            if !takes {
                continue;
            }
            let value = if rest.is_empty() {
                self.words.next().cloned()
            } else {
                Some(Arg::Known(rest.to_string()))
            };
            if let Some(target) = target {
                match value {
                    Some(value) if letter == 'P' => target.extend(place_parts(value)),
                    value => target.extend(value),
                }
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{expand_braces, pattern_places};

    #[test]
    fn the_places_counted_are_never_fewer_than_the_paths_a_value_expands_to() {
        // Every word of up to nine of these characters, the commas, braces and
        // letters a pattern is made of (an empty alternative among them). A
        // word with no group and no comma is no place, but the word itself,
        // which the words of the options count, and is one path.
        let mut checked = 0usize;
        let mut words = vec![String::new()];
        for _ in 0..9 {
            let mut longer = Vec::new();
            for word in &words {
                for c in ['a', ',', '{', '}'] {
                    let word = format!("{word}{c}");
                    if let Some(paths) = expand_braces(&word) {
                        assert!(
                            pattern_places(&word).max(1) >= paths.len(),
                            "{word}: {} places for {} paths",
                            pattern_places(&word),
                            paths.len()
                        );
                        checked += 1;
                    }
                    longer.push(word);
                }
            }
            words = longer;
        }
        assert!(checked > 20_000, "{checked}");
        // And a few of the shapes it is meant for, with what they make.
        for (word, places) in [
            ("a,b,c", 3),
            ("a{b,c},d", 3),
            ("a{b,c},d{e,f},g", 5),
            ("{a,b}{c,d,e},f", 7),
            ("{a,{b,c}}x,", 4),
            (",,", 3),
            ("a,b{c}", 2),
            ("{a,b}{c,d}", 4),
            ("spec/a,spec/b", 2),
        ] {
            assert_eq!(pattern_places(word), places, "{word}");
            let paths = expand_braces(word).map_or(0, |paths| paths.len());
            assert!(places >= paths, "{word}");
        }
    }
}
