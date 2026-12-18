//! Reads `gem`, `bundle`, `rvm` and `rbenv`: the files and commands they read
//! or run.

use super::{after_options, packages, Launch, GEM_EXEC_VALUES};
use crate::located::Source;
use crate::unit::{Arg, InputReader, Unit};
use crate::Shell;

/// Reads `rvm-shell VERSION -c TEXT`, which runs TEXT in a shell.
///
/// The Ruby that the version picks comes first on `PATH`. The `-c` may stand in
/// a bundle of flags (`-lc`), as a shell reads it. Without one, it reads its
/// commands from its input, as the shell does.
pub(crate) fn rvm_shell(args: &[Arg]) -> Launch {
    let command = args.iter().position(|arg| {
        arg.known().is_some_and(|text| {
            text.strip_prefix('-')
                .is_some_and(|bundle| !bundle.starts_with('-') && bundle.contains('c'))
        })
    });
    match command.and_then(|at| args.get(at + 1)) {
        Some(text) => Launch::Script(Shell::Posix, text.clone(), Source::arg(text)),
        None if command.is_some() => Launch::Itself,
        None => Launch::Reads(InputReader::Shell),
    }
}

/// Returns the file `gem install -g` (`--file`) and `gem build` evaluate.
///
/// It is a list of gems that is Ruby, or a gemspec.
pub(super) fn gem_file(args: &[Arg]) -> Option<Arg> {
    // RubyGems' own `-C DIR` moves to DIR before the command runs.
    let mut moved = None;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("-C") => {
                moved = args.get(at + 1).cloned();
                at += 2;
            }
            Some(text) if text.starts_with("-C") => {
                moved = Some(Arg::Known(text[2..].to_string()));
                at += 1;
            }
            // The configuration file it reads, which takes its value.
            Some("--config-file") => at += 2,
            Some(text) if text.starts_with('-') => at += 1,
            _ => break,
        }
    }
    let file = gem_command_file(&args[at.min(args.len())..])?;
    let Some(dir) = moved else {
        return Some(file);
    };
    match (dir.known(), file.known()) {
        (Some(_), Some(text)) if text.starts_with(['/', '~']) => Some(file),
        (Some(dir), Some(text)) => {
            Some(Arg::Known(format!("{}/{text}", dir.trim_end_matches('/'))))
        }
        _ => Some(dir),
    }
}

/// Returns the files `gem`'s global `--config-file` names (`--config-file=FILE` too).
///
/// They are code the guard does not read, where they are not the workspace's
/// own.
pub(crate) fn gem_config_files(args: &[Arg]) -> Vec<Arg> {
    let mut found = Vec::new();
    let mut at = 0;
    // `gem` looks at every argument, to the `--`, wherever the command is.
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("--") => break,
            Some("--config-file") => {
                found.extend(args.get(at + 1).cloned());
                at += 2;
            }
            Some(text) if text.starts_with("--config-file=") => {
                found.push(Arg::Known(text["--config-file=".len()..].to_string()));
                at += 1;
            }
            _ => at += 1,
        }
    }
    found
}

/// Returns the file [`gem_file`] finds in the arguments from the command on.
pub(super) fn gem_command_file(args: &[Arg]) -> Option<Arg> {
    let (rest, word) = bundle_word(args, GEM_EXEC_VALUES);
    let word = word?;
    let at = rest.iter().position(|arg| std::ptr::eq(arg, word))?;
    let mut iter = rest[at + 1..].iter().peekable();
    match gem_command(word.known()?)? {
        // `install` and `update` read the gems a file lists with `-g`. That
        // option is read as OptionParser reads it: in a bundle (`-Ng FILE`),
        // joined (`-gFILE`), or by a start of its long name (`--fil`).
        "install" | "update" => file_to_install(&mut iter),
        // `build` evaluates the gemspec it is given, the one of the folder
        // when none (RubyGems 3.4 builds it from `-C DIR`).
        "build" => Some(gemspec_to_build(&mut iter)),
        _ => None,
    }
}

