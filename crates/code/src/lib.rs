//! Reads code of another language and says what it is certain to do.
//!
//! The two questions are [`read`] and [`understand`].
//!
//! A shell line can hand an interpreter code (`python3 -c`, `node -e`, `ruby
//! -e`), and an agent can write a script or run a snippet directly. The code
//! does what the shell commands that do the same would do. So what matters
//! to a guard is which files it deletes, writes, reads and moves, and what it
//! runs.
//!
//! This crate reads Python, JavaScript (Node, Bun and Deno), Ruby and Perl
//! with their own tree-sitter grammars. Ruby and Perl are behind its `ruby`
//! and `perl` features, on by default. It answers two questions of a piece
//! of code:
//!
//! - **What is it certain to do?** [`read`] gives the [`Act`]s the code
//!   makes, in the order it makes them. An act is a delete, a write, a read,
//!   a move, a program started or an environment changed, each with the
//!   paths it names. What the reader cannot follow comes out as an
//!   [`Act::Unread`], never left out. So do the other acts of code it does
//!   not run as written: a call it has no row for, code loaded from the
//!   network.
//! - **Does it understand the code?** [`understand`] holds the code to a strict
//!   allow-list. The list allows a few plain statements whose every call, name
//!   and import is on a short list that only computes. Code outside it is
//!   [`Understanding::NotUnderstood`]. A caller must not take "no acts" for
//!   "does nothing" for such code. The acts are kept whatever the code looks
//!   like; only code that is understood makes finding none safe.
//!
//! The reader judges nothing. Whether a delete of a path is risky is the
//! caller's to say. The caller turns an act into what it already judges. A
//! delete is `rm -rf PATH`, a write is a write to that path, and a command line
//! is a script a shell reads.
//!
//! It does no I/O and reads no environment. A path is the text the code
//! gives, never what is on disk, and the same code gives the same answer on
//! every machine. Code it cannot read is not understood, never understood by
//! default. Nothing it is given makes it panic or run past its limits (see
//! [`MAX_DEPTH`], [`MAX_TREE_DEPTH`] and [`MAX_LEN`]).
//!
//! ```
//! use milo_guards_code::{read, understand, Act, Arg, Language, Understanding};
//!
//! // A snippet that computes is understood, and does nothing to a file.
//! let code = "print(1 + 1)";
//! assert!(read(Language::Python, code).acts.is_empty());
//! assert_eq!(
//!     understand(Language::Python, code),
//!     Understanding::Understood { imports: true },
//! );
//!
//! // A delete is an act with the path it names, kept whatever the code is.
//! let code = "import shutil\nshutil.rmtree('/home/me')";
//! let reading = read(Language::Python, code);
//! assert!(matches!(&reading.acts[..], [Act::Remove(Arg::Known(path))] if path == "/home/me"));
//! assert_eq!(understand(Language::Python, code), Understanding::NotUnderstood);
//!
//! // A dynamic name is an argument it does not know.
//! let reading = read(Language::JavaScript, "require('fs').rmSync(process.argv[1])");
//! assert!(matches!(&reading.acts[..], [Act::Remove(Arg::Unknown(_))]));
//! ```

mod act_sink;
mod arg;
mod argument_words;
mod constants;
mod file_ops;
mod javascript;
mod literals;
mod node_kinds;
mod parse_budget;
#[cfg(feature = "perl")]
mod perl;
mod pre_parse_scan;
mod python;
mod read_whole;
mod reader;
mod resolved_names;
#[cfg(feature = "ruby")]
mod ruby;
#[cfg(any(feature = "ruby", feature = "perl"))]
mod ruby_perl_shared;
mod source;
#[cfg(feature = "__testing")]
#[doc(hidden)]
pub mod testing;

pub(crate) use self::argument_words::argument_lists;
pub(crate) use self::constants::{Collapsed, Constants, Expansion, Holds, MAX_ROUNDS, MAX_STRING};
pub(crate) use self::literals::{
    data_url, environment, foreign_module, join, judged_variable, kill, loads, mark_environment,
    mode, writes,
};
pub use self::literals::{is_data_url, is_foreign_module};
use self::read_whole::ReadWhole;
pub(crate) use self::reader::reader;
pub(crate) use self::source::{named_path, path, read_path, shorten, walk, Ancestor, Parts};
pub use arg::Arg;
pub use parse_budget::{Budget, MAX_DEPTH, MAX_LEN, MAX_TREE_DEPTH};

