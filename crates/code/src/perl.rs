//! Inline Perl: the calls that delete, write, move and run, with the paths
//! they name, found with ts-parser-perl (behind the crate's `perl`
//! feature).
//!
//! A call is found by its name as written, bare or qualified
//! (`unlink`, `CORE::unlink`, `File::Path::rmtree`), with or without
//! parentheses. A path is a literal string (`'…'`, `"…"` that interpolates
//! nothing or only `$ENV{HOME}`, `q()`, `qq()`), `$ENV{HOME}` (the home
//! directory), a `.` join of those, `File::Spec->catfile` or `catdir` of
//! those, or `glob('…')`. What the code sets is a path only known when it
//! runs. A call the reader has no row for, that is neither a built-in that
//! only works on values nor a sub the code declares, is an `Unread` act: Perl
//! has no import that is not a `use`, and a `use` of anything beyond a few
//! pragmas and the modules the reader has rows for is `Unread` too.
//!
//! Nothing is understood (see [`crate::strict`]): [`read`] finds the acts,
//! and a caller that finds none in Perl says unknown.

use std::collections::HashSet;

use tree_sitter::Node;

use super::{
    environment, kill, mode, named_path, path, read_path, walk, Act, Ancestor, Language, Parts,
    Reading,
};
use crate::scan;
use crate::unit::{self, Arg, Budget, Parsed, Refusal, MAX_TREE_DEPTH};

/// The reading of Perl `code`: the acts it is certain to do. Code with an
/// error, and code whose parse is stopped, is not read through: an `Unread`
/// alone.
pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    let mut reading = Reading::default();
    let Parsed::Tree(tree) = parse(budget, code) else {
        reading.unread(code);
        return reading;
    };
    let root = tree.root_node();
    let mut reader = Reader {
        src: code,
        budget,
        reading,
        declared: HashSet::new(),
        nesting: 0,
    };
    // A first line `#!…` is read by Perl when it runs the code as a file.
    if shebang_runs_more(code) {
        reader.reading.unread(code);
    }
    reader.prepare(root);
    walk(budget, root, |node, field, above| {
        reader.visit(node, field, above);
        true
    });
    // A walk that ran out is code not read.
    if budget.is_spent()
        && !reader
            .reading
            .acts
            .iter()
            .any(|act| matches!(act, Act::Unread(_)))
    {
        reader.reading.unread(code);
    }
    reader.reading
}

/// Whether the first line of `code`, a `#!` line, makes Perl run more than
/// the code when it runs it as a file: Perl applies the switches on it (`-n`,
/// `-p`, `-i`, `-M`, `-I`, `-x` …), and runs as the program it names a line
/// that has no `perl` in it. Whatever is on the line after its program, any
/// word that starts with a `-`, counts.
pub(super) fn shebang_runs_more(code: &str) -> bool {
    let Some(line) = code.lines().next().and_then(|line| line.strip_prefix("#!")) else {
        return false;
    };
    !line.contains("perl") || line.split_whitespace().any(|word| word.starts_with('-'))
}

/// Whether `code` parses whole, read as [`read`] reads it.
///
/// Code whose parse is stopped (see [`Budget`]) is not said to parse.
pub(super) fn parses(code: &str, budget: &Budget) -> bool {
    matches!(parse(budget, code), Parsed::Tree(_))
}

/// Whether `code` may hand a program it starts something to read on its
/// input: an `open` of a pipe to a program (`|-`, a leading `|`, a mode only
/// known when it runs), `open2` and `open3`. Code that does not parse may.
pub(super) fn gives_input(code: &str, budget: &Budget) -> bool {
    let Parsed::Tree(tree) = parse(budget, code) else {
        return true;
    };
    let mut reader = Reader::new(code, budget);
    let mut found = false;
    unit::for_each_node(budget, tree.root_node(), |node| {
        let Some(call) = reader.shape(node) else {
            return;
        };
        let base = call.base();
        found |=
            matches!(base, "open2" | "open3") && call.qualifier_is(&["IPC::Open2", "IPC::Open3"]);
        if base == "open" && call.qualified().is_none() {
            found |= reader.open_pipes_to(&call.args);
        }
    });
    found || budget.is_spent()
}

/// Whether `code` may hand a shell a list of words: a call that starts a
/// program (`system`, `exec`, `open2`, `open3`, a list `open` of a pipe) given
/// more than one word, an array, or a program in a block (`system { $p }
/// @args`). On Windows Perl joins such words into a line a shell may read.
/// Code that does not parse may.
pub(super) fn gives_shell_a_list(code: &str, budget: &Budget) -> bool {
    let Parsed::Tree(tree) = parse(budget, code) else {
        return true;
    };
    let reader = Reader::new(code, budget);
    let mut found = false;
    unit::for_each_node(budget, tree.root_node(), |node| {
        let Some(call) = reader.shape(node) else {
            return;
        };
        let base = call.base();
        let words: &[Node<'_>] = match base {
            "system" | "exec" if call.qualified().is_none() => &call.args,
            "open2" if call.qualifier_is(&["IPC::Open2"]) => call.args.get(2..).unwrap_or_default(),
            "open3" if call.qualifier_is(&["IPC::Open3"]) => call.args.get(3..).unwrap_or_default(),
            "open" if call.qualified().is_none() && call.args.len() > 3 => &call.args[2..],
            _ => return,
        };
        found |= call.indirect.is_some()
            || words.len() > 1
            || words.iter().any(|word| word.kind() == "array");
    });
    found || budget.is_spent()
}

