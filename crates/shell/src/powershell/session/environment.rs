//! The environment variables a PowerShell line sets, and what reads them.
//!
//! A program may read a variable as its own arguments or options, as
//! Terraform reads `$env:TF_CLI_ARGS`. A shell the line starts may run the
//! file a variable names.

use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;
use tree_sitter::Node;

use crate::launch;
use crate::path::WILDCARD_MATCHES_DOT;
use crate::powershell::blocks;
use crate::powershell::node_kinds;
use crate::powershell::params::{Param, Params, NEW_ITEM, START_PROCESS};
use crate::powershell::PowerShellWalker;
use crate::programs::zip_env_options::Names;
use crate::shell_startup;
use crate::unit::{self, Arg, Certainty, Unit};

impl PowerShellWalker<'_> {
    /// Reads an assignment to an environment variable, like `$env:TF_CLI_ARGS =
    /// '-destroy'`.
    ///
    /// Terraform reads that value as arguments of its command, in any later
    /// line that runs it. Likewise `zip` reads `$env:ZIPOPT` (and `$env:ZIP`)
    /// as options. A value that is not a plain `=` of a string written out
    /// (`+=`, a variable) is dynamic.
    pub(in crate::powershell) fn env_assignment(&mut self, node: Node<'_>) {
        let Some(left) = node.named_child(0) else {
            return;
        };
        let Some(name) = env_variable_name(unit::text(&left, self.source).trim()) else {
            return;
        };
        let zip = name.eq_ignore_ascii_case("ZIPOPT") || name.eq_ignore_ascii_case("ZIP");
        let node_options = name.eq_ignore_ascii_case("NODE_OPTIONS");
        let terraform = unit::argument_variable(name);
        let startup = shell_startup::named_file(name);
        // `${env:BASH_FUNC_f%%} = '() { … }'`: a function a bash the line
        // starts defines.
        let function = shell_startup::function_variable(name, Names::Folded);
        if !zip && !node_options && terraform.is_none() && !startup && !function {
            return;
        }
        let name = name.to_string();
        let value = self.env_value(node, left, terraform.as_deref(), startup || function);
        if let Some(name) = &terraform {
            self.split
                .note_ruby_pwd(name, unit::text(&node, self.source));
        }
        // `$env:BASH_ENV = 'x.sh'`: a bash the line starts runs the file
        // first.
        if startup || function {
            shell_startup::environment(self.split, Some(&name), value, self.depth);
            return;
        }
        match terraform {
            Some(name) => self.split.note_argument_variable(name, value),
            // `$env:NODE_OPTIONS='--require ./x.js'`: every node a later
            // program starts loads it first.
            None if node_options => self.split.add_node_option(value),
            None => {
                let sure = self.split.surely_runs_here();
                self.split
                    .set_zip_variable(&name, &value, Names::Folded, Certainty::of(sure));
            }
        }
    }

    /// Returns the value `$env:NAME = …` gives the variable.
    ///
    /// The assignment is `node`, and `left` is its name. The value is known
    /// only for a plain `=` of a string written out. `terraform` is the name
    /// the variable has for the programs that read it as arguments. A `$null`
    /// is kept when it `removes` the variable from a shell's startup, or from
    /// a program that runs it as a command.
    fn env_value(
        &self,
        node: Node<'_>,
        left: Node<'_>,
        terraform: Option<&str>,
        removes: bool,
    ) -> Arg {
        let right = node.child_by_field_name("value");
        let plain = right.is_some_and(|right| {
            self.source
                .get(left.end_byte()..right.start_byte())
                .is_some_and(|between| between.trim() == "=")
        });
        match right {
            Some(right) if plain => {
                let right = string_or_innermost(right);
                match self.expr(right) {
                    // A `~` a string starts with is a folder of that name,
                    // not the home directory, which PowerShell does not
                    // expand in a string (`$env:GIT_CONFIG_GLOBAL =
                    // '~\.gitconfig'`).
                    Arg::Known(text)
                        if right.kind() == node_kinds::STRING_LITERAL
                            && terraform
                                .is_some_and(|name| unit::SETTINGS_VARIABLES.contains(&name))
                            && unit::text(&right, self.source)
                                .trim_start_matches(['\'', '"', '@'])
                                .starts_with('~') =>
                    {
                        Arg::Known(format!(".\\{text}"))
                    }
                    known @ Arg::Known(_) if right.kind() == node_kinds::STRING_LITERAL => known,
                    // `$env:BASH_ENV = $null` removes the variable, and so
                    // does `$env:PAGER = $null` (a command a program runs).
                    Arg::Null
                        if removes
                            || terraform
                                .is_some_and(|name| launch::command_variable(name).is_some()) =>
                    {
                        Arg::Null
                    }
                    _ => Arg::Unknown(unit::text(&node, self.source).to_string()),
                }
            }
            _ => Arg::Unknown(unit::text(&node, self.source).to_string()),
        }
    }

    /// Reads an environment item a cmdlet sets.
    ///
    /// Examples are `Set-Item env:TF_CLI_ARGS …` and
    /// `New-Item -Path Env:\TF_CLI_ARGS_apply …`.
    ///
    /// These set a variable terraform reads as arguments to a value the guard
    /// does not read. So a later `terraform apply` is dynamic. The same holds
    /// for `env:ZIPOPT` and `env:ZIP` for `zip`.
    ///
    /// These may match any of them:
    /// - a name with a wildcard;
    /// - the name an item takes from a rename, a copy or a move of an `Env:`
    ///   item (`Rename-Item Env:FOO npm_config_call`);
    /// - a plain name after the line may have gone to the `Env:` drive
    ///   (`cd Env:; Set-Item npm_config_call …`).
    ///
    /// On the drive itself, `New-Item` makes the item `-Name` names
    /// (`New-Item -Path Env: -Name BASH_ENV`).
    pub(in crate::powershell) fn env_item(&mut self, key: &str, args: &[Arg]) {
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
            let spelled = if arg.known().is_none() {
                NameKnown::OnlyWhenRun
            } else {
                NameKnown::Written
            };
            self.env_name_unread(name, spelled, &value, Shells::Started);
        }
    }

    /// Notes that a variable whose value the guard does not read is set to `value`.
    ///
    /// It is set by `Set-Item`, `New-Item` or a table of `Start-Process`. The
    /// name is written `name`, which may be a wildcard. Or it is dynamic
    /// (`NameKnown::OnlyWhenRun`), and any variable may be it. The file a shell
    /// runs first (`BASH_ENV`) is noted for every shell the line starts when
    /// `shells` is `Started`.
    fn env_name_unread(&mut self, name: &str, spelled: NameKnown, value: &Arg, shells: Shells) {
        let unknown = spelled == NameKnown::OnlyWhenRun;
        let startup = shells == Shells::Started;
        let pattern = name.contains(['*', '?', '[']);
        let is = |special: &str| {
            unknown
                || special.eq_ignore_ascii_case(name)
                || (pattern && glob::matches(name, special, Flavour::Windows, WILDCARD_MATCHES_DOT))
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
        // A dynamic name may be the config git reads.
        if is(unit::GIT_CONFIG_PARAMETERS)
            && !unit::GIT_CONFIG_PARAMETERS.eq_ignore_ascii_case(name)
        {
            self.split
                .note_argument_variable(unit::GIT_CONFIG_PARAMETERS.to_string(), value.clone());
        }
        if is("NODE_OPTIONS") {
            self.split.add_node_option(value.clone());
        }
        // `Set-Item Env:BASH_ENV x.sh`: a bash the line starts runs the
        // file first.
        for variable in ["BASH_ENV", shell_startup::SH_ENV] {
            if startup && is(variable) {
                shell_startup::environment(self.split, Some(variable), value.clone(), self.depth);
            }
        }
        // `Set-Item Env:BASH_FUNC_f%% …`: a function a bash it starts
        // defines, of a body the guard does not read (a wildcard may match
        // the name of one).
        if startup
            && (shell_startup::function_variable(name, Names::Folded)
                || (pattern && is("BASH_FUNC_f%%")))
        {
            let name = if pattern { "BASH_FUNC_f%%" } else { name };
            shell_startup::environment(self.split, Some(name), value.clone(), self.depth);
        }
        for zip in ["ZIPOPT", "ZIP"] {
            if is(zip) {
                let sure = self.split.surely_runs_here();
                self.split
                    .set_zip_variable(zip, value, Names::Folded, Certainty::of(sure));
            }
        }
    }

    /// Reads the environment `Start-Process` gives (PowerShell 7.4).
    ///
    /// An example is `Start-Process bash -Environment @{ BASH_ENV = 'x.sh' }`.
    ///
    /// The program it starts runs with the variables of the table set. So a
    /// `BASH_ENV` or `ENV` among them names a file the shell it starts runs
    /// first, for that program alone (see [`shell_startup::entry`]). A table
    /// not written out, and a dynamic key, may set `BASH_ENV`.
    pub(in crate::powershell) fn start_environment(&mut self, node: Node<'_>, unit: &mut Unit) {
        let set = self.environment_given(node);
        // `NODE_OPTIONS` is node's. The program it starts is judged by it when
        // it is node, a runner that starts it, or a shell or a wrapper that
        // starts programs. So is a dynamic program.
        let starts_node = launch::starts_node(unit);
        for (name, value) in set {
            // The program it starts reads the others from its environment too
            // (`TF_CLI_ARGS`, `ZIPOPT`, a command a variable names). A dynamic
            // name may be any of them.
            match &name {
                Some(name) if !starts_node && name.eq_ignore_ascii_case("NODE_OPTIONS") => {}
                Some(name) if !shell_startup::named_file(name) => {
                    self.split
                        .note_variable(name, value.clone(), Names::Folded, self.depth);
                }
                Some(_) => {}
                None => self.env_name_unread("", NameKnown::OnlyWhenRun, &value, Shells::Left),
            }
            if let Some(entry) = shell_startup::entry(self.split, name.as_deref(), value) {
                if !shell_startup::push(&mut unit.startup, entry.clone()) {
                    self.split.add_startup(entry);
                }
            }
        }
    }

    /// Returns the variables the `-Environment` of `Start-Process` gives.
    ///
    /// Each is a name and a value. The name is `None` when it is dynamic.
    fn environment_given(&self, node: Node<'_>) -> Vec<(Option<String>, Arg)> {
        let Some(elements) = node.child_by_field_name("command_elements") else {
            return Vec::new();
        };
        let mut cursor = elements.walk();
        let words: Vec<Node<'_>> = elements
            .named_children(&mut cursor)
            .filter(|word| {
                !matches!(
                    word.kind(),
                    node_kinds::COMMAND_ARGUMENT_SEP | node_kinds::COMMENT
                )
            })
            .collect();
        let mut set = Vec::new();
        for (at, word) in words.iter().enumerate() {
            if word.kind() != node_kinds::COMMAND_PARAMETER {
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
            let body = (table.kind() == node_kinds::HASH_LITERAL_EXPRESSION)
                .then(|| table.named_child(0))
                .flatten();
            let Some(body) = body else {
                if table.kind() != node_kinds::HASH_LITERAL_EXPRESSION {
                    set.push((
                        None,
                        Arg::Unknown(unit::text(&value, self.source).to_string()),
                    ));
                }
                continue;
            };
            self.table_entries(body, &mut set);
        }
        set
    }

    /// Adds each entry of the hash table whose entries are `body` to `set`.
    ///
    /// They are added as [`Self::environment_given`] gives them.
    fn table_entries(&self, body: Node<'_>, set: &mut Vec<(Option<String>, Arg)>) {
        let mut cursor = body.walk();
        for entry in body.named_children(&mut cursor) {
            let mut cursor = entry.walk();
            let parts: Vec<Node<'_>> = entry.named_children(&mut cursor).collect();
            let key = parts.first().and_then(|key| key.named_child(0));
            let name = key.and_then(|key| match key.kind() {
                node_kinds::SIMPLE_NAME => Some(unit::text(&key, self.source).to_string()),
                _ => blocks::plain_text(blocks::unwrap(key), self.source),
            });
            let value = parts.last().filter(|value| {
                entry.kind() == node_kinds::HASH_ENTRY && value.kind() != node_kinds::KEY_EXPRESSION
            });
            let value = match value {
                Some(value) => self.environment_value(*value),
                None => Arg::Unknown(unit::text(&entry, self.source).to_string()),
            };
            set.push((name, value));
        }
    }
}

/// How the name of a variable is known.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NameKnown {
    /// Written out in the line.
    Written,
    /// Dynamic, so any variable may be it.
    OnlyWhenRun,
}

/// Whether a variable noted is also one the shells the line starts read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shells {
    /// The file a shell runs first is noted for every shell the line starts.
    Started,
    /// Only the variable itself is noted.
    Left,
}

/// Returns the name of the environment variable `text`, written `$env:X` or `${env:X}`.
///
/// The answer is `None` for another variable.
fn env_variable_name(text: &str) -> Option<&str> {
    let name = text
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| text.strip_prefix('$'))
        .unwrap_or(text);
    name.get(..4)
        .filter(|head| head.eq_ignore_ascii_case("env:"))
        .and_then(|_| name.get(4..))
}

/// Returns the string literal `right` holds as its only child, at any depth.
///
/// Otherwise it is the innermost node of single children.
fn string_or_innermost(mut right: Node<'_>) -> Node<'_> {
    while right.kind() != node_kinds::STRING_LITERAL && right.named_child_count() == 1 {
        match right.named_child(0) {
            Some(only) => right = only,
            None => break,
        }
    }
    right
}
