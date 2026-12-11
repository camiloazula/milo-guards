//! Splitting a POSIX shell line (`sh`, `bash`, `zsh`) with tree-sitter-bash.

use std::ops::Range;

use tree_sitter::Node;

use crate::brace::{self, Spelled};
use crate::dotglob;
use crate::startup;
use crate::unit::{self, Arg, Defining, Flag, OpensFrom, Split, Stage};
use crate::Rule;

use self::assignments::{
    assigned, assigns_in_test, bare_word, declaration_effects, declaration_fails, declared_name,
    environment, plain_name, printf_value, printf_variable, reassigns, Declared, CHAINS,
    STATEMENTS,
};
use self::cuts::{dropped_dashes, is_descriptor, lost_in};
use self::join::{join_continuations, Joined};
use self::lists::{first_named, negates, redirected_list};
use self::redirects::{Lost, Redirected};

mod assignments;
mod command;
mod cuts;
mod exports;
mod fork_bomb;
mod join;
mod lists;
mod redirects;
mod values;
mod words;

pub(crate) fn split(split: &mut Split, text: &str, depth: usize) {
    let joined = join_continuations(text, split.placing.is_some());
    let edits = if split.placing.is_some() {
        joined.edits(text)
    } else {
        Vec::new()
    };
    split.begin_text(text, &[(&joined.text, edits)]);
    read(split, &joined, depth);
    split.end_text();
}

/// Read `joined`, a line with its backslash-newlines joined, into `split`.
fn read(split: &mut Split, joined: &Joined, depth: usize) {
    let Joined {
        text,
        marks,
        near,
        open,
        ..
    } = joined;
    let (text, near, open) = (text.as_str(), *near, *open);
    // The grammar ends such a here-document at the near line, where the shell
    // does not: what the program reads is not what the guard reads.
    if near {
        split.problem(
            Rule::Unreadable,
            "has a here-document line that is only near its delimiter",
            None,
        );
    }
    let language = tree_sitter_bash::LANGUAGE.into();
    let Some(tree) = unit::parse(split, text, &language, unit::Recovery::Counted) else {
        return;
    };
    split.note_grammar(depth, &tree);
    split.text_read(!tree.root_node().has_error());
    // The grammar may read quotes that never close, and then says so; if it
    // does not, the scan above has misread the text, and what follows its
    // stopping place was not joined.
    if open && !tree.root_node().has_error() {
        split.problem(
            Rule::Unreadable,
            "has quotes or a substitution that never close",
            None,
        );
    }
    let mut walker = Walker {
        source: text,
        marks,
        depth,
        split,
        redirected: None,
        lost: None,
        last_command: 0..0,
        tail_of: Vec::new(),
        tail: None,
        unstaged: None,
        sets: std::collections::HashMap::new(),
        functions: std::collections::HashSet::new(),
        chained: std::collections::HashMap::new(),
        negations: std::collections::HashMap::new(),
        arithmetic: std::collections::HashMap::new(),
        chain: None,
        contexts: Vec::new(),
        awaiting: false,
        files: std::collections::HashMap::new(),
        opened: std::collections::HashMap::new(),
        gaps: std::collections::HashMap::new(),
        statement_redirects: None,
        counters: std::cell::OnceCell::new(),
    };
    // One walk of the tree finds the variables the line sets and the values
    // it gives them.
    let (names, looped, unread) = assigned(tree.root_node(), text, |node| walker.note_value(node));
    walker.noted();
    walker.split.declares_unread |= unread;
    for name in names {
        walker.split.reassign(&name);
    }
    for name in looped {
        walker.split.loop_variable(&name);
    }
    if walker.split.kept.on {
        environment(walker.split, tree.root_node(), text);
    }
    // A comment right after an escaped blank is the grammar's: to the shell
    // the `#` is inside a word, and what follows it runs.
    if comment_after_escaped_blank(tree.root_node(), text) {
        walker.split.read_as_two(None);
    }
    // A redirect is a redirect only where a `<` or a `>` is.
    if text.contains(['<', '>']) {
        walker.gaps = dropped_dashes(tree.root_node(), text);
    }
    walker.walk(tree.root_node(), None, 0);
    // `repeat 3` with no statement after it: zsh refuses the line.
    if walker.awaiting {
        walker.split.problem(
            Rule::Unreadable,
            "repeats a body that cannot be read",
            Some("repeat"),
        );
    }
    walker.fork_bombs(tree.root_node());
    walker.split.last_read = walker.last_command.clone();
}

/// What stands for an expansion in a template: a variable the guard cannot
/// name, so a script read from the template finds a value known only when it
/// runs where the expansion was.
pub(crate) const OPAQUE: &str = "$__v";

/// What stands for a program's input when it is a process substitution
/// that downloads (`python3 < <(curl -s https://x)`): an interpreter that
/// reads it as code runs what it downloads.
pub(crate) const DOWNLOADED_INPUT: &str = "<downloaded input>";

struct Walker<'a> {
    source: &'a str,
    /// Where `source` had a `(D)` glob qualifier taken out (see
    /// [`join_continuations`]).
    marks: &'a [usize],
    depth: usize,
    split: &'a mut Split,
    /// The redirects of the statement being walked, for its body command.
    redirected: Option<Redirected>,
    /// The words the grammar took for more files of the redirects of the
    /// statement being walked, for the command they are arguments of.
    lost: Option<Lost>,
    /// The units of the command walked last (not what its arguments run):
    /// read right after a statement's body, it is the body's last command.
    last_command: Range<usize>,
    /// The lists a redirect on a statement is opened before the last command
    /// of (the node ids of the lists along the last command of its body):
    /// the walk notes where the line is just before that last command.
    tail_of: Vec<usize>,
    /// Where the line is, and how many `cd`s were read, just before the last
    /// command of the list in `tail_of` that was walked last.
    tail: Option<Tail>,
    /// The list the grammar holds as the first stage of a pipeline when a
    /// redirect is on its last command (`a && b 2>&1 | c` is `(a && b 2>&1)
    /// | c`; the shell reads `a && (b 2>&1 | c)`), by its node id, with the
    /// stage the pipeline itself is in: only its last command is in the
    /// pipeline, and the ones before it run where the pipeline does.
    unstaged: Option<(usize, Option<Stage>)>,
    /// The values each node of the tree gives variables, by node id, for the
    /// walk to read where the node runs (see [`values`]).
    sets: std::collections::HashMap<usize, Vec<(String, crate::values::Value)>>,
    /// The functions the line defines, as the tree is read before the walk.
    functions: std::collections::HashSet<String>,
    /// The assignments in `(( ))` of each chain read whole, by node id, with
    /// whether the chain gives `GLOBIGNORE` a value (see
    /// [`Walker::assigns_in_chain`]).
    chained: std::collections::HashMap<usize, bool>,
    /// Whether each list read down the left side of a chain holds a negated
    /// command, by node id (see [`Walker::negates`]).
    negations: std::collections::HashMap<usize, bool>,
    /// Whether each expression passed on the way up from an operand is in
    /// arithmetic, by node id (see [`Walker::in_arithmetic`]).
    arithmetic: std::collections::HashMap<usize, bool>,
    /// The chain of `&&`, `||` and `|` being walked, by the node id of its
    /// outermost list, pipeline, negation or redirected statement: where a
    /// short zsh `repeat` in it ends (see [`unit::Split::end_repeats`]).
    chain: Option<usize>,
    /// The chains a node that holds statements of its own (a group, a
    /// loop, a substitution, a word) set aside while the walk reads it, by
    /// that node's id: what it holds is in no chain of the line's.
    contexts: Vec<(usize, Option<usize>)>,
    /// Whether a zsh `repeat N` with nothing after its count was read last:
    /// the next statement is its body (see [`Walker::repeat_body`]).
    awaiting: bool,
    /// The word kept for the file of each redirect read, by the node id of
    /// its destination, when the line is read for its ranges.
    files: std::collections::HashMap<usize, usize>,
    /// The folders the shell opens the file of each redirect on a descriptor
    /// by number from (`3< f`), by the node id of the redirect.
    opened: std::collections::HashMap<usize, Vec<unit::Dir>>,
    /// The lone `-` words the grammar dropped before each redirect, by node
    /// id, and `None` for the one with other text in front of it (see
    /// [`dropped_dashes`]): found once, before the walk.
    gaps: std::collections::HashMap<usize, Option<Vec<Range<usize>>>>,
    /// The body of the redirected statement last entered, by node id, and the
    /// ranges of its redirects.
    statement_redirects: Option<(usize, Vec<Range<usize>>)>,
    /// Which of the counters (`$RANDOM` and the like) the line names only
    /// where it reads them, worked out once, when the first is asked about
    /// (see [`Walker::only_read`]).
    counters: std::cell::OnceCell<[bool; values::COUNTERS.len()]>,
}

