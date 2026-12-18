//! Splitting a PowerShell line with tree-sitter-powershell, PowerShell's
//! aliases, and how a cmdlet's parameters are read.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use tree_sitter::Node;

mod aliases;
mod blocks;
mod command_readings;
mod commands;
mod defaults;
mod dotnet;
mod elements;
mod jobs;
mod listings;
mod locations;
mod lookalike_chars;
pub(crate) mod native;
mod node_kinds;
mod numbers;
mod operators;
mod own_definitions;
mod params;
mod quoting;
mod redirects;
mod session;
mod set_variables;
mod variables;
mod verbs;
mod words;

use milo_guards_core::reasons::TOO_DEEP;

use self::dotnet::dotnet_rule;
pub(crate) use self::locations::{location_binds, made_drive, names_location, LOCATION};
pub(crate) use self::params::{
    Param, Params, CLEAR_CONTENT, EXPORT_CLIXML, EXPORT_CSV, FOREACH_OBJECT, NEW_ITEM, OUT_FILE,
    SET_ACL, SET_CONTENT, TEE_OBJECT,
};
use self::quoting::{quoted_arguments, variable_paths};
use self::redirects::Redirects;
pub(crate) use self::verbs::is_cmdlet;
pub(crate) use self::words::bare_path;
use self::words::unescape;

pub(crate) use aliases::Aliases;
pub(crate) use defaults::Defaults;

use crate::finding_message::Message;
use crate::unit::{self, ActionCopied, Arg, Split, Stage, StartRead, Unit, WordSpan};
use crate::{Rule, Shell};

use self::operators::refused_input;
use self::set_variables::{named_variables, sets_by_name, GET_VARIABLE_VALUES};
pub(crate) use self::set_variables::{variable_name, variables, variables_set};

pub(crate) fn split(split: &mut Split, text: &str, depth: usize) {
    let language = tree_sitter_powershell::LANGUAGE.into();
    // A space, quote or dash PowerShell reads as an ASCII one is written as
    // that one, which is all the grammar knows.
    let ascii = lookalike_chars::ascii(text);
    // A number's letters in any case (`1MB`), which the grammar reads only
    // in lower case.
    let lowered = numbers::lower(ascii.as_ref());
    let original = text;
    let text = lowered.as_ref();
    let Some(first) = unit::parse_unreported(split, text, &language, unit::Recovery::Counted)
    else {
        return;
    };
    // The first reading is the one that decides. A line read again with its
    // variable paths quoted stays unreadable. That is not so when that
    // reading is whole and every word it quoted is a command's argument.
    let first_kept = split.note_grammar(depth, &first);
    // Where the quotes put around a variable that is a path are.
    let mut quoted = Vec::new();
    // A line the grammar cannot read stays unreadable, whatever else is found
    // in it. It may hold a word that is a variable and a path
    // (`$HOME\.ssh\id_rsa`), which the grammar fails on. Then it is also read
    // again with those words quoted, so the rules see the paths.
    let fixed;
    let (text, tree) = if first.root_node().has_error() {
        if let Cow::Owned(rewritten) = variable_paths(text, Some(&mut quoted)) {
            fixed = rewritten;
            let Some(again) =
                unit::parse_unreported(split, &fixed, &language, unit::Recovery::Counted)
            else {
                return;
            };
            if again.root_node().has_error() || !quoted_arguments(&again, &quoted) {
                unit::not_read_in_full(split);
            } else if first_kept {
                split.note_quoted();
            }
            (fixed.as_str(), again)
        } else {
            unit::not_read_in_full(split);
            (text, first)
        }
    } else {
        (text, first)
    };
    if split.is_locating() {
        begin_placing(split, [original, lowered.as_ref(), text], &quoted, &tree);
    }
    walk(split, text, &tree, depth);
    split.end_located_text();
}

