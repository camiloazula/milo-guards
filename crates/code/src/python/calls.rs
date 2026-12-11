//! What each Python call does to files and what it runs.

use tree_sitter::Node;

use crate::unit::Arg;
use crate::{mode, writes, Act, Ancestor};

use super::args::Args;
use super::encoding::declares_other_encoding;
use super::kinds::{kind, Kind};
use super::Reader;

impl Reader<'_> {
    pub(super) fn act(&mut self, act: Option<Act>) {
        self.reading.acts.extend(act);
    }

    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    pub(super) fn call<'t>(&mut self, call: Node<'t>, field: Option<&str>, above: &[Ancestor<'t>]) {
        let Some(function) = call.child_by_field_name("function") else {
            return;
        };
        let args = Args::read(call, self.src);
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
        // What starts a program is run from where `cwd` says.
        let before = self.reading.acts.len();
        match kind {
            Some(Kind::Remove) => {
                let target = self.target(&args, 0, &["path"]);
                self.act(target.map(Act::Remove));
            }
            Some(Kind::Copy) => {
                // The source of a copy is read, unless it is a URL.
                if !matches!(
                    name.as_deref(),
                    Some("urllib.request.urlretrieve" | "wget.download")
                ) {
                    // `copytree` reads a folder and all that is in it.
                    let tree = name.as_deref() == Some("shutil.copytree");
                    for source in self.read_target(&args, 0, &["src", "fsrc"]) {
                        self.reading.acts.push(if tree {
                            Act::ReadTree(source)
                        } else {
                            Act::Read(source)
                        });
                    }
                }
                let target = self.target(&args, 1, &["dst", "extract_dir", "filename", "out"]);
                self.act(target.map(Act::Write));
            }
            Some(Kind::Archive) => {
                let target = self.target(&args, 0, &["base_name"]);
                self.act(target.map(Act::Write));
                let nodes: Vec<Node<'t>> = [args.get(2, &["root_dir"]), args.get(3, &["base_dir"])]
                    .into_iter()
                    .flatten()
                    .collect();
                for source in self.read_nodes(&nodes) {
                    self.reading.acts.push(Act::ReadTree(source));
                }
            }
            Some(Kind::ReadFile) => {
                for source in self.read_target(&args, 0, &["filename"]) {
                    self.reading.acts.push(Act::Read(source));
                }
            }
            Some(Kind::NetRc) => {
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
            Some(Kind::Move) => {
                let from = self.target(&args, 0, &["src", "old"]);
                let to = self.target(&args, 1, &["dst", "new"]);
                self.act(from.zip(to).map(|(from, to)| Act::Move { from, to }));
            }
            Some(Kind::Link) => {
                let target = self.target(&args, 0, &["src"]);
                let link = self.target(&args, 1, &["dst"]);
                self.act(
                    target
                        .zip(link)
                        .map(|(target, link)| Act::Link { target, link }),
                );
            }
            Some(Kind::Write) => {
                let target = self.target(&args, 0, &["path", "base_name", "database"]);
                let memory = target.as_ref().and_then(Arg::known) == Some(":memory:");
                self.act(target.filter(|_| !memory).map(Act::Write));
            }
            Some(Kind::Chmod) => {
                let path = self.target(&args, 0, &["path"]);
                let mode = self.mode(&args, 1);
                self.act(path.map(|path| Act::Chmod { path, mode }));
            }
            Some(Kind::CopyMode) => {
                let path = self.target(&args, 1, &["dst"]);
                let mode = Arg::Unknown("the mode of another file".to_string());
                self.act(path.map(|path| Act::Chmod { path, mode }));
            }
            Some(Kind::FileInput) => self.file_input(&args, call),
            Some(Kind::Kill) => match args.get(0, &["pid", "pgid"]) {
                // `*args` may hold the process id, or come before it.
                _ if args.splat => self.reading.unread(self.text(call)),
                Some(node) => {
                    let pid = self.text(node);
                    self.reading.acts.push(crate::kill(pid));
                }
                None => {}
            },
            Some(Kind::Chown) => {
                let target = self.target(&args, 0, &["path"]);
                self.act(target.map(Act::Chown));
            }
            Some(Kind::Chdir) => {
                let target = self.target(&args, 0, &["path"]);
                self.act(target.map(Act::Chdir));
            }
            Some(Kind::Fchdir) => {
                self.act(Some(Act::Chdir(Arg::Unknown(crate::shorten(
                    self.text(call),
                )))));
            }
            Some(Kind::Code) => {
                let setup = name
                    .as_deref()
                    .is_some_and(|name| name.starts_with("timeit."));
                self.runs_code(&args, call, setup);
            }
            Some(Kind::Open) => {
                // No mode reads; a mode only known when it runs may write.
                let writes_file = match args.get(1, &["mode"]) {
                    Some(node) => self.value(node, 0).is_none_or(|mode| writes(Some(&mode))),
                    None => args.splat,
                };
                if writes_file {
                    let target = self.target(&args, 0, &["file", "filename", "name"]);
                    self.act(target.map(Act::Write));
                } else {
                    for source in self.read_target(&args, 0, &["file", "filename", "name"]) {
                        self.reading.acts.push(Act::Read(source));
                    }
                }
            }
            Some(Kind::OsOpen) => {
                let flags = args.get(1, &["flags"]);
                let reads = flags.is_some_and(|flags| {
                    self.text(flags) == "0"
                        || self.qualified(flags, 0).as_deref() == Some("os.O_RDONLY")
                });
                if reads {
                    for source in self.read_target(&args, 0, &["path"]) {
                        self.reading.acts.push(Act::Read(source));
                    }
                } else {
                    let target = self.target(&args, 0, &["path"]);
                    self.act(target.map(Act::Write));
                }
            }
            Some(Kind::Script) => {
                let command = self.target(&args, 0, &["command", "cmd"]);
                self.act(command.map(Act::Script));
            }
            Some(Kind::Subprocess) => self.subprocess(&args),
            Some(Kind::Exec) => {
                let words = self.argv(args.positional.clone());
                self.programs(words);
            }
            Some(Kind::Unread) => self.reading.unread(self.text(call)),
            Some(Kind::Eval) => {
                // The value of `eval` is a module or an object the reader
                // follows, if the call is not a statement of its own and is
                // not just printed, and comes back under no name.
                if name.as_deref() == Some("eval") && self.value_used(above) {
                    self.reading.unread(self.text(call));
                }
                self.eval(&args, call);
            }
            Some(Kind::Import | Kind::Getattr) => {
                // With a literal name the call is a name (`qualified`); the
                // rest is a lookup the reader cannot follow.
                if self.qualified(call, 0).is_none() {
                    self.reading.unread(self.text(call));
                } else {
                    // A module or call it names, handed on as a value.
                    self.used(call, field, above);
                }
            }
            None => {
                self.method(function, &args);
                // A call the reader does not know is given a path.
                if self.reading.acts.len() == before {
                    self.unmodeled(function, name.as_deref(), &args, call);
                }
            }
        }
        if matches!(kind, Some(Kind::Script | Kind::Subprocess | Kind::Exec)) {
            self.environed(&args, before);
            self.within(&args, before);
        }
    }

    /// `fileinput.input(files, inplace=True)` and `fileinput.FileInput(…)`:
    /// with `inplace` on (or only known when it runs) each file is rewritten
    /// as `sed -i` does it, so each is a write. Files given as anything but a
    /// string or a list of strings, or not given (they then come from the
    /// arguments of the script), are only known when it runs.
    pub(super) fn file_input(&mut self, args: &Args<'_>, call: Node<'_>) {
        let inplace = match args.get(1, &["inplace"]) {
            // The default only reads.
            None => args.splat,
            Some(node) => !matches!(self.text(node), "False" | "None" | "0"),
        };
        if !inplace {
            // Each file named is read, as `cat` does; none reads the files
            // the line names in the arguments of the script, which are only
            // known when it runs.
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
        if !matches!(files.kind(), "list" | "tuple") {
            if matches!(files.kind(), "string" | "concatenated_string") {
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
            .filter(|element| element.kind() != "comment")
            .collect();
        if elements.is_empty()
            || elements
                .iter()
                .any(|element| element.kind() == "list_splat")
        {
            self.reading.unread(self.text(call));
            return;
        }
        for element in elements {
            let target = self.arg(element);
            self.reading.acts.push(Act::Write(target));
        }
    }

    /// Run what the call at `before` added from the directory its `cwd` names:
    /// as if the line had gone there first. A directory only known when it
    /// runs cannot be told, so the call is `unknown` besides.
    pub(super) fn within(&mut self, args: &Args<'_>, before: usize) {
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

    /// The text of a string literal handed on as code. A bytes literal is
    /// decoded by the coding line it holds (`exec(b"# coding: utf-7…")`), a
    /// text the reader reads as UTF-8: one that names another encoding is
    /// code only known when it runs.
    pub(super) fn code_literal(&mut self, node: Node<'_>) -> Option<String> {
        let text = self.value(node, 0)?;
        (!(self.is_bytes(node) && declares_other_encoding(&text))).then_some(text)
    }

    /// Whether a string literal, or one of the pieces of a concatenation, is
    /// bytes (`b"…"`, `rb"…"`).
    pub(super) fn is_bytes(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node.children(&mut cursor).collect();
        match node.kind() {
            "string" => parts.iter().any(|part| {
                part.kind() == "string_start" && self.text(*part).to_ascii_lowercase().contains('b')
            }),
            _ => parts.iter().any(|part| self.is_bytes(*part)),
        }
    }

    /// Whether the value of `eval(…)` is used: it is anything but a
    /// statement of its own or an argument of `print`, which does nothing
    /// with it.
    pub(super) fn value_used(&mut self, above: &[Ancestor<'_>]) -> bool {
        let mut at = above.len();
        while let Some(parent) = at.checked_sub(1).and_then(|index| above.get(index)) {
            match parent.node.kind() {
                "parenthesized_expression" => at -= 1,
                "expression_statement" => return false,
                "argument_list" => {
                    let printed = at
                        .checked_sub(2)
                        .and_then(|index| above.get(index))
                        .filter(|outer| outer.node.kind() == "call")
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

    /// `eval("…")` and `exec("…")` run code that is read as Python;
    /// anything else is code only known when it runs.
    pub(super) fn eval(&mut self, args: &Args<'_>, call: Node<'_>) {
        match args.positional.first().and_then(|node| match node.kind() {
            "string" | "concatenated_string" => self.code_literal(*node),
            _ => None,
        }) {
            Some(text) => self.literal_code(text, call),
            None => self.reading.unread(self.text(call)),
        }
    }

    /// `timeit.timeit(stmt, setup)`, `cProfile.run(statement)`:
    /// the code they run is read as Python when it is a literal, a callable
    /// (`lambda`) is walked where it is written, and anything else (a name, a
    /// computed string, `*args`) is code only known when it runs.
    pub(super) fn runs_code(&mut self, args: &Args<'_>, call: Node<'_>, setup: bool) {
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
                "lambda" => {}
                "string" | "concatenated_string" => match self.code_literal(node) {
                    Some(text) => self.literal_code(text, call),
                    None => unread = true,
                },
                _ => unread = true,
            }
        }
        if unread {
            self.reading.unread(self.text(call));
        }
    }

    /// The mode argument of a `chmod`, in octal when the code gives a number.
    pub(super) fn mode(&mut self, args: &Args<'_>, at: usize) -> Arg {
        match args.get(at, &["mode"]) {
            Some(node) => {
                let text = self.text(node);
                match mode(text) {
                    Some(octal) if node.kind() == "integer" => Arg::Known(octal),
                    _ => Arg::Unknown(crate::shorten(text)),
                }
            }
            None => Arg::Unknown("mode".to_string()),
        }
    }

    /// `subprocess.run(["rm", "-rf", "~"])` runs the program; with a shell,
    /// or a string, the command line is read as a script.
    pub(super) fn subprocess(&mut self, args: &Args<'_>) {
        // `*args` and `**options` may hold the program, `cwd`, `executable`;
        // so may the positional arguments of `Popen` after the first
        // (`bufsize`, `executable`, ...).
        if args.splat || args.positional.len() > 1 {
            self.reading
                .unread("subprocess call with arguments passed on");
            if args.get(0, &["args"]).is_none() {
                return;
            }
        }
        let Some(command) = args.get(0, &["args"]) else {
            return;
        };
        let shell = args
            .keywords
            .iter()
            .find(|(name, _)| name == "shell")
            .map(|(_, value)| *value);
        let shell = shell.is_some_and(|value| !matches!(self.text(value), "False" | "None" | "0"));
        // `executable=` is the program that runs, whatever the first word of
        // the command says (with a shell, the shell is that program).
        let executable = args
            .keywords
            .iter()
            .find(|(name, _)| name == "executable")
            .map(|(_, value)| *value)
            .filter(|value| self.text(*value) != "None");
        if let Some(executable) = executable {
            let program = self.arg(executable);
            if shell || program.known().is_none() {
                self.reading.unread(self.text(executable));
            } else if matches!(command.kind(), "list" | "tuple") {
                let mut cursor = command.walk();
                let elements: Vec<Node<'_>> = command
                    .named_children(&mut cursor)
                    .filter(|element| element.kind() != "comment")
                    .collect();
                if elements
                    .iter()
                    .any(|element| element.kind() == "list_splat")
                {
                    self.reading.unread(self.text(command));
                    return;
                }
                let mut words = vec![vec![program]];
                words.extend(elements.into_iter().skip(1).map(|node| self.word(node)));
                self.programs(words);
            } else {
                self.reading.acts.push(Act::Program(vec![program]));
            }
            return;
        }
        if matches!(command.kind(), "list" | "tuple") {
            let mut cursor = command.walk();
            let elements: Vec<Node<'_>> = command
                .named_children(&mut cursor)
                .filter(|element| element.kind() != "comment")
                .collect();
            if elements
                .iter()
                .any(|element| matches!(element.kind(), "list_splat"))
            {
                self.reading.unread(self.text(command));
                return;
            }
            if shell {
                if let Some(first) = elements.first() {
                    let script = self.arg(*first);
                    self.reading.acts.push(Act::Script(script));
                }
            } else {
                let words = self.argv(elements);
                self.programs(words);
            }
        } else {
            let script = self.arg(command);
            self.reading.acts.push(Act::Script(script));
        }
    }

    /// The words of a call that starts a program: the first is the program,
    /// as the code gives it, and each of the others is read as a path is.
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

    /// An argument of a program as the strings it may be: a string the code
    /// writes out as it is; else each string a name the code sets stands for,
    /// the start it is known to have (`'/home/me/.ssh/' + name`), or a word
    /// only known when the code runs.
    pub(super) fn word(&mut self, node: Node<'_>) -> Vec<Arg> {
        if node.kind() == "string" {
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

    /// Run the programs the words give, one for each choice of strings.
    pub(super) fn programs(&mut self, words: Vec<Vec<Arg>>) {
        let mut collapsed = Vec::new();
        let lists = crate::argument_lists(words, self.budget, &mut collapsed);
        self.keep_collapsed(collapsed);
        for list in lists {
            self.reading.acts.push(Act::Program(list));
        }
    }

    /// Keep the paths of the words a bound made ones only known when the
    /// code runs (see [`crate::Collapsed`]).
    pub(super) fn keep_collapsed(&mut self, collapsed: Vec<Arg>) {
        for path in collapsed {
            self.collapsed.keep(&mut self.reading.acts, path);
        }
    }
}
