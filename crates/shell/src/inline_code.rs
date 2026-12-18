//! Code an interpreter is given inline.
//!
//! Examples are `python3 -c`, `node -e`, and a here-document fed to
//! `python3 -`.
//!
//! The code itself is read by `milo-guards-code`, with the language's own
//! tree-sitter grammar. What it does to files and what it runs comes out in
//! the units and paths the rules already read. So no rule learns a language.
//!
//! This module finds the code on a line. It says:
//! - which program is an interpreter;
//! - where its code is among the options;
//! - whether the interpreter is told to load more code before it
//!   (`--import`, `NODE_OPTIONS`, `PYTHONPATH`);
//! - whether it is only asked to print its version.
//!
//! What the reader found is turned into the shell's own terms in `apply`,
//! behind the `inline` feature. Without it, `off` says every inline line is
//! `unknown`.

#[cfg(feature = "inline")]
use milo_guards_code::{is_data_url, is_foreign_module};
use milo_guards_core::spelling::glob;

use crate::launch;
use crate::located::Source;
use crate::unit::Arg;

#[cfg(feature = "inline")]
mod apply;
#[cfg(not(feature = "inline"))]
mod off;

#[cfg(feature = "inline")]
pub(crate) use apply::{apply_all, apply_input};
#[cfg(feature = "inline")]
pub(crate) use milo_guards_code::Language;
#[cfg(not(feature = "inline"))]
pub(crate) use off::{apply_all, apply_input, is_data_url, is_foreign_module, Language};

/// Returns the language of the code a program runs, by its name.
///
/// TypeScript is read with the JavaScript grammar: what it does not parse is
/// not read whole.
pub(crate) fn language(key: &str) -> Option<Language> {
    match key {
        "bun" | "deno" => Some(Language::JavaScript),
        key if launch::is_node(key) => Some(Language::JavaScript),
        key if launch::is_python(key) && launch::is_interpreter(key) => Some(Language::Python),
        key if launch::is_irb(key) => Some(Language::Ruby),
        key if launch::is_ruby(key) => Some(Language::Ruby),
        "perl" => Some(Language::Perl),
        _ => None,
    }
}

/// Whether the code of the interpreter `key` is never read whole.
///
/// The interpreter `ipython` runs the startup files of its profile first.
/// The interpreters `tsx` and `ts-node` read a `tsconfig.json`, which can
/// name modules to load. Both run code the line does not show.
fn never_whole(key: &str) -> bool {
    key == "tsx" || launch::is_ts_node(key) || launch::is_ipython(key)
}

/// Whether the Python `key` names may be Python 2, or have other built-in modules.
///
/// The other case is a Python whose built-in modules are not known to be
/// the ones of `python3`. These count:
/// - `python2` and `python2.7`;
/// - `python`, which is Python 2 on some systems;
/// - every `pypy`, and `micropython`;
/// - `py` and `pyw`, unless the first word picks Python 3.
fn maybe_python2(key: &str, args: &[Arg]) -> bool {
    match key {
        "python" | "pythonw" => true,
        key if launch::is_py_launcher(key) => !launch::py_picks_three(args),
        key => {
            key.starts_with("python2") || key.starts_with("pypy") || key.starts_with("micropython")
        }
    }
}

/// Shortens code to show in a prompt: its first line, cut.
pub(crate) fn shorten(code: &str) -> String {
    let line = code.lines().next().unwrap_or_default().trim();
    let mut short: String = line.chars().take(60).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    short
}

