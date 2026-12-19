//! The path and text values of JavaScript expressions, as far as they are known.

use tree_sitter::Node;

use crate::act_sink::ActSink;
use crate::arg::Arg;
use crate::parse_budget::MAX_TREE_DEPTH;
use crate::{environment, join, path, read_path, Act, Expansion, Holds, Parts};

use super::args::{require_source, JavaScriptArgs};
use super::call_kinds::{kind, member, module, JavaScriptCallKind, GLOBAL, THIS};
use super::node_kinds;
use super::JavaScriptReader;

/// Returns a JavaScript escape sequence's character.
///
/// The escape may be `\n`, `\x41`, `é`, `\u{1F600}`, or a legacy octal escape
/// (`\57`, `\176`, `\0`). Sloppy mode, which `node -e` is, reads octal escapes.
/// A backslash before anything else is that character. It is `None` when the
/// escape is not decoded (a surrogate, a number that is no character): the
/// string is then dynamic.
pub(super) fn unescape(escape: &str) -> Option<String> {
    let Some(rest) = escape.strip_prefix('\\') else {
        return Some(escape.to_string());
    };
    let mut chars = rest.chars();
    let first = chars.next()?;
    let hex = |digits: &str| {
        u32::from_str_radix(digits, 16)
            .ok()
            .and_then(char::from_u32)
            .map(String::from)
    };
    match first {
        'n' => Some("\n".to_string()),
        't' => Some("\t".to_string()),
        'r' => Some("\r".to_string()),
        'b' => Some("\u{8}".to_string()),
        'f' => Some("\u{c}".to_string()),
        'v' => Some("\u{b}".to_string()),
        // One to three octal digits: up to `\377`, so a third digit that
        // would go past it is the character after the escape (`\400` is `\40`
        // and `0`).
        '0'..='7' => {
            let digits = rest;
            let (octal, after) = match digits.len() {
                3 if first > '3' => digits.split_at(2),
                _ => (digits, ""),
            };
            let value = u32::from_str_radix(octal, 8).ok()?;
            let mut text = char::from_u32(value)?.to_string();
            text.push_str(after);
            Some(text)
        }
        'x' | 'u' => {
            let digits = chars.as_str();
            let digits = digits
                .strip_prefix('{')
                .and_then(|inner| inner.strip_suffix('}'))
                .unwrap_or(digits);
            hex(digits)
        }
        '\n' | '\r' => Some(String::new()),
        other => Some(other.to_string()),
    }
}

