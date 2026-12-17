//! The variables Ruby, Perl, the JVM and version managers load code through.
//!
//! These are read for every program, so a line notes only so many of their
//! values. The limits on that are here too.

use crate::unit::Arg;

/// Whether the variable `name` is one Ruby's tools read for every program,
/// whatever it is: a loader, `BUNDLE_GEMFILE` or `LOCATION`.
pub(crate) fn matters_to_ruby(name: &str) -> bool {
    ruby_loader(name, true).is_some()
        || name.eq_ignore_ascii_case("BUNDLE_GEMFILE")
        || name.eq_ignore_ascii_case("LOCATION")
}

/// The variables Ruby and its tools, and Perl, load code through: `RUBYOPT`
/// and `RAKEOPT` hold options (`-r` loads a file first), `RUBYLIB`,
/// `GEM_HOME`, `GEM_PATH`, `BUNDLE_PATH`, `BUNDLE_APP_CONFIG` and
/// `BUNDLE_SETTINGS` say where the code it requires is; Perl's `PERL5OPT` is
/// options (`-M` loads a module first), `PERL5DB` the code the debugger runs,
/// `PERL5LIB` and `PERLLIB` the folders it looks for modules in. The name is matched in any case where
/// `any_case` (a Windows shell, or a Windows machine, reads the names of
/// variables so), and as written otherwise.
pub(crate) fn ruby_loader(name: &str, any_case: bool) -> Option<&'static str> {
    RUBY_LOADERS
        .into_iter()
        .find(|loader| {
            if any_case {
                loader.eq_ignore_ascii_case(name)
            } else {
                *loader == name
            }
        })
        .or_else(|| version_manager(name, any_case).then_some(VERSION_MANAGER))
}

/// What [`ruby_loader`] says of a variable a version manager reads.
pub(crate) const VERSION_MANAGER: &str = "VERSION_MANAGER";

/// Whether `name` is a variable a version manager reads to pick the
/// interpreter its shims run, the folders it looks in and the hooks it runs:
/// those of `rbenv`, `pyenv`, `nodenv`, `goenv`, `asdf` and `mise`, each
/// with the prefix its variables share, and `SDKMAN_DIR` and `NVM_DIR`. A
/// program on the `PATH` may be one of their shims, which runs what the
/// variables name, so they are read as the variables Ruby loads code through
/// are: for every program.
fn version_manager(name: &str, any_case: bool) -> bool {
    const PREFIXES: [&str; 6] = ["RBENV_", "PYENV_", "NODENV_", "GOENV_", "ASDF_", "MISE_"];
    const NAMES: [&str; 3] = ["SDKMAN_DIR", "SDKMAN_CANDIDATES_DIR", "NVM_DIR"];
    let starts = |prefix: &str| {
        name.get(..prefix.len()).is_some_and(|head| {
            if any_case {
                head.eq_ignore_ascii_case(prefix)
            } else {
                head == prefix
            }
        })
    };
    PREFIXES.iter().any(|prefix| starts(prefix))
        || NAMES.iter().any(|full| {
            if any_case {
                full.eq_ignore_ascii_case(name)
            } else {
                *full == name
            }
        })
}

/// The folder the version manager whose variable `name` is keeps its
/// programs in by default, as a path under the home folder: a variable that
/// names it names where the manager already is, as the one it is without the
/// variable.
pub(crate) fn manager_home(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_uppercase();
    [
        ("RBENV_", "~/.rbenv"),
        ("PYENV_", "~/.pyenv"),
        ("NODENV_", "~/.nodenv"),
        ("GOENV_", "~/.goenv"),
        ("ASDF_", "~/.asdf"),
        ("MISE_", "~/.local/share/mise"),
        ("SDKMAN_", "~/.sdkman"),
        ("NVM_DIR", "~/.nvm"),
    ]
    .into_iter()
    .find(|(prefix, _)| name.starts_with(prefix))
    .map(|(_, home)| home)
}

