//! Splitting a POSIX shell line (`sh`, `bash`, `zsh`) with tree-sitter-bash.

use std::ops::Range;

use tree_sitter::Node;

use milo_guards_core::reasons::TOO_DEEP;

use crate::unit::{self, Arg, Defining, OpensFrom, RepeatBody, Split, Stage, WordSpan};
use crate::Rule;

use self::assignments::{
    assigned_names, bare_word, environment, printf_value, printf_variable, reassigns, CHAINS,
    STATEMENTS,
};
use self::grammar_cuts::dropped_dashes;
use self::line_continuations::{join_continuations, Joined};
use self::lists::redirected_list;
use self::redirects::{Lost, Redirected};

mod arguments;
mod assignments;
mod chains;
mod command;
mod command_scope;
mod compound;
mod declarations;
mod exports;
mod failing_redirects;
mod fork_bomb;
mod grammar_cuts;
mod line_continuations;
mod lists;
mod node_kinds;
mod redirected_statement;
mod redirects;
mod values;
mod words;

pub(crate) fn split(split: &mut Split, text: &str, depth: usize) {
    let joined = join_continuations(text, split.is_locating());
    let edits = if split.is_locating() {
        joined.edits(text)
    } else {
        Vec::new()
    };
    split.begin_located_text(text, &[(&joined.text, edits)]);
    read_joined(split, &joined, depth);
    split.end_located_text();
}

