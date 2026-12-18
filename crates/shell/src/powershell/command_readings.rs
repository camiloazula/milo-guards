//! What one command does: the readings its program and arguments give.
//!
//! It also covers the elements, items and filters they are read from.

use tree_sitter::Node;

use super::blocks;
use super::dotnet::process_by_id;
use super::elements::ElementReader;
use super::params::Params;
use super::words::{attach_colon, only_child};
use super::{is_script_block, names_block, PowerShellWalker, EVENTS};
use crate::launch;
use crate::powershell::node_kinds;
use crate::unit::{self, Arg, Listing, Stage, Unit, VariablesMark, WordSpan};
use crate::{Rule, Shell};

/// How a value uses `$_` (see [`PowerShellWalker::item_use`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemUse {
    Absent,
    Own,
    Other,
}

impl PowerShellWalker<'_> {
    /// Returns the programs a command named `program` may run.
    ///
    /// The name itself comes first. Then comes each command the line sets it to
    /// stand for, by a key of its own. A name the line sets to a dynamic
    /// command or function body makes the command unknown.
    pub(super) fn readings(&mut self, program: &Arg, node: Node<'_>) -> Vec<Arg> {
        let mut readings = vec![program.clone()];
        let Some(name) = program.known() else {
            return readings;
        };
        if self.split.powershell_aliases().is_empty() || self.split.powershell_aliases().exhausted()
        {
            return readings;
        }
        let resolved = self.split.powershell_aliases_mut().resolve(name);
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
            if let Some(first) = self.split.powershell_aliases_mut().reading() {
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

    /// Returns the unit `node` runs when its program is `program`, and its key.
    ///
    /// The flag `first` is false for each reading after the first. Such a
    /// reading reads again only what the program changes.
    pub(super) fn reading(
        &mut self,
        node: Node<'_>,
        stage: Option<Stage>,
        program: Arg,
        first: bool,
    ) -> Option<String> {
        let key = program
            .known()
            .map(|program| unit::key(program, Shell::PowerShell));
        // The words of the program and of each argument, in step with
        // `args`, for the first reading of the name.
        let keep = first && self.split.is_locating();
        let program_word = node
            .child_by_field_name("command_name")
            .filter(|_| keep)
            .and_then(|name| self.spot(name.byte_range(), &program, WordSpan::Whole));
        let mut reader = ElementReader::new(key.as_deref(), first);
        let mut words = self.read_elements(node, keep, &mut reader);
        // `$PSDefaultParameterValues['Remove-Item:Path'] = '~'`: a parameter
        // the command does not name may come from a default value, a block
        // or a type file among them.
        if let Some(key) = key.as_deref() {
            self.give_defaults(key, &mut reader.args, &mut reader.shapes);
        }
        let stops = key
            .as_deref()
            .is_some_and(|key| self.stops_each(node, key, &reader));
        // Inside a `ForEach-Object` block, a command takes its place in the
        // pipeline the block is a stage of.
        let stage = stage.or(self.item);
        let mut unit = Unit::new(Shell::PowerShell, program, reader.args, stage);
        if keep {
            // The arguments a default value gives have no word in the line.
            words.resize(unit.args.len(), None);
            unit.words = crate::located::Worded::new(program_word, words);
        }
        if reader.shapes.len() == unit.args.len() {
            unit.arg_marks
                .set_joined(reader.shapes.iter().map(|shape| shape.joined).collect());
        }
        unit.names = Some(self.command_variables(node, key.as_deref(), &unit.args));
        if let Some(key) = key.as_deref() {
            self.env_item(key, &unit.args);
        }
        unit.acts.downloaded = reader.downloads && key.as_deref() == Some("invoke-expression");
        self.note_how_it_runs(node, key.as_deref(), &reader.shapes, &mut unit);
        let at = unit.stage;
        let scope = self.add_unit(node, key.as_deref(), unit);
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

    /// Whether a `ForEach-Object` calls a method that stops each item's
    /// process.
    ///
    /// The command is at `node`, with the program `key` read by `reader`. An
    /// example is `% Kill`.
    fn stops_each(&mut self, node: Node<'_>, key: &str, reader: &ElementReader<'_>) -> bool {
        blocks::check(
            self.split,
            key,
            &reader.args,
            &reader.shapes,
            unit::text(&node, self.source),
            self.depth,
        )
    }

    /// Tells how the command at `node` is run.
    ///
    /// It is a unit with `shapes` for its arguments and the program `key`. It
    /// tells whether it is run by an operator, or by a dynamic name. It also
    /// tells what a `Stop-Process` is given.
    fn note_how_it_runs(
        &mut self,
        node: Node<'_>,
        key: Option<&str>,
        shapes: &[blocks::Shape],
        unit: &mut Unit,
    ) {
        // `& x` and `. x` run the path `x` names.
        unit.form.called = node
            .child(0)
            .is_some_and(|first| first.kind() == node_kinds::COMMAND_INVOKATION_OPERATOR);
        // A block or a script run by a dynamic name (`& $b`) may move the
        // session. One written out (`& { … }`) is read.
        unit.acts.relocates = key.is_none()
            && !node
                .child_by_field_name("command_name")
                .is_some_and(names_block);
        // The processes a `Stop-Process` is handed by a listing in its own
        // arguments: `-InputObject (Get-Process)`.
        if key == Some("stop-process") {
            if let Some(elements) = node.child_by_field_name("command_elements") {
                unit.listings = self.listings(elements);
                unit.unread_item = self.item.is_some() && self.unread_item(elements);
                unit.arg_marks
                    .set_listed(shapes.iter().map(|shape| shape.listing).collect());
            }
        }
    }

    /// Adds `unit`, the command at `node` with the program `key`.
    ///
    /// It also adds what a `Start-Process` or an event action it holds does.
    /// The values a `Start-Process` has in its table are the started program's
    /// only. The answer is where they were noted from, for the caller to take
    /// off.
    fn add_unit(
        &mut self,
        node: Node<'_>,
        key: Option<&str>,
        mut unit: Unit,
    ) -> Option<VariablesMark> {
        // A dynamic block (`-Action $block`, an action given by position or in
        // a splat) is a script the guard cannot read, run by the event.
        if let Some(key) = key.filter(|key| EVENTS.contains(key)) {
            if self.action_unread(node, key) {
                self.split.problem(
                    Rule::Unknown,
                    "runs an event action only known when it runs",
                    Some(unit::text(&node, self.source)),
                );
            }
        }
        let scope = (key == Some("start-process")).then(|| {
            let scope = self.split.variables_mark();
            self.start_environment(node, &mut unit);
            scope
        });
        // `Start-Process -RedirectStandardOutput f` writes the program's
        // output to `f`, as a redirect does.
        if key == Some("start-process") {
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
        launch::add(self.split, unit, self.depth);
        scope
    }

    /// Adds the `Stop-Process` a method that stops a process stands for.
    ///
    /// Such a method is `(Get-Process node).Kill()`, `$_.Terminate()` or
    /// `% Kill`. It is judged as a `Stop-Process` given the same processes.
    /// They are given by its `args`, by which of them hold a `Get-Process`
    /// listing (`listed`), and by what the listings are.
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
        unit.arg_marks.set_listed(listed);
        unit.listings = listings;
        launch::add(self.split, unit, self.depth);
    }

    /// Reads a call of a method that stops a process.
    ///
    /// The object is the first of `children` (see [`blocks::stops_process`]).
    ///
    /// It is judged as a `Stop-Process` of that object. The object may be:
    ///
    /// - the processes a `Get-Process` listing gives;
    /// - the item of a `ForEach-Object` block;
    /// - a process picked by an id written out
    ///   (`[Process]::GetProcessById(1234)`).
    ///
    /// An object the guard cannot trace to one of those is any process.
    pub(super) fn stop_call(&mut self, node: Node<'_>, children: &[Node<'_>]) {
        let Some(object) = children.first() else {
            return;
        };
        let text = unit::text(object, self.source);
        if object.kind() == node_kinds::VARIABLE && self.is_item(text) {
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

    /// Adds what an element stands for to `args`, and its shapes to `shapes`.
    ///
    /// Each argument gets one shape, so the two stay in step. The element's
    /// own shape goes with the first argument. Any more arguments it stands
    /// for are plain, such as the three of a `Where-Object` name filter.
    pub(super) fn push_element(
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

    /// Returns the arguments an element stands for.
    ///
    /// An element stands for one argument, or three for the block of a
    /// `Where-Object` that only compares a process's name. So `{ $_.ProcessName
    /// -eq 'node' }` is read as `ProcessName -eq node`.
    fn element_args(&self, element: Node<'_>, program: Option<&str>) -> Vec<Arg> {
        // A value a `Stop-Process` in a block builds on `$_`. It is the item
        // when it unwraps to the item or one of the process's own members.
        // Anything else is dynamic.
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
            while array.kind() == node_kinds::UNARY_EXPRESSION && array.named_child_count() == 1 {
                match array.named_child(0) {
                    Some(inner) => array = inner,
                    None => break,
                }
            }
            if array.kind() == node_kinds::ARRAY_EXPRESSION {
                if let Some(items) = self.literal_array(array) {
                    return items;
                }
            }
        }
        vec![self.expr(element)]
    }

    /// Returns the items of `@( … )` when each is a string with known value.
    ///
    /// An example is `@('-c', 'SELECT 1')`. The answer is `None` for anything
    /// else in it.
    fn literal_array(&self, array: Node<'_>) -> Option<Vec<Arg>> {
        let mut items = Vec::new();
        let mut plain = true;
        unit::for_each_node(array, |node| {
            if !node.is_named() || node.id() == array.id() {
                return;
            }
            match node.kind() {
                node_kinds::STRING_LITERAL => items.push(self.expr(node)),
                node_kinds::STATEMENT_LIST
                | node_kinds::PIPELINE
                | node_kinds::PIPELINE_CHAIN
                | node_kinds::LOGICAL_EXPRESSION
                | node_kinds::BITWISE_EXPRESSION
                | node_kinds::COMPARISON_EXPRESSION
                | node_kinds::ADDITIVE_EXPRESSION
                | node_kinds::MULTIPLICATIVE_EXPRESSION
                | node_kinds::FORMAT_EXPRESSION
                | node_kinds::RANGE_EXPRESSION
                | node_kinds::ARRAY_LITERAL_EXPRESSION
                | node_kinds::UNARY_EXPRESSION
                | node_kinds::VERBATIM_STRING_CHARACTERS
                | node_kinds::EXPANDABLE_STRING_LITERAL => {}
                _ => plain = false,
            }
        });
        (plain && items.iter().all(|item| matches!(item, Arg::Known(_)))).then_some(items)
    }

    /// Returns how a value uses `$_`, the item of a `ForEach-Object` block.
    ///
    /// - Not at all.
    /// - As the item, or one of the process's own members (`.Id`, `.Name`,
    ///   `.ProcessName`). Any parentheses, `$( )`, `@( )`, cast or string that
    ///   holds nothing else may wrap it.
    /// - As anything else (`$_.Parent`, `$_ + 1`, a call), which is not the
    ///   processes the pipeline passes on.
    fn item_use(&self, node: Node<'_>) -> ItemUse {
        let mut holds = false;
        unit::for_each_node(node, |inner| {
            holds |= inner.kind() == node_kinds::VARIABLE
                && self.is_item(unit::text(&inner, self.source));
        });
        if !holds {
            return ItemUse::Absent;
        }
        let mut node = node;
        loop {
            match self.item_step(node) {
                Ok(inner) => node = inner,
                Err(found) => return found,
            }
        }
    }

    /// Returns the value `node` wraps, which uses `$_` as it does.
    ///
    /// When it wraps none, the answer is how it uses `$_` (see
    /// [`Self::item_use`]).
    fn item_step<'n>(&self, node: Node<'n>) -> Result<Node<'n>, ItemUse> {
        let mut cursor = node.walk();
        let children: Vec<Node<'n>> = node.named_children(&mut cursor).collect();
        Ok(match (node.kind(), children.as_slice()) {
            (node_kinds::VARIABLE, _) => {
                return Err(if self.is_item(unit::text(&node, self.source)) {
                    ItemUse::Own
                } else {
                    ItemUse::Other
                });
            }
            (node_kinds::MEMBER_ACCESS, [object, member]) => {
                return Err(self.member_use(*object, *member));
            }
            // `"$_"` and `"$($_.Id)"`: a string that is one expansion.
            (node_kinds::STRING_LITERAL, [literal])
                if literal.kind() == node_kinds::EXPANDABLE_STRING_LITERAL =>
            {
                only_expansion(*literal).ok_or(ItemUse::Other)?
            }
            // `[int]$_.Id`: a cast of the value, which the grammar holds
            // in an operator's layer (`-not $_.Id` is one too, and not a
            // cast).
            (node_kinds::EXPRESSION_WITH_UNARY_OPERATOR, [cast])
                if cast.kind() == node_kinds::CAST_EXPRESSION =>
            {
                *cast
            }
            // `[int]$_.Id`: a cast of the value.
            (node_kinds::CAST_EXPRESSION, [kind, value])
                if kind.kind() == node_kinds::TYPE_LITERAL =>
            {
                *value
            }
            (
                node_kinds::PARENTHESIZED_EXPRESSION
                | node_kinds::SUB_EXPRESSION
                | node_kinds::ARRAY_EXPRESSION
                | node_kinds::STATEMENT_LIST
                | node_kinds::PIPELINE
                | node_kinds::PIPELINE_CHAIN
                | node_kinds::UNARY_EXPRESSION
                | node_kinds::ARRAY_LITERAL_EXPRESSION
                | node_kinds::LOGICAL_EXPRESSION
                | node_kinds::BITWISE_EXPRESSION
                | node_kinds::COMPARISON_EXPRESSION
                | node_kinds::ADDITIVE_EXPRESSION
                | node_kinds::MULTIPLICATIVE_EXPRESSION
                | node_kinds::FORMAT_EXPRESSION
                | node_kinds::RANGE_EXPRESSION,
                [only],
            ) => *only,
            _ => return Err(ItemUse::Other),
        })
    }

    /// Returns how `object.member` uses `$_`: as a process's own member, or
    /// otherwise.
    fn member_use(&self, object: Node<'_>, member: Node<'_>) -> ItemUse {
        let own = object.kind() == node_kinds::VARIABLE
            && self.is_item(unit::text(&object, self.source))
            && member.kind() == node_kinds::MEMBER_NAME
            && ["id", "name", "processname"]
                .iter()
                .any(|own| unit::text(&member, self.source).eq_ignore_ascii_case(own));
        if own {
            ItemUse::Own
        } else {
            ItemUse::Other
        }
    }

    /// Whether any value given to a `Stop-Process` is built on `$_` into
    /// another thing.
    ///
    /// The values are `elements`, its arguments. The other thing is anything
    /// that is not the item.
    fn unread_item(&self, elements: Node<'_>) -> bool {
        let mut cursor = elements.walk();
        let other = elements.named_children(&mut cursor).any(|element| {
            if element.kind() == node_kinds::ARRAY_LITERAL_EXPRESSION {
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

    /// Returns the parts of a block that only compares a process's name.
    ///
    /// An example is `{ $_.Name -eq 'x' }`.
    ///
    /// The parts are the property, the operator and the value. The operator
    /// is `-eq`, `-like` or `-match`, or their case-sensitive and
    /// -insensitive spellings.
    fn name_filter(&self, block: Node<'_>) -> Option<[Arg; 3]> {
        let node = only_comparison(block)?;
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
        let property = self.item_name_property(*left)?;
        let mut value = *right;
        while value.kind() != node_kinds::STRING_LITERAL {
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

    /// Returns the property of `$_` that `left` names, when it is the process's name.
    ///
    /// Examples are `$_.Name` and `$PSItem.ProcessName`. The answer is in lower
    /// case.
    fn item_name_property(&self, left: Node<'_>) -> Option<String> {
        let mut member = left;
        while member.kind() != node_kinds::MEMBER_ACCESS {
            member = only_child(member)?;
        }
        let mut cursor = member.walk();
        let parts: Vec<Node<'_>> = member.named_children(&mut cursor).collect();
        let [item, property] = parts.as_slice() else {
            return None;
        };
        if item.kind() != node_kinds::VARIABLE
            || !matches!(
                unit::text(item, self.source).to_ascii_lowercase().as_str(),
                "$_" | "$psitem"
            )
            || property.kind() != node_kinds::MEMBER_NAME
        {
            return None;
        }
        let property = unit::text(property, self.source).to_ascii_lowercase();
        matches!(property.as_str(), "name" | "processname").then_some(property)
    }

    /// Returns the arguments of a command as its rules read them, with no side
    /// effects.
    pub(super) fn plain_args(&self, command: Node<'_>, program: Option<&str>) -> Vec<Arg> {
        let mut args = Vec::new();
        let Some(elements) = command.child_by_field_name("command_elements") else {
            return args;
        };
        let mut cursor = elements.walk();
        for element in elements.named_children(&mut cursor) {
            match element.kind() {
                node_kinds::COMMAND_ARGUMENT_SEP => {
                    if unit::text(&element, self.source).contains(':') {
                        attach_colon(&mut args);
                    }
                }
                node_kinds::REDIRECTION | node_kinds::COMMENT => {}
                node_kinds::ARRAY_LITERAL_EXPRESSION => {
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

    /// Returns the key of a command node's program, when it is written out.
    pub(super) fn command_key(&self, command: Node<'_>) -> Option<String> {
        let name = command.child_by_field_name("command_name")?;
        let name = self.name(name);
        name.known()
            .map(|program| unit::key(program, Shell::PowerShell))
    }
}

/// Returns the one expansion an expandable string `literal` is, with nothing around
/// it (`"$_"`, `"$($_.Id)"`).
fn only_expansion(literal: Node<'_>) -> Option<Node<'_>> {
    match literal
        .named_children(&mut literal.walk())
        .collect::<Vec<_>>()
        .as_slice()
    {
        [only]
            if only.start_byte() == literal.start_byte() + 1
                && only.end_byte() + 1 == literal.end_byte() =>
        {
            Some(*only)
        }
        _ => None,
    }
}

/// Returns the comparison that is the one statement of a script `block`.
fn only_comparison(block: Node<'_>) -> Option<Node<'_>> {
    let mut node = block;
    for kind in [
        node_kinds::SCRIPT_BLOCK_EXPRESSION,
        node_kinds::SCRIPT_BLOCK,
        node_kinds::SCRIPT_BLOCK_BODY,
        node_kinds::STATEMENT_LIST,
    ] {
        while node.kind() != kind {
            node = only_child(node)?;
        }
        node = only_child(node)?;
    }
    while node.kind() != node_kinds::COMPARISON_EXPRESSION {
        node = only_child(node)?;
    }
    Some(node)
}