/// Whether the variable `name` of a version manager names a folder whose
/// scripts a line sources (`. "$NVM_DIR/nvm.sh"`) or whose shell function runs
/// (`nvm`, `sdk`) and no program reads it: `NVM_DIR` and the folders of
/// `sdkman`. It is judged for the programs that read it ([`manager_reads`]),
/// not for every program.
pub(crate) fn manager_sources(name: &str) -> bool {
    ["NVM_DIR", "SDKMAN_DIR", "SDKMAN_CANDIDATES_DIR"]
        .iter()
        .any(|sourced| sourced.eq_ignore_ascii_case(name))
}

/// Whether the program `key` reads the variable `name` of [`manager_sources`]:
/// the scripts of its folder are the ones `.` and `source` read, and the shell
/// functions `nvm` (`NVM_DIR`) and `sdk` (`SDKMAN_DIR` and the candidates'
/// folder) read the folder to run what it holds.
pub(crate) fn manager_reads(name: &str, key: &str) -> bool {
    match key {
        "source" | "." => true,
        "nvm" => name.eq_ignore_ascii_case("NVM_DIR"),
        "sdk" => name
            .get(..7)
            .is_some_and(|head| head.eq_ignore_ascii_case("SDKMAN_")),
        _ => false,
    }
}

/// The most values of the variables Ruby loads code through (and of
/// `BUNDLE_GEMFILE` and `LOCATION`) a line notes one by one, the most bytes
/// they hold together, the most parts (of a list of paths, or words and list
/// parts of options) one holds and all of them hold, and the most of those
/// that are a project's file
/// (`BUNDLE_GEMFILE`, `RUBYGEMS_GEMDEPS`, `LOCATION`), which a unit judges
/// once each: each is read for every command after it. The names in another
/// case have fewer.
pub(in crate::unit) const MOST_RUBY_VALUES: usize = 12;

pub(in crate::unit) const MOST_RUBY_BYTES: usize = 512;

pub(in crate::unit) const MOST_RUBY_PARTS: usize = 16;

pub(in crate::unit) const MOST_RUBY_PARTS_IN_ALL: usize = 32;

pub(in crate::unit) const MOST_RUBY_PROJECTS: usize = 8;

pub(in crate::unit) const MOST_OTHER_VALUES: usize = 4;

pub(in crate::unit) const MOST_OTHER_BYTES: usize = 256;

/// The most values of one variable an append (`NAME+=x`) is joined to: the
/// newest ones; a variable the line gave more is joined to those and the
/// append is also only known when it runs.
pub(in crate::unit) const MOST_JOINED: usize = 8;

/// A value of a variable Ruby loads code through, with its name.
pub(in crate::unit) type RubyValue = (String, Arg);

/// How many of the values a line gave in a loop or a trap are looked through
/// for those Ruby loads code through; past it, one is only known when it runs.
pub(in crate::unit) const MOST_LOOKED_AT: usize = 256;

/// How many distinct values the grants of a line (those of its loops, traps
/// and actions that run later) are looked through for; past it, a grant is
/// given a value only known when it runs.
pub(in crate::unit) const MOST_GRANTED: usize = 32;

/// How many values of any variable an append may look through, for each value
/// the line noted before it, to find the ones its variable holds: a line of
/// appends does not look back through every value of the line at each, so the
/// work is linear in the line. An append looks back to the newest value its
/// variable surely holds, so only a line that gave it none (or the same few
/// values over and over, past the credit) goes back further; past the credit,
/// there may be more than it joins.
pub(in crate::unit) const SCANNED_PER_VALUE: usize = 64;

/// The parts the readers judge of the value `text` of the variable `name`:
/// the words of the options of `RUBYOPT` and the like, and the parts of each
/// list they hold (`-Ia:b`), and the parts of a list of paths. A list is
/// split at `;` or at `:`, so the larger count is taken: a drive's colon
/// makes more parts than there are, which only errs to count.
pub(in crate::unit) fn ruby_parts(name: &str, text: &str) -> usize {
    let lists = text.matches(';').count().max(text.matches(':').count());
    match ruby_loader(name, true) {
        Some(loader) if is_option_loader(loader) => {
            // The places a pattern of rspec's expands to (`-P 'a{b,c}'`) are
            // each judged for every command, as the words are.
            let places = if reads_patterns(loader) {
                crate::launch::pattern_places(text)
            } else {
                0
            };
            text.split_whitespace()
                .count()
                .saturating_add(lists)
                .saturating_add(places)
        }
        Some(_) => lists + 1,
        None => 0,
    }
}

