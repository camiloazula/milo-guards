//! awk code that runs commands or writes files, with the options and libraries gawk reads.

use crate::detect::Checker;
use crate::unit::{Arg, Flagged, Unit};
use crate::Rule;

impl Checker<'_> {
    /// Judges awk code that runs commands or writes files, and the options gawk reads.
    ///
    /// It runs commands with `system(…)` or a pipe, and writes files with
    /// `print > "f"`. Code the guard cannot read is risky too: `-f script`, a
    /// library `-i` or `@include` loads, a variable. So is a shared library
    /// `-l` or `@load` loads, native code whatever its name. gawk's `inplace`
    /// library (`-i inplace`) edits each file awk reads, so each is a write.
    /// So is the file `-o`, `-p` or `-d` is given. The options are taken as
    /// gawk's `getopt_long` reads them (see [`awk_options`]).
    pub(super) fn judge_awk(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let read = awk_options(args);
        let AwkOptionCode {
            mut programs,
            file,
            mut libraries,
            mut extension,
        } = self.judge_awk_options(unit, &read);
        if let Some(arg) = read.unread {
            self.add_finding(
                Rule::Unknown,
                "gives awk an option the guard does not read",
                Some(arg),
            );
        }
        let mut operands = args.get(read.end..).unwrap_or_default();
        if programs.is_empty() && !file {
            if let Some((program, rest)) = operands.split_first() {
                programs.push(AwkValue::Word(program));
                operands = rest;
            }
        }
        if file {
            self.add_finding(
                Rule::Unknown,
                "runs an awk script the guard does not read",
                None,
            );
        }
        self.judge_awk_programs(programs, &mut libraries, &mut extension);
        if extension.loaded {
            self.add_finding(
                Rule::Unknown,
                "loads an awk extension the guard does not read",
                extension.word,
            );
        }
        self.judge_awk_libraries(&libraries);
        let in_place = edits_in_place(&libraries);
        // Each file awk reads, but `-` (its input) and an assignment
        // (`x=1`), which it reads as one.
        self.judge_when_flagged(in_place, |checker| {
            for operand in operands.iter().filter(|operand| {
                !operand
                    .known()
                    .is_some_and(|text| text == "-" || assigns(text))
            }) {
                checker.judge_content_write(unit.shell, unit.scope(), operand, "edits");
            }
        });
    }

    /// Returns what the options of awk give it, read as `read` holds them.
    ///
    /// The files its `-o`, `-p` and `-d` name are written.
    fn judge_awk_options<'a>(&mut self, unit: &Unit, read: &AwkOptions<'a>) -> AwkOptionCode<'a> {
        let mut given = AwkOptionCode {
            programs: Vec::new(),
            file: false,
            libraries: Vec::new(),
            extension: Extension::default(),
        };
        for &(name, value) in &read.options {
            match name {
                "file" | "exec" => given.file = true,
                "load" => {
                    let unread = match value {
                        Some(AwkValue::Word(arg)) if arg.known().is_none() => Some(arg),
                        _ => None,
                    };
                    given.extension.load(unread);
                }
                "source" => given.programs.extend(value),
                "include" => given.libraries.push(value.map_or(Library::Other, library)),
                "dump-variables" | "pretty-print" | "profile" => {
                    if let Some(value) = value {
                        self.judge_content_write(
                            unit.shell,
                            unit.scope(),
                            &value.arg(),
                            "writes to",
                        );
                    }
                }
                _ => {}
            }
        }
        given
    }

    /// Reads the awk code of each program.
    ///
    /// It reads what the code runs and the libraries and extensions it loads.
    fn judge_awk_programs<'a>(
        &mut self,
        programs: Vec<AwkValue<'a>>,
        libraries: &mut Vec<Library<'a>>,
        extension: &mut Extension<'a>,
    ) {
        for program in programs {
            match program.known() {
                Some(code) => {
                    if awk_runs_commands(code) {
                        self.add_finding(
                            Rule::Unknown,
                            "runs commands or writes files from awk code",
                            None,
                        );
                    }
                    for directive in directives(code) {
                        match directive {
                            Directive::Include(library) => libraries.push(library),
                            Directive::Load => extension.load(None),
                        }
                    }
                }
                None => self.add_finding(
                    Rule::Unknown,
                    "runs awk code only known when it runs",
                    Some(&program.arg()),
                ),
            }
        }
    }

    /// Says so when a library the code loads is one the guard does not read.
    fn judge_awk_libraries(&mut self, libraries: &[Library<'_>]) {
        if libraries.iter().any(|library| *library != Library::InPlace) {
            self.add_finding(
                Rule::Unknown,
                "runs an awk script the guard does not read",
                libraries.iter().find_map(|library| match library {
                    Library::Unread(arg) => Some(*arg),
                    _ => None,
                }),
            );
        }
    }
}

