//! What each JavaScript call does to files and what it runs.

use tree_sitter::Node;

use crate::act_sink::ActSink;
use crate::arg::Arg;
use crate::file_ops::apply_file_op;
use crate::parse_budget::MAX_TREE_DEPTH;
use crate::{mode, writes, Act, Ancestor, Language};

use super::args::Source;
use super::args::{require_source, value_used, JavaScriptArgs};
use super::call_kinds::{kind, module, readable_member, JavaScriptCallKind};
use super::node_kinds;
use super::tables::{SHELLS, WRITE_OPTIONS};
use super::JavaScriptReader;

/// A call being read: its node, its arguments, and what it calls.
///
/// It also holds the dotted name of what it calls, when it has one. It holds
/// the module it requires, when it is a `require`.
struct JavaScriptCall<'t> {
    node: Node<'t>,
    /// The node of what it calls.
    function: Node<'t>,
    args: JavaScriptArgs<'t>,
    name: Option<String>,
    requires: Option<Source<'t>>,
}

impl JavaScriptReader<'_> {
    /// Reads a call: what it does to files and what it runs.
    pub(super) fn call<'t>(&mut self, node: Node<'t>, field: Option<&str>, above: &[Ancestor<'t>]) {
        let function = if node.kind() == node_kinds::NEW_EXPRESSION {
            node.child_by_field_name("constructor")
        } else {
            node.child_by_field_name("function")
        };
        let Some(function) = function else {
            return;
        };
        // `x.constructor('code')()` builds a function from a string.
        if function.kind() == node_kinds::MEMBER_EXPRESSION
            && function
                .child_by_field_name("property")
                .is_some_and(|property| self.text(property) == "constructor")
        {
            self.reading.unread(self.text(node));
        }
        let args = JavaScriptArgs::read(node);
        let name = self.qualified(function, 0);
        self.timer_code(node, name.as_deref());
        self.note_environment(name.as_deref(), &args);
        // What starts a program is run from where `cwd` says.
        let before = self.reading.acts.len();
        // `require.call(null, 'fs')` and `process.getBuiltinModule('fs')` are
        // calls of `require` too.
        let requires = require_source(name.as_deref(), &args);
        let kind = if requires.is_some() {
            Some(JavaScriptCallKind::Require)
        } else {
            name.as_deref().and_then(kind)
        };
        let call = JavaScriptCall {
            node,
            function,
            args,
            name,
            requires,
        };
        let cwd = match kind {
            Some(JavaScriptCallKind::Script) => self.on_script(&call, field, above),
            Some(JavaScriptCallKind::Spawn) => self.spawn(&call.args, node),
            Some(JavaScriptCallKind::DenoCommand) => self.on_deno_command(&call),
            Some(JavaScriptCallKind::Argv) => self.on_argv(&call),
            _ => {
                self.on_kind(kind, &call, field, above, before);
                None
            }
        };
        if matches!(
            kind,
            Some(
                JavaScriptCallKind::Script
                    | JavaScriptCallKind::Spawn
                    | JavaScriptCallKind::Fork
                    | JavaScriptCallKind::DenoCommand
                    | JavaScriptCallKind::Argv
            )
        ) {
            self.wrap_in_env(&call.args, before);
        }
        self.wrap_in_cwd(cwd, before);
        if self.text(function) == "import" {
            self.dynamic_import(&call, field, above);
        }
    }

    /// Notes the code that `setTimeout('code')` and `setInterval('code')` may run.
    ///
    /// They may run a string as code.
    ///
    /// The web runs it, and Deno follows (node and bun throw). The reader would
    /// have to take that code from the string. So a first argument that is, or
    /// may be, a string is code it does not read. A function (a name, an arrow,
    /// a call) is walked where it is written. Handed on with `.call`, `.apply`
    /// or `.bind` the argument is not the first.
    fn timer_code(&mut self, node: Node<'_>, name: Option<&str>) {
        let Some(name) = name else {
            return;
        };
        let base = name
            .strip_suffix(".call")
            .or_else(|| name.strip_suffix(".apply"))
            .or_else(|| name.strip_suffix(".bind"));
        let timer = |name: &str| matches!(name, "setTimeout" | "setInterval");
        let first = node.child_by_field_name("arguments").and_then(|list| {
            let mut cursor = list.walk();
            let mut parts = list.named_children(&mut cursor);
            parts.find(|node| node.kind() != node_kinds::COMMENT)
        });
        let text = first.is_some_and(|node| {
            matches!(
                node.kind(),
                node_kinds::STRING
                    | node_kinds::TEMPLATE_STRING
                    | node_kinds::BINARY_EXPRESSION
                    | node_kinds::SPREAD_ELEMENT
            )
        });
        if base.is_some_and(timer) || (timer(name) && text) {
            self.reading.unread(self.text(node));
        }
    }

    /// Notes an act for a call that changes the environment.
    fn note_environment(&mut self, name: Option<&str>, args: &JavaScriptArgs<'_>) {
        if name == Some("Deno.env.set")
            || (name == Some("Object.assign")
                && args
                    .positional
                    .first()
                    .is_some_and(|first| self.is_environment(*first)))
        {
            self.reading.acts.push(Act::Environment);
        }
    }

    /// Reads a call whose kind the table knows, with no folder of its own.
    ///
    /// The count `before` is how many acts there were before the call.
    fn on_kind<'t>(
        &mut self,
        kind: Option<JavaScriptCallKind>,
        call: &JavaScriptCall<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
        before: usize,
    ) {
        match kind {
            Some(JavaScriptCallKind::File(op)) => apply_file_op(self, op, &call.args),
            Some(JavaScriptCallKind::Write) => {
                let target = self.target(&call.args, 0);
                self.act(target.map(Act::Write));
            }
            Some(JavaScriptCallKind::Copy) => self.on_copy(call),
            Some(JavaScriptCallKind::Chmod) => self.on_chmod(call),
            Some(JavaScriptCallKind::Kill) => self.on_kill(call),
            Some(JavaScriptCallKind::Open) => {
                // No flags reads; dynamic flags may write.
                let writes_file = match call.args.get(1) {
                    Some(node) => self.literal(node).is_none_or(|flags| writes(Some(&flags))),
                    None => call.args.splat,
                };
                self.open_file(&call.args, writes_file);
            }
            Some(JavaScriptCallKind::ReadFile) => {
                let writes_file = match call.args.get(1) {
                    Some(node) => self.read_flag_writes(node),
                    None => call.args.splat,
                };
                self.open_file(&call.args, writes_file);
            }
            Some(JavaScriptCallKind::DenoOpen) => {
                let writes_file = match call.args.get(1) {
                    Some(node) if node.kind() == node_kinds::OBJECT => self.options_write(node),
                    Some(_) => true,
                    None => call.args.splat,
                };
                self.open_file(&call.args, writes_file);
            }
            Some(JavaScriptCallKind::BunWrite) => self.on_bun_write(call),
            Some(JavaScriptCallKind::BunFile) => {
                for source in self.read_target(&call.args, 0) {
                    self.reading.acts.push(Act::Read(source));
                }
            }
            Some(JavaScriptCallKind::Fork) => self.fork(&call.args, call.node),
            Some(JavaScriptCallKind::Shelljs) => self.on_shelljs(call),
            Some(JavaScriptCallKind::Unread) => self.reading.unread(self.text(call.node)),
            Some(JavaScriptCallKind::Eval) => self.on_eval(call, above),
            Some(JavaScriptCallKind::Require) => self.on_require(call, field, above),
            None => {
                self.method(call.function, call.name.as_deref(), call.node);
                // A call the reader does not know is given a path.
                if self.reading.acts.len() == before {
                    self.unmodeled(call.function, call.name.as_deref(), &call.args, call.node);
                }
            }
            Some(
                JavaScriptCallKind::Script
                | JavaScriptCallKind::Spawn
                | JavaScriptCallKind::DenoCommand
                | JavaScriptCallKind::Argv,
            ) => {}
        }
    }

    /// Notes a read of the source and a write of the target, for a copy.
    ///
    /// The calls are `cp`, `cpSync` and `fs-extra`'s `copy`, which copy a
    /// folder and all in it.
    fn on_copy(&mut self, call: &JavaScriptCall<'_>) {
        let function = call.name.as_deref().unwrap_or_default();
        let tree = function.starts_with("fs-extra.copy")
            || matches!(function.rsplit('.').next(), Some("cp" | "cpSync"));
        for source in self.read_target(&call.args, 0) {
            self.reading.acts.push(if tree {
                Act::ReadTree(source)
            } else {
                Act::Read(source)
            });
        }
        let target = self.target(&call.args, 1);
        self.act(target.map(Act::Write));
    }

    /// Notes the mode change of `fs.chmod(path, mode)`, whose number mode is octal.
    fn on_chmod(&mut self, call: &JavaScriptCall<'_>) {
        let path = self.target(&call.args, 0);
        let mode = call.args.get(1).map_or_else(
            || Arg::Unknown("mode".to_string()),
            |node| match (node.kind(), mode(self.text(node))) {
                (node_kinds::NUMBER, Some(octal)) => Arg::Known(octal),
                _ => Arg::Unknown(crate::shorten(self.text(node))),
            },
        );
        self.act(path.map(|path| Act::Chmod { path, mode }));
    }

    /// Notes the kill of `process.kill(pid, signal)` and `Deno.kill(pid, signal)`.
    fn on_kill(&mut self, call: &JavaScriptCall<'_>) {
        match call.args.get(0) {
            // A spread may hold the process id, or come before it.
            _ if call.args.splat => self.reading.unread(self.text(call.node)),
            Some(node) => {
                let pid = self.text(node);
                self.reading.acts.push(crate::kill(pid));
            }
            None => {}
        }
    }

    /// Notes the acts of `Bun.write(path, data)`, whose path may be `Bun.file(path)`.
    fn on_bun_write(&mut self, call: &JavaScriptCall<'_>) {
        let target = match call.args.get(0) {
            Some(node) => match self.constructed(node, "Bun.file") {
                Some(inner) => self.target(&inner, 0),
                None => Some(self.arg(node)),
            },
            None => self.target(&call.args, 0),
        };
        self.act(target.map(Act::Write));
    }

    /// Returns a command line a script runs, and the folder it runs it in.
    fn on_script<'t>(
        &mut self,
        call: &JavaScriptCall<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
    ) -> Option<Arg> {
        let args = &call.args;
        let command = self.target(args, 0);
        self.act(command.map(Act::Script));
        let mut cwd = self.cwd(args.get(1));
        self.foreign_shell(args.get(1), call.node);
        // `` $`…`.cwd(dir) ``
        if cwd.is_none() && matches!(call.name.as_deref(), Some("Bun.$" | "zx.$")) {
            cwd = self.chained_cwd(field, above);
        }
        cwd
    }

    /// Notes the acts of a `shelljs` call, read as the shell command of its name.
    ///
    /// An example is `shell.rm('-rf', path)`.
    fn on_shelljs(&mut self, call: &JavaScriptCall<'_>) {
        let program = call
            .name
            .as_deref()
            .and_then(|name| name.rsplit('.').next());
        let mut words = vec![vec![Arg::Known(program.unwrap_or_default().to_string())]];
        for node in &call.args.positional {
            if node.kind() == node_kinds::ARRAY {
                words.extend(self.words(*node));
            } else {
                words.push(self.word(*node));
            }
        }
        self.programs(words);
    }

    /// Notes the program `new Deno.Command(command, { args })` runs, and returns its folder.
    fn on_deno_command(&mut self, call: &JavaScriptCall<'_>) -> Option<Arg> {
        let args = &call.args;
        if args.splat {
            self.reading.unread(self.text(call.node));
            return None;
        }
        let program = args.get(0).map(|node| self.arg(node));
        let options = args.get(1).filter(|node| node.kind() == node_kinds::OBJECT);
        let mut words: Vec<Vec<Arg>> = program.into_iter().map(|word| vec![word]).collect();
        if let Some(list) = options.and_then(|options| self.property(options, "args")) {
            words.extend(self.words(list));
        }
        self.programs(words);
        self.cwd(args.get(1))
    }

    /// Notes the program `Bun.spawn(argv)` or `Deno.run({ cmd })` runs, and returns its folder.
    fn on_argv(&mut self, call: &JavaScriptCall<'_>) -> Option<Arg> {
        let args = &call.args;
        let first = args.get(0);
        let list = match first {
            Some(node) if node.kind() == node_kinds::ARRAY => Some(node),
            Some(node) if node.kind() == node_kinds::OBJECT => self.property(node, "cmd"),
            _ => None,
        };
        // `Bun.spawn(argv, { cwd })` and `Deno.run({ cmd, cwd })`.
        let cwd = match first {
            Some(node) if node.kind() == node_kinds::OBJECT => self.cwd(Some(node)),
            _ => self.cwd(args.get(1)),
        };
        match list {
            Some(list) => {
                let words = self.words(list);
                self.programs(words);
            }
            None => self.reading.unread(self.text(call.node)),
        }
        cwd
    }

    /// Notes the code `eval(code)` runs: a literal is read again, any other is not read.
    fn on_eval<'t>(&mut self, call: &JavaScriptCall<'t>, above: &[Ancestor<'t>]) {
        // The value of the code is a module or an object the reader follows,
        // if the call is not a statement of its own, and comes back under no
        // name.
        if value_used(above) {
            self.reading.unread(self.text(call.node));
        }
        let literal = call
            .args
            .get(0)
            .filter(|node| node.kind() == node_kinds::STRING)
            .and_then(|node| self.value(node, 0));
        match literal {
            Some(text) => {
                if self.shares_names(&text) {
                    self.shared = true;
                    self.reading.unread(self.text(call.node));
                }
                self.reading
                    .acts
                    .push(Act::Code(Language::JavaScript, text));
            }
            None => self.reading.unread(self.text(call.node)),
        }
    }

    /// Reads a `require` of a module.
    ///
    /// Code from the network or from a file outside the workspace is an act. A
    /// module named by a dynamic value is not read. Nor is one passed on as a
    /// value.
    fn on_require<'t>(
        &mut self,
        call: &JavaScriptCall<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
    ) {
        let node = call.node;
        let source = call
            .requires
            .as_ref()
            .and_then(|found| found.0)
            .or_else(|| call.args.get(0));
        // Code from the network, or from a file outside the workspace.
        let specifier = source.and_then(|node| self.literal(node));
        if let Some(act) = specifier
            .as_deref()
            .and_then(|specifier| crate::loads(specifier, self.text(node)))
        {
            self.reading.acts.push(act);
        }
        if source.is_none_or(|node| self.literal(node).is_none()) {
            self.reading.unread(self.text(node));
        } else if self.escapes(node, field, above) {
            // The module, passed on as a value, unless it is called on the
            // spot and is a function that starts a program:
            // `require('cross-spawn')('ls')` is read as that call.
            let called = field == Some("function")
                && above
                    .last()
                    .is_some_and(|parent| parent.node.kind() == node_kinds::CALL_EXPRESSION)
                && source
                    .and_then(|node| self.literal(node))
                    .is_some_and(|module| matches!(module.as_str(), "cross-spawn" | "execa"));
            if !called {
                self.reading.unread(self.text(node));
            }
        } else if let Some(parent) = above
            .last()
            .filter(|parent| parent.node.kind() == node_kinds::MEMBER_EXPRESSION)
            .filter(|_| field == Some("object"))
        {
            self.require_member(source, parent.node);
        }
    }

    /// Notes a member of a required module as code it does not read.
    ///
    /// An example is `require('cross-spawn').call(null, 'rm')`, a function
    /// that starts a program. The member `parent` of it is not a call the
    /// reader reads.
    fn require_member(&mut self, source: Option<Node<'_>>, parent: Node<'_>) {
        let loaded = source
            .and_then(|node| self.literal(node))
            .map(|loaded| module(&loaded));
        let property = parent.child_by_field_name("property");
        if let (Some(loaded), Some(property)) = (loaded, property) {
            if matches!(loaded.as_str(), "cross-spawn" | "execa")
                && !readable_member(&loaded, self.text(property))
            {
                self.reading.unread(self.text(parent));
            }
        }
    }

    /// Notes `import(x)` as a module loaded where the reader cannot follow it.
    ///
    /// An awaited `import(x)` of a literal is not noted so, since `qualified`
    /// follows it.
    fn dynamic_import<'t>(
        &mut self,
        call: &JavaScriptCall<'t>,
        field: Option<&str>,
        above: &[Ancestor<'t>],
    ) {
        let node = call.node;
        let awaited = above
            .last()
            .is_some_and(|parent| parent.node.kind() == node_kinds::AWAIT_EXPRESSION);
        let specifier = call.args.get(0).and_then(|node| self.literal(node));
        // Code from the network, or from a file outside the workspace.
        if let Some(act) = specifier
            .as_deref()
            .and_then(|specifier| crate::loads(specifier, self.text(node)))
        {
            self.reading.acts.push(act);
        }
        // The code in a `data:` URL runs where it is written.
        let data = specifier.as_deref().is_some_and(crate::data_url);
        // A module named by a dynamic value is code the reader cannot follow,
        // awaited or not.
        if specifier.is_none() || !awaited || data || self.escapes(node, field, above) {
            self.reading.unread(self.text(node));
        }
    }

    /// Runs what the call at `before` added from the directory `cwd` names.
    ///
    /// They become an [`Act::In`] of that directory, as if the code had gone
    /// there first. A dynamic directory cannot be told, so the acts stay as
    /// they are and the directory is code not read.
    pub(super) fn wrap_in_cwd(&mut self, cwd: Option<Arg>, before: usize) {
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

    /// Returns the `cwd` of an options object.
    ///
    /// It is `None` when the object has none, or it is `null`. It is a dynamic
    /// folder when it is not a plain value, or when the options are not an
    /// object literal.
    pub(super) fn cwd(&mut self, options: Option<Node<'_>>) -> Option<Arg> {
        let options = options?;
        match options.kind() {
            node_kinds::OBJECT => {}
            // A callback, not options.
            node_kinds::ARROW_FUNCTION | node_kinds::FUNCTION_EXPRESSION | node_kinds::FUNCTION => {
                return None
            }
            _ => return Some(Arg::Unknown(crate::shorten(self.text(options)))),
        }
        let unknown = || Some(Arg::Unknown("cwd".to_string()));
        let mut cursor = options.walk();
        let members: Vec<Node<'_>> = options.named_children(&mut cursor).collect();
        let mut found = None;
        for member in members {
            match member.kind() {
                node_kinds::COMMENT => {}
                node_kinds::PAIR => {
                    let Some(key) = member.child_by_field_name("key") else {
                        return unknown();
                    };
                    let name = match key.kind() {
                        node_kinds::PROPERTY_IDENTIFIER => self.text(key).to_string(),
                        node_kinds::STRING => match self.literal(key) {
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
                node_kinds::SHORTHAND_PROPERTY_IDENTIFIER if self.text(member) != "cwd" => {}
                // `{ cwd }`, a method or accessor named `cwd`, a spread or a
                // computed name.
                node_kinds::METHOD_DEFINITION
                    if member
                        .child_by_field_name("name")
                        .is_some_and(|name| self.text(name) != "cwd") => {}
                _ => return unknown(),
            }
        }
        found
    }

    /// Returns the directory a `.cwd(dir)` sets for the `` $`…` `` call before
    /// it.
    ///
    /// Any number of other methods may come between.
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
            if member.node.kind() != node_kinds::MEMBER_EXPRESSION
                || field != Some("object")
                || member.field != Some("function")
                || outer.node.kind() != node_kinds::CALL_EXPRESSION
            {
                break;
            }
            let method = member
                .node
                .child_by_field_name("property")
                .map(|property| self.text(property));
            if method == Some("cwd") {
                let args = JavaScriptArgs::read(outer.node);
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

    /// Notes the program a `shell` option names, such as `{ shell: '/usr/bin/python3' }`.
    ///
    /// That program runs with `-c LINE`.
    ///
    /// The program reads the line its own way: unlike a POSIX shell's, it is
    /// not read.
    pub(super) fn foreign_shell(&mut self, options: Option<Node<'_>>, call: Node<'_>) {
        let Some(options) = options.filter(|options| options.kind() == node_kinds::OBJECT) else {
            return;
        };
        let Some(shell) = self.property(options, "shell") else {
            return;
        };
        let posix = match shell.kind() {
            node_kinds::TRUE | node_kinds::FALSE => true,
            node_kinds::STRING | node_kinds::TEMPLATE_STRING => {
                self.literal(shell).is_some_and(|program| {
                    program
                        .rsplit('/')
                        .next()
                        .is_some_and(|name| SHELLS.contains(&name))
                })
            }
            _ => false,
        };
        if !posix {
            self.reading.unread(self.text(call));
        }
    }

    /// Whether the options of a call that reads a file open it for writing.
    ///
    /// They do when an object literal holds a `flag` that writes, or a dynamic
    /// one. For a stream the key is `flags`. A string is the encoding, and a
    /// callback is not options. Any other value may hold a flag. So may an
    /// object with a spread, a computed name or a method of that name.
    pub(super) fn read_flag_writes(&mut self, options: Node<'_>) -> bool {
        match options.kind() {
            node_kinds::STRING | node_kinds::TEMPLATE_STRING => {
                return self.literal(options).is_none()
            }
            node_kinds::ARROW_FUNCTION
            | node_kinds::FUNCTION_EXPRESSION
            | node_kinds::FUNCTION
            | node_kinds::NULL
            | node_kinds::UNDEFINED => return false,
            node_kinds::OBJECT => {}
            _ => return true,
        }
        let mut cursor = options.walk();
        let members: Vec<Node<'_>> = options.named_children(&mut cursor).collect();
        members.into_iter().any(|member| match member.kind() {
            node_kinds::COMMENT => false,
            node_kinds::PAIR => {
                let name = member
                    .child_by_field_name("key")
                    .and_then(|key| match key.kind() {
                        node_kinds::PROPERTY_IDENTIFIER => Some(self.text(key).to_string()),
                        node_kinds::STRING => self.literal(key),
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
            node_kinds::SHORTHAND_PROPERTY_IDENTIFIER => {
                matches!(self.text(member), "flag" | "flags")
            }
            node_kinds::METHOD_DEFINITION => {
                member
                    .child_by_field_name("name")
                    .is_none_or(|name| match name.kind() {
                        node_kinds::PROPERTY_IDENTIFIER => {
                            matches!(self.text(name), "flag" | "flags")
                        }
                        node_kinds::STRING => self
                            .literal(name)
                            .is_none_or(|name| matches!(name.as_str(), "flag" | "flags")),
                        _ => true,
                    })
            }
            _ => true,
        })
    }

    /// Whether the options object of `Deno.open` turns a way of writing on.
    ///
    /// A property turns it on unless it is plainly `false`.
    pub(super) fn options_write(&mut self, options: Node<'_>) -> bool {
        let mut cursor = options.walk();
        let pairs: Vec<Node<'_>> = options.named_children(&mut cursor).collect();
        pairs.into_iter().any(|pair| match pair.kind() {
            node_kinds::PAIR => {
                let key = pair
                    .child_by_field_name("key")
                    .map(|key| self.text(key).trim_matches(['"', '\'']));
                let on = pair
                    .child_by_field_name("value")
                    .is_some_and(|value| self.text(value) != "false");
                key.is_some_and(|key| WRITE_OPTIONS.contains(&key)) && on
            }
            node_kinds::SHORTHAND_PROPERTY_IDENTIFIER => WRITE_OPTIONS.contains(&self.text(pair)),
            _ => true,
        })
    }

    /// Returns the words of an array literal, each as the strings it may be.
    ///
    /// Each word is read by [`Self::word`].
    pub(super) fn words(&mut self, list: Node<'_>) -> Vec<Vec<Arg>> {
        self.words_at(list, 0)
    }

    /// Returns the words of an array literal, as [`Self::words`] gives them,
    /// `level` arrays deep.
    ///
    /// A spread of an array literal is the words of that array. A spread of
    /// anything else is a dynamic word.
    pub(super) fn words_at(&mut self, list: Node<'_>, level: usize) -> Vec<Vec<Arg>> {
        if list.kind() != node_kinds::ARRAY || level > MAX_TREE_DEPTH {
            return vec![vec![Arg::Unknown(crate::shorten(self.text(list)))]];
        }
        let mut cursor = list.walk();
        let elements: Vec<Node<'_>> = list.named_children(&mut cursor).collect();
        let mut words = Vec::new();
        for element in elements {
            if element.kind() == node_kinds::COMMENT {
                continue;
            }
            if element.kind() != node_kinds::SPREAD_ELEMENT {
                words.push(self.word(element));
                continue;
            }
            match element.named_child(0) {
                Some(inner) if inner.kind() == node_kinds::ARRAY => {
                    words.extend(self.words_at(inner, level + 1));
                }
                _ => words.push(vec![Arg::Unknown(crate::shorten(self.text(element)))]),
            }
        }
        words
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
        let choices = self.read_node(node);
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

    /// Notes the run of node on a module, for `fork('worker.js', ['arg'], { cwd })`.
    ///
    /// The module is a file of the workspace's own, as with `node worker.js`.
    /// It is not so in three cases:
    /// - The module is a dynamic word, or it starts with `-`. Node reads it as
    ///   an option, and `fork('-e', ['code'])` runs the code.
    /// - The options name the program (`execPath`) or the options it is run
    ///   with (`execArgv`: `['-e', 'code']`).
    /// - The options are not an object literal that shows what it holds.
    pub(super) fn fork(&mut self, args: &JavaScriptArgs<'_>, call: Node<'_>) {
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
                node_kinds::ARRAY => {}
                node_kinds::OBJECT => reads &= self.fork_options(*node),
                _ => reads = false,
            }
        }
        if !reads {
            self.reading.unread(self.text(call));
        }
    }

    /// Whether the options of a `fork` leave the program and its options as
    /// they are.
    ///
    /// They do when they are an object literal with no `execPath` or
    /// `execArgv`. It must hold no member that could be one: a spread, a
    /// computed name or a method.
    pub(super) fn fork_options(&mut self, options: Node<'_>) -> bool {
        let mut cursor = options.walk();
        let members: Vec<Node<'_>> = options.named_children(&mut cursor).collect();
        members.into_iter().all(|member| match member.kind() {
            node_kinds::COMMENT => true,
            node_kinds::PAIR => {
                let name = member
                    .child_by_field_name("key")
                    .and_then(|key| match key.kind() {
                        node_kinds::PROPERTY_IDENTIFIER => Some(self.text(key).to_string()),
                        node_kinds::STRING => self.literal(key),
                        _ => None,
                    });
                name.is_some_and(|name| !matches!(name.as_str(), "execPath" | "execArgv"))
            }
            node_kinds::SHORTHAND_PROPERTY_IDENTIFIER => {
                !matches!(self.text(member), "execPath" | "execArgv")
            }
            _ => false,
        })
    }

    /// Notes the program a call such as `spawn('rm', ['-rf', '~'])` runs.
    ///
    /// With `{ shell: … }` the command and its arguments are one command line a
    /// shell reads. It gives the directory its options start it in.
    pub(super) fn spawn(&mut self, args: &JavaScriptArgs<'_>, call: Node<'_>) -> Option<Arg> {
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
                node_kinds::OBJECT => options = Some(*node),
                node_kinds::ARRAY => words.extend(self.words(*node)),
                node_kinds::ARROW_FUNCTION
                | node_kinds::FUNCTION_EXPRESSION
                | node_kinds::FUNCTION => {}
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
