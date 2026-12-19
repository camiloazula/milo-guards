//! What each Perl call does to files.

use tree_sitter::Node;

use crate::arg::Arg;
use crate::ruby_perl_shared::{ScriptReader, TakenBy};
use crate::{kill, mode, named_path, Act};

use super::node_kinds;
use super::shape::Shape;
use super::tables::{is_file_test, COPY, LISTS, MOVE, PATH_MAKE, PATH_REMOVE, POSIX_PURE, PURE};
use super::PerlReader;

/// What `$_` stands for when a call is given no argument.
const TOPIC: &str = "$_";

/// Where `utime` takes its files: after the access and modification times.
const UTIME_FILES_AT: usize = 2;

/// Whether the reader knew a call's name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Handled {
    Yes,
    No,
}

/// Which of a call's arguments from a place on are the files it writes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Written {
    /// The one at that place (`truncate`).
    OneFile,
    /// That one and every one after it (`utime`).
    AllFiles,
}

impl PerlReader<'_, '_> {
    /// Reads a call: what its name does, and what it does with its arguments.
    pub(super) fn call(&mut self, call: &Shape<'_>) {
        if call.dynamic || call.name.starts_with("CORE::GLOBAL::") {
            self.unread(call.node);
            return;
        }
        if self.perform(call) == Handled::No {
            self.unread(call.node);
        }
    }

    /// Does what the call's name stands for, and says whether it knew it.
    fn perform(&mut self, call: &Shape<'_>) -> Handled {
        let base = call.base();
        let args = call.args.as_slice();
        let bare = call.qualified().is_none();
        if !bare && !self.module_function(call) {
            return Handled::No;
        }
        match base {
            "unlink" => self.unlink(args),
            "rmdir" => self.act_on_first(args, Act::Remove),
            "mkdir" => self.act_on_first(args, Act::Write),
            "truncate" => self.write_at(args, 0, Written::OneFile),
            "utime" => self.write_at(args, UTIME_FILES_AT, Written::AllFiles),
            "rmtree" | "remove_tree" => self.tree_paths(args, Act::Remove),
            "mkpath" | "make_path" => self.tree_paths(args, Act::Write),
            "open" => self.open(call),
            "sysopen" => self.sysopen(call),
            "copy" | "cp" | "syscopy" => self.copy(args),
            "move" | "mv" | "rename" => self.move_files(args),
            "link" | "symlink" => self.link_files(args),
            "chmod" => self.chmod_files(args),
            "chown" => self.chown_files(args),
            "chdir" => self.chdir(args),
            "system" | "exec" => self.spawn(call),
            "readpipe" => self.readpipe(args),
            "open2" => self.open_pipes(call, 2),
            "open3" => self.open_pipes(call, 3),
            "kill" => self.kill_pids(args),
            "delete" => self.delete(args),
            "eval" | "do" => {}
            "opendir" => self.list_dir(args, 1),
            list if LISTS.contains(&list) => self.list_dir(args, 0),
            _ if bare
                && (PURE.contains(&base) || POSIX_PURE.contains(&base) || is_file_test(base)) => {}
            _ if !bare && call.qualified() == Some("POSIX") && POSIX_PURE.contains(&base) => {}
            _ if self.declared.contains(base) => {}
            _ => return Handled::No,
        }
        Handled::Yes
    }