/// Begins placing the findings of a line in the text it was written as.
///
/// The `texts` are the line as written, with its numbers lowered, and as
/// read: with quotes put in at `quoted` when it was read again with them.
/// The `tree` says whether the grammar parsed it with no error.
fn begin_placing(split: &mut Split, texts: [&str; 3], quoted: &[usize], tree: &tree_sitter::Tree) {
    let [original, lowered, text] = texts;
    // The quotes are put in only when the line is read again with them.
    let quotes = if std::ptr::eq(text, lowered) {
        Vec::new()
    } else {
        crate::located::verified(lowered, text, inserted(quoted))
    };
    let spelled = crate::located::diffed(original, lowered);
    let steps = [
        (
            lowered,
            crate::located::verified(original, lowered, spelled),
        ),
        (text, quotes),
    ];
    split.begin_located_text(original, &steps);
    split.located_text_read(!tree.root_node().has_error());
}

/// Returns the edits that put a quote at each of `quoted`.
///
/// The places in `quoted` are those in the text after the edits.
fn inserted(quoted: &[usize]) -> Vec<crate::located::Edit> {
    quoted
        .iter()
        .enumerate()
        .map(|(before, at)| crate::located::Edit {
            old: at - before..at - before,
            new: *at..at + 1,
        })
        .collect()
}

/// Walks `tree`, the grammar's reading of `text`, into `split`.
fn walk(split: &mut Split, text: &str, tree: &tree_sitter::Tree, depth: usize) {
    // `sort < x.txt`, `python 0<&3`: PowerShell reserves `<` and refuses
    // the whole line, which the grammar reads as a redirect or a word.
    if let Some(refused) = refused_input(tree.root_node(), text) {
        split.problem(
            Rule::Unreadable,
            Message::instead(
                "holds a <, which PowerShell refuses to run",
                "quote a < meant as text, or pipe a file in with Get-Content",
            ),
            Some(refused),
        );
    }
    // `$env:TEMP = $HOME`: a variable the line sets no longer names its
    // usual place.
    let mut names = Vec::new();
    unit::for_each_node(tree.root_node(), |node| {
        if node.kind() == node_kinds::ASSIGNMENT_EXPRESSION {
            if let Some(left) = node.named_child(0) {
                let left = unit::text(&left, text).trim();
                let name = left
                    .strip_prefix("${")
                    .and_then(|rest| rest.strip_suffix('}'))
                    .or_else(|| left.strip_prefix('$'))
                    .unwrap_or(left);
                names.push(name.to_string());
            }
        }
    });
    for name in names {
        split.reassign(&name);
        split.note_set_for_effect(&name);
    }
    // `foreach ($c in …)`: the variable holds one item of what it walks.
    unit::for_each_node(tree.root_node(), |node| {
        if node.kind() == node_kinds::FOREACH_STATEMENT {
            let mut cursor = node.walk();
            let variable = node
                .named_children(&mut cursor)
                .find(|child| child.kind() == node_kinds::VARIABLE);
            if let Some(variable) = variable {
                let name = unit::text(&variable, text).trim();
                let name = name
                    .strip_prefix("${")
                    .and_then(|rest| rest.strip_suffix('}'))
                    .or_else(|| name.strip_prefix('$'))
                    .unwrap_or(name);
                split.note_loop_variable(name);
            }
        }
    });
    let mut walker = PowerShellWalker {
        source: text,
        depth,
        split,
        item: None,
        holds: HashSet::new(),
        variables: variables::LineVariables::read(tree.root_node(), text),
        streams: HashSet::new(),
        env_location: false,
        variable_location: false,
        hooks_named: HashMap::new(),
        roots: HashMap::new(),
    };
    walker.mark_listings(tree.root_node());
    walker.define(tree.root_node());
    walker.session_changes(tree.root_node());
    walker.read_defaults(tree.root_node());
    walker.walk(tree.root_node(), None, 0);
}

/// The cmdlets that register a script block to run when an event happens.
///
/// The block is read where it is written, and runs later.
const EVENTS: [&str; 4] = [
    "register-engineevent",
    "register-objectevent",
    "register-wmievent",
    "register-cimindicationevent",
];

/// Whether `node` is a script block written out, however the grammar wraps it.
///
/// The grammar reads `{ … }` as an array of one unary expression of the block.
fn is_script_block(node: Node<'_>) -> bool {
    let mut node = node;
    loop {
        match node.kind() {
            node_kinds::SCRIPT_BLOCK_EXPRESSION => return true,
            node_kinds::ARRAY_LITERAL_EXPRESSION | node_kinds::UNARY_EXPRESSION
                if node.named_child_count() == 1 =>
            {
                match node.named_child(0) {
                    Some(only) => node = only,
                    None => return false,
                }
            }
            _ => return false,
        }
    }
}