/// A library awk loads with `-i`, `--include` or `@include`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Library<'a> {
    /// gawk's `inplace`, which edits each file awk reads.
    InPlace,
    /// Any other, which the guard does not read.
    Other,
    /// A dynamic one, which may be either.
    Unread(&'a Arg),
}

/// Returns the library an `-i` value names.
pub(super) fn library(value: AwkValue<'_>) -> Library<'_> {
    match value {
        AwkValue::Joined(name) => named_library(name),
        AwkValue::Word(arg) => match arg.known() {
            Some(name) => named_library(name),
            None => Library::Unread(arg),
        },
    }
}

/// How a gawk option takes a value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AwkTakes {
    Nothing,
    /// The rest of the word, or else the next word.
    Value,
    /// Only the rest of the word (`-oFILE`, `--profile=FILE`).
    Optional,
}

/// gawk's options as its `getopt_long` table has them.
///
/// Each has the long name, the letter (none for a space), and how it takes a
/// value.
const AWK_OPTIONS: [(&str, char, AwkTakes); 33] = [
    ("assign", 'v', AwkTakes::Value),
    ("bignum", 'M', AwkTakes::Nothing),
    ("characters-as-bytes", 'b', AwkTakes::Nothing),
    ("copyright", 'C', AwkTakes::Nothing),
    ("csv", 'k', AwkTakes::Nothing),
    ("debug", 'D', AwkTakes::Optional),
    ("dump-variables", 'd', AwkTakes::Optional),
    ("exec", 'E', AwkTakes::Value),
    ("field-separator", 'F', AwkTakes::Value),
    ("file", 'f', AwkTakes::Value),
    ("gen-pot", 'g', AwkTakes::Nothing),
    ("help", 'h', AwkTakes::Nothing),
    ("include", 'i', AwkTakes::Value),
    ("lint", 'L', AwkTakes::Optional),
    ("lint-old", 't', AwkTakes::Nothing),
    ("load", 'l', AwkTakes::Value),
    ("locale", 'Z', AwkTakes::Value),
    ("no-optimize", 's', AwkTakes::Nothing),
    ("non-decimal-data", 'n', AwkTakes::Nothing),
    ("nostalgia", ' ', AwkTakes::Nothing),
    ("optimize", 'O', AwkTakes::Nothing),
    ("parsedebug", 'Y', AwkTakes::Nothing),
    ("persist", ' ', AwkTakes::Optional),
    ("posix", 'P', AwkTakes::Nothing),
    ("pretty-print", 'o', AwkTakes::Optional),
    ("profile", 'p', AwkTakes::Optional),
    ("re-interval", 'r', AwkTakes::Nothing),
    ("sandbox", 'S', AwkTakes::Nothing),
    ("source", 'e', AwkTakes::Value),
    ("trace", 'I', AwkTakes::Nothing),
    ("traditional", 'c', AwkTakes::Nothing),
    ("use-lc-numeric", 'N', AwkTakes::Nothing),
    ("version", 'V', AwkTakes::Nothing),
];

/// An option's value: the rest of its word, or the next word.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AwkValue<'a> {
    Joined(&'a str),
    Word(&'a Arg),
}

impl<'a> AwkValue<'a> {
    pub(super) fn known(self) -> Option<&'a str> {
        match self {
            Self::Joined(text) => Some(text),
            Self::Word(arg) => arg.known(),
        }
    }

    pub(super) fn arg(self) -> Arg {
        match self {
            Self::Joined(text) => Arg::Known(text.to_string()),
            Self::Word(arg) => arg.clone(),
        }
    }
}

/// What gawk's options say.
#[derive(Default)]
struct AwkOptions<'a> {
    /// Each option given, by its long name, with its value.
    pub(super) options: Vec<(&'static str, Option<AwkValue<'a>>)>,
    /// The first word that is an option the guard cannot tell.
    ///
    /// Such an option is a long one that more than one name starts with, or a dynamic
    /// `-W` one.
    pub(super) unread: Option<&'a Arg>,
    /// Where the operands start: past the options, `--` and `-E`'s file.
    pub(super) end: usize,
}

