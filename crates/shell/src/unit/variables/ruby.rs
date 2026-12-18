//! The variables Ruby, Perl, the JVM and version managers load code through.
//!
//! These are read for every program, so a line notes only so many of their
//! values. The limits on that are here too.

use crate::programs::zip_env_options::Names;
use crate::unit::Arg;

/// Whether the variable `name` is one Ruby's tools read for every program.
///
/// They read it whatever the program is. Examples are a loader,
/// `BUNDLE_GEMFILE` and `LOCATION`.
pub(crate) fn matters_to_ruby(name: &str) -> bool {
    ruby_loader(name, Names::Folded).is_some()
        || name.eq_ignore_ascii_case("BUNDLE_GEMFILE")
        || name.eq_ignore_ascii_case("LOCATION")
}

/// Returns how a machine compares the names of variables.
///
/// On Windows (`windows`) it compares them in any case, and elsewhere as
/// written.
pub(crate) fn names_on(windows: bool) -> Names {
    if windows {
        Names::Folded
    } else {
        Names::Exact
    }
}

/// Returns the loader that `name` is, if it is a variable that loads code.
///
/// Ruby, its tools or Perl load code through such a variable.
///
/// - `RUBYOPT` and `RAKEOPT` hold options; `-r` loads a file first.
/// - `RUBYLIB`, `GEM_HOME`, `GEM_PATH`, `BUNDLE_PATH`, `BUNDLE_APP_CONFIG` and
///   `BUNDLE_SETTINGS` tell where required code is.
/// - Perl's `PERL5OPT` holds options; `-M` loads a module first.
/// - `PERL5DB` is the code Perl's debugger runs.
/// - `PERL5LIB` and `PERLLIB` are the folders Perl looks for modules in.
///
/// A version manager's variable gives [`VERSION_MANAGER`]. The name matches as
/// `names` says: in any case, as a Windows shell or machine reads it, or as
/// written.
pub(crate) fn ruby_loader(name: &str, names: Names) -> Option<&'static str> {
    RUBY_LOADERS
        .into_iter()
        .find(|loader| {
            if names == Names::Folded {
                loader.eq_ignore_ascii_case(name)
            } else {
                *loader == name
            }
        })
        .or_else(|| version_manager(name, names).then_some(VERSION_MANAGER))
}

/// What [`ruby_loader`] says of a variable a version manager reads.
pub(crate) const VERSION_MANAGER: &str = "VERSION_MANAGER";

/// Whether `name` is a variable a version manager reads.
///
/// The variables pick the interpreter its shims run, the folders it looks in
/// and the hooks it runs. The managers are `rbenv`, `pyenv`, `nodenv`, `goenv`,
/// `asdf` and `mise`, each by the prefix its variables share. `SDKMAN_DIR`,
/// `SDKMAN_CANDIDATES_DIR` and `NVM_DIR` count too.
///
/// A program on the `PATH` may be a shim that runs what the variables name. So
/// they are read for every program, as Ruby's loaders are.
fn version_manager(name: &str, names: Names) -> bool {
    const PREFIXES: [&str; 6] = ["RBENV_", "PYENV_", "NODENV_", "GOENV_", "ASDF_", "MISE_"];
    const NAMES: [&str; 3] = ["SDKMAN_DIR", "SDKMAN_CANDIDATES_DIR", "NVM_DIR"];
    let starts = |prefix: &str| {
        name.get(..prefix.len()).is_some_and(|head| {
            if names == Names::Folded {
                head.eq_ignore_ascii_case(prefix)
            } else {
                head == prefix
            }
        })
    };
    PREFIXES.iter().any(|prefix| starts(prefix))
        || NAMES.iter().any(|full| {
            if names == Names::Folded {
                full.eq_ignore_ascii_case(name)
            } else {
                *full == name
            }
        })
}

/// Returns the default folder, under the home folder, of a version manager's programs.
///
/// The version manager is the one of the variable `name`.
///
/// A variable that names this folder changes nothing: the manager is there
/// without it.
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

/// Whether the version manager's variable `name` names a folder only the line's
/// own shell reads.
///
/// The shell sources its scripts (`. "$NVM_DIR/nvm.sh"`) or runs its shell
/// function (`nvm`, `sdk`). No program reads it. These are `NVM_DIR` and the
/// folders of `sdkman`. They are judged only for the programs that read them
/// ([`manager_reads`]).
pub(crate) fn manager_sources(name: &str) -> bool {
    ["NVM_DIR", "SDKMAN_DIR", "SDKMAN_CANDIDATES_DIR"]
        .iter()
        .any(|sourced| sourced.eq_ignore_ascii_case(name))
}

/// Whether the program `key` reads the variable `name` of [`manager_sources`].
///
/// `.` and `source` read the scripts of its folder. The shell function `nvm`
/// reads `NVM_DIR`. The shell function `sdk` reads `SDKMAN_DIR` and the
/// candidates' folder.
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

/// The most values of Ruby's variables a line notes one by one.
///
/// Ruby's variables are those Ruby loads code through, with `BUNDLE_GEMFILE`
/// and `LOCATION`. Each value is read for every command after it, so these
/// limits bound the work:
///
/// - [`MOST_RUBY_BYTES`]: the most bytes the values hold together;
/// - [`MOST_RUBY_PARTS`]: the most parts one value holds: the paths of a list,
///   or the words and list parts of options;
/// - [`MOST_RUBY_PARTS_IN_ALL`]: the most parts all of them hold;
/// - [`MOST_RUBY_PROJECTS`]: the most that are a project's file
///   (`BUNDLE_GEMFILE`, `RUBYGEMS_GEMDEPS`, `LOCATION`), which a unit judges
///   once each.
///
/// The names in another case have lower limits ([`MOST_OTHER_VALUES`],
/// [`MOST_OTHER_BYTES`]).
pub(in crate::unit) const MOST_RUBY_VALUES: usize = 12;

