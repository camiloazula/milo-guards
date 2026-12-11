//! What each Perl call does to files.

use tree_sitter::Node;

use crate::unit::Arg;
use crate::{kill, mode, named_path, path, read_path, Act};

use super::shape::Shape;
use super::tables::{is_file_test, COPY, LISTS, MOVE, PATH_MAKE, PATH_REMOVE, POSIX_PURE, PURE};
use super::Reader;

impl Reader<'_, '_> {
    /// A call: what its name does, and what it does with its arguments.
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    pub(super) fn call(&mut self, call: &Shape<'_>) {
        if call.dynamic || call.name.starts_with("CORE::GLOBAL::") {
            self.unread(call.node);
            return;
        }
        let base = call.base();
        let args = call.args.as_slice();
        let bare = call.qualified().is_none();
        let acted = match base {
            _ if !bare && !self.module_function(call) => false,
            "unlink" => {
                if args.is_empty() {
                    self.act(Act::Remove(Arg::Unknown("$_".to_string())));
                }
                for at in 0..args.len() {
                    self.each(args, at, false, Act::Remove);
                }
                true
            }
            "rmdir" => {
                if args.is_empty() {
                    self.act(Act::Remove(Arg::Unknown("$_".to_string())));
                }
                self.each(&args[..args.len().min(1)], 0, false, Act::Remove);
                true
            }
            "mkdir" => {
                if args.is_empty() {
                    self.act(Act::Write(Arg::Unknown("$_".to_string())));
                }
                self.each(&args[..args.len().min(1)], 0, false, Act::Write);
                true
            }
            "truncate" | "utime" => {
                let at = usize::from(base == "utime") * 2;
                // A file handle (`truncate FH, 0`) is no path.
                let given = args.get(at).filter(|arg| arg.kind() != "bareword");
                if let Some(given) = given {
                    for path in self.paths(*given, false) {
                        self.act(Act::Write(path));
                    }
                }
                for arg in args.iter().skip(at + 1).filter(|_| base == "utime") {
                    for path in self.paths(*arg, false) {
                        self.act(Act::Write(path));
                    }
                }
                true
            }
            "rmtree" | "remove_tree" => {
                self.tree_paths(args, Act::Remove);
                true
            }
            "mkpath" | "make_path" => {
                self.tree_paths(args, Act::Write);
                true
            }
            "open" => {
                self.open(call);
                true
            }
            "sysopen" => {
                self.sysopen(call);
                true
            }
            "copy" | "cp" | "syscopy" => {
                self.copy(args);
                true
            }
            "move" | "mv" | "rename" => {
                if let (Some(from), Some(to)) = (args.first(), args.get(1)) {
                    if !self.handle(*from) && !self.handle(*to) {
                        let target = self.arg(*to);
                        for source in self.paths(*from, false) {
                            self.act(Act::Move {
                                from: source,
                                to: target.clone(),
                            });
                        }
                    }
                }
                true
            }
            "link" | "symlink" => {
                if let (Some(target), Some(link)) = (args.first(), args.get(1)) {
                    let target = self.arg(*target);
                    let link = self.arg(*link);
                    self.act(Act::Link { target, link });
                }
                true
            }
            "chmod" => {
                if let Some(given) = args.first() {
                    let given_mode = self.mode_of(*given);
                    for arg in args.iter().skip(1) {
                        for path in self.paths(*arg, false) {
                            self.act(Act::Chmod {
                                path,
                                mode: given_mode.clone(),
                            });
                        }
                    }
                }
                true
            }
            "chown" => {
                for arg in args.iter().skip(2) {
                    for path in self.paths(*arg, false) {
                        self.act(Act::Chown(path));
                    }
                }
                true
            }
            "chdir" => {
                let to = match args.first() {
                    Some(dir) => self.arg(*dir),
                    None => Arg::Known("~".to_string()),
                };
                self.act(Act::Chdir(to));
                true
            }
            "system" | "exec" => {
                self.spawn(call);
                true
            }
            "readpipe" => {
                let script = match args.first() {
                    Some(command) => self.arg(*command),
                    None => Arg::Unknown("$_".to_string()),
                };
                self.act(Act::Script(script));
                true
            }
            "open2" | "open3" => {
                let handles = if base == "open2" { 2 } else { 3 };
                let words: Vec<Node<'_>> = args.iter().skip(handles).copied().collect();
                self.command(&words, call.node);
                true
            }
            "kill" => {
                let signal_zero = args
                    .first()
                    .is_some_and(|signal| self.text(*signal).trim() == "0");
                if !signal_zero {
                    for pid in args.iter().skip(1) {
                        let literal = self.parts(*pid, 1).value();
                        let text = literal.unwrap_or_else(|| self.text(*pid).to_string());
                        self.act(kill(&text));
                    }
                }
                true
            }
            "delete" => {
                if args.first().is_some_and(|first| self.is_env(*first)) {
                    self.act(Act::Environment);
                }
                true
            }
            "eval" | "do" => true,
            list if LISTS.contains(&list) => {
                let at = usize::from(list == "opendir");
                if let Some(arg) = args.get(at) {
                    let parts = self.parts(*arg, 1);
                    let found = parts.value().as_deref().and_then(named_path);
                    if let Some(found) = found {
                        self.act(Act::Opaque(found));
                    }
                }
                true
            }
            _ if bare
                && (PURE.contains(&base) || POSIX_PURE.contains(&base) || is_file_test(base)) =>
            {
                true
            }
            _ if !bare && call.qualified() == Some("POSIX") && POSIX_PURE.contains(&base) => true,
            _ if self.declared.contains(base) => true,
            _ => false,
        };
        if !acted {
            self.unread(call.node);
        }
    }

