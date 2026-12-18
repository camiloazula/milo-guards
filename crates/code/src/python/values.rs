//! The path and text values of Python expressions, as far as they are known.

use tree_sitter::Node;

use crate::act_sink::ActSink;
use crate::arg::Arg;
use crate::parse_budget::MAX_TREE_DEPTH;
use crate::{environment, join, path, read_path, Expansion, Holds, Parts};

use super::args::PythonArgs;
use super::call_kinds::{extend, kind, rebase, PythonCallKind, PATHS};
use super::node_kinds;
use super::walk::unescape;
use super::PythonReader;

impl PythonReader<'_> {
    /// Returns the paths that the argument at `at` of a file read may name.
    ///
    /// A name the code sets to a string is read as each string it is set to.
    pub(super) fn read_target(
        &mut self,
        args: &PythonArgs<'_>,
        at: usize,
        names: &[&str],
    ) -> Vec<Arg> {
        match args.get(at, names) {
            Some(node) if !args.dir_fd => self.read_arg(node),
            _ => self.target(args, at, names).into_iter().collect(),
        }
    }

    /// Returns the paths that `node` names, as a file method reads them.
    ///
    /// The node is the argument or the object of the method. See
    /// [`Self::read_target`].
    pub(super) fn read_arg(&mut self, node: Node<'_>) -> Vec<Arg> {
        self.read_nodes(&[node])
    }

    /// Returns the paths the join of `nodes` may name, as a read takes them.
    ///
    /// The nodes are one, or a root and what is under it. The paths are each
    /// string a name is set to. When the rest is dynamic, they are the start a
    /// path is known to have, as the folder it is under. When the path was
    /// worked out from a name the reader dropped, they also hold a path the
    /// reader does not follow.
    pub(super) fn read_nodes(&mut self, nodes: &[Node<'_>]) -> Vec<Arg> {
        let Some(first) = nodes.first().copied() else {
            return Vec::new();
        };
        let text = self.text(first);
        if let [node] = nodes {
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
        }
        self.cache.constants_on = true;
        self.constants.lost = false;
        let all = self.all_parts(nodes);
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

    /// Returns the join of `nodes` as far as the code gives it, per string
    /// choice.
    ///
    /// A name in it may hold more than one string (`for n in ['a', 'b']`).
    /// There is one result for each choice of one string for each such name.
    /// This is only where names are put back as their strings.
    pub(super) fn all_parts(&mut self, nodes: &[Node<'_>]) -> Vec<Parts> {
        self.constants.begin();
        let mut found: Vec<Parts> = Vec::new();
        loop {
            let parts = self.joined(String::new(), nodes, 0);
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

    /// Returns the files a call reads, given as one path or a list of them.
    ///
    /// Examples are `ConfigParser.read` and `fileinput.input`.
    pub(super) fn read_files(&mut self, node: Node<'_>) -> Vec<Arg> {
        if !matches!(node.kind(), node_kinds::LIST | node_kinds::TUPLE) {
            return self.read_arg(node);
        }
        let mut cursor = node.walk();
        let items: Vec<Node<'_>> = node
            .named_children(&mut cursor)
            .filter(|item| !matches!(item.kind(), node_kinds::COMMENT | node_kinds::LIST_SPLAT))
            .collect();
        items
            .into_iter()
            .flat_map(|item| self.read_arg(item))
            .collect()
    }

    /// Returns the dotted name the chain of assignments at `node` ends in.
    ///
    /// The name is the one `node` stands for, once the names `import` bound are
    /// put back: `shutil.rmtree`, `os.path.join`. It is `None` for what is not
    /// a name. The chain of assignments (`a = b = c`) is read from its first
    /// assignment, `level` deep. Each assignment in it is a level, as when each
    /// is asked for in turn. Each is given the name the chain ends in. The
    /// chain is followed in one loop. So a chain of thousands (`x = a = a = …`)
    /// costs each of its assignments the few steps to the end, or to one whose
    /// name is known. A call of [`Self::qualified`] for each assignment after
    /// it took a second at the length limit.
    pub(super) fn qualified_chain(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        let mut links = Vec::new();
        let mut value = node;
        let mut level = level;
        let name = loop {
            if value.kind() != node_kinds::ASSIGNMENT {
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
            node_kinds::IDENTIFIER => {
                let name = self.text(node);
                Some(rebase(
                    &self.cache.aliases.get(name).cloned().unwrap_or_else(|| {
                        if PATHS.contains(&name) {
                            format!("pathlib.{name}")
                        } else {
                            name.to_string()
                        }
                    }),
                ))
            }
            node_kinds::ATTRIBUTE => {
                let object = node.child_by_field_name("object")?;
                let attribute = node.child_by_field_name("attribute")?;
                let object = self.qualified(object, level + 1)?;
                Some(extend(&object, self.text(attribute)))
            }
            node_kinds::PARENTHESIZED_EXPRESSION => {
                let inner = node.named_child(0)?;
                self.qualified(inner, level + 1)
            }
            // `a = b = os`: `a` is `os` too.
            node_kinds::ASSIGNMENT => self.qualified_chain(node, level),
            node_kinds::CALL => self.qualified_call(node, level),
            _ => None,
        }
    }

    /// Returns the name a lookup call with a literal name stands for.
    ///
    /// So `__import__('os')` is `os`, and `getattr(os, 'remove')` is `os.remove`.
    pub(super) fn qualified_call(&mut self, call: Node<'_>, level: usize) -> Option<String> {
        let function = call.child_by_field_name("function")?;
        let name = self.qualified(function, level + 1)?;
        let args = PythonArgs::read(call, self.src);
        match kind(&name)? {
            PythonCallKind::Import => {
                let module = args.get(0, &["name"])?;
                let mut module = self.value(module, level + 1)?;
                // `__import__('os.path')` is `os`, the top package, unless a
                // `fromlist` is given and is not empty; `import_module` gives
                // the module it names.
                if !name.ends_with("import_module") && module.contains('.') {
                    if args.splat {
                        return None;
                    }
                    let whole = match args.get(3, &["fromlist"]) {
                        None => false,
                        Some(list) => match list.kind() {
                            node_kinds::NONE => false,
                            node_kinds::LIST | node_kinds::TUPLE => {
                                let mut cursor = list.walk();
                                let items = list
                                    .named_children(&mut cursor)
                                    .filter(|item| item.kind() != node_kinds::COMMENT)
                                    .count();
                                items > 0
                            }
                            _ => return None,
                        },
                    };
                    if !whole {
                        module.truncate(module.find('.').unwrap_or(module.len()));
                    }
                }
                self.modules.insert(module.clone());
                Some(module)
            }
            PythonCallKind::Getattr => {
                let object = args.positional.first().copied()?;
                let attribute = args.get(1, &["name"])?;
                let object = self.qualified(object, level + 1)?;
                Some(rebase(&format!(
                    "{object}.{}",
                    self.value(attribute, level + 1)?
                )))
            }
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
            node_kinds::STRING => self.string(node, level),
            node_kinds::CONCATENATED_STRING => self.concatenated_parts(node, level),
            node_kinds::PARENTHESIZED_EXPRESSION => match node.named_child(0) {
                Some(inner) => self.parts(inner, level + 1),
                None => Parts::unknown(),
            },
            node_kinds::BINARY_OPERATOR => self.operator_parts(node, level),
            node_kinds::CALL => self.parts_of_call(node, level),
            node_kinds::IDENTIFIER if self.cache.constants_on => {
                match self.constants.holds(self.text(node)) {
                    Holds::One(text) => Parts::whole(text),
                    Holds::Below(folder) => Parts::partial(folder),
                    Holds::Nothing | Holds::Lost => Parts::unknown(),
                }
            }
            node_kinds::ATTRIBUTE => {
                let (Some(object), Some(attribute)) = (
                    node.child_by_field_name("object"),
                    node.child_by_field_name("attribute"),
                ) else {
                    return Parts::unknown();
                };
                if self.text(attribute) == "parent" {
                    match self.value(object, level + 1) {
                        Some(object) => Parts::whole(join(&object, "..")),
                        None => Parts::unknown(),
                    }
                } else {
                    Parts::unknown()
                }
            }
            node_kinds::SUBSCRIPT => {
                let (Some(object), Some(index)) = (
                    node.child_by_field_name("value"),
                    node.child_by_field_name("subscript"),
                ) else {
                    return Parts::unknown();
                };
                if self.qualified(object, level + 1).as_deref() == Some("os.environ") {
                    self.value(index, level + 1)
                        .and_then(|name| environment(&name))
                        .map_or_else(Parts::unknown, Parts::whole)
                } else {
                    Parts::unknown()
                }
            }
            _ => Parts::unknown(),
        }
    }

    /// Returns the text of a `+`, a path's `/` or a `%` format.
    ///
    /// Any other operator is unknown.
    fn operator_parts(&mut self, node: Node<'_>, level: usize) -> Parts {
        let (Some(left), Some(right), Some(operator)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
            node.child_by_field_name("operator"),
        ) else {
            return Parts::unknown();
        };
        let operator = self.text(operator);
        let left = self.parts(left, level + 1);
        if !left.whole {
            return if matches!(operator, "+" | "/") {
                left
            } else {
                Parts::unknown()
            };
        }
        let right = self.parts(right, level + 1);
        match operator {
            "+" => Parts {
                text: format!("{}{}", left.text, right.text),
                whole: right.whole,
            },
            "/" => Parts {
                text: join(&left.text, &right.text),
                whole: right.whole,
            },
            // `'/home/me/.ssh/%s' % name`: the text before the first
            // conversion.
            "%" => match left.text.find('%') {
                Some(at) => Parts::partial(left.text[..at].to_string()),
                None => Parts::unknown(),
            },
            _ => Parts::unknown(),
        }
    }

    /// Returns the text of strings written side by side (`'a' 'b'`): their
    /// texts joined.
    fn concatenated_parts(&mut self, node: Node<'_>, level: usize) -> Parts {
        let mut cursor = node.walk();
        let items: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let mut text = String::new();
        for item in items {
            let part = self.parts(item, level + 1);
            text.push_str(&part.text);
            if !part.whole {
                return Parts::partial(text);
            }
        }
        Parts::whole(text)
    }

    /// Joins `first` and each of `nodes` as `os.path.join` does.
    ///
    /// The start is what is known when one of them is dynamic.
    pub(super) fn joined(&mut self, first: String, nodes: &[Node<'_>], level: usize) -> Parts {
        let mut text = first;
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

    /// Joins `first` and a call's positional arguments as `os.path.join` does.
    ///
    /// A `*args` or `**kwargs` among them may add any parts, so the path is
    /// known only up to it.
    pub(super) fn joined_args(
        &mut self,
        first: String,
        args: &PythonArgs<'_>,
        level: usize,
    ) -> Parts {
        let known = args.splat_at.unwrap_or(args.positional.len());
        let parts = self.joined(first, args.positional.get(..known).unwrap_or(&[]), level);
        if args.splat_at.is_some() && parts.whole {
            return Parts::partial(join(&parts.text, ""));
        }
        parts
    }

    /// Returns the text of a string literal.
    ///
    /// Its escapes are read, and an f-string's plain `{…}` parts are put in.
    pub(super) fn string(&mut self, node: Node<'_>, level: usize) -> Parts {
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node.children(&mut cursor).collect();
        let prefix = parts
            .iter()
            .find(|part| part.kind() == node_kinds::STRING_START)
            .map(|start| self.text(*start).to_ascii_lowercase())
            .unwrap_or_default();
        let raw = prefix.contains('r');
        let format = prefix.contains('f');
        let mut text = String::new();
        for part in parts {
            match part.kind() {
                node_kinds::STRING_CONTENT => {
                    let content = self.text(part);
                    // An escape the reader does not decode makes the string
                    // dynamic, never a guess.
                    let Some(content) = (if raw {
                        Some(content.to_string())
                    } else {
                        unescape(content)
                    }) else {
                        return Parts::partial(text);
                    };
                    text.push_str(&if format {
                        content.replace("{{", "{").replace("}}", "}")
                    } else {
                        content
                    });
                }
                node_kinds::INTERPOLATION => {
                    let mut inner = part.walk();
                    if part.children(&mut inner).any(|child| {
                        matches!(
                            child.kind(),
                            node_kinds::TYPE_CONVERSION
                                | node_kinds::FORMAT_SPECIFIER
                                | node_kinds::EQUALS
                        )
                    }) {
                        return Parts::partial(text);
                    }
                    let Some(expression) = part.child_by_field_name("expression") else {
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

    pub(super) fn parts_of_call(&mut self, call: Node<'_>, level: usize) -> Parts {
        let Some(function) = call.child_by_field_name("function") else {
            return Parts::unknown();
        };
        let args = PythonArgs::read(call, self.src);
        let name = self.qualified(function, level + 1);
        let first = |reader: &mut Self| match args.positional.first().copied() {
            Some(node) => reader.parts(node, level + 1),
            None => Parts::unknown(),
        };
        let whole = |text: &str| Parts::whole(text.to_string());
        match name.as_deref() {
            Some(
                "pathlib.Path" | "pathlib.PurePath" | "pathlib.PosixPath" | "pathlib.PurePosixPath",
            ) => {
                let parts = self.joined_args(String::new(), &args, level);
                if parts.whole && parts.text.is_empty() {
                    whole(".")
                } else {
                    parts
                }
            }
            Some("pathlib.Path.home" | "pathlib.PurePath.home") => whole("~"),
            Some("pathlib.Path.cwd" | "os.getcwd" | "os.curdir") => whole("."),
            Some(
                "os.path.expanduser" | "os.path.abspath" | "os.path.normpath" | "os.path.realpath"
                | "os.fspath" | "os.fsdecode" | "str",
            ) => first(self),
            Some("os.path.expandvars") => first(self)
                .value()
                .and_then(|text| expand_vars(&text))
                .map_or_else(Parts::unknown, Parts::whole),
            Some("os.path.join") => self.joined_args(String::new(), &args, level),
            Some("os.path.dirname") => first(self)
                .value()
                .map_or_else(Parts::unknown, |text| Parts::whole(join(&text, ".."))),
            Some("os.environ.get" | "os.getenv") => first(self)
                .value()
                .and_then(|name| environment(&name))
                .map_or_else(Parts::unknown, Parts::whole),
            Some("tempfile.gettempdir") => whole("/tmp"),
            Some("tempfile.mkdtemp") => whole("/tmp/x"),
            _ => self.parts_of_method(function, &args, level),
        }
    }

    /// Returns the text of a call of a method of a value (`base.joinpath(x)`).
    fn parts_of_method(
        &mut self,
        function: Node<'_>,
        args: &PythonArgs<'_>,
        level: usize,
    ) -> Parts {
        let (Some(attribute), Some(receiver)) = (
            function.child_by_field_name("attribute"),
            function.child_by_field_name("object"),
        ) else {
            return Parts::unknown();
        };
        let literal = matches!(
            receiver.kind(),
            node_kinds::STRING | node_kinds::CONCATENATED_STRING
        );
        match self.text(attribute) {
            "expanduser" | "resolve" | "absolute" => self.parts(receiver, level + 1),
            "joinpath" => {
                let start = self.parts(receiver, level + 1);
                if !start.whole {
                    return start;
                }
                self.joined_args(start.text, args, level)
            }
            "with_name" => self.parts_of_with_name(receiver, args, level),
            // `'/home/me/.ssh/{}'.format(name)`: the text before the
            // first field.
            "format" if literal => {
                let template = self.parts(receiver, level + 1);
                if !template.whole {
                    return Parts::unknown();
                }
                match template.text.find('{') {
                    Some(at) => Parts::partial(template.text[..at].to_string()),
                    None => template,
                }
            }
            // `'/'.join(['/home/me/.ssh', name])`.
            "join" if literal => self.parts_of_join(receiver, args, level),
            _ => Parts::unknown(),
        }
    }

    /// Returns the path `receiver.with_name(name)` gives: its parent, then the name.
    fn parts_of_with_name(
        &mut self,
        receiver: Node<'_>,
        args: &PythonArgs<'_>,
        level: usize,
    ) -> Parts {
        let Some(parent) = self.value(receiver, level + 1) else {
            return Parts::unknown();
        };
        let parent = join(&parent, "..");
        match args.positional.first().copied() {
            Some(node) => {
                let name = self.parts(node, level + 1);
                Parts {
                    text: join(&parent, &name.text),
                    whole: name.whole,
                }
            }
            None => Parts::unknown(),
        }
    }

    /// Returns the text `separator.join([a, b])` gives, for a list or tuple written out.
    fn parts_of_join(&mut self, receiver: Node<'_>, args: &PythonArgs<'_>, level: usize) -> Parts {
        let separator = self.parts(receiver, level + 1);
        let list = args
            .positional
            .first()
            .copied()
            .filter(|list| matches!(list.kind(), node_kinds::LIST | node_kinds::TUPLE));
        let Some(list) = list.filter(|_| separator.whole) else {
            return Parts::unknown();
        };
        let mut cursor = list.walk();
        let items: Vec<Node<'_>> = list
            .named_children(&mut cursor)
            .filter(|item| item.kind() != node_kinds::COMMENT)
            .collect();
        let mut text = String::new();
        for (at, item) in items.into_iter().enumerate() {
            if at > 0 {
                text.push_str(&separator.text);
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

    /// Returns the path argument at `at` or named `names`.
    ///
    /// It is unknown when `*args` may hold it, and `None` when the call has
    /// none.
    pub(super) fn target(
        &mut self,
        args: &PythonArgs<'_>,
        at: usize,
        names: &[&str],
    ) -> Option<Arg> {
        match args.get(at, names) {
            // A path counted from a directory handle is dynamic.
            Some(node) if args.dir_fd => Some(Arg::Unknown(crate::shorten(self.text(node)))),
            Some(node) => Some(self.arg(node)),
            None if args.splat => Some(Arg::Unknown("*args".to_string())),
            None => None,
        }
    }
}

/// Returns `text` as `os.path.expandvars` expands it.
///
/// `$HOME` becomes `~`, and a text with any other variable is not worked out.
fn expand_vars(text: &str) -> Option<String> {
    if let Some(rest) = text
        .strip_prefix("$HOME")
        .or_else(|| text.strip_prefix("${HOME}"))
    {
        (!rest.contains('$')).then(|| format!("~{rest}"))
    } else {
        (!text.contains(['$', '%'])).then(|| text.to_string())
    }
}