/// Whether a command's name is a script block written out.
///
/// Examples are `& { … }` and `. ({ … })`, however the grammar wraps them. The
/// block's commands are read where they stand.
fn names_block(node: Node<'_>) -> bool {
    let mut node = node;
    loop {
        if node.kind() == node_kinds::SCRIPT_BLOCK_EXPRESSION {
            return true;
        }
        if node.named_child_count() != 1 {
            return false;
        }
        match node.named_child(0) {
            Some(only) => node = only,
            None => return false,
        }
    }
}

/// Whether `node` is a splat (`@args`), however the grammar wraps it.
fn is_splat(node: Node<'_>, source: &str) -> bool {
    let mut node = node;
    loop {
        match node.kind() {
            node_kinds::VARIABLE => return unit::text(&node, source).starts_with('@'),
            node_kinds::ARRAY_LITERAL_EXPRESSION | node_kinds::UNARY_EXPRESSION
                if node.named_child_count() == 1 =>
            {
                match node.named_child(0) {
                    Some(only) => node = only,
                    None => return false,
                }
            }
            _ => return false,
        }
    }
}

/// Returns the cmdlet an alias stands for, in lower case; any other name as given.
pub(crate) fn canonical(name: &str) -> &str {
    match name {
        "rm" | "ri" | "del" | "erase" | "rd" | "rmdir" => "remove-item",
        "cp" | "copy" | "cpi" => "copy-item",
        "ren" | "rni" => "rename-item",
        "si" => "set-item",
        "cli" => "clear-item",
        "clp" => "clear-itemproperty",
        "rnp" => "rename-itemproperty",
        "cpp" => "copy-itemproperty",
        "mp" => "move-itemproperty",
        "mv" | "move" | "mi" => "move-item",
        "sc" => "set-content",
        "ni" => "new-item",
        "ndr" | "mount" => "new-psdrive",
        "sp" => "set-itemproperty",
        "rp" => "remove-itemproperty",
        "ac" => "add-content",
        "epcsv" => "export-csv",
        "clc" => "clear-content",
        "gci" | "ls" | "dir" => "get-childitem",
        "gi" => "get-item",
        "iwr" | "curl" | "wget" => "invoke-webrequest",
        "irm" => "invoke-restmethod",
        "iex" => "invoke-expression",
        "icm" => "invoke-command",
        "sajb" => "start-job",
        "sbp" => "set-psbreakpoint",
        "start" | "saps" => "start-process",
        "kill" | "spps" => "stop-process",
        "gps" | "ps" => "get-process",
        "sal" => "set-alias",
        "nal" => "new-alias",
        "ipal" => "import-alias",
        "nmo" => "new-module",
        "ipmo" => "import-module",
        "icim" => "invoke-cimmethod",
        "iwmi" => "invoke-wmimethod",
        "r" | "ihy" => "invoke-history",
        "%" | "foreach" => "foreach-object",
        "tee" => "tee-object",
        "cd" | "sl" | "chdir" => "set-location",
        "pushd" => "push-location",
        "popd" => "pop-location",
        "?" | "where" => "where-object",
        name => name,
    }
}

/// Whether the command `node` holds only plain words and parameters.
///
/// The spaces between them are allowed too. Nothing in it runs when the session
/// reads its arguments. It has no sub-expression, variable, string or
/// redirection.
fn plain(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    let plain = node
        .named_children(&mut cursor)
        .all(|part| match part.kind() {
            node_kinds::COMMAND_NAME => part.named_child_count() == 0,
            node_kinds::COMMAND_ELEMENTS => {
                let mut cursor = part.walk();
                let words = part.named_children(&mut cursor).all(|element| {
                    matches!(
                        element.kind(),
                        node_kinds::GENERIC_TOKEN
                            | node_kinds::COMMAND_PARAMETER
                            | node_kinds::COMMAND_ARGUMENT_SEP
                    ) && element.named_child_count() == 0
                });
                words
            }
            _ => false,
        });
    plain
}