/// Returns the word after an option that may take a value, unless an option.
///
/// An example is `-g FILE`.
fn placed(iter: &mut std::iter::Peekable<std::slice::Iter<'_, Arg>>) -> Option<Arg> {
    match iter.peek() {
        Some(next) if next.known().is_none_or(|text| !text.starts_with('-')) => {
            iter.next().cloned()
        }
        _ => None,
    }
}

/// Returns the file of gems `gem install` or `gem update` reads with `-g`.
///
/// It is found in the words after the command in `iter`.
fn file_to_install(iter: &mut std::iter::Peekable<std::slice::Iter<'_, Arg>>) -> Option<Arg> {
    let mut flagged = false;
    let mut file = None;
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, joined) = long
                .split_once('=')
                .map_or((long, None), |(name, joined)| (name, Some(joined)));
            if name.len() >= 2 && "file".starts_with(name) {
                flagged = true;
                file = joined
                    .map(|joined| Arg::Known(joined.to_string()))
                    .or_else(|| placed(iter));
            } else if joined.is_none() && GEM_FILE_VALUES.contains(&text) {
                iter.next();
            }
        } else if let Some(bundle) = text.strip_prefix('-').filter(|b| !b.is_empty()) {
            for (at, letter) in bundle.char_indices() {
                let after = &bundle[at + letter.len_utf8()..];
                match letter {
                    'g' => {
                        flagged = true;
                        file = if after.is_empty() {
                            placed(iter)
                        } else {
                            Some(Arg::Known(after.to_string()))
                        };
                        break;
                    }
                    'i' | 'n' | 'v' | 's' | 'P' | 'C' => {
                        if after.is_empty() {
                            iter.next();
                        }
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
    // `-g` alone is the `Gemfile` of the folder the line runs in.
    flagged.then(|| file.unwrap_or_else(|| Arg::Known("Gemfile".to_string())))
}

/// Returns the gemspec `gem build` evaluates, from the words after the command in
/// `iter`.
fn gemspec_to_build(iter: &mut std::iter::Peekable<std::slice::Iter<'_, Arg>>) -> Arg {
    let mut dir = None;
    let mut operand = None;
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("-C") => dir = iter.next().cloned(),
            Some(text) if text.starts_with("-C") => {
                dir = Some(Arg::Known(text[2..].to_string()));
            }
            Some(text) if GEM_FILE_VALUES.contains(&text) => {
                iter.next();
            }
            Some(text) if text.starts_with('-') => {}
            _ => {
                operand.get_or_insert_with(|| arg.clone());
            }
        }
    }
    match (dir, operand) {
        (Some(dir), _) => match dir.known() {
            Some(text) => Arg::Known(format!("{}/gemspec", text.trim_end_matches('/'))),
            None => dir,
        },
        (None, Some(file)) => file,
        (None, None) => Arg::Known("Gemfile".to_string()),
    }
}

/// The options of `gem install` and `gem build` that take the next word.
pub(super) const GEM_FILE_VALUES: &[&str] = &[
    "-g",
    "--file",
    "-i",
    "--install-dir",
    "-n",
    "--bindir",
    "-o",
    "--output",
    "-C",
    "-v",
    "--version",
    "--platform",
    "--source",
    "-s",
    "--config-file",
    "--http-proxy",
    "-P",
    "--trust-policy",
];

/// The commands of `rvm`, one of which as the first word is no version.
pub(super) const RVM_COMMANDS: [&str; 27] = [
    "use",
    "install",
    "uninstall",
    "reinstall",
    "remove",
    "list",
    "reload",
    "get",
    "info",
    "help",
    "gemset",
    "env",
    "cleanup",
    "current",
    "default",
    "alias",
    "implode",
    "upgrade",
    "repair",
    "rubygems",
    "requirements",
    "tools",
    "docs",
    "version",
    "fetch",
    "prepare",
    "mount",
];

/// The commands of `gem`.
pub(super) const GEM_COMMANDS: [&str; 36] = [
    "build",
    "cert",
    "check",
    "cleanup",
    "contents",
    "dependency",
    "environment",
    "exec",
    "fetch",
    "generate_index",
    "help",
    "info",
    "install",
    "list",
    "lock",
    "mirror",
    "open",
    "outdated",
    "owner",
    "pristine",
    "push",
    "query",
    "rdoc",
    "rebuild",
    "search",
    "server",
    "signin",
    "signout",
    "sources",
    "specification",
    "stale",
    "uninstall",
    "unpack",
    "update",
    "which",
    "yank",
];

/// The commands of `bundle`.
pub(super) const BUNDLE_COMMANDS: [&str; 31] = [
    "add", "binstubs", "cache", "check", "clean", "config", "console", "doctor", "env", "exec",
    "fund", "gem", "help", "info", "init", "inject", "install", "issue", "licenses", "list",
    "lock", "open", "outdated", "platform", "plugin", "pristine", "remove", "show", "update",
    "version", "viz",
];

/// Returns the command of `names` that `word` is.
///
/// It is written in full, or as a start of the name that only one command has.
/// `RubyGems` and Thor accept `inst` for `install`. It is `None` for a word
/// that starts none, or more than one.
pub(super) fn command_of(word: &str, names: &[&'static str]) -> Option<&'static str> {
    if let Some(exact) = names.iter().find(|name| **name == word) {
        return Some(exact);
    }
    let mut starts = names
        .iter()
        .filter(|name| !word.is_empty() && name.starts_with(word));
    let first = starts.next()?;
    starts.next().is_none().then_some(*first)
}

/// Whether the `bundle` subcommand in `args` is `open`, which opens an editor.
///
/// It also matches a start of the name that is no other command's. It opens a
/// gem in the user's editor.
pub(crate) fn bundle_opens(key: &str, args: &[Arg]) -> bool {
    let values = packages::run_values(key).unwrap_or_default();
    bundle_word(args, values)
        .1
        .and_then(Arg::known)
        .and_then(bundle_command)
        == Some("open")
}

/// Returns the `.gem` files `gem install` is given, by their paths.
///
/// The package is unpacked and its extensions built (`extconf.rb`) from where
/// it is. The guard does not read that code.
pub(crate) fn gem_local_files(args: &[Arg]) -> Vec<Arg> {
    let (rest, word) = bundle_word(args, GEM_EXEC_VALUES);
    let Some(at) = word.and_then(|word| rest.iter().position(|arg| std::ptr::eq(arg, word))) else {
        return Vec::new();
    };
    if word.and_then(Arg::known).and_then(gem_command) != Some("install") {
        return Vec::new();
    }
    let mut files = Vec::new();
    let mut iter = rest[at..].iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.known() {
            // After `--` every word is a gem, even one that starts with a dash.
            Some("--") => {
                files.extend(iter.by_ref().cloned());
            }
            Some(text) if GEM_FILE_VALUES.contains(&text) => {
                iter.next();
            }
            // An option is no file: only a word that ends in `.gem` is kept.
            _ => files.push(arg.clone()),
        }
    }
    files.retain(|file| {
        file.known()
            .is_some_and(|text| text.to_ascii_lowercase().ends_with(".gem"))
    });
    files
}

/// Returns the definition file that `rbenv install DEFINITION` is given by its path.
///
/// `ruby-build` reads it the same way. It is a shell script that builds the
/// Ruby, run from where it is.
pub(crate) fn rbenv_definition(key: &str, args: &[Arg]) -> Option<Arg> {
    let operands = match key {
        "rbenv" => {
            let (rest, word) = bundle_word(args, &[]);
            let word = word?;
            let at = rest.iter().position(|arg| std::ptr::eq(arg, word))?;
            if word.known()? != "install" {
                return None;
            }
            &rest[at..][1..]
        }
        "ruby-build" => args,
        _ => return None,
    };
    // None of the options takes a word: `-p`/`--patch` (a patch read from the
    // input), `--version`'s kin and `-s`/`--skip-existing`. The first word that
    // is no option is the definition, and `ruby-build`'s second is the folder
    // it installs to. The definition is a name when it has no slash. A dynamic
    // one may be a path.
    operands
        .iter()
        .find(|arg| arg.known().is_none_or(|text| !text.starts_with('-')))
        .filter(|arg| arg.known().is_none_or(|text| text.contains(['/', '\\'])))
        .cloned()
}

/// Whether the `gem` command in `args` is `open`.
///
/// It also matches a start of the name that is no other command's.
pub(crate) fn gem_opens(args: &[Arg]) -> bool {
    bundle_word(args, GEM_EXEC_VALUES)
        .1
        .and_then(Arg::known)
        .and_then(gem_command)
        == Some("open")
}

/// Whether the `bundle` subcommand in `args` is `console`.
///
/// It also matches a start of the name that is no other command's.
pub(super) fn bundle_console(args: &[Arg]) -> bool {
    let values = packages::run_values("bundle").unwrap_or_default();
    bundle_word(args, values)
        .1
        .and_then(Arg::known)
        .and_then(bundle_command)
        == Some("console")
}

/// Returns the command of `gem` a word stands for.
pub(super) fn gem_command(word: &str) -> Option<&'static str> {
    match word {
        "i" => Some("install"),
        "login" => Some("signin"),
        "logout" => Some("signout"),
        word => command_of(word, &GEM_COMMANDS),
    }
}

/// Returns the command of `bundle` a word stands for, with its aliases.
pub(super) fn bundle_command(word: &str) -> Option<&'static str> {
    match word {
        "c" => Some("check"),
        "i" => Some("install"),
        "ls" => Some("list"),
        "package" | "pack" => Some("cache"),
        word => command_of(word, &BUNDLE_COMMANDS),
    }
}

