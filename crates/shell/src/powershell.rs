//! Splitting a PowerShell line with tree-sitter-powershell, PowerShell's
//! aliases, and how a cmdlet's parameters are read.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use tree_sitter::Node;

mod aliases;
mod aliasing;
mod blocks;
mod defaults;
mod dotnet;
mod listings;
mod locations;
pub(crate) mod native;
mod numbers;
mod params;
mod quoting;
mod readings;
mod redirects;
mod session;
mod spelling;
mod variables;
mod verbs;
mod words;

use self::dotnet::dotnet_rule;
pub(crate) use self::locations::{location_binds, made_drive, names_location, LOCATION};
use self::params::parameter;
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

use crate::detect::DOWNLOADERS;
use crate::said::Said;
use crate::unit::{self, Arg, Split, Stage, Unit};
use crate::{Rule, Shell};

pub(crate) fn split(split: &mut Split, text: &str, depth: usize) {
    let language = tree_sitter_powershell::LANGUAGE.into();
    // A space, quote or dash PowerShell reads as an ASCII one is written as
    // that one, which is all the grammar knows.
    let ascii = spelling::ascii(text);
    // A number's letters in any case (`1MB`), which the grammar reads only
    // in lower case.
    let lowered = numbers::lower(ascii.as_ref());
    let original = text;
    let text = lowered.as_ref();
    let Some(first) = unit::parse_unreported(split, text, &language, unit::Recovery::Counted)
    else {
        return;
    };
    // The first reading is the one that decides: a line read again with its
    // variable paths quoted stays unreadable, unless that reading is whole
    // and every word it quoted is a command's argument.
    let first_kept = split.note_grammar(depth, &first);
    // Where the quotes put around a variable that is a path are.
    let mut quoted = Vec::new();
    // A line the grammar cannot read stays unreadable, whatever else is found
    // in it. When it holds a word that is a variable and a path
    // (`$HOME\.ssh\id_rsa`), which the grammar fails on, it is also read again
    // with those words quoted, so the rules see the paths.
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
    if split.placing.is_some() {
        // The quotes are put in only when the line is read again with them.
        let quotes = if std::ptr::eq(text, lowered.as_ref()) {
            Vec::new()
        } else {
            crate::located::verified(&lowered, text, inserted(&quoted))
        };
        let spelled = crate::located::diffed(original, &lowered);
        let steps = [
            (
                lowered.as_ref(),
                crate::located::verified(original, &lowered, spelled),
            ),
            (text, quotes),
        ];
        split.begin_text(original, &steps);
        split.text_read(!tree.root_node().has_error());
    }
    walk(split, text, &tree, depth);
    split.end_text();
}

/// The edits that put a quote at each of `quoted`, the places in the text
/// after them.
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