/// The state just before the last command of a list: a redirect on a list
/// that ends in a group, a loop, a branch or a subshell is opened by the
/// shell after the commands before it ran, so from where they left the line.
struct Tail {
    here: OpensFrom,
    /// Where the line is then, for a last command that does not move it.
    now: OpensFrom,
    moved: usize,
    moves: usize,
    first: usize,
}

/// Whether a comment of the tree of `text` starts right after `\` and a blank
/// (a space, tab, vertical tab or form feed) whose backslash is not itself
/// escaped, which never ends a word of the shell: the grammar takes it for
/// whitespace, and the `#` for a comment, wherever the word is. One pass over
/// the nodes, whatever they are.
fn comment_after_escaped_blank(root: Node<'_>, text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut cursor = root.walk();
    loop {
        let node = cursor.node();
        if node.kind() == "comment" {
            let at = node.start_byte();
            if at >= 2 && matches!(bytes[at - 1], b' ' | b'\t' | 0x0b | 0x0c) {
                // The run of backslashes before the blank is odd.
                let run = bytes[..at - 1]
                    .iter()
                    .rev()
                    .take_while(|&&byte| byte == b'\\')
                    .count();
                if run % 2 == 1 {
                    return true;
                }
            }
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return false;
            }
        }
    }
}

/// How many bare `{` of `text` are not closed by a bare `}` (negative: more
/// `}` than `{`), the quotes and escapes read as the shell reads them.
fn bare_balance(text: &str) -> i64 {
    if !text.contains(['{', '}']) {
        return 0;
    }
    let mut depth = 0_i64;
    let mut quote: Option<u8> = None;
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        match (quote, byte) {
            (Some(shut), byte) if byte == shut => quote = None,
            (Some(b'"'), b'\\') => {
                bytes.next();
            }
            (Some(_), _) => {}
            (None, b'\'' | b'"') => quote = Some(byte),
            (None, b'\\') => {
                bytes.next();
            }
            (None, b'{') => depth += 1,
            (None, b'}') => depth -= 1,
            (None, _) => {}
        }
    }
    depth
}

/// Whether what is between two nodes of a command, which the grammar leaves
/// out, holds an escaped blank (`\` and a space, tab, vertical tab or form
/// feed): it drops one from the middle of a word, so that the one word the line
/// writes is two nodes. A line continuation (`\` and a newline) is no blank.
fn gap_has_escaped_blank(gap: &str) -> bool {
    gap.as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'\\' && matches!(pair[1], b' ' | b'\t' | 0x0b | 0x0c))
}