/// The languages whose code is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// Python, as the reference interpreter reads it.
    Python,
    /// JavaScript, as Node, Bun and Deno read it.
    JavaScript,
    /// Ruby, as the reference interpreter (`CRuby`) reads it.
    ///
    /// Read only with the crate's `ruby` feature (on by default): without it,
    /// Ruby code is not read (an [`Act::Unread`] alone, not understood, not
    /// taken to parse).
    Ruby,
    /// Perl, as `perl` 5 reads it.
    ///
    /// Read only with the crate's `perl` feature (on by default): without it,
    /// Perl code is not read (an [`Act::Unread`] alone, not understood, not
    /// taken to parse). With it, the acts it is certain to do are found; it is
    /// not understood yet.
    Perl,
}

/// What reading code found, in the order the code gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Removes a file or a whole tree, as `rm -rf PATH` does.
    Remove(Arg),
    /// Writes into a file, makes one, or truncates it.
    Write(Arg),
    /// Reads a file: `open(path)`, `readFileSync(path)`, or the source of a
    /// copy.
    ///
    /// It is judged as `cat PATH` is, so a key it names is a read of one.
    Read(Arg),
    /// Reads a folder and everything under it (`TarFile.add`, the folder
    /// `shutil.make_archive` packs).
    ///
    /// It is judged as `grep -r` is. So a folder that holds a key, or the home
    /// directory, is a read of one.
    ReadTree(Arg),
    /// A path handed to a call the reader does not know.
    ///
    /// The call may read it, write it or delete it, so the caller cannot take
    /// the code for understood. A path that is a key is the exception: it is
    /// judged as `cat PATH` is.
    Opaque(Arg),
    /// `mv FROM TO`.
    Move {
        /// What moves.
        from: Arg,
        /// Where it goes.
        to: Arg,
    },
    /// `ln TARGET LINK`.
    Link {
        /// What the link points to.
        target: Arg,
        /// The link itself.
        link: Arg,
    },
    /// `chmod MODE PATH`; `mode` is in octal where the code gives a number.
    Chmod {
        /// The path whose permissions change.
        path: Arg,
        /// The mode it is given.
        mode: Arg,
    },
    /// `chown OWNER PATH`.
    Chown(Arg),
    /// The process moves to another directory: the paths after it are read
    /// from there.
    Chdir(Arg),
    /// What a call that starts a program does, run from its `cwd` option's
    /// folder.
    ///
    /// It is judged as if the code had moved there first, and back after.
    In(Arg, Vec<Act>),
    /// A command line a shell runs: `os.system`, `child_process.exec`.
    Script(Arg),
    /// A program and its arguments, run without a shell: the program first.
    Program(Vec<Arg>),
    /// Code the code runs from a literal (`exec("…")`), to be read in its own
    /// language.
    Code(Language, String),
    /// Something the reader cannot follow, as a short piece of the code.
    Unread(String),
    /// Code loaded from the network (`import … from 'https://…'`).
    ///
    /// It is downloaded and run, and not read.
    Downloaded(String),
    /// Code loaded from a file outside the workspace.
    ///
    /// Examples are `require('/tmp/x.js')` and `fork('../x.js')`. It is not the
    /// workspace's own and is not read.
    Loads(String),
    /// A write to the environment of the process itself.
    ///
    /// Examples are `os.environ[...] =`, `os.putenv` and `process.env.X =`. A
    /// program the code starts after it is given the variable.
    Environment,
    /// What a call that starts a program does, given an environment the code
    /// sets.
    ///
    /// The environment may hold a variable that loads code (`PYTHONPATH`,
    /// `NODE_OPTIONS`). So the caller cannot take the program for the one it
    /// reads.
    Started(Vec<Act>),
}

