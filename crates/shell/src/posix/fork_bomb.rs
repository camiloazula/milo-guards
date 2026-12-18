//! Fork bombs: the functions a line defines that start copies of themselves
//! without end.
//!
//! They do so alone (`:(){ :|:& };:`) or through each other
//! (`f() { g & }; g() { f & }`).
//!
//! Each function's body is read for the calls it makes to the functions the
//! line defines. For each call it reads where the call stands:
//! - whether it starts a process of its own;
//! - whether a recursion through it may end with the values it passes on;
//! - whether it runs more than once.
//!
//! `eval`'s words are read as a line of their own, standing where the `eval`
//! does. The functions that call each other in a cycle are judged together.
//! They start copies without end when one of their calls starts a process,
//! and either holds:
//! - they start two or more copies each time round;
//! - they start one copy, with no such condition on the way.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use tree_sitter::Node;

use super::PosixWalker;
use crate::launch::{self, Launch};
use crate::posix::node_kinds;
use crate::unit::{self, Arg};
use crate::Rule;

/// The function a call is made from, and the functions the scan follows.
///
/// The scan follows functions by their names.
#[derive(Clone, Copy)]
struct Caller<'a> {
    from: usize,
    index: &'a HashMap<&'a str, usize>,
}

/// A call to the function `to` from the function `from`.
///
/// It holds whether the call starts a copy in the background, and the words it
/// passes.
#[derive(Clone, Copy)]
struct Edge<'a> {
    from: usize,
    to: usize,
    forks: bool,
    args: &'a [Node<'a>],
}

/// Where a command stands in a function's body.
#[derive(Clone, Default)]
struct BodyPosition {
    /// It starts a process of its own.
    ///
    /// It runs in the background, as a stage of a pipeline, in a subshell or a
    /// substitution, or through `coproc`.
    forks: bool,
    /// It runs only when a condition that reads a dynamic value holds.
    ///
    /// Examples are `[ -d "$d" ] && …` and `case $1 in …`.
    conditional: bool,
    /// It may run more than once each time the function runs.
    ///
    /// It stands in a `while` or `until` loop, a `select`, a `for ((…))`, or a
    /// loop over two or more words or a brace list.
    many: bool,
    /// The loops it is in, innermost first.
    ///
    /// These are loops over a dynamic word, or over the arguments.
    loops: Option<Rc<Loop>>,
}

/// A loop over a dynamic word, or over the arguments.
///
/// Examples are `for d in "$1"/*`, `for i in $(seq 2)`, `for x; do` and
/// `for x in "$@"`. It runs its body as many times as that word gives names.
struct Loop {
    variable: String,
    over_arguments: bool,
    outer: Option<Rc<Loop>>,
}

/// A call from one function the line defines to another, or to itself.
///
/// It also holds where the call stands.
struct FunctionCall {
    from: usize,
    to: usize,
    /// It starts a process of its own.
    forks: bool,
    /// A recursion through it may end with the values it passes on.
    guarded: bool,
    /// It may start more than one copy each time the function runs.
    many: bool,
}

/// What a command runs, of what the scan follows.
enum ScannedCall<'t> {
    /// A function the line defines, by its index, with the arguments it is
    /// given.
    Function {
        to: usize,
        forks: bool,
        args: Vec<Node<'t>>,
    },
    /// A line `eval` runs, joined from its arguments.
    Eval { line: String, forks: bool },
}