/// Tells whether the Ruby that `key` starts first requires `bundler`.
///
/// Requiring `bundler/setup` evaluates the `Gemfile`. A Ruby requires it
/// with `-r`, or through the `RUBYOPT` the line gives. The name may be in any
/// case, and `./` and doubled `/` are dropped from it.
///
/// The answer is:
/// - `None` when it does not require it;
/// - `Some(false)` when it does on every machine;
/// - `Some(true)` when it does only through a variable named in another case.
///   Only a machine that reads names in any case, as Windows does, reads it.
pub(super) fn requires_bundler(key: &str, unit: &Unit) -> Option<bool> {
    if super::super::interpreters::loads_ruby_libraries(key)
        && super::super::interpreters::options(key, &unit.args)
            .requires
            .iter()
            .any(|library| library.known().is_some_and(names_bundler))
    {
        return Some(false);
    }
    let mut found = None;
    for CasedValue { value, other_case } in variable_values(unit, "RUBYOPT") {
        let Some(text) = value.known() else { continue };
        if crate::launch::rubyopt_loads(text).is_some_and(|loads| {
            loads.iter().any(|(kind, library)| {
                *kind == crate::launch::Load::Library && names_bundler(library)
            })
        }) {
            if !other_case {
                return Some(false);
            }
            found = Some(true);
        }
    }
    found
}