/// The inline code an interpreter is given, and where it runs.
#[derive(Debug, Default, Clone, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag says one thing of the interpreter or its code, and none follows from another"
)]
pub(crate) struct Code {
    /// Every piece of code the options name.
    ///
    /// Each is read: `node -e A -e B` runs both, the second after the first.
    pub(crate) pieces: Vec<Arg>,
    /// Where each piece is among the interpreter's arguments (see [`Source`]).
    ///
    /// It serves the ranges of what the piece does.
    pub(crate) sources: Vec<Source>,
    /// The directory the interpreter is told to work from first (`bun --cwd
    /// DIR`).
    ///
    /// The code's relative paths are read from it.
    pub(crate) dir: Option<Arg>,
    /// Whether the interpreter then reads code from its input.
    ///
    /// It reads it once the code it is given has run (`python3 -i -c`, `node -i
    /// -e`). The guard does not read that code, so the line is unknown, as a
    /// bare interpreter is.
    pub(crate) input: bool,
    /// Whether the code is all the interpreter is given.
    ///
    /// That means its flag and one piece of code written whole on the line,
    /// with no other option and no argument. A line is only safe for code read
    /// whole (see `milo_guards_code::understand`).
    pub(crate) plain: bool,
    /// Whether the interpreter may be Python 2.
    ///
    /// Such interpreters are `python2`, and `python`, which is Python 2 on some
    /// systems. Python 2 has only `sys` and `errno` built in. Every other
    /// module, `time` and `itertools` too, is a file the working folder is
    /// searched for first.
    pub(crate) python2: bool,
    /// Whether the interpreter reads settings that run code from its folder.
    ///
    /// Examples are `JRuby`'s `.jrubyrc` and `.jruby.java_opts`, whose JVM
    /// options run an agent. `ruby` may be `JRuby` under rvm, rbenv or
    /// chruby. So the code is only read whole there when that folder is the
    /// workspace's, as with Python's imports.
    pub(crate) folder_config: bool,
}

impl Code {
    /// Adds `piece`, which `source` says where it is.
    fn add(&mut self, piece: Arg, source: Source) {
        self.pieces.push(piece);
        self.sources.push(source);
    }
}

/// Returns the inline code an interpreter's own arguments hold, when they say where it is.
///
/// Examples are `python3 -c CODE`, `node -e CODE`, `bun -e CODE` and `deno
/// eval CODE`. It is `None` when they do not say. It is `None` too when what
/// comes before the code cannot be told from the code's own arguments. The
/// caller then reads the line as it did before.
pub(crate) fn code(key: &str, args: &[Arg]) -> Option<Code> {
    let python2 = maybe_python2(key, args);
    let args = launch::own_args(key, args);
    let found = match language(key)? {
        Language::Python => python_code(args),
        Language::JavaScript if key == "deno" => deno_code(args),
        Language::JavaScript => script_code(args, launch::is_node(key)),
        Language::Ruby if launch::is_ruby(key) => ruby_code(args),
        Language::Ruby => None,
        Language::Perl if key == "perl" => perl_code(args),
        Language::Perl => None,
    }?;
    Some(Code {
        plain: !never_whole(key) && is_plain(key, args),
        python2,
        // Perl before 5.26 has `.` in `@INC`, and `-E` and `use` load
        // `feature.pm` and the like from it.
        folder_config: launch::is_ruby(key) || key == "perl",
        ..found
    })
}

/// Whether `args` are exactly the flag that carries code and the code.
///
/// Examples are `python3 -c CODE`, `node -e CODE` (`-p`, `--eval`,
/// `--print`), `bun` the same, and `deno eval CODE`. For ruby, the arguments
/// of the code may come after it.
fn is_plain(key: &str, args: &[Arg]) -> bool {
    let [flag, code, rest @ ..] = args else {
        return false;
    };
    // What follows the code of ruby's `-e` fills `ARGV`. Only words that are
    // known and plain count. A brace list or a wildcard may be expanded into an
    // option, which loads code. So may a dynamic word. A leading `--` is the
    // one word that starts with a dash.
    let arguments_only = (launch::is_ruby(key) || key == "perl")
        && rest.iter().enumerate().all(|(at, arg)| {
            arg.known().is_some_and(|word| {
                (!word.starts_with('-') || (at == 0 && word == "--"))
                    && !crate::path::brace_expansion(word)
                    && !glob::has_wildcard(word)
            })
        });
    if !rest.is_empty() && !arguments_only {
        return false;
    }
    let flags: &[&str] = match key {
        "bun" => &["-e", "-p", "--eval", "--print"],
        "deno" => &["eval"],
        key if launch::is_node(key) => &["-e", "-p", "--eval", "--print"],
        key if launch::is_python(key) => &["-c"],
        key if launch::is_ruby(key) => &["-e"],
        "perl" => &["-e", "-E"],
        _ => &[],
    };
    (code.known().is_some() || crate::words::brace_expansion::ansi_word(code).is_some())
        && flag.known().is_some_and(|flag| flags.contains(&flag))
}

