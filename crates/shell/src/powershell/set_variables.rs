//! The variables a command sets by name, and the names in `$x` text.
//!
//! An example of such a command is `Set-Variable -Name`.

use tree_sitter::Node;

use crate::powershell::node_kinds;
use crate::unit;
use crate::unit::Arg;

/// Returns the variables read under `node`, by name (see [`variable_name`]).
///
/// They are each of the grammar's variable nodes, a splat (`@p`) and one in
/// a string among them. The walk goes into neither of these:
///
/// - a command under it, which is a unit of its own: it reads its own
///   variables and passes on what it prints;
/// - an assignment nested in it, which holds its own value.
///
/// A nested assignment is read as the variables it sets. So `$a = $b = $k`
/// reads `b`, which holds what `k` does.
pub(crate) fn variables(node: Node<'_>, source: &str) -> Vec<String> {
    let mut names = Vec::new();
    unit::for_each_node_until(node, |inner| {
        let nested = inner.id() != node.id();
        match inner.kind() {
            node_kinds::VARIABLE => {
                names.extend(variable_name(unit::text(&inner, source)));
                false
            }
            node_kinds::COMMAND if nested => false,
            node_kinds::ASSIGNMENT_EXPRESSION if nested => {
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

/// Returns the variable a variable node's text names.
///
/// It is in lower case, as PowerShell matches names, and without a scope.
/// So `$k`, `${K}`, `$script:k` and the splat `@k` all name `k`. The
/// variable `$env:k` names the environment drive, `env`.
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
pub(super) const SET_VARIABLE_VALUES: &[&str] = &[
    "value",
    "include",
    "exclude",
    "description",
    "option",
    "visibility",
    "scope",
];

/// The parameters of `Get-Variable` that take a value, other than `-Name`.
pub(super) const GET_VARIABLE_VALUES: &[&str] = &["include", "exclude", "scope"];

/// Whether `key` sets the variable whose name it is given.
///
/// These are `Set-Variable` and `New-Variable`, by name or alias.
pub(super) fn sets_by_name(key: &str) -> bool {
    matches!(key, "set-variable" | "sv" | "set" | "new-variable" | "nv")
}

/// Returns the variables, in lower case, a cmdlet's arguments name.
///
/// They name them as `names`, a parameter or a prefix of one, or by
/// position. By position is any word that is not a parameter or the value of
/// one of `values`. A word the guard cannot take for a value is a name, so a
/// name is not missed.
pub(super) fn named_variables(args: &[Arg], names: &[&str], values: &[&str]) -> Vec<String> {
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

/// Returns a variable's name as a cmdlet is given it, in lower case, without scope.
///
/// Examples are `k`, `+k` to add to it, and `script:k`.
pub(super) fn bare_variable(text: &str) -> Option<String> {
    variable_name(&format!("${}", text.trim_start_matches('+')))
}

/// Returns the variables a PowerShell command whose key is `key` sets, in lower case.
///
/// - The name `Set-Variable` or `New-Variable` is given, by `-Name` or by
///   position.
/// - The one any cmdlet's `-OutVariable` (`-ov`, `-ov +k`, which adds to
///   it) or `-PipelineVariable` (`-pv`) names. It holds what the command
///   prints.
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
