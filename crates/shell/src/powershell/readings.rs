//! What one command does: the readings its program and arguments give, and
//! the elements, items and filters they are read from.

use tree_sitter::Node;

use super::blocks;
use super::dotnet::process_by_id;
use super::native;
use super::params::Params;
use super::redirects::{bare_redirect, Bare};
use super::verbs::is_cmdlet;
use super::words::{
    attach_colon, attached_path, comma_item, comma_items, ends_in_dollar, joined_dollar,
    only_child, unescape,
};
use super::{is_script_block, names_block, Walker, EVENTS};
use crate::launch;
use crate::unit::{self, Arg, Listing, Stage, Unit};
use crate::{Rule, Shell};

/// How a value uses `$_` (see [`Walker::item_use`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemUse {
    Absent,
    Own,
    Other,
}

impl Walker<'_> {
    /// The programs a command named `program` may run: the name itself
    /// first, then each command the line sets it to stand for, by a key of
    /// its own. A name the line sets to a command or a function body only
    /// known when it runs makes the command unknown.
    pub(super) fn readings(&mut self, program: &Arg, node: Node<'_>) -> Vec<Arg> {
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
    pub(super) fn reading(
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
    pub(super) fn stop_call(&mut self, node: Node<'_>, children: &[Node<'_>]) {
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
    pub(super) fn plain_args(&self, command: Node<'_>, program: Option<&str>) -> Vec<Arg> {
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
    pub(super) fn command_key(&self, command: Node<'_>) -> Option<String> {
        let name = command.child_by_field_name("command_name")?;
        let name = self.name(name);
        name.known()
            .map(|program| unit::key(program, Shell::PowerShell))
    }
}