/// Returns the code of `python -c CODE`.
///
/// It is found in a bundle too (`-Sc`), and with the code attached (`-cCODE`).
///
/// Options that take a value are skipped. The first `-c` ends the options,
/// so there is one piece of code. A `-i`, alone or in a bundle before the
/// code, makes Python read code from its input after the code has run. A
/// `-I` is isolated mode, which does not.
fn python_code(args: &[Arg]) -> Option<Code> {
    let mut interactive = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let text = arg.known()?;
        if text == "-" || text.starts_with("--") || !text.starts_with('-') {
            return None;
        }
        for (at, letter) in text.char_indices().skip(1) {
            let rest = &text[at + letter.len_utf8()..];
            match letter {
                'c' if rest.is_empty() => {
                    return iter
                        .next()
                        .map(|piece| code_of(piece.clone(), Source::arg(piece), interactive));
                }
                'c' => {
                    let source = Source::part(arg, rest);
                    return Some(code_of(Arg::Known(rest.to_string()), source, interactive));
                }
                'i' => interactive = true,
                'm' => return None,
                'W' | 'X' | 'Q' => {
                    if rest.is_empty() {
                        iter.next();
                    }
                    break;
                }
                _ => {}
            }
        }
    }
    None
}

/// A piece of code given with `-e`, and where it is among the arguments.
type InlinePiece = (Arg, Source);

/// Returns what ruby's options say, read up to its script or the code's arguments.
///
/// The answer is the pieces of code `-e` gives and the directory `-C`
/// names. `None` for an option the guard does not read:
/// - one that loads other code or finds it elsewhere (`-r`, `-I`, `-x`,
///   `-S`, `-s`);
/// - one that reads the code in another encoding (`-E`, `-K`, `-U`,
///   `--encoding`);
/// - `-i`, which edits the files it is given in place;
/// - any other the guard does not know.
///
/// The loops `-n` and `-p` read their code as it is, around it.
fn ruby_options(args: &[Arg]) -> Option<(Vec<InlinePiece>, Option<Arg>)> {
    let mut pieces = Vec::new();
    let mut dir = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let text = arg.known()?;
        // The script read from the input, a script, or the code's own
        // arguments.
        if text == "--" || text == "-" || !text.starts_with('-') {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            ruby_long(long, &mut iter)?;
            continue;
        }
        ruby_bundle(arg, &text[1..], &mut iter, &mut pieces, &mut dir)?;
    }
    Some((pieces, dir))
}

/// Reads ruby's long option `long` (`--name` or `--name=value`).
///
/// Its value comes from `iter` when it takes the next word. The answer is
/// `None` for an option the guard does not read.
fn ruby_long(long: &str, iter: &mut std::slice::Iter<'_, Arg>) -> Option<()> {
    let (name, value) = match long.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (long, None),
    };
    match (name, value) {
        ("verbose" | "yjit", None) => {}
        ("enable" | "disable", Some(_)) => {}
        ("enable" | "disable", None) => {
            iter.next()?;
        }
        (name, None) if name.starts_with("enable-") || name.starts_with("disable-") => {}
        _ => return None,
    }
    Some(())
}