/// Everything one piece of code does.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// What the code does, in the order it does it.
    pub acts: Vec<Act>,
    /// Whether the code nests too deeply to read in full.
    pub deep: bool,
}

impl Reading {
    fn unread(&mut self, code: &str) {
        self.acts.push(Act::Unread(shorten(code)));
    }
}

/// Returns what `ask` answers of `code`, and what its parse did.
///
/// It is given a budget of its own.
fn counted<T>(code: &str, ask: impl FnOnce(&Budget) -> T) -> (T, parse_budget::Spent) {
    let budget = Budget::new(code.len());
    let answer = ask(&budget);
    (answer, budget.spent())
}

/// Reads `code` in `language`: what it does to files and what it runs.
///
/// What the reader finds is kept wherever the code comes from and however it
/// is written. That it found nothing says nothing of whether the code does
/// nothing (see [`understand`]).
///
/// Code with a syntax error is not read through: the reading is an
/// [`Act::Unread`] alone, since the interpreter raises before it runs a
/// thing. So is code the reader stops on, past the work its [`Budget`]
/// allows. Each call makes a budget of its own and parses the code again. A
/// caller that asks more than one question of the same code asks them
/// through one [`Budget`].
#[must_use]
pub fn read(language: Language, code: &str) -> Reading {
    read_counted(language, code).0
}

/// Returns the same as [`read`], with what its parses did.
pub(crate) fn read_counted(language: Language, code: &str) -> (Reading, parse_budget::Spent) {
    counted(code, |budget| budget.read(language, code))
}

impl Budget {
    /// Reads `code` in `language` as [`read`] does, within what is left of this budget.
    #[must_use]
    pub fn read(&self, language: Language, code: &str) -> Reading {
        let mut reading = reader(language).read(code, self);
        reading.acts = mark_environment(std::mem::take(&mut reading.acts));
        reading
    }

    /// Says whether `code` is understood, as [`understand`] does, within this budget.
    ///
    /// Code whose reading is stopped is not understood.
    #[must_use]
    pub fn understand(&self, language: Language, code: &str) -> Understanding {
        self.understanding(read_whole::reads_whole(language, code, self))
    }

    /// Says whether Python 2 `code` is understood, within what is left of this budget.
    ///
    /// It answers as [`understand_python2`] does.
    #[must_use]
    pub fn understand_python2(&self, code: &str) -> Understanding {
        self.understanding(read_whole::reads_whole_python2(code, self))
    }

    /// Returns the answer of `understand` for code read as `whole`.
    ///
    /// Code is not understood once a reading within this budget was stopped.
    fn understanding(&self, whole: ReadWhole) -> Understanding {
        if self.is_spent() {
            return Understanding::NotUnderstood;
        }
        match whole {
            ReadWhole::NotWhole => Understanding::NotUnderstood,
            ReadWhole::Whole => Understanding::Understood { imports: false },
            ReadWhole::WholeWithImports => Understanding::Understood { imports: true },
        }
    }

    /// Says whether `code` in `language` parses whole, within what is left of this budget.
    ///
    /// It answers as [`parses`] does.
    #[must_use]
    pub fn parses(&self, language: Language, code: &str) -> bool {
        reader(language).parses(code, self)
    }

    /// Answers [`gives_input`] within what is left of this budget.
    #[must_use]
    pub fn gives_input(&self, language: Language, code: &str) -> bool {
        reader(language).gives_input(code, self)
    }

    /// Answers [`gives_shell_a_list`] within what is left of this budget.
    #[must_use]
    pub fn gives_shell_a_list(&self, language: Language, code: &str) -> bool {
        reader(language).gives_shell_a_list(code, self)
    }
}

/// Whether `code` in `language` parses whole.
///
/// It does when its grammar reads it with no error, as [`read`] reads it.
/// Python is read with its line ends as the interpreter reads them.
/// JavaScript is read with a hashbang line ended where the language ends it.
///
/// Code that does not parse is not read through its error: [`read`] gives an
/// [`Act::Unread`] alone. A caller asks this to tell such code from code that
/// parses but is not followed. Code whose parse is stopped, past the work the
/// grammar may do for it, is not said to parse either. It is code not read.
/// [`Budget`] and the crate's design page say what that work is.
#[must_use]
pub fn parses(language: Language, code: &str) -> bool {
    parses_counted(language, code).0
}

