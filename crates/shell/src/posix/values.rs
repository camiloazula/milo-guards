//! The walk's side of [`crate::variable_values`].
//!
//! It holds:
//! - the values a line gives its variables, read from the tree before the
//!   walk;
//! - the places the walk finds that read a value again as code: arithmetic,
//!   `${!x}`, `${x@P}`, a subscript in a variable's name;
//! - the places that read quoted text as code where the grammar does not:
//!   single quotes in a `${…}` word inside double quotes, and an escaped
//!   backtick inside backticks.

use tree_sitter::Node;

use super::PosixWalker;
use crate::arg::OPAQUE;
use crate::posix::node_kinds;
use crate::shell_startup;
use crate::unit::{self, Arg};
use crate::variable_values::{self, AssignOp, VariableValue};

mod arithmetic;
mod expansions;
mod reads;

/// The tests of `[[ … ]]` that read both sides as arithmetic.
const ARITHMETIC_TESTS: [&str; 6] = ["-eq", "-ne", "-lt", "-le", "-gt", "-ge"];

/// The kinds of node whose text runs, or names a value, only when it runs.
const EXPANDING: [&str; 4] = [
    node_kinds::SIMPLE_EXPANSION,
    node_kinds::EXPANSION,
    node_kinds::COMMAND_SUBSTITUTION,
    node_kinds::PROCESS_SUBSTITUTION,
];

/// The special parameters whose value is always a number.
///
/// They are the status, the count of arguments, and process ids.
const NUMBERS: [&str; 4] = ["?", "#", "$", "!"];

/// The variables bash gives a number each time they are read.
///
/// That holds as long as the line does not unset or declare them, which takes
/// it away.
pub(super) const COUNTERS: [&str; 9] = [
    "RANDOM",
    "SRANDOM",
    "SECONDS",
    "EPOCHSECONDS",
    "LINENO",
    "BASHPID",
    "PPID",
    "UID",
    "EUID",
];

/// The builtins that set the variables they are given by name.
///
/// They read a subscript in the name as arithmetic.
const SETTERS: [&str; 5] = ["read", "mapfile", "readarray", "printf", "getopts"];

/// The builtins that declare variables.
const DECLARERS: [&str; 5] = ["declare", "typeset", "local", "export", "readonly"];

/// The attributes a `declare` gives the variables it names.
#[derive(Default, Clone, Copy)]
struct DeclaredAttributes {
    /// Says whether `-i` reads each value as arithmetic.
    integer: bool,
    /// Says whether `-A` makes the keys of the array text.
    associative: bool,
    /// Says whether `-n` makes the value name another variable.
    reference: bool,
}

impl DeclaredAttributes {
    /// Returns the attributes that the option words `words` of `program` give.
    ///
    /// The `program` is one of [`DECLARERS`]. The option `export -n` takes the
    /// export away, and gives no reference.
    fn of<'w>(program: &str, words: impl IntoIterator<Item = &'w str>) -> Self {
        let mut found = Self::default();
        for word in words {
            if word.starts_with('-') && !word.starts_with("--") {
                found.integer |= word.contains('i');
                found.associative |= word.contains('A');
                found.reference |= word.contains('n') && program != "export";
            }
        }
        found
    }
}