/// Reads a `bundle` of ruby's switches, the word `arg` without its dash.
///
/// The code of `-e` goes in `pieces`, and the folder of `-C` in `dir`. Each
/// is the rest of the word, or else the next word of `iter`. The answer is
/// `None` for a switch the guard does not read.
fn ruby_bundle(
    arg: &Arg,
    bundle: &str,
    iter: &mut std::slice::Iter<'_, Arg>,
    pieces: &mut Vec<InlinePiece>,
    dir: &mut Option<Arg>,
) -> Option<()> {
    let mut next = 0;
    for (at, letter) in bundle.char_indices() {
        if at < next {
            continue;
        }
        let rest = &bundle[at + letter.len_utf8()..];
        // A record separator (`-0777`), a level (`-W2`, `-T3`) and a
        // character (`-Ku`) end where Ruby's grammar for them does, and
        // the switches after them in the word are read.
        if let Some(taken) = launch::ruby_tail(letter, rest) {
            if rest.len() == taken {
                break;
            }
            next = at + letter.len_utf8() + taken;
            continue;
        }
        match letter {
            'e' | 'C' => {
                let (value, source) = if rest.is_empty() {
                    let next = iter.next()?;
                    (next.clone(), Source::arg(next))
                } else {
                    (Arg::Known(rest.to_string()), Source::part(arg, rest))
                };
                if letter == 'e' {
                    pieces.push((value, source));
                } else {
                    *dir = Some(value);
                }
                break;
            }
            // The rest of the word is the pattern `-a` splits at.
            'F' => break,
            'w' | 'v' | 'n' | 'p' | 'l' | 'a' => {}
            _ => return None,
        }
    }
    Some(())
}

/// Returns what perl's options say, read up to its script or the code's arguments.
///
/// The answer is the pieces of code `-e` and `-E` give. They may be alone
/// or in a bundle (`-le`, `-lne`), with the code attached (`-eCODE`).
///
/// The switches that change nothing about what is loaded or how the code is
/// read pass: `-w`, `-W`, `-X`, `-f`, `-a`, and `-l` and `-0` with their
/// digits. So do `-n` and `-p`, though they wrap the code in a loop that
/// opens the operands.
///
/// `None` for any other:
/// - `-i`, which edits files in place (`perl_edits` judges it);
/// - the ones that load code or find it elsewhere (`-M`, `-m`, `-I`, `-x`,
///   `-S`, `-s`, `-d`, `-D`);
/// - the ones that read the code in another encoding or split by a pattern
///   (`-C`, `-F`);
/// - the ones that only check (`-c`, `-T`, `-t`, `-u`, `-U`);
/// - the long options, and anything else.
fn perl_options(args: &[Arg]) -> Option<Vec<InlinePiece>> {
    let mut pieces = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let text = arg.known()?;
        // The script read from the input, a script, or the code's own
        // arguments.
        if text == "--" || text == "-" || !text.starts_with('-') {
            break;
        }
        let bundle = text
            .strip_prefix('-')
            .filter(|rest| !rest.starts_with('-'))?;
        let mut next = 0;
        for (at, letter) in bundle.char_indices() {
            if at < next {
                continue;
            }
            let rest = &bundle[at + letter.len_utf8()..];
            match letter {
                'e' | 'E' => {
                    let (value, source) = if rest.is_empty() {
                        let next = iter.next()?;
                        (next.clone(), Source::arg(next))
                    } else {
                        (Arg::Known(rest.to_string()), Source::part(arg, rest))
                    };
                    pieces.push((value, source));
                    break;
                }
                // `-l` takes octal digits, `-0` octal or `x` and hex digits;
                // the switches after them in the word are read.
                'l' | '0' => {
                    let hex = letter == '0' && rest.starts_with(['x', 'X']);
                    let digits = rest
                        .char_indices()
                        .skip(usize::from(hex))
                        .take_while(|(_, c)| {
                            if hex {
                                c.is_ascii_hexdigit()
                            } else {
                                matches!(c, '0'..='7')
                            }
                        })
                        .count();
                    next = at + letter.len_utf8() + digits + usize::from(hex);
                }
                'w' | 'W' | 'X' | 'f' | 'a' | 'n' | 'p' => {}
                _ => return None,
            }
        }
    }
    Some(pieces)
}

