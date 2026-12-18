//! The walk over the syntax tree and the statements it meets.

use tree_sitter::Node;

use crate::arg::Arg;
use crate::ruby_perl_shared::ScriptReader;
use crate::{parse_budget, path, Act, Ancestor, Language};

use super::node_kinds;
use super::tables::{HANDLE_METHODS, POSIX_PURE, SIGNAL_WORDS, SPEC_METHODS};
use super::values::is_plain_string;
use super::PerlReader;

impl<'s> PerlReader<'s, '_> {
    /// Notes what the walk needs ahead of it.
    ///
    /// It notes the subs the code declares, and whether it can make a call the
    /// reader does not name (`AUTOLOAD`).
    pub(super) fn prepare(&mut self, root: Node<'_>) {
        let mut names = Vec::new();
        parse_budget::for_each_node(self.budget, root, |node| {
            if matches!(
                node.kind(),
                node_kinds::SUBROUTINE_DECLARATION_STATEMENT
                    | node_kinds::METHOD_DECLARATION_STATEMENT
            ) {
                if let Some(name) = node.child_by_field_name("name") {
                    names.push(parse_budget::text(&name, self.src).to_string());
                }
            }
        });
        for name in names {
            let base = name.rsplit("::").next().unwrap_or_default().to_string();
            if matches!(
                base.as_str(),
                "AUTOLOAD" | "DESTROY" | "import" | "unimport"
            ) {
                self.reading.unread(&name);
            }
            self.declared.insert(base);
        }
    }

    /// Reads one node of the walk: what it does, by its kind.
    pub(super) fn visit(
        &mut self,
        node: Node<'_>,
        field: Option<&'static str>,
        above: &[Ancestor<'_>],
    ) {
        // A keyword or a delimiter is the business of the node it is in.
        if !node.is_named() {
            return;
        }
        let parent = above.last().map(|ancestor| ancestor.node);
        match node.kind() {
            node_kinds::FUNCTION_CALL_EXPRESSION
            | node_kinds::AMBIGUOUS_FUNCTION_CALL_EXPRESSION
            | node_kinds::FUNC1OP_CALL_EXPRESSION
            | node_kinds::FUNC0OP_CALL_EXPRESSION => self.call_node(node),
            // A call with no arguments and no parentheses (`die`, `unlink`).
            node_kinds::FUNCTION if field != Some("function") => self.bare_function(node, parent),
            node_kinds::BAREWORD if self.text(node) == "dump" => self.unread(node),
            node_kinds::METHOD_CALL_EXPRESSION => self.method(node),
            // `$f->(…)`: a call of what a value holds.
            node_kinds::CODEREF_CALL_EXPRESSION | node_kinds::GOTO_EXPRESSION => self.unread(node),
            node_kinds::SORT_EXPRESSION => self.sort(node),
            node_kinds::EVAL_EXPRESSION => self.eval(node),
            node_kinds::REQUIRE_EXPRESSION => self.unread(node),
            node_kinds::USE_STATEMENT => self.use_statement(node),
            node_kinds::COMMAND_STRING => self.command_string(node),
            node_kinds::COMMAND_HEREDOC_TOKEN => self.command_heredoc(node),
            // What Perl runs by its own rules.
            node_kinds::FORMAT_STATEMENT
            | node_kinds::CLASS_STATEMENT
            | node_kinds::ROLE_STATEMENT
            | node_kinds::ASYNC_BLOCK_EXPRESSION
            | node_kinds::AWAIT_EXPRESSION => self.unread(node),
            // `<>` and `<ARGV>` open the files the command line names, as a
            // two-argument `open` does.
            node_kinds::READLINE_EXPRESSION => self.readline(node),
            node_kinds::SUBSTITUTION_REGEXP => self.substitution(node),
            node_kinds::MATCH_REGEXP | node_kinds::QUOTED_REGEXP if self.holds_code(node) => {
                self.unread(node);
            }
            node_kinds::ASSIGNMENT_EXPRESSION => self.assignment(node),
            node_kinds::LOCALIZATION_EXPRESSION => self.localization(node, field, parent),
            node_kinds::POSTINC_EXPRESSION | node_kinds::PREINC_EXPRESSION => self.increment(node),
            node_kinds::UNDEF_EXPRESSION => self.undef(node),
            // A reference to the environment may be written through.
            node_kinds::REFGEN_EXPRESSION
                if node.named_child(0).is_some_and(|inner| self.is_env(inner)) =>
            {
                self.act(Act::Environment);
            }
            node_kinds::POD => self.pod(node, parent),
            node_kinds::ARRAY
            | node_kinds::HASH
            | node_kinds::CONTAINER_VARIABLE
            | node_kinds::SLICE_CONTAINER_VARIABLE
                if self.container_of(node, "INC") =>
            {
                // Where a `require` and a `use` look.
                self.unread(node);
            }
            node_kinds::SCALAR if self.varname(node) == Some("^I") => self.unread(node),
            _ => {}
        }
    }

    /// Reads a call written with its arguments, by its shape.
    fn call_node(&mut self, node: Node<'_>) {
        if let Some(call) = self.shape(node) {
            self.call(&call);
        }
    }

    /// Reads a heredoc whose body runs as a command: a script the reader cannot
    /// see.
    fn command_heredoc(&mut self, node: Node<'_>) {
        let shown = crate::shorten(self.text(node));
        self.act(Act::Script(Arg::Unknown(shown)));
    }

    /// Notes that `$x++` or `--$x` sets its operand.
    fn increment(&mut self, node: Node<'_>) {
        if let Some(operand) = node.child_by_field_name("operand").or(node.named_child(0)) {
            self.target(operand, None);
        }
    }

    /// Reads a call with no arguments and no parentheses (`die`, `unlink`).
    ///
    /// A name that only names a sub, such as `\&foo`, is no call.
    fn bare_function(&mut self, node: Node<'_>, parent: Option<Node<'_>>) {
        let parent_kind = parent.map_or("", |parent| parent.kind());
        let text = self.text(node);
        // `\&foo` and `defined &foo` name a sub and do not call it;
        // `sort foo @list` is read where `sort` is.
        let named_only = matches!(
            parent_kind,
            node_kinds::REFGEN_EXPRESSION | node_kinds::SORT_EXPRESSION
        ) || (text.starts_with('&')
            && parent.is_some_and(|parent| {
                let name = self.text(parent);
                name.starts_with("defined") || name.starts_with("exists")
            }));
        if !named_only {
            let call = self.shape_of(node, node, Vec::new(), None);
            self.call(&call);
        }
    }

    /// Notes a `sort` that calls a sub by name as code it does not read.
    ///
    /// Those are `sort NAME LIST` and `sort $by LIST`.
    fn sort(&mut self, node: Node<'_>) {
        let by = node.child_by_field_name("callback");
        if by.is_some_and(|by| by.kind() != node_kinds::BLOCK) {
            self.unread(node);
        }
    }

    /// Reads a backtick string, which the shell runs.
    fn command_string(&mut self, node: Node<'_>) {
        let parts = self.literal(node, 1);
        let script = path(parts.value(), self.text(node));
        self.act(Act::Script(script));
    }

    /// Notes `<>` and `<ARGV>` as code it does not read.
    ///
    /// They open the files the command line names, as a two-argument `open` does.
    fn readline(&mut self, node: Node<'_>) {
        let handle = node.named_child(0).map(|handle| self.text(handle).trim());
        if handle.is_none_or(|handle| handle == "ARGV") {
            self.unread(node);
        }
    }

    /// Notes an `s///` that runs code as code it does not read.
    ///
    /// It does with the `e` modifier or with a code block.
    fn substitution(&mut self, node: Node<'_>) {
        let evaluates = node
            .child_by_field_name("modifiers")
            .is_some_and(|modifiers| self.text(modifiers).contains('e'));
        if evaluates || self.holds_code(node) {
            self.unread(node);
        }
    }

    /// Notes that `local x` sets `x`, unless it is the left side of an assignment.
    fn localization(
        &mut self,
        node: Node<'_>,
        field: Option<&'static str>,
        parent: Option<Node<'_>>,
    ) {
        let assigned = field == Some("left")
            && parent.is_some_and(|parent| parent.kind() == node_kinds::ASSIGNMENT_EXPRESSION);
        if !assigned {
            if let Some(inner) = node.named_child(0) {
                self.target(inner, None);
            }
        }
    }

    /// Notes that `undef x` sets `x`.
    ///
    /// When `x` is `@INC`, it also notes the call as code it does not read.
    fn undef(&mut self, node: Node<'_>) {
        if let Some(operand) = node.named_child(0) {
            self.target(operand, None);
            if self.container_of(operand, "INC") {
                self.unread(node);
            }
        }
    }

    /// Reads a pod document, unless the grammar starts it mid-expression.
    ///
    /// Started in the middle of an expression, it is no document to Perl.
    fn pod(&mut self, node: Node<'_>, parent: Option<Node<'_>>) {
        let after_statement = match node.prev_sibling() {
            None => true,
            Some(before) => {
                matches!(self.text(before).trim_end().chars().last(), Some(';' | '}'))
            }
        };
        let at_top = parent.is_none_or(|parent| {
            matches!(parent.kind(), node_kinds::SOURCE_FILE | node_kinds::BLOCK)
        });
        if !after_statement || !at_top {
            self.unread(node);
        }
    }

    /// Returns the name a variable node holds, without its sigil.
    pub(super) fn varname(&self, node: Node<'_>) -> Option<&'s str> {
        let mut cursor = node.walk();
        let name = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == node_kinds::VARNAME && child.named_child_count() == 0)?;
        Some(self.text(name))
    }

    /// Whether `node` is a variable, an element or a slice of the container
    /// `name`.
    ///
    /// Examples are `@INC`, `$INC{x}` and `%INC`.
    pub(super) fn container_of(&self, node: Node<'_>, name: &str) -> bool {
        match node.kind() {
            node_kinds::ARRAY
            | node_kinds::HASH
            | node_kinds::CONTAINER_VARIABLE
            | node_kinds::SLICE_CONTAINER_VARIABLE => self.varname(node) == Some(name),
            node_kinds::HASH_ELEMENT_EXPRESSION
            | node_kinds::SLICE_EXPRESSION
            | node_kinds::KEYVAL_EXPRESSION => node
                .child_by_field_name("hash")
                .is_some_and(|inner| self.varname(inner) == Some(name)),
            node_kinds::ARRAY_ELEMENT_EXPRESSION => node
                .child_by_field_name("array")
                .is_some_and(|inner| self.varname(inner) == Some(name)),
            _ => false,
        }
    }

    /// Whether `node` is the environment, or an element or a slice of it.
    pub(super) fn is_env(&self, node: Node<'_>) -> bool {
        self.container_of(node, "ENV")
    }

    /// Whether a pattern or a replacement holds code Perl runs when it matches.
    ///
    /// Examples are `(?{ … })` and `(??{ … })`.
    pub(super) fn holds_code(&self, node: Node<'_>) -> bool {
        let text = self.text(node);
        text.contains("(?{") || text.contains("(??{") || text.contains("(?(?{")
    }

    /// Notes a write to `target`.
    ///
    /// It is a write to the environment, or to what makes Perl run what the
    /// reader cannot follow: the load path, a glob, `$0`. The `value` is what
    /// it is set to, when it is.
    pub(super) fn target(&mut self, target: Node<'_>, value: Option<Node<'_>>) {
        let mut stack = vec![target];
        let mut environment = false;
        let mut seen = 0;
        while let Some(next) = stack.pop() {
            seen += 1;
            if seen > 1024 || !self.budget.walk(1) {
                break;
            }
            match next.kind() {
                node_kinds::LIST_EXPRESSION
                | node_kinds::PARENTHESIZED_EXPRESSION
                | node_kinds::LOCALIZATION_EXPRESSION
                | node_kinds::VARIABLE_DECLARATION => {
                    let mut cursor = next.walk();
                    let children: Vec<Node<'_>> = next.named_children(&mut cursor).collect();
                    stack.extend(children);
                }
                node_kinds::GLOB
                | node_kinds::GLOB_DEREF_EXPRESSION
                | node_kinds::GLOB_SLOT_EXPRESSION => self.unread(next),
                node_kinds::SCALAR if matches!(self.varname(next), Some("0" | "^X" | "^I")) => {
                    self.unread(next);
                }
                _ if self.is_env(next) => environment = true,
                _ if ["INC", "ISA"]
                    .iter()
                    .any(|name| self.container_of(next, name)) =>
                {
                    self.unread(next);
                }
                _ if self.container_of(next, "SIG")
                    && !value.is_some_and(|value| self.harmless_signal(value)) =>
                {
                    self.unread(next);
                }
                _ => {}
            }
        }
        if environment {
            self.act(Act::Environment);
        }
    }

    /// Whether a `%SIG` entry set to `value` calls no sub named by a string.
    ///
    /// The code may give a sub's name as a string.
    ///
    /// Such values are a sub written out, a reference to a named sub,
    /// `IGNORE` and `DEFAULT`.
    pub(super) fn harmless_signal(&mut self, value: Node<'_>) -> bool {
        match value.kind() {
            node_kinds::ANONYMOUS_SUBROUTINE_EXPRESSION | node_kinds::UNDEF_EXPRESSION => true,
            node_kinds::REFGEN_EXPRESSION => value
                .named_child(0)
                .is_some_and(|inner| inner.kind() == node_kinds::FUNCTION),
            node_kinds::STRING_LITERAL | node_kinds::INTERPOLATED_STRING_LITERAL => {
                let parts = self.literal(value, 1);
                parts
                    .value()
                    .is_some_and(|text| SIGNAL_WORDS.contains(&text.as_str()))
            }
            _ => false,
        }
    }

    pub(super) fn assignment(&mut self, node: Node<'_>) {
        let (Some(left), right) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            return;
        };
        self.target(left, right);
    }

    /// Reads `eval` and `do FILE`.
    ///
    /// An `eval` of a literal string is code Perl runs, read again. `eval { …
    /// }` is read where it is. Any other is not read. `do FILE` runs a file.
    pub(super) fn eval(&mut self, node: Node<'_>) {
        let Some(first) = node.named_child(0) else {
            self.unread(node);
            return;
        };
        match first.kind() {
            node_kinds::BLOCK => {}
            node_kinds::FILENAME => self.unread(node),
            _ => {
                let parts = self.parts(first, 1);
                if let Some(code) = parts.value().filter(|_| is_plain_string(first)) {
                    self.act(Act::Code(Language::Perl, code));
                } else {
                    self.unread(node);
                }
            }
        }
    }

    /// Reads `use` and `no`, and accepts only some pragmas and modules.
    ///
    /// It accepts the pragmas that change nothing the reader reads. It accepts
    /// the modules it has rows for, imported only by the names of those rows.
    /// Any other loads code the reader does not read.
    pub(super) fn use_statement(&mut self, node: Node<'_>) {
        let Some(module) = node.child_by_field_name("module") else {
            self.unread(node);
            return;
        };
        let module = self.text(module);
        let mut cursor = node.walk();
        let imports: Vec<Node<'_>> = node
            .named_children(&mut cursor)
            .filter(|child| {
                child.kind() != node_kinds::PACKAGE && child.kind() != node_kinds::COMMENT
            })
            .collect();
        let allowed: &[&str] = match module {
            "strict" | "warnings" | "utf8" | "integer" | "feature" | "File::Spec"
            | "File::Basename" => return,
            "File::Path" => &["mkpath", "make_path", "rmtree", "remove_tree"],
            "File::Copy" => &["copy", "move", "cp", "mv", "syscopy"],
            "IPC::Open2" => &["open2"],
            "IPC::Open3" => &["open3"],
            "POSIX" if !imports.is_empty() => &POSIX_PURE,
            _ => {
                self.unread(node);
                return;
            }
        };
        for import in imports {
            let words = self.words(import);
            if !words
                .as_ref()
                .is_some_and(|words| words.iter().all(|word| allowed.contains(&word.as_str())))
            {
                self.unread(node);
                return;
            }
        }
    }

    /// Returns the words a list of names gives, when all are written out.
    ///
    /// Examples are `qw(a b)`, `'a', 'b'` and `()`.
    pub(super) fn words(&mut self, node: Node<'_>) -> Option<Vec<String>> {
        let mut found = Vec::new();
        for item in self.items(node) {
            match item.kind() {
                node_kinds::STUB_EXPRESSION => {}
                node_kinds::QUOTED_WORD_LIST => {
                    let text = self.text(item);
                    let content = item
                        .child_by_field_name("content")
                        .map_or("", |content| self.text(content));
                    if text.contains('\\') {
                        return None;
                    }
                    found.extend(content.split_whitespace().map(str::to_string));
                }
                node_kinds::STRING_LITERAL | node_kinds::INTERPOLATED_STRING_LITERAL => {
                    found.push(self.literal(item, 1).value()?);
                }
                _ => return None,
            }
        }
        Some(found)
    }

    /// Reads a call of a method.
    pub(super) fn method(&mut self, node: Node<'_>) {
        let Some(method) = node.child_by_field_name("method") else {
            self.unread(node);
            return;
        };
        // `->$name(…)`: a method called by a name the code holds.
        if method.named_child_count() > 0 {
            self.unread(node);
            return;
        }
        let written = self.text(method);
        let name = written.rsplit("::").next().unwrap_or(written);
        if name == "can" {
            self.unread(node);
            return;
        }
        let invocant = node
            .child_by_field_name("invocant")
            .map_or("", |invocant| self.text(invocant));
        let spec =
            matches!(invocant, "File::Spec" | "File::Spec::Unix") && SPEC_METHODS.contains(&name);
        if !spec && !HANDLE_METHODS.contains(&name) && !self.declared.contains(name) {
            self.unread(node);
        }
    }
}