/// Returns why the reader does not parse `code` in `language` at all, in words.
///
/// The reader refuses code the grammar reads otherwise than the language
/// does, or code past what the grammar's scanner keeps. Examples are a
/// heredoc's word it cannot hold, an embedded document it ends elsewhere, an
/// escape the language reads longer, and more literals and heredocs than it
/// holds (Ruby). In
/// JavaScript and Ruby it also refuses a space or blank past ASCII where the
/// grammar's scanner may ask the host's C library about it. The same goes for a
/// character past ASCII where the scanner asks whether it is a letter or a
/// digit. The libraries class these characters differently. Code that is
/// stopped for the work its parse would take, or that nests too deeply, has
/// none, and is told by [`Budget`] being spent.
#[must_use]
pub fn refusal(language: Language, code: &str) -> Option<&'static str> {
    reader(language).refusal(code)
}

/// Returns the same as [`parses`], with what its parse did.
pub(crate) fn parses_counted(language: Language, code: &str) -> (bool, parse_budget::Spent) {
    counted(code, |budget| budget.parses(language, code))
}

/// Whether `code` may hand a program it starts something on its input.
///
/// The code is in `language`.
///
/// [`read`] does not give that input with the program. In Python it is any
/// of:
///
/// - a keyword argument `input` or `stdin` (`subprocess.run(['sh'],
///   input=b'…')`);
/// - a `communicate` or `stdin` member;
/// - a `popen` given more than its command (`os.popen('sh', 'w')`);
/// - a `['stdin']` subscript.
///
/// In JavaScript it is any of:
///
/// - an option `input`, `stdin` or `stdio` (`execSync('sh', { input: '…'
///   })`);
/// - a `stdin` member or subscript (`child.stdin.write(…)`, `c['stdin']`);
/// - a `stdin` taken apart (`const { stdin: s } = spawn(…)`).
///
/// It is read loosely, by name, on any call. A caller asks it of code that
/// starts a program. It takes a yes for "the program may be given input the
/// line does not show". Code that does not parse may give input, and so may
/// code whose parse is stopped.
#[must_use]
pub fn gives_input(language: Language, code: &str) -> bool {
    gives_input_counted(language, code).0
}

/// Returns the same as [`gives_input`], with what its parse did.
pub(crate) fn gives_input_counted(language: Language, code: &str) -> (bool, parse_budget::Spent) {
    counted(code, |budget| budget.gives_input(language, code))
}

/// Whether `code` in `language` may hand a shell a list of words.
///
/// It answers "may": yes wherever the reader cannot tell that no shell is given
/// one.
///
/// - Python: a call whose first argument, or `args=`, is a list or a tuple.
///   The call is given `shell=` with anything but `False`
///   (`subprocess.run(['del', 'x'], shell=True)`). Or it is given arguments
///   that may carry it: a `**` mapping, a `*` list, or positional arguments
///   past the list (`Popen(args, bufsize, …, shell)`).
/// - JavaScript: a call given an array of words, and options that may hold
///   `shell: true`. Those are options that are not an object written out
///   without a spread: a name, a call, `{ ...o }`. Any call with a spread
///   among its arguments counts too. An object written out with
///   `shell: true` is read where the call is read: the words are joined
///   into the script [`read`] gives.
///
/// On POSIX a shell given a list runs the first word as the line and the rest
/// as its arguments. [`read`] gives that as an [`Act::Script`] of the first
/// word. On Windows the words are joined into the line, which no act gives. So
/// a caller that writes a line for a Windows shell asks this. Code that does
/// not parse may, and so may code whose parse is stopped.
#[must_use]
pub fn gives_shell_a_list(language: Language, code: &str) -> bool {
    gives_shell_a_list_counted(language, code).0
}

/// Returns the same as [`gives_shell_a_list`], with what its parse did.
pub(crate) fn gives_shell_a_list_counted(
    language: Language,
    code: &str,
) -> (bool, parse_budget::Spent) {
    counted(code, |budget| budget.gives_shell_a_list(language, code))
}