/// Returns the code of `perl -e CODE`, read with [`perl_options`].
///
/// Perl joins the pieces of several `-e` with a line's end into one script, so
/// they are read as one.
fn perl_code(args: &[Arg]) -> Option<Code> {
    let pieces = perl_options(args)?;
    if pieces.is_empty() {
        return None;
    }
    let joined: Option<Vec<&str>> = pieces.iter().map(|(piece, _)| piece.known()).collect();
    let (pieces, sources) = match joined {
        // One script of the pieces: it is no one argument's value, so its
        // findings have no range of their own.
        Some(texts) if texts.len() > 1 => (vec![Arg::Known(texts.join("\n"))], vec![Source::NONE]),
        _ => pieces.into_iter().unzip(),
    };
    Some(Code {
        pieces,
        sources,
        ..Code::default()
    })
}

/// Whether the `perl` that `args` start runs only the Perl the guard reads.
///
/// It runs only the code `-e` gives, or its input, as it is. None of its
/// options loads other code first or finds the code elsewhere (see
/// [`perl_options`]).
pub(crate) fn perl_reads_input(args: &[Arg]) -> bool {
    perl_options(args).is_some()
}

/// Returns the code of `ruby -e CODE`, read with [`ruby_options`].
///
/// Ruby joins the pieces of several `-e` with a line's end into one script, so
/// they are read as one.
fn ruby_code(args: &[Arg]) -> Option<Code> {
    let (pieces, dir) = ruby_options(args)?;
    if pieces.is_empty() {
        return None;
    }
    let joined: Option<Vec<&str>> = pieces.iter().map(|(piece, _)| piece.known()).collect();
    let (pieces, sources) = match joined {
        // One script of the pieces: it is no one argument's value, so its
        // findings have no range of their own.
        Some(texts) if texts.len() > 1 => (vec![Arg::Known(texts.join("\n"))], vec![Source::NONE]),
        _ => pieces.into_iter().unzip(),
    };
    Some(Code {
        pieces,
        sources,
        dir,
        ..Code::default()
    })
}

/// Whether `key` (`ruby`, `irb`) runs only the Ruby the guard reads.
///
/// It runs only the code `-e` gives, or its input, as it is. None of its
/// options may load other code first or read the code otherwise (see
/// [`ruby_options`]; for irb, `-r` and `-I`). The option `-C DIR` runs the code
/// elsewhere. It must come with code on the line, which is read from there.
pub(crate) fn ruby_reads_input(key: &str, args: &[Arg]) -> bool {
    if launch::is_irb(key) {
        return !args.iter().any(|arg| {
            arg.known()
                .is_none_or(|text| text.starts_with("-r") || text.starts_with("-I"))
        });
    }
    ruby_options(args).is_some_and(|(pieces, dir)| !pieces.is_empty() || dir.is_none())
}

fn code_of(piece: Arg, source: Source, input: bool) -> Code {
    Code {
        pieces: vec![piece],
        sources: vec![source],
        dir: None,
        input,
        plain: false,
        python2: false,
        folder_config: false,
    }
}

/// The long options of node that take the next word as a value.
const NODE_VALUES: [&str; 7] = [
    "require",
    "import",
    "loader",
    "experimental-loader",
    "conditions",
    "input-type",
    "env-file",
];