/// Reads `joined`, a line with its backslash-newlines joined, into `split`.
fn read_joined(split: &mut Split, joined: &Joined, depth: usize) {
    let Some(tree) = parse_joined(split, joined, depth) else {
        return;
    };
    let Joined { text, marks, .. } = joined;
    let text = text.as_str();
    let mut walker = PosixWalker::new(text, marks, depth, split);
    // One walk of the tree finds the variables the line sets and the values
    // it gives them.
    let assigned = assigned_names(tree.root_node(), text, |node| walker.note_value(node));
    walker.noted();
    walker.split.note_declares_unread(assigned.unread);
    for name in assigned.names {
        walker.split.reassign(&name);
    }
    for name in assigned.looped {
        walker.split.note_loop_variable(&name);
    }
    if walker.split.is_read_for_effect() {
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
    walker.split.note_last_read(walker.last_command.clone());
}

/// Returns the tree of the `joined` line, read `depth` shells deep.
///
/// The line has its backslash-newlines joined. What [`Joined`] says of its
/// here-documents and quotes is reported as a problem.
fn parse_joined(split: &mut Split, joined: &Joined, depth: usize) -> Option<tree_sitter::Tree> {
    let Joined {
        text, near, open, ..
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
    let tree = unit::parse(split, text, &language, unit::Recovery::Counted)?;
    split.note_grammar(depth, &tree);
    split.located_text_read(!tree.root_node().has_error());
    // The grammar may read quotes that never close, and then says so. If it
    // does not, the scan above has misread the text. Then what follows its
    // stopping place was not joined.
    if open && !tree.root_node().has_error() {
        split.problem(
            Rule::Unreadable,
            "has quotes or a substitution that never close",
            None,
        );
    }
    Some(tree)
}

/// What stands for a program's input when a downloading process substitution
/// gives it.
///
/// An example is `python3 < <(curl -s https://x)`. An interpreter that reads
/// such input as code runs what it downloads.
pub(crate) const DOWNLOADED_INPUT: &str = "<downloaded input>";

struct PosixWalker<'a> {
    source: &'a str,
    /// Where `source` had a `(D)` glob qualifier taken out (see
    /// [`join_continuations`]).
    marks: &'a [usize],
    depth: usize,
    split: &'a mut Split,
    /// The redirects of the statement being walked, for its body command.
    redirected: Option<Redirected>,
    /// The words the grammar took for more redirect files of the walked
    /// statement.
    ///
    /// They belong to the command they are arguments of.
    lost: Option<Lost>,
    /// The units of the command walked last, not what its arguments run.
    ///
    /// Read right after a statement's body, it is the body's last command.
    last_command: Range<usize>,
    /// The lists whose last command a redirect on a statement is opened
    /// before.
    ///
    /// They are the node ids of the lists along the last command of its body.
    /// The walk notes where the line is just before that last command.
    tail_of: Vec<usize>,
    /// Where the line is, and how many `cd`s were read, before a list's last
    /// command.
    ///
    /// The list is the one in `tail_of` that was walked last.
    tail: Option<Tail>,
    /// The list the grammar holds as a pipeline's first stage.
    ///
    /// The grammar does so when a redirect is on the list's last command.
    ///
    /// The grammar reads `a && b 2>&1 | c` as `(a && b 2>&1) | c`. The shell
    /// reads `a && (b 2>&1 | c)`. The list is kept by its node id, with the
    /// stage the pipeline itself is in. Only its last command is in the
    /// pipeline, and the ones before it run where the pipeline does.
    unstaged: Option<(usize, Option<Stage>)>,
    /// The values each node of the tree gives variables, by node id.
    ///
    /// The walk reads them where the node runs (see [`values`]).
    sets: std::collections::HashMap<usize, Vec<(String, crate::variable_values::VariableValue)>>,
    /// The functions the line defines, as the tree is read before the walk.
    functions: std::collections::HashSet<String>,
    /// The assignments in `(( ))` of each whole chain, by node id.
    ///
    /// Each comes with whether the chain gives `GLOBIGNORE` a value (see
    /// [`PosixWalker::assigns_in_chain`]).
    chained: std::collections::HashMap<usize, bool>,
    /// Whether each list down a chain's left side holds a negated command.
    ///
    /// It is kept by node id (see [`PosixWalker::negates`]).
    negations: std::collections::HashMap<usize, bool>,
    /// Whether each expression passed on the way up from an operand is in
    /// arithmetic.
    ///
    /// It is kept by node id (see [`PosixWalker::in_arithmetic`]).
    arithmetic: std::collections::HashMap<usize, bool>,
    /// The chain of `&&`, `||` and `|` being walked.
    ///
    /// It is kept by the node id of its outermost list, pipeline, negation or
    /// redirected statement. That is where a short zsh `repeat` in it ends
    /// (see [`unit::Split::end_repeats`]).
    chain: Option<usize>,
    /// The chains set aside while the walk reads a node with statements of
    /// its own.
    ///
    /// Such a node is a group, a loop, a substitution or a word. The chains
    /// are kept by that node's id. What it holds is in no chain of the
    /// line's.
    contexts: Vec<(usize, Option<usize>)>,
    /// Whether a zsh `repeat N` with nothing after its count was read last.
    ///
    /// Then the next statement is its body (see [`PosixWalker::repeat_body`]).
    awaiting: bool,
    /// The word kept for the file of each redirect read.
    ///
    /// It is kept by the node id of the redirect's destination, when the line
    /// is read for its ranges.
    files: std::collections::HashMap<usize, usize>,
    /// The folders the shell opens each numbered-descriptor redirect's file
    /// from.
    ///
    /// A numbered descriptor is like `3< f`. They are kept by the node id of
    /// the redirect.
    opened: std::collections::HashMap<usize, Vec<unit::Dir>>,
    /// The lone `-` words the grammar dropped before each redirect, by node
    /// id.
    ///
    /// It is `None` for one with other text in front of it (see
    /// [`dropped_dashes`]). They are found once, before the walk.
    gaps: std::collections::HashMap<usize, Option<Vec<Range<usize>>>>,
    /// The body of the redirected statement last entered, and its redirects'
    /// ranges.
    ///
    /// The body is kept by node id.
    statement_redirects: Option<(usize, Vec<Range<usize>>)>,
    /// Which counters the line names only where it reads them.
    ///
    /// A counter is `$RANDOM` and the like. This is worked out once, when the
    /// first is asked about (see [`PosixWalker::only_read`]).
    counters: std::cell::OnceCell<[bool; values::COUNTERS.len()]>,
}

impl<'a> PosixWalker<'a> {
    /// Returns a walker of `source`, a line read at `depth`, into `split`.
    fn new(source: &'a str, marks: &'a [usize], depth: usize, split: &'a mut Split) -> Self {
        PosixWalker {
            source,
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
        }
    }
}

/// The state just before the last command of a list.
///
/// A redirect on a list that ends in a group, a loop, a branch or a
/// subshell is opened by the shell after the commands before it ran. So it
/// opens from where they left the line.
/// Whether a statement runs in this shell or in the background.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    /// It runs in this shell, so its changes reach the rest of the line.
    Foreground,
    /// It is followed by `&`, so it runs in the background.
    ///
    /// It runs in a subshell, so a change it makes is not certain to reach the
    /// rest of the line.
    Background,
}