impl PosixWalker<'_> {
    /// Finds the sets of functions that start copies of themselves without end.
    ///
    /// This runs after the line is read. Each such set is `stop_system`,
    /// however the line calls them, even when it only defines them.
    pub(super) fn fork_bombs(&mut self, root: Node<'_>) {
        let definitions = definitions(root);
        if definitions.is_empty() {
            return;
        }
        // One function to a name, in the order the line first defines them:
        // a name defined twice has the calls of both bodies.
        let (names, index) = distinct_names(&definitions, self.source);
        let varies = varying(root, self.source);
        let mut calls = Vec::new();
        for (name, body) in &definitions {
            let Some(&from) = index.get(unit::text(name, self.source)) else {
                continue;
            };
            let caller = Caller {
                from,
                index: &index,
            };
            self.calls_in(*body, BodyPosition::default(), &caller, &varies, &mut calls);
        }
        let mut graph = vec![Vec::new(); names.len()];
        for call in &calls {
            if let Some(out) = graph.get_mut(call.from) {
                out.push(call.to);
            }
        }
        let component = components(&graph);
        let count = component.iter().max().map_or(0, |last| last + 1);
        let Cycles {
            forks,
            guarded,
            cyclic,
            branches,
        } = cycles(&calls, &component, count, names.len());
        let mut reported = vec![false; count];
        for (function, name) in names.iter().enumerate() {
            let Some(&cycle) = component.get(function) else {
                continue;
            };
            let of_cycle = |list: &[bool]| list.get(cycle).copied().unwrap_or(false);
            let bomb = of_cycle(&cyclic)
                && of_cycle(&forks)
                && (of_cycle(&branches) || !of_cycle(&guarded));
            if bomb && !of_cycle(&reported) {
                if let Some(seen) = reported.get_mut(cycle) {
                    *seen = true;
                }
                self.split.problem(
                    Rule::StopSystem,
                    "starts copies of itself without end",
                    Some(name),
                );
            }
        }
    }

    /// Collects the calls `body` makes to the functions in `index`.
    ///
    /// The `body` stands at `outer` in the body of the function `from`. The
    /// set `varies` holds the nodes of its tree that read a value known when
    /// it runs. A function defined inside is read on its own, so its commands
    /// are not read again here. Each node is read once, and each carries down
    /// where it stands. So the scan never climbs back up.
    fn calls_in(
        &mut self,
        body: Node<'_>,
        outer: BodyPosition,
        caller: &Caller<'_>,
        varies: &HashSet<usize>,
        calls: &mut Vec<FunctionCall>,
    ) {
        let Caller { from, index } = *caller;
        let mut stack = vec![(body, outer)];
        let mut cursor = body.walk();
        while let Some((node, scope)) = stack.pop() {
            if node.kind() == node_kinds::COMMAND {
                match self.called(node, index) {
                    Some(ScannedCall::Function { to, forks, args }) => {
                        let edge = Edge {
                            from,
                            to,
                            forks,
                            args: &args,
                        };
                        calls.push(self.placed(&scope, &edge, varies));
                    }
                    // What `eval` runs stands where the `eval` does.
                    Some(ScannedCall::Eval { line, forks }) => {
                        let mut scope = scope.clone();
                        scope.forks |= forks;
                        self.eval_calls(&line, scope, caller, calls);
                    }
                    None => {}
                }
            }
            let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
            let inner = Inner::of(node, &children, varies, self.source);
            for (at, child) in children.iter().enumerate() {
                if !child.is_named() || child.kind() == node_kinds::FUNCTION_DEFINITION {
                    continue;
                }
                let mut scope = inner.scope(&scope, node, *child);
                scope.forks |= children
                    .get(at + 1)
                    .is_some_and(|next| next.kind() == node_kinds::AMPERSAND);
                stack.push((*child, scope));
            }
        }
    }

    /// Collects the calls in `line`, which `eval` runs at `scope`.
    ///
    /// The `line` is read as a line of its own, each command at its own place
    /// in it.
    fn eval_calls(
        &mut self,
        line: &str,
        scope: BodyPosition,
        caller: &Caller<'_>,
        calls: &mut Vec<FunctionCall>,
    ) {
        // The walk reads the same line, and tells when it is too deep or too
        // long to read.
        if self.depth >= unit::MAX_DEPTH || line.len() > unit::MAX_LEN {
            return;
        }
        // The grammar is handed the line as the guard hands it to every parse
        // (see `crate::words::host_char_classes`). It has the same length, so
        // each range of the tree is one of the line as written.
        let hosted = crate::words::host_char_classes::posix_stand_in(line);
        let mut parser = tree_sitter::Parser::new();
        let language = tree_sitter_bash::LANGUAGE.into();
        let Some(tree) = parser
            .set_language(&language)
            .ok()
            .and_then(|()| parser.parse(hosted.as_ref(), None))
        else {
            return;
        };
        let root = tree.root_node();
        let varies = varying(root, line);
        let mut walker = PosixWalker {
            source: line,
            marks: &[],
            depth: self.depth + 1,
            split: &mut *self.split,
            redirected: None,
            lost: None,
            last_command: 0..0,
            tail_of: Vec::new(),
            tail: None,
            unstaged: None,
            sets: HashMap::new(),
            functions: HashSet::new(),
            chained: HashMap::new(),
            negations: HashMap::new(),
            arithmetic: HashMap::new(),
            chain: None,
            contexts: Vec::new(),
            awaiting: false,
            files: HashMap::new(),
            opened: HashMap::new(),
            gaps: HashMap::new(),
            statement_redirects: None,
            counters: std::cell::OnceCell::new(),
        };
        walker.calls_in(root, scope, caller, &varies, calls);
    }

    /// Returns a call to `to` from `from` with `args`, standing at `scope`.
    ///
    /// The call is guarded when either holds:
    /// - a condition holds it and it passes on a dynamic value;
    /// - in each loop over a dynamic word, it passes on the loop's variable
    ///   (`walk "$d"`).
    ///
    /// In such a loop it starts many copies otherwise. It does too when the
    /// loop is over the arguments and it passes two or more words, which may
    /// grow with each copy.
    fn placed(
        &self,
        scope: &BodyPosition,
        edge: &Edge<'_>,
        varies: &HashSet<usize>,
    ) -> FunctionCall {
        let Edge {
            from,
            to,
            forks,
            args,
        } = *edge;
        let mut many = scope.many;
        let mut guarded = scope.conditional && args.iter().any(|arg| varies.contains(&arg.id()));
        if scope.loops.is_some() {
            let read = variables(args, self.source);
            let mut each = true;
            let mut next = scope.loops.as_deref();
            while let Some(lp) = next {
                if !read.contains(lp.variable.as_str()) || (lp.over_arguments && args.len() >= 2) {
                    each = false;
                    break;
                }
                next = lp.outer.as_deref();
            }
            if each {
                guarded = true;
            } else {
                many = true;
            }
        }
        FunctionCall {
            from,
            to,
            forks: scope.forks || forks,
            guarded,
            many,
        }
    }

    /// Returns what `command` runs of what the scan follows.
    ///
    /// It is one of:
    /// - a function in `index` by its name (`f`, `\f`, `"f"`). It may be
    ///   behind zsh's `noglob`, `nocorrect` and `-`. It may be started by
    ///   `coproc` (`coproc f`, `coproc { f; }`), which starts a process of its
    ///   own.
    /// - the line `eval` runs, also behind `builtin` and `command`, which skip
    ///   functions but not `eval`.
    fn called<'t>(
        &self,
        command: Node<'t>,
        index: &HashMap<&str, usize>,
    ) -> Option<ScannedCall<'t>> {
        let mut cursor = command.walk();
        let words: Vec<Node<'t>> = command
            .child_by_field_name("name")
            .into_iter()
            .chain(command.children_by_field_name("argument", &mut cursor))
            .collect();
        let args: Vec<Arg> = words.iter().map(|word| self.arg(*word)).collect();
        let mut at = 0;
        let mut functions = true;
        let mut forks = false;
        // Each wrapper takes at least its own word off, so this ends.
        while let Some(word) = args.get(at).and_then(Arg::known) {
            if functions {
                if let Some(&to) = index.get(word) {
                    let args = words.get(at + 1..).unwrap_or_default().to_vec();
                    return Some(ScannedCall::Function { to, forks, args });
                }
            }
            let rest = args.get(at + 1..).unwrap_or_default();
            match word {
                "eval" => {
                    let rest = match rest.first().and_then(Arg::known) {
                        Some("--") => rest.get(1..).unwrap_or_default(),
                        _ => rest,
                    };
                    let line = launch::join(rest);
                    return line.known().map(|line| ScannedCall::Eval {
                        line: line.to_string(),
                        forks,
                    });
                }
                "builtin" | "command" => {
                    // `command -v f` only tells what `f` is.
                    if word == "command"
                        && rest
                            .iter()
                            .map_while(Arg::known)
                            .take_while(|flag| flag.starts_with('-') && *flag != "--")
                            .any(|flag| flag.contains(['v', 'V']))
                    {
                        return None;
                    }
                    functions = false;
                    at += 1 + launch::after_options(rest, &[])?;
                }
                "noglob" | "nocorrect" | "-" if functions => at += 1,
                "coproc" if functions => {
                    let Launch::Runs(start) =
                        launch::coproc(launch::CommandPrefixArgs::of_values(rest))
                    else {
                        return None;
                    };
                    forks = true;
                    at += 1 + start;
                }
                _ => return None,
            }
        }
        None
    }
}