/// Returns the code of `node -e CODE` and its other spellings.
///
/// Those are `-p`, `--eval`, `--print`, `--eval=CODE` and `-pe`.
///
/// The options that take a value are skipped. The same options carry code
/// for bun, which also takes `--cwd DIR`. Every `-e` and `-p` has code of
/// its own, and the last one runs. So all are collected: reading only the
/// first would let a second one do anything.
///
/// A `-p` takes the next word as code unless that is an option. So `node -p -e
/// CODE` is `-p` alone, then the code of `-e`. Node's `-i` and `--interactive`,
/// anywhere among the options, read code from its input once the code has run.
/// Only `node` does this: bun's `-i` installs. Node reads an underscore in the
/// name of an option as a hyphen.
fn script_code(args: &[Arg], node: bool) -> Option<Code> {
    if loads_foreign_code(args) {
        return None;
    }
    let mut found = Code::default();
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let text = arg.known()?;
        if text == "-" || !text.starts_with('-') {
            break;
        }
        // How the word after this option is its code.
        let mut takes = None;
        if let Some(long) = text.strip_prefix("--") {
            if long.is_empty() {
                break;
            }
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            let name = name.replace('_', "-");
            match (name.as_str(), value) {
                ("eval" | "print", Some(value)) => {
                    found.add(Arg::Known(value.to_string()), Source::part(arg, value));
                }
                ("interactive", _) => found.input |= node,
                ("eval", None) => takes = Some(CodeAfter::Eval),
                ("print", None) => takes = Some(CodeAfter::Print),
                ("cwd", Some(value)) => found.dir = Some(Arg::Known(value.to_string())),
                ("cwd", None) => found.dir = Some(iter.next()?.clone()),
                (name, None) if NODE_VALUES.contains(&name) => {
                    iter.next();
                }
                _ => {}
            }
        } else if text[1..].chars().all(|letter| matches!(letter, 'e' | 'p')) {
            takes = Some(if text.contains('e') {
                CodeAfter::Eval
            } else {
                CodeAfter::Print
            });
        } else if matches!(text, "-r" | "-C") {
            iter.next();
        } else if text == "-i" {
            found.input |= node;
        }
        if let Some(after) = takes {
            take_code(&mut found, &mut iter, after)?;
        }
    }
    (!found.pieces.is_empty()).then_some(found)
}

/// How node takes the word after an option as its code.
#[derive(Clone, Copy)]
enum CodeAfter {
    /// Marks `-e CODE`, whatever the code starts with.
    Eval,
    /// Marks `-p CODE`.
    ///
    /// But `-p -e CODE` is a flag and then the next option.
    Print,
}

/// Adds to `found` the code that the next word of `iter` is.
///
/// It is taken as `after` says. The answer is `None` when an `-e` has no word
/// after it.
fn take_code(
    found: &mut Code,
    iter: &mut std::iter::Peekable<std::slice::Iter<'_, Arg>>,
    after: CodeAfter,
) -> Option<()> {
    let code = match after {
        CodeAfter::Eval => Some(iter.next()?),
        CodeAfter::Print => {
            iter.next_if(|next| !next.known().is_some_and(|text| text.starts_with('-')))
        }
    };
    if let Some(piece) = code {
        found.add(piece.clone(), Source::arg(piece));
    }
    Some(())
}

/// Whether a module specifier is code node runs where the reader cannot see it.
///
/// Such a specifier is a `data:` URL, whose code runs where it is written. It
/// is also a module from the network, or one outside the workspace.
fn foreign(specifier: &str) -> bool {
    is_data_url(specifier) || is_foreign_module(specifier)
}

/// Whether node is told to load a foreign module before its own code.
///
/// The options are `--import`, `--loader`, `--experimental-loader`, `--require`
/// and `-r`. The module is foreign when it comes from a `data:` URL, the
/// network, or a file outside the workspace. Such code runs where it is
/// written, or the guard does not read it. So the line is unknown. A dynamic
/// value may be one too.
pub(crate) fn loads_foreign_code(args: &[Arg]) -> bool {
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        // The options end at the script, or at a dynamic word.
        let Some(text) = arg.known() else {
            return false;
        };
        if text == "-" || !text.starts_with('-') || text == "--" {
            return false;
        }
        let Some(long) = text.strip_prefix("--") else {
            // `-e CODE`, `-p CODE` (unless an option follows), `-r MODULE`.
            let letters = &text[1..];
            if letters.chars().all(|letter| matches!(letter, 'e' | 'p')) {
                if letters.contains('e')
                    || iter
                        .peek()
                        .is_some_and(|next| next.known().is_some_and(|word| !word.starts_with('-')))
                {
                    iter.next();
                }
            } else if text == "-r" {
                // `-r MODULE` is `--require`.
                if iter
                    .next()
                    .is_some_and(|value| value.known().is_none_or(foreign))
                {
                    return true;
                }
            } else if text == "-C" {
                iter.next();
            }
            continue;
        };
        let (name, value) = match long.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (long, None),
        };
        let name = name.replace('_', "-");
        let found = match (name.as_str(), value) {
            ("import" | "loader" | "experimental-loader" | "require", Some(value)) => {
                foreign(value)
            }
            ("import" | "loader" | "experimental-loader" | "require", None) => iter
                .next()
                .is_some_and(|value| value.known().is_none_or(foreign)),
            // The options whose value is the next word, which is not an
            // option of its own.
            ("eval" | "print" | "cwd" | "conditions" | "input-type" | "env-file", None) => {
                iter.next();
                false
            }
            _ => false,
        };
        if found {
            return true;
        }
    }
    false
}