/// Whether the code is read whole (see [`understand`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Understanding {
    /// Something in the code is outside the allow-list.
    ///
    /// The code does not parse, holds no statement, or has a function, a loop,
    /// a call or an import the reader has no row for.
    NotUnderstood,
    /// The code is a few plain statements that compute.
    ///
    /// Its only acts are the ones [`read`] gives.
    Understood {
        /// Whether the code may load a module from the folder it runs in.
        ///
        /// A module is looked for in that folder first. All Python code may
        /// load one, with or without an `import`: an uncaught exception imports
        /// `traceback`. So it is understood only when that folder is the
        /// caller's own. JavaScript that is understood has no import at all.
        imports: bool,
    },
}

/// Whether `code` is read whole: nothing in it is outside the allow-list.
///
/// The code is held to a strict subset, for Python, JavaScript and Ruby alike.
/// Ruby is held to more. Perl's lexer reads a `/`, a `<` or a `{` by what comes
/// before it, so Perl is held to a smaller subset read from the text. The
/// crate's design page has the detail. The subset:
///
/// - it parses, and holds at least one statement;
/// - its statements are expression statements, assignments to a plain name
///   and `if`/`else`, so the code runs straight through;
/// - its calls are on a short list that only computes: `print`, `len`,
///   `str`, `time.time`, `console.log`, `Math.max`, the methods of a string
///   or a list. In Python `open` is allowed too; the reader judges it by its
///   path and mode;
/// - its imports are modules built into the interpreter binary, which no
///   file in the folder the code runs in can stand in for. In Python 3 they
///   are `sys`, `errno`, `itertools` and `time`. In Python 2 they are `sys`
///   and `errno` alone (see [`understand_python2`]). In JavaScript it has no
///   import, `require` or `eval`;
/// - it names nothing that is not a name it set, a call on the list or a
///   module on the list that it imported, and sets none of those;
/// - it reaches into nothing: no attribute that starts with an underscore,
///   and in JavaScript no member other than `length` and the methods on the
///   list.
///
/// The list is an allow-list of what the grammar may hold, never a list of what
/// is known to be dangerous. Code with anything else in it is
/// [`Understanding::NotUnderstood`], whatever [`read`] found in it, because the
/// reader has no row for what it does.
#[must_use]
pub fn understand(language: Language, code: &str) -> Understanding {
    understand_counted(language, code).0
}

/// Returns the same as [`understand`], with what its parse did.
pub(crate) fn understand_counted(
    language: Language,
    code: &str,
) -> (Understanding, parse_budget::Spent) {
    counted(code, |budget| budget.understand(language, code))
}

/// Whether `code` that Python 2 runs is read whole.
///
/// It is the same subset as [`understand`] for [`Language::Python`], but with
/// only `sys` and `errno` to import. In Python 2, `time` and `itertools`
/// are shared files of its `lib-dynload`. The import path reaches them after
/// the folder the code runs in. There `builtins` is no built-in module (it
/// is `__builtin__`). So a file of one of those names in the folder would
/// run.
#[must_use]
pub fn understand_python2(code: &str) -> Understanding {
    Budget::new(code.len()).understand_python2(code)
}

/// Whether Python may decode `code` by its coding declaration to other text.
///
/// Python honours the declaration when it reads the code as bytes. It reads
/// bytes from its input, or from the bytes literal given to `exec`, `eval` or
/// `compile`. The reader always reads the text as UTF-8. UTF-8 itself, and the
/// ASCII-compatible encodings for a text that is all ASCII, read the same. Such
/// code is not read: a caller that hands Python code its input does not take it
/// for understood.
#[must_use]
pub fn declares_other_encoding(code: &str) -> bool {
    python::declares_other_encoding(code)
}

/// The README's example, compiled and run with the doctests.
///
/// So the example cannot drift from the code. Only rustdoc's doctest pass reads
/// the file, so building this crate never needs the README.
#[cfg(doctest)]
#[allow(
    clippy::disallowed_macros,
    reason = "the README include is read by rustdoc's doctest pass only"
)]
#[doc = include_str!("../README.md")]
mod readme {}