/// Whether the library `name` may be `bundler` or one of its files.
///
/// The name is compared in any case, as Ruby expands each candidate path (`.`
/// and `..` and doubled `/` dropped, `\` as `/`). A name that still holds `..`
/// after that may be, and so may one with a `~` past its start (a short name of
/// Windows, `bundle~1`).
pub(super) fn names_bundler(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let mut parts: Vec<&str> = Vec::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return true;
                }
            }
            part if part.get(1..).is_some_and(|rest| rest.contains('~')) => return true,
            part => parts.push(part),
        }
    }
    parts
        .first()
        .is_some_and(|first| first.starts_with("bundler"))
}

/// A value a variable gives, and whether its name was written in another case.
///
/// A machine that reads the names of variables in any case (a Windows one)
/// hands a program a value named in another case. A POSIX machine does not.
#[derive(Clone, PartialEq)]
pub(crate) struct CasedValue {
    /// The value, or what is made of it.
    ///
    /// An example is the folder of a file the value names.
    pub(crate) value: Arg,
    /// Whether the name is written in another case than the one looked for.
    ///
    /// Such a value only counts on a machine that reads names in any case.
    pub(crate) other_case: bool,
}

/// Returns every value of the variable `name` the line gives, each once.
///
/// Each tells whether it is given in another case than `name` (see
/// [`CasedValue`]). Each is judged, for the line may have set it where it need
/// not run (`… || export NAME=…`, in a group, in a function). The list holds
/// few (see [`MOST_RUBY_VALUES`](crate::unit)).
pub(super) fn variable_values(unit: &Unit, name: &str) -> Vec<CasedValue> {
    let mut found: Vec<CasedValue> = Vec::new();
    for (written, value) in unit.argument_variables.ruby_values() {
        if !written.eq_ignore_ascii_case(name) {
            continue;
        }
        let cased = CasedValue {
            value: value.clone(),
            other_case: written != name,
        };
        if !found.contains(&cased) {
            found.push(cased);
        }
    }
    // Past what the list notes, a value is dynamic.
    let overflow = unit.argument_variables.ruby_overflow();
    for (is_over, other_case) in [(overflow.same_case, false), (overflow.other_case, true)] {
        if is_over {
            found.push(CasedValue {
                value: Arg::Unknown("variables set past what is read".to_string()),
                other_case,
            });
        }
    }
    found
}

