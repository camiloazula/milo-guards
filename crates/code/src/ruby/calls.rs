//! What each Ruby call does to files.

use tree_sitter::Node;

use crate::arg::Arg;
use crate::ruby_perl_shared::{ScriptReader, TakenBy};
use crate::{kill, named_path, Act};

use super::known::{known, Known, Owner};
use super::node_kinds;
use super::opens::Opener;
use super::strings::arguments;
use super::tables::{
    is_fileutils, EVALS, INDIRECT, INDIRECT_RECEIVERS, LOADS, READS_ENVIRONMENT, TRAP_WORDS,
};
use super::{Receiver, RubyReader};

impl RubyReader<'_, '_> {
    /// Reads a call: what it does to files, or what it runs.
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
        if EVALS.contains(&name.as_str()) {
            self.eval(call, &args);
            return;
        }
        if self.loads_code(call, self.owner(&receiver, &name), &name) {
            self.unread(call);
            return;
        }
        if let Receiver::Path(parts) = receiver {
            self.pathname_call(call, &name, parts, &args);
            return;
        }
        let owner = self.owner(&receiver, &name);
        match known(owner, &name) {
            Some(known) => self.perform(known, call, owner, &name, &args),
            None => self.opaque(&args),
        }
    }

    /// Returns what a call is made on, as the table of calls reads it.
    ///
    /// A call of a function of `FileUtils` that the code `include`s is made on
    /// it.
    fn owner<'r>(&self, receiver: &'r Receiver, name: &str) -> Owner<'r> {
        match receiver {
            Receiver::Kernel if self.fileutils && is_fileutils(name) => {
                Owner::Constant("FileUtils")
            }
            // A constant that has no name is none.
            Receiver::Kernel => Owner::Kernel,
            Receiver::Named(constant) if constant.is_empty() => Owner::Kernel,
            Receiver::Named(constant) => Owner::Constant(constant),
            Receiver::Path(_) | Receiver::Value => Owner::Value,
        }
    }

    /// Whether the call `name` on `owner` loads code the reader cannot read.
    ///
    /// Such a call is a `require`, a call that reaches code another way, a load
    /// path written, or code loaded from data.
    fn loads_code(&self, call: Node<'_>, owner: Owner<'_>, name: &str) -> bool {
        // A load path a `require` looks in, written (`$LOAD_PATH.unshift`).
        let load_path = call
            .child_by_field_name("receiver")
            .is_some_and(|receiver| {
                receiver.kind() == node_kinds::GLOBAL_VARIABLE
                    && matches!(self.text(receiver), "$LOAD_PATH" | "$:" | "$-I")
            });
        // Code loaded from data: `YAML.unsafe_load`, `Marshal.load`.
        let unsafe_load = matches!(
            (owner, name),
            (
                Owner::Constant("YAML" | "Psych"),
                "unsafe_load" | "unsafe_load_file"
            ) | (Owner::Constant("Marshal"), "load" | "restore")
        );
        let indirect_owner = matches!(
            owner,
            Owner::Constant(named)
                if INDIRECT_RECEIVERS.contains(&named) || named.starts_with("RubyVM::")
        );
        LOADS.contains(&name)
            || INDIRECT.contains(&name)
            || indirect_owner
            || load_path
            || unsafe_load
    }

    /// Does what the call `name` on `owner`, which the reader has a row for,
    /// does.
    fn perform(
        &mut self,
        known: Known,
        call: Node<'_>,
        owner: Owner<'_>,
        name: &str,
        args: &[Node<'_>],
    ) {
        match known {
            Known::Spawn => self.spawn(call, args),
            Known::Pipelines => self.pipelines(call, args),
            Known::Popen => self.popen(call, args),
            Known::Kill => self.kill_pids(args),
            Known::Trap => self.trap(call, args),
            Known::Delete => self.delete_all(args),
            Known::Remove => self.each(args, 0, TakenBy::Change, Act::Remove),
            Known::Write => self.write_files(call, owner, args),
            Known::Read => self.read_file(call, owner, args),
            Known::Open => self.open(call, args, Opener::File),
            Known::OpenUrl => self.open(call, args, Opener::KernelOrUri),
            Known::Make => self.each(args, 0, TakenBy::Change, Act::Write),
            Known::Copy => self.copy_files(name, args),
            Known::CopyStream => self.copy_stream(args),
            Known::Move => self.move_files(args),
            Known::Symlink => self.symlink(args),
            Known::Link => self.link_files(args),
            Known::Chmod => self.chmod_files(args),
            Known::Chown => self.chown_files(args),
            Known::Chdir => self.chdir(args),
            Known::Environment => {
                if !READS_ENVIRONMENT.contains(&name) {
                    self.act(Act::Environment);
                }
            }
            Known::Nothing => {}
        }
    }

    /// Notes a kill of each process after the signal, for `Process.kill(signal, *pids)`.
    fn kill_pids(&mut self, args: &[Node<'_>]) {
        for pid in args.iter().skip(1) {
            let text = self.text(*pid).to_string();
            self.act(kill(&text));
        }
    }

    /// Notes code it does not follow when `trap(signal, command)` is given code.
    ///
    /// A command other than the words that ignore or reset the signal is code
    /// the reader does not follow.
    fn trap(&mut self, call: Node<'_>, args: &[Node<'_>]) {
        let command = args.get(1).map(|arg| self.parts(*arg, 1));
        if command.is_some_and(|command| !TRAP_WORDS.contains(&command.text.as_str())) {
            self.unread(call);
        }
    }

    /// Notes a removal of every argument, for `File.delete(*paths)` and `File.unlink`.
    fn delete_all(&mut self, args: &[Node<'_>]) {
        for arg in args {
            for path in self.paths(*arg, TakenBy::Change) {
                self.act(Act::Remove(path));
            }
        }
    }

    /// Notes a write of the first argument, for `File.write(path, …)` and `IO.write`.
    ///
    /// When the call runs a command in its place, it notes the command instead.
    fn write_files(&mut self, call: Node<'_>, owner: Owner<'_>, args: &[Node<'_>]) {
        let runs_command =
            (owner.is_io() && self.piped(call, args)) || self.command_path(call, args);
        if !runs_command {
            self.each(args, 0, TakenBy::Change, Act::Write);
        }
    }

    /// Notes a link at `link` to `target`, for `File.symlink(target, link)` and `File.link`.
    fn symlink(&mut self, args: &[Node<'_>]) {
        if let (Some(target), Some(link)) = (args.first(), args.get(1)) {
            let target = self.arg(*target);
            let link = self.arg(*link);
            self.act(Act::Link { target, link });
        }
    }

    /// Notes an owner change of each path, for `File.chown(owner, group, *paths)`.
    fn chown_files(&mut self, args: &[Node<'_>]) {
        for arg in args.iter().skip(2) {
            for path in self.paths(*arg, TakenBy::Change) {
                self.act(Act::Chown(path));
            }
        }
    }

    /// Notes a `chdir` to `dir`, or home when none is given, for `Dir.chdir(dir)`.
    ///
    /// `FileUtils.cd` is read the same way.
    fn chdir(&mut self, args: &[Node<'_>]) {
        let to = match args.first() {
            Some(dir) => self.arg(*dir),
            None => Arg::Known("~".to_string()),
        };
        self.act(Act::Chdir(to));
    }

    /// Notes the commands of `Open3`'s pipelines.
    ///
    /// Each command is a line, or an array of what `spawn` takes.
    fn pipelines(&mut self, call: Node<'_>, args: &[Node<'_>]) {
        for command in args
            .iter()
            .filter(|arg| !matches!(arg.kind(), node_kinds::PAIR | node_kinds::HASH))
        {
            if command.kind() == node_kinds::ARRAY {
                let mut cursor = command.walk();
                let words: Vec<Node<'_>> = command
                    .named_children(&mut cursor)
                    .filter(|word| !matches!(word.kind(), node_kinds::PAIR | node_kinds::HASH))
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
    }

    /// Notes the act of `File.read` and its kin, by the mode they are given.
    ///
    /// A mode that writes truncates the file.
    fn read_file(&mut self, call: Node<'_>, owner: Owner<'_>, args: &[Node<'_>]) {
        if (owner.is_io() && self.piped(call, args)) || self.command_path(call, args) {
            return;
        }
        if self.opens_for_write(args) {
            self.each(args, 0, TakenBy::Change, Act::Write);
        } else {
            self.each(args, 0, TakenBy::Read, Act::Read);
        }
    }

    /// Notes the read and the write of `FileUtils.cp` and its kin.
    ///
    /// The source is read, and the target written.
    fn copy_files(&mut self, name: &str, args: &[Node<'_>]) {
        let tree = matches!(name, "cp_r" | "copy_entry" | "cp_lr");
        if let Some(from) = args.first() {
            for source in self.paths(*from, TakenBy::Read) {
                self.act(if tree {
                    Act::ReadTree(source)
                } else {
                    Act::Read(source)
                });
            }
        }
        self.each(args, 1, TakenBy::Change, Act::Write);
    }

    /// Reads the act of `IO.copy_stream(src, dst)`.
    ///
    /// Only paths: an `IO` given is no file the call opens.
    fn copy_stream(&mut self, args: &[Node<'_>]) {
        if let Some(from) = args.first().filter(|arg| arg.kind() == node_kinds::STRING) {
            let source = self.read_arg(*from);
            self.act(Act::Read(source));
        }
        if let Some(to) = args.get(1).filter(|arg| arg.kind() == node_kinds::STRING) {
            let target = self.arg(*to);
            self.act(Act::Write(target));
        }
    }

    /// Notes a move of each source to the target, for `File.rename` and `FileUtils.mv`.
    fn move_files(&mut self, args: &[Node<'_>]) {
        if let (Some(from), Some(to)) = (args.first(), args.get(1)) {
            let target = self.arg(*to);
            for source in self.paths(*from, TakenBy::Change) {
                self.act(Act::Move {
                    from: source,
                    to: target.clone(),
                });
            }
        }
    }

    /// Notes a link to each of the targets, for `FileUtils.ln` and its kin.
    fn link_files(&mut self, args: &[Node<'_>]) {
        if let (Some(targets), Some(link)) = (args.first(), args.get(1)) {
            let link = self.arg(*link);
            for target in self.paths(*targets, TakenBy::Change) {
                self.act(Act::Link {
                    target,
                    link: link.clone(),
                });
            }
        }
    }

    /// Notes a mode change of each path, for `File.chmod(mode, *paths)` and its kin.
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

    /// Reads a path given to a call with no row, which may open it.
    ///
    /// The reader has no row for the call.
    pub(super) fn opaque(&mut self, args: &[Node<'_>]) {
        for arg in args {
            if arg.kind() != node_kinds::STRING {
                continue;
            }
            if let Some(found) = self.parts(*arg, 1).value().as_deref().and_then(named_path) {
                self.act(Act::Opaque(found));
            }
        }
    }
}