/// What the children of a compound node are.
///
/// It is given for each kind that changes how often, or on what, what it holds
/// runs.
struct Inner {
    /// The ids of the children that are its condition, run before the rest.
    condition: HashSet<usize>,
    /// Whether the condition reads a dynamic value.
    varies: bool,
    /// Whether the rest may run more than once.
    many: bool,
    /// Its variable, for a loop over a dynamic word or over the arguments.
    over: Option<LoopVariable>,
}

/// The variable of a loop over a dynamic word or over the arguments.
struct LoopVariable {
    /// The loop's variable.
    variable: String,
    /// Whether the loop is over the arguments.
    over_arguments: bool,
}

impl Inner {
    fn of(node: Node<'_>, children: &[Node<'_>], varies: &HashSet<usize>, source: &str) -> Self {
        let mut cursor = node.walk();
        let reads = |nodes: &[Node<'_>]| nodes.iter().any(|node| varies.contains(&node.id()));
        let mut inner = Self {
            condition: HashSet::new(),
            varies: false,
            many: false,
            over: None,
        };
        match node.kind() {
            node_kinds::IF_STATEMENT => {
                let condition: Vec<Node<'_>> = node
                    .children_by_field_name("condition", &mut cursor)
                    .collect();
                inner.varies = reads(&condition);
                inner.condition = condition.iter().map(Node::id).collect();
            }
            // A `while` or `until` loop may run its body and its condition
            // again and again, whatever the condition reads.
            node_kinds::WHILE_STATEMENT | node_kinds::C_STYLE_FOR_STATEMENT => inner.many = true,
            // The commands before `then` are the condition of an `elif`.
            node_kinds::ELIF_CLAUSE => {
                let then = children
                    .iter()
                    .position(|child| child.kind() == node_kinds::THEN)
                    .unwrap_or(children.len());
                let condition = children.get(..then).unwrap_or_default();
                inner.varies = reads(condition);
                inner.condition = condition.iter().map(Node::id).collect();
            }
            node_kinds::CASE_STATEMENT => {
                let value: Vec<Node<'_>> =
                    node.children_by_field_name("value", &mut cursor).collect();
                inner.varies = reads(&value);
                inner.condition = value.iter().map(Node::id).collect();
            }
            node_kinds::FOR_STATEMENT => inner = Self::of_for(node, children, varies, source),
            // The right side of `&&` and `||` runs on what the left gave.
            node_kinds::LIST => {
                let named: Vec<Node<'_>> =
                    children.iter().filter(|c| c.is_named()).copied().collect();
                let left = named
                    .get(..named.len().saturating_sub(1))
                    .unwrap_or_default();
                inner.varies = reads(left);
                inner.condition = left.iter().map(Node::id).collect();
            }
            _ => {}
        }
        inner
    }

    /// Reads a `for` or `select` loop as [`Self::of`] reads a command.
    ///
    /// `for x in a b` runs once for each word. So it runs more than once for
    /// two or more words, or a brace list, which may stand for many. A `select`
    /// runs until the user stops it. A dynamic word gives as many names as it
    /// holds. So do the arguments (`for x; do`, `for x in "$@"`).
    fn of_for(
        node: Node<'_>,
        children: &[Node<'_>],
        varies: &HashSet<usize>,
        source: &str,
    ) -> Self {
        let mut cursor = node.walk();
        let reads = |nodes: &[Node<'_>]| nodes.iter().any(|node| varies.contains(&node.id()));
        let mut inner = Self {
            condition: HashSet::new(),
            varies: false,
            many: false,
            over: None,
        };
        let values: Vec<Node<'_>> = node.children_by_field_name("value", &mut cursor).collect();
        inner.many = values.len() >= 2
            || values.iter().any(|value| brace_list(*value, source))
            || children
                .first()
                .is_some_and(|word| word.kind() == node_kinds::SELECT);
        if !inner.many && (values.is_empty() || reads(&values)) {
            let variable = node
                .child_by_field_name("variable")
                .map(|name| unit::text(&name, source).to_string())
                .unwrap_or_default();
            let over_arguments =
                values.is_empty() || values.iter().any(|value| arguments(*value, source));
            inner.over = Some(LoopVariable {
                variable,
                over_arguments,
            });
        }
        inner.condition = values.iter().map(Node::id).collect();
        inner
    }

    /// Returns where `child`, a child of `node`, stands, inside `outer`.
    fn scope(&self, outer: &BodyPosition, node: Node<'_>, child: Node<'_>) -> BodyPosition {
        let mut scope = outer.clone();
        match node.kind() {
            // Each stage of a pipeline of two or more runs as a process.
            node_kinds::PIPELINE => scope.forks |= node.named_child_count() > 1,
            node_kinds::SUBSHELL
            | node_kinds::COMMAND_SUBSTITUTION
            | node_kinds::PROCESS_SUBSTITUTION => {
                scope.forks = true;
            }
            node_kinds::LIST
            | node_kinds::IF_STATEMENT
            | node_kinds::ELIF_CLAUSE
            | node_kinds::CASE_STATEMENT => {
                if !self.condition.contains(&child.id()) {
                    scope.conditional |= self.varies;
                }
            }
            node_kinds::FOR_STATEMENT => {
                if !self.condition.contains(&child.id()) {
                    scope.many |= self.many;
                    if let Some(over) = &self.over {
                        scope.loops = Some(enter(outer.loops.as_ref(), over));
                    }
                }
            }
            node_kinds::WHILE_STATEMENT | node_kinds::C_STYLE_FOR_STATEMENT => {
                scope.many |= self.many;
            }
            _ => {}
        }
        scope
    }
}

/// Returns the loops `outer` with one over the variable `over` names inside them.
///
/// A loop whose variable an outer one already asks for, as strictly, asks
/// nothing more. So a call is checked against each variable at most twice,
/// however deep the loops nest.
fn enter(outer: Option<&Rc<Loop>>, over: &LoopVariable) -> Rc<Loop> {
    let LoopVariable {
        variable,
        over_arguments,
    } = over;
    let mut next = outer.map(Rc::as_ref);
    while let Some(lp) = next {
        if lp.variable == *variable && (lp.over_arguments || !over_arguments) {
            if let Some(outer) = outer {
                return Rc::clone(outer);
            }
        }
        next = lp.outer.as_deref();
    }
    Rc::new(Loop {
        variable: variable.clone(),
        over_arguments: *over_arguments,
        outer: outer.cloned(),
    })
}

/// Whether `value`, a word a `for` loops over, is a brace list.
///
/// A brace list is a range (`{1..3}`). It is also a `{`, a `,` and a `}`
/// that the grammar leaves as bare words of one word, not quoted
/// (`{a,b}`, `x{a,"b"}`).
fn brace_list(value: Node<'_>, source: &str) -> bool {
    let mut found = false;
    unit::for_each_node(value, |node| match node.kind() {
        node_kinds::BRACE_EXPRESSION => found = true,
        node_kinds::CONCATENATION => {
            let mut cursor = node.walk();
            let mut open = false;
            let mut comma = false;
            for part in node.named_children(&mut cursor) {
                if part.kind() != node_kinds::WORD {
                    continue;
                }
                let word = unit::text(&part, source);
                if word == "{" {
                    open = true;
                } else if open && word.starts_with('}') && comma {
                    found = true;
                } else if open && word.contains(',') {
                    comma = true;
                }
            }
        }
        _ => {}
    });
    found
}

/// Whether `value`, a word a `for` loops over, holds the arguments.
///
/// The arguments are `$@` or `$*`, quoted or not.
fn arguments(value: Node<'_>, source: &str) -> bool {
    let mut found = false;
    unit::for_each_node(value, |node| {
        found |= node.kind() == node_kinds::SPECIAL_VARIABLE_NAME
            && matches!(unit::text(&node, source), "@" | "*");
    });
    found
}

/// Returns the names of the variables `args` read.
fn variables<'s>(args: &[Node<'_>], source: &'s str) -> HashSet<&'s str> {
    let mut read = HashSet::new();
    for arg in args {
        unit::for_each_node(*arg, |node| {
            if node.kind() == node_kinds::VARIABLE_NAME {
                read.insert(unit::text(&node, source));
            }
        });
    }
    read
}

/// Returns the name of each function the line defines, once, with its index.
///
/// The names are in the order the line first defines them. The index is each
/// name's place in that list.
fn distinct_names<'s>(
    definitions: &[(Node<'_>, Node<'_>)],
    source: &'s str,
) -> (Vec<&'s str>, HashMap<&'s str, usize>) {
    let mut names: Vec<&str> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    for (name, _) in definitions {
        let name = unit::text(name, source);
        index.entry(name).or_insert_with(|| {
            names.push(name);
            names.len() - 1
        });
    }
    (names, index)
}