impl Walker<'_> {
    /// Keep the word at `range`, read as `arg`, for the ranges of the
    /// line's findings (see [`crate::located`]).
    fn spot(&mut self, range: Range<usize>, arg: &Arg, whole: bool) -> Option<usize> {
        if self.split.placing.is_some() {
            let written = self.source.get(range.clone()).unwrap_or_default();
            let end = range.end;
            let at = self.split.spot(range, arg, written, whole);
            // A `(D)` taken out after the word is the word's.
            if self.marks.contains(&end) {
                self.split.spot_past_cut(at, end);
            }
            at
        } else {
            None
        }
    }

    /// Whether `node` is, or ends with, a word that had a `(D)` glob
    /// qualifier: its wildcards can match a leading dot.
    fn qualified(&self, node: Node<'_>) -> bool {
        self.marks
            .iter()
            .any(|mark| (node.start_byte()..=node.end_byte()).contains(mark))
    }

    /// Whether `node`, a `${…}`, gives its variable a value when it has
    /// none: `${X:=v}`, `${X=v}`, `${X[1]:=v}`. Whether it had one is not
    /// known, so the variable is taken as set.
    fn assigns_default(&self, node: Node<'_>) -> bool {
        let Some(inner) = unit::text(&node, self.source)
            .strip_prefix("${")
            .and_then(|inner| inner.strip_suffix('}'))
        else {
            return false;
        };
        let rest = inner.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
        let rest = match rest.strip_prefix('[') {
            Some(subscript) => subscript.split_once(']').map_or("", |(_, rest)| rest),
            None => rest,
        };
        rest.len() < inner.len() && (rest.starts_with('=') || rest.starts_with(":="))
    }

    /// Whether `node` is in arithmetic, `(( ))` or `$(( ))`, where `=`, `++`
    /// and `--` set a variable, and not in a `[` or `[[` test, where `=` is a
    /// comparison. Each expression passed on the way up keeps the answer
    /// (`arithmetic`): asked again from each operand of a chain (`x=x=…`),
    /// the walk up took time that grows with the cube of its depth.
    fn in_arithmetic(&mut self, node: Node<'_>) -> bool {
        let mut passed = Vec::new();
        let mut up = node.parent();
        let found = loop {
            let Some(parent) = up else {
                break false;
            };
            match parent.kind() {
                "arithmetic_expansion" | "c_style_for_statement" | "compound_statement" => {
                    break true
                }
                "binary_expression"
                | "unary_expression"
                | "postfix_expression"
                | "parenthesized_expression"
                | "ternary_expression" => {}
                _ => break false,
            }
            if let Some(&known) = self.arithmetic.get(&parent.id()) {
                break known;
            }
            passed.push(parent.id());
            up = parent.parent();
        };
        self.arithmetic
            .extend(passed.into_iter().map(|id| (id, found)));
        found
    }

    /// Whether `node`, a `${…}`, assigns `GLOBIGNORE` a value that is not
    /// empty: `${GLOBIGNORE:=x}` when it is unset or empty, `${GLOBIGNORE=x}`
    /// when it is unset. Whether it was is not known, so the assignment is
    /// taken as made.
    fn assigns_ignore(&self, node: Node<'_>) -> bool {
        let text = unit::text(&node, self.source);
        let Some(inner) = text
            .strip_prefix("${")
            .and_then(|inner| inner.strip_suffix('}'))
            .and_then(|inner| inner.strip_prefix(dotglob::GLOBIGNORE))
        else {
            return false;
        };
        // `GLOBIGNORE[0]`: an element of it is set, and the first is read.
        let inner = match inner.strip_prefix('[') {
            Some(subscript) => subscript.split_once(']').map_or("", |(_, rest)| rest),
            None => inner,
        };
        let value = inner.strip_prefix(":=").or_else(|| inner.strip_prefix('='));
        value.is_some_and(|value| {
            dotglob::assigns_hiding(&Arg::Unknown(format!("{}={value}", dotglob::GLOBIGNORE)))
        })
    }

    /// The operands of a chain of assignments in `(( ))`, in order, as the
    /// text each is written in: `x = y = 1` is `x`, `y` and `1`, however the
    /// parse nests it. Anything else is one operand.
    ///
    /// A chain nests a level for each assignment, so one at the length limit
    /// is thousands of levels deep, and the walk's depth limit does not bound
    /// this: the chain is taken apart in a loop over a stack on the heap,
    /// never by recursing. The assignments of the chain go to `links`.
    fn chain_operands<'t>(&self, node: Node<'t>, out: &mut Vec<Node<'t>>, links: &mut Vec<usize>) {
        let mut pending = vec![node];
        while let Some(node) = pending.pop() {
            let assigning = node.kind() == "binary_expression" && {
                let mut cursor = node.walk();
                let found = node
                    .children(&mut cursor)
                    .find(|child| !child.is_named())
                    .map(|child| unit::text(&child, self.source));
                found.is_some_and(|operator| {
                    operator.ends_with('=') && !matches!(operator, "==" | "!=" | "<=" | ">=")
                })
            };
            match (
                assigning,
                node.child_by_field_name("left"),
                node.child_by_field_name("right"),
            ) {
                // The left side is taken next, so the operands keep their
                // order.
                (true, Some(left), Some(right)) => {
                    links.push(node.id());
                    pending.push(right);
                    pending.push(left);
                }
                _ => out.push(node),
            }
        }
    }

    /// Whether `node`, an assignment in `(( ))`, gives `GLOBIGNORE` a value
    /// at any place of a chain: `GLOBIGNORE = 1`, `x = GLOBIGNORE = 1`. Every
    /// operand but the last is assigned to; the last is the value.
    ///
    /// A chain is read whole once, from the assignment the walk reaches
    /// first, and each assignment in it is then what the whole chain is:
    /// every operand one of them assigns to is one the chain does, so the
    /// answer is never `false` where reading it alone gave `true`. Read again
    /// from each, a chain at the length limit took time that grows with the
    /// square of its length.
    fn assigns_in_chain(&mut self, node: Node<'_>) -> bool {
        if let Some(&found) = self.chained.get(&node.id()) {
            return found;
        }
        let mut operands = Vec::new();
        let mut links = Vec::new();
        self.chain_operands(node, &mut operands, &mut links);
        let found = operands.split_last().is_some_and(|(_, targets)| {
            targets
                .iter()
                .any(|target| unit::text(target, self.source).trim() == dotglob::GLOBIGNORE)
        });
        self.chained
            .extend(links.into_iter().map(|link| (link, found)));
        found
    }

    /// Whether `node` holds a negated command anywhere (see [`negates`]),
    /// with each list down its left side read once for the whole line: the
    /// left side of a `||` in a chain is the whole chain before it, so read
    /// again at each `||`, `cd a || exit || …` at the length limit took a
    /// quarter of a second. A list holds one when its left side does or
    /// anything else in it does, so the answer is the one [`negates`] gives.
    fn negates(&mut self, node: Node<'_>) -> bool {
        let mut spine = Vec::new();
        let mut at = node;
        let mut found = loop {
            if let Some(&known) = self.negations.get(&at.id()) {
                break known;
            }
            if at.kind() != "list" {
                break negates(at);
            }
            spine.push(at);
            match first_named(at) {
                Some(left) => at = left,
                None => break false,
            }
        };
        for list in spine.into_iter().rev() {
            if !found {
                let mut cursor = list.walk();
                let rest: Vec<_> = list
                    .named_children(&mut cursor)
                    .filter(|child| child.kind() != "comment")
                    .skip(1)
                    .collect();
                found = rest.into_iter().any(negates);
            }
            self.negations.insert(list.id(), found);
        }
        found
    }

    /// Whether `node` or anything in it assigns `GLOBIGNORE` with a `${…}`:
    /// the shell expands the words of a command before it expands the
    /// command's own wildcards, so `rm -rf ${GLOBIGNORE:=x}*git` has it set
    /// when `*git` is read.
    fn holds_ignore_assignment(&self, node: Node<'_>) -> bool {
        let mut found = false;
        unit::for_each_node(node, |inner| {
            found |= inner.kind() == "expansion" && self.assigns_ignore(inner);
        });
        found
    }

    fn walk(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.walk_in(node, stage, level, false);
    }

    /// Walk `node`; `background` says it is followed by `&`, so it runs in a
    /// subshell and a change it makes is not certain to reach the rest of the
    /// line.
    fn walk_in(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize, background: bool) {
        if !self.enter(node, level, background) {
            return;
        }
        if node.kind() == "redirected_statement" {
            self.statement_redirects = node
                .child_by_field_name("body")
                .map(|body| (body.id(), Self::redirect_ranges(node)));
        }
        if matches!(
            node.kind(),
            "redirected_statement"
                | "variable_assignment"
                | "array"
                | "unset_command"
                | "case_item"
                | "test_command"
                | "expansion"
        ) && self.cut_named(node)
        {
            self.split.read_as_two(Some(node.kind()));
        }
        let above = std::mem::replace(&mut self.split.at, level);
        self.node(node, stage, level);
        self.split.at = above;
        self.leave(node, background);
    }

    /// Before the walk reads `node`, at `level`: `false` when it is not to
    /// read it, being too deep, or read here whole. Kept out of `node`, which
    /// the walk recurses through, and whose frame is the deepest nesting's.
    #[inline(never)]
    fn enter(&mut self, node: Node<'_>, level: usize, background: bool) -> bool {
        if level + self.split.base > unit::MAX_TREE_DEPTH {
            self.split
                .problem(Rule::Unreadable, "nests too deeply to read", None);
            return false;
        }
        if self.reads_again(node) {
            return false;
        }
        self.split.branches += usize::from(background);
        if STATEMENTS.contains(&node.kind()) {
            self.split.statement();
            if std::mem::take(&mut self.awaiting) {
                self.repeat_body(node);
            }
        }
        if CHAINS.contains(&node.kind()) {
            self.chain.get_or_insert(node.id());
        } else if node.kind() != "command" && self.chain.is_some() {
            self.contexts.push((node.id(), self.chain.take()));
        }
        true
    }

    /// Begin the body of a zsh `repeat N` that stood alone at `node`, the
    /// statement after it, which zsh reads past the separators (`repeat 3;
    /// do …; done`, `repeat 3` and a group or a command on the next line):
    /// a group that starts it is the body, a `do` that starts it opens the
    /// list up to a `done`, and anything else is the body whole, as zsh's
    /// `repeat N` and a sublist.
    fn repeat_body(&mut self, node: Node<'_>) {
        let mut first = node;
        while CHAINS.contains(&first.kind()) {
            let Some(child) = first
                .child_by_field_name("body")
                .or_else(|| first.named_child(0))
            else {
                break;
            };
            first = child;
        }
        if first.kind() == "compound_statement" {
            let at = self.split.begin_repeat(false, false);
            self.split.repeat_until(at, Some(first.id()));
        } else if first.kind() == "command"
            && first
                .child_by_field_name("name")
                .is_some_and(|name| bare_word(name, self.source, "do"))
        {
            let at = self.split.begin_repeat(true, false);
            self.split.repeat_until(at, None);
            self.split.repeat_do = true;
        } else {
            let at = self.split.begin_repeat(false, true);
            self.split.repeat_until(at, Some(node.id()));
        }
    }

    /// After the walk read `node`, which [`Walker::enter`] let it read.
    #[inline(never)]
    fn leave(&mut self, node: Node<'_>, background: bool) {
        if self.contexts.last().is_some_and(|(id, _)| *id == node.id()) {
            if let Some((_, chain)) = self.contexts.pop() {
                self.chain = chain;
            }
        } else if self.chain == Some(node.id()) {
            self.chain = None;
        }
        self.split.left(node.id(), self.chain);
        // `! cd s && rm -rf ../x` runs `rm` when the `cd` failed.
        if node.kind() == "negated_command" {
            self.split.statement();
        }
        self.split.branches -= usize::from(background);
    }

    fn node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        match node.kind() {
            // The assignments in front of a command are that command's, which
            // `command` reads; what they hold is still walked.
            "command" => self.command_node(node, stage, level),
            // `cmd < f`, `cmd > f`, `cmd <<EOF`.
            // The redirects of a command are for its input too: a
            // here-document it reads its code from.
            "redirected_statement" => self.statement(node, stage, level),
            // `GLOBIGNORE=x` on a line of its own, or after `export`: the
            // shell has it from here on.
            "variable_assignment" => {
                self.split.note_assigned(true);
                self.assignment(node);
                self.assigned(node, level);
            }
            // The right side of `&&` and `||` may not run.
            "list" => self.list(node, stage, level),
            // `unset GLOBIGNORE` turns bash's option off as `shopt -u` does;
            // `unset -f GLOBIGNORE` removes a function, not the variable.
            "unset_command" => self.unset_node(node, stage, level),
            // `export "GLOBIGNORE=x"`, `declare 'GLOBIGNORE=x'`: a quoted
            // assignment is a string, not an assignment node.
            "declaration_command" => self.declaration_node(node, stage, level),
            // `(( GLOBIGNORE=1 ))`
            "binary_expression" => self.binary_node(node, stage, level),
            // `: ${GLOBIGNORE:=x}`: the expansion sets it.
            "expansion" => self.expansion_node(node, stage, level),
            // `(( GLOBIGNORE++ ))`, `(( --GLOBIGNORE ))`: an empty variable
            // becomes 1 or -1.
            "postfix_expression" | "unary_expression" => self.counted_node(node, stage, level),
            // What may not run, may run more than once, or runs when the
            // line calls it. A function body or a loop may run after the
            // line has turned the option on, which the walk's end settles.
            "if_statement"
            | "case_statement"
            | "while_statement"
            | "for_statement"
            | "c_style_for_statement"
            | "function_definition" => self.compound_node(node, stage, level),
            "pipeline" => {
                let pipeline = self.split.pipeline(stage);
                self.pipeline_in(node, pipeline, 0, level);
            }
            "file_redirect" => {
                self.lost_unread(node);
                self.redirect(node);
                self.children(node, None, level);
            }
            "herestring_redirect" => {
                self.lost_unread(node);
                self.children(node, stage, level);
            }
            // The grammar reads `$(…)` in a here-document's body but not a
            // backtick substitution, which the shell runs when the delimiter
            // is not quoted: `heredoc_backticks` reads those as code.
            "heredoc_redirect" => self.walk_heredoc(node, stage, level, None),
            // `[[ 'a[$(cmd)]' -eq 0 ]]`: the shell evaluates an arithmetic
            // operand, subscript and all, so a quoted `$(…)` runs.
            "test_command" => self.test_node(node, stage, level),
            // A subshell's `cd` does not move the rest of the line.
            "subshell" | "command_substitution" | "process_substitution" => {
                self.apart_node(node, stage, level);
            }
            _ => self.children(node, stage, level),
        }
    }

    /// `unset`, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    fn unset_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.note_assigned(true);
        let mut cursor = node.walk();
        let names: Vec<&str> = node
            .named_children(&mut cursor)
            .map(|name| unit::text(&name, self.source))
            .collect();
        let function = names
            .iter()
            .any(|name| name.starts_with('-') && !name.starts_with("--") && name.contains('f'));
        if !function && names.contains(&dotglob::GLOBIGNORE) {
            self.split.show(Flag::Bash, stage.is_none());
        }
        if !function {
            self.forget_unset(node);
        }
        self.children(node, stage, level);
    }

    /// The variables `unset` takes out (see [`Self::forget`]).
    fn forget_unset(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let names: Vec<Arg> = node
            .named_children(&mut cursor)
            .filter(|word| !unit::text(word, self.source).starts_with('-'))
            .map(|word| self.arg(word))
            .collect();
        for name in names.iter().filter_map(declared_name) {
            self.forget(name.0.as_deref());
        }
    }

    /// `export`, `declare` and their kind, kept out of `node`, which the walk
    /// recurses through.
    #[inline(never)]
    fn declaration_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // What it gives a variable is not surely what the variable holds
        // when the declaration may fail (see [`declaration_fails`]).
        let fails = self.declaration_may_fail(node);
        let effects = self.declaration_effects(node);
        // What an attribute does to a value counts for the assignments of
        // the declaration that gives it, and what comes after.
        self.declares(&effects, true);
        self.split.failing += usize::from(fails);
        self.declaration_read(node, stage, level);
        self.split.failing -= usize::from(fails);
        self.declares(&effects, false);
    }

    /// What the declaration `node` does to the variables it names (see
    /// [`declaration_effects`]).
    fn declaration_effects(&self, node: Node<'_>) -> Declared {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return Declared::default();
        };
        let mut cursor = node.walk();
        let words: Vec<Arg> = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                "variable_assignment" => Arg::Unknown(unit::text(&child, self.source).to_string()),
                _ => self.arg(child),
            })
            .collect();
        declaration_effects(unit::text(&keyword, self.source), &words)
    }

    /// Note what a declaration does to the variables it names: `before` it
    /// is read, the attributes that change the values it gives; after, what
    /// makes the assignments after it fail or take the variable out of what
    /// programs are given (`export -n` of `ZIPOPT` leaves `ZIP` to read).
    fn declares(&mut self, effects: &Declared, before: bool) {
        if before {
            if effects.attributes.is_some() {
                for name in &effects.names {
                    self.split.lock(name.as_deref(), effects.attributes);
                }
            }
            return;
        }
        for target in &effects.references {
            self.refer(target.as_deref());
        }
        if effects.locks || effects.unexports {
            for name in &effects.names {
                self.split.lock(name.as_deref(), None);
            }
        }
        if effects.unexports {
            for name in &effects.names {
                self.forget(name.as_deref());
            }
        }
    }

    /// The value `value` an assignment gives `name`, when `name` is a
    /// nameref: a plain name makes it another name for that variable, as
    /// `declare -n NAME=target` does (see [`Self::refer`]).
    fn reference_assigned(&mut self, name: &str, value: &Arg) {
        let name = name.split('[').next().unwrap_or(name);
        if !self.split.is_reference(name) {
            return;
        }
        // A value that is no name (`R=-m`) is assigned to what `R` stands
        // for, which is known; one only known when it runs may be a name.
        match value.known() {
            Some(text) => {
                if let Some(target) = plain_name(text) {
                    self.refer(Some(&target));
                }
            }
            None => self.refer(None),
        }
    }

    /// A variable `declare -n` makes another name stand for is assigned
    /// through it, which the guard does not follow: what it holds is one
    /// more value only known when it runs. `None` for a variable only known
    /// when it runs.
    fn refer(&mut self, target: Option<&str>) {
        match target {
            None => self.forget(None),
            Some(name) if !startup::named_file(name) => {
                let value = Arg::Unknown(format!("{name} through a reference"));
                self.split.branches += 1;
                self.split.note_variable(name, value, false, self.depth);
                self.split.branches -= 1;
            }
            Some(_) => {}
        }
    }

    /// `unset` and `export -n` take the variable out (see [`Split::forget`]).
    fn forget(&mut self, name: Option<&str>) {
        self.split.forget(name, false);
    }

    /// Whether the declaration `node` may fail (see [`declaration_fails`]).
    fn declaration_may_fail(&self, node: Node<'_>) -> bool {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return false;
        };
        let mut cursor = node.walk();
        let words = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                "variable_assignment" => Arg::Unknown(unit::text(&child, self.source).to_string()),
                _ => self.arg(child),
            });
        // Only the words up to the first name are read.
        let mut options = Vec::new();
        for word in words {
            let name = word
                .known()
                .is_none_or(|text| !text.starts_with(['-', '+']))
                || matches!(word.known(), Some("--"));
            options.push(word);
            if name {
                break;
            }
        }
        declaration_fails(unit::text(&keyword, self.source), &options)
    }

    /// [`Self::declaration_node`]'s reading of the declaration.
    fn declaration_read(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if self.cut_children(node) {
            self.split.read_as_two(Some(node.kind()));
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() != "variable_assignment" && self.arg_hides(child) {
                self.split.hide();
            }
            if child.kind() != "variable_assignment" {
                self.exported_options(child);
                let text = unit::text(&child, self.source);
                // What the declaration is given is read as written: a brace
                // list in it makes words the guard does not read for what it
                // sets.
                if brace::spell(text, self.split) != Spelled::Plain {
                    self.split.unspelled(Some(text));
                }
                let written = startup::Written {
                    expanded: text.contains(['$', '`']),
                    pwd: text.contains("PWD"),
                };
                self.startup_words(&[self.arg(child)], written);
            }
        }
        let first = self.split.units.len();
        self.declaration(node, stage);
        let own = first..self.split.units.len();
        self.children(node, stage, level);
        // What its substitutions run is handed to it, as to a
        // command: `export $(cat .env)` sets what `cat` prints.
        self.split
            .nest(own.clone(), own.end..self.split.units.len());
    }

    /// An arithmetic or test expression of two operands, kept out of `node`,
    /// which the walk recurses through.
    #[inline(never)]
    fn binary_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        let assigns = operator.is_some_and(|operator| {
            operator.ends_with('=') && !matches!(operator, "==" | "!=" | "<=" | ">=")
        });
        if assigns && self.assigns_in_chain(node) {
            self.split.hide();
        }
        // `((PATH=1))` sets a variable the interpreter after it may
        // be given.
        let assigned = assigns && self.in_arithmetic(node);
        self.split.note_assigned(assigned);
        if let (true, Some(left)) = (assigned, node.child_by_field_name("left")) {
            self.set_by_operand(left);
        }
        self.children(node, stage, level);
    }

    /// The variable `operand`, the left side of an arithmetic assignment
    /// or the operand of one that counts, is set to a value only known when
    /// it runs. One spelled with an expansion may be any variable.
    fn set_by_operand(&mut self, operand: Node<'_>) {
        let text = unit::text(&operand, self.source).trim();
        let name = if text.contains(['$', '`']) {
            Arg::Unknown(text.to_string())
        } else {
            Arg::Known(text.to_string())
        };
        self.set_by_reading(&name, Arg::Unknown(text.to_string()));
    }

    /// A `${…}` expansion, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    fn expansion_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if self.assigns_ignore(node) {
            self.split.hide();
        }
        let assigned = self.assigns_default(node);
        self.split.note_assigned(assigned);
        self.children(node, stage, level);
    }

    /// An arithmetic operand counted up or down, or a unary expression, kept
    /// out of `node`, which the walk recurses through.
    #[inline(never)]
    fn counted_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let text = unit::text(&node, self.source);
        let bare = text.replace("++", "").replace("--", "");
        if bare.len() < text.len() && bare.trim() == dotglob::GLOBIGNORE {
            self.split.hide();
        }
        let assigned = bare.len() < text.len() && self.in_arithmetic(node);
        self.split.note_assigned(assigned);
        if assigned {
            if let Some(operand) = node.named_child(0) {
                self.set_by_operand(operand);
            }
        }
        self.children(node, stage, level);
    }

    /// A branch, a loop or a function definition, kept out of `node`, which the
    /// walk recurses through.
    #[inline(never)]
    fn compound_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let body = !matches!(node.kind(), "if_statement" | "case_statement");
        if matches!(node.kind(), "for_statement" | "case_statement") && self.cut_children(node) {
            self.split.read_as_two(Some(node.kind()));
        }
        if node.kind() == "for_statement"
            && node
                .child_by_field_name("variable")
                .is_some_and(|name| unit::text(&name, self.source) == dotglob::GLOBIGNORE)
        {
            self.split.hide();
        }
        // `for f in *git(D); do rm -rf "$f"; done`: the body works
        // on names the qualifier let a wildcard match.
        let mut cursor = node.walk();
        if node.kind() == "for_statement"
            && node
                .children_by_field_name("value", &mut cursor)
                .any(|word| self.qualified(word))
        {
            self.split.hide_functions();
        }
        let function = self.function_start(node);
        // `if true; then …; fi` runs its body: a `cd` in it is no
        // `cd` that may not have run. It is still a branch for all
        // else (the option, a definition, where a `cd` is placed).
        let taken = self.always_taken(node);
        // The variable of `for` and `select` is set for the body
        // (`for PATH in /x; do …`).
        self.split.note_assigned(node.kind() == "for_statement");
        self.split.branches += 1;
        self.split.taken += usize::from(taken);
        self.split.bodies += usize::from(body);
        self.split.repeats += usize::from(body);
        let start = (self.split.units.len(), self.split.reads.len());
        if body {
            self.split.begin_body();
        }
        if let Some(function) = &function {
            let here = function.here.clone();
            self.function_children(node, stage, level, &here);
        } else if node.kind() == "for_statement" {
            self.loop_children(node, stage, level);
        } else {
            self.children(node, stage, level);
        }
        if node.kind() == "for_statement" {
            self.bind_loop(node, start);
        }
        if body {
            self.split
                .end_body(function.as_ref().map(|function| function.name.as_str()));
        }
        self.function_end(function);
        // A function defined here may stand for a program of the same
        // name (`node() { NODE_OPTIONS=… command node "$@"; }`) from
        // here on.
        self.split.assigned_earlier |= node.kind() == "function_definition";
        self.split.repeats -= usize::from(body);
        self.split.bodies -= usize::from(body);
        self.split.taken -= usize::from(taken);
        self.split.branches -= 1;
    }

    /// A test, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    fn test_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut hidden = false;
        let mut assigns = false;
        unit::for_each_node(node, |inner| {
            hidden |= inner.kind() == "raw_string" && {
                let text = unit::text(&inner, self.source);
                text.contains("$(") || text.contains('`')
            };
            assigns |= assigns_in_test(inner, self.source);
        });
        if hidden {
            self.split.problem(
                Rule::Unknown,
                "may run a command hidden in a test's arithmetic",
                Some(unit::text(&node, self.source)),
            );
        }
        if assigns {
            self.split.problem(
                Rule::Unknown,
                "may set a variable in a test's arithmetic",
                Some(unit::text(&node, self.source)),
            );
        }
        self.children(node, stage, level);
    }

    /// A subshell or a substitution, kept out of `node`, which the walk
    /// recurses through.
    #[inline(never)]
    fn apart_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.substituted(node);
        let saved = self.save_apart();
        self.split.apart += 1;
        self.children(node, stage, level);
        self.split.apart -= 1;
        self.restore_apart(saved);
    }

    /// What [`Self::apart_node`] puts back after its children, held on the
    /// heap so that the frame of the walk, which nests as deep as the tree,
    /// does not hold it.
    #[inline(never)]
    fn save_apart(&mut self) -> Box<(unit::Place, unit::Hidden)> {
        Box::new((self.split.dir_snapshot(), self.split.hidden_snapshot()))
    }

    #[inline(never)]
    #[allow(
        clippy::boxed_local,
        reason = "the box keeps the saved state off the frame of the walk that recurses"
    )]
    fn restore_apart(&mut self, saved: Box<(unit::Place, unit::Hidden)>) {
        let (outer, hidden) = *saved;
        self.split.restore_dir(outer);
        self.split.restore_hidden(hidden);
    }

    /// A redirected statement, with its redirects and the words they took
    /// at hand for its body (kept out of `node`, which the walk recurses
    /// through).
    fn statement(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let outer = self.redirected.take();
        let outer_lost = self.lost.take();
        self.redirected = self.redirects(node);
        self.lost = self.lost_words(node);
        // A statement's redirects are read in it: a write is placed at the
        // statement, and the commands it redirects hold it (see
        // `Split::hold_redirect`).
        self.split.enter_command(node.byte_range());
        // When a redirect may fail the shell does not run the body, so what
        // it gives a variable is not surely what the variable holds.
        let fails = self.redirects_may_fail(node);
        self.split.failing += usize::from(fails);
        self.redirected(node, stage, level);
        self.split.failing -= usize::from(fails);
        self.split.leave_command();
        self.redirected = outer;
        self.lost = outer_lost;
    }

    /// Whether a redirect of the statement `node` may fail, so that the shell
    /// does not run its body. Only three kinds are relied on not to: a close
    /// (`>&-`, `3<&-`), a here-document or a here-string, and a file redirect
    /// to `/dev/null`. Any other file may not exist or not be one the line
    /// may open, a copy of a descriptor (`>&2`, `3>&1`) may be of one that is
    /// closed (the line does not say which it closed or opened), and a word
    /// only known when it runs may be anything.
    fn redirects_may_fail(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let mut fails = false;
        // A command holds the redirects written before its name, and any the
        // grammar puts among its words, as children of its own.
        let mut redirects: Vec<Node<'_>> = node
            .children_by_field_name("redirect", &mut cursor)
            .collect();
        if node.kind() == "command" {
            redirects.extend(node.named_children(&mut cursor).filter(|child| {
                matches!(
                    child.kind(),
                    "file_redirect" | "heredoc_redirect" | "herestring_redirect"
                )
            }));
        }
        for redirect in redirects {
            fails |= self.redirect_may_fail(redirect);
            // The grammar holds the redirects that follow a here-document's
            // in it (`cat <<EOF > out`).
            let mut inner = redirect.walk();
            for held in redirect.children_by_field_name("redirect", &mut inner) {
                fails |= self.redirect_may_fail(held);
            }
        }
        fails
    }

    /// Whether the redirect `redirect` may fail (see
    /// [`Self::redirects_may_fail`]).
    fn redirect_may_fail(&self, redirect: Node<'_>) -> bool {
        // A descriptor the shell may not have to give (above 9, or a
        // `{name}` it picks) may fail to open.
        let numbered = redirect
            .child_by_field_name("descriptor")
            .is_none_or(|descriptor| {
                unit::text(&descriptor, self.source)
                    .parse::<u32>()
                    .is_ok_and(|number| number <= 9)
            });
        if !numbered {
            return true;
        }
        if redirect.kind() != "file_redirect" {
            return false;
        }
        let mut cursor = redirect.walk();
        let operator = redirect
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        // The close has no destination of its own.
        if matches!(operator, Some(">&-" | "<&-")) {
            return false;
        }
        let Some(destination) = redirect.child_by_field_name("destination") else {
            return true;
        };
        match operator {
            Some(">&" | "<&") => unit::text(&destination, self.source) != "-",
            Some(">" | ">>" | ">|" | "<" | "&>" | "&>>") => {
                self.arg(destination).known() != Some("/dev/null")
            }
            _ => true,
        }
    }

    /// The lone `-` words the grammar dropped before `redirect` (see
    /// [`dropped_dashes`]), none for most; `None` when other text stands
    /// before it.
    fn dashes(&self, redirect: Node<'_>) -> Option<&[Range<usize>]> {
        match self.gaps.get(&redirect.id()) {
            Some(gap) => gap.as_deref(),
            None => Some(&[]),
        }
    }

    /// Whether `redirect`, written with a number the shell takes for a word
    /// (`99999999999>x`, more than an `int` holds), or after text that is in
    /// no node of the tree and is no lone `-` (see [`dropped_dashes`]), cannot
    /// be read: the grammar reads such a number as the descriptor, though the
    /// shell reads it as a word of the command. Neither is put back as a word,
    /// the line is unreadable.
    fn unreadable_number(&self, redirect: Node<'_>) -> bool {
        redirect
            .child_by_field_name("descriptor")
            .is_some_and(|number| !is_descriptor(unit::text(&number, self.source)))
            || self.dashes(redirect).is_none()
    }

    /// A redirect that cannot be read (see [`Walker::unreadable_number`]), and words
    /// after the file of `redirect` that are no command's arguments (see
    /// [`Lost`]): the shell refuses the line (`{ ls; } > out rm -rf ~`), or
    /// reads it in a way the grammar does not show, so they cannot be read.
    fn lost_unread(&mut self, redirect: Node<'_>) {
        if self.unreadable_number(redirect) {
            self.split.problem(
                Rule::Unreadable,
                "has a redirect the grammar reads differently from the shell",
                Some(unit::text(&redirect, self.source)),
            );
            return;
        }
        if (!lost_in(redirect, self.source).is_empty()
            || !self.dashes(redirect).unwrap_or_default().is_empty())
            && !self
                .lost
                .as_ref()
                .is_some_and(|lost| lost.redirects.contains(&redirect.id()))
        {
            self.split.problem(
                Rule::Unreadable,
                "has words after a redirect that cannot be read",
                Some(unit::text(&redirect, self.source)),
            );
        }
    }

    /// Whether `node` is an `if` that surely runs its one body: its condition
    /// is the command `true` or `:` alone, no `elif` or `else` follows, no
    /// function of that name is defined to stand in for it, and no alias,
    /// `enable` or `disable` may have changed what the name stands for.
    fn always_taken(&self, node: Node<'_>) -> bool {
        if node.kind() != "if_statement" {
            return false;
        }
        let mut cursor = node.walk();
        let other = node
            .named_children(&mut cursor)
            .any(|child| matches!(child.kind(), "elif_clause" | "else_clause"));
        let mut conditions = node
            .children_by_field_name("condition", &mut cursor)
            .filter(Node::is_named);
        let (Some(condition), None) = (conditions.next(), conditions.next()) else {
            return false;
        };
        let name = unit::text(&condition, self.source).trim();
        !other
            && condition.kind() == "command"
            && matches!(name, "true" | ":")
            && !self.split.defines_function(name)
            && !self.split.renames_builtins()
    }

    /// Note a function definition before its body is read: its name, where
    /// the line is, and how many `cd`s were read (kept out of `node`, which
    /// the walk recurses through).
    fn function_start(&mut self, node: Node<'_>) -> Option<Box<Defining>> {
        let name = node
            .child_by_field_name("name")
            .filter(|_| node.kind() == "function_definition")?;
        let name = unit::text(&name, self.source);
        self.split.define_function(name);
        let opens = node
            .child_by_field_name("redirect")
            .is_some_and(|redirect| self.opens_by_folder(redirect));
        Some(Box::new(self.split.defining(name, opens)))
    }

    /// A call to a function whose body moves the line, or whose definition
    /// is redirected, opens its redirects from the folder the call is made
    /// in, which the walk works out from where the definition began.
    fn function_end(&mut self, start: Option<Box<Defining>>) {
        if let Some(start) = start {
            self.split.defined(*start);
        }
    }

    /// Whether `last`, the last argument of `command`, is the number written
    /// right against the redirect after the command (`0` in `exec 0<.env`):
    /// its descriptor, which the grammar reads apart.
    fn descriptor_of_redirect(&self, command: Node<'_>, last: Node<'_>) -> bool {
        if last.kind() != "number"
            || last.end_byte() != command.end_byte()
            || !is_descriptor(unit::text(&last, self.source))
        {
            return false;
        }
        let Some(statement) = command
            .parent()
            .filter(|parent| parent.kind() == "redirected_statement")
        else {
            return false;
        };
        let mut cursor = statement.walk();
        let found = statement
            .children_by_field_name("redirect", &mut cursor)
            .next()
            .is_some_and(|redirect| {
                redirect.kind() == "file_redirect"
                    && redirect.start_byte() == last.end_byte()
                    && redirect.child_by_field_name("descriptor").is_none()
            });
        found
    }

    /// Take off `nodes`, the arguments of `command`, the numbers written
    /// right against a redirect of the command that the grammar left them to
    /// (`0` in `bash 0<<< "cmd"`, `bash 0<<< "cmd" -s`): each is that
    /// redirect's descriptor, not an argument.
    fn drop_descriptors(&self, command: Node<'_>, nodes: &mut Vec<Node<'_>>) {
        if !nodes.iter().any(|arg| arg.kind() == "number") {
            return;
        }
        let mut cursor = command.walk();
        let mut starts: Vec<usize> = command
            .children_by_field_name("redirect", &mut cursor)
            .filter(|redirect| {
                matches!(
                    redirect.kind(),
                    "file_redirect" | "herestring_redirect" | "heredoc_redirect"
                ) && redirect.child_by_field_name("descriptor").is_none()
            })
            .map(|redirect| redirect.start_byte())
            .collect();
        starts.sort_unstable();
        nodes.retain(|arg| {
            arg.kind() != "number"
                || !is_descriptor(unit::text(arg, self.source))
                || starts.binary_search(&arg.end_byte()).is_err()
        });
    }

    /// Whether `redirect` opens a file that a relative name picks by the
    /// folder the shell is in.
    fn opens_by_folder(&self, redirect: Node<'_>) -> bool {
        let mut cursor = redirect.walk();
        let nodes: Vec<Node<'_>> = if redirect.kind() == "heredoc_redirect" {
            redirect.named_children(&mut cursor).collect()
        } else {
            vec![redirect]
        };
        nodes.into_iter().any(|node| {
            let mut cursor = node.walk();
            let operator = node
                .children(&mut cursor)
                .find(|child| !child.is_named())
                .map(|child| unit::text(&child, self.source));
            let Some((Arg::Known(target), _)) = self.file_redirect(node) else {
                return false;
            };
            // `2>&1` and `>&-` name a descriptor, not a file.
            let descriptor = target == "-" || target.chars().all(|c| c.is_ascii_digit());
            !target.starts_with(['/', '~'])
                && match operator {
                    Some("<" | ">" | ">>" | "&>" | "&>>" | ">|" | "<>") => true,
                    Some(">&" | "&>&") => !descriptor,
                    _ => false,
                }
        })
    }

    /// The parts of a function definition: the redirect on it is opened at
    /// each call, from the folder the call is made in, which the walk takes
    /// to be the one the line is in where it is defined (`from`).
    fn function_children(
        &mut self,
        node: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        from: &OpensFrom,
    ) {
        let mut cursor = node.walk();
        let all: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in all.iter().enumerate() {
            if !child.is_named() {
                continue;
            }
            if matches!(child.kind(), "file_redirect" | "heredoc_redirect") {
                self.split.definition_redirects();
            }
            match child.kind() {
                "file_redirect" => self.walk_redirect_from(*child, stage, level, from.clone()),
                "heredoc_redirect" => self.walk_heredoc(*child, stage, level, Some(from.clone())),
                _ => {
                    let background = all.get(at + 1).is_some_and(|next| next.kind() == "&");
                    self.walk_in(*child, stage, level + 1, background);
                }
            }
        }
    }

    /// The stages of `node`, numbered from `first` in `pipeline`, and the
    /// number after the last. A child that is itself a pipeline (the grammar
    /// nests the rest of a pipeline that follows a here-document) is part of
    /// the same pipeline, its stages numbered on from the ones before it.
    fn pipeline_in(
        &mut self,
        node: Node<'_>,
        pipeline: usize,
        first: usize,
        level: usize,
    ) -> usize {
        if level + self.split.base > unit::MAX_TREE_DEPTH {
            self.split
                .problem(Rule::Unreadable, "nests too deeply to read", None);
            return first;
        }
        let mut next = first;
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "pipeline" {
                next = self.pipeline_in(child, pipeline, next, level + 1);
            } else {
                let stage = Stage {
                    pipeline,
                    index: next,
                };
                // `a && b 2>&1 | c`: only `b` is in the pipeline.
                if next == 0 {
                    if let Some(list) = redirected_list(child) {
                        let outer = self.split.parents.get(&pipeline).copied();
                        self.unstaged = Some((list.id(), outer));
                    }
                }
                // A stage runs in a subshell of its own.
                self.split.apart += 1;
                self.walk(child, Some(stage), level + 1);
                self.split.apart -= 1;
                self.unstaged = None;
                next += 1;
            }
        }
        next
    }

    /// A `for` over words written out (no expansion in the list), whose body
    /// does not set the variable and defines no function: `effect` and the
    /// rule about reading a key read each body unit and each `<` redirect in
    /// it with every word in place of the variable.
    fn bind_loop(&mut self, node: Node<'_>, start: (usize, usize)) {
        let (Some(variable), Some(body)) = (
            node.child_by_field_name("variable"),
            node.child_by_field_name("body"),
        ) else {
            return;
        };
        let mut cursor = node.walk();
        let words: Vec<Arg> = node
            .children_by_field_name("value", &mut cursor)
            .map(|word| self.arg(word))
            .collect();
        if words.is_empty() || words.iter().any(|word| word.known().is_none()) {
            return;
        }
        let name = unit::text(&variable, self.source);
        if reassigns(body, name, self.source) {
            return;
        }
        let words = words
            .iter()
            .filter_map(Arg::known)
            .map(str::to_string)
            .collect();
        self.split.bind(name, words, start);
    }

    /// The children of a `for`, as [`Self::children`] walks them; the loop's
    /// variable is then set from what runs in its words and from the
    /// variables they name, as `k=$(cat f)` is (`for k in $(cat f)`).
    fn loop_children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let first = self.split.units.len();
        let mut cursor = node.walk();
        let values: Vec<Node<'_>> = node.children_by_field_name("value", &mut cursor).collect();
        let last = values.last().map(Node::id);
        let mut end = first;
        let all: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in all.iter().enumerate() {
            if child.is_named() {
                let background = all.get(at + 1).is_some_and(|next| next.kind() == "&");
                self.walk_in(*child, stage, level + 1, background);
            }
            if Some(child.id()) == last {
                end = self.split.units.len();
            }
        }
        if let Some(variable) = node.child_by_field_name("variable") {
            let text: Vec<&str> = values
                .iter()
                .map(|value| unit::text(value, self.source))
                .collect();
            let name = unit::text(&variable, self.source);
            self.split.assign(name, first..end, &text.join(" "));
        }
    }

    fn children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let all: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in all.iter().enumerate() {
            if child.is_named() {
                let background = all.get(at + 1).is_some_and(|next| next.kind() == "&");
                self.walk_in(*child, stage, level + 1, background);
            }
        }
    }
}