impl Job {
    /// Returns the job of the statement at `at` among the children `all`.
    fn at(all: &[Node<'_>], at: usize) -> Self {
        if all
            .get(at + 1)
            .is_some_and(|next| next.kind() == node_kinds::AMPERSAND)
        {
            Self::Background
        } else {
            Self::Foreground
        }
    }

    /// Returns how many branches the job opens: one when it runs in the background.
    fn branches(self) -> usize {
        usize::from(self == Self::Background)
    }
}

struct Tail {
    here: OpensFrom,
    /// Where the line is then, for a last command that does not move it.
    now: OpensFrom,
    moved: usize,
    moves: usize,
    first: usize,
}

/// Whether a comment of the tree of `text` starts right after an escaped blank.
///
/// The blank is a `\` and a space, tab, vertical tab or form feed, whose
/// backslash is not itself escaped. It never ends a word of the shell. But
/// the grammar takes it for whitespace, and the `#` for a comment, wherever
/// the word is. One pass over the nodes, whatever they are.
fn comment_after_escaped_blank(root: Node<'_>, text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut cursor = root.walk();
    loop {
        let node = cursor.node();
        if node.kind() == node_kinds::COMMENT {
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

/// Returns how many bare `{` of `text` are not closed by a bare `}`.
///
/// The count is negative when there are more `}` than `{`. The quotes and
/// escapes are read as the shell reads them.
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

/// Whether the gap the grammar leaves between two nodes holds an escaped blank.
///
/// An escaped blank is `\` and a space, tab, vertical tab or form feed. The
/// grammar drops one from the middle of a word. So the one word the line
/// writes is two nodes. A line continuation (`\` and a newline) is no blank.
fn gap_has_escaped_blank(gap: &str) -> bool {
    gap.as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'\\' && matches!(pair[1], b' ' | b'\t' | 0x0b | 0x0c))
}

impl PosixWalker<'_> {
    /// Keeps the word at `range`, read as `arg`, for the ranges of findings.
    ///
    /// The ranges are those of the line's findings (see [`crate::located`]).
    fn spot(&mut self, range: Range<usize>, arg: &Arg, span: WordSpan) -> Option<usize> {
        if self.split.is_locating() {
            let end = range.end;
            let whole = span == WordSpan::Whole;
            let spot = self.split.keep_word_spot(self.source, range, arg, whole);
            // A `(D)` taken out after the word is the word's.
            if self.marks.contains(&end) {
                self.split.stretch_spot_past_cut(spot, end);
            }
            spot
        } else {
            None
        }
    }

    /// Whether `node` is, or ends with, a word with a `(D)` glob qualifier.
    ///
    /// Such a word's wildcards can match a leading dot.
    fn qualified(&self, node: Node<'_>) -> bool {
        self.marks
            .iter()
            .any(|mark| (node.start_byte()..=node.end_byte()).contains(mark))
    }

    fn walk(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.walk_in(node, stage, level, Job::Foreground);
    }

    /// Walks `node`, run as `job` says.
    fn walk_in(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize, job: Job) {
        if !self.enter(node, level, job) {
            return;
        }
        if node.kind() == node_kinds::REDIRECTED_STATEMENT {
            self.statement_redirects = node
                .child_by_field_name("body")
                .map(|body| (body.id(), Self::redirect_ranges(node)));
        }
        if matches!(
            node.kind(),
            node_kinds::REDIRECTED_STATEMENT
                | node_kinds::VARIABLE_ASSIGNMENT
                | node_kinds::ARRAY
                | node_kinds::UNSET_COMMAND
                | node_kinds::CASE_ITEM
                | node_kinds::TEST_COMMAND
                | node_kinds::EXPANSION
        ) && self.cut_named(node)
        {
            self.split.read_as_two(Some(node.kind()));
        }
        let above = self.split.enter_tree_level(level);
        self.node(node, stage, level);
        self.split.back_to_tree_level(above);
        self.leave(node, job);
    }

    /// Checks `node` at `level` before the walk reads it.
    ///
    /// The answer is `false` when the walk is not to read it, being too deep,
    /// or read here whole. This is kept out of `node`, which the walk recurses
    /// through, and whose frame is the deepest nesting's.
    #[inline(never)]
    fn enter(&mut self, node: Node<'_>, level: usize, job: Job) -> bool {
        if self.split.too_deep_at(level) {
            self.split.problem(Rule::Unreadable, TOO_DEEP, None);
            return false;
        }
        if self.reads_again(node) {
            return false;
        }
        self.split.enter_branches(job.branches());
        if STATEMENTS.contains(&node.kind()) {
            self.split.note_statement();
            if std::mem::take(&mut self.awaiting) {
                self.repeat_body(node);
            }
        }
        if CHAINS.contains(&node.kind()) {
            self.chain.get_or_insert(node.id());
        } else if node.kind() != node_kinds::COMMAND && self.chain.is_some() {
            self.contexts.push((node.id(), self.chain.take()));
        }
        true
    }

    /// Begins the body of a zsh `repeat N` that stood alone, at `node`.
    ///
    /// `node` is the statement after it, which zsh reads past the separators
    /// (`repeat 3; do …; done`, `repeat 3` and a group or a command on the
    /// next line). The body is:
    /// - a group that starts the statement;
    /// - the list up to a `done`, when a `do` starts it;
    /// - anything else whole, as zsh's `repeat N` and a sublist.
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
        if first.kind() == node_kinds::COMPOUND_STATEMENT {
            let at = self.split.begin_repeat(RepeatBody::Group);
            self.split.repeat_until(at, Some(first.id()));
        } else if first.kind() == node_kinds::COMMAND
            && first
                .child_by_field_name("name")
                .is_some_and(|name| bare_word(name, self.source, "do"))
        {
            let at = self.split.begin_repeat(RepeatBody::Do);
            self.split.repeat_until(at, None);
            self.split.expect_do();
        } else {
            let at = self.split.begin_repeat(RepeatBody::Short);
            self.split.repeat_until(at, Some(node.id()));
        }
    }

    /// Finishes a node the walk read, which [`PosixWalker::enter`] let it read.
    #[inline(never)]
    fn leave(&mut self, node: Node<'_>, job: Job) {
        if self.contexts.last().is_some_and(|(id, _)| *id == node.id()) {
            if let Some((_, chain)) = self.contexts.pop() {
                self.chain = chain;
            }
        } else if self.chain == Some(node.id()) {
            self.chain = None;
        }
        self.split.left(node.id(), self.chain);
        // `! cd s && rm -rf ../x` runs `rm` when the `cd` failed.
        if node.kind() == node_kinds::NEGATED_COMMAND {
            self.split.note_statement();
        }
        self.split.leave_branches(job.branches());
    }

    fn node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        match node.kind() {
            // The assignments in front of a command are that command's, which
            // `command` reads; what they hold is still walked.
            node_kinds::COMMAND => self.command_node(node, stage, level),
            // `cmd < f`, `cmd > f`, `cmd <<EOF`.
            // The redirects of a command are for its input too: a
            // here-document it reads its code from.
            node_kinds::REDIRECTED_STATEMENT => self.statement(node, stage, level),
            // `GLOBIGNORE=x` on a line of its own, or after `export`: the
            // shell has it from here on.
            node_kinds::VARIABLE_ASSIGNMENT => {
                self.split.note_assignment();
                self.assignment(node);
                self.assigned(node, level);
            }
            // The right side of `&&` and `||` may not run.
            node_kinds::LIST => self.list(node, stage, level),
            // `unset GLOBIGNORE` turns bash's option off as `shopt -u` does;
            // `unset -f GLOBIGNORE` removes a function, not the variable.
            node_kinds::UNSET_COMMAND => self.unset_node(node, stage, level),
            // `export "GLOBIGNORE=x"`, `declare 'GLOBIGNORE=x'`: a quoted
            // assignment is a string, not an assignment node.
            node_kinds::DECLARATION_COMMAND => self.declaration_node(node, stage, level),
            // `(( GLOBIGNORE=1 ))`
            node_kinds::BINARY_EXPRESSION => self.binary_node(node, stage, level),
            // `: ${GLOBIGNORE:=x}`: the expansion sets it.
            node_kinds::EXPANSION => self.expansion_node(node, stage, level),
            // `(( GLOBIGNORE++ ))`, `(( --GLOBIGNORE ))`: an empty variable
            // becomes 1 or -1.
            node_kinds::POSTFIX_EXPRESSION | node_kinds::UNARY_EXPRESSION => {
                self.counted_node(node, stage, level);
            }
            // What may not run, may run more than once, or runs when the
            // line calls it. A function body or a loop may run after the
            // line has turned the option on, which the walk's end settles.
            node_kinds::IF_STATEMENT
            | node_kinds::CASE_STATEMENT
            | node_kinds::WHILE_STATEMENT
            | node_kinds::FOR_STATEMENT
            | node_kinds::C_STYLE_FOR_STATEMENT
            | node_kinds::FUNCTION_DEFINITION => self.compound_node(node, stage, level),
            node_kinds::PIPELINE => {
                let pipeline = self.split.new_pipeline(stage);
                self.pipeline_in(node, pipeline, 0, level);
            }
            node_kinds::FILE_REDIRECT => {
                self.lost_unread(node);
                self.redirect(node);
                self.children(node, None, level);
            }
            node_kinds::HERESTRING_REDIRECT => {
                self.lost_unread(node);
                self.children(node, stage, level);
            }
            // The grammar reads `$(…)` in a here-document's body but not a
            // backtick substitution, which the shell runs when the delimiter
            // is not quoted: `heredoc_backticks` reads those as code.
            node_kinds::HEREDOC_REDIRECT => self.walk_heredoc(node, stage, level, None),
            // `[[ 'a[$(cmd)]' -eq 0 ]]`: the shell evaluates an arithmetic
            // operand, subscript and all, so a quoted `$(…)` runs.
            node_kinds::TEST_COMMAND => self.test_node(node, stage, level),
            // A subshell's `cd` does not move the rest of the line.
            node_kinds::SUBSHELL
            | node_kinds::COMMAND_SUBSTITUTION
            | node_kinds::PROCESS_SUBSTITUTION => {
                self.apart_node(node, stage, level);
            }
            _ => self.children(node, stage, level),
        }
    }