/// Walk `tree`, the grammar's reading of `text`, into `split`.
fn walk(split: &mut Split, text: &str, tree: &tree_sitter::Tree, depth: usize) {
    // `sort < x.txt`, `python 0<&3`: PowerShell reserves `<` and refuses
    // the whole line, which the grammar reads as a redirect or a word.
    if let Some(refused) = refused_input(tree.root_node(), text) {
        split.problem(
            Rule::Unreadable,
            Said::instead(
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
        if node.kind() == "assignment_expression" {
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
        split.set(&name);
    }
    // `foreach ($c in …)`: the variable holds one item of what it walks.
    unit::for_each_node(tree.root_node(), |node| {
        if node.kind() == "foreach_statement" {
            let mut cursor = node.walk();
            let variable = node
                .named_children(&mut cursor)
                .find(|child| child.kind() == "variable");
            if let Some(variable) = variable {
                let name = unit::text(&variable, text).trim();
                let name = name
                    .strip_prefix("${")
                    .and_then(|rest| rest.strip_suffix('}'))
                    .or_else(|| name.strip_prefix('$'))
                    .unwrap_or(name);
                split.loop_variable(name);
            }
        }
    });
    let mut walker = Walker {
        source: text,
        depth,
        split,
        item: None,
        holds: HashSet::new(),
        variables: variables::Variables::read(tree.root_node(), text),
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

/// The text of the first node under `root` that holds a `<` PowerShell reads
/// as an operator: one outside a string, a comment, a variable's name and
/// what `--%` passes on as it is. PowerShell reserves `<` and refuses a line
/// that holds one, in an argument (`sort <x`, `python 0<&3`, `a<b`) as in an
/// expression (`1 < 2`), while the grammar reads it as an input redirect,
/// a word or part of one. A part of a word in quotes (`--author="Me <m>"`)
/// or after a backtick (`` a`<b ``) is text. Only a node that spans a `<`
/// is visited, and each one's own text, apart from its children, is scanned
/// once, so the time grows with the line, and a line with no `<` costs one
/// search of its text.
fn refused_input<'s>(root: Node<'_>, source: &'s str) -> Option<&'s str> {
    let marks: Vec<usize> = source.match_indices('<').map(|(at, _)| at).collect();
    if marks.is_empty() {
        return None;
    }
    let mut found = None;
    unit::for_each_node_until(root, |node| {
        if found.is_some() {
            return false;
        }
        let Range { start, end } = node.byte_range();
        let next = marks.partition_point(|&mark| mark < start);
        if marks.get(next).is_none_or(|&mark| mark >= end) {
            return false;
        }
        match node.kind() {
            "comment"
            | "stop_parsing"
            | "verbatim_string_characters"
            | "verbatim_here_string_characters"
            | "variable"
            | "braced_variable" => false,
            // The text of a string is text; what a `$(…)` in it holds is code.
            "expandable_string_literal" | "expandable_here_string_literal" => true,
            _ => {
                if holds_operator(node, source) {
                    found = Some(unit::text(&node, source));
                    false
                } else {
                    true
                }
            }
        }
    });
    found
}

/// Whether the text of `node` that none of its children covers holds a `<`
/// outside quotes and not escaped by a backtick. A quote opened in that text
/// runs on past a child (`a"$x<"`).
fn holds_operator(node: Node<'_>, source: &str) -> bool {
    let Range { start, end } = node.byte_range();
    let mut cursor = node.walk();
    let mut children = node
        .children(&mut cursor)
        .map(|child| child.byte_range())
        .peekable();
    let mut quote: Option<char> = None;
    let mut at = start;
    while at < end {
        if let Some(child) = children.next_if(|child| child.start <= at) {
            at = at.max(child.end);
            continue;
        }
        let Some(c) = source.get(at..).and_then(|rest| rest.chars().next()) else {
            return false;
        };
        at += c.len_utf8();
        match (quote, c) {
            (None, '<') => return true,
            (None | Some('"'), '`') => {
                // The next character is text, unless a child starts there.
                if children.peek().is_none_or(|child| child.start > at) {
                    if let Some(next) = source.get(at..).and_then(|rest| rest.chars().next()) {
                        at += next.len_utf8();
                    }
                }
            }
            (None, '\'' | '"') => quote = Some(c),
            (Some(open), _) if open == c => quote = None,
            _ => {}
        }
    }
    false
}

/// The cmdlets that register a script block to run when an event happens:
/// the block is read where it is written, and runs later.
const EVENTS: [&str; 4] = [
    "register-engineevent",
    "register-objectevent",
    "register-wmievent",
    "register-cimindicationevent",
];

/// Whether `node` is a script block written out, however it is wrapped by
/// the grammar (`{ … }` is an array of one unary expression of the block).
fn is_script_block(node: Node<'_>) -> bool {
    let mut node = node;
    loop {
        match node.kind() {
            "script_block_expression" => return true,
            "array_literal_expression" | "unary_expression" if node.named_child_count() == 1 => {
                match node.named_child(0) {
                    Some(only) => node = only,
                    None => return false,
                }
            }
            _ => return false,
        }
    }
}

/// Whether a command's name is a script block written out (`& { … }`,
/// `. ({ … })`), however the grammar wraps it: its commands are read where
/// they stand.
fn names_block(node: Node<'_>) -> bool {
    let mut node = node;
    loop {
        if node.kind() == "script_block_expression" {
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

/// The variables read under `node`, by name (see [`variable_name`]): each of
/// the grammar's variable nodes, a splat (`@p`) and one in a string among
/// them. A command under it is a unit of its own, which reads its own
/// variables and hands on what it prints, and an assignment nested in it
/// holds its own value: the walk goes into neither, and reads a nested
/// assignment as the variables it sets (`$a = $b = $k` reads `b`, which holds
/// what `k` does).
pub(crate) fn variables(node: Node<'_>, source: &str) -> Vec<String> {
    let mut names = Vec::new();
    unit::for_each_node_until(node, |inner| {
        let nested = inner.id() != node.id();
        match inner.kind() {
            "variable" => {
                names.extend(variable_name(unit::text(&inner, source)));
                false
            }
            "command" if nested => false,
            "assignment_expression" if nested => {
                if let Some(left) = inner.named_child(0) {
                    names.extend(variables(left, source));
                }
                false
            }
            _ => true,
        }
    });
    names
}

/// The variable a variable node's text names, in lower case as PowerShell
/// matches names, and without a scope: `$k`, `${K}`, `$script:k` and the
/// splat `@k` all name `k`; `$env:k` names the environment drive, `env`.
pub(crate) fn variable_name(text: &str) -> Option<String> {
    const SCOPES: [&str; 5] = ["script", "global", "local", "private", "using"];
    let name = text.strip_prefix(['$', '@'])?;
    let name = name
        .strip_prefix('{')
        .and_then(|name| name.strip_suffix('}'))
        .unwrap_or(name)
        .to_ascii_lowercase();
    let name = match name.split_once(':') {
        Some((scope, rest)) if SCOPES.contains(&scope) => rest.to_string(),
        Some((drive, _)) => drive.to_string(),
        None => name,
    };
    (!name.is_empty()).then_some(name)
}

/// The parameters of `Set-Variable` and `New-Variable` that take a value,
/// other than `-Name`.
const SET_VARIABLE_VALUES: &[&str] = &[
    "value",
    "include",
    "exclude",
    "description",
    "option",
    "visibility",
    "scope",
];

/// The parameters of `Get-Variable` that take a value, other than `-Name`.
const GET_VARIABLE_VALUES: &[&str] = &["include", "exclude", "scope"];

/// Whether `key` sets the variable it is given the name of: `Set-Variable`
/// and `New-Variable`, by name or alias.
fn sets_by_name(key: &str) -> bool {
    matches!(key, "set-variable" | "sv" | "set" | "new-variable" | "nv")
}

/// The variables, in lower case, a cmdlet's arguments name as `names` (a
/// parameter or a prefix of one) or by position: any word that is not a
/// parameter or the value of one of `values`. A word the guard cannot take
/// for a value is a name, so a name is not missed.
fn named_variables(args: &[Arg], names: &[&str], values: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    // What the word after a parameter is: `Some(true)` a name, `Some(false)`
    // another value, `None` a word by position.
    let mut next = None;
    for arg in args {
        let param = arg
            .known()
            .and_then(|text| text.strip_prefix('-'))
            .map(|param| param.trim_end_matches(':').to_ascii_lowercase());
        match param.filter(|param| !param.is_empty()) {
            Some(param) => {
                next = if names.iter().any(|name| name.starts_with(&param)) {
                    Some(true)
                } else if values.iter().any(|value| value.starts_with(&param)) {
                    Some(false)
                } else {
                    None
                };
            }
            None => {
                if next.take() != Some(false) {
                    found.extend(arg.known().and_then(bare_variable));
                }
            }
        }
    }
    found
}

/// A variable's name as a cmdlet is given it (`k`, `+k` to add to it,
/// `script:k`), in lower case and without its scope.
fn bare_variable(text: &str) -> Option<String> {
    variable_name(&format!("${}", text.trim_start_matches('+')))
}

/// The variables a PowerShell command whose key is `key` sets, in lower
/// case: the name `Set-Variable` or `New-Variable` is given, by `-Name` or
/// by position, and the one any cmdlet's `-OutVariable` (`-ov`, `-ov +k`,
/// which adds to it) or `-PipelineVariable` (`-pv`) names, which holds what
/// the command prints.
pub(crate) fn variables_set(key: &str, args: &[Arg]) -> Vec<String> {
    let mut names = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(param) = arg.known().and_then(|text| text.strip_prefix('-')) else {
            continue;
        };
        let param = param.trim_end_matches(':').to_ascii_lowercase();
        let output = matches!(param.as_str(), "ov" | "pv")
            || (param.len() >= 4 && "outvariable".starts_with(&param))
            || (param.len() >= 2 && "pipelinevariable".starts_with(&param));
        if output {
            names.extend(iter.next().and_then(Arg::known).and_then(bare_variable));
        }
    }
    if sets_by_name(key) {
        names.extend(named_variables(args, &["name"], SET_VARIABLE_VALUES));
    }
    names
}

/// Whether `node` is a splat (`@args`), however the grammar wraps it.
fn is_splat(node: Node<'_>, source: &str) -> bool {
    let mut node = node;
    loop {
        match node.kind() {
            "variable" => return unit::text(&node, source).starts_with('@'),
            "array_literal_expression" | "unary_expression" if node.named_child_count() == 1 => {
                match node.named_child(0) {
                    Some(only) => node = only,
                    None => return false,
                }
            }
            _ => return false,
        }
    }
}

/// The cmdlet an alias stands for, in lower case; any other name as given.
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

/// Whether the command `node` holds only plain words, parameters and the
/// spaces between them: nothing in it runs when the session reads its
/// arguments (no sub-expression, variable, string or redirection).
fn plain(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    let plain = node
        .named_children(&mut cursor)
        .all(|part| match part.kind() {
            "command_name" => part.named_child_count() == 0,
            "command_elements" => {
                let mut cursor = part.walk();
                let words = part.named_children(&mut cursor).all(|element| {
                    matches!(
                        element.kind(),
                        "generic_token" | "command_parameter" | "command_argument_sep"
                    ) && element.named_child_count() == 0
                });
                words
            }
            _ => false,
        });
    plain
}

struct Walker<'a> {
    source: &'a str,
    depth: usize,
    split: &'a mut Split,
    /// Inside a `ForEach-Object` block: the stage whose input `$_` is.
    item: Option<Stage>,
    /// The nodes with a `Get-Process` somewhere below them, worked out once
    /// for the whole tree so that each `Stop-Process` reads only the nodes
    /// that lead to a listing.
    holds: HashSet<usize>,
    /// What the line sets its variables to, where it shows it for certain.
    variables: variables::Variables,
    /// The variables set from a network stream (`$s = $tcp.GetStream()`),
    /// whose `Write` sends what it is given.
    streams: HashSet<String>,
    /// Whether a word names the `Env:` drive itself (`cd Env:`), so an item
    /// cmdlet's plain name may be a variable of the environment.
    env_location: bool,
    /// The same for the `Variable:` drive (`cd Variable:`), so a plain name
    /// may be a variable of the session.
    variable_location: bool,
    /// Whether each link of a chain of members, items and calls read so far
    /// names a hook as text, by node id (see [`Walker::names_hook`]).
    hooks_named: HashMap<usize, bool>,
    /// The variable each link of a chain read so far starts at, by node id
    /// (see [`Walker::root_is`]).
    roots: HashMap<usize, Option<String>>,
}

impl Walker<'_> {
    /// Keep the word at `range`, read as `arg`, for the ranges of the
    /// line's findings (see [`crate::located`]).
    fn spot(&mut self, range: Range<usize>, arg: &Arg, whole: bool) -> Option<usize> {
        if self.split.placing.is_some() {
            let written = self.source.get(range.clone()).unwrap_or_default();
            self.split.spot(range, arg, written, whole)
        } else {
            None
        }
    }

    fn walk(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if level + self.split.base > unit::MAX_TREE_DEPTH {
            self.split
                .problem(Rule::Unreadable, "nests too deeply to read", None);
            return;
        }
        let above = std::mem::replace(&mut self.split.at, level);
        self.walk_kind(node, stage, level);
        self.split.at = above;
    }

    fn walk_kind(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        match node.kind() {
            // `a && b`, `a || b`: the right side may not run, and the right
            // side of `||` runs only when the left failed, so a `cd` on the
            // left may not have moved the line.
            "pipeline" => self.chain_node(node, stage, level),
            "pipeline_chain" => self.pipeline_node(node, stage, level),
            "command" => self.command_node(node, stage, level),
            // `trap { … }`: its block runs on a terminating error, later.
            "trap_statement" => self.trap_node(node, stage, level),
            // `foreach ($l in …) { … }`: the variable holds each item of what
            // the collection runs prints, and the body runs once for each.
            "foreach_statement" => self.foreach(node, stage, level),
            // A loop, or a function that is called more than once, runs
            // what it holds again with other values.
            "for_statement" | "while_statement" | "do_statement" | "function_statement" => {
                self.repeated_node(node, stage, level);
            }
            // What a condition guards, or a `try` may stop short of, may not
            // run.
            // `switch (…) { … }` runs a clause for each item of what its
            // condition runs prints, or of the lines of the file `-File`
            // names, which a clause reads as `$_` (or `$PSItem`).
            "switch_statement" => self.switch(node, stage, level),
            "if_statement" | "try_statement" => self.branch_node(node, stage, level),
            "redirection" => self.redirection_node(node, level),
            "comparison_expression" | "comparison_argument_expression" => {
                self.comparison_node(node, stage, level);
            }
            "invokation_expression" => self.invokation_node(node, stage, level),
            "assignment_expression" => self.assignment_node(node, stage, level),
            _ => self.children(node, stage, level),
        }
    }

    /// A chain of pipelines joined by `&&` and `||`. An arm of [`Self::walk`],
    /// kept out of its frame.
    #[inline(never)]
    fn chain_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.statement();
        let list = self.split.list_start();
        let mut cursor = node.walk();
        let mut at = 0;
        for child in node.named_children(&mut cursor) {
            if child.kind() == "pipeline_chain_tail" {
                if unit::text(&child, self.source) == "||" {
                    self.split.list_or(&list);
                }
                continue;
            }
            // A `cd` on the right side runs only when the left let
            // it: when it did not, the line may still be where that
            // side began, or where the chain did.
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

    /// A pipeline, its stages in order. An arm of [`Self::walk`], kept out of
    /// its frame.
    #[inline(never)]
    fn pipeline_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A statement that is no command (`$x::Open(…)`) is placed at the
        // pipeline.
        self.split.enter_command(node.byte_range());
        self.pipeline_stages(node, stage, level);
        self.split.leave_command();
    }

    /// [`Self::pipeline_node`], once it is begun.
    fn pipeline_stages(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.statement();
        let pipeline = self.split.pipeline(stage.or(self.item));
        let mut cursor = node.walk();
        let stages: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // The right side of an `&&` after a chain that is not one
        // command runs when the chain succeeded, not when a `cd` in
        // it did (`-not (Set-Location s) && …`).
        let command = matches!(stages.as_slice(), [only] if only.kind() == "command");
        for (index, child) in stages.iter().enumerate() {
            // A value that is piped on (`'DROP TABLE t' | psql`) is
            // a stage that says it, as `Write-Output` would.
            if child.kind() == "logical_expression" && index + 1 < stages.len() {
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
            self.split.statement();
        }
    }

    /// A command, with the blocks and the sub-expressions its arguments hold.
    /// An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn command_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let first = self.split.units.len();
        self.split.enter_command(node.byte_range());
        let keys = self.command(node, stage);
        let own = first..self.split.units.len();
        let outer = self.item;
        // The block of `ForEach-Object` and `Where-Object` runs once
        // for each item of its input.
        let each = keys
            .iter()
            .any(|key| matches!(key.as_str(), "foreach-object" | "where-object"));
        if each {
            self.item = stage;
            self.split.repeats += 1;
            self.split.begin_body();
        }
        // The block of an event, and a breakpoint's action, runs
        // later, in this session.
        let later = keys
            .iter()
            .any(|key| EVENTS.contains(&key.as_str()) || key == "set-psbreakpoint")
            .then(|| self.split.begin_later());
        // A job, a thread job and a `-Parallel` block run apart
        // from the session, whose location stacks they do not share;
        // so only when every command the name may run is one, as an
        // alias the line sets may make it run another.
        let job = !keys.is_empty() && keys.iter().all(|key| key == "start-job");
        let stacks = (!keys.is_empty()
            && keys
                .iter()
                .all(|key| self.own_runspace(Some(key), own.clone())))
        .then(|| self.split.take_locations());
        self.command_children(node, own.clone(), level, job);
        if let Some(stacks) = stacks {
            self.split.restore_locations(stacks);
        }
        if let Some(began) = later {
            self.split.end_later(began, false);
        }
        self.item = outer;
        if each {
            self.split.end_body(None);
            self.split.repeats -= 1;
        }
        // What a sub-expression in its arguments runs is handed to it.
        self.split
            .nest(own.clone(), own.end..self.split.units.len());
        // What each reading sets: the name's own, and each
        // command an alias may make it run.
        for at in own.clone() {
            let key = self.split.units.get(at).and_then(Unit::key);
            if at == own.start || key.as_ref().is_some_and(|key| keys.contains(key)) {
                self.sets_variables(key.as_deref(), at);
            }
        }
        self.split.leave_command();
    }

    /// `trap { … }`, whose block runs later. An arm of [`Self::walk`], kept out
    /// of its frame.
    #[inline(never)]
    fn trap_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let began = self.split.begin_later();
        self.children(node, stage, level);
        self.split.end_later(began, false);
    }

    /// A loop, or a function, which runs what it holds again. An arm of
    /// [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn repeated_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A function named as a location cmdlet stands in for it.
        if node.kind() == "function_statement" && self.names_location(node) {
            self.split.lose_locations();
        }
        self.split.repeats += 1;
        self.split.begin_body();
        self.children(node, stage, level);
        self.end_body(node);
        self.split.repeats -= 1;
    }

    /// What a condition guards, or a `try` may stop short of. An arm of
    /// [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn branch_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.branches += 1;
        self.children(node, stage, level);
        self.split.branches -= 1;
    }

    /// A comparison, which may replace text with a block. An arm of
    /// [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn comparison_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.replace(node);
        self.children(node, stage, level);
    }

    /// A method call. An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn invokation_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A method call is no unit, and the rules know only some of
        // them: `effect` cannot say what it does.
        self.split.opaque();
        let first = self.split.units.len();
        let sends = self.dotnet(node, stage);
        let own = first..self.split.units.len();
        // A hook's block, set by its method, runs later, and so does
        // a default parameter value.
        let defaults = self.adds_default(node);
        let later =
            (blocks::sets_hook(node, self.source) || defaults).then(|| self.split.begin_later());
        self.children(node, stage, level);
        if let Some(began) = later {
            self.split.end_later(began, false);
        }
        // What the call's object and arguments run is handed to the
        // sender it stands for.
        if sends {
            self.split
                .nest(own.clone(), own.end..self.split.units.len());
        }
    }

    /// An assignment, which may set a hook, a default or a block held in a
    /// variable. An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn assignment_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        blocks::hook(self.split, node, self.source);
        let named_hook = self.session_member(node);
        self.env_assignment(node);
        // `[Environment]::CurrentDirectory = …` moves the process,
        // whose folder a .NET call and a program the session starts
        // may take: where the line is, is only known when it runs.
        if blocks::assigned_member(node, self.source).as_deref() == Some("currentdirectory") {
            self.moves_unknown(node);
        }
        // A hook's block runs later, when a command is looked up; a
        // default parameter value when its command runs; and a block
        // held in a variable where the line uses the variable.
        let defaults = self.sets_defaults(node);
        let later = (blocks::assigned_member(node, self.source)
            .is_some_and(|name| blocks::HOOKS.contains(&name.as_str()))
            || named_hook
            || defaults
            || self.variables.runs_later(node))
        .then(|| self.split.begin_later());
        let first = self.split.units.len();
        self.children(node, stage, level);
        if let Some(began) = later {
            self.split.end_later(began, false);
        }
        // `$k = Get-Content .env`: what the variables the left side
        // names hold.
        self.assigned(node, first);
    }

    /// `foreach ($l in …) { … }`: the variable holds each item of what the
    /// collection runs prints, and the body runs once for each. (Each of
    /// these arms is a method of its own, so that the frame of
    /// [`Self::walk`], which nests as deep as the tree, stays small.)
    fn foreach(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.repeats += 1;
        self.split.begin_body();
        let mut names = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            let first = self.split.units.len();
            self.walk(child, stage, level + 1);
            match child.kind() {
                "variable" => {
                    names = variable_name(unit::text(&child, self.source))
                        .into_iter()
                        .collect();
                }
                "statement_block" => {}
                _ => {
                    let uses = variables(child, self.source);
                    self.hold(&names, first, uses);
                }
            }
        }
        self.split.end_body(None);
        self.split.repeats -= 1;
    }

    /// `switch (…) { … }`: a clause runs for each item of what the condition
    /// runs prints, or of the lines of the file `-File` names (see
    /// [`Self::switch_file`]), and reads it as `$_` (or `$PSItem`). What a
    /// condition guards may not run.
    fn switch(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.branches += 1;
        self.split.repeats += 1;
        self.split.begin_body();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            let first = self.split.units.len();
            let condition = child.kind() == "switch_condition";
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
        self.split.repeats -= 1;
        self.split.branches -= 1;
    }

    /// An assignment whose value ran the units from `first` on: the
    /// variables its left side names hold what they print, and what the
    /// variables the value reads hold. Those are taken from the value's own
    /// nodes: an assignment nested in it holds its own value, and is read as
    /// its variable, so a chain (`$a = $b = …`) is read once and not again at
    /// each level. A variable set from a value that opens a network stream
    /// (`$s = $tcp.GetStream()`) is one.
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

    /// A stage that is an expression and not a command: it says its value
    /// to the next stage, as `Write-Output value` does. A string says its
    /// text; a variable or anything computed says what is only known when it
    /// runs.
    fn value_stage(&mut self, node: Node<'_>, stage: Stage) {
        let mut node = node;
        // The chain of expressions a value is wrapped in, one child each.
        while matches!(
            node.kind(),
            "logical_expression"
                | "bitwise_expression"
                | "comparison_expression"
                | "additive_expression"
                | "multiplicative_expression"
                | "format_expression"
                | "range_expression"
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
                .is_some_and(|next| next.kind() == "background_operator");
            self.split.branches += usize::from(job);
            self.walk(child, stage, level + 1);
            self.split.branches -= usize::from(job);
        }
    }

    /// What a command holds, `own` being its own units. A redirect on a
    /// command that moves the line (`Set-Location sub > f`) is opened before
    /// it runs: from where it starts. So is a sub-expression in an argument
    /// walked (`Set-Location $(Get-Content ..\x)`), as the session runs it
    /// before the command. Once one has moved the line, the arguments that
    /// follow are read from where it went, as the session runs them before
    /// the command too, a redirect that follows from there and from where
    /// the command moves the line on to, and the command moves it on from
    /// there once all are read.
    fn command_children(&mut self, node: Node<'_>, own: Range<usize>, level: usize, job: bool) {
        let folder = job.then(|| self.job_folder(own.clone()));
        self.split.enter_start(&own, plain(node));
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
            if child.kind() == "command_elements" {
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

    /// The folder a `Start-Job` among `own` starts its job in: its
    /// `-WorkingDirectory`, or where the line is when it names none.
    fn job_folder(&self, own: Range<usize>) -> Option<Arg> {
        let unit = self
            .split
            .units
            .get(own)?
            .iter()
            .find(|unit| unit.key().as_deref() == Some("start-job"))?;
        Params::read(&unit.args)
            .values(&["workingdirectory"])
            .first()
            .map(|folder| (*folder).clone())
    }

    /// The script blocks of a `Start-Job`, the descendants of `node` with
    /// the ids in `blocks`: they run in a process of its own, which starts
    /// in `folder` when one is given, so a `cd` in them does not move the
    /// line. They are read after the rest of the command, as the session
    /// runs its arguments before the job starts, and together, in the order
    /// they are written; when one of several moves, which runs first (an
    /// `-InitializationScript` runs before the block) is not read, and every
    /// path in them is only known when it runs.
    fn job(&mut self, node: Node<'_>, blocks: &[usize], folder: Option<&Arg>, level: usize) {
        let mut found = Vec::new();
        unit::for_each_node(node, |inner| {
            if blocks.contains(&inner.id()) {
                found.push(inner);
            }
        });
        let outer = self.split.dir_snapshot();
        let began = self.split.begin_later();
        self.split.apart += 1;
        // Its location stacks are its own, and empty.
        self.split.take_locations();
        if let Some(folder) = folder {
            self.split.enter(folder, Shell::PowerShell);
        }
        for block in &found {
            self.walk(*block, None, level + 1);
        }
        self.split.apart -= 1;
        if found.len() > 1 && self.split.moved_so_far() != began.moved() {
            self.split.unplace(began);
        }
        self.split.restore_dir(outer);
    }

    /// Whether a command among `own` named `key` runs its blocks in a
    /// runspace of its own: `Start-ThreadJob`, and `ForEach-Object
    /// -Parallel`.
    fn own_runspace(&self, key: Option<&str>, own: Range<usize>) -> bool {
        match key {
            Some("start-threadjob") => true,
            Some("foreach-object") => self.split.units.get(own).is_some_and(|units| {
                units
                    .iter()
                    .filter(|unit| unit.key().as_deref() == Some("foreach-object"))
                    .flat_map(|unit| &unit.args)
                    .filter_map(parameter)
                    .map(|name| name.trim_end_matches(':').to_ascii_lowercase())
                    .any(|name| name.len() > 1 && "parallel".starts_with(&name))
            }),
            _ => false,
        }
    }

    /// Note that the loop or the function `node` has been read (see
    /// [`Split::end_body`]). Kept off the frame of [`Self::walk`], which the
    /// deepest nesting recurses through.
    #[inline(never)]
    fn end_body(&mut self, node: Node<'_>) {
        let name = (node.kind() == "function_statement")
            .then(|| self.function_name(node))
            .flatten();
        self.split.end_body(name.as_deref());
    }

    /// The name a call of the function `node` defines uses, in lower case
    /// and without its scope (`function global:Build { }` is called as
    /// `build`), as a PowerShell unit's name is matched.
    fn function_name(&self, node: Node<'_>) -> Option<String> {
        let mut cursor = node.walk();
        let name = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == "function_name")?;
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

    /// The units `node` runs: the program it names, and each command an
    /// alias the line sets may make that name run instead (see
    /// [`Self::readings`]). Their keys, for the walk to know a
    /// `ForEach-Object` block or an event's.
    fn command(&mut self, node: Node<'_>, stage: Option<Stage>) -> Vec<String> {
        let Some(name) = node.child_by_field_name("command_name") else {
            return Vec::new();
        };
        let program = self.name(name);
        let mut keys = Vec::new();
        for (at, program) in self.readings(&program, node).into_iter().enumerate() {
            // What an alias may run instead may not run at all: the name
            // may still be its own program (the alias set in a branch, or
            // refused, as a read-only built-in one is).
            let instead = usize::from(at > 0);
            self.split.branches += instead;
            keys.extend(self.reading(node, stage, program, at == 0));
            self.split.branches -= instead;
        }
        keys
    }

    /// Whether the code under `node` downloads: a download cmdlet or a .NET
    /// call such as `(New-Object Net.WebClient).DownloadString(…)`.
    fn downloads(&self, node: Node<'_>) -> bool {
        let mut found = false;
        unit::for_each_node(node, |inner| match inner.kind() {
            "command" => {
                if let Some(Arg::Known(name)) = inner
                    .child_by_field_name("command_name")
                    .map(|name| self.name(name))
                {
                    found |= DOWNLOADERS.contains(&unit::key(&name, Shell::PowerShell).as_str());
                }
            }
            // `(…).DownloadString('url')`, which the grammar reads as a member
            // and its call, or a member alone when it is an argument.
            "invokation_expression" | "member_access" => {
                let mut cursor = inner.walk();
                let member = inner
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "member_name")
                    .map(|member| unit::text(&member, self.source).to_ascii_lowercase());
                // `GetString` decodes bytes (`Encoding.GetString`) and
                // downloads nothing; `HttpClient.GetStringAsync` does.
                found |= member.is_some_and(|member| {
                    member.starts_with("download") || member == "getstringasync"
                });
            }
            _ => {}
        });
        found
    }

    /// Whether the action of a `Register-*Event` command is not a script
    /// block written out, which the walk reads where it stands. The action is
    /// the `-Action` parameter or, by position, the last of the parameters
    /// the command's names leave to be given by position (the docs' order:
    /// `Register-EngineEvent` takes its source then its action;
    /// `Register-ObjectEvent` the object, its event, the source, then the
    /// action; the others a class or query, the source, then the action). A
    /// splat (`@p`) may hold any of them.
    fn action_unread(&self, node: Node<'_>, key: &str) -> bool {
        let Some(elements) = node.child_by_field_name("command_elements") else {
            return false;
        };
        let slots: &[&[&str]] = match key {
            "register-engineevent" => &[&["sourceidentifier"], &["action"]],
            "register-objectevent" => &[
                &["inputobject"],
                &["eventname"],
                &["sourceidentifier"],
                &["action"],
            ],
            "register-wmievent" => &[&["class", "query"], &["sourceidentifier"], &["action"]],
            _ => &[&["classname", "query"], &["sourceidentifier"], &["action"]],
        };
        let mut bound = vec![false; slots.len()];
        // Parameters that take a value but are not given by position.
        let named = [
            "messagedata",
            "maxtriggercount",
            "namespace",
            "computername",
            "credential",
            "timeout",
            "operationtimeoutsec",
            "cimsession",
            "querydialect",
        ];
        let mut named_action = None;
        let mut positional = Vec::new();
        // What the next value belongs to: `Some(true)` the action,
        // `Some(false)` another parameter.
        let mut takes: Option<bool> = None;
        let mut cursor = elements.walk();
        for element in elements.named_children(&mut cursor) {
            match element.kind() {
                "command_argument_sep" | "comment" | "redirection" => continue,
                "command_parameter" => {
                    let name = unit::text(&element, self.source)
                        .trim_start_matches('-')
                        .to_ascii_lowercase();
                    let slot = slots
                        .iter()
                        .position(|names| names.iter().any(|full| full.starts_with(&name)));
                    takes = match slot {
                        _ if name.is_empty() => None,
                        Some(slot) if slot + 1 == slots.len() => Some(true),
                        Some(slot) => {
                            bound[slot] = true;
                            Some(false)
                        }
                        None if named.iter().any(|full| full.starts_with(&name)) => Some(false),
                        None => None,
                    };
                    continue;
                }
                _ => {}
            }
            if is_splat(element, self.source) {
                return true;
            }
            match takes.take() {
                Some(true) => named_action = Some(self.block(element)),
                Some(false) => {}
                None => positional.push(self.block(element)),
            }
        }
        if let Some(block) = named_action {
            return !block;
        }
        let place = bound.iter().filter(|bound| !**bound).count() - 1;
        positional.get(place).is_some_and(|block| !block)
    }

    /// What the grammar says of an argument: a block written out, a splat,
    /// and whether it follows a comma.
    fn shape(&self, node: Node<'_>, joined: bool) -> blocks::Shape {
        blocks::Shape {
            block: self.block(node),
            splat: is_splat(node, self.source),
            joined,
            listing: self.holds.contains(&node.id()),
            plain: self.variables.inert(node, self.source),
        }
    }

    /// Whether `node` is a script block written out, or a variable the line
    /// sets to one before it (`$sb = { … }; Invoke-Command $sb`): the block is
    /// read where it is written.
    fn block(&self, node: Node<'_>) -> bool {
        is_script_block(node)
            || self.variables.held(node, self.source) == Some(variables::Held::Block)
    }

    /// Note that each of `names` holds what the units from `first` on print
    /// and what the variables `uses` hold, for the rule that follows a
    /// secret into a variable (`$k = Get-Content .env`).
    fn hold(&mut self, names: &[String], first: usize, uses: Vec<String>) {
        let inside = first..self.split.units.len();
        for name in names {
            self.split.assign_uses(name, inside.clone(), uses.clone());
        }
    }

    /// The variables a command's arguments read (see [`variables`]). `Get-Variable`
    /// prints what the variables it names hold, so it reads them too; one
    /// given no name, or a wildcard, prints every variable, which is any the
    /// line has set so far.
    fn command_variables(&self, node: Node<'_>, key: Option<&str>, args: &[Arg]) -> Vec<String> {
        let mut names = node
            .child_by_field_name("command_elements")
            .map(|elements| variables(elements, self.source))
            .unwrap_or_default();
        if matches!(key, Some("get-variable" | "gv")) {
            let given = named_variables(args, &["name"], GET_VARIABLE_VALUES);
            if given.is_empty() || given.iter().any(|name| unit::pattern(name)) {
                names.extend(self.split.assigned.iter().map(|one| one.name.clone()));
            }
            names.extend(given);
        }
        names
    }

    /// Note what the variables a command sets hold, the command being the
    /// unit at `at`: what it prints for `-OutVariable` and
    /// `-PipelineVariable`, and what its value runs and reads for
    /// `Set-Variable` and `New-Variable` (`Set-Variable k (gc .env)`,
    /// `Set-Variable k $j`). What a pipeline hands them is followed by the
    /// rule (`sets` in `detect/send/trace.rs`).
    fn sets_variables(&mut self, key: Option<&str>, at: usize) {
        let Some(unit) = self.split.units.get(at) else {
            return;
        };
        let names = variables_set(key.unwrap_or_default(), &unit.args);
        if names.is_empty() {
            return;
        }
        let uses = if key.is_some_and(sets_by_name) {
            unit.variables()
        } else {
            Vec::new()
        };
        self.hold(&names, at, uses);
    }

    /// `switch -File f`: the lines of `f`, read as a `Get-Content` of it. The
    /// grammar keeps the file as text, so the command is read again from it
    /// (`"$HOME\.ssh\id_rsa"` is a string the reader resolves), as a script
    /// one level deeper, which counts against the budget of what is read
    /// again.
    fn switch_file(&mut self, condition: Node<'_>) {
        let Some(file) = condition
            .named_child(0)
            .filter(|child| child.kind() == "switch_filename")
        else {
            return;
        };
        let text = unit::text(&file, self.source).trim();
        if text.is_empty() {
            return;
        }
        let command = format!("Get-Content {text}");
        unit::script_in(
            self.split,
            &command,
            Shell::PowerShell,
            self.depth + 1,
            true,
        );
    }

    /// `'a' -replace 'a', $b`: since PowerShell 6 a replacement may be a
    /// script block, which runs for each match. One that is not text, a
    /// number or a block written out may be a block only known when it runs,
    /// and so may a right side that is not a list written out (`-replace
    /// $pair`, which may hold a pattern and a block). `-split` takes a block
    /// as its delimiter, first in its list (`'a,b' -split $b, 2`), and runs
    /// it for each character.
    fn replace(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in children.iter().enumerate() {
            if child.kind() != "comparison_operator" {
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
            let unread = if right.kind() == "array_literal_expression" {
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
