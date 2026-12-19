//! What each Python call does to files and what it runs.

use tree_sitter::Node;

use crate::act_sink::ActSink;
use crate::arg::Arg;
use crate::file_ops::apply_file_op;
use crate::{mode, writes, Act, Ancestor};

use super::args::PythonArgs;
use super::call_kinds::{kind, PythonCallKind};
use super::encoding::declares_other_encoding;
use super::node_kinds;
use super::PythonReader;

/// A call being read: its node, its arguments and what it calls.
///
/// It holds the dotted name of what it calls, when it has one.
struct PythonCall<'t> {
    node: Node<'t>,
    args: PythonArgs<'t>,
    name: Option<String>,
}

impl PythonReader<'_> {
    /// Reads a call: what it does to files and what it runs.
    pub(super) fn call<'t>(&mut self, node: Node<'t>, field: Option<&str>, above: &[Ancestor<'t>]) {
        let Some(function) = node.child_by_field_name("function") else {
            return;
        };
        let args = PythonArgs::read(node, self.src);
        let name = self.qualified(function, 0);
        let kind = name.as_deref().and_then(kind);
        if matches!(
            name.as_deref(),
            Some(
                "os.putenv"
                    | "os.environ.update"
                    | "os.environ.setdefault"
                    | "os.environ.__setitem__"
            )
        ) {
            self.reading.acts.push(Act::Environment);
        }
        // The acts this call adds start here.
        let before = self.reading.acts.len();
        let call = PythonCall { node, args, name };
        match kind {
            Some(PythonCallKind::File(op)) => apply_file_op(self, op, &call.args),
            Some(PythonCallKind::Copy) => self.on_copy(&call),
            Some(PythonCallKind::Archive) => self.on_archive(&call),
            Some(PythonCallKind::ReadFile) => self.on_read_file(&call),
            Some(PythonCallKind::NetRc) => self.on_netrc(&call),
            Some(PythonCallKind::Write) => self.on_write(&call),
            Some(PythonCallKind::Chmod) => self.on_chmod(&call),
            Some(PythonCallKind::CopyMode) => self.on_copy_mode(&call),
            Some(PythonCallKind::FileInput) => self.file_input(&call.args, node),
            Some(PythonCallKind::Kill) => self.on_kill(&call),
            Some(PythonCallKind::Fchdir) => self.on_fchdir(&call),
            Some(PythonCallKind::Code) => self.on_code(&call),
            Some(PythonCallKind::Open) => self.on_open(&call),
            Some(PythonCallKind::OsOpen) => self.on_os_open(&call),
            Some(PythonCallKind::Script) => self.on_script(&call),
            Some(PythonCallKind::Subprocess) => self.subprocess(&call.args),
            Some(PythonCallKind::Exec) => {
                let words = self.argv(call.args.positional.clone());
                self.programs(words);
            }
            Some(PythonCallKind::Unread) => self.reading.unread(self.text(node)),
            Some(PythonCallKind::Eval) => self.on_eval(&call, above),
            Some(PythonCallKind::Import | PythonCallKind::Getattr) => {
                self.on_lookup(&call, field, above);
            }
            None => self.on_unknown(&call, function, before),
        }
        if matches!(
            kind,
            Some(PythonCallKind::Script | PythonCallKind::Subprocess | PythonCallKind::Exec)
        ) {
            self.wrap_in_env(&call.args, before);
            // What starts a program is run from where `cwd` says.
            self.wrap_in_cwd(&call.args, before);
        }
    }

    /// Adds a read of each source the argument at `at` or named `names` has.
    fn read_sources(&mut self, args: &PythonArgs<'_>, at: usize, names: &[&str]) {
        for source in self.read_target(args, at, names) {
            self.reading.acts.push(Act::Read(source));
        }
    }

    /// Notes the acts of `shutil.copy(src, dst)` and its kin.
    ///
    /// The source is read, unless it is a URL, and the destination is written.
    fn on_copy(&mut self, call: &PythonCall<'_>) {
        // The source of a copy is read, unless it is a URL.
        if !matches!(
            call.name.as_deref(),
            Some("urllib.request.urlretrieve" | "wget.download")
        ) {
            // `copytree` reads a folder and all that is in it.
            let tree = call.name.as_deref() == Some("shutil.copytree");
            for source in self.read_target(&call.args, 0, &["src", "fsrc"]) {
                self.reading.acts.push(if tree {
                    Act::ReadTree(source)
                } else {
                    Act::Read(source)
                });
            }
        }
        let target = self.target(&call.args, 1, &["dst", "extract_dir", "filename", "out"]);
        self.act(target.map(Act::Write));
    }

    /// Notes the acts of `shutil.make_archive(base_name, format, root_dir, base_dir)`.
    ///
    /// The archive is written, and what it packs is read, all the way down.
    fn on_archive<'t>(&mut self, call: &PythonCall<'t>) {
        let args = &call.args;
        let target = self.target(args, 0, &["base_name"]);
        self.act(target.map(Act::Write));
        let nodes: Vec<Node<'t>> = [args.get(2, &["root_dir"]), args.get(3, &["base_dir"])]
            .into_iter()
            .flatten()
            .collect();
        for source in self.read_nodes(&nodes) {
            self.reading.acts.push(Act::ReadTree(source));
        }
    }

    /// Notes a read of the first argument, the file `linecache.getline(filename, …)` reads.
    fn on_read_file(&mut self, call: &PythonCall<'_>) {
        self.read_sources(&call.args, 0, &["filename"]);
    }

    /// Notes the read of `netrc.netrc(file)`: the file, or `~/.netrc` when none is given.
    fn on_netrc(&mut self, call: &PythonCall<'_>) {
        let args = &call.args;
        // No file is `~/.netrc`.
        let file = args
            .get(0, &["file"])
            .filter(|node| self.text(*node) != "None");
        let sources = match file {
            Some(node) => self.read_arg(node),
            None if args.splat => Vec::new(),
            None => vec![Arg::Known("~/.netrc".to_string())],
        };
        for source in sources {
            self.reading.acts.push(Act::Read(source));
        }
    }

    /// Reads a call that writes, makes or truncates its first argument.
    ///
    /// The argument is not read when it is a database in memory.
    fn on_write(&mut self, call: &PythonCall<'_>) {
        let target = self.target(&call.args, 0, &["path", "base_name", "database"]);
        let memory = target.as_ref().and_then(Arg::known) == Some(":memory:");
        self.act(target.filter(|_| !memory).map(Act::Write));
    }

    /// Notes the mode change of `os.chmod(path, mode)`.
    fn on_chmod(&mut self, call: &PythonCall<'_>) {
        let path = self.target(&call.args, 0, &["path"]);
        let mode = self.mode(&call.args, 1);
        self.act(path.map(|path| Act::Chmod { path, mode }));
    }

    /// Notes a mode change of the second argument, for `shutil.copymode` and `copystat`.
    ///
    /// Called as `(src, dst)`, they set the permission bits of `dst`, as
    /// `chmod` does.
    fn on_copy_mode(&mut self, call: &PythonCall<'_>) {
        let path = self.target(&call.args, 1, &["dst"]);
        let mode = Arg::Unknown("the mode of another file".to_string());
        self.act(path.map(|path| Act::Chmod { path, mode }));
    }

    /// Notes the kill of `os.kill(pid, sig)` and `os.killpg(pgid, sig)`.
    fn on_kill(&mut self, call: &PythonCall<'_>) {
        match call.args.get(0, &["pid", "pgid"]) {
            // `*args` may hold the process id, or come before it.
            _ if call.args.splat => self.reading.unread(self.text(call.node)),
            Some(node) => {
                let pid = self.text(node);
                self.reading.acts.push(crate::kill(pid));
            }
            None => {}
        }
    }

    /// Notes a `chdir` to a dynamic directory, for `os.fchdir(fd)`.
    fn on_fchdir(&mut self, call: &PythonCall<'_>) {
        self.act(Some(Act::Chdir(Arg::Unknown(crate::shorten(
            self.text(call.node),
        )))));
    }

    /// Reads a library call that runs the code it is given as a string.
    fn on_code(&mut self, call: &PythonCall<'_>) {
        let setup = call
            .name
            .as_deref()
            .is_some_and(|name| name.starts_with("timeit."));
        self.runs_code(&call.args, call.node, setup);
    }

    /// Notes the act of `open(path, mode)` and the calls that open a file alike.
    fn on_open(&mut self, call: &PythonCall<'_>) {
        let args = &call.args;
        // No mode reads; a dynamic mode may write.
        let writes_file = match args.get(1, &["mode"]) {
            Some(node) => self.value(node, 0).is_none_or(|mode| writes(Some(&mode))),
            None => args.splat,
        };
        if writes_file {
            let target = self.target(args, 0, &["file", "filename", "name"]);
            self.act(target.map(Act::Write));
        } else {
            self.read_sources(args, 0, &["file", "filename", "name"]);
        }
    }

    /// Notes the act of `os.open(path, flags)`: a read for `O_RDONLY`, else a write.
    fn on_os_open(&mut self, call: &PythonCall<'_>) {
        let args = &call.args;
        let flags = args.get(1, &["flags"]);
        let reads = flags.is_some_and(|flags| {
            self.text(flags) == "0" || self.qualified(flags, 0).as_deref() == Some("os.O_RDONLY")
        });
        if reads {
            self.read_sources(args, 0, &["path"]);
        } else {
            let target = self.target(args, 0, &["path"]);
            self.act(target.map(Act::Write));
        }
    }

    /// Reads a call that runs a command line.
    fn on_script(&mut self, call: &PythonCall<'_>) {
        let command = self.target(&call.args, 0, &["command", "cmd"]);
        self.act(command.map(Act::Script));
    }

    /// Notes the code that `eval` and `exec` run.
    fn on_eval<'t>(&mut self, call: &PythonCall<'t>, above: &[Ancestor<'t>]) {
        // The value of `eval` may be a module or an object the reader
        // follows. That counts when the call is not a statement of its own,
        // is not just printed, and comes back under no name.
        if call.name.as_deref() == Some("eval") && self.value_used(above) {
            self.reading.unread(self.text(call.node));
        }
        self.eval(&call.args, call.node);
    }

    /// Reads `__import__`, `importlib.import_module` and `getattr`.
    ///
    /// With a literal name the call is a name (`qualified`). The rest is a
    /// lookup the reader cannot follow.
    fn on_lookup<'t>(
        &mut self,
        call: &PythonCall<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
    ) {
        if self.qualified(call.node, 0).is_none() {
            self.reading.unread(self.text(call.node));
        } else {
            // A module or call it names, passed on as a value.
            self.used(call.node, field, above);
        }
    }

    /// Reads a call the table has no row for.
    ///
    /// It is a method of a value, or a function the reader does not know.
    /// `before` is how many acts there were before the call.
    fn on_unknown(&mut self, call: &PythonCall<'_>, function: Node<'_>, before: usize) {
        self.method(function, &call.args);
        // A call the reader does not know is given a path.
        if self.reading.acts.len() == before {
            self.unmodeled(function, call.name.as_deref(), &call.args, call.node);
        }
    }

    /// Notes the acts of `fileinput.input(files, inplace=True)` and `fileinput.FileInput(…)`.
    ///
    /// With `inplace` on, or dynamic, each file is rewritten as `sed -i` does
    /// it, so each is a write. Files given as anything but a string or a list
    /// of strings are dynamic. So are files not given: they then come from the
    /// arguments of the script.
    pub(super) fn file_input(&mut self, args: &PythonArgs<'_>, call: Node<'_>) {
        let inplace = match args.get(1, &["inplace"]) {
            // The default only reads.
            None => args.splat,
            Some(node) => !matches!(self.text(node), "False" | "None" | "0"),
        };
        if !inplace {
            // Each file named is read, as `cat` does. None reads the files the
            // line names in the arguments of the script, which are dynamic.
            match args.get(0, &["files"]) {
                Some(files) => {
                    for source in self.read_files(files) {
                        self.reading.acts.push(Act::Read(source));
                    }
                }
                None => self.reading.unread(self.text(call)),
            }
            return;
        }
        let files = args.get(0, &["files"]).filter(|_| !args.splat);
        let Some(files) = files else {
            self.reading.unread(self.text(call));
            return;
        };
        if !matches!(files.kind(), node_kinds::LIST | node_kinds::TUPLE) {
            if matches!(
                files.kind(),
                node_kinds::STRING | node_kinds::CONCATENATED_STRING
            ) {
                let target = self.arg(files);
                self.reading.acts.push(Act::Write(target));
            } else {
                self.reading.unread(self.text(call));
            }
            return;
        }
        let mut cursor = files.walk();
        let elements: Vec<Node<'_>> = files
            .named_children(&mut cursor)
            .filter(|element| element.kind() != node_kinds::COMMENT)
            .collect();
        if elements.is_empty()
            || elements
                .iter()
                .any(|element| element.kind() == node_kinds::LIST_SPLAT)
        {
            self.reading.unread(self.text(call));
            return;
        }
        for element in elements {
            let target = self.arg(element);
            self.reading.acts.push(Act::Write(target));
        }
    }

    /// Runs what the call at `before` added from the directory its `cwd` names.
    ///
    /// They become an [`Act::In`] of that directory, as if the code had gone
    /// there first. A dynamic directory cannot be told, so the acts stay as
    /// they are and the directory is code not read.
    pub(super) fn wrap_in_cwd(&mut self, args: &PythonArgs<'_>, before: usize) {
        let Some(node) = args
            .keywords
            .iter()
            .find(|(name, _)| name == "cwd")
            .map(|(_, node)| *node)
        else {
            return;
        };
        if self.text(node) == "None" {
            return;
        }
        let acts = self.reading.acts.split_off(before);
        match self.arg(node) {
            dir @ Arg::Known(_) => self.reading.acts.push(Act::In(dir, acts)),
            other => {
                self.reading.unread(other.text());
                self.reading.acts.extend(acts);
            }
        }
    }

    /// Returns the text of a string literal passed on as code.
    ///
    /// A bytes literal is decoded by the coding line it holds (`exec(b"#
    /// coding: utf-7…")`). A text is read as UTF-8. A text that names another
    /// encoding is dynamic code.
    pub(super) fn code_literal(&mut self, node: Node<'_>) -> Option<String> {
        let text = self.value(node, 0)?;
        (!(self.is_bytes(node) && declares_other_encoding(&text))).then_some(text)
    }

    /// Whether a string literal, or a piece of a concatenation, is bytes.
    ///
    /// Bytes are written `b"…"` or `rb"…"`.
    pub(super) fn is_bytes(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node.children(&mut cursor).collect();
        match node.kind() {
            node_kinds::STRING => parts.iter().any(|part| {
                part.kind() == node_kinds::STRING_START
                    && self.text(*part).to_ascii_lowercase().contains('b')
            }),
            _ => parts.iter().any(|part| self.is_bytes(*part)),
        }
    }

    /// Whether the value of `eval(…)` is used.
    ///
    /// It is used unless it is a statement of its own or an argument of
    /// `print`, which does nothing with it.
    pub(super) fn value_used(&mut self, above: &[Ancestor<'_>]) -> bool {
        let mut at = above.len();
        while let Some(parent) = at.checked_sub(1).and_then(|index| above.get(index)) {
            match parent.node.kind() {
                node_kinds::PARENTHESIZED_EXPRESSION => at -= 1,
                node_kinds::EXPRESSION_STATEMENT => return false,
                node_kinds::ARGUMENT_LIST => {
                    let printed = at
                        .checked_sub(2)
                        .and_then(|index| above.get(index))
                        .filter(|outer| outer.node.kind() == node_kinds::CALL)
                        .and_then(|outer| outer.node.child_by_field_name("function"))
                        .and_then(|function| self.qualified(function, 0))
                        .as_deref()
                        == Some("print");
                    return !printed;
                }
                _ => return true,
            }
        }
        false
    }

    /// Notes the code that `eval("…")` and `exec("…")` run, read as Python.
    ///
    /// Anything else is dynamic code.
    pub(super) fn eval(&mut self, args: &PythonArgs<'_>, call: Node<'_>) {
        match args.positional.first().and_then(|node| match node.kind() {
            node_kinds::STRING | node_kinds::CONCATENATED_STRING => self.code_literal(*node),
            _ => None,
        }) {
            Some(text) => self.literal_code(text, call),
            None => self.reading.unread(self.text(call)),
        }
    }

    /// Reads the code run by `timeit.timeit(stmt, setup)` or `cProfile.run(statement)`.
    ///
    /// The code they run is read as Python when it is a literal. A callable
    /// (`lambda`) is walked where it is written. Anything else (a name, a
    /// computed string, `*args`) is dynamic code.
    pub(super) fn runs_code(&mut self, args: &PythonArgs<'_>, call: Node<'_>, setup: bool) {
        const CODE: [&str; 4] = ["stmt", "statement", "command", "expression"];
        let mut pieces = Vec::new();
        pieces.extend(args.get(0, &CODE));
        // `timeit`'s second argument is code too.
        if setup {
            pieces.extend(args.get(1, &["setup"]));
        }
        let mut unread = args.splat;
        for node in pieces {
            match node.kind() {
                node_kinds::LAMBDA => {}
                node_kinds::STRING | node_kinds::CONCATENATED_STRING => {
                    match self.code_literal(node) {
                        Some(text) => self.literal_code(text, call),
                        None => unread = true,
                    }
                }
                _ => unread = true,
            }
        }
        if unread {
            self.reading.unread(self.text(call));
        }
    }

    /// Returns the mode argument of a `chmod`, in octal when the code gives a
    /// number.
    pub(super) fn mode(&mut self, args: &PythonArgs<'_>, at: usize) -> Arg {
        match args.get(at, &["mode"]) {
            Some(node) => {
                let text = self.text(node);
                match mode(text) {
                    Some(octal) if node.kind() == node_kinds::INTEGER => Arg::Known(octal),
                    _ => Arg::Unknown(crate::shorten(text)),
                }
            }
            None => Arg::Unknown("mode".to_string()),
        }
    }

    /// Notes the program a `subprocess` call runs, such as `subprocess.run(["rm", "-rf", "~"])`.
    ///
    /// With a shell, or a string, the command line is read as a script.
    pub(super) fn subprocess(&mut self, args: &PythonArgs<'_>) {
        // `*args` and `**options` may hold the program, `cwd`, `executable`;
        // so may the positional arguments of `Popen` after the first
        // (`bufsize`, `executable`, ...).
        if args.splat || args.positional.len() > 1 {
            self.reading
                .unread("subprocess call with arguments passed on");
        }
        let Some(command) = args.get(0, &["args"]) else {
            return;
        };
        let shell = keyword(args, "shell")
            .is_some_and(|value| !matches!(self.text(value), "False" | "None" | "0"));
        // `executable=` is the program that runs, whatever the first word of
        // the command says (with a shell, the shell is that program).
        let executable = keyword(args, "executable").filter(|value| self.text(*value) != "None");
        if let Some(executable) = executable {
            self.run_executable(executable, command, shell);
            return;
        }
        if !is_sequence(command) {
            let script = self.arg(command);
            self.reading.acts.push(Act::Script(script));
            return;
        }
        let Some(elements) = self.command_elements(command) else {
            return;
        };
        if shell {
            if let Some(first) = elements.first() {
                let script = self.arg(*first);
                self.reading.acts.push(Act::Script(script));
            }
        } else {
            let words = self.argv(elements);
            self.programs(words);
        }
    }

    /// Reads a `subprocess` call given `executable=`, which names the program
    /// that runs.
    ///
    /// The words of `command` after its first follow it.
    fn run_executable(&mut self, executable: Node<'_>, command: Node<'_>, shell: bool) {
        let program = self.arg(executable);
        if shell || program.known().is_none() {
            self.reading.unread(self.text(executable));
        } else if is_sequence(command) {
            let Some(elements) = self.command_elements(command) else {
                return;
            };
            let mut words = vec![vec![program]];
            words.extend(elements.into_iter().skip(1).map(|node| self.word(node)));
            self.programs(words);
        } else {
            self.reading.acts.push(Act::Program(vec![program]));
        }
    }

    /// Returns the elements of the list or tuple `command`.
    ///
    /// It is `None`, with the command unread, when one of them is unpacked
    /// (`*rest`).
    fn command_elements<'t>(&mut self, command: Node<'t>) -> Option<Vec<Node<'t>>> {
        let mut cursor = command.walk();
        let elements: Vec<Node<'t>> = command
            .named_children(&mut cursor)
            .filter(|element| element.kind() != node_kinds::COMMENT)
            .collect();
        if elements
            .iter()
            .any(|element| element.kind() == node_kinds::LIST_SPLAT)
        {
            self.reading.unread(self.text(command));
            return None;
        }
        Some(elements)
    }

    /// Returns the words of a call that starts a program.
    ///
    /// The first is the program, as the code gives it. Each of the others is
    /// read as a path is.
    pub(super) fn argv(&mut self, nodes: Vec<Node<'_>>) -> Vec<Vec<Arg>> {
        nodes
            .into_iter()
            .enumerate()
            .map(|(at, node)| {
                if at == 0 {
                    vec![self.arg(node)]
                } else {
                    self.word(node)
                }
            })
            .collect()
    }

    /// Returns an argument of a program as the strings it may be.
    ///
    /// A string the code writes out is taken as it is. Otherwise it is each
    /// string a name the code sets stands for. Failing that, it is the start it
    /// is known to have (`'/home/me/.ssh/' + name`), or a dynamic word.
    pub(super) fn word(&mut self, node: Node<'_>) -> Vec<Arg> {
        if node.kind() == node_kinds::STRING {
            if let Some(text) = self.value(node, 0) {
                return vec![Arg::Known(text)];
            }
        }
        let choices = self.read_arg(node);
        if choices.is_empty() {
            vec![Arg::Unknown(crate::shorten(self.text(node)))]
        } else {
            choices
        }
    }

    /// Runs the programs the words give, one for each choice of strings.
    pub(super) fn programs(&mut self, words: Vec<Vec<Arg>>) {
        let mut collapsed = Vec::new();
        let lists = crate::argument_lists(words, self.budget, &mut collapsed);
        self.keep_collapsed(collapsed);
        for list in lists {
            self.reading.acts.push(Act::Program(list));
        }
    }
}

/// Returns the value of the keyword argument `name`, when the call gives it.
fn keyword<'t>(args: &PythonArgs<'t>, name: &str) -> Option<Node<'t>> {
    args.keywords
        .iter()
        .find(|(keyword, _)| keyword == name)
        .map(|(_, value)| *value)
}

/// Whether `command` is a list or a tuple of words, not one string.
fn is_sequence(command: Node<'_>) -> bool {
    matches!(command.kind(), node_kinds::LIST | node_kinds::TUPLE)
}
