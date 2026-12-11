//! What each JavaScript call does to files and what it runs.

use tree_sitter::Node;

use crate::unit::{Arg, MAX_TREE_DEPTH};
use crate::{mode, writes, Act, Ancestor, Language};

use super::args::{require_source, value_used, Args};
use super::kinds::{kind, module, readable_member, Kind};
use super::tables::{SHELLS, WRITE_OPTIONS};
use super::Reader;

impl Reader<'_> {
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    pub(super) fn call<'t>(&mut self, call: Node<'t>, field: Option<&str>, above: &[Ancestor<'t>]) {
        let function = if call.kind() == "new_expression" {
            call.child_by_field_name("constructor")
        } else {
            call.child_by_field_name("function")
        };
        let Some(function) = function else {
            return;
        };
        // `x.constructor('code')()` builds a function from a string.
        if function.kind() == "member_expression"
            && function
                .child_by_field_name("property")
                .is_some_and(|property| self.text(property) == "constructor")
        {
            self.reading.unread(self.text(call));
        }
        let args = Args::read(call);
        let name = self.qualified(function, 0);
        // The web's `setTimeout('code')` and `setInterval('code')` run a
        // string as code, and Deno follows it (node and bun throw): code the
        // reader would have to take from the string, so a first argument that
        // is, or may be, a string is code it does not read. A function (a
        // name, an arrow, a call) is walked where it is written. Handed on
        // with `.call`, `.apply` or `.bind` the argument is not the first.
        if let Some(name) = name.as_deref() {
            let base = name
                .strip_suffix(".call")
                .or_else(|| name.strip_suffix(".apply"))
                .or_else(|| name.strip_suffix(".bind"));
            let timer = |name: &str| matches!(name, "setTimeout" | "setInterval");
            let first = call.child_by_field_name("arguments").and_then(|list| {
                let mut cursor = list.walk();
                let mut parts = list.named_children(&mut cursor);
                parts.find(|node| node.kind() != "comment")
            });
            let text = first.is_some_and(|node| {
                matches!(
                    node.kind(),
                    "string" | "template_string" | "binary_expression" | "spread_element"
                )
            });
            if base.is_some_and(timer) || (timer(name) && text) {
                self.reading.unread(self.text(call));
            }
        }
        if name.as_deref() == Some("Deno.env.set")
            || (name.as_deref() == Some("Object.assign")
                && args
                    .positional
                    .first()
                    .is_some_and(|first| self.is_environment(*first)))
        {
            self.reading.acts.push(Act::Environment);
        }
        // What starts a program is run from where `cwd` says.
        let before = self.reading.acts.len();
        let mut cwd = None;
        // `require.call(null, 'fs')` and `process.getBuiltinModule('fs')` are
        // calls of `require` too.
        let requires = require_source(name.as_deref(), &args);
        let kind = if requires.is_some() {
            Some(Kind::Require)
        } else {
            name.as_deref().and_then(kind)
        };
        match kind {
            Some(Kind::Remove) => {
                let target = self.target(&args, 0);
                self.act(target.map(Act::Remove));
            }
            Some(Kind::Write) => {
                let target = self.target(&args, 0);
                self.act(target.map(Act::Write));
            }
            Some(Kind::Copy) => {
                // `cp` and `cpSync` copy a folder and all that is in it, and
                // so does `fs-extra`'s `copy`.
                let call = name.as_deref().unwrap_or_default();
                let tree = call.starts_with("fs-extra.copy")
                    || matches!(call.rsplit('.').next(), Some("cp" | "cpSync"));
                for source in self.read_target(&args, 0) {
                    self.reading.acts.push(if tree {
                        Act::ReadTree(source)
                    } else {
                        Act::Read(source)
                    });
                }
                let target = self.target(&args, 1);
                self.act(target.map(Act::Write));
            }
            Some(Kind::Move) => {
                let from = self.target(&args, 0);
                let to = self.target(&args, 1);
                self.act(from.zip(to).map(|(from, to)| Act::Move { from, to }));
            }
            Some(Kind::Link) => {
                let target = self.target(&args, 0);
                let link = self.target(&args, 1);
                self.act(
                    target
                        .zip(link)
                        .map(|(target, link)| Act::Link { target, link }),
                );
            }
            Some(Kind::Chmod) => {
                let path = self.target(&args, 0);
                let mode = args.get(1).map_or_else(
                    || Arg::Unknown("mode".to_string()),
                    |node| match (node.kind(), mode(self.text(node))) {
                        ("number", Some(octal)) => Arg::Known(octal),
                        _ => Arg::Unknown(crate::shorten(self.text(node))),
                    },
                );
                self.act(path.map(|path| Act::Chmod { path, mode }));
            }
            Some(Kind::Chown) => {
                let target = self.target(&args, 0);
                self.act(target.map(Act::Chown));
            }
            Some(Kind::Chdir) => {
                let target = self.target(&args, 0);
                self.act(target.map(Act::Chdir));
            }
            Some(Kind::Kill) => match args.get(0) {
                // A spread may hold the process id, or come before it.
                _ if args.splat => self.reading.unread(self.text(call)),
                Some(node) => {
                    let pid = self.text(node);
                    self.reading.acts.push(crate::kill(pid));
                }
                None => {}
            },
            Some(Kind::Open) => {
                // No flags reads; flags only known when it runs may write.
                let writes_file = match args.get(1) {
                    Some(node) => self.literal(node).is_none_or(|flags| writes(Some(&flags))),
                    None => args.splat,
                };
                self.open_file(&args, writes_file);
            }
            Some(Kind::ReadFile) => {
                let writes_file = match args.get(1) {
                    Some(node) => self.read_flag_writes(node),
                    None => args.splat,
                };
                self.open_file(&args, writes_file);
            }
            Some(Kind::DenoOpen) => {
                let writes_file = match args.get(1) {
                    Some(node) if node.kind() == "object" => self.options_write(node),
                    Some(_) => true,
                    None => args.splat,
                };
                self.open_file(&args, writes_file);
            }
            Some(Kind::BunWrite) => {
                let target = match args.get(0) {
                    Some(node) => match self.constructed(node, "Bun.file") {
                        Some(inner) => self.target(&inner, 0),
                        None => Some(self.arg(node)),
                    },
                    None => self.target(&args, 0),
                };
                self.act(target.map(Act::Write));
            }
            Some(Kind::BunFile) => {
                for source in self.read_target(&args, 0) {
                    self.reading.acts.push(Act::Read(source));
                }
            }
            Some(Kind::Script) => {
                let command = self.target(&args, 0);
                self.act(command.map(Act::Script));
                cwd = self.cwd(args.get(1));
                self.foreign_shell(args.get(1), call);
                // `` $`…`.cwd(dir) ``
                if cwd.is_none() && matches!(name.as_deref(), Some("Bun.$" | "zx.$")) {
                    cwd = self.chained_cwd(field, above);
                }
            }
            Some(Kind::Spawn) => cwd = self.spawn(&args, call),
            Some(Kind::Fork) => self.fork(&args, call),
            Some(Kind::Shelljs) => {
                let program = name.as_deref().and_then(|name| name.rsplit('.').next());
                let mut words = vec![vec![Arg::Known(program.unwrap_or_default().to_string())]];
                for node in &args.positional {
                    if node.kind() == "array" {
                        words.extend(self.words(*node));
                    } else {
                        words.push(self.word(*node));
                    }
                }
                self.programs(words);
            }
            Some(Kind::DenoCommand) if args.splat => self.reading.unread(self.text(call)),
            Some(Kind::DenoCommand) => {
                let program = args.get(0).map(|node| self.arg(node));
                let options = args.get(1).filter(|node| node.kind() == "object");
                let mut words: Vec<Vec<Arg>> = program.into_iter().map(|word| vec![word]).collect();
                if let Some(list) = options.and_then(|options| self.property(options, "args")) {
                    words.extend(self.words(list));
                }
                self.programs(words);
                cwd = self.cwd(args.get(1));
            }
            Some(Kind::Argv) => {
                let first = args.get(0);
                let list = match first {
                    Some(node) if node.kind() == "array" => Some(node),
                    Some(node) if node.kind() == "object" => self.property(node, "cmd"),
                    _ => None,
                };
                // `Bun.spawn(argv, { cwd })` and `Deno.run({ cmd, cwd })`.
                cwd = match first {
                    Some(node) if node.kind() == "object" => self.cwd(Some(node)),
                    _ => self.cwd(args.get(1)),
                };
                match list {
                    Some(list) => {
                        let words = self.words(list);
                        self.programs(words);
                    }
                    None => self.reading.unread(self.text(call)),
                }
            }
            Some(Kind::Unread) => self.reading.unread(self.text(call)),
            Some(Kind::Eval) => {
                // The value of the code is a module or an object the reader
                // follows, if the call is not a statement of its own, and
                // comes back under no name.
                if value_used(above) {
                    self.reading.unread(self.text(call));
                }
                let literal = args
                    .get(0)
                    .filter(|node| node.kind() == "string")
                    .and_then(|node| self.value(node, 0));
                match literal {
                    Some(text) => {
                        if self.shares_names(&text) {
                            self.shared = true;
                            self.reading.unread(self.text(call));
                        }
                        self.reading
                            .acts
                            .push(Act::Code(Language::JavaScript, text));
                    }
                    None => self.reading.unread(self.text(call)),
                }
            }
            Some(Kind::Require) => {
                let source = requires.and_then(|found| found.0).or_else(|| args.get(0));
                // Code from the network, or from a file outside the workspace.
                let specifier = source.and_then(|node| self.literal(node));
                if let Some(act) = specifier
                    .as_deref()
                    .and_then(|specifier| crate::loads(specifier, self.text(call)))
                {
                    self.reading.acts.push(act);
                }
                if source.is_none_or(|node| self.literal(node).is_none()) {
                    self.reading.unread(self.text(call));
                } else if self.escapes(call, field, above) {
                    // The module, handed on as a value, unless it is called
                    // on the spot and is a function that starts a program:
                    // `require('cross-spawn')('ls')` is read as that call.
                    let called = field == Some("function")
                        && above
                            .last()
                            .is_some_and(|parent| parent.node.kind() == "call_expression")
                        && source
                            .and_then(|node| self.literal(node))
                            .is_some_and(|module| {
                                matches!(module.as_str(), "cross-spawn" | "execa")
                            });
                    if !called {
                        self.reading.unread(self.text(call));
                    }
                } else if let Some(parent) = above
                    .last()
                    .filter(|parent| parent.node.kind() == "member_expression")
                    .filter(|_| field == Some("object"))
                {
                    // `require('cross-spawn').call(null, 'rm')`: a function
                    // that starts a program, and a member of it that is not
                    // a call the reader reads.
                    let loaded = source
                        .and_then(|node| self.literal(node))
                        .map(|loaded| module(&loaded));
                    let property = parent.node.child_by_field_name("property");
                    if let (Some(loaded), Some(property)) = (loaded, property) {
                        if matches!(loaded.as_str(), "cross-spawn" | "execa")
                            && !readable_member(&loaded, self.text(property))
                        {
                            self.reading.unread(self.text(parent.node));
                        }
                    }
                }
            }
            None => {
                self.method(function, name.as_deref(), call);
                // A call the reader does not know is given a path.
                if self.reading.acts.len() == before {
                    self.unmodeled(function, name.as_deref(), &args, call);
                }
            }
        }
        if matches!(
            kind,
            Some(Kind::Script | Kind::Spawn | Kind::Fork | Kind::DenoCommand | Kind::Argv)
        ) {
            self.environed(&args, before);
        }
        self.within(cwd, before);
        // `import(x)`: a module loaded where the reader cannot follow it,
        // unless it is awaited, which `qualified` follows.
        if self.text(function) == "import" {
            let awaited = above
                .last()
                .is_some_and(|parent| parent.node.kind() == "await_expression");
            let specifier = args.get(0).and_then(|node| self.literal(node));
            // Code from the network, or from a file outside the workspace.
            if let Some(act) = specifier
                .as_deref()
                .and_then(|specifier| crate::loads(specifier, self.text(call)))
            {
                self.reading.acts.push(act);
            }
            // The code in a `data:` URL runs where it is written.
            let data = specifier.as_deref().is_some_and(crate::data_url);
            // A module named by a value only known when it runs is code the
            // reader cannot follow, awaited or not.
            if specifier.is_none() || !awaited || data || self.escapes(call, field, above) {
                self.reading.unread(self.text(call));
            }
        }
    }

    /// Run what the call at `before` added from the directory `cwd` names: as
    /// if the line had gone there first. A directory only known when it runs
    /// cannot be told, so the call is `unknown` besides.
    pub(super) fn within(&mut self, cwd: Option<Arg>, before: usize) {
        let Some(dir) = cwd else {
            return;
        };
        let acts = self.reading.acts.split_off(before);
        match dir {
            dir @ Arg::Known(_) => self.reading.acts.push(Act::In(dir, acts)),
            other => {
                self.reading.unread(other.text());
                self.reading.acts.extend(acts);
            }
        }
    }

    /// The `cwd` of an options object: `None` when it has none (or is
    /// `null`), a directory only known when it runs when it is not a plain
    /// value, or the options are not an object literal.
    pub(super) fn cwd(&mut self, options: Option<Node<'_>>) -> Option<Arg> {
        let options = options?;
        match options.kind() {
            "object" => {}
            // A callback, not options.
            "arrow_function" | "function_expression" | "function" => return None,
            _ => return Some(Arg::Unknown(crate::shorten(self.text(options)))),
        }
        let unknown = || Some(Arg::Unknown("cwd".to_string()));
        let mut cursor = options.walk();
        let members: Vec<Node<'_>> = options.named_children(&mut cursor).collect();
        let mut found = None;
        for member in members {
            match member.kind() {
                "comment" => {}
                "pair" => {
                    let Some(key) = member.child_by_field_name("key") else {
                        return unknown();
                    };
                    let name = match key.kind() {
                        "property_identifier" => self.text(key).to_string(),
                        "string" => match self.literal(key) {
                            Some(name) => name,
                            None => return unknown(),
                        },
                        _ => return unknown(),
                    };
                    if name == "cwd" {
                        found = match member.child_by_field_name("value") {
                            Some(value) if matches!(self.text(value), "undefined" | "null") => None,
                            Some(value) => Some(self.arg(value)),
                            None => return unknown(),
                        };
                    }
                }
                "shorthand_property_identifier" if self.text(member) != "cwd" => {}
                // `{ cwd }`, a method or accessor named `cwd`, a spread or a
                // computed name.
                "method_definition"
                    if member
                        .child_by_field_name("name")
                        .is_some_and(|name| self.text(name) != "cwd") => {}
                _ => return unknown(),
            }
        }
        found
    }

    /// The directory a call on the result of `` $`…` `` is told to work in
    /// by a `.cwd(dir)` after it, however many other methods come between.
    pub(super) fn chained_cwd(
        &mut self,
        field: Option<&str>,
        above: &[Ancestor<'_>],
    ) -> Option<Arg> {
        let mut field = field;
        let mut at = above.len();
        let mut found = None;
        while at >= 2 {
            let (member, outer) = (above[at - 1], above[at - 2]);
            if member.node.kind() != "member_expression"
                || field != Some("object")
                || member.field != Some("function")
                || outer.node.kind() != "call_expression"
            {
                break;
            }
            let method = member
                .node
                .child_by_field_name("property")
                .map(|property| self.text(property));
            if method == Some("cwd") {
                let args = Args::read(outer.node);
                found = Some(match args.get(0) {
                    Some(node) => self.arg(node),
                    None => Arg::Unknown("cwd".to_string()),
                });
            }
            field = outer.field;
            at -= 2;
        }
        found
    }

    /// `{ shell: '/usr/bin/python3' }` runs that program with `-c LINE`,
    /// which reads the line its own way: unlike a POSIX shell it is not read.
    pub(super) fn foreign_shell(&mut self, options: Option<Node<'_>>, call: Node<'_>) {
        let Some(options) = options.filter(|options| options.kind() == "object") else {
            return;
        };
        let Some(shell) = self.property(options, "shell") else {
            return;
        };
        let posix = match shell.kind() {
            "true" | "false" => true,
            "string" | "template_string" => self.literal(shell).is_some_and(|program| {
                program
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| SHELLS.contains(&name))
            }),
            _ => false,
        };
        if !posix {
            self.reading.unread(self.text(call));
        }
    }

    /// Whether the options of a call that reads a file open it for writing:
    /// a `flag` (`flags` for a stream) that writes, or one only known when it
    /// runs, in an object literal. A string is the encoding and a callback
    /// is not options; any other value, or an object with a spread, a
    /// computed name or a method of that name, may hold a flag.
    pub(super) fn read_flag_writes(&mut self, options: Node<'_>) -> bool {
        match options.kind() {
            "string" | "template_string" => return self.literal(options).is_none(),
            "arrow_function" | "function_expression" | "function" | "null" | "undefined" => {
                return false
            }
            "object" => {}
            _ => return true,
        }
        let mut cursor = options.walk();
        let members: Vec<Node<'_>> = options.named_children(&mut cursor).collect();
        members.into_iter().any(|member| match member.kind() {
            "comment" => false,
            "pair" => {
                let name = member
                    .child_by_field_name("key")
                    .and_then(|key| match key.kind() {
                        "property_identifier" => Some(self.text(key).to_string()),
                        "string" => self.literal(key),
                        _ => None,
                    });
                match name.as_deref() {
                    Some("flag" | "flags") => member
                        .child_by_field_name("value")
                        .and_then(|value| self.literal(value))
                        .is_none_or(|flags| writes(Some(&flags))),
                    Some(_) => false,
                    None => true,
                }
            }
            "shorthand_property_identifier" => matches!(self.text(member), "flag" | "flags"),
            "method_definition" => member
                .child_by_field_name("name")
                .is_none_or(|name| match name.kind() {
                    "property_identifier" => matches!(self.text(name), "flag" | "flags"),
                    "string" => self
                        .literal(name)
                        .is_none_or(|name| matches!(name.as_str(), "flag" | "flags")),
                    _ => true,
                }),
            _ => true,
        })
    }

    /// Whether the options object of `Deno.open` turns a way of writing on:
    /// a property that is not plainly `false`.
    pub(super) fn options_write(&mut self, options: Node<'_>) -> bool {
        let mut cursor = options.walk();
        let pairs: Vec<Node<'_>> = options.named_children(&mut cursor).collect();
        pairs.into_iter().any(|pair| match pair.kind() {
            "pair" => {
                let key = pair
                    .child_by_field_name("key")
                    .map(|key| self.text(key).trim_matches(['"', '\'']));
                let on = pair
                    .child_by_field_name("value")
                    .is_some_and(|value| self.text(value) != "false");
                key.is_some_and(|key| WRITE_OPTIONS.contains(&key)) && on
            }
            "shorthand_property_identifier" => WRITE_OPTIONS.contains(&self.text(pair)),
            _ => true,
        })
    }

    /// The words of an array literal, each as the strings it may be (see
    /// [`Self::word`]).
    pub(super) fn words(&mut self, list: Node<'_>) -> Vec<Vec<Arg>> {
        self.words_at(list, 0)
    }

    /// [`Self::words`], `level` arrays deep: a spread of an array literal is
    /// the words of that array, and a spread of anything else is a word only
    /// known when the code runs.
    pub(super) fn words_at(&mut self, list: Node<'_>, level: usize) -> Vec<Vec<Arg>> {
        if list.kind() != "array" || level > MAX_TREE_DEPTH {
            return vec![vec![Arg::Unknown(crate::shorten(self.text(list)))]];
        }
        let mut cursor = list.walk();
        let elements: Vec<Node<'_>> = list.named_children(&mut cursor).collect();
        let mut words = Vec::new();
        for element in elements {
            if element.kind() == "comment" {
                continue;
            }
            if element.kind() != "spread_element" {
                words.push(self.word(element));
                continue;
            }
            match element.named_child(0) {
                Some(inner) if inner.kind() == "array" => {
                    words.extend(self.words_at(inner, level + 1));
                }
                _ => words.push(vec![Arg::Unknown(crate::shorten(self.text(element)))]),
            }
        }
        words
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
        let choices = self.read_node(node);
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

    /// `fork('worker.js', ['arg'], { cwd })` runs node on the module, a file
    /// of the workspace's own as `node worker.js` is. Not so when the module
    /// is a word that is only known when it runs or starts with `-` (node
    /// reads it as an option: `fork('-e', ['code'])` runs the code), or when
    /// the options name the program (`execPath`) or the options it is run
    /// with (`execArgv`: `['-e', 'code']`), or are not an object literal that
    /// shows what it holds.
    pub(super) fn fork(&mut self, args: &Args<'_>, call: Node<'_>) {
        let module = args.get(0).and_then(|node| self.value(node, 0));
        // A module outside the workspace is not the workspace's own code.
        if let Some(act) = module
            .as_deref()
            .and_then(|module| crate::loads(module, self.text(call)))
        {
            self.reading.acts.push(act);
        }
        let mut reads = module.is_some_and(|module| !module.starts_with('-')) && !args.splat;
        for node in args.positional.iter().skip(1) {
            match node.kind() {
                "array" => {}
                "object" => reads &= self.fork_options(*node),
                _ => reads = false,
            }
        }
        if !reads {
            self.reading.unread(self.text(call));
        }
    }

    /// Whether the options of a `fork` leave the program and its options as
    /// they are: an object literal with no `execPath` or `execArgv`, and no
    /// member that could be one (a spread, a computed name, a method).
    pub(super) fn fork_options(&mut self, options: Node<'_>) -> bool {
        let mut cursor = options.walk();
        let members: Vec<Node<'_>> = options.named_children(&mut cursor).collect();
        members.into_iter().all(|member| match member.kind() {
            "comment" => true,
            "pair" => {
                let name = member
                    .child_by_field_name("key")
                    .and_then(|key| match key.kind() {
                        "property_identifier" => Some(self.text(key).to_string()),
                        "string" => self.literal(key),
                        _ => None,
                    });
                name.is_some_and(|name| !matches!(name.as_str(), "execPath" | "execArgv"))
            }
            "shorthand_property_identifier" => {
                !matches!(self.text(member), "execPath" | "execArgv")
            }
            _ => false,
        })
    }

    /// `spawn('rm', ['-rf', '~'])` runs the program; with `{ shell: … }`
    /// the command and its arguments are one command line a shell reads.
    /// Gives the directory its options start it in.
    pub(super) fn spawn(&mut self, args: &Args<'_>, call: Node<'_>) -> Option<Arg> {
        // A spread may hold the program, its arguments or the options, and
        // may come before any of them: the call is not read.
        if args.splat {
            self.reading.unread(self.text(call));
            return None;
        }
        let command = args.get(0)?;
        let program = self.arg(command);
        let mut words = vec![vec![program]];
        let mut options = None;
        // Options that are not an object literal may name any directory.
        let mut loose = false;
        for node in args.positional.iter().skip(1) {
            match node.kind() {
                "object" => options = Some(*node),
                "array" => words.extend(self.words(*node)),
                "arrow_function" | "function_expression" | "function" => {}
                _ => {
                    loose = true;
                    words.extend(self.words(*node));
                }
            }
        }
        self.foreign_shell(options, call);
        let shell = options.is_some_and(|options| self.property(options, "shell").is_some());
        if shell {
            let mut collapsed = Vec::new();
            let lists = crate::argument_lists(words, self.budget, &mut collapsed);
            self.keep_collapsed(collapsed);
            for words in lists {
                let known = words.iter().all(|word| word.known().is_some());
                let line = words.iter().map(Arg::text).collect::<Vec<_>>().join(" ");
                let script = if known {
                    Arg::Known(line)
                } else {
                    Arg::Unknown(crate::shorten(&line))
                };
                self.reading.acts.push(Act::Script(script));
            }
        } else {
            self.programs(words);
        }
        if loose {
            Some(Arg::Unknown("options".to_string()))
        } else {
            self.cwd(options)
        }
    }
}