    /// Walks a redirected statement, with its redirects and the words they took.
    ///
    /// Those words are at hand for its body. This is kept out of `node`, which
    /// the walk recurses through.
    fn statement(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let outer = self.redirected.take();
        let outer_lost = self.lost.take();
        self.redirected = self.redirects(node);
        self.lost = self.lost_words(node);
        // A statement's redirects are read in it: a write is placed at the
        // statement, and the commands it redirects hold it (see
        // `Split::hold_redirect`).
        self.split.enter_located_command(node.byte_range());
        // When a redirect may fail the shell does not run the body, so what
        // it gives a variable is not surely what the variable holds.
        let fails = self.redirects_may_fail(node);
        self.with_failing(usize::from(fails), |walker| {
            walker.redirected(node, stage, level);
        });
        self.split.leave_located_command();
        self.redirected = outer;
        self.lost = outer_lost;
    }

    /// Notes a function definition before its body is read.
    ///
    /// The note holds its name, where the line is, and how many `cd`s were
    /// read. This is kept out of `node`, which the walk recurses through.
    fn function_start(&mut self, node: Node<'_>) -> Option<Box<Defining>> {
        let name = node
            .child_by_field_name("name")
            .filter(|_| node.kind() == node_kinds::FUNCTION_DEFINITION)?;
        let name = unit::text(&name, self.source);
        self.split.define_function(name);
        let opens = node
            .child_by_field_name("redirect")
            .is_some_and(|redirect| self.opens_by_folder(redirect));
        Some(Box::new(self.split.defining(name, opens)))
    }