/// What each cycle of calls between functions does, by its component.
struct Cycles {
    /// Whether a call in it starts a process.
    forks: Vec<bool>,
    /// Whether a call in it is guarded.
    guarded: Vec<bool>,
    /// Whether it is a cycle: a function in it calls one in it.
    cyclic: Vec<bool>,
    /// Whether a function in it starts two or more copies.
    branches: Vec<bool>,
}

/// Returns what each of the `count` components of `component` does through its `calls`.
///
/// The calls are those within the component, among `functions` functions.
fn cycles(calls: &[FunctionCall], component: &[usize], count: usize, functions: usize) -> Cycles {
    let mut forks = vec![false; count];
    let mut guarded = vec![false; count];
    let mut copies = vec![0_usize; functions];
    let mut cyclic = vec![false; count];
    for call in calls {
        let (Some(&from), Some(&to)) = (component.get(call.from), component.get(call.to)) else {
            continue;
        };
        if from != to {
            continue;
        }
        if let Some(cycle) = cyclic.get_mut(from) {
            *cycle = true;
        }
        if let Some(forks) = forks.get_mut(from) {
            *forks |= call.forks;
        }
        if let Some(guarded) = guarded.get_mut(from) {
            *guarded |= call.guarded;
        }
        if let Some(copies) = copies.get_mut(call.from) {
            *copies += if call.many { 2 } else { 1 };
        }
    }
    let mut branches = vec![false; count];
    for (function, &made) in copies.iter().enumerate() {
        if made >= 2 {
            if let Some(branch) = component.get(function).and_then(|c| branches.get_mut(*c)) {
                *branch = true;
            }
        }
    }
    Cycles {
        forks,
        guarded,
        cyclic,
        branches,
    }
}