/// Returns the values `rake NAME=VALUE` gives the variable `name`, as [`variable_values`] does.
///
/// `rails` hands what is not its own to rake. Each value tells whether `NAME`
/// is written in another case than `name`. rake sets them in its own
/// environment, which the Ruby it runs reads.
pub(super) fn rake_values(key: &str, unit: &Unit, name: &str) -> Vec<CasedValue> {
    let Some(args) = super::super::interpreters::rake_arguments(key, &unit.args) else {
        return Vec::new();
    };
    super::super::interpreters::rake_options(args)
        .variables
        .into_iter()
        .filter(|(written, _)| written.eq_ignore_ascii_case(name))
        .map(|(written, value)| CasedValue {
            value,
            other_case: written != name,
        })
        .collect()
}

/// Returns the arguments of `bundle` past the version, and its subcommand.
///
/// `RubyGems` lets a gem's program be started at a version (`bundle _2.4.0_
/// exec`). The subcommand is the first word past its options.
pub(super) fn bundle_word<'a>(args: &'a [Arg], values: &[&str]) -> (&'a [Arg], Option<&'a Arg>) {
    let skip = usize::from(
        args.first()
            .and_then(Arg::known)
            .is_some_and(|word| word.len() > 2 && word.starts_with('_') && word.ends_with('_')),
    );
    let rest = &args[skip..];
    let word = after_options(rest, values).map(|at| &rest[at]);
    (rest, word)
}

/// Returns why `bundle` or `asdf` with these arguments does what the line does not show.
///
/// `None` when it does not. The commands `bundle plugin install` and `asdf
/// plugin add` download a plugin and run it. The command `bundle config` writes
/// the settings of the user, which every project's bundle reads, unless it is
/// `--local`. That covers `bundle config set path x` too, `--delete`, and the
/// old `config KEY VALUE`.
pub(crate) fn bundle_note(key: &str, unit: &Unit) -> Option<&'static str> {
    if key == "asdf" {
        return asdf_note(unit);
    }
    if super::super::interpreters::is_gem(key) {
        return gem_note(unit);
    }
    if !matches!(key, "bundle" | "bundler") {
        return None;
    }
    bundler_note(key, unit)
}

