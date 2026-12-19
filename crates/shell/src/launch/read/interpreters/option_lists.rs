//! What an option list held in a variable loads.
//!
//! The lists are Ruby's `RUBYOPT`, rspec's `SPEC_OPTS`, rubocop's
//! `RUBOCOP_OPTS`, rake's `TESTOPTS` and the JVM's `JAVA_TOOL_OPTIONS`.
//!
//! Each list is read as its program reads it. The answer is each library,
//! folder or file it loads, with its [`Load`]. Whether what it loads is
//! outside the workspace is judged in `detect/loads.rs`.

use crate::unit::Arg;

/// What a value an option list holds names that is loaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Load {
    /// A library, by name or by path (`-r`).
    ///
    /// A name is one of the installed ones.
    Library,
    /// A list of folders (`-I`), split at the separator of the machine.
    List,
    /// A file, whatever its spelling: judged by where it is.
    File,
    /// A folder or a pattern of files, whatever its spelling.
    ///
    /// It is judged by where it is. A folder that holds the workspace is not
    /// the workspace's.
    Folder,
}

/// Returns what `RUBYOPT`, a list of the switches Ruby takes, loads.
///
/// It gives each library its `-r` and `--require` name, and each list of
/// folders its `-I` names, as its [`Load`] and text.
///
/// Its switches that change nothing about what is loaded are let be (`-w`,
/// `-v`, `-d`, `-W` and its level, `--yjit`, `--enable`, `--disable`, and the
/// like). It is `None` for any other switch, which the guard cannot place.
pub(crate) fn rubyopt_loads(text: &str) -> Option<Vec<(Load, String)>> {
    let mut found = Vec::new();
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        if let Some(library) = word.strip_prefix("--require=") {
            found.push((Load::Library, library.to_string()));
        } else if word == "--require" {
            found.push((Load::Library, words.next()?.to_string()));
        } else if word == "--enable" || word == "--disable" {
            words.next();
        } else if word.starts_with("--") {
            let harmless = [
                "--debug",
                "--verbose",
                "--yjit",
                "--rjit",
                "--zjit",
                "--jit",
            ]
            .iter()
            .any(|name| word.starts_with(name))
                || word.starts_with("--enable=")
                || word.starts_with("--disable=")
                || word.starts_with("--enable-")
                || word.starts_with("--disable-");
            if !harmless {
                return None;
            }
        } else {
            let bundle = word.strip_prefix('-').filter(|bundle| !bundle.is_empty())?;
            let mut next = 0;
            for (at, letter) in bundle.char_indices() {
                if at < next {
                    continue;
                }
                let rest = &bundle[at + letter.len_utf8()..];
                match letter {
                    'w' | 'v' | 'd' => {}
                    'W' => {
                        next = at + 1 + super::ruby_tail('W', rest)?;
                    }
                    'r' | 'I' => {
                        let value = if rest.is_empty() { words.next()? } else { rest };
                        let kind = if letter == 'I' {
                            Load::List
                        } else {
                            Load::Library
                        };
                        found.push((kind, value.to_string()));
                        break;
                    }
                    _ => return None,
                }
            }
        }
    }
    Some(found)
}

/// Whether `text` holds what a shell reads.
///
/// `text` is a value a program hands to a shell or splits as one. A shell reads
/// a substitution, a list or a pipeline, a redirect, a quote, an escape or a
/// line break. The guard does not read it as a shell would.
pub(crate) fn has_shell_syntax(text: &str) -> bool {
    text.contains([
        '$', '`', ';', '&', '|', '<', '>', '(', ')', '\\', '"', '\'', '\n', '\r',
    ])
}

/// Returns what an option list of rspec (`SPEC_OPTS`) loads.
///
/// It is given as [`rubyopt_loads`] gives it. It holds:
/// - the libraries its `-r` and `--require` name, with the starts of the long
///   names, and a bundle of flags that ends in one;
/// - the folders of `-I`;
/// - the file of options `-O` and `--options` read;
/// - the spec files it is given.
///
/// rspec has many options that load nothing, so any other word is let be, as
/// the `-f` of a format is. It is `None` for a value a shell or `Shellwords`
/// would split differently.
pub(crate) fn spec_loads(text: &str) -> Option<Vec<(Load, String)>> {
    option_loads("rspec", text)
}