    /// Whether a qualified name is a function of a module the reader has rows
    /// for (`File::Path::rmtree`, `IPC::Open3::open3`).
    pub(super) fn module_function(&self, call: &Shape<'_>) -> bool {
        let base = call.base();
        match call.qualified() {
            Some("File::Path") => PATH_REMOVE.contains(&base) || PATH_MAKE.contains(&base),
            Some("File::Copy") => COPY.contains(&base) || MOVE.contains(&base),
            Some("IPC::Open2") => base == "open2",
            Some("IPC::Open3") => base == "open3",
            _ => false,
        }
    }

    /// The paths from the argument `at` on, each made into an act.
    pub(super) fn each(&mut self, args: &[Node<'_>], at: usize, read: bool, act: fn(Arg) -> Act) {
        let Some(arg) = args.get(at) else {
            return;
        };
        for path in self.paths(*arg, read) {
            self.act(act(path));
        }
    }

    /// The arguments of `rmtree` and `mkpath`: paths, lists of them and
    /// arrays of them, with the numbers and the options hash that may follow
    /// left out.
    pub(super) fn tree_paths(&mut self, args: &[Node<'_>], act: fn(Arg) -> Act) {
        for (at, arg) in args.iter().enumerate() {
            if arg.kind() == "number" || (at > 0 && arg.kind() == "anonymous_hash_expression") {
                continue;
            }
            for path in self.paths(*arg, false) {
                self.act(act(path));
            }
        }
    }

    /// Whether `node` is a file handle, not a path: a bareword, a glob or a
    /// reference to one.
    pub(super) fn handle(&self, node: Node<'_>) -> bool {
        match node.kind() {
            "bareword" | "glob" | "filehandle" => true,
            "refgen_expression" => node
                .named_child(0)
                .is_some_and(|inner| matches!(inner.kind(), "glob" | "scalar")),
            _ => false,
        }
    }

    /// `copy(FROM, TO)`: the source is read, the target is written; a handle
    /// is no file.
    pub(super) fn copy(&mut self, args: &[Node<'_>]) {
        if let Some(from) = args.first().filter(|from| !self.handle(**from)) {
            for source in self.paths(*from, true) {
                self.act(Act::Read(source));
            }
        }
        if let Some(to) = args.get(1).filter(|to| !self.handle(**to)) {
            let target = self.arg(*to);
            self.act(Act::Write(target));
        }
    }

    /// The path `node` names, as a delete or a write takes it.
    pub(super) fn arg(&mut self, node: Node<'_>) -> Arg {
        let parts = self.parts(node, 1);
        path(parts.value(), self.text(node))
    }

    /// The path `node` names, as a read takes it: a folder when only its
    /// start is known.
    pub(super) fn read_arg(&mut self, node: Node<'_>) -> Arg {
        let parts = self.parts(node, 1);
        read_path(parts, self.text(node))
    }

    /// Each path `node` names: the words of `qw()`, the elements of an array
    /// written out, or the one path.
    pub(super) fn paths(&mut self, node: Node<'_>, read: bool) -> Vec<Arg> {
        match node.kind() {
            "quoted_word_list" => {
                let content = node
                    .child_by_field_name("content")
                    .map_or("", |content| self.text(content));
                if self.text(node).contains('\\') {
                    return vec![Arg::Unknown(crate::shorten(self.text(node)))];
                }
                content
                    .split_whitespace()
                    .map(|word| Arg::Known(word.to_string()))
                    .collect()
            }
            "anonymous_array_expression" => {
                let mut cursor = node.walk();
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                let elements: Vec<Node<'_>> = children
                    .into_iter()
                    .flat_map(|child| self.items(child))
                    .collect();
                elements
                    .into_iter()
                    .flat_map(|element| match element.kind() {
                        "anonymous_array_expression" => {
                            vec![Arg::Unknown(crate::shorten(self.text(element)))]
                        }
                        _ => self.paths(element, read),
                    })
                    .collect()
            }
            _ if read => vec![self.read_arg(node)],
            _ => vec![self.arg(node)],
        }
    }

    /// The mode `chmod` is given: octal for a number literal.
    pub(super) fn mode_of(&mut self, node: Node<'_>) -> Arg {
        let text = self.text(node).to_string();
        if node.kind() == "number" {
            if let Some(octal) = mode(&text) {
                return Arg::Known(octal);
            }
        }
        Arg::Unknown(crate::shorten(&text))
    }
}
