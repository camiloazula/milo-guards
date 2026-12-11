//! Splitting a PowerShell line with tree-sitter-powershell, PowerShell's
//! aliases, and how a cmdlet's parameters are read.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use tree_sitter::Node;

mod aliases;
mod blocks;
mod defaults;
pub(crate) mod native;
mod numbers;
mod spelling;
mod variables;

pub(crate) use aliases::Aliases;
use aliases::{Set, Stands};
pub(crate) use defaults::Defaults;

use crate::detect::DOWNLOADERS;
use crate::launch;
use crate::path::Made;
use crate::said::Said;
use crate::startup;
use crate::unit::{self, Arg, Between, Listing, OpensFrom, Split, Stage, Unit};
use crate::{Rule, Shell};
use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;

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

/// How a value uses `$_` (see [`Walker::item_use`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemUse {
    Absent,
    Own,
    Other,
}

/// Where the redirects of one command are opened from (see
/// [`Walker::command_children`]).
struct Redirects {
    /// The command's own units.
    own: Range<usize>,
    /// The units of the command before this index have been read for a move.
    seen: usize,
    /// Whether an argument that came before has moved the line.
    moved: bool,
    /// Whether the last word was a redirect operator alone (`1>`), so that
    /// the next argument is the file it writes.
    pending: bool,
    /// For `Start-Job`, the script blocks it is given, read after the rest of
    /// the command in the job's own process (see [`Walker::job`]); `None`
    /// for any other command.
    job: Option<Vec<usize>>,
    /// Whether the arguments are still read from where the command starts
    /// (see [`Split::enter_start`]): not once one of them has moved the line.
    at_start: bool,
    /// Once one of them has, the command's unit that moves the line on from
    /// there when it runs, after the rest are read (see [`Split::step_out`]).
    then: Option<usize>,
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

/// What a bare word (a generic token) holds of a redirect. The grammar reads
/// only `>`, `>>`, `2>` to `6>`, `*>` and their doubled forms as operators;
/// a `1>`, a `7>` or a `>` glued to its word (`x>f`) is lexed as part of a
/// word, which PowerShell reads as a redirect.
#[derive(Debug, PartialEq, Eq)]
enum Bare<'t> {
    /// No `>` in it.
    Plain,
    /// A redirect: `word` is what comes before the operator and stays an
    /// argument (`x` in `x>f`, nothing for `1>f` or `*>f`), `target` the
    /// file glued to it, or empty when the next argument is the file.
    Redirect { word: &'t str, target: &'t str },
    /// A `>` the guard cannot place: in a quote or after an escape, or more
    /// than one in the word (`a>b>c`).
    Unclear,
}

/// Where the first `>` of a word is, read outside its quotes.
enum Arrow {
    /// At this byte, outside every quote.
    At(usize),
    /// Every `>` is text, in a closed quote (`--format="%an <%ae>"`).
    Quoted,
    /// A `>` the guard cannot place: in a quote that is not closed or that
    /// holds `$(` or a backtick, or after an escape.
    Unclear,
}

/// Find the first `>` of a word that is outside its quotes. PowerShell reads
/// one inside a closed `'...'` or `"..."` as text.
fn first_arrow(text: &str) -> Arrow {
    let mut quote: Option<(char, usize)> = None;
    for (index, c) in text.char_indices() {
        match quote {
            Some((open, start)) if c == open => {
                let inside = &text[start..index];
                if open == '"' && (inside.contains("$(") || inside.contains('`')) {
                    return Arrow::Unclear;
                }
                quote = None;
            }
            Some(_) => {}
            None => match c {
                '>' => return Arrow::At(index),
                '\'' | '"' => quote = Some((c, index + 1)),
                '`' => return Arrow::Unclear,
                _ => {}
            },
        }
    }
    if quote.is_some() {
        Arrow::Unclear
    } else {
        Arrow::Quoted
    }
}