/// Whether the values `NODE_OPTIONS` is given load a module from a `data:`
/// URL.
///
/// The values are given in front of node: a prefix assignment, `env
/// NODE_OPTIONS=…`, or an `export` before it. Node reads the variable's words
/// as it does its own options. A dynamic value may load one.
pub(crate) fn options_load_foreign_code(values: &[Arg]) -> bool {
    values
        .iter()
        .any(|value| match value.known().and_then(node_options_words) {
            Some(words) => {
                let words: Vec<Arg> = words.into_iter().map(Arg::Known).collect();
                loads_foreign_code(&words)
            }
            None => true,
        })
}

/// Returns the words node reads a `NODE_OPTIONS` value as.
///
/// They are split as node's `ParseNodeOptionsEnvVar` does:
/// - at a space outside double quotes;
/// - a `"` turns quoting on and off, and is dropped;
/// - inside quotes, a backslash takes the next character as it is.
///
/// `None` when the value ends in a backslash inside quotes, or a quote is
/// left open. Node does not start then, and what it would have read cannot
/// be told.
pub(crate) fn node_options_words(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut quoted = false;
    let mut new_word = true;
    let mut chars = text.chars();
    while let Some(mut c) = chars.next() {
        if c == '\\' && quoted {
            c = chars.next()?;
        } else if c == ' ' && !quoted {
            new_word = true;
            continue;
        } else if c == '"' {
            quoted = !quoted;
            continue;
        }
        if new_word {
            words.push(String::new());
            new_word = false;
        }
        if let Some(word) = words.last_mut() {
            word.push(c);
        }
    }
    (!quoted).then_some(words)
}

/// Whether a value given to `NODE_OPTIONS` loads a module.
///
/// The options that load one are `--require`, `-r`, `--import`, `--loader` and
/// `--experimental-loader`. Node loads the module before any script, in every
/// node that the program it is set for starts. The value is split as node
/// splits it ([`node_options_words`]). A dynamic value, or one node cannot
/// split, may load one.
pub(crate) fn preloads(value: &Arg) -> bool {
    let Some(words) = value.known().and_then(node_options_words) else {
        return true;
    };
    words.iter().any(|word| {
        let name = word
            .strip_prefix("--")
            .map(|long| long.split_once('=').map_or(long, |(name, _)| name))
            .map(|name| name.replace('_', "-"));
        (word.starts_with("-r") && !word.starts_with("--"))
            || matches!(
                name.as_deref(),
                Some("require" | "import" | "loader" | "experimental-loader")
            )
    })
}

/// Whether the `PYTHONPATH` values given to python name a folder outside the workspace.
///
/// The values are given in front of python: a prefix assignment, `env
/// PYTHONPATH=…`, or an `export` before it. Python looks there for an import.
/// It runs the `sitecustomize` it finds there before any code it is given, as
/// it does a module `sys.path.insert` adds. An entry is split at `:`, and an
/// empty one is the working directory. A dynamic value may be one.
pub(crate) fn path_loads_foreign_code(values: &[Arg]) -> bool {
    values.iter().any(|value| match value.known() {
        Some(text) => text.split(':').any(is_foreign_module),
        None => true,
    })
}