/// Returns what an option list of the tool `key` loads, as [`spec_loads`] gives.
///
/// `key` is `rspec`, or `rubocop` for its `RUBOCOP_OPTS`, which it reads as
/// more arguments. It is also `None` for a word the options of the tool make
/// dynamic. An example is a pattern whose braces are not read.
pub(crate) fn option_loads(key: &str, text: &str) -> Option<Vec<(Load, String)>> {
    if has_shell_syntax(text) {
        return None;
    }
    let words: Vec<Arg> = text
        .split_whitespace()
        .map(|word| Arg::Known(word.to_string()))
        .collect();
    let read = super::tool_loads(key, &words)?;
    let mut found = Vec::new();
    for (args, kind) in [
        (read.libraries, Load::Library),
        (read.paths, Load::List),
        (read.places, Load::Folder),
        (read.files, Load::Folder),
    ] {
        for arg in args {
            found.push((kind, arg.known()?.to_string()));
        }
    }
    Some(found)
}

/// Returns what the `TESTOPTS` of rake's test task loads.
///
/// It is what [`spec_loads`] gives, and each word that is no option, which the
/// test loader requires as a file.
pub(crate) fn testopts_loads(text: &str) -> Option<Vec<(Load, String)>> {
    let mut found = spec_loads(text)?;
    found.extend(
        text.split_whitespace()
            .filter(|word| !word.starts_with('-'))
            .map(|word| (Load::File, word.to_string())),
    );
    Some(found)
}

/// Returns what an option list of the JVM loads, as [`rubyopt_loads`] gives it.
///
/// The lists are `JAVA_TOOL_OPTIONS`, `JAVA_OPTS` and the like. They load the
/// agents (`-javaagent:`, `-agentpath:`). They also load the folders and
/// files of the class path, the module path, the boot class path and a file
/// of options. Any other option loads nothing the guard reads, except these,
/// which load code from a place it cannot read (`None`):
/// - a file of options (`@FILE`);
/// - an agent or a native library by name (`-agentlib:`, `-Xrun`);
/// - the modules patched or upgraded by a path list (`--patch-module`,
///   `--upgrade-module-path`);
/// - a boot class path of a form it does not read;
/// - a word a launcher script may hand to a shell (`$`, a backtick, a list
///   or a redirect).
pub(crate) fn java_loads(text: &str) -> Option<Vec<(Load, String)>> {
    // The JVM reads quotes itself, and runs the command of the options that
    // name one when it fails; the launchers (JRuby's among them) read the
    // value as shell words.
    if text.contains([
        '"', '\'', '$', '`', ';', '&', '|', '<', '>', '(', ')', '\n', '\r',
    ]) || text.contains("-XX:OnOutOfMemoryError=")
        || text.contains("-XX:OnError=")
    {
        return None;
    }
    const JOINED: [&str; 8] = [
        "-javaagent:",
        "-agentpath:",
        "-Xbootclasspath/a:",
        "-Xbootclasspath/p:",
        "-Xbootclasspath:",
        "-XX:VMOptionsFile=",
        "-XX:Flags=",
        "--class-path=",
    ];
    const NEXT: [&str; 5] = ["-cp", "-classpath", "--class-path", "-p", "--module-path"];
    // The options whose value the guard does not read as a path.
    const UNREAD: [&str; 6] = [
        "@",
        "-agentlib:",
        "-Xrun",
        "-Xbootclasspath",
        "--patch-module",
        "--upgrade-module-path",
    ];
    let mut found = Vec::new();
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        if let Some(value) = JOINED.iter().find_map(|name| word.strip_prefix(name)) {
            // `-javaagent:PATH=OPTIONS`: the options are not the path.
            let value = if word.starts_with("-javaagent:") || word.starts_with("-agentpath:") {
                value.split('=').next().unwrap_or(value)
            } else {
                value
            };
            found.push((Load::List, value.to_string()));
        } else if UNREAD.iter().any(|name| word.starts_with(name)) {
            return None;
        } else if let Some(value) = word.strip_prefix("--module-path=") {
            found.push((Load::List, value.to_string()));
        } else if NEXT.contains(&word) {
            found.extend(words.next().map(|value| (Load::List, value.to_string())));
        }
    }
    Some(found)
}