/// Read the redirect in the text of a bare word.
fn bare_redirect(text: &str) -> Bare<'_> {
    if !text.contains('>') {
        return Bare::Plain;
    }
    let at = match first_arrow(text) {
        Arrow::At(at) => at,
        Arrow::Quoted => return Bare::Plain,
        Arrow::Unclear => return Bare::Unclear,
    };
    let (head, rest) = text.split_at(at);
    let target = rest
        .strip_prefix(">>")
        .or_else(|| rest.strip_prefix('>'))
        .unwrap_or_default();
    if head.contains(['`', '"', '\'', '$']) || target.contains(['>', '`', '"', '\'']) {
        return Bare::Unclear;
    }
    // A stream number or `*` before the operator is part of it.
    let word = if matches!(head, "1" | "2" | "3" | "4" | "5" | "6" | "*") {
        ""
    } else {
        head
    };
    Bare::Redirect { word, target }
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

    /// A redirect. An arm of [`Self::walk`], kept out of its frame.
    #[inline(never)]
    fn redirection_node(&mut self, node: Node<'_>, level: usize) {
        self.redirect(node);
        self.children(node, None, level);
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

    /// `$env:TF_CLI_ARGS = '-destroy'`: terraform reads the value as
    /// arguments of its command, in any later line that runs it, as `zip`
    /// reads `$env:ZIPOPT` (and `$env:ZIP`) as options. A value that is not
    /// a plain `=` of a string written out (`+=`, a variable) is only known
    /// when it runs.
    fn env_assignment(&mut self, node: Node<'_>) {
        let Some(left) = node.named_child(0) else {
            return;
        };
        let text = unit::text(&left, self.source).trim();
        let name = text
            .strip_prefix("${")
            .and_then(|rest| rest.strip_suffix('}'))
            .or_else(|| text.strip_prefix('$'))
            .unwrap_or(text);
        let Some(name) = name
            .get(..4)
            .filter(|head| head.eq_ignore_ascii_case("env:"))
            .and_then(|_| name.get(4..))
        else {
            return;
        };
        let zip = name.eq_ignore_ascii_case("ZIPOPT") || name.eq_ignore_ascii_case("ZIP");
        let node_options = name.eq_ignore_ascii_case("NODE_OPTIONS");
        let terraform = unit::argument_variable(name);
        let startup = startup::named_file(name);
        // `${env:BASH_FUNC_f%%} = '() { … }'`: a function a bash the line
        // starts defines.
        let function = startup::function_variable(name, true);
        if !zip && !node_options && terraform.is_none() && !startup && !function {
            return;
        }
        let name = name.to_string();
        let right = node.child_by_field_name("value");
        let plain = right.is_some_and(|right| {
            self.source
                .get(left.end_byte()..right.start_byte())
                .is_some_and(|between| between.trim() == "=")
        });
        let value = match right {
            Some(mut right) if plain => {
                while right.kind() != "string_literal" && right.named_child_count() == 1 {
                    match right.named_child(0) {
                        Some(only) => right = only,
                        None => break,
                    }
                }
                match self.expr(right) {
                    // A `~` a string starts with is a folder of that name,
                    // not the home directory, which PowerShell does not
                    // expand in a string (`$env:GIT_CONFIG_GLOBAL =
                    // '~\.gitconfig'`).
                    Arg::Known(text)
                        if right.kind() == "string_literal"
                            && terraform
                                .as_deref()
                                .is_some_and(|name| unit::SETTINGS_VARIABLES.contains(&name))
                            && unit::text(&right, self.source)
                                .trim_start_matches(['\'', '"', '@'])
                                .starts_with('~') =>
                    {
                        Arg::Known(format!(".\\{text}"))
                    }
                    known @ Arg::Known(_) if right.kind() == "string_literal" => known,
                    // `$env:BASH_ENV = $null` removes the variable, and so
                    // does `$env:PAGER = $null` (a command a program runs).
                    Arg::Null
                        if startup
                            || function
                            || terraform
                                .as_deref()
                                .is_some_and(|name| launch::command_variable(name).is_some()) =>
                    {
                        Arg::Null
                    }
                    _ => Arg::Unknown(unit::text(&node, self.source).to_string()),
                }
            }
            _ => Arg::Unknown(unit::text(&node, self.source).to_string()),
        };
        if let Some(name) = &terraform {
            self.split
                .note_ruby_pwd(name, unit::text(&node, self.source));
        }
        // `$env:BASH_ENV = 'x.sh'`: a bash the line starts runs the file
        // first.
        if startup || function {
            startup::environment(self.split, Some(&name), value, self.depth);
            return;
        }
        match terraform {
            Some(name) => self.split.note_argument_variable(name, value),
            // `$env:NODE_OPTIONS='--require ./x.js'`: every node a later
            // program starts loads it first.
            None if node_options => self.split.node_options.push(value),
            None => {
                let sure = self.split.sure();
                self.split.zip_env.set(&name, &value, true, sure);
            }
        }
    }

    /// `Set-Item env:TF_CLI_ARGS …`, `New-Item -Path Env:\TF_CLI_ARGS_apply
    /// …`: a variable terraform reads as arguments, set to a value the guard
    /// does not read, so a later `terraform apply` is only known when it
    /// runs (also `env:ZIPOPT` and `env:ZIP` for `zip`). A wildcard in the
    /// name may match one.
    ///
    /// A name with a wildcard may match any of them, and so may the name an
    /// item takes from a rename, a copy or a move of an `Env:` item
    /// (`Rename-Item Env:FOO npm_config_call`), or a plain name after the
    /// line may have gone to the `Env:` drive (`cd Env:; Set-Item
    /// npm_config_call …`). On the drive itself, `New-Item` makes the item
    /// `-Name` names (`New-Item -Path Env: -Name BASH_ENV`).
    fn env_item(&mut self, key: &str, args: &[Arg]) {
        let names = matches!(key, "set-item" | "new-item" | "set-content" | "add-content");
        let moves = matches!(key, "rename-item" | "copy-item" | "move-item");
        if !names && !moves {
            return;
        }
        let on_env = args.iter().any(|arg| {
            let lower = arg.text().trim_matches(['"', '\'']).to_ascii_lowercase();
            lower.starts_with("env:") || lower.contains(":env:")
        });
        // A plain word is a name on `Env:` when the cmdlet moves an item of
        // it (the new name) or the line may be there.
        let plain = (moves && on_env) || self.env_location;
        let rest = |lower: &str| {
            lower
                .strip_prefix("env:")
                .or_else(|| lower.split_once(":env:").map(|(_, rest)| rest))
                .map(|rest| rest.trim_start_matches(['\\', '/']).to_string())
        };
        // `New-Item -Path Env: -Name BASH_ENV`: on the drive itself, the
        // item `-Name` names.
        let mut named = Vec::new();
        if key == "new-item"
            && args.iter().any(|arg| {
                let lower = arg.text().trim_matches(['"', '\'']).to_ascii_lowercase();
                rest(&lower).is_some_and(|rest| rest.is_empty())
            })
        {
            let params = Params::cmdlet(args, &NEW_ITEM);
            named.extend(params.values(&["name"]));
        }
        let words = args.iter().map(|arg| (arg, false));
        for (arg, given) in words.chain(named.into_iter().map(|arg| (arg, true))) {
            let text = arg.text();
            let lower = text.trim_matches(['"', '\'']).to_ascii_lowercase();
            let name = match rest(&lower) {
                Some(rest) => rest,
                None if (plain || given) && !text.starts_with('-') => lower.clone(),
                None => continue,
            };
            let name = name.as_str();
            let value = Arg::Unknown(text.to_string());
            self.env_name_unread(name, arg.known().is_none(), &value, true);
        }
    }

    /// A variable the guard does not read the value of is set to `value`
    /// (`Set-Item`, `New-Item`, a table of `Start-Process`): the name written
    /// `name`, or only known when it runs (`unknown`, and any variable may be
    /// it), which may be a wildcard. The file a shell runs first
    /// (`BASH_ENV`) is noted for every shell the line starts when `startup`.
    fn env_name_unread(&mut self, name: &str, unknown: bool, value: &Arg, startup: bool) {
        let pattern = name.contains(['*', '?', '[']);
        let is = |special: &str| {
            unknown
                || special.eq_ignore_ascii_case(name)
                || (pattern && glob::matches(name, special, Flavour::Windows, true))
        };
        let mut argument = unit::argument_variable(name);
        if argument.is_none() && (unknown || pattern) {
            argument = Some("TF_CLI_ARGS".to_string());
        }
        if let Some(name) = argument {
            self.split.note_argument_variable(name, value.clone());
        }
        if is("npm_config_call") && !unit::npm_call(name) {
            self.split
                .note_argument_variable("npm_config_call".to_string(), value.clone());
        }
        // A name only known when it runs may be the config git reads.
        if is(unit::GIT_CONFIG_PARAMETERS)
            && !unit::GIT_CONFIG_PARAMETERS.eq_ignore_ascii_case(name)
        {
            self.split
                .note_argument_variable(unit::GIT_CONFIG_PARAMETERS.to_string(), value.clone());
        }
        if is("NODE_OPTIONS") {
            self.split.node_options.push(value.clone());
        }
        // `Set-Item Env:BASH_ENV x.sh`: a bash the line starts runs the
        // file first.
        for variable in ["BASH_ENV", startup::SH_ENV] {
            if startup && is(variable) {
                startup::environment(self.split, Some(variable), value.clone(), self.depth);
            }
        }
        // `Set-Item Env:BASH_FUNC_f%% …`: a function a bash it starts
        // defines, of a body the guard does not read (a wildcard may match
        // the name of one).
        if startup && (startup::function_variable(name, true) || (pattern && is("BASH_FUNC_f%%"))) {
            let name = if pattern { "BASH_FUNC_f%%" } else { name };
            startup::environment(self.split, Some(name), value.clone(), self.depth);
        }
        for zip in ["ZIPOPT", "ZIP"] {
            if is(zip) {
                let sure = self.split.sure();
                self.split.zip_env.set(zip, value, true, sure);
            }
        }
    }

    /// `Start-Process bash -Environment @{ BASH_ENV = 'x.sh' }` (PowerShell
    /// 7.4): the program it starts runs with the variables of the table set,
    /// so a `BASH_ENV` or `ENV` among them names a file the shell it starts
    /// runs first, for that program alone (see [`startup::entry`]). A table
    /// not written out, and a key only known when it runs, may set
    /// `BASH_ENV`.
    fn start_environment(&mut self, node: Node<'_>, unit: &mut Unit) {
        let Some(elements) = node.child_by_field_name("command_elements") else {
            return;
        };
        let mut cursor = elements.walk();
        let words: Vec<Node<'_>> = elements
            .named_children(&mut cursor)
            .filter(|word| !matches!(word.kind(), "command_argument_sep" | "comment"))
            .collect();
        let mut set = Vec::new();
        for (at, word) in words.iter().enumerate() {
            if word.kind() != "command_parameter" {
                continue;
            }
            let typed = unit::text(word, self.source)
                .trim_start_matches('-')
                .trim_end_matches(':')
                .to_ascii_lowercase();
            if Param::resolve(&typed, &START_PROCESS)
                .is_none_or(|param| param.name != "environment")
            {
                continue;
            }
            let Some(&value) = words.get(at + 1) else {
                continue;
            };
            let table = blocks::unwrap(value);
            let body = (table.kind() == "hash_literal_expression")
                .then(|| table.named_child(0))
                .flatten();
            let Some(body) = body else {
                if table.kind() != "hash_literal_expression" {
                    set.push((
                        None,
                        Arg::Unknown(unit::text(&value, self.source).to_string()),
                    ));
                }
                continue;
            };
            let mut cursor = body.walk();
            for entry in body.named_children(&mut cursor) {
                let mut cursor = entry.walk();
                let parts: Vec<Node<'_>> = entry.named_children(&mut cursor).collect();
                let key = parts.first().and_then(|key| key.named_child(0));
                let name = key.and_then(|key| match key.kind() {
                    "simple_name" => Some(unit::text(&key, self.source).to_string()),
                    _ => blocks::plain_text(blocks::unwrap(key), self.source),
                });
                let value = parts.last().filter(|value| {
                    entry.kind() == "hash_entry" && value.kind() != "key_expression"
                });
                let value = match value {
                    Some(value) => self.environment_value(*value),
                    None => Arg::Unknown(unit::text(&entry, self.source).to_string()),
                };
                set.push((name, value));
            }
        }
        // `NODE_OPTIONS` is node's: the program it starts is judged by it
        // when it is node, a runner that starts it, a shell or a wrapper
        // that starts programs, or only known when it runs.
        let starts_node = launch::starts_node(unit);
        for (name, value) in set {
            // The program it starts reads the others from its environment
            // too (`TF_CLI_ARGS`, `ZIPOPT`, a command a variable names): a
            // name only known when it runs may be any of them.
            match &name {
                Some(name) if !starts_node && name.eq_ignore_ascii_case("NODE_OPTIONS") => {}
                Some(name) if !startup::named_file(name) => {
                    self.split
                        .note_variable(name, value.clone(), true, self.depth);
                }
                Some(_) => {}
                None => self.env_name_unread("", true, &value, false),
            }
            if let Some(entry) = startup::entry(self.split, name.as_deref(), value) {
                if !startup::push(&mut unit.startup, entry.clone()) {
                    self.split.add_startup(entry);
                }
            }
        }
    }

    /// Read which variables that name a place the line may change through
    /// the session's own drives, before any of its paths is read: `Set-Item
    /// Env:TEMP ~`, `Remove-Item Env:TEMP` and `cd Env:; Set-Item TEMP ~`
    /// change `$env:TEMP`, and `Set-Item Variable:HOME C:\x` changes
    /// `$HOME`, so each is then only known when it runs (see
    /// [`Split::reassign`]), here and in a cmd the line starts.
    ///
    /// Each word is read as the walk reads it, its escapes and quotes taken
    /// off (`` Env`:TEMP ``, a here-string), and only where a cmdlet changes
    /// an item: the paths and names of an item or content cmdlet, and what
    /// the stages before it in its pipeline hand it. A read (`Test-Path
    /// Env:CI`, `Get-ChildItem Env:`) changes nothing. A name written out
    /// changes that variable, a wildcard each it matches, and a word only
    /// known when it runs may be on either drive and change any. A plain
    /// name is an item of a drive when the line may have gone there (`cd
    /// Env:`) or the cmdlet moves an item of it (`Rename-Item Env:FOO
    /// TEMP`). A location cmdlet's folder on one of them puts the line
    /// there, where a plain name may also set what a program reads as its
    /// arguments (see [`Walker::env_item`]).
    fn session_changes(&mut self, root: Node<'_>) {
        let mut commands = Vec::new();
        let mut chains = Vec::new();
        unit::for_each_node(root, |node| match node.kind() {
            "command" => commands.push(node),
            "pipeline_chain" => chains.push(node),
            _ => {}
        });
        let mut location = [false; 2];
        // Each item cmdlet's words that may name an item, and whether it
        // moves one.
        let mut changes: Vec<(Vec<Arg>, bool)> = Vec::new();
        // The item cmdlets, by node, for the stages before them.
        let mut changing = HashSet::new();
        for node in commands {
            for key in self.session_keys(node) {
                if names_location(&key) {
                    for arg in self.plain_args(node, Some(&key)) {
                        if let Some((drive, _)) = arg.known().and_then(session_drive) {
                            location[drive as usize] = true;
                        }
                    }
                    continue;
                }
                let Some(shape) = ItemChange::of(&key) else {
                    continue;
                };
                let args = self.plain_args(node, Some(&key));
                changes.push((shape.words(&args), shape == ItemChange::Moves));
                changing.insert(node.id());
            }
        }
        // `Get-ChildItem Env:TE* | Remove-Item`: what a listing before an
        // item cmdlet names, written out, is what it changes.
        for chain in chains {
            let mut cursor = chain.walk();
            let stages: Vec<Node<'_>> = chain
                .named_children(&mut cursor)
                .filter(|stage| stage.kind() == "command")
                .collect();
            let Some(last) = stages
                .iter()
                .rposition(|stage| changing.contains(&stage.id()))
            else {
                continue;
            };
            for &stage in &stages[..last] {
                let key = self.command_key(stage);
                let args = self.plain_args(stage, key.as_deref());
                let words = Params::read(&args)
                    .positional
                    .into_iter()
                    .filter(|arg| arg.known().is_some())
                    .cloned()
                    .collect();
                changes.push((words, false));
            }
        }
        let mut changed = SessionChanges::default();
        for (words, moves) in &changes {
            let on = |drive: Session| {
                words.iter().any(|word| {
                    word.known()
                        .and_then(session_drive)
                        .is_some_and(|(on, _)| on == drive)
                })
            };
            let plain: Vec<Session> = Session::BOTH
                .into_iter()
                .filter(|&drive| location[drive as usize] || (*moves && on(drive)))
                .collect();
            for word in words {
                let Some(text) = word.known() else {
                    for drive in Session::BOTH {
                        changed.all(self.split, drive);
                    }
                    continue;
                };
                match session_drive(text) {
                    Some((drive, name)) => changed.name(self.split, drive, &name),
                    // A plain name, not a path that goes elsewhere (`~\\x`,
                    // `..\\x`): the drives hold no folders.
                    None if !plain.is_empty() => {
                        let name = text.to_ascii_lowercase();
                        let name = name
                            .strip_prefix(".\\")
                            .or_else(|| name.strip_prefix("./"))
                            .unwrap_or(&name);
                        if !name.contains([':', '\\', '/']) && !name.starts_with('~') {
                            for &drive in &plain {
                                changed.name(self.split, drive, name);
                            }
                        }
                    }
                    None => {}
                }
            }
        }
        self.env_location = location[Session::Environment as usize];
        self.variable_location = location[Session::Variables as usize];
    }

    /// The keys of the command `node` may run: its own, and each the line
    /// sets its name to stand for (see [`Walker::readings`]).
    fn session_keys(&mut self, node: Node<'_>) -> Vec<String> {
        let Some(name) = node.child_by_field_name("command_name") else {
            return Vec::new();
        };
        let program = self.name(name);
        let Some(program) = program.known() else {
            return Vec::new();
        };
        let mut keys = vec![unit::key(program, Shell::PowerShell)];
        let aliases = &mut self.split.powershell_aliases;
        if !aliases.is_empty() && !aliases.exhausted() {
            let resolved = aliases.resolve(program);
            keys.extend(
                resolved
                    .commands
                    .iter()
                    .map(|command| unit::key(command, Shell::PowerShell)),
            );
        }
        keys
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

    /// Whether a function definition is named as a location cmdlet
    /// (`function Pop-Location { }`, `function global:popd { }`).
    fn names_location(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let name = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == "function_name");
        name.is_some_and(|name| names_location(unit::text(&name, self.source)))
    }

    /// A move of the session (or of its process) to a place the guard cannot
    /// read: the line is then only known to be somewhere when it runs. It is
    /// added as a `Set-Location` there, which the walk follows as it does any.
    fn moves_unknown(&mut self, node: Node<'_>) {
        let target = Arg::Unknown(unit::text(&node, self.source).to_string());
        self.location_unit("Set-Location", vec![target]);
    }

    /// Add a location cmdlet a .NET call stands for, with `args`.
    fn location_unit(&mut self, cmdlet: &str, args: Vec<Arg>) {
        let unit = Unit::new(
            Shell::PowerShell,
            Arg::Known(cmdlet.to_string()),
            args,
            None,
        );
        launch::add(self.split, unit, self.depth);
    }

    /// A call of a method of the session's paths (`$ExecutionContext
    /// .SessionState.Path`), or of the process's folder
    /// (`[IO.Directory]::SetCurrentDirectory`), that moves the line or keeps
    /// its location stacks: it is the location cmdlet it stands for, with the
    /// string it is given when that is written out. Called on another object
    /// (a variable that may hold the paths), the place, or the stack, is only
    /// known when it runs. True when `method` is one of them.
    fn location_call(
        &mut self,
        method: &str,
        object: &str,
        node: Node<'_>,
        children: &[Node<'_>],
    ) -> bool {
        if matches!(method, "setcurrentdirectory" | "set_currentdirectory") {
            self.moves_unknown(node);
            return true;
        }
        if !matches!(
            method,
            "setlocation" | "poplocation" | "pushcurrentlocation" | "setdefaultlocationstack"
        ) {
            return false;
        }
        let call = unit::text(&node, self.source);
        let paths = object.ends_with("sessionstate.path");
        // The string given first, when one is given.
        let given = blocks::first_argument(children).map(|_| {
            match blocks::first_string(children).map(|string| self.string(string)) {
                Some(Arg::Known(text)) if paths && !text.starts_with('-') => Arg::Known(text),
                _ => Arg::Unknown(call.to_string()),
            }
        });
        let stack = |given: Option<Arg>| {
            given.map_or_else(Vec::new, |name| {
                vec![Arg::Known("-StackName".to_string()), name]
            })
        };
        match method {
            "setlocation" => {
                let target = given.unwrap_or_else(|| Arg::Unknown(call.to_string()));
                self.location_unit("Set-Location", vec![target]);
            }
            // On another object the stack is not known: popping from it
            // leaves every stack unknown, and the line only known.
            _ if !paths => {
                let unknown = Some(Arg::Unknown(call.to_string()));
                self.location_unit("Pop-Location", stack(unknown));
            }
            "poplocation" => self.location_unit("Pop-Location", stack(given)),
            "pushcurrentlocation" => self.location_unit("Push-Location", stack(given)),
            _ => self.location_unit(
                "Set-Location",
                stack(Some(
                    given.unwrap_or_else(|| Arg::Unknown(call.to_string())),
                )),
            ),
        }
        true
    }

    /// A word that may be a redirect, which the guard cannot place.
    fn unclear_redirect(&mut self, node: Node<'_>) {
        self.split.problem(
            Rule::Unknown,
            "has a word that may be a redirect the guard cannot read",
            Some(unit::text(&node, self.source)),
        );
    }

    /// One part of a command (see [`Self::command_children`]).
    fn command_child(&mut self, child: Node<'_>, level: usize, state: &mut Redirects) {
        let kind = child.kind();
        let text = unit::text(&child, self.source);
        // A parameter after a `1>` (`1> --hard`) may or may not be the file
        // it writes: the guard keeps it an argument and cannot place the
        // redirect.
        if state.pending && kind == "command_parameter" {
            state.pending = false;
            self.unclear_redirect(child);
        }
        // The file a `1>` is followed by.
        let target = state.pending && !matches!(kind, "command_argument_sep" | "comment");
        let bare = match kind {
            "generic_token" | "command_parameter" if !target => bare_redirect(text),
            // A name or a list that holds a `>` (`echo>f`, `x>a,b`).
            // Also after `&` or `.`, where the name is wrapped in a
            // `command_name_expr`.
            "command_name" | "command_name_expr" if !target && text.contains('>') => Bare::Unclear,
            "array_literal_expression" if !target => {
                let mut arrow = false;
                unit::for_each_node(child, |inner| {
                    arrow |= inner.kind() == "generic_token"
                        && unit::text(&inner, self.source).contains('>');
                });
                if arrow {
                    Bare::Unclear
                } else {
                    Bare::Plain
                }
            }
            _ => Bare::Plain,
        };
        if bare == Bare::Unclear {
            self.unclear_redirect(child);
        }
        if kind != "redirection" && !target && !matches!(bare, Bare::Redirect { .. }) {
            // A job's block is read once the rest of the command is.
            if let Some(blocks) = state.job.as_mut().filter(|_| is_script_block(child)) {
                blocks.push(child.id());
                return;
            }
            self.walk(child, None, level);
            self.moved_on(state);
            return;
        }
        // The units of the arguments walked since the last redirect: each
        // is read once, however many redirects there are.
        let len = self.split.units.len();
        state.moved |= self.split.moves_in(state.seen..len);
        state.seen = len;
        let from = if let Some(mover) = state.then {
            self.split.opens_moved_on(mover)
        } else if state.moved {
            OpensFrom::Line
        } else {
            self.split.starts_in(state.own.clone(), true)
        };
        let outer = self.split.open_from(from);
        match bare {
            Bare::Redirect { target: "", .. } => state.pending = true,
            Bare::Redirect { target, .. } => {
                let file = self.glued_target(target);
                // The file is the end of the word (`1>..\x.txt`).
                let end = child.end_byte();
                let word = self.spot(end.saturating_sub(target.len())..end, &file, true);
                self.split.write_at(Shell::PowerShell, file, word);
            }
            _ if target => {
                state.pending = false;
                let file = self.expr(child);
                let word = self.spot(child.byte_range(), &file, true);
                self.split.write_at(Shell::PowerShell, file, word);
                self.walk(child, None, level);
            }
            _ => self.walk(child, None, level),
        }
        self.split.open_from(outer);
        self.moved_on(state);
    }

    /// Once what the command's parts run has moved the line, the rest is
    /// read from where it went, and the command moves it on from there once
    /// all is read (see [`Split::step_out`]).
    fn moved_on(&mut self, state: &mut Redirects) {
        if state.at_start && self.split.moved_since_start() {
            state.at_start = false;
            state.then = self.split.step_out();
        }
    }

    /// The file glued to a redirect operator (`..\x.txt` in `1>..\x.txt`):
    /// a variable by itself is read as one, and anything else with a `$` in
    /// it is only known when it runs.
    fn glued_target(&self, text: &str) -> Arg {
        if !text.contains('$') {
            Arg::Known(unescape(text))
        } else if text
            .strip_prefix('$')
            .is_some_and(|name| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        {
            self.variable(text)
        } else {
            Arg::Unknown(text.to_string())
        }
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

    /// The programs a command named `program` may run: the name itself
    /// first, then each command the line sets it to stand for, by a key of
    /// its own. A name the line sets to a command or a function body only
    /// known when it runs makes the command unknown.
    fn readings(&mut self, program: &Arg, node: Node<'_>) -> Vec<Arg> {
        let mut readings = vec![program.clone()];
        let Some(name) = program.known() else {
            return readings;
        };
        if self.split.powershell_aliases.is_empty() || self.split.powershell_aliases.exhausted() {
            return readings;
        }
        let resolved = self.split.powershell_aliases.resolve(name);
        let text = unit::text(&node, self.source);
        if resolved.unknown {
            self.split.problem(
                Rule::Unknown,
                "runs an alias the line sets to a command only known when it runs",
                Some(text),
            );
        }
        if resolved.function {
            self.split.problem(
                Rule::Unknown,
                "runs a function the line sets to a block only known when it runs",
                Some(text),
            );
        }
        for command in &resolved.commands {
            if let Some(first) = self.split.powershell_aliases.reading() {
                if first {
                    self.split.problem(
                        Rule::Unreadable,
                        "runs commands through more aliases than the guard reads",
                        Some(text),
                    );
                }
                break;
            }
            readings.push(Arg::Known(command.clone()));
        }
        readings
    }

    /// The unit `node` runs when its program is `program`; its key. `first`
    /// is false for each reading after the first, which reads again only what
    /// the program changes.
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    fn reading(
        &mut self,
        node: Node<'_>,
        stage: Option<Stage>,
        program: Arg,
        first: bool,
    ) -> Option<String> {
        let mut args = Vec::new();
        let mut shapes = Vec::new();
        // Whether an argument is a download, as `iex (iwr url)` runs one.
        let mut downloads = false;
        let program_key = program
            .known()
            .map(|program| unit::key(program, Shell::PowerShell));
        // Whether the last word was a redirect operator alone (`1>`).
        let mut file_next = false;
        // A parameter that ends in a `$`, as its start, its end and the index
        // of its argument: what comes right after it is the rest of its word.
        let mut dangling: Option<(usize, usize, usize)> = None;
        // Where the element before ends, when no separator follows it.
        let mut last_end: Option<usize> = None;
        // Whether the element before is an argument, not a parameter: a word
        // that starts with a comma goes on its list.
        let mut after_argument = false;
        let native = !program_key.as_deref().is_some_and(is_cmdlet);
        // Where a colon between two words with no space on either side ends:
        // a native program is handed `${HOME}:/app` as one word.
        let mut colon: Option<usize> = None;
        // The words of the program and of each argument, in step with
        // `args`, for the first reading of the name.
        let keep = first && self.split.placing.is_some();
        let program_word = node
            .child_by_field_name("command_name")
            .filter(|_| keep)
            .and_then(|name| self.spot(name.byte_range(), &program, true));
        let mut words: Vec<Option<usize>> = Vec::new();
        if let Some(elements) = node.child_by_field_name("command_elements") {
            let mut cursor = elements.walk();
            for element in elements.named_children(&mut cursor) {
                let before = args.len();
                let glued = colon.take().is_some_and(|end| end == element.start_byte());
                // Whether the element holds more than the word it is read as.
                let mut apart = false;
                'element: {
                    // `--%` passes the rest verbatim, but only up to a `|`: the
                    // grammar runs it to the end of the line, so what follows the
                    // pipe is read again as the next command.
                    let source = unit::text(&element, self.source);
                    if let Some(verbatim) = source.strip_prefix("--%") {
                        let (own, rest) = verbatim
                            .split_once('|')
                            .map_or((verbatim, None), |(own, rest)| (own, Some(rest)));
                        // The words are handed on as written but for `%NAME%`,
                        // which PowerShell puts the environment variable in, and
                        // the program splits them by its own rules. `cmd` puts
                        // the variables in itself, and is read so.
                        let key = program_key.as_deref().unwrap_or_default();
                        for word in native::words(key, &args, own) {
                            args.push(if key == "cmd" {
                                Arg::Known(word)
                            } else {
                                self.environment(&word)
                            });
                            shapes.push(blocks::Shape::default());
                        }
                        if let Some(rest) = rest.filter(|_| first) {
                            unit::script(self.split, rest, Shell::PowerShell, self.depth + 1);
                        }
                        break 'element;
                    }
                    // A native program is not handed `$null` at all: the
                    // arguments after it move up (`git $null push` is `git
                    // push`). A cmdlet binds it, and a string that holds it is a
                    // value.
                    if native && self.is_null(element) {
                        break 'element;
                    }
                    // A `1>` word and the file after it are a redirect, not
                    // arguments (see `command_child`).
                    // A parameter is not taken for the file (see `command_child`):
                    // it stays an argument.
                    if file_next && element.kind() == "command_parameter" {
                        file_next = false;
                    } else if file_next
                        && !matches!(element.kind(), "command_argument_sep" | "comment")
                    {
                        file_next = false;
                        break 'element;
                    }
                    if matches!(element.kind(), "generic_token" | "command_parameter") {
                        if let Bare::Redirect { word, target } = bare_redirect(source) {
                            if !word.is_empty() {
                                args.push(Arg::Known(unescape(word)));
                                shapes.push(blocks::Shape::default());
                            }
                            file_next = target.is_empty();
                            apart = true;
                            break 'element;
                        }
                    }
                    downloads |= self.downloads(element);
                    // `--execute=$(…)` and `--execute=${q}`: the grammar ends the
                    // parameter at its `$`, and the rest of the word is the next
                    // element. They are one word, which is only known when it
                    // runs.
                    if let Some((start, end, index)) = dangling.take() {
                        if end == element.start_byte()
                            && matches!(
                                element.kind(),
                                "parenthesized_expression" | "script_block_expression"
                            )
                        {
                            let whole = self.source.get(start..element.end_byte());
                            if let (Some(slot), Some(whole)) = (args.get_mut(index), whole) {
                                *slot = joined_dollar(
                                    whole,
                                    end - start,
                                    element.kind() == "parenthesized_expression",
                                );
                            }
                            break 'element;
                        }
                    }
                    if element.kind() == "command_parameter" && ends_in_dollar(source) {
                        dangling = Some((element.start_byte(), element.end_byte(), args.len()));
                    }
                    match element.kind() {
                        "command_argument_sep" => {
                            let text = unit::text(&element, self.source);
                            if text.contains(':') {
                                attach_colon(&mut args);
                                if native
                                    && text == ":"
                                    && after_argument
                                    && last_end == Some(element.start_byte())
                                {
                                    colon = Some(element.end_byte());
                                }
                            }
                        }
                        "redirection" | "comment" => {}
                        "array_literal_expression" => {
                            let mut items = element.walk();
                            for (index, item) in element.named_children(&mut items).enumerate() {
                                self.push_element(
                                    &mut args,
                                    &mut shapes,
                                    item,
                                    program_key.as_deref(),
                                    index > 0,
                                );
                            }
                        }
                        _ => {
                            // `Name, @{e=$b}`: the grammar reads a word with the
                            // comma after it, and what follows is the next item
                            // of the same list.
                            let joined = last_end
                                .and_then(|end| self.source.get(end..element.start_byte()))
                                .is_some_and(|between| between.trim() == ",");
                            // `x ,~` and `,~`: a comma after a space is the
                            // start of the grammar's next word, but it puts the
                            // word on the list of the argument before, or starts
                            // a list of one, and is not part of it.
                            let item = source.trim_start_matches(',');
                            let bare =
                                matches!(element.kind(), "generic_token" | "command_parameter");
                            if element.kind() == "generic_token" && item.len() < source.len() {
                                args.push(comma_item(item, source));
                                shapes.push(self.shape(element, after_argument));
                            } else if let Some(items) = bare.then(|| comma_items(source)).flatten()
                            {
                                // `--post-file=.env,x`: the grammar reads the word
                                // whole, but PowerShell ends a bare word at a
                                // comma, and hands each item on as an argument.
                                for (index, item) in items.into_iter().enumerate() {
                                    let arg = attached_path(item, self.split)
                                        .unwrap_or_else(|| comma_item(item, item));
                                    shapes.push(if index == 0 {
                                        self.shape(element, joined)
                                    } else {
                                        blocks::Shape {
                                            joined: true,
                                            plain: arg.known().is_some(),
                                            ..blocks::Shape::default()
                                        }
                                    });
                                    args.push(arg);
                                }
                            } else {
                                self.push_element(
                                    &mut args,
                                    &mut shapes,
                                    element,
                                    program_key.as_deref(),
                                    joined,
                                );
                            }
                        }
                    }
                    if !matches!(element.kind(), "command_argument_sep" | "comment") {
                        after_argument =
                            !matches!(element.kind(), "command_parameter" | "redirection");
                    }
                    last_end =
                        (element.kind() != "command_argument_sep").then(|| element.end_byte());
                }
                // `${HOME}:/app`: the word before, the colon and this one are
                // one word, with the colon in it.
                if glued && before > 0 && args.len() > before && shapes.len() == args.len() {
                    let next = args.remove(before);
                    shapes.remove(before);
                    if let Some(word) = args.get_mut(before - 1) {
                        *word = match (&*word, &next) {
                            (Arg::Known(first), Arg::Known(second)) => {
                                Arg::Known(format!("{first}:{second}"))
                            }
                            (first, second) => {
                                Arg::Unknown(format!("{}:{}", first.text(), second.text()))
                            }
                        };
                    }
                }
                // The words the element was read as, for the ranges of the
                // line's findings: the element is one word when it was read
                // as one argument.
                if keep {
                    let made = args.get(before..).unwrap_or_default().to_vec();
                    let whole = made.len() == 1 && !apart;
                    // An argument the element changed before it (`-Path:`)
                    // is no longer its word's.
                    words.resize(before, None);
                    for arg in &made {
                        words.push(self.spot(element.byte_range(), arg, whole));
                    }
                }
            }
        }
        // `$PSDefaultParameterValues['Remove-Item:Path'] = '~'`: a parameter
        // the command does not name may come from a default value, a block
        // or a type file among them.
        if let Some(key) = program_key.as_deref() {
            self.give_defaults(key, &mut args, &mut shapes);
        }
        // Whether a `ForEach-Object` calls a method that stops a process on
        // each item (`% Kill`).
        let mut stops = false;
        if let Some(program) = program.known() {
            let key = unit::key(program, Shell::PowerShell);
            stops = blocks::check(
                self.split,
                &key,
                &args,
                &shapes,
                unit::text(&node, self.source),
                self.depth,
            );
        }
        // Inside a `ForEach-Object` block, a command takes its place in the
        // pipeline the block is a stage of.
        let stage = stage.or(self.item);
        let mut unit = Unit::new(Shell::PowerShell, program, args, stage);
        if keep {
            // The arguments a default value gives have no word of the line.
            words.resize(unit.args.len(), None);
            unit.words = crate::located::Worded::new(program_word, words);
        }
        if shapes.len() == unit.args.len() {
            unit.joined = shapes.iter().map(|shape| shape.joined).collect();
        }
        let key = unit.key();
        unit.names = Some(self.command_variables(node, key.as_deref(), &unit.args));
        if let Some(key) = key.as_deref() {
            self.env_item(key, &unit.args);
        }
        unit.downloaded = downloads && key.as_deref() == Some("invoke-expression");
        // `& x` and `. x` run the path `x` names.
        unit.called = node
            .child(0)
            .is_some_and(|first| first.kind() == "command_invokation_operator");
        // A block or a script run by a name only known when it runs (`& $b`)
        // may move the session; one written out (`& { … }`) is read.
        unit.relocates = key.is_none()
            && !node
                .child_by_field_name("command_name")
                .is_some_and(names_block);
        // The processes a `Stop-Process` is handed by a listing in its own
        // arguments: `-InputObject (Get-Process)`.
        if key.as_deref() == Some("stop-process") {
            if let Some(elements) = node.child_by_field_name("command_elements") {
                unit.listings = self.listings(elements);
                unit.unread_item = self.item.is_some() && self.unread_item(elements);
                unit.listed = shapes.iter().map(|shape| shape.listing).collect();
            }
        }
        // A block known only when it runs (`-Action $block`, an action given
        // by position or in a splat) is a script the guard cannot read, run
        // by the event.
        if let Some(key) = key.as_deref().filter(|key| EVENTS.contains(key)) {
            if self.action_unread(node, key) {
                self.split.problem(
                    Rule::Unknown,
                    "runs an event action only known when it runs",
                    Some(unit::text(&node, self.source)),
                );
            }
        }
        // The variables of its table are the started program's only.
        let scope = (key.as_deref() == Some("start-process")).then(|| {
            let scope = self.split.variables_mark();
            self.start_environment(node, &mut unit);
            scope
        });
        // `Start-Process -RedirectStandardOutput f` writes the program's
        // output to `f`, as a redirect does.
        if key.as_deref() == Some("start-process") {
            let params = Params::start_process(&unit.args);
            let files: Vec<Arg> = params
                .values(&["redirectstandardoutput", "redirectstandarderror"])
                .into_iter()
                .cloned()
                .collect();
            for file in files {
                self.split.write(Shell::PowerShell, file);
            }
        }
        let at = unit.stage;
        launch::add(self.split, unit, self.depth);
        if let Some(scope) = scope {
            self.split.leave_variables(&scope);
        }
        if stops {
            // `ForEach-Object Kill` stops each process it is handed, as a
            // `Stop-Process` that is given them does.
            self.stop_unit(vec![Arg::Input], Vec::new(), Vec::new(), at);
        }
        key
    }

    /// Add the `Stop-Process` a method that stops a process stands for
    /// (`(Get-Process node).Kill()`, `$_.Terminate()`, `% Kill`): it is
    /// judged as one given the same processes, by its `args`, which of them
    /// hold a `Get-Process` listing (`listed`) and what the listings are.
    fn stop_unit(
        &mut self,
        args: Vec<Arg>,
        listed: Vec<bool>,
        listings: Vec<Listing>,
        stage: Option<Stage>,
    ) {
        let mut unit = Unit::new(
            Shell::PowerShell,
            Arg::Known("Stop-Process".to_string()),
            args,
            stage,
        );
        unit.listed = listed;
        unit.listings = listings;
        launch::add(self.split, unit, self.depth);
    }

    /// A call of a method that stops a process (see [`blocks::stops_process`])
    /// on the first of `children`, the object. It is judged as a
    /// `Stop-Process` of that object: the processes a `Get-Process` listing
    /// gives, the item of a `ForEach-Object` block, or a process picked by
    /// an id written out (`[Process]::GetProcessById(1234)`); an object
    /// the guard cannot trace to one of those is any process.
    fn stop_call(&mut self, node: Node<'_>, children: &[Node<'_>]) {
        let Some(object) = children.first() else {
            return;
        };
        let text = unit::text(object, self.source);
        if object.kind() == "variable" && self.is_item(text) {
            self.stop_unit(vec![Arg::Input], Vec::new(), Vec::new(), self.item);
        } else if self.holds.contains(&object.id()) {
            let listings = self.listings(node);
            self.stop_unit(
                vec![Arg::Unknown(text.to_string())],
                vec![true],
                listings,
                None,
            );
        } else if let Some(id) = process_by_id(text) {
            self.stop_unit(vec![Arg::Known(id)], vec![false], Vec::new(), None);
        } else {
            self.stop_unit(
                vec![Arg::Unknown(text.to_string())],
                vec![false],
                Vec::new(),
                None,
            );
        }
    }

    /// Add what an element stands for to `args`, and one shape to `shapes` for
    /// each argument, so the two stay in step: the element's own shape goes
    /// with the first argument, and any more it stands for (the three of a
    /// `Where-Object` name filter) are plain.
    fn push_element(
        &self,
        args: &mut Vec<Arg>,
        shapes: &mut Vec<blocks::Shape>,
        element: Node<'_>,
        program: Option<&str>,
        joined: bool,
    ) {
        // `$p = @{ Path = 'x' }; Set-Content @p`: a splat of a table the
        // line writes out binds the parameters it holds.
        if let Some(table) = self.variables.splat(element, self.source) {
            for (name, value) in table {
                args.push(Arg::Known(format!("-{name}")));
                args.push(Arg::Known(value.clone()));
                shapes.push(blocks::Shape::default());
                shapes.push(blocks::Shape::default());
            }
            return;
        }
        let made = self.element_args(element, program);
        for (at, arg) in made.into_iter().enumerate() {
            shapes.push(if at == 0 {
                self.shape(element, joined)
            } else {
                blocks::Shape::default()
            });
            args.push(arg);
        }
    }

    /// The arguments an element stands for: one, or three when it is the
    /// block of a `Where-Object` that only compares a process's name
    /// (`{ $_.ProcessName -eq 'node' }`), read as `ProcessName -eq node`.
    fn element_args(&self, element: Node<'_>, program: Option<&str>) -> Vec<Arg> {
        // A value a `Stop-Process` in a block builds on `$_`: the item, when
        // it unwraps to the item or one of the process's own members, and
        // only known when it runs for anything else.
        if program == Some("stop-process") && self.item.is_some() {
            match self.item_use(element) {
                ItemUse::Absent => {}
                ItemUse::Own => return vec![Arg::Input],
                ItemUse::Other => {
                    return vec![Arg::Unknown(unit::text(&element, self.source).to_string())]
                }
            }
        }
        if program == Some("where-object") && is_script_block(element) {
            if let Some(filter) = self.name_filter(element) {
                return filter.to_vec();
            }
        }
        // `Start-Process psql -ArgumentList @('-c', '…')`: an array of
        // strings is its items, as a comma list is.
        if program == Some("start-process") {
            let mut array = element;
            while array.kind() == "unary_expression" && array.named_child_count() == 1 {
                match array.named_child(0) {
                    Some(inner) => array = inner,
                    None => break,
                }
            }
            if array.kind() == "array_expression" {
                if let Some(items) = self.literal_array(array) {
                    return items;
                }
            }
        }
        vec![self.expr(element)]
    }

    /// The items of `@( … )` when each is a string whose value is known
    /// (`@('-c', 'SELECT 1')`); `None` for anything else in it.
    fn literal_array(&self, array: Node<'_>) -> Option<Vec<Arg>> {
        let mut items = Vec::new();
        let mut plain = true;
        unit::for_each_node(array, |node| {
            if !node.is_named() || node.id() == array.id() {
                return;
            }
            match node.kind() {
                "string_literal" => items.push(self.expr(node)),
                "statement_list"
                | "pipeline"
                | "pipeline_chain"
                | "logical_expression"
                | "bitwise_expression"
                | "comparison_expression"
                | "additive_expression"
                | "multiplicative_expression"
                | "format_expression"
                | "range_expression"
                | "array_literal_expression"
                | "unary_expression"
                | "verbatim_string_characters"
                | "expandable_string_literal" => {}
                _ => plain = false,
            }
        });
        (plain && items.iter().all(|item| matches!(item, Arg::Known(_)))).then_some(items)
    }

    /// How a value uses `$_`, the item of a `ForEach-Object` block: not at
    /// all; as the item or one of the process's own members (`.Id`, `.Name`,
    /// `.ProcessName`), through any parentheses, `$( )`, `@( )`, cast or
    /// string that holds nothing else; or as anything else (`$_.Parent`,
    /// `$_ + 1`, a call), which is not the processes the pipeline hands on.
    fn item_use(&self, node: Node<'_>) -> ItemUse {
        let mut holds = false;
        unit::for_each_node(node, |inner| {
            holds |= inner.kind() == "variable" && self.is_item(unit::text(&inner, self.source));
        });
        if !holds {
            return ItemUse::Absent;
        }
        let mut node = node;
        loop {
            let mut cursor = node.walk();
            let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
            let next = match (node.kind(), children.as_slice()) {
                ("variable", _) => {
                    return if self.is_item(unit::text(&node, self.source)) {
                        ItemUse::Own
                    } else {
                        ItemUse::Other
                    };
                }
                ("member_access", [object, member]) => {
                    let own = object.kind() == "variable"
                        && self.is_item(unit::text(object, self.source))
                        && member.kind() == "member_name"
                        && ["id", "name", "processname"]
                            .iter()
                            .any(|own| unit::text(member, self.source).eq_ignore_ascii_case(own));
                    return if own { ItemUse::Own } else { ItemUse::Other };
                }
                // `"$_"` and `"$($_.Id)"`: a string that is one expansion.
                ("string_literal", [literal]) if literal.kind() == "expandable_string_literal" => {
                    match literal
                        .named_children(&mut literal.walk())
                        .collect::<Vec<_>>()
                        .as_slice()
                    {
                        [only]
                            if only.start_byte() == literal.start_byte() + 1
                                && only.end_byte() + 1 == literal.end_byte() =>
                        {
                            *only
                        }
                        _ => return ItemUse::Other,
                    }
                }
                // `[int]$_.Id`: a cast of the value, which the grammar holds
                // in an operator's layer (`-not $_.Id` is one too, and not a
                // cast).
                ("expression_with_unary_operator", [cast]) if cast.kind() == "cast_expression" => {
                    *cast
                }
                // `[int]$_.Id`: a cast of the value.
                ("cast_expression", [kind, value]) if kind.kind() == "type_literal" => *value,
                (
                    "parenthesized_expression"
                    | "sub_expression"
                    | "array_expression"
                    | "statement_list"
                    | "pipeline"
                    | "pipeline_chain"
                    | "unary_expression"
                    | "array_literal_expression"
                    | "logical_expression"
                    | "bitwise_expression"
                    | "comparison_expression"
                    | "additive_expression"
                    | "multiplicative_expression"
                    | "format_expression"
                    | "range_expression",
                    [only],
                ) => *only,
                _ => return ItemUse::Other,
            };
            node = next;
        }
    }

    /// Whether any value given to a `Stop-Process` (`elements`, its
    /// arguments) is built on `$_` into something that is not the item.
    fn unread_item(&self, elements: Node<'_>) -> bool {
        let mut cursor = elements.walk();
        let other = elements.named_children(&mut cursor).any(|element| {
            if element.kind() == "array_literal_expression" {
                let mut items = element.walk();
                let other = element
                    .named_children(&mut items)
                    .any(|item| self.item_use(item) == ItemUse::Other);
                other
            } else {
                self.item_use(element) == ItemUse::Other
            }
        });
        other
    }

    /// `{ $_.Name -eq 'x' }`: the property, the operator and the value of a
    /// block that is only a comparison of a process's name, with `-eq`,
    /// `-like` or `-match` (and their case-sensitive and -insensitive
    /// spellings).
    fn name_filter(&self, block: Node<'_>) -> Option<[Arg; 3]> {
        // The block's one statement, through the grammar's layers.
        let mut node = block;
        for kind in [
            "script_block_expression",
            "script_block",
            "script_block_body",
            "statement_list",
        ] {
            while node.kind() != kind {
                node = only_child(node)?;
            }
            node = only_child(node)?;
        }
        while node.kind() != "comparison_expression" {
            node = only_child(node)?;
        }
        let mut cursor = node.walk();
        let parts: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let [left, operator, right] = parts.as_slice() else {
            return None;
        };
        let operator = unit::text(operator, self.source).to_ascii_lowercase();
        if !matches!(
            operator.as_str(),
            "-eq"
                | "-ieq"
                | "-ceq"
                | "-like"
                | "-ilike"
                | "-clike"
                | "-match"
                | "-imatch"
                | "-cmatch"
        ) {
            return None;
        }
        let mut member = *left;
        while member.kind() != "member_access" {
            member = only_child(member)?;
        }
        let mut cursor = member.walk();
        let parts: Vec<Node<'_>> = member.named_children(&mut cursor).collect();
        let [item, property] = parts.as_slice() else {
            return None;
        };
        if item.kind() != "variable"
            || !matches!(
                unit::text(item, self.source).to_ascii_lowercase().as_str(),
                "$_" | "$psitem"
            )
            || property.kind() != "member_name"
        {
            return None;
        }
        let property = unit::text(property, self.source).to_ascii_lowercase();
        if !matches!(property.as_str(), "name" | "processname") {
            return None;
        }
        let mut value = *right;
        while value.kind() != "string_literal" {
            value = only_child(value)?;
        }
        let Arg::Known(value) = self.expr(value) else {
            return None;
        };
        Some([
            Arg::Known(property),
            Arg::Known(operator),
            Arg::Known(value),
        ])
    }

    /// The arguments of a command as its rules read them, with no side
    /// effects.
    fn plain_args(&self, command: Node<'_>, program: Option<&str>) -> Vec<Arg> {
        let mut args = Vec::new();
        let Some(elements) = command.child_by_field_name("command_elements") else {
            return args;
        };
        let mut cursor = elements.walk();
        for element in elements.named_children(&mut cursor) {
            match element.kind() {
                "command_argument_sep" => {
                    if unit::text(&element, self.source).contains(':') {
                        attach_colon(&mut args);
                    }
                }
                "redirection" | "comment" => {}
                "array_literal_expression" => {
                    let mut items = element.walk();
                    for item in element.named_children(&mut items) {
                        args.extend(self.element_args(item, program));
                    }
                }
                _ => args.extend(self.element_args(element, program)),
            }
        }
        args
    }

    /// The key of a command node's program, when it is written out.
    fn command_key(&self, command: Node<'_>) -> Option<String> {
        let name = command.child_by_field_name("command_name")?;
        let name = self.name(name);
        name.known()
            .map(|program| unit::key(program, Shell::PowerShell))
    }

    /// Read the aliases and functions the line sets, before any of its
    /// commands is judged (see [`Aliases`]): `Set-Alias`, `New-Alias`, `Set-Item
    /// Alias:NAME`, `$alias:NAME = …`, and `$function:NAME = …` with a body
    /// that is not a block written out. A name only known when it runs, and
    /// a name the line may already have run as a command (a script this line
    /// runs sets it), make the line unknown.
    fn define(&mut self, root: Node<'_>) {
        let mut found = Vec::new();
        unit::for_each_node(root, |node| match node.kind() {
            "command" => found.extend(self.alias_command(node)),
            "assignment_expression" => found.extend(self.assigned_name(node)),
            _ => {}
        });
        for (name, stands, text) in found {
            let Some(name) = name else {
                self.split.problem(
                    Rule::Unknown,
                    "sets an alias whose name is only known when it runs",
                    Some(&text),
                );
                continue;
            };
            match self.split.powershell_aliases.set(&name, stands) {
                Set::Noted => {
                    // Only a script the line runs can set a name after a
                    // command of that name was judged: that command may run
                    // after it (in a function body, a loop, a trap).
                    let judged = self.split.units.iter().any(|unit| {
                        unit.shell == Shell::PowerShell
                            && unit
                                .program
                                .known()
                                .is_some_and(|program| program.eq_ignore_ascii_case(&name))
                    });
                    if judged {
                        self.split.problem(
                            Rule::Unknown,
                            "sets an alias or function for a command the line may have run already",
                            Some(&text),
                        );
                    }
                }
                Set::Over { first: true } => self.split.problem(
                    Rule::Unknown,
                    "sets more aliases and functions than the guard reads",
                    Some(&text),
                ),
                Set::Again | Set::Over { first: false } => {}
            }
        }
    }

    /// The aliases a command sets: `Set-Alias` and `New-Alias` (`sal`,
    /// `nal`), `Set-Item` (`si`) on paths of the `Alias:` drive, and
    /// `Import-Alias` (`ipal`), whose names are in a file. A name
    /// is `None` when it is only known when it runs: given by a variable or a
    /// splat, or not given at all, as both cmdlets also take their name from
    /// the properties of what the pipeline hands them. The text is the
    /// command's.
    fn alias_command(&self, node: Node<'_>) -> Vec<(Option<String>, Stands, String)> {
        let Some(key) = self.command_key(node) else {
            return Vec::new();
        };
        if !matches!(
            key.as_str(),
            "set-alias" | "new-alias" | "set-item" | "import-alias"
        ) {
            return Vec::new();
        }
        let text = unit::text(&node, self.source).to_string();
        // `Import-Alias` sets every alias in a file, which the line may have
        // written itself: their names are only known when it runs.
        if key == "import-alias" {
            return vec![(None, Stands::Unknown, text)];
        }
        let bound = self.bound_args(node);
        let splat = node
            .child_by_field_name("command_elements")
            .is_some_and(|elements| {
                let mut cursor = elements.walk();
                let any = elements
                    .named_children(&mut cursor)
                    .any(|element| is_splat(element, self.source));
                any
            });
        let target = |value: Option<&Arg>| match value {
            Some(Arg::Known(command)) => Stands::Command(command.clone()),
            _ => Stands::Unknown,
        };
        let unknown = || vec![(None, Stands::Unknown, text.clone())];
        if key == "set-item" {
            let params = bound.params(&SET_ITEM);
            let (path, value) = by_position(&params, &["path", "literalpath"], &["value"]);
            // No path: it may come from what the pipeline hands it.
            let Some(path) = path else {
                return unknown();
            };
            let stands = target(value);
            // A list of paths sets each one.
            return bound
                .items(path)
                .iter()
                .filter_map(|path| alias_item(path.known()?))
                .map(|name| (Some(name), stands.clone(), text.clone()))
                .collect();
        }
        let params = bound.params(&SET_ALIAS);
        let (name, value) = by_position(&params, &["name"], &["value"]);
        // A splat may hold the name, or the value, or both.
        if splat && !(params.has(&["name"]) && params.has(&["value"])) {
            return unknown();
        }
        match name {
            Some(name) => vec![(name.known().map(str::to_string), target(value), text)],
            None => unknown(),
        }
    }

    /// The arguments of a command as `Set-Alias`, `New-Alias` and `Set-Item`
    /// bind them: a list (`-Option ReadOnly,AllScope`, `'a','b'`) is one
    /// argument, which holds its items, and a bare `--` ends the parameters,
    /// so every argument after it is taken by position.
    fn bound_args(&self, command: Node<'_>) -> Bound {
        let mut bound = Bound::default();
        let Some(elements) = command.child_by_field_name("command_elements") else {
            return bound;
        };
        // Whether a `,` came last, so the next argument is one more item of
        // the list before it; and whether that one is a parameter's name.
        let mut comma = false;
        let mut after_parameter = false;
        let mut cursor = elements.walk();
        for element in elements.children(&mut cursor) {
            let source = unit::text(&element, self.source);
            match element.kind() {
                "," => {
                    comma = true;
                    continue;
                }
                "command_argument_sep" => {
                    if source.contains(':') {
                        attach_colon(&mut bound.args);
                    }
                    continue;
                }
                "redirection" | "comment" => continue,
                _ if !element.is_named() => continue,
                "command_parameter" if source == "--" && bound.end.is_none() => {
                    bound.end = Some(bound.args.len());
                    comma = false;
                    after_parameter = false;
                    continue;
                }
                _ => {}
            }
            let items = if element.kind() == "array_literal_expression"
                && element.named_child_count() > 1
            {
                let mut items = element.walk();
                element
                    .named_children(&mut items)
                    .map(|item| self.expr(item))
                    .collect()
            } else {
                vec![self.expr(element)]
            };
            let parameter = element.kind() == "command_parameter";
            let joins = comma && !after_parameter && !parameter;
            match (joins, bound.args.last_mut(), bound.lists.last_mut()) {
                (true, Some(last), Some(list)) => {
                    let mut joined = list.take().unwrap_or_else(|| vec![last.clone()]);
                    joined.extend(items);
                    *last = Arg::Unknown(format!("{},{source}", last.text()));
                    *list = Some(joined);
                }
                _ => {
                    if items.len() > 1 {
                        bound.args.push(Arg::Unknown(source.to_string()));
                        bound.lists.push(Some(items));
                    } else {
                        bound.args.extend(items);
                        bound.lists.push(None);
                    }
                }
            }
            comma = false;
            after_parameter = parameter;
        }
        bound
    }

    /// The names an assignment sets: `$alias:x = 'Remove-Item'` an alias,
    /// `$function:f = $b` a function whose body is only known when it runs
    /// (a block written out is read where it stands, as the body it is).
    /// With several targets (`$alias:x, $y = 'Remove-Item', 1`) each takes
    /// the value in its place, and the last one what is left, so a target
    /// whose value cannot be paired so is only known when it runs. A target
    /// may be in parentheses (`($alias:x) = …`). Any other variable of the
    /// `Alias:` or `Function:` drive on the left side, which the guard does
    /// not read as a target, is taken to set its name to what is only known
    /// when it runs.
    fn assigned_name(&self, node: Node<'_>) -> Vec<(Option<String>, Stands, String)> {
        let (Some(whole), Some(value)) = (node.named_child(0), node.child_by_field_name("value"))
        else {
            return Vec::new();
        };
        let text = unit::text(&node, self.source);
        let left = assigned_list(whole);
        let targets: Vec<Option<Node<'_>>> = match left.kind() {
            "array_literal_expression" if left.named_child_count() > 1 => {
                let mut cursor = left.walk();
                let targets = left
                    .named_children(&mut cursor)
                    .map(assigned_variable)
                    .collect();
                targets
            }
            _ => vec![assigned_variable(left)],
        };
        let value = blocks::unwrap(value);
        // The value each target takes, when it is written out.
        let values: Vec<Node<'_>> = if targets.len() == 1 {
            vec![value]
        } else if value.kind() == "array_literal_expression" {
            let mut cursor = value.walk();
            let values: Vec<Node<'_>> = value.named_children(&mut cursor).collect();
            if values.len() == targets.len() {
                values
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let mut found = Vec::new();
        for (at, target) in targets.iter().enumerate() {
            let Some(name) = target.and_then(|target| scoped_variable_name(target, self.source))
            else {
                continue;
            };
            let value = values.get(at).copied();
            if let Some(alias) = name.strip_prefix("alias:") {
                let stands = match value.map(|value| self.expr(blocks::unwrap(value))) {
                    Some(Arg::Known(command)) => Stands::Command(command),
                    _ => Stands::Unknown,
                };
                found.push((Some(unscoped(alias).to_string()), stands, text.to_string()));
            } else if let Some(function) = name.strip_prefix("function:") {
                if !value.is_some_and(blocks::written) {
                    found.push((
                        Some(unscoped(function).to_string()),
                        Stands::Function,
                        text.to_string(),
                    ));
                }
            }
        }
        // Fail closed on a target the guard does not read as one.
        for variable in left_variables(whole) {
            if targets.contains(&Some(variable)) {
                continue;
            }
            let Some(name) = scoped_variable_name(variable, self.source) else {
                continue;
            };
            if let Some(alias) = name.strip_prefix("alias:") {
                found.push((
                    Some(unscoped(alias).to_string()),
                    Stands::Unknown,
                    text.to_string(),
                ));
            } else if let Some(function) = name.strip_prefix("function:") {
                found.push((
                    Some(unscoped(function).to_string()),
                    Stands::Function,
                    text.to_string(),
                ));
            }
        }
        found
    }

    /// Mark every node that has a `Get-Process` below it. Each climb stops at
    /// a node already marked, so the marking is linear in the tree; the path
    /// is kept by the walk, because asking a node for its parent costs the
    /// depth of the tree.
    fn mark_listings(&mut self, root: Node<'_>) {
        let mut holds = HashSet::new();
        let mut path: Vec<usize> = Vec::new();
        let mut cursor = root.walk();
        loop {
            let node = cursor.node();
            if node.kind() == "command" && self.command_key(node).as_deref() == Some("get-process")
            {
                for id in path.iter().rev() {
                    if !holds.insert(*id) {
                        break;
                    }
                }
            }
            if cursor.goto_first_child() {
                path.push(node.id());
                continue;
            }
            loop {
                if cursor.goto_next_sibling() {
                    break;
                }
                if !cursor.goto_parent() {
                    self.holds = holds;
                    return;
                }
                path.pop();
            }
        }
    }

    /// The `Get-Process` listings a `Stop-Process`'s arguments (`elements`)
    /// hand it: each one that nothing but a pipeline, parentheses and the
    /// members `Id`, `Name` and `ProcessName` lie between it and the
    /// arguments, with what follows it in its pipeline. A listing anywhere
    /// else is one more listing, `Between::Other`, however many there are:
    /// the walk goes in one pass, never below a command, and reads only the
    /// nodes that lead to a `Get-Process`.
    fn listings(&self, elements: Node<'_>) -> Vec<Listing> {
        let mut found = Vec::new();
        let mut other = false;
        let mut stack: Vec<(Node<'_>, Node<'_>)> = Vec::new();
        self.push_towards_listings(elements, &mut stack);
        while let Some((node, parent)) = stack.pop() {
            if node.kind() == "command" {
                if self.command_key(node).as_deref() == Some("get-process") {
                    match self.listing(node, parent) {
                        Some(listing) => found.push(listing),
                        None => other = true,
                    }
                }
                // A `Get-Process` below a command (in its arguments, or in
                // a block it runs) is not what this `Stop-Process` is handed.
                other |= self.holds.contains(&node.id());
            } else if self.passes(node)
                // The list of the arguments themselves (`-Id $a, $b`): each
                // of them is read as an argument of its own.
                || (node.kind() == "array_literal_expression" && parent.id() == elements.id())
            {
                self.push_towards_listings(node, &mut stack);
            } else {
                // It holds a listing, which it may change.
                other = true;
            }
        }
        if other {
            found.push(Listing {
                args: Vec::new(),
                between: vec![Between::Other],
            });
        }
        found
    }

    /// Push the children of `node` that can lead to a listing, each with
    /// `node`, the last first so that they are read in order.
    fn push_towards_listings<'tree>(
        &self,
        node: Node<'tree>,
        stack: &mut Vec<(Node<'tree>, Node<'tree>)>,
    ) {
        let mut cursor = node.walk();
        let from = stack.len();
        for child in node.named_children(&mut cursor) {
            if self.holds.contains(&child.id()) || child.kind() == "command" {
                stack.push((child, node));
            }
        }
        stack[from..].reverse();
    }

    /// Whether a node between a `Get-Process` and the arguments of the
    /// `Stop-Process` hands on the processes the listing gives: a pipeline,
    /// parentheses, and a member that is a process's own (`.Id`, `.Name`,
    /// `.ProcessName`), not one that leads to others (`.Parent`, `.Threads`).
    fn passes(&self, node: Node<'_>) -> bool {
        match node.kind() {
            "pipeline_chain" => true,
            // Wrappers that hold the listing and nothing else: one with a
            // second part (`(Get-Process node), $x`, `$(Get-Process node; $x)`)
            // hands on that part too, which the listing says nothing of.
            "pipeline"
            | "parenthesized_expression"
            | "sub_expression"
            | "statement_list"
            | "array_literal_expression"
            | "unary_expression" => node.named_child_count() == 1,
            // The grammar wraps an expression in a layer for each operator
            // that binds looser; one with no operand but its own is only
            // that wrapping (`((Get-Process node).Id)`).
            "logical_expression"
            | "bitwise_expression"
            | "comparison_expression"
            | "additive_expression"
            | "multiplicative_expression"
            | "format_expression"
            | "range_expression" => node.named_child_count() == 1,
            "member_access" => {
                let mut cursor = node.walk();
                let member = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "member_name")
                    .map(|member| unit::text(&member, self.source));
                member.is_some_and(|member| {
                    ["id", "name", "processname"]
                        .iter()
                        .any(|own| member.eq_ignore_ascii_case(own))
                })
            }
            _ => false,
        }
    }

    /// One `Get-Process` that starts at the arguments: its own arguments and
    /// the stages after it in its pipeline. None when something comes before
    /// it in the pipeline, which may hand it other processes.
    fn listing(&self, command: Node<'_>, parent: Node<'_>) -> Option<Listing> {
        let mut between = Vec::new();
        if parent.kind() == "pipeline_chain" {
            let mut cursor = parent.walk();
            let mut stages = parent.named_children(&mut cursor);
            if stages.next()?.id() != command.id() {
                return None;
            }
            between = stages.map(|stage| self.stage(stage)).collect();
        }
        Some(Listing {
            args: self.plain_args(command, Some("get-process")),
            between,
        })
    }

    /// A stage that follows a listing.
    fn stage(&self, stage: Node<'_>) -> Between {
        if stage.kind() != "command" {
            return Between::Other;
        }
        match self.command_key(stage).as_deref() {
            Some("where-object") => Between::Where(self.plain_args(stage, Some("where-object"))),
            Some("select-object" | "select") => {
                Between::select(&self.plain_args(stage, Some("select-object")))
            }
            Some("sort-object" | "sort") => Between::Narrows,
            _ => Between::Other,
        }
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

    fn name(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        match node.kind() {
            "command_name" => Arg::Known(unescape(source)),
            "command_name_expr" | "path_command_name" => {
                let mut cursor = node.walk();
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                match children.as_slice() {
                    [] => Arg::Known(unescape(source)),
                    [only] => self.name(*only),
                    _ => Arg::Unknown(source.to_string()),
                }
            }
            _ => self.expr(node),
        }
    }

    /// A value: a token, a string, a variable the guard can name; anything
    /// computed is only known when it runs.
    fn expr(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        // An option with a path attached (`--post-file=$HOME/.env`) is read for the
        // path before anything else. Not written as `if let` guards on the
        // arms: they are stable only from Rust 1.95, newer than the oldest the
        // crates support (`rust-version`), and clippy does not catch them.
        match node.kind() {
            "generic_token" => match bare_expansion(source) {
                None => Arg::Known(unescape(source)),
                Some(runs) => {
                    let attached = if runs {
                        None
                    } else {
                        attached_path(source, self.split)
                    };
                    attached.unwrap_or_else(|| Arg::Template {
                        text: unescape(source),
                        source: source.into(),
                        runs,
                    })
                }
            },
            "command_parameter" => match attached_path(source, self.split) {
                Some(word) => word,
                None => match quoted_parameter(source) {
                    Some(Parameter {
                        text,
                        made,
                        expands: None,
                    }) => {
                        self.split.note_splitting(&made);
                        Arg::Known(text)
                    }
                    Some(Parameter {
                        text,
                        expands: Some(runs),
                        ..
                    }) => Arg::Template {
                        text,
                        source: source.into(),
                        runs,
                    },
                    None => Arg::Unknown(source.to_string()),
                },
            },
            "integer_literal"
            | "decimal_integer_literal"
            | "hexadecimal_integer_literal"
            | "real_literal" => Arg::Known(source.to_string()),
            "unary_expression" | "array_literal_expression" => {
                let mut cursor = node.walk();
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                match children.as_slice() {
                    [only] => self.expr(*only),
                    _ => Arg::Unknown(source.to_string()),
                }
            }
            "string_literal" => self.string(node),
            "variable" => self.variable(source),
            "member_access" => match node.named_child(0) {
                Some(object)
                    if object.kind() == "variable"
                        && self.is_item(unit::text(&object, self.source)) =>
                {
                    Arg::Input
                }
                _ => Arg::Unknown(source.to_string()),
            },
            _ => Arg::Unknown(source.to_string()),
        }
    }

    fn string(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        let Some(literal) = node.named_child(0) else {
            return Arg::Unknown(source.to_string());
        };
        let text = unit::text(&literal, self.source);
        match literal.kind() {
            "verbatim_string_characters" => Arg::Known(
                text.strip_prefix('\'')
                    .and_then(|inner| inner.strip_suffix('\''))
                    .unwrap_or(text)
                    .replace("''", "'"),
            ),
            "expandable_string_literal" | "expandable_here_string_literal" => {
                // `"…"` or `@"` … `"@`.
                let here = literal.kind() == "expandable_here_string_literal";
                let quotes = if here { 2 } else { 1 };
                let start = literal.start_byte() + quotes;
                let end = literal.end_byte().saturating_sub(quotes).max(start);
                let mut value = String::new();
                let mut nulls = false;
                let mut splits = Vec::new();
                let mut at = start;
                let mut cursor = literal.walk();
                for child in literal.named_children(&mut cursor) {
                    let (before, made) = unescape_expandable(
                        self.source.get(at..child.start_byte()).unwrap_or_default(),
                    );
                    splits.extend(made);
                    value.push_str(&before);
                    if child.kind() != "variable" {
                        return self.unknown_string(literal, source);
                    }
                    match self.variable(unit::text(&child, self.source)) {
                        // Inside a string `$null` is the empty string, so
                        // `"$null\Windows"` is `\Windows`.
                        Arg::Null => nulls = true,
                        Arg::Known(text) => value.push_str(&text),
                        Arg::Unknown(_) | Arg::Template { .. } | Arg::Input => {
                            return self.unknown_string(literal, source);
                        }
                    }
                    at = child.end_byte();
                }
                let (rest, made) =
                    unescape_expandable(self.source.get(at..end).unwrap_or_default());
                splits.extend(made);
                value.push_str(&rest);
                // A string of nothing but `$null` is still the null value.
                if nulls && value.is_empty() {
                    return Arg::Null;
                }
                let value = if here {
                    // The lines between the two markers.
                    value.trim_matches(['\r', '\n']).to_string()
                } else {
                    value.replace("\"\"", "\"")
                };
                // The value is the string as an argument; only a script read
                // from it is not what it says (see `Split::note_splitting`).
                self.split.note_splitting(&splits);
                Arg::Known(value)
            }
            "verbatim_here_string_characters" => Arg::Known(
                text.trim_start_matches("@'")
                    .trim_end_matches("'@")
                    .trim_matches(['\r', '\n'])
                    .to_string(),
            ),
            _ => Arg::Unknown(source.to_string()),
        }
    }

    /// A double-quoted string or here-string whose value is only known when
    /// it runs, its text noted as a template (see [`Split::template`]).
    fn unknown_string(&self, literal: Node<'_>, source: &str) -> Arg {
        self.split.note_template(source, self.template(literal));
        Arg::Unknown(source.to_string())
    }

    /// The text the expandable string or here-string `literal` holds, with
    /// each variable and subexpression in it standing as `${}`, and whether
    /// it holds a subexpression, which runs a command: `None` when it holds
    /// anything else, or a `$` or backtick of its own (an escaped `` `$ ``, a
    /// lone `$`), which a reader of the text would take for an expansion.
    fn template(&self, literal: Node<'_>) -> Option<(String, bool)> {
        let here = literal.kind() == "expandable_here_string_literal";
        let quotes = if here { 2 } else { 1 };
        let start = literal.start_byte() + quotes;
        let end = literal.end_byte().saturating_sub(quotes).max(start);
        let mut text = String::new();
        let mut runs = false;
        let mut at = start;
        let mut cursor = literal.walk();
        let plain = |part: &str, text: &mut String| {
            let (part, _) = unescape_expandable(part);
            let part = if here {
                part
            } else {
                part.replace("\"\"", "\"")
            };
            if part.contains(['$', '`']) {
                return false;
            }
            text.push_str(&part);
            true
        };
        for child in literal.named_children(&mut cursor) {
            if !matches!(child.kind(), "variable" | "sub_expression")
                || !plain(self.source.get(at..child.start_byte())?, &mut text)
            {
                return None;
            }
            runs |= child.kind() == "sub_expression";
            text.push_str("${}");
            at = child.end_byte();
        }
        if !plain(self.source.get(at..end)?, &mut text) {
            return None;
        }
        let text = if here {
            text.trim_matches(['\r', '\n']).to_string()
        } else {
            text
        };
        Some((text, runs))
    }

    /// A word after `--%` with each `%NAME%` in it put in: a variable that
    /// names a known place is that place, and any other (or one the line
    /// sets) is only known when it runs. A `%` with no name after it is
    /// text.
    fn environment(&self, word: &str) -> Arg {
        let mut value = String::with_capacity(word.len());
        let mut rest = word;
        while let Some(at) = rest.find('%') {
            value.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            let Some(end) = after.find('%').filter(|&end| end > 0) else {
                value.push('%');
                rest = after;
                continue;
            };
            let name = &after[..end];
            match crate::cmd::place(name) {
                Some(place) if !self.split.reassigned(&format!("env:{name}")) => {
                    value.push_str(place);
                }
                _ => return Arg::Unknown(word.to_string()),
            }
            rest = &after[end + 1..];
        }
        value.push_str(rest);
        Arg::Known(value)
    }

    /// Whether `node` gives a native program nothing: the variable `$null`
    /// (in any case, or as `${null}`), not in a string; an empty `$()` or
    /// `@()`; a pipeline that ends in `Out-Null`; or one of these in
    /// parentheses or a subexpression (`(Out-Null)`, `$($null)`).
    fn is_null(&self, node: Node<'_>) -> bool {
        let mut node = node;
        for _ in 0..unit::MAX_TREE_DEPTH {
            match node.kind() {
                "array_literal_expression"
                | "unary_expression"
                | "parenthesized_expression"
                | "statement_list"
                | "pipeline"
                | "logical_expression"
                | "bitwise_expression"
                | "comparison_expression"
                | "additive_expression"
                | "multiplicative_expression"
                | "format_expression"
                | "range_expression" => match only_child(node) {
                    Some(only) => node = only,
                    None => return false,
                },
                "sub_expression" | "array_expression" => match only_child(node) {
                    Some(only) => node = only,
                    None => return node.named_child_count() == 0,
                },
                // A pipeline gives what its last stage does.
                "pipeline_chain" => {
                    let count = node.named_child_count();
                    match node
                        .named_child(u32::try_from(count.saturating_sub(1)).unwrap_or(u32::MAX))
                    {
                        Some(last) if last.kind() == "command" => {
                            return self.command_key(last).as_deref() == Some("out-null")
                        }
                        Some(only) if count == 1 => node = only,
                        _ => return false,
                    }
                }
                "command" => return self.command_key(node).as_deref() == Some("out-null"),
                "variable" => {
                    return matches!(self.variable(unit::text(&node, self.source)), Arg::Null)
                }
                _ => return false,
            }
        }
        false
    }

    fn is_item(&self, source: &str) -> bool {
        self.item.is_some()
            && matches!(
                source.to_ascii_lowercase().as_str(),
                "$_" | "$psitem" | "${_}" | "${psitem}"
            )
    }

    /// The variables that name a known place, as paths the resolver reads;
    /// `$_` inside a `ForEach-Object` block is the pipeline's input.
    fn variable(&self, source: &str) -> Arg {
        if self.is_item(source) {
            return Arg::Input;
        }
        let lower = source.to_ascii_lowercase();
        let name = lower
            .strip_prefix("${")
            .and_then(|rest| rest.strip_suffix('}'))
            .or_else(|| lower.strip_prefix('$'))
            .unwrap_or_default();
        if name == "null" {
            return Arg::Null;
        }
        if self.split.reassigned(name) {
            return Arg::Unknown(source.to_string());
        }
        let Some(value) = place_variable(name) else {
            return Arg::Unknown(source.to_string());
        };
        Arg::Known(value.to_string())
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
    /// rule (`sets` in `detect/send.rs`).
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

    /// Whether `node` opens a network stream: it calls `GetStream()`
    /// somewhere (`$tcp.GetStream()`, `[Net.Security.SslStream]::new(
    /// $tcp.GetStream())`), short of an assignment nested in it, which is
    /// read on its own.
    fn opens_stream(&self, node: Node<'_>) -> bool {
        let mut found = false;
        unit::for_each_node_until(node, |inner| {
            if found || (inner.id() != node.id() && inner.kind() == "assignment_expression") {
                return false;
            }
            if inner.kind() == "member_name" {
                found = unit::text(&inner, self.source).eq_ignore_ascii_case("getstream");
            }
            !found
        });
        found
    }

    /// Whether the object of a method call is a network stream: one opened
    /// in it, or a variable set from one.
    fn is_stream(&self, object: Node<'_>) -> bool {
        if object.kind() == "variable" {
            return variable_name(unit::text(&object, self.source))
                .is_some_and(|name| self.streams.contains(&name));
        }
        self.opens_stream(object)
    }

    /// The arguments a method call is given, as the guard reads each;
    /// `children` are the call's parts.
    fn call_arguments(&self, children: &[Node<'_>]) -> Vec<Arg> {
        argument_nodes(children)
            .into_iter()
            .map(|argument| self.expr(argument))
            .collect()
    }

    /// A .NET call that reads a secret or sends what it is given: it is
    /// judged as the cmdlet that does the same. A read of a file
    /// (`[IO.File]::ReadAllText('.env')`, a reader or stream opened on it,
    /// `[IO.StreamReader]::new('.env')`) is a `Get-Content` of it, a read of
    /// the environment (`[Environment]::GetEnvironmentVariables()`) a
    /// `Get-ChildItem env:`, an upload (`$wc.UploadFile(url, f)`,
    /// `$wc.UploadString(url, $b)`, `$client.PostAsync(url, $content)`, a
    /// `Write` on a network stream) an `Invoke-RestMethod` that posts each
    /// argument, a file for `UploadFile` and a body for the others, and a
    /// request (`$wc.DownloadString(url)`, `$client.GetAsync(url)`,
    /// `[Net.WebRequest]::Create(url)`) an `Invoke-WebRequest` of its
    /// arguments, whose address can carry a secret. Whether it sends is
    /// returned: what its object and arguments run is then handed to it.
    fn secret_call(&mut self, method: &str, children: &[Node<'_>], stage: Option<Stage>) -> bool {
        let names = children
            .iter()
            .find(|child| child.kind() == "argument_list")
            .map(|list| variables(*list, self.source))
            .unwrap_or_default();
        let unit = |program: &str, args: Vec<Arg>| {
            let mut unit = Unit::new(
                Shell::PowerShell,
                Arg::Known(program.to_string()),
                args,
                stage,
            );
            unit.names = Some(names.clone());
            unit
        };
        let known = |text: &str| Arg::Known(text.to_string());
        // The type a static method is called on (`[IO.File]`), as written.
        let type_name = children
            .first()
            .filter(|object| object.kind() == "type_literal")
            .map(|object| {
                unit::text(object, self.source)
                    .trim_matches(['[', ']'])
                    .to_ascii_lowercase()
            })
            .unwrap_or_default();
        let opens_file = method == "new"
            && ["streamreader", "filestream", "fileinfo"]
                .iter()
                .any(|kind| type_name.ends_with(kind));
        let mut arguments = self.call_arguments(children);
        let mut sends = false;
        if READS_FILE.contains(&method) || opens_file {
            if let Some(path) = arguments.first() {
                self.split.push(unit("Get-Content", vec![path.clone()]));
            }
            // `$wc.OpenRead(url)` is also a request.
            if !method.starts_with("openread") || type_name.ends_with("file") {
                return false;
            }
        }
        let requests = !arguments.is_empty()
            && (REQUESTS.contains(&method)
                || (matches!(method, "create" | "createhttp" | "createdefault")
                    && type_name.ends_with("webrequest")));
        let parameter = if UPLOADS_FILE.contains(&method) {
            Some("-InFile")
        } else if UPLOADS_DATA.contains(&method)
            || (WRITES.contains(&method) && children.first().is_some_and(|o| self.is_stream(*o)))
        {
            Some("-Body")
        } else {
            None
        };
        match method {
            // One variable is what `Get-ChildItem env:NAME` lists; a name
            // only known when it runs may be any of them.
            "getenvironmentvariables" | "getenvironmentvariable" => {
                let name = arguments
                    .first()
                    .and_then(Arg::known)
                    .filter(|_| method == "getenvironmentvariable");
                let drive = format!("env:{}", name.unwrap_or_default());
                self.split
                    .push(unit("Get-ChildItem", vec![Arg::Known(drive)]));
            }
            _ if requests => {
                self.split
                    .push(unit("Invoke-WebRequest", std::mem::take(&mut arguments)));
                sends = true;
            }
            _ => {
                if let Some(parameter) = parameter {
                    let mut args = vec![known("-Method"), known("Post")];
                    for argument in arguments {
                        args.push(known(parameter));
                        args.push(argument);
                    }
                    self.split.push(unit("Invoke-RestMethod", args));
                    sends = true;
                }
            }
        }
        sends
    }

    /// A .NET call that unpacks an archive into a folder
    /// (`[IO.Compression.ZipFile]::ExtractToDirectory('x.zip', $HOME)`,
    /// `[Formats.Tar.TarFile]::ExtractToDirectory(…)`,
    /// `$zip.ExtractToDirectory(dir)`) is judged as `Expand-Archive` into that
    /// folder, and one that unpacks an entry into a file
    /// (`$entry.ExtractToFile(path)`,
    /// `[IO.Compression.ZipFileExtensions]::ExtractToFile($e, path)`) as
    /// `Out-File` of that file: the second argument of a static call (`::`),
    /// which takes the archive or the entry first, and the first of one
    /// called on it (`.`). The operator, not the object, tells them apart, as
    /// a type may be held in a variable (`$t::ExtractToDirectory(…)`) or in
    /// parentheses; when it cannot be read, both of the first two arguments
    /// are judged.
    fn unpack_call(
        &mut self,
        node: Node<'_>,
        method: &str,
        children: &[Node<'_>],
        stage: Option<Stage>,
    ) {
        let (program, parameter) = match method {
            "extracttodirectory" | "extracttodirectoryasync" => {
                ("Expand-Archive", "-DestinationPath")
            }
            "extracttofile" | "extracttofileasync" => ("Out-File", "-FilePath"),
            _ => return,
        };
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| matches!(child.kind(), "::" | "."))
            .map(|child| child.kind());
        let arguments = self.call_arguments(children);
        let targets: Vec<Arg> = match operator {
            Some("::") => arguments.into_iter().skip(1).take(1).collect(),
            Some(_) => arguments.into_iter().take(1).collect(),
            None => arguments.into_iter().take(2).collect(),
        };
        let names = children
            .iter()
            .find(|child| child.kind() == "argument_list")
            .map(|list| variables(*list, self.source))
            .unwrap_or_default();
        for target in targets {
            let mut unit = Unit::new(
                Shell::PowerShell,
                Arg::Known(program.to_string()),
                vec![Arg::Known(parameter.to_string()), target],
                stage,
            );
            unit.names = Some(names.clone());
            self.split.push(unit);
        }
    }

    /// A .NET call that writes an archive is judged as `Compress-Archive`
    /// to it: `CreateFromDirectory`
    /// (`[IO.Compression.ZipFile]::CreateFromDirectory('src', 'x.zip')`,
    /// `[Formats.Tar.TarFile]::CreateFromDirectory(…)`) reads the folder its
    /// first argument names and writes its second, and `ZipFile.Open`
    /// (`[IO.Compression.ZipFile]::Open('x.zip', 'Create')`, on that type or
    /// one only known when it runs) its first, unless its mode is written
    /// out as `Read` (`'Read'`, `0`, `[IO.Compression.ZipArchiveMode]::Read`).
    /// `ZipFile.Open` also reads the archive in every mode, as `Get-Content`
    /// of it. Whether the call is an `Open` of `ZipFile` written out, judged
    /// so, is returned: it is then no other open of a file.
    fn archive_call(
        &mut self,
        node: Node<'_>,
        method: &str,
        children: &[Node<'_>],
        stage: Option<Stage>,
    ) -> bool {
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| matches!(child.kind(), "::" | "."))
            .map(|child| child.kind());
        let arguments = argument_nodes(children);
        // `[IO.Compression.ZipFile]::Open(…)` is no other open of a file; a
        // type only known when it runs may be it, or another.
        let mut judged = false;
        // The folder it reads, if the line shows which argument it is.
        let mut source = None;
        // The archive `Open` reads, in every mode.
        let mut read = None;
        let targets: Vec<Node<'_>> = match method {
            "createfromdirectory" | "createfromdirectoryasync" => match operator {
                Some(_) => {
                    source = arguments.first().copied();
                    arguments.into_iter().skip(1).take(1).collect()
                }
                None => arguments.into_iter().take(2).collect(),
            },
            "open" | "openasync" if operator == Some("::") && !arguments.is_empty() => {
                let Some(object) = children.first().map(|object| blocks::unwrap(*object)) else {
                    return false;
                };
                let literal = object.kind() == "type_literal";
                if literal && !names_type(object, self.source, "system.io.compression.zipfile") {
                    return false;
                }
                judged = literal;
                read = arguments.first().copied();
                if arguments.get(1).is_some_and(|mode| self.reads_only(*mode)) {
                    Vec::new()
                } else {
                    arguments.into_iter().take(1).collect()
                }
            }
            _ => return false,
        };
        let names = children
            .iter()
            .find(|child| child.kind() == "argument_list")
            .map(|list| variables(*list, self.source))
            .unwrap_or_default();
        let push = |walker: &mut Self, program: &str, args: Vec<Arg>| {
            let mut unit = Unit::new(
                Shell::PowerShell,
                Arg::Known(program.to_string()),
                args,
                stage,
            );
            unit.names = Some(names.clone());
            walker.split.push(unit);
        };
        if let Some(archive) = read {
            let archive = self.expr(archive);
            push(self, "Get-Content", vec![archive]);
        }
        for target in &targets {
            let mut args = Vec::new();
            if let Some(folder) = source {
                args.push(Arg::Known("-Path".to_string()));
                args.push(self.expr(folder));
            }
            args.push(Arg::Known("-DestinationPath".to_string()));
            args.push(self.expr(*target));
            push(self, "Compress-Archive", args);
        }
        judged
    }

    /// Whether `mode`, the mode given to `ZipFile.Open`, is written out as
    /// `Read`: the text `'Read'` in any case, `0`, or
    /// `[IO.Compression.ZipArchiveMode]::Read`.
    fn reads_only(&self, mode: Node<'_>) -> bool {
        let mode = blocks::unwrap(mode);
        if mode.kind() == "member_access" {
            let mut cursor = mode.walk();
            let parts: Vec<Node<'_>> = mode.named_children(&mut cursor).collect();
            return match parts.as_slice() {
                [object, member] => {
                    object.kind() == "type_literal"
                        && names_type(*object, self.source, "system.io.compression.ziparchivemode")
                        && member.kind() == "member_name"
                        && unit::text(member, self.source).eq_ignore_ascii_case("read")
                }
                _ => false,
            };
        }
        self.expr(mode)
            .known()
            .is_some_and(|text| text.trim().eq_ignore_ascii_case("read") || text.trim() == "0")
    }

    /// A .NET method call that changes files or the system
    /// (`[IO.Directory]::Delete(…)`, `(Get-Item ~).Delete()`): its arguments
    /// are expressions the guard does not resolve, so the call is risky
    /// wherever it points. A call that reads a secret or sends is judged as
    /// the cmdlet that does the same (see [`Self::secret_call`]), and whether
    /// it sends is returned.
    fn dotnet(&mut self, node: Node<'_>, stage: Option<Stage>) -> bool {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let Some(member) = children.iter().find(|child| child.kind() == "member_name") else {
            return false;
        };
        // A name only known when it runs (`.$m(…)`, `."Invoke$x"(…)`,
        // `.($m)(…)`) may be any method, `InvokeScript` and `Delete` among
        // them: the call is risky wherever it points.
        let Some(method) = blocks::called(*member, self.source) else {
            self.split.problem(
                Rule::Unknown,
                "calls a method only known when it runs",
                Some(unit::text(&node, self.source)),
            );
            return false;
        };
        let sends = self.secret_call(&method, &children, stage);
        self.unpack_call(node, &method, &children, stage);
        let archived = self.archive_call(node, &method, &children, stage);
        // A member of the session reached by a way the guard cannot name
        // (`$ExecutionContext.InvokeCommand.psobject.…`) may be a hook or a
        // method that runs code.
        if children
            .first()
            .is_some_and(|object| self.variables.reaches_session(*object, self.source))
        {
            self.split.problem(
                Rule::Unknown,
                "calls a member of the session only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        // `$x.GetType().GetProperty('CommandNotFoundAction').SetValue($x, $b)`:
        // a hook named as text, on any object.
        if children
            .first()
            .is_some_and(|object| self.names_hook(*object))
            && !blocks::any_argument(&children, blocks::written)
        {
            self.split.problem(
                Rule::Unknown,
                "sets a hook that runs a script block only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        // `.Where($b)` and `.ForEach($b)` run a block on each item.
        if matches!(method.as_str(), "where" | "foreach")
            && blocks::first_argument(&children)
                .is_some_and(|first| !self.variables.inert(first, self.source))
        {
            self.split.problem(
                Rule::Unknown,
                "runs a script block only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        let object = children
            .first()
            .map(|object| unit::text(object, self.source).to_ascii_lowercase())
            .unwrap_or_default();
        // `$t::Create(…)`: a type only known when it runs may be
        // `[scriptblock]`.
        let mut cursor = node.walk();
        let unknown_type = node.children(&mut cursor).any(|child| child.kind() == "::")
            && children
                .first()
                .is_some_and(|object| blocks::unwrap(*object).kind() != "type_literal");
        // A type that touches the file system, registry or network: only
        // then is a generic method (`Copy`, `Open`, `Replace`) a file write,
        // not a string or list method.
        let file_like = [
            "file",
            "directory",
            "io.",
            "path",
            "registrykey",
            "webclient",
            "stream",
        ]
        .iter()
        .any(|kind| object.contains(kind));
        blocks::hook_call(self.split, &method, &children, node, self.source);
        if self.location_call(&method, &object, node, &children) {
            return sends;
        }
        // A method that stops a process, called on it (`.Kill()`). The
        // array's `.ForEach('Kill')` is a line the grammar does not read.
        if blocks::stops_process(&method) {
            self.stop_call(node, &children);
            return sends;
        }
        // Code built from text, or run from it: the guard reads the text
        // when it is written out, and the call is risky wherever it points.
        if matches!(
            method.as_str(),
            "newscriptblock" | "invokescript" | "expandstring"
        ) || (method == "create" && (object.contains("scriptblock") || unknown_type))
        {
            self.split.problem(
                Rule::Unknown,
                "builds or runs code the guard does not read",
                Some(unit::text(&node, self.source)),
            );
            // Code built from a download runs what it downloads.
            if children
                .iter()
                .find(|child| child.kind() == "argument_list")
                .is_some_and(|list| self.downloads(*list))
            {
                self.split.problem(
                    Rule::RunDownloaded,
                    Said::downloaded_script(),
                    Some(unit::text(&node, self.source)),
                );
            }
            if let Some(Arg::Known(code)) = blocks::first_string(&children).map(|n| self.string(n))
            {
                unit::script(self.split, &code, Shell::PowerShell, self.depth + 1);
            }
            return sends;
        }
        // `[Environment]::SetEnvironmentVariable('TF_CLI_ARGS', …)`: a name
        // terraform reads as arguments, or one only known when it runs, set
        // to a value the guard does not read.
        if method == "setenvironmentvariable" {
            let named = blocks::first_string(&children).map(|name| self.string(name));
            if let Some(Arg::Known(name)) = &named {
                let value = Arg::Unknown(unit::text(&node, self.source).to_string());
                if name.eq_ignore_ascii_case("NODE_OPTIONS") {
                    self.split.node_options.push(value.clone());
                }
                startup::environment(self.split, Some(name), value.clone(), self.depth);
                let sure = self.split.sure();
                self.split.zip_env.set(name, &value, true, sure);
            } else {
                // A name only known when it runs may be `BASH_ENV`.
                startup::environment(
                    self.split,
                    None,
                    Arg::Unknown(unit::text(&node, self.source).to_string()),
                    self.depth,
                );
            }
            let name = match named {
                Some(Arg::Known(name)) => unit::argument_variable(&name),
                _ => Some("TF_CLI_ARGS".to_string()),
            };
            if let Some(name) = name {
                self.split.note_argument_variable(
                    name,
                    Arg::Unknown(unit::text(&node, self.source).to_string()),
                );
            }
        }
        if let Some((rule, reason)) = dotnet_rule(&method, &object, file_like).filter(|_| !archived)
        {
            self.split
                .problem(rule, reason, Some(unit::text(&node, self.source)));
        }
        sends
    }

    /// Whether a chain of members, items and calls names a hook as text: an
    /// item (`….psobject.Properties['CommandNotFoundAction']`) or an argument
    /// of a call (`….GetProperty('CommandNotFoundAction')`). The object it is
    /// reached from may be the session's `InvokeCommand`, whatever it is
    /// written as.
    ///
    /// What each link of the chain gives is kept for the line: every call
    /// in a chain asks it of the chain before it, so read again at each,
    /// `$PSDefaultParameterValues.Add(1, $b)` followed by `.Add(1, $b)`
    /// repeated took time that grows with the square of the chain, up to
    /// the depth a tree may have.
    fn names_hook(&mut self, node: Node<'_>) -> bool {
        let mut passed = Vec::new();
        let mut at = blocks::unwrap(node);
        let found = loop {
            if passed.len() >= unit::MAX_TREE_DEPTH {
                break false;
            }
            if let Some(&known) = self.hooks_named.get(&at.id()) {
                break known;
            }
            passed.push(at.id());
            match blocks::hook_link(at, self.source) {
                (true, _) => break true,
                (false, Some(object)) => at = object,
                (false, None) => break false,
            }
        };
        self.hooks_named
            .extend(passed.into_iter().map(|id| (id, found)));
        found
    }

    /// [`variables::root_is`], with the variable each link of the chain
    /// starts at kept for the line: every call in a chain asks it of the
    /// chain before it, so walked down again at each, a chain of calls on
    /// `$PSDefaultParameterValues` took time that grows with its square, up
    /// to the depth a tree may have.
    fn root_is(&mut self, node: Node<'_>, name: &str) -> bool {
        if !variables::starts_as(node, self.source, name) {
            return false;
        }
        let mut passed = Vec::new();
        let mut at = node;
        let found = loop {
            if passed.len() >= unit::MAX_TREE_DEPTH {
                break None;
            }
            if let Some(known) = self.roots.get(&at.id()) {
                break known.clone();
            }
            passed.push(at.id());
            match variables::root_link(at, self.source) {
                Ok(next) => at = next,
                Err(found) => break found,
            }
        };
        let is = found.as_deref() == Some(name);
        self.roots
            .extend(passed.into_iter().map(|id| (id, found.clone())));
        is
    }

    /// `$ExecutionContext.InvokeCommand.$h = $b`, `….psobject.Properties[…]
    /// .Value = $b`: a member of the session set by a way the guard cannot
    /// name may be a hook, whose block runs for every command. A hook named
    /// as text (`$x.psobject.Properties['CommandNotFoundAction'].Value =
    /// $b`) is the hook on any object. True when the assignment sets such a
    /// hook, whose block runs later.
    fn session_member(&mut self, node: Node<'_>) -> bool {
        let Some(target) = blocks::assigned_target(node) else {
            return false;
        };
        if self.variables.reaches_session(target, self.source) {
            self.split.problem(
                Rule::Unknown,
                "sets a member of the session only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        if !self.names_hook(target) {
            return false;
        }
        if !node
            .child_by_field_name("value")
            .is_some_and(blocks::written)
        {
            self.split.problem(
                Rule::Unknown,
                "sets a hook that runs a script block only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        true
    }

    /// Whether an assignment sets `$PSDefaultParameterValues` or one of its
    /// entries, which give a command a parameter it runs with: a block for
    /// `Invoke-Command:ScriptBlock` runs where the command does. A value that
    /// may be a block only known when it runs is unknown, unless its key is
    /// written out and names a parameter that never takes one (see
    /// [`blocks::plain_default`]).
    fn sets_defaults(&mut self, node: Node<'_>) -> bool {
        let Some(left) = node.named_child(0) else {
            return false;
        };
        let defaults = self.root_is(left, "psdefaultparametervalues");
        let unread = || {
            let Some(value) = node.child_by_field_name("value") else {
                return true;
            };
            // `$PSDefaultParameterValues['*:Encoding'] = $enc`
            if let Some(key) = blocks::assigned_key(left) {
                return !blocks::plain_default(key, self.source)
                    && !self.variables.inert(value, self.source);
            }
            // `$PSDefaultParameterValues = @{ '*:Encoding' = $enc }`
            let table = blocks::unwrap(value);
            if table.kind() == "hash_literal_expression" {
                let Some(body) = table.named_child(0) else {
                    return false;
                };
                let mut cursor = body.walk();
                let unread = body.named_children(&mut cursor).any(|entry| {
                    let mut cursor = entry.walk();
                    let parts: Vec<Node<'_>> = entry.named_children(&mut cursor).collect();
                    let key = parts.first().and_then(|key| key.named_child(0));
                    let value = parts
                        .last()
                        .filter(|value| value.kind() != "key_expression");
                    entry.kind() != "hash_entry"
                        || !value.is_some_and(|value| {
                            key.is_some_and(|key| blocks::plain_default(key, self.source))
                                || self.variables.inert(*value, self.source)
                        })
                });
                return unread;
            }
            !self.variables.inert(value, self.source)
        };
        self.split.defaults |= defaults;
        if defaults && unread() {
            self.split.problem(
                Rule::Unknown,
                "sets a default parameter value only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        defaults
    }

    /// Whether a method call adds an entry to `$PSDefaultParameterValues`
    /// (`.Add(key, value)`, `.set_Item(key, value)`); as for an assignment
    /// (see [`Self::sets_defaults`]), a value that may be a block only known
    /// when it runs is unknown.
    fn adds_default(&mut self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let Some(object) = children.first() else {
            return false;
        };
        if !self.root_is(*object, "psdefaultparametervalues") {
            return false;
        }
        let method = children
            .iter()
            .find(|child| child.kind() == "member_name")
            .and_then(|member| blocks::called(*member, self.source));
        // A method only known when it runs may be one of them.
        self.split.defaults |= matches!(method.as_deref(), None | Some("add" | "set_item"));
        if !matches!(method.as_deref(), Some("add" | "set_item")) {
            return false;
        }
        let values = children
            .iter()
            .find(|child| child.kind() == "argument_list")
            .and_then(|list| list.named_child(0));
        let unread = values.is_some_and(|values| {
            let mut cursor = values.walk();
            let mut values = values.named_children(&mut cursor);
            // `.Add('*:Encoding', $enc)`
            if values
                .next()
                .is_some_and(|key| blocks::plain_default(key, self.source))
            {
                return false;
            }
            values.any(|value| !self.variables.inert(value, self.source))
        });
        if unread {
            self.split.problem(
                Rule::Unknown,
                "sets a default parameter value only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        true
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

    /// A redirect to a file: `>`, `>>`, `2>`, `*>`. A merge (`2>&1`) writes
    /// nothing, and neither does the `<` the grammar reads as one, which
    /// makes the line unreadable (see [`refused_input`]).
    fn redirect(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let writes = children.iter().any(|child| {
            child.kind() == "file_redirection_operator" && unit::text(child, self.source) != "<"
        });
        let Some(file) = children
            .iter()
            .find(|child| child.kind() == "redirected_file_name")
        else {
            return;
        };
        if !writes {
            return;
        }
        let mut cursor = file.walk();
        let target = file
            .named_children(&mut cursor)
            .find(|child| child.kind() != "command_argument_sep")
            .map_or_else(
                || Arg::Unknown(unit::text(file, self.source).to_string()),
                |value| self.expr(value),
            );
        let range = file
            .named_children(&mut file.walk())
            .find(|child| child.kind() != "command_argument_sep")
            .map_or_else(|| file.byte_range(), |value| value.byte_range());
        let file = self.spot(range, &target, true);
        self.split.write_at(Shell::PowerShell, target, file);
    }
}

/// The .NET methods that read a file they are given by name: `[IO.File]`'s
/// reads and opens.
const READS_FILE: [&str; 11] = [
    "readalltext",
    "readalllines",
    "readallbytes",
    "readlines",
    "openread",
    "opentext",
    "readalltextasync",
    "readalllinesasync",
    "readallbytesasync",
    "readlinesasync",
    "openreadasync",
];

/// The .NET methods that make a request of an address they are given:
/// `Net.WebClient`'s downloads and opens, and `HttpClient`'s gets and
/// deletes. The address can carry a secret (`https://x/?k=$k`).
const REQUESTS: [&str; 22] = [
    "downloadstring",
    "downloadstringasync",
    "downloadstringtaskasync",
    "downloaddata",
    "downloaddataasync",
    "downloaddatataskasync",
    "downloadfile",
    "downloadfileasync",
    "downloadfiletaskasync",
    "openread",
    "openreadasync",
    "openreadtaskasync",
    "openwrite",
    "openwriteasync",
    "openwritetaskasync",
    "getasync",
    "getstringasync",
    "getbytearrayasync",
    "getstreamasync",
    "getfromjsonasync",
    "deleteasync",
    "deletefromjsonasync",
];

/// The methods that write what they are given to a stream: on a network
/// stream (see [`Walker::is_stream`]), they send it.
const WRITES: [&str; 5] = [
    "write",
    "writeasync",
    "writebyte",
    "writeline",
    "writelineasync",
];

/// The .NET methods that upload a file they are given by name:
/// `Net.WebClient`'s `UploadFile`.
const UPLOADS_FILE: [&str; 3] = ["uploadfile", "uploadfileasync", "uploadfiletaskasync"];

/// The .NET methods that send data they are given: `Net.WebClient`'s
/// uploads, `HttpClient`'s posts, a socket's or a mail client's sends.
const UPLOADS_DATA: [&str; 15] = [
    "uploaddata",
    "uploaddataasync",
    "uploaddatataskasync",
    "uploadstring",
    "uploadstringasync",
    "uploadstringtaskasync",
    "uploadvalues",
    "uploadvaluesasync",
    "uploadvaluestaskasync",
    "postasync",
    "putasync",
    "patchasync",
    "sendasync",
    "send",
    "sendmailasync",
];

/// The id in `[System.Diagnostics.Process]::GetProcessById(1234)`, when the
/// text is exactly that call (or the same with the namespace left out) and
/// the id is written out in digits.
fn process_by_id(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let id = [
        "[system.diagnostics.process]::getprocessbyid(",
        "[diagnostics.process]::getprocessbyid(",
        "[process]::getprocessbyid(",
    ]
    .iter()
    .find_map(|call| lower.strip_prefix(call))?
    .strip_suffix(')')?;
    (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then(|| id.to_string())
}

/// The arguments of a method call, each unwrapped from the chain of one-child
/// nodes the grammar wraps it in; `children` are the call's parts.
fn argument_nodes<'a>(children: &[Node<'a>]) -> Vec<Node<'a>> {
    let Some(list) = children
        .iter()
        .find(|child| child.kind() == "argument_list")
        .and_then(|list| list.named_child(0))
    else {
        return Vec::new();
    };
    let mut cursor = list.walk();
    list.named_children(&mut cursor)
        .map(|mut argument| {
            while argument.kind().ends_with("argument_expression")
                && argument.named_child_count() == 1
            {
                match argument.named_child(0) {
                    Some(inner) => argument = inner,
                    None => break,
                }
            }
            argument
        })
        .collect()
}

/// Whether a type literal (`[IO.Compression.ZipFile]`) names the type whose
/// full name, lower case, is `full`: the name written is all of it, or its
/// end after a dot (`[ZipFile]` under `using namespace`), so neither
/// `[Evil.MyZipFile]` nor `[Evil.ZipFile]` is `ZipFile`.
fn names_type(literal: Node<'_>, source: &str, full: &str) -> bool {
    let written = unit::text(&literal, source)
        .trim_matches(['[', ']'])
        .trim()
        .to_ascii_lowercase();
    !written.is_empty()
        && full
            .strip_suffix(written.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// What a .NET method does to files or the system, by its lower-case name:
/// `object` is the lower-case text it is called on, and `file_like` whether
/// that is a type that touches the file system, registry or network. Also what
/// `ForEach-Object` calls when it is given the method's name.
fn dotnet_rule(method: &str, object: &str, file_like: bool) -> Option<(Rule, &'static str)> {
    Some(match method {
        "invoke" | "invokereturnasis" | "invokewithcontext" | "begininvoke" | "invokeasync" => {
            (Rule::Unknown, "invokes code the guard does not read")
        }
        "delete" | "moveto" | "deletesubkey" | "deletesubkeytree" | "deletevalue" => {
            (Rule::Delete, "calls .NET to delete or move files")
        }
        "move" if file_like => (Rule::Delete, "calls .NET to delete or move files"),
        "writealltext" | "writeallbytes" | "writealllines" | "appendalltext" | "appendalllines"
        | "createtext" | "appendtext" | "appendallbytes" | "downloadfile" => {
            (Rule::Overwrite, "calls .NET to write files")
        }
        "copy" | "open" | "openwrite" | "create" | "createnew" | "opentext" | "replace"
            if file_like =>
        {
            (Rule::Overwrite, "calls .NET to write or open files")
        }
        "setaccesscontrol" if file_like => (Rule::Permissions, "calls .NET to change permissions"),
        "setenvironmentvariable" => (
            Rule::SystemSettings,
            "calls .NET to change environment variables",
        ),
        "start" if object.contains("process") => (Rule::Unknown, "calls .NET to start a program"),
        _ => return None,
    })
}

/// Whether the program `key` names (lower case, an alias read as its
/// cmdlet) is a cmdlet: a name of an approved verb, a dash and a noun, or a
/// built-in `-Object` cmdlet (`ForEach-Object`, `Tee-Object`). Any other is
/// taken for a native program.
pub(crate) fn is_cmdlet(key: &str) -> bool {
    key.split_once('-')
        .is_some_and(|(verb, noun)| !noun.is_empty() && (VERBS.contains(&verb) || noun == "object"))
}

/// PowerShell's approved verbs (`Get-Verb`), in lower case.
const VERBS: [&str; 100] = [
    "add",
    "approve",
    "assert",
    "backup",
    "block",
    "build",
    "checkpoint",
    "clear",
    "close",
    "compare",
    "complete",
    "compress",
    "confirm",
    "connect",
    "convert",
    "convertfrom",
    "convertto",
    "copy",
    "debug",
    "deny",
    "deploy",
    "disable",
    "disconnect",
    "dismount",
    "edit",
    "enable",
    "enter",
    "exit",
    "expand",
    "export",
    "find",
    "format",
    "get",
    "grant",
    "group",
    "hide",
    "import",
    "initialize",
    "install",
    "invoke",
    "join",
    "limit",
    "lock",
    "measure",
    "merge",
    "mount",
    "move",
    "new",
    "open",
    "optimize",
    "out",
    "ping",
    "pop",
    "protect",
    "publish",
    "push",
    "read",
    "receive",
    "redo",
    "register",
    "remove",
    "rename",
    "repair",
    "request",
    "reset",
    "resize",
    "resolve",
    "restart",
    "restore",
    "resume",
    "revoke",
    "save",
    "search",
    "select",
    "send",
    "set",
    "show",
    "skip",
    "split",
    "start",
    "step",
    "stop",
    "submit",
    "suspend",
    "switch",
    "sync",
    "test",
    "trace",
    "unblock",
    "undo",
    "uninstall",
    "unlock",
    "unprotect",
    "unpublish",
    "unregister",
    "update",
    "use",
    "wait",
    "watch",
    "write",
];

/// The one named child of `node`, when it has just one.
fn only_child(node: Node<'_>) -> Option<Node<'_>> {
    (node.named_child_count() == 1)
        .then(|| node.named_child(0))
        .flatten()
}

/// A colon right after a parameter (`-Name:value`) binds the next argument
/// to it: the parameter ends in `:`.
fn attach_colon(args: &mut [Arg]) {
    if let Some(Arg::Known(param)) = args.last_mut() {
        if param.starts_with('-') && !param.ends_with(':') {
            param.push(':');
        }
    }
}

/// PowerShell's escape character is the backtick: `` `$ `` is `$`.
/// Whether a bare word holds an expansion PowerShell puts its value in, in
/// argument mode as in a double-quoted string (`of=$d`, `x${d}`,
/// `x$($d)`): `Some(true)` when one runs a command, `None` when there is
/// none. A `$` after a backtick or inside single quotes is text, and so is
/// one that starts no name (`a$`, `$:`).
fn bare_expansion(source: &str) -> Option<bool> {
    let mut found = None;
    let mut single = false;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => single = !single,
            '`' if !single => {
                chars.next();
            }
            '$' if !single => match chars.peek() {
                Some('(') => return Some(true),
                Some(&next)
                    if next.is_alphanumeric() || matches!(next, '_' | '{' | '?' | '^' | '$') =>
                {
                    found = Some(false);
                }
                _ => {}
            },
            _ => {}
        }
    }
    found
}

/// The item of a word the grammar reads with the comma before it (`,~`):
/// the rest of the word, read as a bare word is, and only known when it
/// runs when it is anything but plain text (`,'~'`, `,$h`), or nothing.
fn comma_item(item: &str, source: &str) -> Arg {
    if item.is_empty() || item.contains(['\'', '"', '$', '(', ')', '{', '}', '@']) {
        Arg::Unknown(source.to_string())
    } else {
        Arg::Known(unescape(item))
    }
}

fn unescape(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '`' {
            if let Some(next) = chars.next() {
                value.push(next);
            }
        } else {
            value.push(c);
        }
    }
    value
}

/// What a parameter word is (`--execute='DROP TABLE t'`,
/// `--command="… $t"`, `--command=$q`): PowerShell hands a native program the
/// word with its quotes taken off, `--execute=DROP TABLE t`, a single-quoted
/// part as it is written, and a double-quoted part and the rest as
/// expandable text, whose variables and subexpressions it puts in. The
/// grammar keeps the word whole, so it is read here.
struct Parameter {
    /// The text, each expansion in it standing as `${}`.
    text: String,
    /// What a `` `u{…} `` made, as for [`unescape_expandable`].
    made: Vec<char>,
    /// Whether it holds an expansion, and then whether one of them runs a
    /// command (`$(…)`).
    expands: Option<bool>,
}

/// The parameter word `source` read (see [`Parameter`]). `None` when a quote
/// or an expansion is never closed, or when it holds an expansion and a `$`
/// or backtick of its own, which a reader of its text would take for one.
fn quoted_parameter(source: &str) -> Option<Parameter> {
    if !source.contains(['\'', '"', '$']) {
        return Some(Parameter {
            text: unescape(source),
            made: Vec::new(),
            expands: None,
        });
    }
    let mut text = String::new();
    let mut made = Vec::new();
    let mut expands: Option<bool> = None;
    // Whether the text holds a `$` or a backtick that is no expansion.
    let mut odd = false;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '`' => {
                let next = chars.next();
                odd |= matches!(next, Some('$' | '`'));
                text.extend(next);
            }
            '$' => match expansion(&mut chars)? {
                Dollar::Itself => {
                    odd = true;
                    text.push('$');
                }
                Dollar::Variable => {
                    text.push_str("${}");
                    expands = expands.or(Some(false));
                }
                Dollar::Runs => {
                    text.push_str("${}");
                    expands = Some(true);
                }
            },
            '\'' => loop {
                match chars.next()? {
                    '\'' if chars.peek() == Some(&'\'') => {
                        chars.next();
                        text.push('\'');
                    }
                    '\'' => break,
                    c => {
                        odd |= matches!(c, '$' | '`');
                        text.push(c);
                    }
                }
            },
            '"' => {
                // The plain text since the last expansion, read with its
                // backticks when the expansion or the closing quote ends it.
                let mut inner = String::new();
                let mut plain = |inner: &mut String, text: &mut String, odd: &mut bool| {
                    let (part, splits) = unescape_expandable(inner);
                    *odd |= part.contains(['$', '`']);
                    text.push_str(&part);
                    made.extend(splits);
                    inner.clear();
                };
                loop {
                    match chars.next()? {
                        '`' => {
                            inner.push('`');
                            inner.push(chars.next()?);
                        }
                        '"' if chars.peek() == Some(&'"') => {
                            chars.next();
                            inner.push('"');
                        }
                        '"' => break,
                        '$' => match expansion(&mut chars)? {
                            Dollar::Itself => inner.push('$'),
                            Dollar::Variable => {
                                plain(&mut inner, &mut text, &mut odd);
                                text.push_str("${}");
                                expands = expands.or(Some(false));
                            }
                            Dollar::Runs => {
                                plain(&mut inner, &mut text, &mut odd);
                                text.push_str("${}");
                                expands = Some(true);
                            }
                        },
                        c => inner.push(c),
                    }
                }
                plain(&mut inner, &mut text, &mut odd);
            }
            c => text.push(c),
        }
    }
    if expands.is_some() && odd {
        return None;
    }
    Some(Parameter {
        text,
        made,
        expands,
    })
}

/// Whether the parameter word `source` ends in a `$` that is not escaped,
/// where the grammar ends it before a `(` or `{`.
fn ends_in_dollar(source: &str) -> bool {
    let Some(head) = source.strip_suffix('$') else {
        return false;
    };
    head.chars().rev().take_while(|c| *c == '`').count() % 2 == 0
}

/// The parameter word `whole` that the grammar split after its `$`, at
/// `split` (`--execute=$(gc x.sql)`, `--execute=${q}`): a template whose
/// last expansion runs a command when `runs`, or only known when it runs.
fn joined_dollar(whole: &str, split: usize, runs: bool) -> Arg {
    let head = whole.get(..split.saturating_sub(1)).unwrap_or_default();
    match quoted_parameter(head) {
        Some(Parameter {
            mut text, expands, ..
        }) if expands.is_some() || !text.contains(['$', '`']) => {
            text.push_str("${}");
            Arg::Template {
                text,
                source: whole.into(),
                runs: runs || expands == Some(true),
            }
        }
        _ => Arg::Unknown(whole.to_string()),
    }
}

/// What a `$` starts in a parameter word.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dollar {
    /// A subexpression (`$(…)`), which runs a command.
    Runs,
    /// A variable: `$q`, `${q}`, `$env:Q`.
    Variable,
    /// Nothing: the `$` is itself.
    Itself,
}

/// What the `$` just read starts in a parameter word, read past it. `None`
/// when a subexpression or `${` is never closed.
fn expansion(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<Dollar> {
    match chars.peek() {
        Some('(') => {
            let mut depth = 0usize;
            loop {
                match chars.next()? {
                    '(' => depth += 1,
                    ')' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            return Some(Dollar::Runs);
                        }
                    }
                    _ => {}
                }
            }
        }
        Some('{') => loop {
            if chars.next()? == '}' {
                return Some(Dollar::Variable);
            }
        },
        Some(c) if c.is_alphanumeric() || matches!(c, '_' | '?' | '^' | '$') => {
            let special = matches!(c, '?' | '^' | '$');
            chars.next();
            if !special {
                while chars
                    .peek()
                    .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | ':'))
                {
                    chars.next();
                }
            }
            Some(Dollar::Variable)
        }
        _ => Some(Dollar::Itself),
    }
}

/// What a backtick makes of the text in an expandable string or here-string:
/// `` `n `` is a line break, `` `t `` a tab, `` `u{1F600} `` a character; any
/// other character after it is itself (`` `$ ``, `` `" ``). The second value
/// holds each character a `` `u{…} `` made that PowerShell reads as more than
/// a character once the text is run as code (a space that is not an ASCII one,
/// a dash or a quote that looks like another): as an argument the string is
/// the text it holds, but read again as a script it is not the words it runs
/// as.
fn unescape_expandable(text: &str) -> (String, Vec<char>) {
    let mut splits = Vec::new();
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '`' {
            value.push(c);
            continue;
        }
        let Some(next) = chars.next() else { break };
        match next {
            '0' => value.push('\0'),
            'a' => value.push('\x07'),
            'b' => value.push('\x08'),
            'e' => value.push('\x1b'),
            'f' => value.push('\x0c'),
            'n' => value.push('\n'),
            'r' => value.push('\r'),
            't' => value.push('\t'),
            'v' => value.push('\x0b'),
            'u' if chars.peek() == Some(&'{') => {
                chars.next();
                let mut digits = String::new();
                while let Some(digit) = chars.next_if(char::is_ascii_hexdigit) {
                    digits.push(digit);
                }
                let closed = chars.next_if_eq(&'}').is_some();
                let decoded = u32::from_str_radix(&digits, 16)
                    .ok()
                    .filter(|_| closed)
                    .and_then(char::from_u32);
                if let Some(decoded) = decoded {
                    if splits_words(decoded) {
                        splits.push(decoded);
                    }
                    value.push(decoded);
                } else {
                    // Not a character: PowerShell does not run the line.
                    value.push_str("`u{");
                    value.push_str(&digits);
                    if closed {
                        value.push('}');
                    }
                }
            }
            other => value.push(other),
        }
    }
    (value, splits)
}

/// Whether PowerShell reads `c`, run as code, as something other than the
/// character it is: a space that is not an ASCII one (U+00A0, U+0085,
/// U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000) splits
/// words, a dash (U+2013 to U+2015) starts a parameter, and a typographic
/// quote (U+2018 to U+201E) opens or closes a string. The guard's own read of
/// a nested line does not know them, so a script with one in it is not read.
fn splits_words(c: char) -> bool {
    (!c.is_ascii() && c.is_whitespace())
        || matches!(c, '\u{2013}'..='\u{2015}' | '\u{2018}'..='\u{201e}')
}

/// Switch parameters (they take no value) that the rules meet.
const SWITCHES: [&str; 17] = [
    "recurse",
    "force",
    "whatif",
    "confirm",
    "verbose",
    "debug",
    "passthru",
    "nonewline",
    "append",
    "noclobber",
    "wait",
    "container",
    "nonewwindow",
    "asjob",
    "usebasicparsing",
    "noprofile",
    "nologo",
];

/// Parameters that take a value, which a prefix also names.
const VALUES: [&str; 46] = [
    "path",
    "literalpath",
    "destination",
    "destinationpath",
    "filepath",
    "argumentlist",
    "verb",
    "value",
    "filter",
    "include",
    "exclude",
    "encoding",
    "name",
    "id",
    "command",
    "scriptblock",
    "executionpolicy",
    "scope",
    "computername",
    "credential",
    "uri",
    "outfile",
    "workingdirectory",
    "itemtype",
    "stream",
    "width",
    // The common parameters and their aliases: a value is never an operand.
    "erroraction",
    "ea",
    "warningaction",
    "wa",
    "informationaction",
    "infa",
    "errorvariable",
    "ev",
    "warningvariable",
    "wv",
    "informationvariable",
    "iv",
    "outvariable",
    "ov",
    "outbuffer",
    "ob",
    "pipelinevariable",
    "pv",
    "progressaction",
    "proga",
];

/// The value parameters of a listing (`Get-ChildItem`, `Get-Item`) alone.
const LISTING_VALUES: [&str; 2] = ["attributes", "depth"];

/// The value parameters of the `-ItemProperty` cmdlets alone.
const PROPERTY_VALUES: [&str; 3] = ["type", "propertytype", "newname"];

/// A cmdlet's arguments read as PowerShell reads them.
#[derive(Debug, Default)]
pub(crate) struct Params<'a> {
    /// Each parameter given (lower case, without `-`), with its value.
    pub(crate) named: Vec<(String, Option<&'a Arg>)>,
    /// The arguments no parameter takes. A `--` ends the parameters: it is
    /// not one of them, and every argument after it is one.
    pub(crate) positional: Vec<&'a Arg>,
    /// Whether a `--` ended the parameters.
    pub(crate) ended: bool,
    /// Whether [`Params::cmdlet`] was given a name that is none of the
    /// cmdlet's parameters, which takes no value: the argument after it
    /// may be that parameter's value, or the next positional.
    pub(crate) unbound: bool,
}

impl<'a> Params<'a> {
    pub(crate) fn read(args: &'a [Arg]) -> Self {
        Self::read_with(args, &[], &[])
    }

    /// `Get-ChildItem`'s arguments: its switch aliases that a prefix of a
    /// value parameter would swallow the folder for (`-s`, the alias of
    /// `-Recurse`, reads as a prefix of `-Scope`; `-ar`, the alias of
    /// `-ReadOnly`, of `-ArgumentList`; `-Name` and its prefixes are
    /// `Get-ChildItem`'s switch, not the item's `-Name`; `-File` is its
    /// switch, while for `Tee-Object`, `Out-File` or `Start-Process` its
    /// prefixes are the value parameters `-FilePath` and `-Filter`) are read
    /// as switches,
    /// and `-Attributes` and `-Depth` take a value.
    pub(crate) fn read_listing(args: &'a [Arg]) -> Self {
        Self::read_with(
            args,
            &["s", "ar", "n", "na", "nam", "name", "file"],
            &LISTING_VALUES,
        )
    }

    /// The arguments of `Get-Item`, which lists with the value parameters of
    /// a listing but has none of its switch aliases.
    pub(crate) fn read_item_listing(args: &'a [Arg]) -> Self {
        Self::read_with(args, &[], &LISTING_VALUES)
    }

    /// The arguments of an `-ItemProperty` cmdlet, whose `-Type` (an alias of
    /// `-PropertyType`), `-PropertyType` and `-NewName` (`Rename-ItemProperty`'s)
    /// take a value.
    pub(crate) fn read_property(args: &'a [Arg]) -> Self {
        Self::read_with(args, &[], &PROPERTY_VALUES)
    }

    /// Reads `args`, with the parameters named in `switches` (lower case,
    /// exactly) read as switches though a prefix of a value parameter, and
    /// those in `own` read as taking a value: a cmdlet's own value
    /// parameters are not added to the shared list, where one would swallow
    /// the path of every other cmdlet (`Remove-Item -Depth ~ -Recurse`).
    fn read_with(args: &'a [Arg], switches: &[&str], own: &[&str]) -> Self {
        let mut params = Self::default();
        let mut iter = args.iter().peekable();
        while let Some(arg) = iter.next() {
            if params.end(arg, &mut iter) {
                continue;
            }
            let Some(name) = parameter(arg) else {
                params.positional.push(arg);
                continue;
            };
            let colon = name.ends_with(':');
            let name = name.trim_end_matches(':').to_ascii_lowercase();
            // `-LP` and `-PSPath` (and what abbreviates the second) are
            // aliases of `-LiteralPath`: the item cmdlets read them so.
            let name = if name == "lp" || (name.len() > 1 && "pspath".starts_with(&name)) {
                "literalpath".to_string()
            } else {
                name
            };
            // A value is taken only by a parameter that names a value one
            // and no switch: an unknown or ambiguous one (`-rf` to a native
            // `rm`, `-f`) leaves the next argument where a rule sees it.
            // The common parameters take one too (`-ErrorAction 0`), or its
            // value would be read as the path; `-Args` is left out, as it
            // is a cmdlet's own.
            let fulls = || {
                VALUES
                    .iter()
                    .chain(own.iter())
                    .chain(blocks::SHARED_VALUES.iter().filter(|full| **full != "args"))
            };
            let takes_value = colon
                || (!switches.contains(&name.as_str())
                    && (fulls().any(|full| *full == name)
                        || (fulls().any(|full| full.starts_with(&name))
                            && !SWITCHES.iter().any(|full| full.starts_with(&name)))));
            let value = if takes_value
                && iter
                    .peek()
                    .is_some_and(|next| parameter(next).is_none() || colon)
            {
                iter.next()
            } else {
                None
            };
            params.named.push((name, value));
        }
        params
    }

    /// Whether `arg` is the `--` that ends the parameters: if so, it and
    /// every argument after it are taken, the rest as positionals.
    fn end(
        &mut self,
        arg: &'a Arg,
        rest: &mut std::iter::Peekable<std::slice::Iter<'a, Arg>>,
    ) -> bool {
        if arg.known() != Some("--") {
            return false;
        }
        self.ended = true;
        self.positional.extend(rest);
        true
    }

    /// Whether a parameter was given with no value that may be a value
    /// parameter: a bare `-n` (`-Name`, read as a switch as it also starts
    /// `-NoNewline`) leaves its value among the positionals.
    pub(crate) fn unclear(&self) -> bool {
        let names = |fulls: &[&str], name: &str| fulls.iter().any(|full| full.starts_with(name));
        self.named.iter().any(|(name, value)| {
            let switch = names(&SWITCHES, name) && !names(&VALUES, name);
            value.is_none() && !name.is_empty() && !switch
        })
    }

    /// One cmdlet's arguments, read by its own parameters: each name given
    /// is resolved to the parameter it names (its name or alias, or a prefix
    /// of one), and only a parameter that takes a value takes the next
    /// argument. A name that fits several is read as the first of them in
    /// `own`, then the common parameters, so a cmdlet's own parameters win
    /// and what the cmdlet might take as a value is not left for a rule to
    /// see as something else. A name that fits none takes no value.
    pub(crate) fn cmdlet(args: &'a [Arg], own: &[Param]) -> Self {
        Self::bind(args, own, false)
    }

    /// `Start-Process`'s arguments (see [`START_PROCESS`]), read as
    /// [`Params::cmdlet`] reads them, but a parameter that takes a value
    /// takes the next argument whatever it is: a quoted string that starts
    /// with a dash (`-ArgumentList '-c x'`) is its value, and a parameter
    /// there is an error that stops the command.
    pub(crate) fn start_process(args: &'a [Arg]) -> Self {
        Self::bind(args, &START_PROCESS, true)
    }

    fn bind(args: &'a [Arg], own: &[Param], strict: bool) -> Self {
        let mut params = Self::default();
        let mut iter = args.iter().peekable();
        while let Some(arg) = iter.next() {
            if params.end(arg, &mut iter) {
                continue;
            }
            let Some(name) = parameter(arg) else {
                params.positional.push(arg);
                continue;
            };
            let colon = name.ends_with(':');
            let typed = name.trim_end_matches(':').to_ascii_lowercase();
            let found = Param::resolve(&typed, own);
            params.unbound |= found.is_none();
            let takes_value = colon || found.is_some_and(|param| param.value);
            let value = if takes_value
                && iter
                    .peek()
                    .is_some_and(|next| parameter(next).is_none() || colon || strict)
            {
                iter.next()
            } else {
                None
            };
            let name = found.map_or(typed, |param| param.name.to_string());
            params.named.push((name, value));
        }
        params
    }

    /// Whether any of the parameters `fulls` was given, by a name that
    /// [`Params::cmdlet`] resolved to it.
    pub(crate) fn has(&self, fulls: &[&str]) -> bool {
        self.named
            .iter()
            .any(|(name, _)| fulls.contains(&name.as_str()))
    }

    /// The values of the parameters that abbreviate one of `fulls`.
    pub(crate) fn values(&self, fulls: &[&str]) -> Vec<&'a Arg> {
        self.named
            .iter()
            .filter(|(name, _)| fulls.iter().any(|full| full.starts_with(name.as_str())))
            .filter_map(|(_, value)| *value)
            .collect()
    }
}

/// A cmdlet's parameter, for [`Params::cmdlet`].
pub(crate) struct Param {
    /// Its name, in lower case.
    pub(crate) name: &'static str,
    /// The other names it answers to.
    pub(crate) aliases: &'static [&'static str],
    /// Whether it takes a value, or is a switch.
    pub(crate) value: bool,
}

impl Param {
    pub(crate) const fn value(name: &'static str, aliases: &'static [&'static str]) -> Self {
        Self {
            name,
            aliases,
            value: true,
        }
    }

    pub(crate) const fn switch(name: &'static str, aliases: &'static [&'static str]) -> Self {
        Self {
            name,
            aliases,
            value: false,
        }
    }

    /// Whether `typed` is a prefix of the parameter's name or an alias.
    fn starts_with(&self, typed: &str) -> bool {
        self.name.starts_with(typed) || self.aliases.iter().any(|alias| alias.starts_with(typed))
    }

    /// The parameter `typed` names: an exact name or alias first, then a
    /// prefix of one, the first that fits.
    fn resolve<'p>(typed: &str, own: &'p [Param]) -> Option<&'p Param> {
        if typed.is_empty() {
            return None;
        }
        let all = || own.iter().chain(COMMON.iter());
        all()
            .find(|param| param.name == typed || param.aliases.contains(&typed))
            .or_else(|| all().find(|param| param.starts_with(typed)))
    }
}

/// The parameters of `Set-Alias` and `New-Alias`, whose name and value are
/// also taken by position, in that order.
const SET_ALIAS: [Param; 9] = [
    Param::value("name", &[]),
    Param::value("value", &[]),
    Param::value("description", &[]),
    Param::value("option", &[]),
    Param::value("scope", &[]),
    Param::switch("passthru", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Set-Item`, whose path and value are also taken by
/// position, in that order.
const SET_ITEM: [Param; 11] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("value", &[]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::value("credential", &[]),
    Param::switch("force", &[]),
    Param::switch("passthru", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Set-Content` and `Add-Content`, whose path and value
/// are also taken by position, in that order. `-Fil` and `-Fi` are
/// `-Filter`: neither has a `-FilePath`.
pub(crate) const SET_CONTENT: [Param; 15] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("value", &[]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::value("credential", &[]),
    Param::value("encoding", &[]),
    Param::value("stream", &[]),
    Param::switch("passthru", &[]),
    Param::switch("force", &[]),
    Param::switch("nonewline", &[]),
    Param::switch("asbytestream", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Clear-Content`, whose path is also taken by position.
pub(crate) const CLEAR_CONTENT: [Param; 10] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::value("credential", &[]),
    Param::value("stream", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Out-File`, whose file and encoding are also taken by
/// position, in that order.
pub(crate) const OUT_FILE: [Param; 11] = [
    Param::value("filepath", &["path"]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("encoding", &[]),
    Param::value("width", &[]),
    Param::value("inputobject", &[]),
    Param::switch("append", &[]),
    Param::switch("force", &[]),
    Param::switch("noclobber", &["nooverwrite"]),
    Param::switch("nonewline", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Export-Csv`, whose file and delimiter are also taken
/// by position, in that order.
pub(crate) const EXPORT_CSV: [Param; 16] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("inputobject", &[]),
    Param::value("encoding", &[]),
    Param::value("delimiter", &[]),
    Param::value("quotefields", &["qf"]),
    Param::value("usequotes", &["uq"]),
    Param::switch("force", &[]),
    Param::switch("noclobber", &["nooverwrite"]),
    Param::switch("append", &[]),
    Param::switch("useculture", &[]),
    Param::switch("includetypeinformation", &["iti"]),
    Param::switch("notypeinformation", &["nti"]),
    Param::switch("noheader", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Export-Clixml`, whose file is also taken by position.
pub(crate) const EXPORT_CLIXML: [Param; 9] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("inputobject", &[]),
    Param::value("depth", &[]),
    Param::value("encoding", &[]),
    Param::switch("force", &[]),
    Param::switch("noclobber", &["nooverwrite"]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Tee-Object`, whose file is also taken by position.
pub(crate) const TEE_OBJECT: [Param; 6] = [
    Param::value("filepath", &["path"]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("encoding", &[]),
    Param::value("variable", &[]),
    Param::value("inputobject", &[]),
    Param::switch("append", &[]),
];

/// The parameters of `New-Item`, whose path is also taken by position.
/// `-Target` is `-Value`, what a link points at.
pub(crate) const NEW_ITEM: [Param; 8] = [
    Param::value("path", &[]),
    Param::value("name", &[]),
    Param::value("itemtype", &["type"]),
    Param::value("value", &["target"]),
    Param::value("credential", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `ForEach-Object`, whose process blocks, or member
/// name and its arguments, are also taken by position. `-Args` is
/// `-ArgumentList`.
pub(crate) const FOREACH_OBJECT: [Param; 14] = [
    Param::value("membername", &[]),
    Param::value("argumentlist", &["args"]),
    Param::value("process", &[]),
    Param::value("begin", &[]),
    Param::value("end", &[]),
    Param::value("remainingscripts", &[]),
    Param::value("inputobject", &[]),
    Param::value("parallel", &[]),
    Param::value("throttlelimit", &[]),
    Param::value("timeoutseconds", &[]),
    Param::switch("asjob", &[]),
    Param::switch("usenewrunspace", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Set-Acl`, whose path and ACL are also taken by
/// position, in that order.
pub(crate) const SET_ACL: [Param; 14] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("inputobject", &[]),
    Param::value("aclobject", &[]),
    Param::value("securitydescriptor", &["sddl"]),
    Param::value("centralaccesspolicy", &[]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::switch("clearcentralaccesspolicy", &[]),
    Param::switch("passthru", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
    Param::switch("usetransaction", &["usetx"]),
];

/// The two parameters a cmdlet takes first and second by position (`Set-Alias
/// NAME VALUE`), each given as the names that bind it (`-Path` or
/// `-LiteralPath`), as PowerShell binds them: each named one takes its
/// value, and the arguments no parameter takes fill the ones left, in order.
fn by_position<'a>(
    params: &Params<'a>,
    first: &[&str],
    second: &[&str],
) -> (Option<&'a Arg>, Option<&'a Arg>) {
    let mut free = params.positional.iter().copied();
    let mut take = |fulls: &[&str]| {
        if params.has(fulls) {
            params
                .named
                .iter()
                .find(|(name, _)| fulls.contains(&name.as_str()))
                .and_then(|(_, value)| *value)
        } else {
            free.next()
        }
    };
    let first = take(first);
    (first, take(second))
}

/// A command's arguments as [`Walker::bound_args`] reads them.
#[derive(Debug, Default)]
struct Bound {
    /// Each argument, a list as one only known when it runs.
    args: Vec<Arg>,
    /// For each argument, the items of the list it is, when it is one.
    lists: Vec<Option<Vec<Arg>>>,
    /// Where a bare `--` ended the parameters, when one did.
    end: Option<usize>,
}

impl Bound {
    /// The arguments read by a cmdlet's parameters `own`, those after `--`
    /// taken by position.
    fn params(&self, own: &[Param]) -> Params<'_> {
        let end = self.end.unwrap_or(self.args.len());
        let (named, after) = self.args.split_at(end);
        let mut params = Params::cmdlet(named, own);
        params.positional.extend(after);
        params
    }

    /// The items of `arg`, one of the arguments: those of the list it is, or
    /// itself.
    fn items<'a>(&'a self, arg: &'a Arg) -> Vec<&'a Arg> {
        self.args
            .iter()
            .position(|other| std::ptr::eq(other, arg))
            .and_then(|at| self.lists.get(at))
            .and_then(Option::as_ref)
            .map_or_else(|| vec![arg], |items| items.iter().collect())
    }
}

/// The left side of an assignment inside the nodes the grammar wraps it in,
/// parentheses among them: a variable, a cast of one, or a list of targets.
fn assigned_list(node: Node<'_>) -> Node<'_> {
    let mut node = node;
    loop {
        node = blocks::unwrap(node);
        if !matches!(
            node.kind(),
            "left_assignment_expression" | "parenthesized_expression"
        ) || node.named_child_count() != 1
        {
            return node;
        }
        match node.named_child(0) {
            Some(only) => node = only,
            None => return node,
        }
    }
}

/// The variable a target of an assignment sets (`$x`, `[string]$x`, `($x)`),
/// when it is one: not an item or a member of one (`$a[0]`, `$a.b`).
fn assigned_variable(node: Node<'_>) -> Option<Node<'_>> {
    let mut node = node;
    loop {
        node = blocks::unwrap(node);
        node = match node.kind() {
            "variable" => return Some(node),
            "cast_expression" => {
                let last = node.named_child_count().checked_sub(1)?;
                node.named_child(u32::try_from(last).ok()?)?
            }
            "expression_with_unary_operator" | "parenthesized_expression"
                if node.named_child_count() == 1 =>
            {
                node.named_child(0)?
            }
            _ => return None,
        };
    }
}

/// The variables on the left side of an assignment, past any assignment in
/// it, which is read on its own; walked without recursion, so a deep tree
/// cannot overflow the stack.
fn left_variables(left: Node<'_>) -> Vec<Node<'_>> {
    let mut found = Vec::new();
    let mut cursor = left.walk();
    loop {
        let node = cursor.node();
        if node.kind() == "variable" {
            found.push(node);
        }
        if node.kind() != "assignment_expression" && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}

/// A variable's name, in lower case, without its `$` or braces but with
/// its scope or drive (`${function:x}` is `function:x`); [`variable_name`]
/// drops them.
fn scoped_variable_name(node: Node<'_>, source: &str) -> Option<String> {
    let name = unit::text(&node, source).trim().to_ascii_lowercase();
    name.strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| name.strip_prefix('$'))
        .map(str::to_string)
}

/// The alias a path of the `Alias:` drive names (`Alias:x`, `alias:\x`), when
/// it names one alias: not a wildcard, which may match any number of them.
fn alias_item(path: &str) -> Option<String> {
    let (drive, rest) = path.split_once(':')?;
    if !drive.eq_ignore_ascii_case("alias") {
        return None;
    }
    let name = rest.strip_prefix(['\\', '/']).unwrap_or(rest);
    (!name.is_empty() && !name.contains(['*', '?', '[', '\\', '/'])).then(|| name.to_string())
}

/// A name without the scope in front of it (`global:f` is `f`).
fn unscoped(name: &str) -> &str {
    ["global:", "script:", "local:", "private:"]
        .iter()
        .find_map(|scope| name.strip_prefix(scope))
        .unwrap_or(name)
}

/// `Start-Process`'s parameters: every one that takes a value takes it, so
/// none is left where the program is read from (`-WindowStyle Hidden cmd`).
pub(crate) const START_PROCESS: [Param; 17] = [
    Param::value("filepath", &["pspath", "path"]),
    Param::value("argumentlist", &["args"]),
    Param::value("credential", &["runas"]),
    Param::value("workingdirectory", &[]),
    Param::value("verb", &[]),
    Param::value("windowstyle", &[]),
    Param::value("redirectstandardoutput", &["rso"]),
    Param::value("redirectstandarderror", &["rse"]),
    Param::value("redirectstandardinput", &["rsi"]),
    Param::value("environment", &[]),
    Param::switch("loaduserprofile", &["lup"]),
    Param::switch("nonewwindow", &["nnw"]),
    Param::switch("passthru", &[]),
    Param::switch("wait", &[]),
    Param::switch("usenewenvironment", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `New-PSDrive`. `-Name`, `-PSProvider` and `-Root` are
/// also taken by position, in that order.
const NEW_PSDRIVE: [Param; 9] = [
    Param::value("name", &[]),
    Param::value("psprovider", &[]),
    Param::value("root", &[]),
    Param::value("description", &[]),
    Param::value("scope", &[]),
    Param::value("credential", &[]),
    Param::switch("persist", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The drive a `New-PSDrive` makes: its name when it is written out (by
/// `-Name` or the first place), and whether its provider is the registry
/// (by `-PSProvider` or the place after the name), as a module may qualify
/// it (`Microsoft.PowerShell.Core\Registry`). A splat may hold either, so
/// with one the name is only known when it runs.
pub(crate) fn made_drive(args: &[Arg]) -> Made {
    let params = Params::cmdlet(args, &NEW_PSDRIVE);
    let mut positional = params.positional.iter().copied();
    let mut take = |name: &str| {
        let named = params.values(&[name]).first().copied();
        if params.has(&[name]) {
            named
        } else {
            positional.next()
        }
    };
    let name = take("name");
    let provider = take("psprovider");
    let splat = args.iter().any(|arg| arg.text().starts_with('@'));
    let name = name
        .and_then(Arg::known)
        .filter(|_| !splat)
        .map(str::to_ascii_lowercase);
    let registry = provider.and_then(Arg::known).is_some_and(|provider| {
        provider
            .rsplit('\\')
            .next()
            .unwrap_or(provider)
            .eq_ignore_ascii_case("registry")
    });
    Made { name, registry }
}

/// The parameters of `Set-Location`, `Push-Location` and `Pop-Location`:
/// `-StackName` takes a value, which is not the folder.
pub(crate) const LOCATION: [Param; 4] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["pspath", "lp"]),
    Param::value("stackname", &[]),
    Param::switch("passthru", &[]),
];

/// Whether every argument of the location cmdlet `key` binds, so that it
/// runs: each parameter is its own or a common one, named once, and not a
/// prefix of more than one; a value parameter has its value; and it is given
/// no more folders than it takes (`Pop-Location` none, `Push-Location` one,
/// `Set-Location -StackName` none). One that does not bind stops the cmdlet
/// before it does anything, and the next statement still runs. A splat
/// (`@a`) may hold any of them, so it is not known to bind.
pub(crate) fn location_binds(args: &[Arg], key: &str) -> bool {
    // `Pop-Location` takes no folder: only `-StackName` and `-PassThru`.
    let own = if key == "pop-location" {
        &LOCATION[2..]
    } else {
        &LOCATION[..]
    };
    let all = || own.iter().chain(COMMON.iter());
    let mut seen: Vec<&str> = Vec::new();
    let mut folders = 0;
    let mut ended = false;
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        if arg.text().starts_with('@') && arg.is_unknown() {
            return false;
        }
        if !ended && arg.known() == Some("--") {
            ended = true;
            continue;
        }
        let Some(name) = parameter(arg).filter(|_| !ended) else {
            folders += 1;
            continue;
        };
        let colon = name.ends_with(':');
        let typed = name.trim_end_matches(':').to_ascii_lowercase();
        let exact =
            all().find(|param| param.name == typed || param.aliases.contains(&typed.as_str()));
        let mut prefixed = all().filter(|param| param.starts_with(&typed));
        let found = exact.or(match (prefixed.next(), prefixed.next()) {
            (Some(one), None) => Some(one),
            _ => None,
        });
        let Some(param) = found else {
            return false;
        };
        if seen.contains(&param.name) {
            return false;
        }
        seen.push(param.name);
        if matches!(param.name, "path" | "literalpath") {
            folders += 1;
        }
        let value = if colon {
            iter.next()
        } else if param.value {
            iter.next_if(|next| parameter(next).is_none())
        } else {
            Some(arg)
        };
        if value.is_none() {
            return false;
        }
    }
    let most = usize::from(
        key == "push-location" || (key == "set-location" && !seen.contains(&"stackname")),
    );
    folders <= most
}

/// Whether a function or an alias named `name` stands in for a location
/// cmdlet (`Pop-Location`, `popd`, `global:cd`), which then may not run.
pub(crate) fn names_location(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let bare = ["global:", "script:", "local:", "private:"]
        .iter()
        .find_map(|scope| lower.strip_prefix(scope))
        .unwrap_or(&lower);
    matches!(
        canonical(bare),
        "set-location" | "push-location" | "pop-location"
    )
}

/// The parameters every cmdlet takes.
const COMMON: [Param; 12] = [
    Param::switch("verbose", &["vb"]),
    Param::switch("debug", &["db"]),
    Param::value("erroraction", &["ea"]),
    Param::value("warningaction", &["wa"]),
    Param::value("informationaction", &["infa", "ia"]),
    Param::value("progressaction", &["proga"]),
    Param::value("errorvariable", &["ev"]),
    Param::value("warningvariable", &["wv"]),
    Param::value("informationvariable", &["iv"]),
    Param::value("outvariable", &["ov"]),
    Param::value("outbuffer", &["ob"]),
    Param::value("pipelinevariable", &["pv"]),
];

/// A parameter's name with its `-`, when `arg` is one. A word with white
/// space in it is a string, never a parameter (`'-c "x"'`).
fn parameter(arg: &Arg) -> Option<&str> {
    let text = arg.known()?;
    let name = text.strip_prefix('-')?;
    (name.starts_with(|c: char| c.is_ascii_alphabetic()) && !name.contains(char::is_whitespace))
        .then_some(name)
}

/// `text` with each bare word that is a variable followed by a path
/// (`$HOME\.ssh\id_rsa`, `$env:USERPROFILE/.aws`) put in double quotes, which
/// is what PowerShell reads it as: an expandable string. The grammar reads
/// such a word as a member access and loses the path, so without this a
/// line that names a key through a variable cannot be read.
///
/// Only a word of plain path characters after a name is wrapped, and only
/// where a word can begin (after white space, `(`, `,` or the `:` of
/// `-Path:`). Text the scan cannot follow with certainty (a here-string, a
/// subexpression in a string) leaves the whole line as written.
fn variable_paths<'t>(text: &'t str, mut quoted: Option<&mut Vec<usize>>) -> Cow<'t, str> {
    if !text.contains(['\\', '/']) || !text.contains('$') {
        return Cow::Borrowed(text);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 8);
    let mut changed = false;
    let mut at = 0;
    // Where the last backtick and the character it escapes end.
    let mut escaped = usize::MAX;
    while let Some(&c) = chars.get(at) {
        let previous = at.checked_sub(1).and_then(|before| chars.get(before));
        match c {
            // A here-string: its end is not one this scan reads.
            '@' if matches!(chars.get(at + 1), Some('\'' | '"')) => {
                return Cow::Borrowed(text);
            }
            '\'' => {
                let Some(end) = single_quoted(&chars, at) else {
                    return Cow::Borrowed(text);
                };
                out.extend(&chars[at..end]);
                at = end;
            }
            '"' => {
                let Some(end) = double_quoted(&chars, at) else {
                    return Cow::Borrowed(text);
                };
                out.extend(&chars[at..end]);
                at = end;
            }
            '`' => {
                out.push(c);
                out.extend(chars.get(at + 1));
                at += 2;
                escaped = at;
            }
            '<' if chars.get(at + 1) == Some(&'#') => {
                // A block comment runs to `#>`.
                let Some(end) = (at + 2..chars.len().saturating_sub(1))
                    .find(|&i| chars[i] == '#' && chars[i + 1] == '>')
                else {
                    return Cow::Borrowed(text);
                };
                out.extend(&chars[at..end + 2]);
                at = end + 2;
            }
            '#' if previous.is_none_or(|p| p.is_whitespace() || matches!(p, ';' | '(' | '{')) => {
                // A line comment runs to the end of the line.
                let end = (at..chars.len())
                    .find(|&i| chars[i] == '\n')
                    .unwrap_or(chars.len());
                out.extend(&chars[at..end]);
                at = end;
            }
            // What a backtick escapes is part of the word it is in: after an
            // escaped space (``echo` $HOME\x``) a `$` is no word of its own.
            '$' if escaped != at
                && previous.is_none_or(|p| p.is_whitespace() || matches!(p, '(' | ',' | ':')) =>
            {
                if let Some(end) = variable_word(&chars, at) {
                    if let Some(quoted) = quoted.as_deref_mut() {
                        quoted.push(out.len());
                    }
                    out.push('"');
                    out.extend(&chars[at..end]);
                    if let Some(quoted) = quoted.as_deref_mut() {
                        quoted.push(out.len());
                    }
                    out.push('"');
                    changed = true;
                    at = end;
                } else {
                    out.push(c);
                    at += 1;
                }
            }
            _ => {
                out.push(c);
                at += 1;
            }
        }
    }
    if changed {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(text)
    }
}

/// Whether every word [`variable_paths`] put in quotes, whose quotes are at
/// `quoted` in the text `tree` is the reading of, is a command's argument in
/// `tree`: a string that is a whole word of the arguments, not a part of an
/// expression, of a subexpression or of an array.
fn quoted_arguments(tree: &tree_sitter::Tree, quoted: &[usize]) -> bool {
    // The opening quotes are every other one.
    quoted.iter().step_by(2).all(|&at| {
        let at_quote = tree.root_node().descendant_for_byte_range(at, at);
        std::iter::successors(at_quote, Node::parent)
            .find(|node| node.kind() == "string_literal")
            .is_some_and(|string| {
                [
                    "unary_expression",
                    "array_literal_expression",
                    "command_elements",
                ]
                .iter()
                .try_fold(string, |below, kind| {
                    below.parent().filter(|above| above.kind() == *kind)
                })
                .is_some()
            })
    })
}

/// Where the single-quoted string that opens at `at` ends (after its closing
/// quote); `''` inside is a quote.
fn single_quoted(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at + 1;
    while let Some(&c) = chars.get(i) {
        if c == '\'' {
            if chars.get(i + 1) == Some(&'\'') {
                i += 2;
                continue;
            }
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

/// Where the double-quoted string that opens at `at` ends. A backtick
/// escapes, `""` is a quote; a `$(` inside is a subexpression with quotes of
/// its own, which is not followed, so the scan gives up on it.
fn double_quoted(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at + 1;
    while let Some(&c) = chars.get(i) {
        match c {
            '`' => i += 2,
            '$' if chars.get(i + 1) == Some(&'(') => return None,
            '"' => {
                if chars.get(i + 1) == Some(&'"') {
                    i += 2;
                } else {
                    return Some(i + 1);
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Where a word of the form `$name\path` that begins at `at` ends, when it is
/// one: a variable name (`$HOME`, `$env:USERPROFILE`, `${HOME}`), a `\` or
/// `/` right after it, and plain path characters up to a character that ends
/// a word. `None` for anything else: a variable alone, a member access, a
/// word with another expansion, a quote or a backtick in it.
fn variable_word(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at + 1;
    if chars.get(i) == Some(&'{') {
        let close = (i + 1..chars.len()).find(|&j| chars[j] == '}')?;
        if chars[i + 1..close]
            .iter()
            .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | ':')))
        {
            return None;
        }
        i = close + 1;
    } else {
        let start = i;
        while chars
            .get(i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':'))
        {
            i += 1;
        }
        if i == start || chars[start..i].ends_with(&[':']) {
            return None;
        }
    }
    if !matches!(chars.get(i), Some('\\' | '/')) {
        return None;
    }
    while let Some(&c) = chars.get(i) {
        if c.is_whitespace() || matches!(c, ';' | '|' | '&' | ')' | '}' | ',') {
            break;
        }
        // A backtick escapes the next character, a space included.
        if c == '`' {
            if chars
                .get(i + 1)
                .is_some_and(|next| !matches!(next, '\n' | '\r'))
            {
                i += 2;
                continue;
            }
            return None;
        }
        if matches!(c, '$' | '\'' | '"' | '(' | '{' | '<' | '>' | '@') {
            return None;
        }
        i += 1;
    }
    Some(i)
}

/// The variables of the environment that name a place, here and in cmd
/// (see [`place_variable`] and `cmd::place`).
const PLACE_ENVIRONMENT: [&str; 13] = [
    "userprofile",
    "cd",
    "home",
    "temp",
    "tmp",
    "appdata",
    "localappdata",
    "systemroot",
    "windir",
    "systemdrive",
    "programfiles",
    "programfiles(x86)",
    "programdata",
];

/// The session's variables that name a place (see [`place_variable`]).
const PLACE_VARIABLES: [&str; 2] = ["home", "pwd"];

/// Which of the session's own drives a PowerShell word is on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Session {
    /// `Env:`, or the `Environment` provider.
    Environment = 0,
    /// `Variable:`, or the `Variable` provider.
    Variables = 1,
}

impl Session {
    const BOTH: [Self; 2] = [Self::Environment, Self::Variables];

    /// The items of the drive that name a place.
    fn places(self) -> &'static [&'static str] {
        match self {
            Self::Environment => &PLACE_ENVIRONMENT,
            Self::Variables => &PLACE_VARIABLES,
        }
    }
}

/// The variables that name a place a line changes through the session's
/// drives, each drive's all at once (see [`Walker::session_changes`]).
#[derive(Default)]
struct SessionChanges {
    /// Whether every one of a drive's has been changed.
    all: [bool; 2],
}

impl SessionChanges {
    /// Note that the line may change any item of `drive`.
    fn all(&mut self, split: &mut Split, drive: Session) {
        if !self.all[drive as usize] {
            self.all[drive as usize] = true;
            for place in drive.places() {
                reassign(split, drive, place);
            }
        }
    }

    /// Note that the line changes the item `name` (lower case) of `drive`:
    /// the place it names, or each a wildcard in it matches. A name that
    /// holds a separator (`Env:\\a\\..\\TEMP`), or none at all (the drive
    /// itself), may be any.
    fn name(&mut self, split: &mut Split, drive: Session, name: &str) {
        if self.all[drive as usize] {
            return;
        }
        let name = name.trim_end_matches(['\\', '/']);
        if name.is_empty() || name.contains(['\\', '/']) {
            self.all(split, drive);
            return;
        }
        let pattern = glob::has_wildcard(name);
        for place in drive.places() {
            if *place == name || (pattern && glob::matches(name, place, Flavour::Windows, true)) {
                reassign(split, drive, place);
            }
        }
    }
}

/// Note that the line changes the item `name` of `drive`, by the name its
/// reads ask for (`env:temp`, `home`).
fn reassign(split: &mut Split, drive: Session, name: &str) {
    match drive {
        Session::Environment => split.reassign(&format!("env:{name}")),
        Session::Variables => split.reassign(name),
    }
}

/// How an item or content cmdlet changes the items its words name (see
/// [`Walker::session_changes`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemChange {
    /// `Set-Item`, `Set-Content` and `Add-Content`: the first position is
    /// the item and the second its value.
    Sets,
    /// `Rename-Item`, `Copy-Item` and `Move-Item`: every position is an
    /// item or its new name.
    Moves,
    /// `New-Item`, `Remove-Item`, `Clear-Item` and `Clear-Content`: every
    /// position is an item.
    Other,
}

impl ItemChange {
    fn of(key: &str) -> Option<Self> {
        Some(match key {
            "set-item" | "set-content" | "add-content" => Self::Sets,
            "rename-item" | "copy-item" | "move-item" => Self::Moves,
            "new-item" | "remove-item" | "clear-item" | "clear-content" => Self::Other,
            _ => return None,
        })
    }

    /// The words of `args` that may name an item: the values of the
    /// parameters that name one, and the positions, but for a value only
    /// known when it runs that a `Set-Item` sets (`Set-Item Env:FOO $x`).
    /// A splat may bind any.
    fn words(self, args: &[Arg]) -> Vec<Arg> {
        let params = Params::read(args);
        let named = params.values(&["path", "literalpath", "destination", "name", "newname"]);
        let path_named = !params.values(&["path", "literalpath"]).is_empty();
        let mut words: Vec<Arg> = named.into_iter().cloned().collect();
        for (at, arg) in params.positional.iter().enumerate() {
            let value = self == Self::Sets && (path_named || at > 0);
            if !value || arg.known().is_some() {
                words.push((*arg).clone());
            }
        }
        words.extend(
            args.iter()
                .filter(|arg| arg.text().starts_with('@') && arg.known().is_none())
                .cloned(),
        );
        words
    }
}

/// The session's drive the word `word` names a path on, quoted or not: the
/// `Env:` or `Variable:` drive, or its provider by its own name
/// (`Environment::PATH`, `Microsoft.PowerShell.Core\Variable::x`); and the
/// item's name on it, lower case, empty for the drive itself (`Env:`,
/// `env:\`).
fn session_drive(word: &str) -> Option<(Session, String)> {
    if !word.contains(':') {
        return None;
    }
    let word = word.trim_matches(['"', '\'']).to_ascii_lowercase();
    let (head, rest) = match word.split_once("::") {
        Some((qualifier, rest)) => (qualifier.rsplit('\\').next().unwrap_or(qualifier), rest),
        None => word.split_once(':')?,
    };
    let name = rest.trim_start_matches(['\\', '/']).to_string();
    match head {
        "env" | "environment" => Some((Session::Environment, name)),
        "variable" => Some((Session::Variables, name)),
        _ => None,
    }
}

/// The place a variable names, by its lower-case name without `$`: the home
/// directory, the working directory, the folders `env:` names.
fn place_variable(name: &str) -> Option<&'static str> {
    Some(match name {
        "home" | "env:userprofile" | "env:home" => "~",
        "pwd" => ".",
        "env:temp" | "env:tmp" => "~\\AppData\\Local\\Temp",
        "env:appdata" => "~\\AppData\\Roaming",
        "env:localappdata" => "~\\AppData\\Local",
        "env:systemroot" | "env:windir" => "C:\\Windows",
        "env:programfiles" => "C:\\Program Files",
        "env:programdata" => "C:\\ProgramData",
        _ => return None,
    })
}

/// The path a bare word that is a variable and a path names (`$HOME\.ssh\x`,
/// which the grammar reads as something it cannot see into), when the variable
/// is one the guard names and the line does not set: the place and the rest.
pub(crate) fn bare_path(source: &str, split: &Split) -> Option<String> {
    let chars: Vec<char> = source.chars().collect();
    if variable_word(&chars, 0)? != chars.len() {
        return None;
    }
    let end = source
        .find(['\\', '/'])
        .filter(|end| source[..*end].starts_with('$'))?;
    let lower = source[..end].to_ascii_lowercase();
    let name = lower
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| lower.strip_prefix('$'))?;
    if split.reassigned(name) {
        return None;
    }
    Some(format!("{}{}", place_variable(name)?, &source[end..]))
}

/// The word an option with its value attached is, when the value is a
/// variable and a path (`--post-file=$HOME\.ssh\id_rsa`): PowerShell
/// expands the variable in it as it does in any bare word, and the program
/// reads what follows the `=` as a path of its own. When [`bare_path`] spells
/// the place out, the word is known, `--post-file=~\.ssh\id_rsa`; when it
/// does not (a variable that names no place, or one the line sets), the
/// value is a path under a folder only known when it runs, which the rules
/// that follow a secret read by the name it ends in, as they read `$d/.env`
/// in a POSIX shell. An option is a `-` or `--` and a plain name (see
/// [`unit::attached`]); anything else in the word stays as it was read.
fn attached_path(source: &str, split: &Split) -> Option<Arg> {
    let (option, value) = unit::attached(source)?;
    if !value.starts_with('$') {
        return None;
    }
    if let Some(path) = bare_path(value, split) {
        return Some(Arg::Known(format!("{option}={path}")));
    }
    let chars: Vec<char> = value.chars().collect();
    if variable_word(&chars, 0)? != chars.len() {
        return None;
    }
    let (_, rest) = value.split_once(['\\', '/'])?;
    let rest = unescape(rest.trim_start_matches(['\\', '/']));
    Some(Arg::Template {
        text: format!("{option}={}/{rest}", crate::posix::OPAQUE),
        source: source.into(),
        runs: false,
    })
}

/// The items of a bare word the grammar reads whole though it holds a
/// comma (`--post-file=.env,x`), split at each comma that is not quoted,
/// escaped, or inside an expansion or brackets: `None` when there is none.
fn comma_items(source: &str) -> Option<Vec<&str>> {
    if !source.contains(',') || ends_in_dollar(source) {
        return None;
    }
    let mut items = Vec::new();
    let mut start = 0;
    let mut depth = 0_usize;
    let mut quote = None;
    let mut chars = source.char_indices();
    while let Some((at, c)) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), _) => {}
            (_, '`') => {
                chars.next();
            }
            (Some('"'), '"') => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '(' | '{' | '[') => depth += 1,
            (None, ')' | '}' | ']') => depth = depth.saturating_sub(1),
            (None, ',') if depth == 0 => {
                items.push(&source[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    if items.is_empty() {
        return None;
    }
    items.push(&source[start..]);
    Some(items)
}

#[cfg(test)]
mod tests {
    use super::VALUES;

    /// The parameters `classify` reads a value for, as they were when `Reach`
    /// landed. A name added to the shared list swallows the argument after it,
    /// which can be the target of a delete (`Remove-Item -Depth ~ -Recurse`), so
    /// a cmdlet's own value parameters belong to its reader (`Get-ChildItem
    /// -Depth` is in `effect`), and this list changes only with a row for each
    /// name in `tests/cases/windows.cases`.
    const PINNED: [&str; 46] = [
        "path",
        "literalpath",
        "destination",
        "destinationpath",
        "filepath",
        "argumentlist",
        "verb",
        "value",
        "filter",
        "include",
        "exclude",
        "encoding",
        "name",
        "id",
        "command",
        "scriptblock",
        "executionpolicy",
        "scope",
        "computername",
        "credential",
        "uri",
        "outfile",
        "workingdirectory",
        "itemtype",
        "stream",
        "width",
        // The common parameters and their aliases: a value is never an operand.
        "erroraction",
        "ea",
        "warningaction",
        "wa",
        "informationaction",
        "infa",
        "errorvariable",
        "ev",
        "warningvariable",
        "wv",
        "informationvariable",
        "iv",
        "outvariable",
        "ov",
        "outbuffer",
        "ob",
        "pipelinevariable",
        "pv",
        "progressaction",
        "proga",
    ];

    #[test]
    fn the_shared_value_parameters_are_the_pinned_list() {
        assert_eq!(VALUES, PINNED);
    }
}