struct PowerShellWalker<'a> {
    source: &'a str,
    depth: usize,
    split: &'a mut Split,
    /// Inside a `ForEach-Object` block: the stage whose input `$_` is.
    item: Option<Stage>,
    /// The nodes with a `Get-Process` somewhere below them.
    ///
    /// They are worked out once for the whole tree. So each `Stop-Process`
    /// reads only the nodes that lead to a listing.
    holds: HashSet<usize>,
    /// What the line sets its variables to, where it shows it for certain.
    variables: variables::LineVariables,
    /// The variables set from a network stream (`$s = $tcp.GetStream()`).
    ///
    /// Their `Write` sends what it is given.
    streams: HashSet<String>,
    /// Whether a word names the `Env:` drive itself (`cd Env:`).
    ///
    /// Then an item cmdlet's plain name may be a variable of the environment.
    env_location: bool,
    /// The same for the `Variable:` drive (`cd Variable:`).
    ///
    /// Then a plain name may be a variable of the session.
    variable_location: bool,
    /// Whether each link of a chain read so far names a hook as text.
    ///
    /// A chain is of members, items and calls. It is kept by node id (see
    /// [`PowerShellWalker::names_hook`]).
    hooks_named: HashMap<usize, bool>,
    /// The variable each link of a chain read so far starts at, by node id.
    ///
    /// See [`PowerShellWalker::root_is`].
    roots: HashMap<usize, Option<String>>,
}