/// Whether the options of the loader `loader` hold patterns of files (rspec's
/// and rubocop's, and rake's test task's, which hands them to rspec's
/// reader), whose brace groups are expanded to paths.
fn reads_patterns(loader: &str) -> bool {
    matches!(
        loader,
        "SPEC_OPTS" | "RUBOCOP_OPTS" | "TESTOPTS" | "TESTOPT" | "TEST_OPTS" | "TEST_OPT"
    )
}

/// Whether `source` writes the folder the line is in: `$PWD`, `${PWD}`, `~+`,
/// `$(pwd)`, cmd's `%CD%` (with the carets cmd takes off among it).
pub(in crate::unit) fn writes_folder(source: &str) -> bool {
    let lower = source.to_ascii_lowercase().replace('^', "");
    ["$pwd", "${pwd}", "~+", "$(pwd)", "`pwd`", "%cd%"]
        .iter()
        .any(|folder| lower.contains(folder))
}

/// Whether `name` is one Ruby's tools read, as it is spelled on every machine.
pub(in crate::unit) fn is_ruby_name(name: &str) -> bool {
    ruby_loader(name, false).is_some() || name == "BUNDLE_GEMFILE" || name == "LOCATION"
}

/// Whether the loader `loader` of [`ruby_loader`] holds a list of options
/// (a word of them may load code) and not one path or a list of folders.
pub(crate) fn is_option_loader(loader: &str) -> bool {
    OPTION_LOADERS.contains(&loader)
}

/// The loaders of [`RUBY_LOADERS`] that hold options (or, for `PERL5DB`, code):
/// Perl's, Ruby's, `JRuby`'s and
/// `TruffleRuby`'s, rake's, the ones rspec and rake's test task hand a test
/// run (`SPEC_OPTS`, `TESTOPTS`), the ones rubocop reads as more arguments
/// (`RUBOCOP_OPTS`), and the JVM's (`JAVA_TOOL_OPTIONS` of every
/// JVM, `JDK_JAVA_OPTIONS` of `java`, `JAVA_OPTS` of the scripts that start
/// one, `JRuby`'s among them).
const OPTION_LOADERS: [&str; 16] = [
    "PERL5OPT",
    "PERL5DB",
    "RUBYOPT",
    "JRUBY_OPTS",
    "TRUFFLERUBYOPT",
    "RAKEOPT",
    "SPEC_OPTS",
    "RUBOCOP_OPTS",
    "TESTOPTS",
    "TESTOPT",
    "TEST_OPTS",
    "TEST_OPT",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "JAVA_OPTS",
];

/// The names of [`ruby_loader`].
const RUBY_LOADERS: [&str; 37] = [
    "PERL5OPT",
    "PERL5DB",
    "PERL5LIB",
    "PERLLIB",
    "RUBYOPT",
    "JRUBY_OPTS",
    "TRUFFLERUBYOPT",
    "RAKEOPT",
    "SPEC_OPTS",
    "RUBOCOP_OPTS",
    "TESTOPTS",
    "TESTOPT",
    "TEST_OPTS",
    "TEST_OPT",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "JAVA_OPTS",
    "JAVACMD",
    "IRBRC",
    "PRYRC",
    "BUNDLE_USER_PLUGIN",
    "RAKE_SYSTEM",
    "RUBY_BUILD_DEFINITIONS",
    "TEST",
    "SPEC",
    "RUBYLIB",
    "GEM_HOME",
    "GEM_PATH",
    "BUNDLE_PATH",
    "BUNDLE_APP_CONFIG",
    "BUNDLE_SETTINGS",
    "RUBYPATH",
    "BUNDLE_USER_CONFIG",
    "BUNDLE_USER_HOME",
    "RUBYGEMS_GEMDEPS",
    "GEMRC",
];
