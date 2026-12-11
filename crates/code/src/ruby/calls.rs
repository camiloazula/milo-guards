//! What each Ruby call does to files.

use tree_sitter::Node;

use crate::unit::Arg;
use crate::{kill, named_path, Act};

use super::strings::arguments;
use super::tables::{
    is_fileutils, EVALS, FILEUTILS_COPY, FILEUTILS_LINK, FILEUTILS_MAKE, FILEUTILS_REMOVE,
    HARMLESS, INDIRECT, INDIRECT_RECEIVERS, LOADS, NAMES_ONLY, OPEN3, PIPELINES, RUNS, TRAP_WORDS,
};
use super::{Reader, Receiver};

impl Reader<'_, '_> {
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    pub(super) fn call(&mut self, call: Node<'_>) {
        let Some(method) = call.child_by_field_name("method") else {
            // `x.()`: a call of what the value holds.
            if call.child_by_field_name("receiver").is_some() {
                self.unread(call);
            }
            return;
        };
        let name = self.text(method).to_string();
        let args = arguments(call);
        let receiver = self.receiver(call);
        let named = match &receiver {
            Receiver::Kernel if self.fileutils && is_fileutils(&name) => "FileUtils".to_string(),
            Receiver::Kernel => String::new(),
            Receiver::Named(constant) => constant.clone(),
            Receiver::Path(_) | Receiver::Value => "?".to_string(),
        };
        if EVALS.contains(&name.as_str()) {
            self.eval(call, &args);
            return;
        }
        // A load path a `require` looks in, written (`$LOAD_PATH.unshift`).
        let load_path = call
            .child_by_field_name("receiver")
            .is_some_and(|receiver| {
                receiver.kind() == "global_variable"
                    && matches!(self.text(receiver), "$LOAD_PATH" | "$:" | "$-I")
            });
        // Code loaded from data: `YAML.unsafe_load`, `Marshal.load`.
        let unsafe_load = matches!(
            (named.as_str(), name.as_str()),
            ("YAML" | "Psych", "unsafe_load" | "unsafe_load_file")
                | ("Marshal", "load" | "restore")
        );
        if LOADS.contains(&name.as_str())
            || INDIRECT.contains(&name.as_str())
            || INDIRECT_RECEIVERS.contains(&named.as_str())
            || named.starts_with("RubyVM::")
            || load_path
            || unsafe_load
        {
            self.unread(call);
            return;
        }
        if let Receiver::Path(parts) = receiver {
            self.pathname_call(call, &name, parts, &args);
            return;
        }
        let acted = match (named.as_str(), name.as_str()) {
            ("" | "Process", run) if RUNS.contains(&run) => {
                self.spawn(call, &args);
                true
            }
            ("PTY", "spawn" | "getpty") => {
                self.spawn(call, &args);
                true
            }
            ("Open3", run) if OPEN3.contains(&run) => {
                self.spawn(call, &args);
                true
            }
            ("Open3", run) if PIPELINES.contains(&run) => {
                // Each command is a line, or an array of what `spawn` takes.
                for command in args
                    .iter()
                    .filter(|arg| !matches!(arg.kind(), "pair" | "hash"))
                {
                    if command.kind() == "array" {
                        let mut cursor = command.walk();
                        let words: Vec<Node<'_>> = command
                            .named_children(&mut cursor)
                            .filter(|word| !matches!(word.kind(), "pair" | "hash"))
                            .collect();
                        if let [program] = words.as_slice() {
                            let program = self.arg(*program);
                            self.act(Act::Program(vec![program]));
                        } else {
                            self.command(&words, call);
                        }
                    } else {
                        self.command(&[*command], call);
                    }
                }
                true
            }
            ("IO", "popen") => {
                self.popen(call, &args);
                true
            }
            ("Process", "kill") => {
                for pid in args.iter().skip(1) {
                    let text = self.text(*pid).to_string();
                    self.act(kill(&text));
                }
                true
            }
            ("" | "Signal", "trap") => {
                let command = args.get(1).map(|arg| self.parts(*arg, 1));
                if command.is_some_and(|command| !TRAP_WORDS.contains(&command.text.as_str())) {
                    self.unread(call);
                }
                true
            }
            ("File", "delete" | "unlink") => {
                for arg in &args {
                    let paths = self.args(*arg, false);
                    for path in paths {
                        self.act(Act::Remove(path));
                    }
                }
                true
            }
            ("FileUtils", remove) if FILEUTILS_REMOVE.contains(&remove) => {
                self.each(&args, 0, false, Act::Remove);
                true
            }
            ("Dir", "rmdir" | "delete" | "unlink") => {
                self.each(&args, 0, false, Act::Remove);
                true
            }
            ("File" | "IO", "write" | "binwrite") => {
                if !self.piped(call, &args, named == "IO") && !self.command_path(call, &args) {
                    self.each(&args, 0, false, Act::Write);
                }
                true
            }
            ("File" | "IO", "read" | "binread" | "readlines" | "foreach") => {
                if !self.piped(call, &args, named == "IO") && !self.command_path(call, &args) {
                    // They open the file with the mode they are given, which
                    // truncates it for one that writes.
                    if self.opens_for_write(&args) {
                        self.each(&args, 0, false, Act::Write);
                    } else {
                        self.each(&args, 0, true, Act::Read);
                    }
                }
                true
            }
            ("File", "open" | "new") => {
                self.open(call, &args, false);
                true
            }
            ("" | "URI", "open") => {
                self.open(call, &args, true);
                true
            }
            ("File", "truncate" | "mkfifo") | ("Dir", "mkdir") => {
                self.each(&args, 0, false, Act::Write);
                true
            }
            ("FileUtils", make) if FILEUTILS_MAKE.contains(&make) => {
                self.each(&args, 0, false, Act::Write);
                true
            }
            ("FileUtils", copy) if FILEUTILS_COPY.contains(&copy) => {
                let tree = matches!(copy, "cp_r" | "copy_entry" | "cp_lr");
                if let Some(from) = args.first() {
                    for source in self.args(*from, true) {
                        self.act(if tree {
                            Act::ReadTree(source)
                        } else {
                            Act::Read(source)
                        });
                    }
                }
                self.each(&args, 1, false, Act::Write);
                true
            }
            ("File" | "IO", "copy_stream") => {
                // Only paths: an `IO` given is no file the call opens.
                if let Some(from) = args.first().filter(|arg| arg.kind() == "string") {
                    let source = self.read_arg(*from);
                    self.act(Act::Read(source));
                }
                if let Some(to) = args.get(1).filter(|arg| arg.kind() == "string") {
                    let target = self.arg(*to);
                    self.act(Act::Write(target));
                }
                true
            }
            ("File", "rename") | ("FileUtils", "mv" | "move") => {
                if let (Some(from), Some(to)) = (args.first(), args.get(1)) {
                    let target = self.arg(*to);
                    for source in self.args(*from, false) {
                        self.act(Act::Move {
                            from: source,
                            to: target.clone(),
                        });
                    }
                }
                true
            }
            ("File", "symlink" | "link") => {
                if let (Some(target), Some(link)) = (args.first(), args.get(1)) {
                    let target = self.arg(*target);
                    let link = self.arg(*link);
                    self.act(Act::Link { target, link });
                }
                true
            }
            ("FileUtils", link) if FILEUTILS_LINK.contains(&link) => {
                if let (Some(targets), Some(link)) = (args.first(), args.get(1)) {
                    let link = self.arg(*link);
                    for target in self.args(*targets, false) {
                        self.act(Act::Link {
                            target,
                            link: link.clone(),
                        });
                    }
                }
                true
            }
            ("File" | "FileUtils", "chmod" | "lchmod" | "chmod_R") => {
                if let Some(given) = args.first() {
                    let given_mode = self.mode_of(*given);
                    for arg in args.iter().skip(1) {
                        for path in self.args(*arg, false) {
                            self.act(Act::Chmod {
                                path,
                                mode: given_mode.clone(),
                            });
                        }
                    }
                }
                true
            }
            ("File" | "FileUtils", "chown" | "lchown" | "chown_R") => {
                for arg in args.iter().skip(2) {
                    for path in self.args(*arg, false) {
                        self.act(Act::Chown(path));
                    }
                }
                true
            }
            ("Dir" | "FileUtils", "chdir" | "cd") => {
                let to = match args.first() {
                    Some(dir) => self.arg(*dir),
                    None => Arg::Known("~".to_string()),
                };
                self.act(Act::Chdir(to));
                true
            }
            ("ENV", _) => {
                if !matches!(
                    name.as_str(),
                    "[]" | "fetch"
                        | "key?"
                        | "has_key?"
                        | "include?"
                        | "keys"
                        | "values"
                        | "to_h"
                        | "each"
                        | "map"
                        | "select"
                        | "filter"
                        | "reject"
                        | "empty?"
                        | "size"
                        | "length"
                        | "dig"
                ) {
                    self.act(Act::Environment);
                }
                true
            }
            ("" | "?", harmless) if HARMLESS.contains(&harmless) => true,
            ("File" | "Dir", names) if NAMES_ONLY.contains(&names) => true,
            ("Pathname", "new") | ("", "Pathname") => true,
            _ => false,
        };
        if !acted {
            self.opaque(&args);
        }
    }

    /// A path given to a call the reader has no row for: it may open it.
    pub(super) fn opaque(&mut self, args: &[Node<'_>]) {
        for arg in args {
            if arg.kind() != "string" {
                continue;
            }
            if let Some(found) = self.parts(*arg, 1).value().as_deref().and_then(named_path) {
                self.act(Act::Opaque(found));
            }
        }
    }

    /// The paths from the argument `at` on, each made into an act.
    pub(super) fn each(&mut self, args: &[Node<'_>], at: usize, read: bool, act: fn(Arg) -> Act) {
        let Some(arg) = args.get(at) else {
            return;
        };
        for path in self.args(*arg, read) {
            self.act(act(path));
        }
    }
}