/// The most bytes the noted values of Ruby's variables hold together (see
/// [`MOST_RUBY_VALUES`]).
pub(in crate::unit) const MOST_RUBY_BYTES: usize = 512;

/// The most parts one noted value of Ruby's variables holds (see
/// [`MOST_RUBY_VALUES`]).
pub(in crate::unit) const MOST_RUBY_PARTS: usize = 16;

/// The most parts all the noted values of Ruby's variables hold (see
/// [`MOST_RUBY_VALUES`]).
pub(in crate::unit) const MOST_RUBY_PARTS_IN_ALL: usize = 32;

/// The most noted values of Ruby's variables that are a project's file (see
/// [`MOST_RUBY_VALUES`]).
pub(in crate::unit) const MOST_RUBY_PROJECTS: usize = 8;

/// The most values of Ruby's variables noted one by one, for other-case names.
///
/// These are names in another case (see [`MOST_RUBY_VALUES`]).
pub(in crate::unit) const MOST_OTHER_VALUES: usize = 4;

/// The most bytes those values hold together (see [`MOST_OTHER_VALUES`]).
pub(in crate::unit) const MOST_OTHER_BYTES: usize = 256;

/// The most values of one variable an append (`NAME+=x`) is joined to: the
/// newest ones.
///
/// If the line gave the variable more, the append is joined to these, and is
/// also dynamic.
pub(in crate::unit) const MOST_JOINED: usize = 8;

/// A value of a variable Ruby loads code through, with its name.
pub(in crate::unit) type RubyValue = (String, Arg);

/// How many values a line gave in a loop or a trap are looked through.
///
/// They are looked through for the ones Ruby loads code through. Past it, a
/// value is dynamic.
pub(in crate::unit) const MOST_LOOKED_AT: usize = 256;

/// How many distinct values the grants of a line are looked through for.
///
/// The grants are those of its loops, traps and actions that run later. Past
/// this, a grant is given a dynamic value.
pub(in crate::unit) const MOST_GRANTED: usize = 32;

/// How many values of any variable an append may look through.
///
/// That many are allowed for each value the line noted before it.
///
/// The append looks for the values its own variable holds. This credit keeps a
/// line of appends linear: no append looks back through every value of the
/// line. An append looks back to the newest value its variable surely holds.
/// Only a line that gave it none, or the same few values over and over, goes
/// further. Past the credit, there may be more values than it joins.
pub(in crate::unit) const SCANNED_PER_VALUE: usize = 64;

/// Returns how many parts of the value `text` of the variable `name` the readers judge.
///
/// For options (`RUBYOPT` and the like), those are its words and the parts of
/// each list in them (`-Ia:b`). For a list of paths, they are its paths. A list
/// splits at `;` or at `:`, and the larger count is taken. A drive's colon
/// makes one part too many, which only errs to count.
pub(in crate::unit) fn ruby_parts(name: &str, text: &str) -> usize {
    let lists = text.matches(';').count().max(text.matches(':').count());
    match ruby_loader(name, Names::Folded) {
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

/// Whether the options of `loader` hold file patterns, whose brace groups
/// expand to paths.
///
/// Those are rspec's and rubocop's, and rake's test task's, which hands them to
/// rspec's reader.
fn reads_patterns(loader: &str) -> bool {
    matches!(
        loader,
        "SPEC_OPTS" | "RUBOCOP_OPTS" | "TESTOPTS" | "TESTOPT" | "TEST_OPTS" | "TEST_OPT"
    )
}

/// Whether `source` writes the folder the line is in.
///
/// Examples: `$PWD`, `${PWD}`, `~+`, `$(pwd)`, and cmd's `%CD%`, with any
/// carets cmd takes off among it.
pub(in crate::unit) fn writes_folder(source: &str) -> bool {
    let lower = source.to_ascii_lowercase().replace('^', "");
    ["$pwd", "${pwd}", "~+", "$(pwd)", "`pwd`", "%cd%"]
        .iter()
        .any(|folder| lower.contains(folder))
}

/// Whether `name` is one Ruby's tools read, as it is spelled on every machine.
pub(in crate::unit) fn is_ruby_name(name: &str) -> bool {
    ruby_loader(name, Names::Exact).is_some() || name == "BUNDLE_GEMFILE" || name == "LOCATION"
}

/// Whether `loader`, an answer of [`ruby_loader`], holds a list of options.
///
/// It does not hold a path or a list of folders. A word of its options may load
/// code.
pub(crate) fn is_option_loader(loader: &str) -> bool {
    OPTION_LOADERS.contains(&loader)
}

/// The loaders of [`RUBY_LOADERS`] that hold options, or code for `PERL5DB`.
///
/// - Perl's, Ruby's, `JRuby`'s, `TruffleRuby`'s and rake's;
/// - the ones rspec and rake's test task hand a test run (`SPEC_OPTS`,
///   `TESTOPTS`);
/// - the one rubocop reads as more arguments (`RUBOCOP_OPTS`);
/// - the JVM's: `JAVA_TOOL_OPTIONS` of every JVM, `JDK_JAVA_OPTIONS` of `java`,
///   and `JAVA_OPTS` of the scripts that start one, `JRuby`'s among them.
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