impl JavaScriptReader<'_> {
    /// Notes the file the first argument names, as written or read.
    pub(super) fn open_file(&mut self, args: &JavaScriptArgs<'_>, writes_file: bool) {
        if writes_file {
            let target = self.target(args, 0);
            self.act(target.map(Act::Write));
        } else {
            for source in self.read_target(args, 0) {
                self.reading.acts.push(Act::Read(source));
            }
        }
    }

    /// Returns the paths that the argument at `at` of a file read may name.
    ///
    /// A name the code sets to a string is read as each string it is set to.
    pub(super) fn read_target(&mut self, args: &JavaScriptArgs<'_>, at: usize) -> Vec<Arg> {
        let Some(node) = args.get(at) else {
            return self.target(args, at).into_iter().collect();
        };
        self.read_node(node)
    }

    /// Returns the paths `node` names, as a read takes them.
    ///
    /// See [`Self::read_target`].
    pub(super) fn read_node(&mut self, node: Node<'_>) -> Vec<Arg> {
        let text = self.text(node);
        if node.kind() == node_kinds::IDENTIFIER {
            match self.constants.paths(text, text) {
                Expansion::Paths(paths) => return paths,
                Expansion::Lost => {
                    self.reading.unread(text);
                    self.collapsed
                        .keep_name(&mut self.reading.acts, &self.constants, text);
                    return Vec::new();
                }
                Expansion::Nothing => {}
            }
        }
        // The start a path is known to have is the folder it is under, when the
        // rest is dynamic.
        self.cache.constants_on = true;
        self.constants.lost = false;
        let all = self.all_parts(node);
        self.cache.constants_on = false;
        let mut args: Vec<Arg> = Vec::new();
        for parts in all {
            let arg = read_path(parts, text);
            if !args.contains(&arg) {
                args.push(arg);
            }
        }
        if !self.constants.spend(args.len()) {
            self.constants.lost = true;
            let collapsed = std::mem::take(&mut args);
            self.keep_collapsed(collapsed);
        }
        if std::mem::take(&mut self.constants.lost) {
            self.reading.unread(text);
        }
        args
    }

    /// Returns `node` as far as the code gives it, once for each choice of strings.
    ///
    /// A name in it may hold more than one string (`for (const n of ['a',
    /// 'b'])`). There is one result for each choice of one string for each
    /// such name. This is only where names are put back as their strings.
    pub(super) fn all_parts(&mut self, node: Node<'_>) -> Vec<Parts> {
        self.constants.begin();
        let mut found: Vec<Parts> = Vec::new();
        loop {
            let parts = self.parts(node, 0);
            let seen = found
                .iter()
                .any(|other| other.text == parts.text && other.whole == parts.whole);
            if !self.constants.pending() && !seen {
                found.push(parts);
            }
            if !self.constants.advance() {
                break;
            }
        }
        self.constants.begin();
        if found.is_empty() {
            found.push(Parts::unknown());
        }
        found
    }

    /// Returns the dotted name the chain of assignments at `node` ends in.
    ///
    /// The name is the one `node` stands for, once the names bound by
    /// `require`, `import` and destructuring are put back: `fs.promises.rm`,
    /// `child_process.execSync`. It is `None` for what is not a name. The chain
    /// of assignments (`a = b = c`) is read from its first assignment, `level`
    /// deep. Each assignment in it is a level, as when each is asked for in
    /// turn. Each is given the name the chain ends in. The chain is followed in
    /// one loop. So a chain of thousands (`x = a = a = …`) costs each of its
    /// assignments the few steps to the end, or to one whose name is known. A
    /// call of [`Self::qualified`] for each assignment after it took a second
    /// at the length limit.
    pub(super) fn qualified_chain(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        let mut links = Vec::new();
        let mut value = node;
        let mut level = level;
        let name = loop {
            if value.kind() != node_kinds::ASSIGNMENT_EXPRESSION {
                break self.qualified(value, level);
            }
            if level > MAX_TREE_DEPTH {
                self.reading.deep = true;
                return None;
            }
            if self.cache.walking_or_free() && value.id() != node.id() {
                if let Some(known) = self.cache.known(value.id()) {
                    break known.clone();
                }
            }
            links.push(value.id());
            if !self.budget.walk(1) {
                return None;
            }
            value = value.child_by_field_id(self.right)?;
            level += 1;
        };
        if self.cache.keeps_names(self.reading.deep) {
            for link in links.into_iter().skip(1) {
                self.cache.keep(self.budget, link, name.as_ref());
            }
        }
        name
    }

    pub(super) fn qualified(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        // Each name worked out is a unit of the reader's own work.
        if !self.budget.walk(1) {
            return None;
        }
        // Code found too deep to read is read no further. The walk that would
        // use what the passes before it work out stops at its root, so they
        // work out no more. Each chain too deep for the limit is told once, not
        // again for each of its links.
        if self.reading.deep && !self.cache.walking {
            return None;
        }
        if level > MAX_TREE_DEPTH {
            self.reading.deep = true;
            return None;
        }
        if self.cache.walking_or_free() {
            if let Some(known) = self.cache.known(node.id()) {
                return known.clone();
            }
        }
        let name = self.name(node, level);
        // A name of thousands of bytes is copied by each link of a chain on
        // it. It is worked out again from each link past the names kept. So
        // the bytes of the names the links work out are work too.
        // Plain identifiers are not charged: their copies are held by the
        // measured "long name read many times" shape (131 ms, 48 MB at 64 KiB).
        if node.kind() != node_kinds::IDENTIFIER
            && !self.budget.walk_name(name.as_ref().map_or(0, String::len))
        {
            return None;
        }
        if self.cache.keeps_names(self.reading.deep) {
            self.cache.keep(self.budget, node.id(), name.as_ref());
        }
        name
    }

    pub(super) fn name(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        match node.kind() {
            node_kinds::IDENTIFIER | node_kinds::SHORTHAND_PROPERTY_IDENTIFIER => {
                let name = self.text(node);
                Some(self.cache.aliases.get(name).cloned().unwrap_or_else(|| {
                    if matches!(name, "global" | "window") {
                        GLOBAL.to_string()
                    } else {
                        name.to_string()
                    }
                }))
            }
            // `this` is the global object in `node -e`.
            node_kinds::THIS => Some(THIS.to_string()),
            // Bun's `import.meta.require`.
            node_kinds::META_PROPERTY => Some("import.meta".to_string()),
            node_kinds::MEMBER_EXPRESSION => {
                let object = node.child_by_field_name("object")?;
                let property = node.child_by_field_name("property")?;
                let property = self.text(property).to_string();
                let object = self.qualified(object, level + 1)?;
                Some(member(&object, &property))
            }
            node_kinds::SUBSCRIPT_EXPRESSION => {
                let object = node.child_by_field_name("object")?;
                let index = node.child_by_field_name("index")?;
                let index = self.literal(index)?;
                let object = self.qualified(object, level + 1)?;
                Some(member(&object, &index))
            }
            node_kinds::PARENTHESIZED_EXPRESSION | node_kinds::AWAIT_EXPRESSION => {
                let inner = node.named_child(0)?;
                self.qualified(inner, level + 1)
            }
            // `a = b = require('fs')`: `a` is the module too.
            node_kinds::ASSIGNMENT_EXPRESSION => self.qualified_chain(node, level),
            node_kinds::CALL_EXPRESSION => {
                let function = node.child_by_field_name("function")?;
                let called = self.qualified(function, level + 1);
                // `require.bind(null)` is `require` again.
                if let Some(bound) = called
                    .as_deref()
                    .and_then(|name| name.strip_suffix(".bind"))
                {
                    return (kind(bound) == Some(JavaScriptCallKind::Require))
                        .then(|| bound.to_string());
                }
                // `require('fs')`, `require.call(null, 'fs')`, `import('fs')`,
                // `process.getBuiltinModule('fs')` are the module.
                let args = JavaScriptArgs::read(node);
                let source = if self.text(function) == "import" {
                    args.get(0)
                } else {
                    require_source(called.as_deref(), &args)?.0
                };
                let source = self.literal(source?)?;
                let module = module(&source);
                self.modules.insert(module.clone());
                Some(module)
            }
            _ => None,
        }
    }

    /// Returns the text of a string literal, or of a template without
    /// substitutions.
    pub(super) fn literal(&mut self, node: Node<'_>) -> Option<String> {
        match node.kind() {
            node_kinds::STRING | node_kinds::TEMPLATE_STRING => self.value(node, 0),
            _ => None,
        }
    }

    /// Returns the whole text of a string, a path or a join, if known.
    ///
    /// It is `None` when it is dynamic.
    pub(super) fn value(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        self.parts(node, level).value()
    }

    /// Returns the text of a string, a path or a join, as far as known.
    ///
    /// It is known as far as the code gives it.
    ///
    /// The text is all of the value, or the start it is known to have (see
    /// [`Parts`]). Where names are put back as their strings, one longer than
    /// [`crate::MAX_STRING`] is not known.
    pub(super) fn parts(&mut self, node: Node<'_>, level: usize) -> Parts {
        let parts = self.parts_of(node, level);
        if self.cache.constants_on && parts.text.len() > crate::MAX_STRING {
            self.constants.lost = true;
            return Parts::unknown();
        }
        parts
    }

    pub(super) fn parts_of(&mut self, node: Node<'_>, level: usize) -> Parts {
        if level > MAX_TREE_DEPTH {
            self.reading.deep = true;
            return Parts::unknown();
        }
        match node.kind() {
            node_kinds::STRING => self.string_parts(node),
            node_kinds::TEMPLATE_STRING => self.template_parts(node, level),
            node_kinds::PARENTHESIZED_EXPRESSION | node_kinds::AWAIT_EXPRESSION => {
                match node.named_child(0) {
                    Some(inner) => self.parts(inner, level + 1),
                    None => Parts::unknown(),
                }
            }
            node_kinds::BINARY_EXPRESSION => self.sum_parts(node, level),
            node_kinds::MEMBER_EXPRESSION
            | node_kinds::IDENTIFIER
            | node_kinds::SUBSCRIPT_EXPRESSION => {
                if self.cache.constants_on && node.kind() == node_kinds::IDENTIFIER {
                    match self.constants.holds(self.text(node)) {
                        Holds::One(text) => return Parts::whole(text),
                        Holds::Below(folder) => return Parts::partial(folder),
                        Holds::Lost => return Parts::unknown(),
                        Holds::Nothing => {}
                    }
                }
                let Some(name) = self.qualified(node, level + 1) else {
                    return Parts::unknown();
                };
                name.strip_prefix("process.env.")
                    .or_else(|| name.strip_prefix("Bun.env."))
                    .and_then(environment)
                    .map_or_else(Parts::unknown, Parts::whole)
            }
            node_kinds::CALL_EXPRESSION => self.parts_of_call(node, level),
            _ => Parts::unknown(),
        }
    }

    /// Returns the text of a `+` of two values: their texts joined.
    ///
    /// Any other operator is unknown.
    fn sum_parts(&mut self, node: Node<'_>, level: usize) -> Parts {
        let (Some(operator), Some(left), Some(right)) = (
            node.child_by_field_name("operator"),
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            return Parts::unknown();
        };
        if self.text(operator) != "+" {
            return Parts::unknown();
        }
        let left = self.parts(left, level + 1);
        if !left.whole {
            return left;
        }
        let right = self.parts(right, level + 1);
        Parts {
            text: format!("{}{}", left.text, right.text),
            whole: right.whole,
        }
    }

    /// Returns a template string's text, with each substitution's value put in.
    fn template_parts(&mut self, node: Node<'_>, level: usize) -> Parts {
        let mut text = String::new();
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        for part in parts {
            match part.kind() {
                node_kinds::STRING_FRAGMENT => text.push_str(self.text(part)),
                node_kinds::ESCAPE_SEQUENCE => match unescape(self.text(part)) {
                    Some(decoded) => text.push_str(&decoded),
                    None => return Parts::partial(text),
                },
                node_kinds::TEMPLATE_SUBSTITUTION => {
                    let Some(expression) = part.named_child(0) else {
                        return Parts::partial(text);
                    };
                    let value = self.parts(expression, level + 1);
                    text.push_str(&value.text);
                    if self.constants.over(self.cache.constants_on, &text) {
                        return Parts::unknown();
                    }
                    if !value.whole {
                        return Parts::partial(text);
                    }
                }
                _ => {}
            }
        }
        Parts::whole(text)
    }

    /// Returns a string literal's text, with its escapes read.
    ///
    /// The text is partial at an escape that cannot be read.
    fn string_parts(&self, node: Node<'_>) -> Parts {
        let mut text = String::new();
        let mut cursor = node.walk();
        for part in node.named_children(&mut cursor) {
            match part.kind() {
                node_kinds::STRING_FRAGMENT => text.push_str(self.text(part)),
                node_kinds::ESCAPE_SEQUENCE => match unescape(self.text(part)) {
                    Some(decoded) => text.push_str(&decoded),
                    None => return Parts::partial(text),
                },
                _ => {}
            }
        }
        Parts::whole(text)
    }

    /// Returns the positional arguments of a call joined as `path.join` does.
    ///
    /// They are joined up to a spread (`...args`), which may add any parts.
    pub(super) fn joined_args(&mut self, args: &JavaScriptArgs<'_>, level: usize) -> Parts {
        let known = args.splat_at.unwrap_or(args.positional.len());
        let parts = self.joined(
            String::new(),
            args.positional.get(..known).unwrap_or(&[]),
            level,
        );
        if args.splat_at.is_some() && parts.whole {
            return Parts::partial(join(&parts.text, ""));
        }
        parts
    }

    /// Returns each of `nodes` joined to `text` as `path.join` does.
    ///
    /// The start is what is known when one of them is dynamic.
    pub(super) fn joined(&mut self, mut text: String, nodes: &[Node<'_>], level: usize) -> Parts {
        for node in nodes {
            let part = self.parts(*node, level + 1);
            text = join(&text, &part.text);
            if self.constants.over(self.cache.constants_on, &text) {
                return Parts::unknown();
            }
            if !part.whole {
                return Parts::partial(text);
            }
        }
        Parts::whole(text)
    }

    pub(super) fn parts_of_call(&mut self, call: Node<'_>, level: usize) -> Parts {
        let Some(function) = call.child_by_field_name("function") else {
            return Parts::unknown();
        };
        let args = JavaScriptArgs::read(call);
        let name = self.qualified(function, level + 1);
        let first = |reader: &mut Self| match args.positional.first().copied() {
            Some(node) => reader.parts(node, level + 1),
            None => Parts::unknown(),
        };
        let whole = |text: &str| Parts::whole(text.to_string());
        match name.as_deref() {
            Some("path.join" | "path.resolve") => {
                let parts = self.joined_args(&args, level);
                if parts.whole && parts.text.is_empty() {
                    whole(".")
                } else {
                    parts
                }
            }
            Some("path.normalize" | "String") => first(self),
            Some("path.dirname") => first(self)
                .value()
                .map_or_else(Parts::unknown, |text| Parts::whole(join(&text, ".."))),
            Some("os.homedir") => whole("~"),
            Some("os.tmpdir") => whole("/tmp"),
            Some("process.cwd" | "Deno.cwd") => whole("."),
            Some("Deno.env.get") => first(self)
                .value()
                .and_then(|name| environment(&name))
                .map_or_else(Parts::unknown, Parts::whole),
            _ => self.method_parts(function, &args, level),
        }
    }

    /// Returns the text of a method called on a value.
    ///
    /// The methods are `toString`, a string's `concat`, and an array's `join`.
    ///
    /// Any other method is unknown.
    fn method_parts(
        &mut self,
        function: Node<'_>,
        args: &JavaScriptArgs<'_>,
        level: usize,
    ) -> Parts {
        let Some(property) = function.child_by_field_name("property") else {
            return Parts::unknown();
        };
        let Some(receiver) = function.child_by_field_name("object") else {
            return Parts::unknown();
        };
        match self.text(property) {
            "toString" if args.positional.is_empty() => self.parts(receiver, level + 1),
            // `'/home/me/.ssh/'.concat(name)`.
            "concat"
                if matches!(
                    receiver.kind(),
                    node_kinds::STRING | node_kinds::TEMPLATE_STRING
                ) =>
            {
                self.string_concat(receiver, args, level)
            }
            // `['/home/me/.ssh', name].join('/')`.
            "join" if receiver.kind() == node_kinds::ARRAY => {
                self.array_join(receiver, args, level)
            }
            _ => Parts::unknown(),
        }
    }

    /// Returns the text `'/home/me/.ssh/'.concat(name)` gives: the string, then each argument.
    fn string_concat(
        &mut self,
        receiver: Node<'_>,
        args: &JavaScriptArgs<'_>,
        level: usize,
    ) -> Parts {
        let mut parts = self.parts(receiver, level + 1);
        let known = args.splat_at.unwrap_or(args.positional.len());
        for node in args.positional.iter().take(known) {
            if !parts.whole {
                break;
            }
            let part = self.parts(*node, level + 1);
            parts = Parts {
                text: format!("{}{}", parts.text, part.text),
                whole: part.whole,
            };
            if self.constants.over(self.cache.constants_on, &parts.text) {
                return Parts::unknown();
            }
        }
        // A spread may add any parts: the path is known up to it.
        if args.splat_at.is_some() && parts.whole {
            parts.whole = false;
        }
        parts
    }

    /// Returns the text an array's `join` gives: the items joined by the separator.
    ///
    /// An example is `['/home/me/.ssh', name].join('/')`.
    ///
    /// The separator is `,` when it is given none.
    fn array_join(&mut self, receiver: Node<'_>, args: &JavaScriptArgs<'_>, level: usize) -> Parts {
        let separator = match args.positional.first().copied() {
            Some(node) => self.parts(node, level + 1).value(),
            None => Some(",".to_string()),
        };
        let Some(separator) = separator else {
            return Parts::unknown();
        };
        let mut cursor = receiver.walk();
        let items: Vec<Node<'_>> = receiver
            .named_children(&mut cursor)
            .filter(|item| item.kind() != node_kinds::COMMENT)
            .collect();
        let mut text = String::new();
        for (at, item) in items.into_iter().enumerate() {
            if at > 0 {
                text.push_str(&separator);
            }
            let part = self.parts(item, level + 1);
            text.push_str(&part.text);
            if self.constants.over(self.cache.constants_on, &text) {
                return Parts::unknown();
            }
            if !part.whole {
                return Parts::partial(text);
            }
        }
        Parts::whole(text)
    }

    /// Returns an argument as the rules take a path.
    ///
    /// The argument is its text, or what it is made of when it is dynamic.
    pub(super) fn arg(&mut self, node: Node<'_>) -> Arg {
        let value = self.value(node, 0);
        path(value, self.text(node))
    }

    /// Returns the path argument at `at`.
    ///
    /// It is unknown when a spread may hold it, and `None` when the call has
    /// none.
    pub(super) fn target(&mut self, args: &JavaScriptArgs<'_>, at: usize) -> Option<Arg> {
        match args.get(at) {
            Some(node) => Some(self.arg(node)),
            None if args.splat => Some(Arg::Unknown("...args".to_string())),
            None => None,
        }
    }

    /// Returns the operand of a call to `new Deno.Command(…)` or `Bun.file(…)`.
    ///
    /// It is what `node` is when it is such a call, with its first argument.
    pub(super) fn constructed<'t>(
        &mut self,
        node: Node<'t>,
        name: &str,
    ) -> Option<JavaScriptArgs<'t>> {
        let node = if node.kind() == node_kinds::PARENTHESIZED_EXPRESSION {
            node.named_child(0)?
        } else {
            node
        };
        let function = match node.kind() {
            node_kinds::CALL_EXPRESSION => node.child_by_field_name("function")?,
            node_kinds::NEW_EXPRESSION => node.child_by_field_name("constructor")?,
            _ => return None,
        };
        (self.qualified(function, 0).as_deref() == Some(name)).then(|| JavaScriptArgs::read(node))
    }
}