/// Returns the function definitions in the tree under `root`, each as name and body.
///
/// Definitions inside others are included.
fn definitions(root: Node<'_>) -> Vec<(Node<'_>, Node<'_>)> {
    let mut found = Vec::new();
    unit::for_each_node(root, |node| {
        if node.kind() == node_kinds::FUNCTION_DEFINITION {
            if let (Some(name), Some(body)) = (
                node.child_by_field_name("name"),
                node.child_by_field_name("body"),
            ) {
                found.push((name, body));
            }
        }
    });
    found
}

/// Returns the ids of the nodes under `root` that hold a dynamic value.
///
/// Such a node is an expansion, a substitution, or a word with a wildcard. Each
/// node is read once, its children before it.
fn varying(root: Node<'_>, source: &str) -> HashSet<usize> {
    let mut varies = HashSet::new();
    let mut cursor = root.walk();
    let mut stack = vec![(root, false)];
    while let Some((node, done)) = stack.pop() {
        if done {
            let own = matches!(
                node.kind(),
                node_kinds::SIMPLE_EXPANSION
                    | node_kinds::EXPANSION
                    | node_kinds::COMMAND_SUBSTITUTION
                    | node_kinds::PROCESS_SUBSTITUTION
            ) || (node.kind() == node_kinds::WORD
                && unit::text(&node, source).contains(['*', '?', '[']));
            if own
                || node
                    .children(&mut cursor)
                    .any(|child| varies.contains(&child.id()))
            {
                varies.insert(node.id());
            }
        } else {
            stack.push((node, true));
            stack.extend(node.children(&mut cursor).map(|child| (child, false)));
        }
    }
    varies
}