/// Returns gawk's options, read as its `getopt_long` reads them.
///
/// They are read up to the first word that is not one, since its option
/// list starts with `+`.
///
/// - A bundle is read one letter at a time (`-bf s.awk`).
/// - A letter that takes a value takes the rest of the bundle, or else the
///   next word. One that may take one takes only the rest.
/// - A long option is read by any prefix only one name starts with
///   (`--incl=inplace`). Its value is after `=` or in the next word.
/// - `-W name` is taken as `--name`.
///
/// `-E` is the last option gawk reads.
fn awk_options(args: &[Arg]) -> AwkOptions<'_> {
    let mut read = AwkOptions::default();
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let Some(text) = arg.known() else {
            break;
        };
        if text == "--" {
            at += 1;
            break;
        }
        let Some(option) = text.strip_prefix('-').filter(|option| !option.is_empty()) else {
            break;
        };
        at += 1;
        if let Some(long) = option.strip_prefix('-') {
            awk_long(long, arg, args, &mut at, &mut read);
        } else {
            awk_bundle(option, arg, args, &mut at, &mut read);
        }
        if read.options.last().is_some_and(|(name, _)| *name == "exec") {
            break;
        }
    }
    read.end = at.min(args.len());
    read
}

/// Reads the letters of the bundle `bundle` (past its dash), from the word `arg`.
///
/// A value in the next word is the one at `at`.
fn awk_bundle<'a>(
    bundle: &'a str,
    arg: &'a Arg,
    args: &'a [Arg],
    at: &mut usize,
    read: &mut AwkOptions<'a>,
) {
    for (index, letter) in bundle.char_indices() {
        let rest = &bundle[index + letter.len_utf8()..];
        if letter == 'W' {
            if rest.is_empty() {
                let word = args.get(*at);
                *at += 1;
                match word.map(|word| (word, word.known())) {
                    Some((word, None)) => read.unread = read.unread.or(Some(word)),
                    Some((_, Some(long))) => awk_long(long, arg, args, at, read),
                    None => {}
                }
            } else {
                awk_long(rest, arg, args, at, read);
            }
            return;
        }
        let Some(&(name, _, takes)) = AWK_OPTIONS
            .iter()
            .find(|(_, short, _)| *short == letter && letter != ' ')
        else {
            continue;
        };
        let value = match takes {
            AwkTakes::Nothing => {
                read.options.push((name, None));
                continue;
            }
            AwkTakes::Optional => (!rest.is_empty()).then_some(AwkValue::Joined(rest)),
            AwkTakes::Value if rest.is_empty() => {
                *at += 1;
                args.get(*at - 1).map(AwkValue::Word)
            }
            AwkTakes::Value => Some(AwkValue::Joined(rest)),
        };
        read.options.push((name, value));
        return;
    }
}

/// Reads the long option `text` names, from the word `arg`.
///
/// `text` is `name` or `name=value`, past its dashes. A value in the next
/// word is the one at `at`.
fn awk_long<'a>(
    text: &'a str,
    arg: &'a Arg,
    args: &'a [Arg],
    at: &mut usize,
    read: &mut AwkOptions<'a>,
) {
    let (name, joined) = match text.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (text, None),
    };
    if name.is_empty() {
        return;
    }
    let prefixed: Vec<_> = AWK_OPTIONS
        .iter()
        .filter(|(full, _, _)| full.starts_with(name))
        .collect();
    let found =
        AWK_OPTIONS
            .iter()
            .find(|(full, _, _)| *full == name)
            .or(match prefixed.as_slice() {
                [only] => Some(*only),
                _ => None,
            });
    let Some(&(full, _, takes)) = found else {
        // A prefix more than one name starts with: gawk stops there, and
        // the guard cannot tell which it would have been.
        if prefixed.len() > 1 {
            read.unread = read.unread.or(Some(arg));
        }
        return;
    };
    let value = match (takes, joined) {
        (AwkTakes::Nothing, _) | (AwkTakes::Optional, None) => None,
        (_, Some(value)) => Some(AwkValue::Joined(value)),
        (AwkTakes::Value, None) => {
            *at += 1;
            args.get(*at - 1).map(AwkValue::Word)
        }
    };
    read.options.push((full, value));
}

/// Returns the library `name` is: gawk finds `inplace` as `inplace.judge_awk` in its own folder.
fn named_library(name: &str) -> Library<'static> {
    if matches!(name, "inplace" | "inplace.awk") {
        Library::InPlace
    } else {
        Library::Other
    }
}