impl PowerShellWalker<'_> {
    /// Runs `body` with `count` more branches the line may not take.
    pub(super) fn with_branches<R>(
        &mut self,
        count: usize,
        body: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.split.enter_branches(count);
        let result = body(self);
        self.split.leave_branches(count);
        result
    }

    /// Keeps the word at `range`, read as `arg`, for the ranges of findings.
    ///
    /// The ranges are those of the line's findings (see [`crate::located`]).
    fn spot(&mut self, range: Range<usize>, arg: &Arg, span: WordSpan) -> Option<usize> {
        let whole = span == WordSpan::Whole;
        self.split.keep_word_spot(self.source, range, arg, whole)
    }

    fn walk(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if self.split.too_deep_at(level) {
            self.split.problem(Rule::Unreadable, TOO_DEEP, None);
            return;
        }
        let above = self.split.enter_tree_level(level);
        self.walk_kind(node, stage, level);
        self.split.back_to_tree_level(above);
    }

    fn walk_kind(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        match node.kind() {
            // `a && b`, `a || b`: the right side may not run. The right side
            // of `||` runs only when the left failed. So a `cd` on the left
            // may not have moved the line.
            node_kinds::PIPELINE => self.chain_node(node, stage, level),
            node_kinds::PIPELINE_CHAIN => self.pipeline_node(node, stage, level),
            node_kinds::COMMAND => self.command_node(node, stage, level),
            // `trap { … }`: its block runs on a terminating error, later.
            node_kinds::TRAP_STATEMENT => self.trap_node(node, stage, level),
            // `foreach ($l in …) { … }`: the variable holds each item of what
            // the collection runs prints, and the body runs once for each.
            node_kinds::FOREACH_STATEMENT => self.foreach(node, stage, level),
            // A loop, or a function that is called more than once, runs
            // what it holds again with other values.
            node_kinds::FOR_STATEMENT
            | node_kinds::WHILE_STATEMENT
            | node_kinds::DO_STATEMENT
            | node_kinds::FUNCTION_STATEMENT => {
                self.repeated_node(node, stage, level);
            }
            // What a condition guards, or a `try` may stop short of, may not
            // run.
            //
            // `switch (…) { … }` runs a clause for each item of what its
            // condition runs prints, or of the lines of the file `-File`
            // names. A clause reads that item as `$_` (or `$PSItem`).
            node_kinds::SWITCH_STATEMENT => self.switch(node, stage, level),
            node_kinds::IF_STATEMENT | node_kinds::TRY_STATEMENT => {
                self.branch_node(node, stage, level);
            }
            node_kinds::REDIRECTION => self.redirection_node(node, level),
            node_kinds::COMPARISON_EXPRESSION | node_kinds::COMPARISON_ARGUMENT_EXPRESSION => {
                self.comparison_node(node, stage, level);
            }
            node_kinds::INVOKATION_EXPRESSION => self.invokation_node(node, stage, level),
            node_kinds::ASSIGNMENT_EXPRESSION => self.assignment_node(node, stage, level),
            _ => self.children(node, stage, level),
        }
    }

    /// Walks a chain of pipelines joined by `&&` and `||`.
    ///
    /// An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn chain_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.note_statement();
        let list = self.split.list_start();
        let mut cursor = node.walk();
        let mut at = 0;
        for child in node.named_children(&mut cursor) {
            if child.kind() == node_kinds::PIPELINE_CHAIN_TAIL {
                if unit::text(&child, self.source) == "||" {
                    self.split.list_or(&list);
                }
                continue;
            }
            // A `cd` on the right side runs only when the left let it. When
            // it did not, the line may still be where that side began, or
            // where the chain did.
            if at > 0 {
                let link = self.split.link_start();
                self.walk(child, stage, level + 1);
                self.split.link_end(&list, link);
            } else {
                self.walk(child, stage, level + 1);
            }
            at += 1;
        }
        self.split.list_end(list);
    }

    /// Walks a pipeline, its stages in order.
    ///
    /// An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn pipeline_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A statement that is no command (`$x::Open(…)`) is placed at the
        // pipeline.
        self.split.enter_located_command(node.byte_range());
        self.pipeline_stages(node, stage, level);
        self.split.leave_located_command();
    }

    /// Walks the rest of [`Self::pipeline_node`], once the pipeline is begun.
    fn pipeline_stages(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.note_statement();
        let pipeline = self.split.new_pipeline(stage.or(self.item));
        let mut cursor = node.walk();
        let stages: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // The right side of an `&&` after a chain that is not one command
        // runs when the chain succeeded. It does not run when a `cd` in it
        // did (`-not (Set-Location s) && …`).
        let command = matches!(stages.as_slice(), [only] if only.kind() == node_kinds::COMMAND);
        for (index, child) in stages.iter().enumerate() {
            // A value that is piped on (`'DROP TABLE t' | psql`) is
            // a stage that says it, as `Write-Output` would.
            if child.kind() == node_kinds::LOGICAL_EXPRESSION && index + 1 < stages.len() {
                self.value_stage(*child, Stage { pipeline, index });
            }
            // The first command in a `ForEach-Object` block reads
            // `$_` from the stage the block is.
            let stage = match (index, self.item) {
                (0, Some(item)) => item,
                _ => Stage { pipeline, index },
            };
            self.walk(*child, Some(stage), level + 1);
        }
        if !command {
            self.split.note_statement();
        }
    }

    /// Walks a command, with the blocks and the sub-expressions its arguments hold.
    ///
    /// An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn command_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let first = self.split.next_unit();
        self.split.enter_located_command(node.byte_range());
        let keys = self.command(node, stage);
        let own = first..self.split.next_unit();
        let outer = self.item;
        // The block of `ForEach-Object` and `Where-Object` runs once
        // for each item of its input.
        let each = keys
            .iter()
            .any(|key| matches!(key.as_str(), "foreach-object" | "where-object"));
        if each {
            self.item = stage;
            self.split.enter_repeats(1);
            self.split.begin_body();
        }
        // The block of an event, and a breakpoint's action, runs
        // later, in this session.
        let later = keys
            .iter()
            .any(|key| EVENTS.contains(&key.as_str()) || key == "set-psbreakpoint")
            .then(|| self.split.begin_later());
        // A job, a thread job and a `-Parallel` block run apart from the
        // session, whose location stacks they do not share. So this holds
        // only when every command the name may run is one. An alias the line
        // sets may make it run another.
        let job = !keys.is_empty() && keys.iter().all(|key| key == "start-job");
        let stacks = (!keys.is_empty()
            && keys
                .iter()
                .all(|key| self.own_runspace(Some(key), own.clone())))
        .then(|| self.split.take_location_stacks());
        self.command_children(node, own.clone(), level, job);
        if let Some(stacks) = stacks {
            self.split.restore_location_stacks(stacks);
        }
        if let Some(began) = later {
            self.split.end_later(began, ActionCopied::NotCopied);
        }
        self.item = outer;
        if each {
            self.split.end_body(None);
            self.split.leave_repeats(1);
        }
        // What a sub-expression in its arguments runs is handed to it.
        self.split
            .nest(own.clone(), own.end..self.split.next_unit());
        // What each reading sets: the name's own, and each
        // command an alias may make it run.
        for at in own.clone() {
            let key = self.split.unit(at).and_then(Unit::key);
            if at == own.start || key.as_ref().is_some_and(|key| keys.contains(key)) {
                self.sets_variables(key.as_deref(), at);
            }
        }
        self.split.leave_located_command();
    }

    /// Reads `trap { … }`, whose block runs later.
    ///
    /// An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn trap_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let began = self.split.begin_later();
        self.children(node, stage, level);
        self.split.end_later(began, ActionCopied::NotCopied);
    }

    /// Walks a loop, or a function, which runs what it holds again.
    ///
    /// An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn repeated_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A function named as a location cmdlet stands in for it.
        if node.kind() == node_kinds::FUNCTION_STATEMENT && self.names_location(node) {
            self.split.lose_location_stacks();
        }
        self.split.enter_repeats(1);
        self.split.begin_body();
        self.children(node, stage, level);
        self.end_body(node);
        self.split.leave_repeats(1);
    }

    /// Walks what a condition guards, or what a `try` may stop short of.
    ///
    /// An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn branch_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.with_branches(1, |walker| walker.children(node, stage, level));
    }

    /// Walks a comparison, which may replace text with a block.
    ///
    /// An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn comparison_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.replace(node);
        self.children(node, stage, level);
    }

    /// Walks a method call.
    ///
    /// An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn invokation_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A method call is no unit, and the rules know only some of
        // them: `effect` cannot say what it does.
        self.split.note_opaque();
        let first = self.split.next_unit();
        let sends = self.dotnet(node, stage);
        let own = first..self.split.next_unit();
        // A hook's block, set by its method, runs later, and so does
        // a default parameter value.
        let defaults = self.adds_default(node);
        let later =
            (blocks::sets_hook(node, self.source) || defaults).then(|| self.split.begin_later());
        self.children(node, stage, level);
        if let Some(began) = later {
            self.split.end_later(began, ActionCopied::NotCopied);
        }
        // What the call's object and arguments run is handed to the
        // sender it stands for.
        if sends {
            self.split
                .nest(own.clone(), own.end..self.split.next_unit());
        }
    }

    /// Walks an assignment, which may put a hook, default or block in a
    /// variable.
    ///
    /// It is an arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn assignment_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        blocks::hook(self.split, node, self.source);
        let named_hook = self.session_member(node);
        self.env_assignment(node);
        // `[Environment]::CurrentDirectory = …` moves the process, whose folder
        // a .NET call and a program the session starts may take. So where the
        // line is becomes dynamic.
        if blocks::assigned_member(node, self.source).as_deref() == Some("currentdirectory") {
            self.moves_unknown(node);
        }
        // Some blocks run later. A hook's block runs when a command is looked
        // up. A default parameter value runs when its command runs. A block
        // held in a variable runs where the line uses the variable.
        let defaults = self.sets_defaults(node);
        let later = (blocks::assigned_member(node, self.source)
            .is_some_and(|name| blocks::HOOKS.contains(&name.as_str()))
            || named_hook
            || defaults
            || self.variables.runs_later(node))
        .then(|| self.split.begin_later());
        let first = self.split.next_unit();
        self.children(node, stage, level);
        if let Some(began) = later {
            self.split.end_later(began, ActionCopied::NotCopied);
        }
        // `$k = Get-Content .env`: what the variables the left side
        // names hold.
        self.assigned(node, first);
    }

    /// Reads `foreach ($l in …) { … }`, whose body runs once for each item.
    ///
    /// The variable holds each item of what the collection runs prints. Each
    /// of these arms is a method of its own. So the frame of [`Self::walk`],
    /// which nests as deep as the tree, stays small.
    fn foreach(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.enter_repeats(1);
        self.split.begin_body();
        let mut names = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            let first = self.split.next_unit();
            self.walk(child, stage, level + 1);
            match child.kind() {
                node_kinds::VARIABLE => {
                    names = variable_name(unit::text(&child, self.source))
                        .into_iter()
                        .collect();
                }
                node_kinds::STATEMENT_BLOCK => {}
                _ => {
                    let uses = variables(child, self.source);
                    self.hold(&names, first, uses);
                }
            }
        }
        self.split.end_body(None);
        self.split.leave_repeats(1);
    }

    /// Reads `switch (…) { … }`.
    ///
    /// A clause runs for each item that the condition prints when it runs. Or
    /// it runs for each line of the file `-File` names (see
    /// [`Self::switch_file`]). It reads the item as `$_` (or `$PSItem`). What
    /// a condition guards may not run.
    fn switch(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.enter_branches(1);
        self.split.enter_repeats(1);
        self.split.begin_body();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            let first = self.split.next_unit();
            let condition = child.kind() == node_kinds::SWITCH_CONDITION;
            if condition {
                self.switch_file(child);
            }
            self.walk(child, stage, level + 1);
            if condition {
                let uses = variables(child, self.source);
                self.hold(&["_".to_string(), "psitem".to_string()], first, uses);
            }
        }
        self.split.end_body(None);
        self.split.leave_repeats(1);
        self.split.leave_branches(1);
    }

    /// Notes an assignment whose value ran the units from `first` on.
    ///
    /// The variables its left side names hold what those units print. They
    /// also hold what the variables the value reads hold. Those are taken
    /// from the value's own nodes. An assignment nested in it holds its own
    /// value, and is read as its variable. So a chain (`$a = $b = …`) is
    /// read once and not again at each level. A variable set from a value
    /// that opens a network stream (`$s = $tcp.GetStream()`) is one.
    fn assigned(&mut self, node: Node<'_>, first: usize) {
        let Some(left) = node.named_child(0) else {
            return;
        };
        let names = variables(left, self.source);
        let mut cursor = node.walk();
        let values: Vec<Node<'_>> = node.children_by_field_name("value", &mut cursor).collect();
        let uses = values
            .iter()
            .flat_map(|value| variables(*value, self.source))
            .collect();
        self.hold(&names, first, uses);
        if values.iter().any(|value| self.opens_stream(*value)) {
            self.streams.extend(names);
        }
    }

    /// Walks a stage that is an expression and not a command.
    ///
    /// It says its value to the next stage, as `Write-Output value` does. A
    /// string says its text. A variable or anything computed says a dynamic
    /// value.
    fn value_stage(&mut self, node: Node<'_>, stage: Stage) {
        let mut node = node;
        // The chain of expressions a value is wrapped in, one child each.
        while matches!(
            node.kind(),
            node_kinds::LOGICAL_EXPRESSION
                | node_kinds::BITWISE_EXPRESSION
                | node_kinds::COMPARISON_EXPRESSION
                | node_kinds::ADDITIVE_EXPRESSION
                | node_kinds::MULTIPLICATIVE_EXPRESSION
                | node_kinds::FORMAT_EXPRESSION
                | node_kinds::RANGE_EXPRESSION
        ) {
            let mut cursor = node.walk();
            let mut children = node.named_children(&mut cursor);
            match (children.next(), children.next()) {
                (Some(only), None) => node = only,
                _ => break,
            }
        }
        let value = self.expr(node);
        let program = Arg::Known("Write-Output".to_string());
        let mut unit = Unit::new(Shell::PowerShell, program, vec![value], Some(stage));
        unit.names = Some(variables(node, self.source));
        self.split.push(unit);
    }

    fn children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        // Taken once: asking each child for the one after it walks the
        // children from the first again.
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        for (at, &child) in children.iter().enumerate() {
            // A pipeline followed by `&` runs as a job of its own: a `cd` in
            // it does not move the session.
            let job = children
                .get(at + 1)
                .is_some_and(|next| next.kind() == node_kinds::BACKGROUND_OPERATOR);
            self.with_branches(usize::from(job), |walker| {
                walker.walk(child, stage, level + 1);
            });
        }
    }

    /// Walks what a command holds, `own` being its own units.
    ///
    /// A redirect on a command that moves the line (`Set-Location sub > f`)
    /// is opened before it runs: from where it starts. So is a
    /// sub-expression in an argument walked
    /// (`Set-Location $(Get-Content ..\x)`), as the session runs it before
    /// the command.
    ///
    /// Once one has moved the line:
    /// - the arguments that follow are read from where it went, as the
    ///   session runs them before the command too;
    /// - a redirect that follows is read from there, and from where the
    ///   command moves the line on to;
    /// - the command moves the line on from there once all are read.
    fn command_children(&mut self, node: Node<'_>, own: Range<usize>, level: usize, job: bool) {
        let folder = job.then(|| self.job_folder(own.clone()));
        self.split
            .enter_start(&own, StartRead::plain_if(plain(node)));
        let mut state = Redirects {
            seen: own.end,
            own,
            moved: false,
            pending: false,
            job: job.then(Vec::new),
            at_start: true,
            then: None,
        };
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == node_kinds::COMMAND_ELEMENTS {
                let mut inner = child.walk();
                for element in child.named_children(&mut inner) {
                    self.command_child(element, level + 2, &mut state);
                }
            } else {
                self.command_child(child, level + 1, &mut state);
            }
        }
        // `echo x 1>` with no file after it.
        if state.pending {
            self.unclear_redirect(node);
        }
        if state.at_start {
            self.split.leave_start();
        }
        if let Some(mover) = state.then {
            self.split.move_on(mover);
        }
        if let (Some(blocks), Some(folder)) = (state.job, folder) {
            self.job(node, &blocks, folder.as_ref(), level);
        }
    }

    /// Returns the name a call of the function `node` defines uses.
    ///
    /// It is in lower case and without its scope, as a PowerShell unit's name
    /// is matched. So `function global:Build { }` is called as `build`.
    fn function_name(&self, node: Node<'_>) -> Option<String> {
        let mut cursor = node.walk();
        let name = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == node_kinds::FUNCTION_NAME)?;
        let name = unit::text(&name, self.source).to_ascii_lowercase();
        let bare = [
            "global:",
            "script:",
            "local:",
            "private:",
            "using:",
            "workflow:",
        ]
        .iter()
        .find_map(|scope| name.strip_prefix(scope))
        .unwrap_or(&name);
        Some(bare.to_string())
    }

    /// Reads `'a' -replace 'a', $b`, whose replacement may be a script block.
    ///
    /// Since PowerShell 6, such a block runs for each match. A replacement that
    /// is not text, a number or a block written out may be a dynamic block. So
    /// may a right side that is not a list written out (`-replace $pair`),
    /// which may hold a pattern and a block. The `-split` operator takes a
    /// block as its delimiter, first in its list (`'a,b' -split $b, 2`), and
    /// runs it for each character.
    fn replace(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in children.iter().enumerate() {
            if child.kind() != node_kinds::COMPARISON_OPERATOR {
                continue;
            }
            let operator = unit::text(child, self.source).to_ascii_lowercase();
            let split = matches!(operator.as_str(), "-split" | "-isplit" | "-csplit");
            if !split && !matches!(operator.as_str(), "-replace" | "-ireplace" | "-creplace") {
                continue;
            }
            let Some(right) = children.iter().skip(at + 1).find(|next| next.is_named()) else {
                continue;
            };
            let right = blocks::unwrap(*right);
            let unread = if right.kind() == node_kinds::ARRAY_LITERAL_EXPRESSION {
                // The pattern of `-replace` is never run; every other value
                // may be the block.
                let mut cursor = right.walk();
                let unread = right
                    .named_children(&mut cursor)
                    .skip(usize::from(!split))
                    .any(|value| !self.variables.inert(value, self.source));
                unread
            } else {
                !self.variables.inert(right, self.source)
            };
            if unread {
                self.split.problem(
                    Rule::Unknown,
                    if split {
                        "splits text with a script block only known when it runs"
                    } else {
                        "replaces text with a script block only known when it runs"
                    },
                    Some(unit::text(&node, self.source)),
                );
            }
        }
    }
}
