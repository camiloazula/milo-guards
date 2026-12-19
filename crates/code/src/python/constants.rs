//! The strings, objects and names the Python code binds, found before the walk.

use std::collections::HashMap;

use tree_sitter::Node;

use crate::constants::{Bindings, CodeScope};
use crate::parse_budget::Parsed;
use crate::{parse_budget, MAX_ROUNDS};

use super::args::PythonArgs;
use super::call_kinds::{kind, PythonCallKind};
use super::node_kinds;
use super::tables::{CONFIG, PATH, TAR, ZIP};
use super::{parse, translate_newlines, PythonReader};

/// The names one node binds, for [`PythonReader::bindings`].
#[derive(Default)]
struct NamesBound {
    /// The names.
    names: Vec<String>,
    /// Whether [`PythonReader::note_round`] reads what these names are set to.
    ///
    /// It does when they are one identifier, set by a plain assignment, a
    /// walrus or a `for`.
    read: bool,
}

/// What an assignment or a loop sets a name to, for [`PythonReader::note_round`].
struct PythonValuesSet {
    /// The strings, each in turn for a loop.
    values: Vec<String>,
    /// The folder the name stands for a path below.
    folder: Option<String>,
    /// Whether every value is a string the reader gives whole, or a known
    /// folder.
    ///
    /// A folder stands for a path below it.
    whole: bool,
}