    /// Notes that a call to some functions opens its redirects from the call's
    /// folder.
    ///
    /// Such a function's body moves the line, or its definition is redirected.
    ///
    /// The walk works out that folder from where the definition began.
    fn function_end(&mut self, start: Option<Box<Defining>>) {
        if let Some(start) = start {
            self.split.defined(*start);
        }
    }

    /// Walks the parts of a function definition.
    ///
    /// The redirect on it is opened at each call, from the folder the call is
    /// made in. The walk takes that to be the folder the line is in where it
    /// is defined (`from`).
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
            if matches!(
                child.kind(),
                node_kinds::FILE_REDIRECT | node_kinds::HEREDOC_REDIRECT
            ) {
                self.split.definition_redirects();
            }
            match child.kind() {
                node_kinds::FILE_REDIRECT => {
                    self.walk_redirect_from(*child, stage, level, from.clone());
                }
                node_kinds::HEREDOC_REDIRECT => {
                    self.walk_heredoc(*child, stage, level, Some(from.clone()));
                }
                _ => {
                    self.walk_in(*child, stage, level + 1, Job::at(&all, at));
                }
            }
        }
    }

    /// Walks the stages of `node`, numbered from `first` in `pipeline`.
    ///
    /// The answer is the number after the last stage.
    ///
    /// A child may itself be a pipeline: the grammar nests the rest of a
    /// pipeline that follows a here-document. That child is part of the same
    /// pipeline, its stages numbered on from the ones before it.
    fn pipeline_in(
        &mut self,
        node: Node<'_>,
        pipeline: usize,
        first: usize,
        level: usize,
    ) -> usize {
        if self.split.too_deep_at(level) {
            self.split.problem(Rule::Unreadable, TOO_DEEP, None);
            return first;
        }
        let mut next = first;
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == node_kinds::PIPELINE {
                next = self.pipeline_in(child, pipeline, next, level + 1);
            } else {
                let stage = Stage {
                    pipeline,
                    index: next,
                };
                // `a && b 2>&1 | c`: only `b` is in the pipeline.
                if next == 0 {
                    if let Some(list) = redirected_list(child) {
                        let outer = self.split.pipeline_parent(pipeline);
                        self.unstaged = Some((list.id(), outer));
                    }
                }
                // A stage runs in a subshell of its own.
                self.split.enter_subshells(1);
                self.walk(child, Some(stage), level + 1);
                self.split.leave_subshells(1);
                self.unstaged = None;
                next += 1;
            }
        }
        next
    }

    /// Binds a `for` over words written out, with no expansion in the list.
    ///
    /// Its body must not set the variable or define a function. The function
    /// `effect` and the rule about reading a key read each body unit and each
    /// `<` redirect in it, with every word in place of the variable.
    fn bind_loop(&mut self, node: Node<'_>, start: unit::LoopStart) {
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

    /// Walks the children of a `for`, as [`Self::children`] walks them.
    ///
    /// The loop's variable is then set from what runs in its words, and from
    /// the variables they name. So `for k in $(cat f)` sets it as
    /// `k=$(cat f)` does.
    fn loop_children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let first = self.split.next_unit();
        let mut cursor = node.walk();
        let values: Vec<Node<'_>> = node.children_by_field_name("value", &mut cursor).collect();
        let last = values.last().map(Node::id);
        let mut end = first;
        let all: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in all.iter().enumerate() {
            if child.is_named() {
                self.walk_in(*child, stage, level + 1, Job::at(&all, at));
            }
            if Some(child.id()) == last {
                end = self.split.next_unit();
            }
        }
        if let Some(variable) = node.child_by_field_name("variable") {
            let text: Vec<&str> = values
                .iter()
                .map(|value| unit::text(value, self.source))
                .collect();
            let name = unit::text(&variable, self.source);
            self.split.assign_from(name, first..end, &text.join(" "));
        }
    }

    fn children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let all: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in all.iter().enumerate() {
            if child.is_named() {
                self.walk_in(*child, stage, level + 1, Job::at(&all, at));
            }
        }
    }
}

/// Returns the switch a word `//name` is to a Windows program Git Bash starts.
///
/// The word has no other separator, and the switch is `/name`. MSYS2 does the
/// same as Git Bash. The answer is `None` for any other word, a share
/// (`//server/share`) among them.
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

/// Returns the path a word `//C:/x` or `//./C:/x` is, on a Windows machine.
///
/// Git Bash and MSYS2 open it and hand it on as the drive's `C:/x`. The answer
/// is `None` for any other word.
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