    /// Notes what `unlink` removes: every argument, or `$_` when there is none.
    fn unlink(&mut self, args: &[Node<'_>]) {
        if args.is_empty() {
            self.act(Act::Remove(Arg::Unknown(TOPIC.to_string())));
        }
        for at in 0..args.len() {
            self.each(args, at, TakenBy::Change, Act::Remove);
        }
    }

    /// Notes `act` on the first argument only, or on `$_` when there is none.
    ///
    /// The calls are `rmdir` and `mkdir`.
    fn act_on_first(&mut self, args: &[Node<'_>], act: fn(Arg) -> Act) {
        if args.is_empty() {
            self.act(act(Arg::Unknown(TOPIC.to_string())));
        }
        self.each(&args[..args.len().min(1)], 0, TakenBy::Change, act);
    }

    /// Notes a write of the file at `at`, for `truncate` and `utime`.
    ///
    /// With [`Written::AllFiles`] the files after it are written too.
    fn write_at(&mut self, args: &[Node<'_>], at: usize, written: Written) {
        // A file handle (`truncate FH, 0`) is no path.
        let given = args
            .get(at)
            .filter(|arg| arg.kind() != node_kinds::BAREWORD);
        if let Some(given) = given {
            for path in self.paths(*given, TakenBy::Change) {
                self.act(Act::Write(path));
            }
        }
        for arg in args
            .iter()
            .skip(at + 1)
            .filter(|_| written == Written::AllFiles)
        {
            for path in self.paths(*arg, TakenBy::Change) {
                self.act(Act::Write(path));
            }
        }
    }

    /// Notes a move of each source to the target, for `rename FROM, TO`.
    ///
    /// A handle is no file, so a call given one moves nothing.
    fn move_files(&mut self, args: &[Node<'_>]) {
        if let (Some(from), Some(to)) = (args.first(), args.get(1)) {
            if !self.handle(*from) && !self.handle(*to) {
                let target = self.arg(*to);
                for source in self.paths(*from, TakenBy::Change) {
                    self.act(Act::Move {
                        from: source,
                        to: target.clone(),
                    });
                }
            }
        }
    }

    /// Notes a link, for `link` and `symlink`: the first argument is the target.
    fn link_files(&mut self, args: &[Node<'_>]) {
        if let (Some(target), Some(link)) = (args.first(), args.get(1)) {
            let target = self.arg(*target);
            let link = self.arg(*link);
            self.act(Act::Link { target, link });
        }
    }

    /// Notes a mode change of each file, for `chmod MODE, FILES`.
    fn chmod_files(&mut self, args: &[Node<'_>]) {
        if let Some(given) = args.first() {
            let given_mode = self.mode_of(*given);
            for arg in args.iter().skip(1) {
                for path in self.paths(*arg, TakenBy::Change) {
                    self.act(Act::Chmod {
                        path,
                        mode: given_mode.clone(),
                    });
                }
            }
        }
    }

    /// Notes an owner change of each file, for `chown USER, GROUP, FILES`.
    fn chown_files(&mut self, args: &[Node<'_>]) {
        for arg in args.iter().skip(2) {
            for path in self.paths(*arg, TakenBy::Change) {
                self.act(Act::Chown(path));
            }
        }
    }

    /// Notes a `chdir` to the given directory, or home when there is none.
    fn chdir(&mut self, args: &[Node<'_>]) {
        let to = match args.first() {
            Some(dir) => self.arg(*dir),
            None => Arg::Known("~".to_string()),
        };
        self.act(Act::Chdir(to));
    }

    /// Notes the script `readpipe` runs: its command, or `$_` when there is none.
    fn readpipe(&mut self, args: &[Node<'_>]) {
        let script = match args.first() {
            Some(command) => self.arg(*command),
            None => Arg::Unknown(TOPIC.to_string()),
        };
        self.act(Act::Script(script));
    }

    /// Notes the command `open2` or `open3` runs, after its two or three handles.
    fn open_pipes(&mut self, call: &Shape<'_>, handles: usize) {
        let words: Vec<Node<'_>> = call.args.iter().skip(handles).copied().collect();
        self.command(&words, call.node);
    }

    /// Notes a kill of each process, for `kill SIGNAL, PIDS`.
    ///
    /// Signal zero only tests that a process exists, so it notes nothing.
    fn kill_pids(&mut self, args: &[Node<'_>]) {
        let signal_zero = args
            .first()
            .is_some_and(|signal| self.text(*signal).trim() == "0");
        if signal_zero {
            return;
        }
        for pid in args.iter().skip(1) {
            let literal = self.parts(*pid, 1).value();
            let text = literal.unwrap_or_else(|| self.text(*pid).to_string());
            self.act(kill(&text));
        }
    }

    /// Notes a change of the environment, for `delete $ENV{...}`.
    fn delete(&mut self, args: &[Node<'_>]) {
        if args.first().is_some_and(|first| self.is_env(*first)) {
            self.act(Act::Environment);
        }
    }

    /// Reads `opendir` and `glob`: a literal path is one the code lists.
    ///
    /// The path is the argument at `path_arg`: `opendir` takes it after its
    /// handle.
    fn list_dir(&mut self, args: &[Node<'_>], path_arg: usize) {
        if let Some(arg) = args.get(path_arg) {
            let parts = self.parts(*arg, 1);
            let found = parts.value().as_deref().and_then(named_path);
            if let Some(found) = found {
                self.act(Act::Opaque(found));
            }
        }
    }

    /// Whether a qualified name is a function of a module the reader has rows
    /// for.
    ///
    /// Examples are `File::Path::rmtree` and `IPC::Open3::open3`.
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

    /// Returns the arguments of `rmtree` and `mkpath`: paths, and lists and
    /// arrays of them.
    ///
    /// The numbers and the options hash that may follow are left out.
    pub(super) fn tree_paths(&mut self, args: &[Node<'_>], act: fn(Arg) -> Act) {
        for (at, arg) in args.iter().enumerate() {
            if arg.kind() == node_kinds::NUMBER
                || (at > 0 && arg.kind() == node_kinds::ANONYMOUS_HASH_EXPRESSION)
            {
                continue;
            }
            for path in self.paths(*arg, TakenBy::Change) {
                self.act(act(path));
            }
        }
    }

    /// Whether `node` is a file handle, not a path.
    ///
    /// A file handle is a bareword, a glob or a reference to one.
    pub(super) fn handle(&self, node: Node<'_>) -> bool {
        match node.kind() {
            node_kinds::BAREWORD | node_kinds::GLOB | node_kinds::FILEHANDLE => true,
            node_kinds::REFGEN_EXPRESSION => node
                .named_child(0)
                .is_some_and(|inner| matches!(inner.kind(), node_kinds::GLOB | node_kinds::SCALAR)),
            _ => false,
        }
    }

    /// Notes a read of the source and a write of the target, for `copy(FROM, TO)`.
    ///
    /// A handle is no file, so it notes nothing for one.
    pub(super) fn copy(&mut self, args: &[Node<'_>]) {
        if let Some(from) = args.first().filter(|from| !self.handle(**from)) {
            for source in self.paths(*from, TakenBy::Read) {
                self.act(Act::Read(source));
            }
        }
        if let Some(to) = args.get(1).filter(|to| !self.handle(**to)) {
            let target = self.arg(*to);
            self.act(Act::Write(target));
        }
    }

    /// Returns the mode `chmod` is given: octal for a number literal.
    pub(super) fn mode_of(&mut self, node: Node<'_>) -> Arg {
        let text = self.text(node).to_string();
        if node.kind() == node_kinds::NUMBER {
            if let Some(octal) = mode(&text) {
                return Arg::Known(octal);
            }
        }
        Arg::Unknown(crate::shorten(&text))
    }
}