/// Parse `code` as Perl, within what is left of `budget`. Code whose
/// openers nest deeper than [`MAX_TREE_DEPTH`], that goes past what the
/// grammar's scanner holds, or that holds a character the scanner reads by the
/// host's C library (see [`scan::perl`]), is not read.
///
/// The grammar closes some constructs the code leaves open at its end with a
/// token of its own that holds no text (`print (` and `foo(1,` get a `)`
/// that is not there) or with an `unterminated_quote`, where Perl raises:
/// such code is code with an error. And a `pod` that starts a line in the
/// middle of an expression (`my $x` and then `=foo();`) is read by the
/// grammar as a document, where Perl reads an assignment: a document is read
/// only after a statement that ends (see [`Reader::visit`]).
pub(super) fn parse(budget: &Budget, code: &str) -> Parsed {
    let parsed = unit::parse(budget, &ts_parser_perl::LANGUAGE.into(), code, |code| {
        let scanned = scan::perl(code);
        let refused = scanned.depth > MAX_TREE_DEPTH
            || scanned.raw_depth > MAX_TREE_DEPTH
            || scanned.marks > 0
            || scanned.classed > 0;
        (scanned, refused.then_some(Refusal::Stopped))
    });
    let Parsed::Tree(tree) = parsed else {
        return parsed;
    };
    let mut closed = true;
    unit::for_each_node(budget, tree.root_node(), |node| {
        if node.kind() == "unterminated_quote"
            || (node.child_count() == 0
                && !node.is_named()
                && node.start_byte() == node.end_byte()
                && node.kind() != "\0")
        {
            closed = false;
        }
    });
    if budget.is_spent() {
        return Parsed::Stopped;
    }
    if closed {
        Parsed::Tree(tree)
    } else {
        budget.met_error();
        Parsed::Error
    }
}

/// The built-ins that only work on values (and the handles the code opened),
/// and name no file: a path given to one is no path a file is opened at.
const PURE: &[&str] = &[
    "print",
    "say",
    "printf",
    "sprintf",
    "length",
    "join",
    "split",
    "uc",
    "lc",
    "ucfirst",
    "lcfirst",
    "fc",
    "push",
    "pop",
    "shift",
    "unshift",
    "splice",
    "keys",
    "values",
    "each",
    "exists",
    "defined",
    "scalar",
    "abs",
    "int",
    "sqrt",
    "sin",
    "cos",
    "atan2",
    "exp",
    "log",
    "hex",
    "oct",
    "rand",
    "srand",
    "chomp",
    "chop",
    "chr",
    "ord",
    "substr",
    "index",
    "rindex",
    "reverse",
    "wantarray",
    "die",
    "warn",
    "exit",
    "time",
    "times",
    "localtime",
    "gmtime",
    "sleep",
    "alarm",
    "ref",
    "bless",
    "pack",
    "unpack",
    "quotemeta",
    "pos",
    "study",
    "vec",
    "lock",
    "caller",
    "wait",
    "waitpid",
    "fork",
    "getppid",
    "getpwuid",
    "getpwnam",
    "getlogin",
    "close",
    "closedir",
    "binmode",
    "eof",
    "read",
    "sysread",
    "syswrite",
    "seek",
    "sysseek",
    "tell",
    "telldir",
    "seekdir",
    "rewinddir",
    "readdir",
    "fileno",
    "getc",
    "readline",
    "flock",
    "select",
    "umask",
    "pipe",
    "stat",
    "lstat",
    "readlink",
    "delete",
    "undef",
    "local",
    "not",
    "return",
    "last",
    "next",
    "redo",
    "lcfirst",
    "sprintf",
    "prototype",
    "formline",
    "chained",
    "utf8::decode",
    "utf8::encode",
    "utf8::upgrade",
    "utf8::downgrade",
    "utf8::is_utf8",
    "sort",
    "map",
    "grep",
    "wait",
    "__PACKAGE__",
    "__FILE__",
    "__LINE__",
    "__SUB__",
    "exists",
];

/// The calls the reader finds a path read in only by what is at it: a path
/// given to one is a path the code lists, an `Opaque` act where it names a
/// place.
const LISTS: [&str; 2] = ["opendir", "glob"];

/// The functions of `POSIX` that only work on values: `use POSIX qw(floor)`
/// is read, a `use POSIX` that imports everything is not.
const POSIX_PURE: [&str; 6] = ["floor", "ceil", "fmod", "pow", "strftime", "mktime"];

/// The functions of `File::Path` that remove what their first arguments
/// name.
const PATH_REMOVE: [&str; 2] = ["rmtree", "remove_tree"];

/// The functions of `File::Path` that make what their first arguments name.
const PATH_MAKE: [&str; 2] = ["mkpath", "make_path"];

/// The functions of `File::Copy` that copy their first argument to their
/// second.
const COPY: [&str; 3] = ["copy", "cp", "syscopy"];

/// The functions of `File::Copy` that move their first argument to their
/// second.
const MOVE: [&str; 2] = ["move", "mv"];

/// The methods of `File::Spec` that work a path out and open nothing.
const SPEC_METHODS: [&str; 13] = [
    "catfile",
    "catdir",
    "tmpdir",
    "curdir",
    "rootdir",
    "updir",
    "canonpath",
    "splitdir",
    "splitpath",
    "catpath",
    "file_name_is_absolute",
    "abs2rel",
    "rel2abs",
];

/// The methods of a file handle (`IO::Handle`, which Perl loads when one is
/// called) that only work on the handle the code opened.
const HANDLE_METHODS: [&str; 14] = [
    "autoflush",
    "binmode",
    "close",
    "eof",
    "fileno",
    "flush",
    "getline",
    "getlines",
    "print",
    "printf",
    "say",
    "opened",
    "input_line_number",
    "isa",
];

/// The signals a `%SIG` entry may be set to by name.
const SIGNAL_WORDS: [&str; 2] = ["IGNORE", "DEFAULT"];

/// The most links of a chain of `.` joins the reader works out: past it, the
/// path is one it does not know.
const MAX_ITEMS: usize = 64 * 1024;

/// What a call is, as the grammar gives it.
struct Shape<'t> {
    /// The name as written, with its `&` and a leading `CORE::` dropped.
    name: String,
    /// The node of the call.
    node: Node<'t>,
    /// The arguments, a list flattened.
    args: Vec<Node<'t>>,
    /// The block a program is named in (`system { $p } @args`).
    indirect: Option<Node<'t>>,
    /// Whether what is called is a value, not a name (`&$f`, `&{"x"}`).
    dynamic: bool,
}

impl Shape<'_> {
    /// The part of the name after its last `::`.
    fn base(&self) -> &str {
        self.name.rsplit("::").next().unwrap_or_default()
    }

    /// The part of the name before its last `::`, if it has one.
    fn qualified(&self) -> Option<&str> {
        self.name.rsplit_once("::").map(|(module, _)| module)
    }

    /// Whether the name is bare or qualified by one of `modules`.
    fn qualifier_is(&self, modules: &[&str]) -> bool {
        self.qualified()
            .is_none_or(|module| modules.contains(&module))
    }
}