/// Returns the note of [`bundle_note`], for `asdf`.
fn asdf_note(unit: &Unit) -> Option<&'static str> {
    let (rest, word) = bundle_word(&unit.args, &[]);
    let word = word?;
    let at = rest.iter().position(|arg| std::ptr::eq(arg, word))?;
    // `asdf plugin add` downloads a plugin, `plugin update` (`plugin-update`,
    // `update`) pulls a newer one and runs its hooks: code either way.
    let (adds, updates) = match word.known()? {
        "plugin-add" => (true, false),
        "plugin-update" => (false, true),
        "plugin" => {
            let verb = rest[at + 1..]
                .iter()
                .find(|arg| arg.known().is_none_or(|text| !text.starts_with('-')))
                .map(Arg::known);
            (
                verb.is_some_and(|verb| verb.is_none_or(|text| text == "add")),
                verb.is_some_and(|verb| verb == Some("update")),
            )
        }
        _ => (false, false),
    };
    if adds {
        Some("installs a plugin, code that is downloaded and run")
    } else {
        updates.then_some("updates a plugin, code that is downloaded and run")
    }
}

/// Returns the note of [`bundle_note`], for `gem`.
fn gem_note(unit: &Unit) -> Option<&'static str> {
    let (_, word) = bundle_word(&unit.args, GEM_EXEC_VALUES);
    // The command is the first word that is one (`gem -C DIR install x`
    // has a word of an option before it).
    let places = unit
        .args
        .iter()
        .filter_map(Arg::known)
        .any(|word| gem_command(word).is_some());
    word.and_then(Arg::known)
        .filter(|_| !places)
        .map(|_| "runs a command of gem that the guard cannot place")
}

/// Returns the note [`bundle_note`] gives `bundle` and `bundler`, the program
/// `key`.
fn bundler_note(key: &str, unit: &Unit) -> Option<&'static str> {
    let values = packages::run_values(key).unwrap_or_default();
    let (rest, word) = bundle_word(&unit.args, values);
    let word = word?;
    let at = rest.iter().position(|arg| std::ptr::eq(arg, word))?;
    // The words after the subcommand, each `None` when it is dynamic.
    let after: Vec<Option<&str>> = rest[at + 1..]
        .iter()
        .filter(|arg| arg.known().is_none_or(|text| !text.starts_with('-')))
        .map(Arg::known)
        .collect();
    let flag = |name: &str| {
        rest.iter().any(|arg| {
            arg.known().is_some_and(|text| {
                text == name
                    || text
                        .strip_prefix(name)
                        .is_some_and(|more| more.starts_with('='))
            })
        })
    };
    // A word that starts no command of bundler, or starts more than one, is
    // one the guard cannot place.
    let command = word.known().map(bundle_command)?;
    match command {
        None => Some("runs a command of bundler that the guard cannot place"),
        Some("plugin") if matches!(after.first(), Some(Some(word)) if "install".starts_with(word)) => {
            Some("installs a plugin, code that is downloaded and run")
        }
        Some("config") => {
            let reads = matches!(after.first(), Some(Some("get" | "list")));
            let writes = flag("--delete")
                || matches!(after.first(), Some(Some("set" | "unset")))
                || after.len() >= 2;
            (writes && !reads && !flag("--local"))
                .then_some("writes the settings every bundle of the user reads")
        }
        _ => None,
    }
}

/// Returns the folder that holds a `Gemfile`, by its path.
///
/// The path is written with `/`, or with `\` where it has no `/`
/// (`C:\Users\me\x\Gemfile`, `..\x\Gemfile`).
pub(super) fn gemfile_folder(gemfile: &Arg) -> Arg {
    match gemfile.known() {
        Some(text) => {
            let separator = if text.contains('/') { '/' } else { '\\' };
            Arg::Known(match text.rsplit_once(separator) {
                Some(("", _)) => separator.to_string(),
                Some((folder, _)) if folder.ends_with(':') => format!("{folder}{separator}"),
                Some((folder, _)) => folder.to_string(),
                None => ".".to_string(),
            })
        }
        None => gemfile.clone(),
    }
}