impl PythonReader<'_> {
    /// Notes each string a name is set to anywhere in the code.
    ///
    /// This is for the reads of files ([`Self::read_target`]). A name is set
    /// by an assignment, or by a loop over strings written out. A loop may
    /// also set it to a folder it is somewhere under (`for p in
    /// Path(d).glob('*')`). Every string is noted, up to a number of bytes in
    /// all and a length for each ([`Constants`]). A name set to more is
    /// dropped. So is a name set to a string built from one of those. A read
    /// of it is code the reader does not follow. A name grown in place
    /// (`k += …`) is dropped too. Whatever else the name is set to adds none.
    /// The names the code sets to an archive or a config parser are noted here
    /// as well.
    pub(super) fn collect_constants(&mut self, root: Node<'_>) {
        // Every way a name is bound other than the ones read below as a
        // string it is set to: those names are not worked out whole.
        let bindings = self.bindings(root, CodeScope::Top);
        if bindings.too_deep {
            self.constants.mark_all_unresolved();
        }
        self.bound.extend(bindings.all);
        for name in bindings.loose {
            self.constants.mark(&name);
        }
        let mut found = Vec::new();
        parse_budget::for_each_node(self.budget, root, |node| match node.kind() {
            node_kinds::ASSIGNMENT
            | node_kinds::NAMED_EXPRESSION
            | node_kinds::FOR_STATEMENT
            | node_kinds::FOR_IN_CLAUSE
            | node_kinds::AUGMENTED_ASSIGNMENT
            | node_kinds::AS_PATTERN => {
                found.push(node);
            }
            _ => {}
        });
        let ends = parse_budget::chain_ends(&found, node_kinds::ASSIGNMENT);
        // A name found to be unresolved after a value was worked out from it
        // makes that value stale: the strings are noted again, with it
        // unresolved. Each round marks one more name, so they settle; if they
        // do not within a few, every name is unresolved.
        let mut round = 0;
        loop {
            if round == MAX_ROUNDS {
                self.constants.mark_all_unresolved();
            }
            self.constants.start_round();
            self.note_round(&found, &ends);
            if !self.constants.stale() || round == MAX_ROUNDS {
                break;
            }
            round += 1;
        }
    }

    /// Runs one round of noting the strings the names are set to
    /// ([`Self::collect_constants`]).
    pub(super) fn note_round<'t>(&mut self, found: &[Node<'t>], ends: &HashMap<usize, Node<'t>>) {
        self.cache.constants_on = true;
        for &node in found {
            if node.kind() == node_kinds::AS_PATTERN {
                // `with tarfile.open(…) as t`.
                let alias = node
                    .child_by_field_name("alias")
                    .and_then(|alias| alias.named_child(0));
                if let (Some(value), Some(alias)) = (node.named_child(0), alias) {
                    self.note_object(value, alias);
                }
                continue;
            }
            self.note_binding(node, ends);
        }
        self.cache.constants_on = false;
    }

    /// Notes the strings one assignment, walrus or loop `node` sets its name
    /// to, for [`Self::note_round`].
    fn note_binding<'t>(&mut self, node: Node<'t>, ends: &HashMap<usize, Node<'t>>) {
        let looped = matches!(
            node.kind(),
            node_kinds::FOR_STATEMENT | node_kinds::FOR_IN_CLAUSE
        );
        let (name, value) = match node.kind() {
            node_kinds::NAMED_EXPRESSION => (
                node.child_by_field_name("name"),
                node.child_by_field_name("value"),
            ),
            _ => (
                node.child_by_field_name("left"),
                node.child_by_field_name("right"),
            ),
        };
        let (Some(name), Some(mut value)) = (name, value) else {
            return;
        };
        if name.kind() != node_kinds::IDENTIFIER {
            return;
        }
        let target = name;
        let name = self.text(name);
        if node.kind() == node_kinds::AUGMENTED_ASSIGNMENT {
            // `k += '/id_rsa'`: a string the reader does not work out.
            self.constants.mark(name);
            self.constants.drop_name(name);
            return;
        }
        // `a = b = 'x'` sets `a` to the string too.
        value = parse_budget::chain_end(value, node_kinds::ASSIGNMENT, ends);
        if !looped {
            self.note_object(value, target);
        }
        self.constants.lost = false;
        let set = self.values_set(value, looped);
        if std::mem::take(&mut self.constants.lost) {
            self.constants.mark(name);
            self.constants.drop_name(name);
            return;
        }
        if !set.whole {
            self.constants.mark(name);
        }
        for value in set.values {
            self.constants.note(name, value);
        }
        if let Some(folder) = set.folder {
            self.constants.note_folder(name, folder);
        }
    }

    /// Returns the strings `value` sets a name to.
    ///
    /// For a loop (`for f in ['a', 'b']`) these are each in turn.
    fn values_set(&mut self, value: Node<'_>, looped: bool) -> PythonValuesSet {
        let mut set = PythonValuesSet {
            values: Vec::new(),
            folder: None,
            whole: true,
        };
        if !looped {
            for parts in self.all_parts(&[value]) {
                set.whole &= parts.whole;
                set.values.extend(parts.value());
            }
        } else if matches!(
            value.kind(),
            node_kinds::LIST | node_kinds::TUPLE | node_kinds::SET
        ) {
            // `for f in ['a', 'b']`: each in turn.
            let mut cursor = value.walk();
            let items: Vec<Node<'_>> = value.named_children(&mut cursor).collect();
            for item in items {
                if item.kind() == node_kinds::COMMENT {
                    continue;
                }
                for parts in self.all_parts(&[item]) {
                    set.whole &= parts.whole;
                    set.values.extend(parts.value());
                }
            }
        } else {
            self.constants.begin();
            set.folder = self.listed_under(value, 0);
            // A folder that is one of several is not one.
            self.constants.lost |= self.constants.pending();
            self.constants.begin();
            set.whole = set.folder.is_some();
        }
        set
    }

    /// Collects the names a binding pattern sets.
    ///
    /// Examples are `x`, `x, y`, `(x, y)`, `[x, *y]`, `**kw` and an `as`
    /// target. What is assigned to an attribute or an item binds no name.
    pub(super) fn pattern_names(&self, node: Node<'_>, out: &mut Vec<String>) {
        match node.kind() {
            node_kinds::IDENTIFIER => out.push(self.text(node).to_string()),
            node_kinds::TYPED_PARAMETER => {
                if let Some(first) = node.named_child(0) {
                    self.pattern_names(first, out);
                }
            }
            node_kinds::DEFAULT_PARAMETER | node_kinds::TYPED_DEFAULT_PARAMETER => {
                if let Some(name) = node.child_by_field_name("name") {
                    self.pattern_names(name, out);
                }
            }
            node_kinds::PATTERN_LIST
            | node_kinds::TUPLE_PATTERN
            | node_kinds::LIST_PATTERN
            | node_kinds::LIST_SPLAT_PATTERN
            | node_kinds::DICTIONARY_SPLAT_PATTERN
            | node_kinds::PARENTHESIZED_EXPRESSION
            | node_kinds::AS_PATTERN_TARGET
            | node_kinds::TUPLE
            | node_kinds::LIST
            | node_kinds::EXPRESSION_LIST
            | node_kinds::PARAMETERS
            | node_kinds::DELETE_STATEMENT
            | node_kinds::LAMBDA_PARAMETERS => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.pattern_names(child, out);
                }
            }
            _ => {}
        }
    }

    /// Returns every name `root` binds, and those of them that are `loose`.
    ///
    /// A loose name is not set to a string the reader can work out whole.
    /// These are loose:
    /// - an unpacking, an `as`, a parameter;
    /// - a `def`, a `class`, a `del`;
    /// - a `case` pattern;
    /// - everything bound by the literal code that `exec` and `eval` run, at
    ///   any depth, since it runs in this code's names.
    ///
    /// A name set by plain assignment, a walrus, a `for` or an augmented
    /// assignment is left to [`Self::note_round`]. That reads what it is set
    /// to. In code that `exec` runs ([`CodeScope::Nested`]) every name is
    /// loose.
    pub(super) fn bindings(&mut self, root: Node<'_>, scope: CodeScope) -> Bindings {
        let mut found = Vec::new();
        parse_budget::for_each_node(self.budget, root, |node| match node.kind() {
            node_kinds::ASSIGNMENT
            | node_kinds::NAMED_EXPRESSION
            | node_kinds::FOR_STATEMENT
            | node_kinds::FOR_IN_CLAUSE
            | node_kinds::AUGMENTED_ASSIGNMENT
            | node_kinds::AS_PATTERN
            | node_kinds::PARAMETERS
            | node_kinds::LAMBDA_PARAMETERS
            | node_kinds::FUNCTION_DEFINITION
            | node_kinds::CLASS_DEFINITION
            | node_kinds::DELETE_STATEMENT
            | node_kinds::CASE_PATTERN
            | node_kinds::CALL
            | node_kinds::EXEC_STATEMENT => {
                found.push(node);
            }
            _ => {}
        });
        let mut bindings = Bindings::default();
        for node in found {
            if matches!(node.kind(), node_kinds::CALL | node_kinds::EXEC_STATEMENT) {
                self.nested_bindings(node, &mut bindings);
                continue;
            }
            let Some(bound) = self.names_bound(node) else {
                continue;
            };
            bindings.record(bound.names, scope, bound.read);
        }
        bindings
    }

    /// Returns the names one binding `node` sets.
    ///
    /// It is `None` when the node binds nothing (`x: int`).
    fn names_bound(&mut self, node: Node<'_>) -> Option<NamesBound> {
        let mut bound = NamesBound::default();
        let names = &mut bound.names;
        match node.kind() {
            node_kinds::ASSIGNMENT => return self.assignment_bound(node),
            node_kinds::NAMED_EXPRESSION => {
                if let Some(name) = node.child_by_field_name("name") {
                    self.pattern_names(name, names);
                    bound.read = true;
                }
            }
            node_kinds::FOR_STATEMENT | node_kinds::FOR_IN_CLAUSE => {
                if let Some(left) = node.child_by_field_name("left") {
                    self.pattern_names(left, names);
                    bound.read = left.kind() == node_kinds::IDENTIFIER;
                }
            }
            node_kinds::AUGMENTED_ASSIGNMENT => {
                if let Some(left) = node.child_by_field_name("left") {
                    self.pattern_names(left, names);
                    bound.read = true;
                }
            }
            node_kinds::AS_PATTERN => {
                if let Some(alias) = node.child_by_field_name("alias") {
                    self.pattern_names(alias, names);
                }
            }
            node_kinds::PARAMETERS
            | node_kinds::LAMBDA_PARAMETERS
            | node_kinds::DELETE_STATEMENT => self.pattern_names(node, names),
            node_kinds::FUNCTION_DEFINITION | node_kinds::CLASS_DEFINITION => {
                self.definition_bound(node, names);
            }
            node_kinds::CASE_PATTERN => {
                // A capture pattern, and a name of a class in one.
                parse_budget::for_each_node(self.budget, node, |inner| {
                    if inner.kind() == node_kinds::IDENTIFIER {
                        names.push(self.text(inner).to_string());
                    }
                });
            }
            _ => {}
        }
        Some(bound)
    }

    /// Returns the names an assignment sets.
    ///
    /// They are noted as callable when it sets them to a `lambda`. It is `None`
    /// for `x: int`, which binds nothing.
    fn assignment_bound(&mut self, node: Node<'_>) -> Option<NamesBound> {
        let right = node.child_by_field_name("right")?;
        let mut bound = NamesBound::default();
        if let Some(left) = node.child_by_field_name("left") {
            self.pattern_names(left, &mut bound.names);
            bound.read = left.kind() == node_kinds::IDENTIFIER;
        }
        if right.kind() == node_kinds::LAMBDA {
            self.callables.extend(bound.names.iter().cloned());
        }
        Some(bound)
    }

    /// Collects the name a `def` or a `class` sets, noted as callable.
    ///
    /// A `def`'s name is also noted as a method.
    fn definition_bound(&mut self, node: Node<'_>, names: &mut Vec<String>) {
        if let Some(name) = node.child_by_field_name("name") {
            self.pattern_names(name, names);
            self.callables.extend(names.iter().cloned());
            if node.kind() == node_kinds::FUNCTION_DEFINITION {
                self.methods.extend(names.iter().cloned());
            }
        }
    }

    /// Adds the names literal `exec` code binds to `bindings`.
    ///
    /// The call `node` (or Python 2's `exec` statement) runs the code in this
    /// code's names, at any depth. They are too deep when the nesting is too
    /// deep to list them.
    pub(super) fn nested_bindings(&mut self, node: Node<'_>, bindings: &mut Bindings) {
        for piece in self.code_run(node) {
            if !matches!(
                piece.kind(),
                node_kinds::STRING | node_kinds::CONCATENATED_STRING
            ) {
                continue;
            }
            let Some(text) = self.value(piece, 0) else {
                continue;
            };
            if self.nesting + 1 >= parse_budget::MAX_DEPTH {
                bindings.too_deep = true;
                continue;
            }
            let translated = translate_newlines(&text);
            let tree = match parse(self.budget, &translated) {
                Parsed::Tree(tree) => tree,
                // Code not read may bind any name.
                Parsed::Stopped => {
                    bindings.too_deep = true;
                    continue;
                }
                // Code that does not parse raises before it runs a thing.
                Parsed::Error | Parsed::Failed => continue,
            };
            let mut inner = PythonReader::new(
                &translated,
                self.budget,
                self.cache.aliases.clone(),
                self.modules.clone(),
                self.nesting + 1,
            );
            let nested = inner.bindings(tree.root_node(), CodeScope::Nested);
            self.callables.extend(inner.callables);
            self.methods.extend(inner.methods);
            // Every name the nested code binds is one of this code's.
            bindings.extend(nested);
        }
    }

    /// Returns the arguments of `node` that are code it runs in this code's
    /// names.
    ///
    /// The node is a call, or Python 2's `exec` statement. There are none when
    /// it runs none.
    fn code_run<'t>(&mut self, node: Node<'t>) -> Vec<Node<'t>> {
        let mut code = Vec::new();
        if node.kind() == node_kinds::EXEC_STATEMENT {
            code.extend(node.child_by_field_name("code"));
            return code;
        }
        let Some(function) = node.child_by_field_name("function") else {
            return code;
        };
        let args = PythonArgs::read(node, self.src);
        let name = self.qualified(function, 0);
        match name.as_deref().and_then(kind) {
            Some(PythonCallKind::Eval) => code.extend(args.get(0, &["source", "object"])),
            Some(PythonCallKind::Code) => {
                code.extend(args.get(0, &["stmt", "statement", "command", "expression"]));
                code.extend(args.get(1, &["setup"]));
            }
            _ => {}
        }
        code
    }

    /// Notes `name` as set to an archive or a config parser, whose methods read files.
    ///
    /// Examples are `name = tarfile.open(…)` and `with zipfile.ZipFile(…) as
    /// name`.
    pub(super) fn note_object(&mut self, value: Node<'_>, name: Node<'_>) {
        if name.kind() != node_kinds::IDENTIFIER {
            return;
        }
        let mut class = 0;
        if self.path_like(value, 0) {
            class |= PATH;
        }
        if value.kind() == node_kinds::CALL {
            if let Some(function) = value.child_by_field_name("function") {
                class |= self.class_of(function);
            }
        }
        if class != 0 {
            *self.objects.entry(self.text(name).to_string()).or_default() |= class;
        }
    }

    /// Whether `node` is a `pathlib` path.
    ///
    /// Such paths are `Path(…)`, `Path.home()`, a name the code set to one, and
    /// what a path's own methods and `/` make of it. A method such as `open` of
    /// any other object is not known to open a file.
    pub(super) fn path_like(&mut self, node: Node<'_>, level: usize) -> bool {
        if level > 8 {
            return false;
        }
        match node.kind() {
            node_kinds::PARENTHESIZED_EXPRESSION => node
                .named_child(0)
                .is_some_and(|inner| self.path_like(inner, level + 1)),
            node_kinds::IDENTIFIER => self
                .objects
                .get(self.text(node))
                .is_some_and(|classes| classes & PATH != 0),
            node_kinds::CALL => {
                let Some(function) = node.child_by_field_name("function") else {
                    return false;
                };
                if self.class_of(function) & PATH != 0 {
                    return true;
                }
                let method = function
                    .child_by_field_name("attribute")
                    .map(|attribute| self.text(attribute));
                let object = function.child_by_field_name("object");
                match (method, object) {
                    (
                        Some(
                            "joinpath" | "with_name" | "with_suffix" | "with_stem" | "resolve"
                            | "absolute" | "expanduser",
                        ),
                        Some(object),
                    ) => self.path_like(object, level + 1),
                    _ => false,
                }
            }
            node_kinds::BINARY_OPERATOR => {
                let slash = node
                    .child_by_field_name("operator")
                    .is_some_and(|operator| self.text(operator) == "/");
                slash
                    && node
                        .child_by_field_name("left")
                        .is_some_and(|left| self.path_like(left, level + 1))
            }
            node_kinds::ATTRIBUTE => {
                node.child_by_field_name("attribute")
                    .is_some_and(|attribute| self.text(attribute) == "parent")
                    && node
                        .child_by_field_name("object")
                        .is_some_and(|object| self.path_like(object, level + 1))
            }
            _ => false,
        }
    }

    /// Returns what the call of `function` makes: `TAR`, `ZIP`, `CONFIG`,
    /// `PATH`, or none.
    pub(super) fn class_of(&mut self, function: Node<'_>) -> u8 {
        match self.qualified(function, 0).as_deref() {
            Some(
                "pathlib.Path"
                | "pathlib.PurePath"
                | "pathlib.PosixPath"
                | "pathlib.PurePosixPath"
                | "pathlib.Path.home"
                | "pathlib.Path.cwd",
            ) => PATH,
            Some("tarfile.open") => TAR,
            Some(name) if name.starts_with("tarfile.TarFile") => TAR,
            Some("zipfile.ZipFile" | "zipfile.PyZipFile") => ZIP,
            Some(
                "configparser.ConfigParser"
                | "configparser.RawConfigParser"
                | "configparser.SafeConfigParser"
                | "ConfigParser.ConfigParser"
                | "ConfigParser.RawConfigParser"
                | "ConfigParser.SafeConfigParser",
            ) => CONFIG,
            _ => 0,
        }
    }

    /// Whether `receiver` is an archive or a config parser of the `class`.
    pub(super) fn is_object(&mut self, receiver: Node<'_>, class: u8) -> bool {
        match receiver.kind() {
            node_kinds::IDENTIFIER => self
                .objects
                .get(self.text(receiver))
                .is_some_and(|classes| classes & class != 0),
            node_kinds::CALL => receiver
                .child_by_field_name("function")
                .is_some_and(|function| self.class_of(function) & class != 0),
            _ => false,
        }
    }

    /// Returns the folder that what `node` lists is under, when the code gives
    /// it.
    ///
    /// The calls `Path(d).glob(…)`, `.rglob(…)`, `.iterdir()` and
    /// `glob.glob(d + '/*')` list paths that start with it. So a name a loop sets to each is
    /// a path somewhere below the folder. Calls like `sorted(…)` and `list(…)`
    /// are looked through.
    pub(super) fn listed_under(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        if level > 8 || node.kind() != node_kinds::CALL {
            return None;
        }
        let function = node.child_by_field_name("function")?;
        let args = PythonArgs::read(node, self.src);
        let name = self.qualified(function, 0);
        match name.as_deref() {
            Some("sorted" | "list" | "tuple" | "set" | "reversed" | "iter" | "enumerate") => {
                let inner = args.positional.first().copied()?;
                return self.listed_under(inner, level + 1);
            }
            Some("glob.glob" | "glob.iglob") => {
                let pattern = args.get(0, &["pathname"])?;
                let parts = self.parts(pattern, 0);
                let end = parts.text.rfind('/')? + 1;
                return Some(parts.text[..end].to_string());
            }
            _ => {}
        }
        let method = function.child_by_field_name("attribute")?;
        if !matches!(self.text(method), "glob" | "rglob" | "iterdir") {
            return None;
        }
        let receiver = function.child_by_field_name("object")?;
        let parts = self.parts(receiver, 0);
        let end = parts.text.rfind('/').map_or(0, |at| at + 1);
        match parts.whole {
            // The folder itself.
            true if parts.text.ends_with('/') => Some(parts.text),
            true => Some(format!("{}/", parts.text)),
            false if end > 0 => Some(parts.text[..end].to_string()),
            false => None,
        }
    }
}