struct Reader<'s, 'b> {
    src: &'s str,
    budget: &'b Budget,
    reading: Reading,
    /// The names of the subs the code declares: a call of one is read where
    /// the sub is, and is no call the reader does not know.
    declared: HashSet<String>,
    /// How deep the evaluation of a string is (see [`Reader::parts`]).
    nesting: usize,
}

impl<'s, 'b> Reader<'s, 'b> {
    fn new(src: &'s str, budget: &'b Budget) -> Self {
        Self {
            src,
            budget,
            reading: Reading::default(),
            declared: HashSet::new(),
            nesting: 0,
        }
    }

    fn text(&self, node: Node<'_>) -> &'s str {
        unit::text(&node, self.src)
    }

    fn act(&mut self, act: Act) {
        self.reading.acts.push(act);
    }

    fn unread(&mut self, node: Node<'_>) {
        // One act says as much as a run of them.
        if matches!(self.reading.acts.last(), Some(Act::Unread(_))) {
            return;
        }
        let text = self.text(node).to_string();
        self.reading.unread(&text);
    }

    /// Note what the walk needs ahead of it: the subs the code declares, and
    /// whether it can make a call the reader does not name (`AUTOLOAD`).
    fn prepare(&mut self, root: Node<'_>) {
        let mut names = Vec::new();
        unit::for_each_node(self.budget, root, |node| {
            if matches!(
                node.kind(),
                "subroutine_declaration_statement" | "method_declaration_statement"
            ) {
                if let Some(name) = node.child_by_field_name("name") {
                    names.push(unit::text(&name, self.src).to_string());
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

    /// The arguments of a call node: a list or a parenthesized list
    /// flattened, comments left out.
    fn items<'t>(&self, node: Node<'t>) -> Vec<Node<'t>> {
        let mut found = Vec::new();
        let mut stack = vec![node];
        while let Some(next) = stack.pop() {
            if !self.budget.walk(1) || found.len() > MAX_ITEMS {
                break;
            }
            match next.kind() {
                "list_expression" | "parenthesized_expression" => {
                    let mut cursor = next.walk();
                    let children: Vec<Node<'t>> = next.named_children(&mut cursor).collect();
                    stack.extend(children.into_iter().rev());
                }
                "comment" => {}
                _ => found.push(next),
            }
        }
        found
    }

    /// What `node` is as a call, if it is one.
    fn shape<'t>(&self, node: Node<'t>) -> Option<Shape<'t>> {
        let (function, args, indirect) = match node.kind() {
            "function_call_expression" | "ambiguous_function_call_expression" => {
                let function = node.child_by_field_name("function")?;
                let args = node
                    .child_by_field_name("arguments")
                    .map(|arguments| self.items(arguments))
                    .unwrap_or_default();
                let mut cursor = node.walk();
                let indirect = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "indirect_object");
                (function, args, indirect)
            }
            "func1op_call_expression" | "func0op_call_expression" => {
                let function = node.child_by_field_name("function")?;
                let mut cursor = node.walk();
                let children: Vec<Node<'t>> = node.named_children(&mut cursor).collect();
                let args = children
                    .into_iter()
                    .flat_map(|child| self.items(child))
                    .collect();
                (function, args, None)
            }
            _ => return None,
        };
        Some(self.shape_of(node, function, args, indirect))
    }

    fn shape_of<'t>(
        &self,
        node: Node<'t>,
        function: Node<'t>,
        args: Vec<Node<'t>>,
        indirect: Option<Node<'t>>,
    ) -> Shape<'t> {
        let written = self.text(function).trim();
        let name = written.trim_start_matches('&');
        let name = name.strip_prefix("::").unwrap_or(name);
        let name = name.strip_prefix("main::").unwrap_or(name);
        let name = name
            .strip_prefix("CORE::")
            .filter(|rest| !rest.starts_with("GLOBAL::"))
            .unwrap_or(name);
        // `&foo` names a sub; `&$f` and `&{"x"}` hold what they call.
        let dynamic = function
            .named_child(0)
            .is_some_and(|inner| inner.kind() != "varname" || inner.named_child_count() > 0);
        Shape {
            name: name.to_string(),
            node,
            args,
            indirect,
            dynamic,
        }
    }

    fn visit(&mut self, node: Node<'_>, field: Option<&'static str>, above: &[Ancestor<'_>]) {
        // A keyword or a delimiter is the business of the node it is in.
        if !node.is_named() {
            return;
        }
        let parent = above.last().map(|ancestor| ancestor.node);
        match node.kind() {
            "function_call_expression"
            | "ambiguous_function_call_expression"
            | "func1op_call_expression"
            | "func0op_call_expression" => {
                if let Some(call) = self.shape(node) {
                    self.call(&call);
                }
            }
            // A call with no arguments and no parentheses (`die`, `unlink`).
            "function" if field != Some("function") => {
                let parent_kind = parent.map_or("", |parent| parent.kind());
                let text = self.text(node);
                // `\&foo` and `defined &foo` name a sub and do not call it;
                // `sort foo @list` is read where `sort` is.
                let named_only = matches!(parent_kind, "refgen_expression" | "sort_expression")
                    || (text.starts_with('&')
                        && parent.is_some_and(|parent| {
                            let name = self.text(parent);
                            name.starts_with("defined") || name.starts_with("exists")
                        }));
                if !named_only {
                    let call = self.shape_of(node, node, Vec::new(), None);
                    self.call(&call);
                }
            }
            "bareword" if self.text(node) == "dump" => self.unread(node),
            "method_call_expression" => self.method(node),
            // `$f->(…)`: a call of what a value holds.
            "coderef_call_expression" | "goto_expression" => self.unread(node),
            "sort_expression" => {
                // `sort NAME LIST` and `sort $by LIST` call a sub by name.
                let by = node.child_by_field_name("callback");
                if by.is_some_and(|by| by.kind() != "block") {
                    self.unread(node);
                }
            }
            "eval_expression" => self.eval(node),
            "require_expression" => self.unread(node),
            "use_statement" => self.use_statement(node),
            "command_string" => {
                let parts = self.literal(node, 1);
                let script = path(parts.value(), self.text(node));
                self.act(Act::Script(script));
            }
            "command_heredoc_token" => {
                let shown = super::shorten(self.text(node));
                self.act(Act::Script(Arg::Unknown(shown)));
            }
            // What Perl runs by its own rules.
            "format_statement"
            | "class_statement"
            | "role_statement"
            | "async_block_expression"
            | "await_expression" => self.unread(node),
            // `<>` and `<ARGV>` open the files the command line names, as a
            // two-argument `open` does.
            "readline_expression" => {
                let handle = node.named_child(0).map(|handle| self.text(handle).trim());
                if handle.is_none_or(|handle| handle == "ARGV") {
                    self.unread(node);
                }
            }
            "substitution_regexp" => {
                let evaluates = node
                    .child_by_field_name("modifiers")
                    .is_some_and(|modifiers| self.text(modifiers).contains('e'));
                if evaluates || self.holds_code(node) {
                    self.unread(node);
                }
            }
            "match_regexp" | "quoted_regexp" => {
                if self.holds_code(node) {
                    self.unread(node);
                }
            }
            "assignment_expression" => self.assignment(node),
            "localization_expression" => {
                let assigned = field == Some("left")
                    && parent.is_some_and(|parent| parent.kind() == "assignment_expression");
                if !assigned {
                    if let Some(inner) = node.named_child(0) {
                        self.target(inner, None);
                    }
                }
            }
            "postinc_expression" | "preinc_expression" | "postdec_expression"
            | "predec_expression" => {
                if let Some(operand) = node.child_by_field_name("operand").or(node.named_child(0)) {
                    self.target(operand, None);
                }
            }
            "undef_expression" => {
                if let Some(operand) = node.named_child(0) {
                    self.target(operand, None);
                    if self.container_of(operand, "INC") {
                        self.unread(node);
                    }
                }
            }
            "refgen_expression" => {
                // A reference to the environment may be written through.
                if node.named_child(0).is_some_and(|inner| self.is_env(inner)) {
                    self.act(Act::Environment);
                }
            }
            "pod" => {
                // A document the grammar starts in the middle of an
                // expression is no document to Perl.
                let after_statement = match node.prev_sibling() {
                    None => true,
                    Some(before) => {
                        matches!(self.text(before).trim_end().chars().last(), Some(';' | '}'))
                    }
                };
                let at_top =
                    parent.is_none_or(|parent| matches!(parent.kind(), "source_file" | "block"));
                if !after_statement || !at_top {
                    self.unread(node);
                }
            }
            "array" | "hash" | "container_variable" | "slice_container_variable"
                if self.container_of(node, "INC") =>
            {
                // Where a `require` and a `use` look.
                self.unread(node);
            }
            "scalar" if self.varname(node) == Some("^I") => self.unread(node),
            _ => {}
        }
    }

    /// The name a variable node holds, without its sigil.
    fn varname(&self, node: Node<'_>) -> Option<&'s str> {
        let mut cursor = node.walk();
        let name = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == "varname" && child.named_child_count() == 0)?;
        Some(self.text(name))
    }

    /// Whether `node` is a variable, an element or a slice of the container
    /// `name` (`@INC`, `$INC{x}`, `%INC`).
    fn container_of(&self, node: Node<'_>, name: &str) -> bool {
        match node.kind() {
            "array" | "hash" | "container_variable" | "slice_container_variable" => {
                self.varname(node) == Some(name)
            }
            "hash_element_expression" | "slice_expression" | "keyval_expression" => node
                .child_by_field_name("hash")
                .is_some_and(|inner| self.varname(inner) == Some(name)),
            "array_element_expression" => node
                .child_by_field_name("array")
                .is_some_and(|inner| self.varname(inner) == Some(name)),
            _ => false,
        }
    }

    /// Whether `node` is the environment, or an element or a slice of it.
    fn is_env(&self, node: Node<'_>) -> bool {
        self.container_of(node, "ENV")
    }

    /// Whether a pattern or a replacement holds code Perl runs when it
    /// matches (`(?{ … })`, `(??{ … })`).
    fn holds_code(&self, node: Node<'_>) -> bool {
        let text = self.text(node);
        text.contains("(?{") || text.contains("(??{") || text.contains("(?(?{")
    }

    /// What a write to `target` is: the environment, or what makes Perl run
    /// what the reader cannot follow (the load path, a glob, `$0`). `value`
    /// is what it is set to, when it is.
    fn target(&mut self, target: Node<'_>, value: Option<Node<'_>>) {
        let mut stack = vec![target];
        let mut environment = false;
        let mut seen = 0;
        while let Some(next) = stack.pop() {
            seen += 1;
            if seen > 1024 || !self.budget.walk(1) {
                break;
            }
            match next.kind() {
                "list_expression"
                | "parenthesized_expression"
                | "localization_expression"
                | "variable_declaration" => {
                    let mut cursor = next.walk();
                    let children: Vec<Node<'_>> = next.named_children(&mut cursor).collect();
                    stack.extend(children);
                }
                "glob" | "glob_deref_expression" | "glob_slot_expression" => self.unread(next),
                "scalar" if matches!(self.varname(next), Some("0" | "^X" | "^I")) => {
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

    /// Whether a `%SIG` entry set to `value` calls no sub by a name the code
    /// gives as a string: a sub written out, a reference to a named sub,
    /// `IGNORE`, `DEFAULT`.
    fn harmless_signal(&mut self, value: Node<'_>) -> bool {
        match value.kind() {
            "anonymous_subroutine_expression" | "undef_expression" => true,
            "refgen_expression" => value
                .named_child(0)
                .is_some_and(|inner| inner.kind() == "function"),
            "string_literal" | "interpolated_string_literal" => {
                let parts = self.literal(value, 1);
                parts
                    .value()
                    .is_some_and(|text| SIGNAL_WORDS.contains(&text.as_str()))
            }
            _ => false,
        }
    }

    fn assignment(&mut self, node: Node<'_>) {
        let (Some(left), right) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            return;
        };
        self.target(left, right);
    }

    /// `eval` of a literal string is code Perl runs, read again; `eval { … }`
    /// is read where it is; any other is not read. `do FILE` runs a file.
    fn eval(&mut self, node: Node<'_>) {
        let Some(first) = node.named_child(0) else {
            self.unread(node);
            return;
        };
        match first.kind() {
            "block" => {}
            "filename" => self.unread(node),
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

    /// `use` and `no`: the pragmas that change nothing the reader reads, and
    /// the modules it has rows for, imported only by the names of those
    /// rows. Any other loads code the reader does not read.
    fn use_statement(&mut self, node: Node<'_>) {
        let Some(module) = node.child_by_field_name("module") else {
            self.unread(node);
            return;
        };
        let module = self.text(module);
        let mut cursor = node.walk();
        let imports: Vec<Node<'_>> = node
            .named_children(&mut cursor)
            .filter(|child| child.kind() != "package" && child.kind() != "comment")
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

    /// The words a list of names gives (`qw(a b)`, `'a', 'b'`, `()`), when
    /// all are written out.
    fn words(&mut self, node: Node<'_>) -> Option<Vec<String>> {
        let mut found = Vec::new();
        for item in self.items(node) {
            match item.kind() {
                "stub_expression" => {}
                "quoted_word_list" => {
                    let text = self.text(item);
                    let content = item
                        .child_by_field_name("content")
                        .map_or("", |content| self.text(content));
                    if text.contains('\\') {
                        return None;
                    }
                    found.extend(content.split_whitespace().map(str::to_string));
                }
                "string_literal" | "interpolated_string_literal" => {
                    found.push(self.literal(item, 1).value()?);
                }
                _ => return None,
            }
        }
        Some(found)
    }

    /// A call of a method.
    fn method(&mut self, node: Node<'_>) {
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

    /// A call: what its name does, and what it does with its arguments.
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    fn call(&mut self, call: &Shape<'_>) {
        if call.dynamic || call.name.starts_with("CORE::GLOBAL::") {
            self.unread(call.node);
            return;
        }
        let base = call.base();
        let args = call.args.as_slice();
        let bare = call.qualified().is_none();
        let acted = match base {
            _ if !bare && !self.module_function(call) => false,
            "unlink" => {
                if args.is_empty() {
                    self.act(Act::Remove(Arg::Unknown("$_".to_string())));
                }
                for at in 0..args.len() {
                    self.each(args, at, false, Act::Remove);
                }
                true
            }
            "rmdir" => {
                if args.is_empty() {
                    self.act(Act::Remove(Arg::Unknown("$_".to_string())));
                }
                self.each(&args[..args.len().min(1)], 0, false, Act::Remove);
                true
            }
            "mkdir" => {
                if args.is_empty() {
                    self.act(Act::Write(Arg::Unknown("$_".to_string())));
                }
                self.each(&args[..args.len().min(1)], 0, false, Act::Write);
                true
            }
            "truncate" | "utime" => {
                let at = usize::from(base == "utime") * 2;
                // A file handle (`truncate FH, 0`) is no path.
                let given = args.get(at).filter(|arg| arg.kind() != "bareword");
                if let Some(given) = given {
                    for path in self.paths(*given, false) {
                        self.act(Act::Write(path));
                    }
                }
                for arg in args.iter().skip(at + 1).filter(|_| base == "utime") {
                    for path in self.paths(*arg, false) {
                        self.act(Act::Write(path));
                    }
                }
                true
            }
            "rmtree" | "remove_tree" => {
                self.tree_paths(args, Act::Remove);
                true
            }
            "mkpath" | "make_path" => {
                self.tree_paths(args, Act::Write);
                true
            }
            "open" => {
                self.open(call);
                true
            }
            "sysopen" => {
                self.sysopen(call);
                true
            }
            "copy" | "cp" | "syscopy" => {
                self.copy(args);
                true
            }
            "move" | "mv" | "rename" => {
                if let (Some(from), Some(to)) = (args.first(), args.get(1)) {
                    if !self.handle(*from) && !self.handle(*to) {
                        let target = self.arg(*to);
                        for source in self.paths(*from, false) {
                            self.act(Act::Move {
                                from: source,
                                to: target.clone(),
                            });
                        }
                    }
                }
                true
            }
            "link" | "symlink" => {
                if let (Some(target), Some(link)) = (args.first(), args.get(1)) {
                    let target = self.arg(*target);
                    let link = self.arg(*link);
                    self.act(Act::Link { target, link });
                }
                true
            }
            "chmod" => {
                if let Some(given) = args.first() {
                    let given_mode = self.mode_of(*given);
                    for arg in args.iter().skip(1) {
                        for path in self.paths(*arg, false) {
                            self.act(Act::Chmod {
                                path,
                                mode: given_mode.clone(),
                            });
                        }
                    }
                }
                true
            }
            "chown" => {
                for arg in args.iter().skip(2) {
                    for path in self.paths(*arg, false) {
                        self.act(Act::Chown(path));
                    }
                }
                true
            }
            "chdir" => {
                let to = match args.first() {
                    Some(dir) => self.arg(*dir),
                    None => Arg::Known("~".to_string()),
                };
                self.act(Act::Chdir(to));
                true
            }
            "system" | "exec" => {
                self.spawn(call);
                true
            }
            "readpipe" => {
                let script = match args.first() {
                    Some(command) => self.arg(*command),
                    None => Arg::Unknown("$_".to_string()),
                };
                self.act(Act::Script(script));
                true
            }
            "open2" | "open3" => {
                let handles = if base == "open2" { 2 } else { 3 };
                let words: Vec<Node<'_>> = args.iter().skip(handles).copied().collect();
                self.command(&words, call.node);
                true
            }
            "kill" => {
                let signal_zero = args
                    .first()
                    .is_some_and(|signal| self.text(*signal).trim() == "0");
                if !signal_zero {
                    for pid in args.iter().skip(1) {
                        let literal = self.parts(*pid, 1).value();
                        let text = literal.unwrap_or_else(|| self.text(*pid).to_string());
                        self.act(kill(&text));
                    }
                }
                true
            }
            "delete" => {
                if args.first().is_some_and(|first| self.is_env(*first)) {
                    self.act(Act::Environment);
                }
                true
            }
            "eval" | "do" => true,
            list if LISTS.contains(&list) => {
                let at = usize::from(list == "opendir");
                if let Some(arg) = args.get(at) {
                    let parts = self.parts(*arg, 1);
                    let found = parts.value().as_deref().and_then(named_path);
                    if let Some(found) = found {
                        self.act(Act::Opaque(found));
                    }
                }
                true
            }
            _ if bare
                && (PURE.contains(&base) || POSIX_PURE.contains(&base) || is_file_test(base)) =>
            {
                true
            }
            _ if !bare && call.qualified() == Some("POSIX") && POSIX_PURE.contains(&base) => true,
            _ if self.declared.contains(base) => true,
            _ => false,
        };
        if !acted {
            self.unread(call.node);
        }
    }

    /// Whether a qualified name is a function of a module the reader has rows
    /// for (`File::Path::rmtree`, `IPC::Open3::open3`).
    fn module_function(&self, call: &Shape<'_>) -> bool {
        let base = call.base();
        match call.qualified() {
            Some("File::Path") => PATH_REMOVE.contains(&base) || PATH_MAKE.contains(&base),
            Some("File::Copy") => COPY.contains(&base) || MOVE.contains(&base),
            Some("IPC::Open2") => base == "open2",
            Some("IPC::Open3") => base == "open3",
            _ => false,
        }
    }

    /// The paths from the argument `at` on, each made into an act.
    fn each(&mut self, args: &[Node<'_>], at: usize, read: bool, act: fn(Arg) -> Act) {
        let Some(arg) = args.get(at) else {
            return;
        };
        for path in self.paths(*arg, read) {
            self.act(act(path));
        }
    }

    /// The arguments of `rmtree` and `mkpath`: paths, lists of them and
    /// arrays of them, with the numbers and the options hash that may follow
    /// left out.
    fn tree_paths(&mut self, args: &[Node<'_>], act: fn(Arg) -> Act) {
        for (at, arg) in args.iter().enumerate() {
            if arg.kind() == "number" || (at > 0 && arg.kind() == "anonymous_hash_expression") {
                continue;
            }
            for path in self.paths(*arg, false) {
                self.act(act(path));
            }
        }
    }

    /// Whether `node` is a file handle, not a path: a bareword, a glob or a
    /// reference to one.
    fn handle(&self, node: Node<'_>) -> bool {
        match node.kind() {
            "bareword" | "glob" | "filehandle" => true,
            "refgen_expression" => node
                .named_child(0)
                .is_some_and(|inner| matches!(inner.kind(), "glob" | "scalar")),
            _ => false,
        }
    }

    /// `copy(FROM, TO)`: the source is read, the target is written; a handle
    /// is no file.
    fn copy(&mut self, args: &[Node<'_>]) {
        if let Some(from) = args.first().filter(|from| !self.handle(**from)) {
            for source in self.paths(*from, true) {
                self.act(Act::Read(source));
            }
        }
        if let Some(to) = args.get(1).filter(|to| !self.handle(**to)) {
            let target = self.arg(*to);
            self.act(Act::Write(target));
        }
    }

    /// The path `node` names, as a delete or a write takes it.
    fn arg(&mut self, node: Node<'_>) -> Arg {
        let parts = self.parts(node, 1);
        path(parts.value(), self.text(node))
    }

    /// The path `node` names, as a read takes it: a folder when only its
    /// start is known.
    fn read_arg(&mut self, node: Node<'_>) -> Arg {
        let parts = self.parts(node, 1);
        read_path(parts, self.text(node))
    }

    /// Each path `node` names: the words of `qw()`, the elements of an array
    /// written out, or the one path.
    fn paths(&mut self, node: Node<'_>, read: bool) -> Vec<Arg> {
        match node.kind() {
            "quoted_word_list" => {
                let content = node
                    .child_by_field_name("content")
                    .map_or("", |content| self.text(content));
                if self.text(node).contains('\\') {
                    return vec![Arg::Unknown(super::shorten(self.text(node)))];
                }
                content
                    .split_whitespace()
                    .map(|word| Arg::Known(word.to_string()))
                    .collect()
            }
            "anonymous_array_expression" => {
                let mut cursor = node.walk();
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                let elements: Vec<Node<'_>> = children
                    .into_iter()
                    .flat_map(|child| self.items(child))
                    .collect();
                elements
                    .into_iter()
                    .flat_map(|element| match element.kind() {
                        "anonymous_array_expression" => {
                            vec![Arg::Unknown(super::shorten(self.text(element)))]
                        }
                        _ => self.paths(element, read),
                    })
                    .collect()
            }
            _ if read => vec![self.read_arg(node)],
            _ => vec![self.arg(node)],
        }
    }

    /// The mode `chmod` is given: octal for a number literal.
    fn mode_of(&mut self, node: Node<'_>) -> Arg {
        let text = self.text(node).to_string();
        if node.kind() == "number" {
            if let Some(octal) = mode(&text) {
                return Arg::Known(octal);
            }
        }
        Arg::Unknown(super::shorten(&text))
    }

    /// What an `open` does, by its mode.
    fn open(&mut self, call: &Shape<'_>) {
        let args = call.args.as_slice();
        match args.len() {
            // `open(FH)` opens the file a variable of the same name holds.
            0 | 1 => self.unread(call.node),
            2 => self.open_two(call, args[1]),
            _ => self.open_three(call, args),
        }
    }

    /// The three-argument `open(FH, MODE, PATH, …)`.
    fn open_three(&mut self, call: &Shape<'_>, args: &[Node<'_>]) {
        let mode = self.parts(args[1], 1).value();
        // Layers after the mode (`<:encoding(UTF-8)`) are dropped.
        let base = mode.as_deref().map(|mode| {
            mode.split(':')
                .next()
                .unwrap_or_default()
                .trim()
                .to_string()
        });
        let target = args[2];
        // A reference to a name is an in-memory file.
        let memory = target.kind() == "refgen_expression";
        match base.as_deref() {
            Some("<") => {
                if !memory {
                    let source = self.read_arg(target);
                    self.act(Act::Read(source));
                }
            }
            Some(">" | ">>" | "+<" | "+>" | "+>>") => {
                if !memory {
                    let written = self.arg(target);
                    self.act(Act::Write(written));
                }
            }
            Some("-|" | "|-") => {
                let words: Vec<Node<'_>> = args[2..].to_vec();
                self.command(&words, call.node);
            }
            // A duplicate of a handle.
            Some(dup) if dup.ends_with('&') || dup.ends_with("&=") => {}
            // A mode only known when it runs, or one Perl does not have.
            _ => {
                if !memory {
                    let written = self.arg(target);
                    self.act(Act::Write(written));
                }
                self.unread(call.node);
            }
        }
    }

    /// The two-argument `open(FH, EXPR)`, whose mode is the start of its
    /// path: leading spaces are dropped, `>`, `>>`, `+<`, `+>` write, `<` or
    /// none reads, a leading or a trailing `|` runs a command.
    fn open_two(&mut self, call: &Shape<'_>, expression: Node<'_>) {
        let parts = self.parts(expression, 1);
        let text = parts.text.trim_start();
        let whole = parts.whole;
        // Only the start of the text is known, and it is no mode.
        let prefix = ["+>>", "+<", "+>", ">>", ">", "<"]
            .into_iter()
            .find(|prefix| text.starts_with(prefix));
        if !whole && prefix.is_none() {
            let written = path(None, self.text(expression));
            self.act(Act::Write(written));
            self.unread(call.node);
            return;
        }
        if whole && matches!(text.trim_end(), "-" | ">-" | "<-" | "-|" | "|-") {
            // Standard input or output, or a fork of the interpreter.
            return;
        }
        if let Some(command) = text.strip_prefix('|') {
            let script = if whole {
                Arg::Known(command.trim().to_string())
            } else {
                Arg::Unknown(super::shorten(self.text(call.node)))
            };
            self.act(Act::Script(script));
            return;
        }
        let Some(prefix) = prefix else {
            let trimmed = text.trim_end();
            if let Some(command) = trimmed.strip_suffix('|') {
                self.act(Act::Script(Arg::Known(command.trim().to_string())));
            } else {
                self.act(Act::Read(Arg::Known(trimmed.to_string())));
            }
            return;
        };
        let rest = text[prefix.len()..].trim_start();
        if rest.starts_with('&') {
            // A duplicate of a handle.
            return;
        }
        let target = Parts {
            text: if whole { rest.trim_end() } else { rest }.to_string(),
            whole,
        };
        let source = self.text(expression);
        if prefix == "<" {
            self.act(Act::Read(read_path(target, source)));
        } else {
            self.act(Act::Write(path(target.value(), source)));
        }
    }

    /// Whether the arguments of an `open` start a command the code writes
    /// to: a mode `|-`, a leading `|`, or a mode only known when it runs.
    fn open_pipes_to(&mut self, args: &[Node<'_>]) -> bool {
        match args.len() {
            0 | 1 => true,
            2 => {
                let parts = self.parts(args[1], 1);
                !parts.whole && parts.text.trim_start().is_empty()
                    || parts.text.trim_start().starts_with('|')
            }
            _ => match self.parts(args[1], 1).value() {
                Some(mode) => mode.trim().starts_with("|-") || mode.trim().starts_with('|'),
                None => true,
            },
        }
    }

    /// `sysopen(FH, PATH, FLAGS)`: a read when the flags are `O_RDONLY`
    /// alone, a write otherwise.
    fn sysopen(&mut self, call: &Shape<'_>) {
        let args = call.args.as_slice();
        let (Some(target), Some(flags)) = (args.get(1), args.get(2)) else {
            self.unread(call.node);
            return;
        };
        let flags = self.text(*flags).trim().trim_start_matches("Fcntl::");
        if matches!(flags, "O_RDONLY" | "0") {
            let source = self.read_arg(*target);
            self.act(Act::Read(source));
        } else {
            let written = self.arg(*target);
            self.act(Act::Write(written));
        }
    }

    /// `system` and `exec`: one string is a line a shell reads, more are a
    /// program and its arguments; a program in a block (`system { $p } @a`)
    /// is a program only known when it runs.
    fn spawn(&mut self, call: &Shape<'_>) {
        if let Some(block) = call.indirect {
            let program = block
                .named_child(0)
                .and_then(|inner| inner.named_child(0))
                .and_then(|inner| inner.named_child(0))
                .filter(|expression| {
                    matches!(
                        expression.kind(),
                        "string_literal" | "interpolated_string_literal"
                    )
                });
            let program = match program {
                Some(expression) => self.arg(expression),
                None => Arg::Unknown(super::shorten(self.text(block))),
            };
            let mut words = vec![program];
            // The first word of the list is the name the program is given.
            let rest = match call.args.split_first() {
                Some((first, rest)) if first.kind() != "array" => rest,
                _ => call.args.as_slice(),
            };
            for word in rest {
                let word = self.arg(*word);
                words.push(word);
            }
            self.act(Act::Program(words));
            return;
        }
        self.command(&call.args.clone(), call.node);
    }

    /// What a command a call starts is: one string is a line a shell reads,
    /// more are a program and its arguments.
    fn command(&mut self, words: &[Node<'_>], call: Node<'_>) {
        let shown = super::shorten(self.text(call));
        match words {
            [] => {}
            [single] if !matches!(single.kind(), "array" | "anonymous_array_expression") => {
                let script = self.arg(*single);
                self.act(Act::Script(script));
            }
            // An array holds one word or many.
            [_] => self.act(Act::Script(Arg::Unknown(shown))),
            [first, rest @ ..] => {
                let mut program_words = vec![self.arg(*first)];
                for word in rest {
                    let word = self.arg(*word);
                    program_words.push(word);
                }
                self.act(Act::Program(program_words));
            }
        }
    }

    /// What `node` is as a string, as far as the reader knows it. However
    /// the evaluation goes back into itself (an interpolation, a join, a
    /// call), it goes no deeper than [`MAX_TREE_DEPTH`], so no code
    /// overflows the stack.
    fn parts(&mut self, node: Node<'_>, level: usize) -> Parts {
        if level > MAX_TREE_DEPTH || self.nesting > MAX_TREE_DEPTH || !self.budget.walk(1) {
            return Parts::unknown();
        }
        self.nesting += 1;
        let parts = self.parts_of(node, level);
        self.nesting -= 1;
        parts
    }

    fn parts_of(&mut self, node: Node<'_>, level: usize) -> Parts {
        match node.kind() {
            "string_literal" | "interpolated_string_literal" | "command_string" => {
                self.literal(node, level)
            }
            "parenthesized_expression" if node.named_child_count() == 1 => node
                .named_child(0)
                .map_or_else(Parts::unknown, |inner| self.parts(inner, level + 1)),
            "binary_expression" => {
                let (Some(left), Some(operator), Some(right)) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("operator"),
                    node.child_by_field_name("right"),
                ) else {
                    return Parts::unknown();
                };
                if self.text(operator) != "." {
                    return Parts::unknown();
                }
                let mut joined = self.parts(left, level + 1);
                if !joined.whole {
                    return joined;
                }
                let next = self.parts(right, level + 1);
                joined.text.push_str(&next.text);
                joined.whole = next.whole;
                joined
            }
            "hash_element_expression" => self
                .environment(node, level)
                .map_or_else(Parts::unknown, Parts::whole),
            "method_call_expression" => self.spec(node, level),
            "function_call_expression" | "ambiguous_function_call_expression" => {
                let Some(call) = self.shape(node) else {
                    return Parts::unknown();
                };
                match (call.name.as_str(), call.args.as_slice()) {
                    ("glob", [pattern, ..]) => self.globbed(*pattern, level),
                    ("join", [separator, rest @ ..]) => {
                        let Some(separator) = self.parts(*separator, level + 1).value() else {
                            return Parts::unknown();
                        };
                        let mut joined = Parts::whole(String::new());
                        for (at, item) in rest.iter().enumerate() {
                            if at > 0 {
                                joined.text.push_str(&separator);
                            }
                            let next = self.parts(*item, level + 1);
                            joined.text.push_str(&next.text);
                            if !next.whole {
                                joined.whole = false;
                                break;
                            }
                        }
                        joined
                    }
                    _ => Parts::unknown(),
                }
            }
            "fileglob_expression" => {
                let pattern = node
                    .child_by_field_name("content")
                    .map_or("", |content| self.text(content));
                glob_start(pattern)
            }
            _ => Parts::unknown(),
        }
    }

    /// The start of a `glob` pattern that is no wildcard.
    fn globbed(&mut self, pattern: Node<'_>, level: usize) -> Parts {
        let parts = self.parts(pattern, level + 1);
        glob_start(&parts.text)
    }

    /// The directory `$ENV{HOME}` and the like name.
    fn environment(&mut self, node: Node<'_>, level: usize) -> Option<String> {
        if !self.is_env(node) {
            return None;
        }
        let key = node.child_by_field_name("key")?;
        let name = if key.kind() == "autoquoted_bareword" {
            self.text(key).to_string()
        } else {
            self.parts(key, level + 1).value()?
        };
        environment(&name)
    }

    /// `File::Spec->catfile(…)` and `catdir(…)`: the parts joined with `/`;
    /// `tmpdir`, `curdir` and `rootdir`.
    fn spec(&mut self, node: Node<'_>, level: usize) -> Parts {
        let invocant = node
            .child_by_field_name("invocant")
            .map_or("", |invocant| self.text(invocant));
        if !matches!(invocant, "File::Spec" | "File::Spec::Unix") {
            return Parts::unknown();
        }
        let Some(method) = node.child_by_field_name("method") else {
            return Parts::unknown();
        };
        let args = node
            .child_by_field_name("arguments")
            .map(|arguments| self.items(arguments))
            .unwrap_or_default();
        match self.text(method) {
            "tmpdir" => Parts::whole("/tmp".to_string()),
            "curdir" => Parts::whole(".".to_string()),
            "rootdir" => Parts::whole("/".to_string()),
            "catfile" | "catdir" => {
                let mut joined = Parts::whole(String::new());
                for (at, arg) in args.iter().enumerate() {
                    let next = self.parts(*arg, level + 1);
                    if at > 0 {
                        joined.text.push('/');
                    }
                    joined.text.push_str(&next.text);
                    if !next.whole {
                        joined.whole = false;
                        break;
                    }
                }
                // `File::Spec` takes the repeated slashes of the join as one.
                let mut squeezed = String::with_capacity(joined.text.len());
                for c in joined.text.chars() {
                    if !(c == '/' && squeezed.ends_with('/')) {
                        squeezed.push(c);
                    }
                }
                joined.text = squeezed;
                joined
            }
            _ => Parts::unknown(),
        }
    }

    /// A literal string, or a command string (`` `…` ``, `qx()`), as the
    /// reader knows it: its text up to the first interpolation only known
    /// when it runs.
    fn literal(&mut self, node: Node<'_>, level: usize) -> Parts {
        let Some(content) = node.child_by_field_name("content") else {
            return Parts::whole(String::new());
        };
        // Single quotes, `q()` and `qx''` interpolate nothing.
        let single = node.kind() == "string_literal"
            || (node.kind() == "command_string"
                && node
                    .child(0)
                    .is_some_and(|open| self.text(open).ends_with('\'')));
        let mut text = String::new();
        let mut at = content.start_byte();
        let mut cursor = content.walk();
        let children: Vec<Node<'_>> = content.named_children(&mut cursor).collect();
        for child in children {
            text.push_str(self.src.get(at..child.start_byte()).unwrap_or_default());
            at = child.end_byte();
            match child.kind() {
                // `\'` in `'…'` is the delimiter.
                "escaped_delimiter" => {
                    let delimiter = self.text(child).chars().last().unwrap_or('\\');
                    text.push(delimiter);
                }
                "escape_sequence" => {
                    let escape = self.text(child);
                    let Some(escaped) = escape.strip_prefix('\\').and_then(|rest| {
                        let mut chars = rest.chars();
                        chars.next().filter(|_| chars.next().is_none())
                    }) else {
                        return Parts::partial(text);
                    };
                    match escaped {
                        '\\' => text.push('\\'),
                        _ if single => {
                            text.push('\\');
                            text.push(escaped);
                        }
                        'n' => text.push('\n'),
                        't' => text.push('\t'),
                        'r' => text.push('\r'),
                        c if c.is_ascii() && !c.is_ascii_alphanumeric() => text.push(c),
                        _ => return Parts::partial(text),
                    }
                }
                "hash_element_expression" => {
                    let Some(directory) = self.environment(child, level) else {
                        return Parts::partial(text);
                    };
                    text.push_str(&directory);
                }
                _ => return Parts::partial(text),
            }
        }
        text.push_str(self.src.get(at..content.end_byte()).unwrap_or_default());
        Parts::whole(text)
    }
}

/// The start of a glob pattern, up to its first wildcard: a pattern of
/// `~` or a brace reads from where the code runs.
fn glob_start(pattern: &str) -> Parts {
    if pattern.starts_with('~') {
        return Parts::unknown();
    }
    match pattern.find(['*', '?', '[', '{', '\\', ' ', '~']) {
        Some(at) => Parts::partial(pattern[..at].to_string()),
        None => Parts::partial(pattern.to_string()),
    }
}

/// Whether `node` is a string that interpolates nothing the reader does not
/// know, written out (not a name, not a call).
fn is_plain_string(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "string_literal" | "interpolated_string_literal" | "binary_expression"
    )
}

/// Whether `name` is a file test (`-e`, `-d`).
fn is_file_test(name: &str) -> bool {
    name.len() == 2 && name.starts_with('-')
}