/// Returns the strongly connected components of `graph`, as a number for each node.
///
/// It uses Kosaraju's algorithm, without recursion.
fn components(graph: &[Vec<usize>]) -> Vec<usize> {
    let count = graph.len();
    let mut seen = vec![false; count];
    let mut order = Vec::with_capacity(count);
    for start in 0..count {
        if seen.get(start).copied().unwrap_or(true) {
            continue;
        }
        if let Some(mark) = seen.get_mut(start) {
            *mark = true;
        }
        let mut stack = vec![(start, 0_usize)];
        while let Some((node, next)) = stack.last_mut() {
            let to = graph.get(*node).and_then(|out| out.get(*next)).copied();
            if let Some(to) = to {
                *next += 1;
                if let Some(mark) = seen.get_mut(to).filter(|mark| !**mark) {
                    *mark = true;
                    stack.push((to, 0));
                }
            } else {
                order.push(*node);
                stack.pop();
            }
        }
    }
    let mut reverse = vec![Vec::new(); count];
    for (from, out) in graph.iter().enumerate() {
        for &to in out {
            if let Some(into) = reverse.get_mut(to) {
                into.push(from);
            }
        }
    }
    let mut component = vec![usize::MAX; count];
    let mut next = 0;
    for &start in order.iter().rev() {
        if component.get(start).is_some_and(|&c| c != usize::MAX) {
            continue;
        }
        if let Some(c) = component.get_mut(start) {
            *c = next;
        }
        let mut stack = vec![start];
        while let Some(node) = stack.pop() {
            for &from in reverse.get(node).map_or(&[][..], Vec::as_slice) {
                if let Some(c) = component.get_mut(from).filter(|c| **c == usize::MAX) {
                    *c = next;
                    stack.push(from);
                }
            }
        }
        next += 1;
    }
    component
}

#[cfg(test)]
mod tests {
    use super::components;

    #[test]
    fn components_join_the_nodes_of_a_cycle() {
        let graph = vec![vec![1], vec![0, 2], vec![], vec![3]];
        let component = components(&graph);
        assert_eq!(component.first(), component.get(1));
        assert_ne!(component.first(), component.get(2));
        assert_ne!(component.get(3), component.get(2));
        assert_eq!(component.len(), 4);
    }
}