/// Returns the code of `deno eval [OPTIONS] CODE [ARGS]`.
///
/// Every word after `eval` that is not an option is read as code, and so is
/// all that follows `--`. Only the first is the code. The rest are the
/// arguments `Deno.args` holds, which come out harmless or unreadable when
/// read as code.
///
/// Two kinds of deno option are not told apart:
/// - options with a value that only comes after `=` (`--reload`,
///   `--v8-flags`, `--env-file`, `-A=…`);
/// - options that take the next word (`-L info`).
///
/// Telling them apart wrongly would skip the code. So a value is read as
/// code too, and a path that is not code makes the line unreadable.
fn deno_code(args: &[Arg]) -> Option<Code> {
    let mut found = Code::default();
    let mut evals = false;
    let mut options = true;
    for arg in args {
        // A dynamic word is code once `eval` came, and before it could be
        // anything.
        let Some(text) = arg.known() else {
            if evals {
                found.add(arg.clone(), Source::arg(arg));
                continue;
            }
            return None;
        };
        if options && text == "--" {
            options = false;
        } else if options && text.starts_with('-') {
            continue;
        } else if evals {
            found.add(arg.clone(), Source::arg(arg));
        } else if text == "eval" {
            evals = true;
        } else {
            return None;
        }
    }
    (!found.pieces.is_empty()).then_some(found)
}

/// Options of the interpreters [`prints`] reads that take the next word as
/// their value.
const PRINT_VALUES: [&str; 14] = [
    "-W",
    "-X",
    "-Q",
    "-r",
    "-C",
    "--require",
    "--import",
    "--loader",
    "--experimental-loader",
    "--conditions",
    "--input-type",
    "--env-file",
    "--cwd",
    "--check-hash-based-pycs",
];

/// Options of perl, ruby, php and lua that take the next word as their value.
///
/// They take it even when it starts with a dash (`perl -I --version`). Any of
/// them ahead of a print flag may have taken it, so the line reads its input.
/// An option of another interpreter named here only errs that way. So does any
/// long option of theirs (see [`prints`]).
const OTHER_PRINT_VALUES: [&str; 14] = [
    "-I", "-E", "-d", "-c", "-z", "-f", "-l", "-e", "-B", "-R", "-F", "-S", "-t", "-a",
];

/// Whether an interpreter is only asked to print its version or its help and
/// exit.
///
/// Examples are `python3 --version`, `node -v` and `deno --help`. It then
/// reads no code from its input and runs none. The flags differ. For node and
/// bun `-v` is the version. For python it is verbose mode, which then reads
/// its input. A flag that is the value of the option before it (`python -W
/// --version`) is not one. Nor is any flag after `--`, where the script's
/// name comes.
pub(crate) fn prints(key: &str, args: &[Arg]) -> bool {
    // `ruby -v` alone prints its version and quits.
    if (launch::is_ruby(key) || launch::is_irb(key) || key == "pry")
        && matches!(args, [only] if only.known() == Some("-v"))
    {
        return true;
    }
    let mut others = false;
    let flags: &[&str] = if launch::is_python(key) {
        &["--version", "-V", "-VV", "--help", "-h"]
    } else if launch::is_node(key) {
        &["--version", "-v", "--help", "-h"]
    } else {
        match key {
            "bun" => &["--version", "-v", "--help", "-h"],
            // None of xonsh's options takes a word that starts with a dash.
            "deno" | "xonsh" => &["--version", "-V", "--help", "-h"],
            _ => {
                others = true;
                &["--version", "--help", "-h"]
            }
        }
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("--") | None => return false,
            Some(text) if flags.contains(&text) => return true,
            Some(text)
                if PRINT_VALUES.contains(&text)
                    || (others && OTHER_PRINT_VALUES.contains(&text)) =>
            {
                iter.next();
            }
            // Their long options too. These take the next word, whatever it
            // starts with: ruby's `--enable`, `--disable`, `--dump`,
            // `--encoding`, and php's `--define`, `--php-ini`,
            // `--zend-extension`. The rest of them are not known one by one.
            // A long option with its value joined (`--enable=gems`) takes none.
            Some(text) if others && text.starts_with("--") && !text.contains('=') => {
                iter.next();
            }
            Some(_) => {}
        }
    }
    false
}