/// The switch a word `//name` (no other separator) is to a Windows program
/// that Git Bash or MSYS2 starts: `/name`. `None` for any other word, a
/// share (`//server/share`) among them.
pub(crate) fn msys_switch(text: &str) -> Option<String> {
    let name = text.strip_prefix("//")?;
    if name.contains(['/', '\\']) {
        return None;
    }
    let switch = name.split(':').next().unwrap_or(name);
    (!switch.is_empty()
        && switch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '?' | '-' | '+')))
    .then(|| format!("/{name}"))
}

/// The path a word `//C:/x` or `//./C:/x` is, on a Windows machine: Git Bash
/// and MSYS2 open and hand it on as the drive's `C:/x`. `None` for any other
/// word.
fn msys_drive(text: &str) -> Option<String> {
    let path = text
        .strip_prefix("//")
        .or_else(|| text.strip_prefix("\\\\"))?;
    let path = path
        .strip_prefix("./")
        .or_else(|| path.strip_prefix(".\\"))
        .unwrap_or(path);
    let mut chars = path.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':') && path[2..].starts_with(['/', '\\']))
        .then(|| format!("{letter}:{}", &path[2..]))
}

#[cfg(test)]
mod tests {
    use super::msys_switch;

    #[test]
    fn a_word_is_a_switch_only_when_a_name_follows_the_slashes() {
        assert_eq!(msys_switch("//F").as_deref(), Some("/F"));
        assert_eq!(msys_switch("//out:name").as_deref(), Some("/out:name"));
        // A share, and a drive path, are paths.
        assert_eq!(msys_switch("//server/share"), None);
        assert_eq!(msys_switch("//C:/Users/me"), None);
        assert_eq!(msys_switch("//C:\\Users\\me"), None);
        assert_eq!(msys_switch("/F"), None);
        assert_eq!(msys_switch("//"), None);
    }

    #[test]
    fn a_word_with_a_drive_after_the_slashes_is_the_drive_path() {
        use super::msys_drive;
        assert_eq!(msys_drive("//C:/Users/me").as_deref(), Some("C:/Users/me"));
        assert_eq!(
            msys_drive("//./C:/Users/me").as_deref(),
            Some("C:/Users/me")
        );
        assert_eq!(msys_drive("//./C:"), None);
        assert_eq!(
            msys_drive("\\\\.\\C:\\Users\\me").as_deref(),
            Some("C:\\Users\\me")
        );
        assert_eq!(msys_drive("//?/C:/x"), None);
        assert_eq!(msys_drive("//d:\\x").as_deref(), Some("d:\\x"));
        assert_eq!(msys_drive("//C:"), None);
        assert_eq!(msys_drive("//server/share"), None);
        assert_eq!(msys_drive("//1:/x"), None);
        assert_eq!(msys_drive("/C:/x"), None);
    }
}