impl PosixWalker<'_> {
    /// Notes the value `node` gives a variable, if it gives one.
    ///
    /// Values come from:
    /// - an assignment, also after `declare` and the like, and `+=`;
    /// - the words of a `for` loop;
    /// - a `${x:=v}`;
    /// - the positional parameters `set --` and a call of a function the line
    ///   defines give;
    /// - `read`, `mapfile`, `printf -v` and `getopts`, as a dynamic value.
    ///
    /// Every node of the line is handed here before the walk. Which value
    /// reaches a read is not worked out: every value counts.
    pub(super) fn note_value(&mut self, node: Node<'_>) {
        match node.kind() {
            node_kinds::VARIABLE_ASSIGNMENT => self.note_assignment(node),
            node_kinds::FOR_STATEMENT => self.note_loop(node),
            node_kinds::DECLARATION_COMMAND => self.note_declaration(node),
            node_kinds::COMMAND => self.note_command(node),
            node_kinds::EXPANSION => {
                self.note_default(node);
                self.note_alternative(node);
            }
            node_kinds::FUNCTION_DEFINITION => {
                if let Some(name) = node.child_by_field_name("name") {
                    let name = unit::text(&name, self.source).to_string();
                    self.functions.insert(name);
                }
            }
            _ => {}
        }
    }

    /// Applies what a `shift` does to the positional parameters, once every node
    /// was noted.
    pub(super) fn noted(&mut self) {
        self.split.variable_values_mut().settle();
    }

    /// Notes that `node` gives `name` the value `value`.
    ///
    /// It is kept for every read of `name`. When `name` has the integer
    /// attribute or is a reference, it is also kept for the walk to read
    /// again where `node` runs.
    fn record(&mut self, node: Node<'_>, name: &str, value: VariableValue) {
        // `IFS=: cmd` sets it for `cmd` only, and the shell still splits the
        // words of the line at what it was.
        if name == "IFS" && !Self::is_prefix(node) {
            self.split.variable_values_mut().set_ifs(&value);
        }
        self.split.variable_values_mut().add(name, value.clone());
        self.sets
            .entry(node.id())
            .or_default()
            .push((name.to_string(), value));
    }

    /// Whether `node` is an assignment before a command (`IFS=: cmd`).
    ///
    /// Only the command sees such an assignment. The shell does not make it.
    fn is_prefix(node: Node<'_>) -> bool {
        node.kind() == node_kinds::VARIABLE_ASSIGNMENT
            && node
                .parent()
                .is_some_and(|parent| parent.kind() == node_kinds::COMMAND)
    }

    /// Returns the name an assignment sets, without a subscript: `a[i]=x` sets `a`.
    fn assigned_name(&self, name: Node<'_>) -> String {
        let name = match name.kind() {
            node_kinds::SUBSCRIPT => name.child_by_field_name("name").unwrap_or(name),
            _ => name,
        };
        unit::text(&name, self.source).to_string()
    }

    fn note_assignment(&mut self, node: Node<'_>) {
        let Some(name) = node.child_by_field_name("name") else {
            return;
        };
        let name = self.assigned_name(name);
        let mut cursor = node.walk();
        let op = if node
            .children(&mut cursor)
            .any(|child| !child.is_named() && unit::text(&child, self.source) == "+=")
        {
            AssignOp::Append
        } else {
            AssignOp::Set
        };
        let found: Vec<VariableValue> = match node.child_by_field_name("value") {
            None => vec![VariableValue::Text(String::new())],
            Some(array) if array.kind() == node_kinds::ARRAY => self.array_values(array),
            // An assignment in `for (( ))` whose value is the next one
            // (`x=y=0`) holds what that one gives. It is read here as dynamic,
            // and written as the start of the next one (`y=…`). Kept as the
            // rest of the chain at each, a chain at the length limit copied the
            // square of its length.
            Some(inner) if inner.kind() == node_kinds::VARIABLE_ASSIGNMENT => {
                let next = inner
                    .child_by_field_name("name")
                    .map_or("", |name| unit::text(&name, self.source));
                vec![VariableValue::Unknown(format!("{next}=…"))]
            }
            // The grammar may end a word early, before a backslash it reads
            // apart (`x=a[\$\(rm\ x\)]`): what the shell reads is more.
            Some(value) if !self.ends_word(value) => {
                vec![VariableValue::Unknown(
                    unit::text(&value, self.source).to_string(),
                )]
            }
            Some(value) => {
                let found = self.value(value);
                self.note_made(&name, value, &found, op);
                vec![found]
            }
        };
        for value in found {
            let value = if op == AssignOp::Append {
                self.split.variable_values_mut().appended(&name, value)
            } else {
                value
            };
            self.record(node, &name, value);
        }
    }

    /// Returns the values of the elements of `array`, an array's right side.
    ///
    /// A `[k]=v` element gives `v`.
    fn array_values(&self, array: Node<'_>) -> Vec<VariableValue> {
        let mut cursor = array.walk();
        array
            .named_children(&mut cursor)
            .map(|element| match self.value(element) {
                VariableValue::Text(text) => match text
                    .strip_prefix('[')
                    .and_then(|keyed| keyed.split_once("]="))
                {
                    Some((_, value)) => VariableValue::Text(value.to_string()),
                    None => VariableValue::Text(text),
                },
                unknown @ VariableValue::Unknown(_) => unknown,
            })
            .collect()
    }

    /// Notes that `node`, a word that gives `name` its `value`, is made of other variables.
    ///
    /// The value is dynamic because it expands them (`y=$x`, `z="$y/id_rsa"`).
    /// A command that expands `name` is read with the values the line gives
    /// those variables. For an [`AssignOp::Append`] (`name+=…`), it notes what
    /// each text it held, or none, comes to with this added.
    fn note_made(&mut self, name: &str, node: Node<'_>, value: &VariableValue, op: AssignOp) {
        if !matches!(value, VariableValue::Unknown(_))
            || !matches!(
                node.kind(),
                node_kinds::SIMPLE_EXPANSION
                    | node_kinds::EXPANSION
                    | node_kinds::STRING
                    | node_kinds::CONCATENATION
                    | node_kinds::WORD
            )
        {
            return;
        }
        let arg = self.arg(node);
        self.split.variable_values_mut().add_made(name, &arg, op);
    }

    /// Whether the word `node` ends where the shell ends it.
    ///
    /// The shell ends it at the end of the line, or before a blank or an
    /// operator.
    fn ends_word(&self, node: Node<'_>) -> bool {
        self.source
            .get(node.end_byte()..)
            .and_then(|rest| rest.chars().next())
            .is_none_or(|next| {
                next.is_whitespace()
                    || matches!(next, ';' | '&' | '|' | '(' | ')' | '<' | '>' | '`')
            })
    }

    /// Returns the value `node`, the right side of an assignment, gives.
    ///
    /// It is its text. An arithmetic expansion, and a parameter that is always
    /// a number (`$?`, `$#`, `${#a[@]}`, `$RANDOM`), are taken as a number. The
    /// value is dynamic when anything else in it expands. So is one with an
    /// unquoted backslash before a `$` or a backtick.
    fn value(&self, node: Node<'_>) -> VariableValue {
        let written = unit::text(&node, self.source);
        if self.is_number(node) {
            return VariableValue::Text("0".to_string());
        }
        // `$'…'` is the text its escapes make, a newline or a tab among them.
        if node.kind() == node_kinds::ANSI_C_STRING {
            return crate::words::brace_expansion::ansi_text(written).map_or_else(
                || VariableValue::Unknown(written.to_string()),
                VariableValue::Text,
            );
        }
        // Any other node is a dynamic value, whatever it holds, so it is not
        // walked. An assignment in `for (( ))` gives the next one as its value
        // (`x=x=…=0`). Walked from each, a chain at the length limit took
        // seconds.
        if !matches!(
            node.kind(),
            node_kinds::ARITHMETIC_EXPANSION
                | node_kinds::RAW_STRING
                | node_kinds::STRING
                | node_kinds::CONCATENATION
                | node_kinds::WORD
                | node_kinds::NUMBER
        ) {
            return VariableValue::Unknown(written.to_string());
        }
        if self.expands(node) {
            // A value that expands the home directory and nothing else is the
            // path it spells.
            if self.expands_only_home(node) {
                if let Arg::Known(text) = self.arg(node) {
                    return VariableValue::Text(text);
                }
            }
            return VariableValue::Unknown(written.to_string());
        }
        // The grammar may read a word with such a backslash apart
        // (`a[\$\(rm\ x\)]`), so its text is not what the shell reads.
        let escaped = matches!(node.kind(), node_kinds::WORD | node_kinds::CONCATENATION)
            && (written.contains("\\$") || written.contains("\\`"));
        if escaped {
            return VariableValue::Unknown(written.to_string());
        }
        match node.kind() {
            node_kinds::ARITHMETIC_EXPANSION => VariableValue::Text("0".to_string()),
            node_kinds::RAW_STRING
            | node_kinds::STRING
            | node_kinds::CONCATENATION
            | node_kinds::WORD
            | node_kinds::NUMBER => match self.arg(node) {
                Arg::Known(text) => VariableValue::Text(text),
                Arg::Template { text, .. } => VariableValue::Text(text.replace(OPAQUE, "0")),
                Arg::Unknown(_) | Arg::Input | Arg::Null => {
                    VariableValue::Unknown(written.to_string())
                }
            },
            _ => VariableValue::Unknown(written.to_string()),
        }
    }

    /// Whether `node` expands anything but a number (see [`Self::value`]).
    fn expands(&self, node: Node<'_>) -> bool {
        let mut expands = false;
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            if at.kind() == node_kinds::ARITHMETIC_EXPANSION || self.is_number(at) {
                continue;
            }
            expands |= EXPANDING.contains(&at.kind());
            let mut cursor = at.walk();
            stack.extend(at.named_children(&mut cursor));
        }
        expands
    }

    /// Whether the only expansions in `node` are of the home directory's
    /// variable.
    ///
    /// The expansions are `$HOME` or `${HOME}`. The guard reads it as `~` while
    /// the line does not set it.
    fn expands_only_home(&self, node: Node<'_>) -> bool {
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            if EXPANDING.contains(&at.kind()) {
                if !matches!(
                    at.kind(),
                    node_kinds::SIMPLE_EXPANSION | node_kinds::EXPANSION
                ) || !matches!(unit::text(&at, self.source), "$HOME" | "${HOME}")
                {
                    return false;
                }
                continue;
            }
            let mut cursor = at.walk();
            stack.extend(at.named_children(&mut cursor));
        }
        !self.split.is_reassigned("HOME")
    }

    /// Whether `node` is a parameter whose value is always a number.
    ///
    /// It stands alone, or alone in double quotes. It is one of `$?`, `$#`,
    /// `$$`, `$!`, a length (`${#x}`, `${#a[@]}`), or a counter such as
    /// `$RANDOM` that the line names nowhere but in a read of it.
    fn is_number(&self, node: Node<'_>) -> bool {
        let node = match node.kind() {
            node_kinds::STRING if node.named_child_count() == 1 => match node.named_child(0) {
                Some(inner) => inner,
                None => return false,
            },
            _ => node,
        };
        if !matches!(
            node.kind(),
            node_kinds::SIMPLE_EXPANSION | node_kinds::EXPANSION
        ) {
            return false;
        }
        let text = unit::text(&node, self.source);
        let Some(inner) = text
            .strip_prefix("${")
            .and_then(|inner| inner.strip_suffix('}'))
            .or_else(|| text.strip_prefix('$'))
        else {
            return false;
        };
        NUMBERS.contains(&inner)
            || text.starts_with("${#")
                && inner[1..].bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'[' | b']' | b'@' | b'*')
                })
            || self.only_read(inner)
    }

    /// Whether the line names `name` only where it reads it.
    ///
    /// The `name` is one of the [`COUNTERS`].
    ///
    /// Reads are `$name` and `${name}`. Other places unset, declare or set it.
    /// Each counter is looked for in the line once, however many assignments
    /// ask. A search of the line for each made the work grow with the square
    /// of a line of assignments of `$RANDOM`.
    fn only_read(&self, name: &str) -> bool {
        let Some(at) = COUNTERS.iter().position(|counter| *counter == name) else {
            return false;
        };
        self.counters.get_or_init(|| {
            COUNTERS.map(|counter| {
                let all = self.source.matches(counter).count();
                let read = self.source.matches(&format!("${counter}")).count()
                    + self.source.matches(&format!("${{{counter}}}")).count();
                all == read
            })
        })[at]
    }

    /// Notes each word of `for x in a b c` as a value of `x`.
    ///
    /// A word that expands or matches names (`*.txt`) is a dynamic value. So is
    /// a loop over the arguments (`for x; do`). A range of numbers (`{1..5}`)
    /// is numbers.
    fn note_loop(&mut self, node: Node<'_>) {
        let Some(name) = node.child_by_field_name("variable") else {
            return;
        };
        let name = unit::text(&name, self.source).to_string();
        let mut cursor = node.walk();
        let words: Vec<Node<'_>> = node.children_by_field_name("value", &mut cursor).collect();
        if words.is_empty() {
            let written = unit::text(&node, self.source).to_string();
            self.record(node, &name, VariableValue::Unknown(written));
        }
        for word in words {
            let value = if word.kind() == node_kinds::BRACE_EXPRESSION {
                let mut cursor = word.walk();
                let numbers = word
                    .named_children(&mut cursor)
                    .all(|part| part.kind() == node_kinds::NUMBER);
                if numbers {
                    VariableValue::Text("0".to_string())
                } else {
                    VariableValue::Unknown(unit::text(&word, self.source).to_string())
                }
            } else {
                match self.value(word) {
                    VariableValue::Text(text)
                        if word.kind() != node_kinds::RAW_STRING
                            && text.contains(['*', '?', '[']) =>
                    {
                        VariableValue::Unknown(text)
                    }
                    value => value,
                }
            };
            self.note_made(&name, word, &value, AssignOp::Set);
            self.record(node, &name, value);
        }
    }

    /// Notes the attributes of the variables a declaration names.
    ///
    /// Examples are `declare -i n`, `local -A m` and `declare -n r=…`. It also
    /// notes a quoted assignment (`export "x=…"`), which the grammar reads as a
    /// string.
    fn note_declaration(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let program = node
            .child(0)
            .map_or("", |keyword| unit::text(&keyword, self.source));
        let attributes = DeclaredAttributes::of(
            program,
            children.iter().map(|child| unit::text(child, self.source)),
        );
        for child in children {
            match child.kind() {
                node_kinds::VARIABLE_ASSIGNMENT | node_kinds::VARIABLE_NAME => {
                    let name = child.child_by_field_name("name").unwrap_or(child);
                    let name = self.assigned_name(name);
                    self.attribute(&name, attributes);
                }
                _ => {
                    let arg = self.arg(child);
                    self.declared_word(child, &arg, attributes);
                }
            }
        }
    }

    /// Gives `name` the attributes `attributes` say.
    fn attribute(&mut self, name: &str, attributes: DeclaredAttributes) {
        if attributes.integer {
            self.split.variable_values_mut().integer(name);
        }
        if attributes.associative {
            self.split.variable_values_mut().associative(name);
        }
        if attributes.reference {
            self.split.variable_values_mut().reference(name);
        }
    }

    /// Reads a word that `declare` reads but the grammar does not see as an
    /// assignment.
    ///
    /// Such a word is `"x=…"`, or every word of a `declare` behind `builtin` or
    /// `command`.
    fn declared_word(&mut self, node: Node<'_>, arg: &Arg, attributes: DeclaredAttributes) {
        if let Some(name) = arg.known().filter(|word| !word.starts_with(['-', '+'])) {
            let name = name.split('[').next().unwrap_or_default().to_string();
            if !name.contains('=') {
                self.attribute(&name, attributes);
            }
        }
        let Some((name, value)) = shell_startup::word(arg) else {
            return;
        };
        let name = name.split('[').next().unwrap_or_default().to_string();
        let value = match value {
            Arg::Known(text) => VariableValue::Text(text),
            other => {
                self.split
                    .variable_values_mut()
                    .add_made(&name, &other, AssignOp::Set);
                VariableValue::Unknown(other.text().to_string())
            }
        };
        self.attribute(&name, attributes);
        self.record(node, &name, value);
    }

    /// Returns the program `command` runs, and the words it is given.
    ///
    /// The program is found once `builtin` and `command` are taken off, and its
    /// name is read as the shell reads it (`\let`, `'let'`). The answer is
    /// `None` when the name is dynamic, or for `command -v`, which only says
    /// what the program is.
    fn program<'t>(&self, command: Node<'t>) -> Option<(String, Vec<Node<'t>>)> {
        let name = command.child_by_field_name("name")?;
        let mut program = self.arg(name).known()?.to_string();
        let mut cursor = command.walk();
        let args: Vec<Node<'t>> = command
            .children_by_field_name("argument", &mut cursor)
            .collect();
        let mut at = 0;
        while matches!(program.as_str(), "builtin" | "command") {
            if program == "command" {
                while let Some(flag) = args
                    .get(at)
                    .map(|arg| self.arg(*arg))
                    .filter(|arg| arg.known().is_some_and(|word| word.starts_with('-')))
                {
                    if flag.text().contains(['v', 'V']) {
                        return None;
                    }
                    at += 1;
                }
            }
            program = self.arg(*args.get(at)?).known()?.to_string();
            at += 1;
        }
        Some((program, args.get(at..).unwrap_or_default().to_vec()))
    }

    /// Returns the names that `program` sets from its words `args`, as written.
    ///
    /// The `program` is one of [`SETTERS`]. Examples are `read x`, `mapfile x`,
    /// `printf -v x …` and `getopts o x`.
    fn set_names(&self, program: &str, args: &[Node<'_>]) -> Vec<String> {
        let words: Vec<String> = args
            .iter()
            .map(|arg| match self.arg(*arg) {
                Arg::Known(text) => text,
                _ => unit::text(arg, self.source).to_string(),
            })
            .collect();
        match program {
            "read" | "mapfile" | "readarray" => words
                .into_iter()
                .filter(|word| !word.starts_with('-'))
                .collect(),
            "printf" => words
                .iter()
                .enumerate()
                .filter_map(|(at, word)| match word.as_str() {
                    "-v" => words.get(at + 1).cloned(),
                    _ => word
                        .strip_prefix("-v")
                        .filter(|name| !name.is_empty())
                        .map(str::to_string),
                })
                .collect(),
            "getopts" => words.get(1).cloned().into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// Notes a command that sets variables.
    ///
    /// - `read x` and the other [`SETTERS`] give a dynamic value;
    /// - `declare` behind `builtin` or `command` declares as `declare` does;
    /// - `set -- a b`, and a call of a function the line defines, give the
    ///   positional parameters;
    /// - `shift` moves them.
    fn note_command(&mut self, node: Node<'_>) {
        let Some((program, args)) = self.program(node) else {
            return;
        };
        let written = unit::text(&node, self.source).to_string();
        if SETTERS.contains(&program.as_str()) {
            // What `printf -v NAME` puts in the variable, when the line writes
            // it out, is a value besides the dynamic one. The variable may be
            // an integer, which reads it as an expression.
            if program == "printf" {
                let words: Vec<Arg> = args.iter().map(|arg| self.arg(*arg)).collect();
                if let Some((variable, from)) = super::printf_variable(&words) {
                    if let (Some(name), Arg::Known(text)) = (
                        variable.known(),
                        super::printf_value(words.get(from..).unwrap_or_default()),
                    ) {
                        let name = name.split('[').next().unwrap_or_default().to_string();
                        self.record(node, &name, VariableValue::Text(text));
                    }
                }
            }
            for name in self.set_names(&program, &args) {
                let name = name.split('[').next().unwrap_or_default().to_string();
                self.record(node, &name, VariableValue::Unknown(written.clone()));
            }
        } else if DECLARERS.contains(&program.as_str()) {
            let words: Vec<Arg> = args.iter().map(|arg| self.arg(*arg)).collect();
            let attributes = DeclaredAttributes::of(&program, words.iter().filter_map(Arg::known));
            for word in &words {
                self.declared_word(node, word, attributes);
            }
        } else if program == "shift" {
            self.split.variable_values_mut().shifted = true;
        } else if program == "set" {
            let mut at = 0;
            let mut given = false;
            while let Some(arg) = args.get(at) {
                let word = self.arg(*arg);
                let word = word.known().unwrap_or_default();
                if word == "--" || word == "-" {
                    at += 1;
                    given = true;
                    break;
                }
                if word.len() > 1 && word.starts_with(['-', '+']) {
                    at += if word.contains('o') { 2 } else { 1 };
                    continue;
                }
                given = true;
                break;
            }
            if given {
                self.positional(node, args.get(at..).unwrap_or_default());
            }
        } else if self.functions.contains(&program) {
            self.positional(node, &args);
        }
    }

    /// Notes the positional parameters that `words` give, from `$1` on.
    ///
    /// Each is also kept under [`variable_values::POSITIONAL`] for `$@` and
    /// `$*`.
    fn positional(&mut self, node: Node<'_>, words: &[Node<'_>]) {
        for (at, word) in words.iter().enumerate() {
            let value = self.value(*word);
            self.record(node, &(at + 1).to_string(), value.clone());
            self.record(node, variable_values::POSITIONAL, value);
        }
    }

    /// Notes the word of an expansion that has an alternative value.
    ///
    /// The expansions `${x:-w}`, `${x-w}`, `${x:=w}`, `${x=w}`, `${x:+w}` and
    /// `${x+w}` come to `w` where the variable has no value (or has one). In an
    /// agent's shell it usually has none. The word is kept as a value of the
    /// expansion as it is written. A word that expands it is read with that
    /// value. A word that is another such expansion is read as that one is. One
    /// that holds code is dynamic, so it is not kept.
    fn note_alternative(&mut self, node: Node<'_>) {
        let mut at = node;
        loop {
            let site = unit::text(&at, self.source);
            if variable_values::defaulted(site).is_none_or(|form| !form.word) {
                return;
            }
            let Some(word) = at.named_child(1) else {
                return;
            };
            if word.kind() == node_kinds::EXPANSION {
                at = word;
                continue;
            }
            // The grammar reads a word with a blank as more nodes, so the
            // text is the word when nothing in it is quoted or expanded.
            let written = unit::text(&word, self.source);
            let value = if written.contains(['\'', '"', '\\', '$', '`']) {
                self.value(word)
            } else {
                VariableValue::Text(written.to_string())
            };
            let key = unit::text(&node, self.source).to_string();
            self.note_made(&key, word, &value, AssignOp::Set);
            self.record(node, &key, value);
            return;
        }
    }

    /// Notes that `${x:=v}` and `${x=v}` set `x` to `v` when it has no value.
    ///
    /// The `v` is a word written out plainly, or a dynamic value.
    fn note_default(&mut self, node: Node<'_>) {
        let Some((name, rest)) = Self::parts(unit::text(&node, self.source)) else {
            return;
        };
        if name.bang || name.special {
            return;
        }
        let Some(word) = rest.strip_prefix(":=").or_else(|| rest.strip_prefix('=')) else {
            return;
        };
        let value = if word.contains(['\'', '"', '\\', '$', '`']) {
            VariableValue::Unknown(word.to_string())
        } else {
            VariableValue::Text(word.to_string())
        };
        self.record(node, name.name, value);
    }
}