/// A directive in awk code: `@include "name"` or `@load "name"`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Directive {
    /// A library `@include` loads.
    Include(Library<'static>),
    /// A shared library `@load` loads.
    Load,
}

/// Returns the directives in awk code, read as gawk's lexer reads them.
///
/// `@` is a token of its own. The word after it, past spaces, tabs, carriage
/// returns and backslash-newlines, is a directive when it is `include` or
/// `load`. Only a word made of ASCII letters, digits and `_` is a name, so
/// `@loader` is no directive. An `@include` whose name is not a plain string is
/// a library the guard does not read. A directive is found in a string or regex
/// too, where gawk reads none: risky, not safe.
fn directives(code: &str) -> Vec<Directive> {
    code.split('@')
        .skip(1)
        .filter_map(|after| {
            let after = skip_blanks(after);
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            let (word, rest) = after.split_at(end);
            match word {
                "load" => Some(Directive::Load),
                "include" => Some(Directive::Include(
                    skip_blanks(rest)
                        .strip_prefix('"')
                        .and_then(|name| name.split_once('"'))
                        .map_or(Library::Other, |(name, _)| named_library(name)),
                )),
                _ => None,
            }
        })
        .collect()
}

/// Returns the awk code past the blanks gawk's lexer skips between two tokens.
///
/// The blanks are spaces, tabs and carriage returns. They also include a
/// backslash before a newline, with or without a carriage return between.
fn skip_blanks(mut code: &str) -> &str {
    loop {
        let trimmed = code.trim_start_matches([' ', '\t', '\r']);
        match trimmed
            .strip_prefix("\\\n")
            .or_else(|| trimmed.strip_prefix("\\\r\n"))
        {
            Some(rest) => code = rest,
            None => return trimmed,
        }
    }
}

/// Returns whether an awk operand is an assignment (`x=1`, `ns::x=1`).
///
/// awk reads one as an assignment and not as a file.
fn assigns(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, _)| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
    })
}

/// Returns whether awk code runs a command or writes a file:
///
/// - `system`
/// - a single `|` (`"cmd" | getline`, `print | "sh"`), where `||` is a logical
///   or
/// - `>` into a quoted file other than `/dev/stdout` or `/dev/stderr`
fn awk_runs_commands(code: &str) -> bool {
    if code.contains("system") {
        return true;
    }
    let bytes = code.as_bytes();
    bytes.iter().enumerate().any(|(at, &byte)| {
        let before = at
            .checked_sub(1)
            .and_then(|before| bytes.get(before))
            .copied();
        let after = bytes.get(at + 1).copied();
        match byte {
            b'|' => before != Some(b'|') && after != Some(b'|'),
            b'>' if before != Some(b'>') && after != Some(b'=') => code[at + 1..]
                .trim_start_matches('>')
                .trim_start()
                .strip_prefix('"')
                .is_some_and(|target| !target.starts_with("/dev/std")),
            _ => false,
        }
    })
}

/// Returns whether the libraries an awk program includes make it edit files in place.
///
/// An `inplace` library does so, and one the guard does not read may.
fn edits_in_place(libraries: &[Library<'_>]) -> Flagged {
    if libraries.contains(&Library::InPlace) {
        Flagged::Written
    } else if libraries
        .iter()
        .any(|library| matches!(library, Library::Unread(_)))
    {
        Flagged::Unread
    } else {
        Flagged::Absent
    }
}

/// Whether awk loads a shared library.
///
/// It holds the word that names it when that word is dynamic.
#[derive(Default)]
struct Extension<'a> {
    loaded: bool,
    word: Option<&'a Arg>,
}

impl<'a> Extension<'a> {
    /// Notes a load, keeping the first word that names a library.
    fn load(&mut self, word: Option<&'a Arg>) {
        self.loaded = true;
        self.word = self.word.or(word);
    }
}

/// What the options of awk give it (see [`Checker::judge_awk_options`]).
struct AwkOptionCode<'a> {
    /// The programs `-e` (`--source`) gives.
    programs: Vec<AwkValue<'a>>,
    /// A script `-f` or `-E` names, which the guard does not read.
    file: bool,
    /// The libraries `-i` includes.
    libraries: Vec<Library<'a>>,
    /// A shared library `-l` loads.
    ///
    /// It holds the word that names it when that word is dynamic.
    extension: Extension<'a>,
}
