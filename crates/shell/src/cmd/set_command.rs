//! What `call set` and the Terraform command line a cmd line holds assign.

use tree_sitter::Node;

use super::{
    expand, unescape, unquoted_any, unquoted_operator, without_substitutions, CmdWalker,
    CommandTextScan,
};
use crate::cmd::node_kinds;
use crate::programs::zip_env_options::Names;
use crate::unit::{Arg, Certainty};
use crate::{shell_startup, unit};

impl CmdWalker<'_> {
    /// Reads `call set NAME=value`, which sets the variable as `set` does.
    ///
    /// The `call` runs the line it is given in this cmd. So `call call set` is
    /// two of them, and the carets are taken off as for `set`. The text `raw`
    /// is the statement. A switch (`/a`, `/p`) is dynamic. So is a value with a
    /// variable cmd expands (`%X%`, `!X!`), and a name written with one.
    #[inline(never)]
    pub(super) fn called_set(&mut self, raw: &str) {
        let decoded = unescape(raw);
        let mut rest = decoded.as_str();
        let mut calls = 0;
        // Each `call` in front of the line runs what follows it.
        while let Some(after) = rest
            .get(..4)
            .filter(|word| word.eq_ignore_ascii_case("call"))
            .and_then(|_| rest.get(4..))
            .filter(|after| after.is_empty() || after.starts_with([' ', '\t']))
        {
            rest = after.trim_start();
            calls += 1;
        }
        let Some(rest) = (calls > 0)
            .then_some(rest)
            .filter(|rest| {
                rest.get(..3)
                    .is_some_and(|word| word.eq_ignore_ascii_case("set"))
            })
            .and_then(|rest| rest.get(3..))
            .filter(|rest| rest.starts_with([' ', '\t']))
        else {
            return;
        };
        let rest = rest.trim();
        let switched = rest.starts_with('/');
        let rest = if switched {
            rest.trim_start_matches(|c: char| !c.is_whitespace())
        } else {
            rest
        };
        let text = rest.replace('"', "");
        let unknown = Arg::Unknown(raw.to_string());
        let Some((name, value)) = text.trim().split_once('=') else {
            // `call set /p NAME` and the like: the name may be any.
            self.split
                .note_variable("TF_CLI_ARGS", unknown.clone(), Names::Folded, self.depth);
            shell_startup::environment(self.split, None, unknown, self.depth);
            return;
        };
        let (name, value) = (name.trim(), value.trim());
        if name.contains(['%', '!']) {
            self.split
                .note_variable("TF_CLI_ARGS", unknown.clone(), Names::Folded, self.depth);
            shell_startup::environment(self.split, None, unknown, self.depth);
            return;
        }
        let value = if switched || value.contains(['%', '!', '&', '|', '<', '>']) {
            unknown
        } else {
            Arg::Known(value.to_string())
        };
        self.split
            .note_variable(name, value, Names::Folded, self.depth);
    }

    /// Reads `set TF_CLI_ARGS=-destroy` and `set "TF_CLI_ARGS_apply=-destroy"`.
    ///
    /// Terraform reads the value as arguments of its command, in any later
    /// command that runs it. That is as `zip` reads `ZIPOPT` (and `ZIP`) as
    /// options. cmd reads the names of variables in any case.
    ///
    /// The value ends at an unquoted `&` or `|`. It is dynamic when it has a
    /// switch: `set /p` reads it from the input. So is a variable cmd expands
    /// later (`!X!`). A `set /a` gives a number, which holds no flag.
    pub(super) fn read_tf_cli_args(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let mut children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // `set /p NAME=prompt`: the grammar holds the name a level down.
        if let Some(prompt) = children
            .iter()
            .find(|child| child.kind() == node_kinds::PROMPT_ASSIGNMENT)
            .copied()
        {
            let mut cursor = prompt.walk();
            children.extend(prompt.named_children(&mut cursor));
        }
        let source = unit::text(&node, self.source);
        if self.sets_arithmetic(&children, source) {
            return;
        }
        // A dynamic name may be `BASH_ENV`, as in `set %n%=x.sh`.
        if children
            .iter()
            .any(|child| child.kind() == node_kinds::VARIABLE_REFERENCE)
        {
            shell_startup::environment(
                self.split,
                None,
                Arg::Unknown(source.to_string()),
                self.depth,
            );
        }
        let Some(written_name) = children
            .iter()
            .find(|child| child.kind() == node_kinds::VARIABLE_NAME)
            .map(|name| unit::text(name, self.source).trim())
        else {
            return;
        };
        let Some(target) = SetTarget::of(written_name) else {
            return;
        };
        let value = self.written_value(&children, source, target.terraform.as_deref());
        if let Some(name) = &target.terraform {
            self.split.note_ruby_pwd(name, source);
        }
        self.store(&target, written_name, source, value);
    }

    /// Whether `children` hold an arithmetic assignment, which is all there is
    /// to read.
    ///
    /// An example is `set /a BASH_ENV=1`. It gives a number, which still names
    /// a file that a bash the line starts runs first.
    fn sets_arithmetic(&mut self, children: &[Node<'_>], source: &str) -> bool {
        let Some(sum) = children
            .iter()
            .find(|child| child.kind() == node_kinds::ARITHMETIC_ASSIGNMENT)
        else {
            return false;
        };
        let text = unit::text(sum, self.source);
        for name in arithmetic_names(text) {
            if shell_startup::named_file(name) {
                shell_startup::environment(
                    self.split,
                    Some(name),
                    Arg::Unknown(source.to_string()),
                    self.depth,
                );
            }
        }
        true
    }

    /// Returns the value a `set` gives a variable, as an argument.
    ///
    /// The variable is one that cmd or a program it starts reads.
    fn written_value(&self, children: &[Node<'_>], source: &str, terraform: Option<&str>) -> Arg {
        let plain = children.iter().all(|child| {
            matches!(
                child.kind(),
                node_kinds::SET_KEYWORD
                    | node_kinds::VARIABLE_NAME
                    | node_kinds::ASSIGNMENT_VALUE
                    | node_kinds::QUOTED_ASSIGNMENT_VALUE
            )
        });
        let written = children
            .iter()
            .find(|child| {
                matches!(
                    child.kind(),
                    node_kinds::ASSIGNMENT_VALUE | node_kinds::QUOTED_ASSIGNMENT_VALUE
                )
            })
            .map_or("", |value| {
                let text = unit::text(value, self.source);
                if value.kind() == node_kinds::QUOTED_ASSIGNMENT_VALUE {
                    text
                } else {
                    unquoted_operator(text).map_or(text, |at| &text[..at])
                }
            });
        // A `%…%` that holds a quote or an operator is dynamic. What is written
        // around it still is the value. A flag there (`-destroy`) is read as
        // written.
        let value = if let CommandTextScan::Opaque(end) = unquoted_any(source, &['&', '|']) {
            let after = source.split_once('=').map_or("", |(_, value)| value);
            let end = end
                .and_then(|at| at.checked_sub(source.len() - after.len()))
                .unwrap_or(after.len());
            let written = without_substitutions(after.get(..end).unwrap_or(after));
            Some(written.replace('"', "").trim().to_string())
        } else if plain && !written.contains('!') {
            expand(written.trim_matches('"').trim(), self.split)
        } else {
            None
        };
        // A `~` the value starts with is a folder of that name, not the home
        // directory, which cmd does not expand (`set HOME=~`).
        let literal_tilde = terraform.is_some_and(|name| unit::SETTINGS_VARIABLES.contains(&name))
            && source
                .split_once('=')
                .is_some_and(|(_, after)| after.trim_start_matches(['"', ' ']).starts_with('~'));
        let value = value.map(|text| {
            if literal_tilde && text.starts_with('~') {
                format!(".\\{text}")
            } else {
                text
            }
        });
        value.map_or_else(|| Arg::Unknown(source.to_string()), Arg::Known)
    }

    /// Gives the variable `target` names its value, where the line's state
    /// keeps it.
    fn store(&mut self, target: &SetTarget, written_name: &str, source: &str, value: Arg) {
        // `set BASH_ENV=x.sh`: a bash the line starts runs the file first.
        if target.startup || target.function {
            // The grammar reads a name up to a `%`: the `%%` that ends the
            // name of a function is part of it as written.
            let name = source
                .trim_start()
                .get(3..)
                .map(|rest| rest.trim_start().trim_start_matches('"'))
                .and_then(|rest| rest.split_once('='))
                .map(|(spelled, _)| spelled.trim())
                .filter(|spelled| target.function && spelled.starts_with(written_name))
                .unwrap_or(written_name);
            shell_startup::environment(self.split, Some(name), value, self.depth);
            return;
        }
        match &target.terraform {
            Some(name) => self.split.note_argument_variable(name.clone(), value),
            // `set NODE_OPTIONS=--require ./x.js`: every node a later
            // command starts loads it first.
            None if target.node_options => self.split.add_node_option(value),
            None => {
                let sure = self.split.surely_runs_here();
                self.split.set_zip_variable(
                    written_name,
                    &value,
                    Names::Folded,
                    Certainty::of(sure),
                );
            }
        }
    }
}

/// What a variable a `set` writes is read for.
struct SetTarget {
    node_options: bool,
    /// The name of a variable terraform reads as arguments.
    terraform: Option<String>,
    /// A file a bash the line starts runs first.
    startup: bool,
    /// Says whether `set "BASH_FUNC_f%%=() { … }"` defines a function.
    ///
    /// The function is for a bash the line starts.
    function: bool,
}

impl SetTarget {
    /// Returns what the variable `name` is read for.
    ///
    /// The answer is `None` when the guard does not read it at all.
    fn of(name: &str) -> Option<Self> {
        // `ZIPOPT` and `ZIP`, which `zip` reads as options.
        let zip = name.eq_ignore_ascii_case("ZIPOPT") || name.eq_ignore_ascii_case("ZIP");
        let target = Self {
            node_options: name.eq_ignore_ascii_case("NODE_OPTIONS"),
            terraform: unit::argument_variable(name),
            startup: shell_startup::named_file(name),
            function: shell_startup::function_variable(name, Names::Folded),
        };
        let read = zip
            || target.node_options
            || target.terraform.is_some()
            || target.startup
            || target.function;
        read.then_some(target)
    }
}

/// Returns the names `set /a` gives a value to (`set /a a=1, BASH_ENV+=2`).
///
/// A name is before each `=` of an assignment, or of an operator and `=`, in
/// each part between commas. It is taken without the quotes and the switch it
/// is written with. A name with `%` or `!` in it is dynamic, and may be any.
pub(super) fn arithmetic_names(text: &str) -> Vec<&str> {
    let text = text.trim_start();
    let text = text
        .get(..2)
        .filter(|head| head.eq_ignore_ascii_case("/a"))
        .map_or(text, |_| &text[2..]);
    text.split(',')
        .filter_map(|part| {
            let (name, _) = part.split_once('=')?;
            let name = name
                .trim_end_matches(['+', '-', '*', '/', '%', '&', '|', '^', '<', '>'])
                .trim()
                .trim_matches(['"', '(', ' ']);
            Some(if name.contains(['%', '!']) {
                "BASH_ENV"
            } else {
                name
            })
        })
        .collect()
}
