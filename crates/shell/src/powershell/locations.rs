//! The cmdlets and .NET calls that change where a session is.
//!
//! They include `Set-Location`, `Push-Location` and `New-PSDrive`. This module
//! also reads the places they name.

use tree_sitter::Node;

use super::blocks;
use super::params::{parameter, Param, Params, COMMON, NEW_PSDRIVE};
use super::{canonical, PowerShellWalker};
use crate::launch;
use crate::path::MadeDrive;
use crate::powershell::node_kinds;
use crate::unit::{self, Arg, Unit};
use crate::Shell;

/// Returns the drive a `New-PSDrive` makes.
///
/// - Its name, when it is written out, by `-Name` or the first place.
/// - Whether its provider is the registry, by `-PSProvider` or the place
///   after the name. A module may qualify it
///   (`Microsoft.PowerShell.Core\Registry`).
///
/// A splat may hold either, so with one the name is dynamic.
pub(crate) fn made_drive(args: &[Arg]) -> MadeDrive {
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
    MadeDrive { name, registry }
}

/// The parameters of `Set-Location`, `Push-Location` and `Pop-Location`.
///
/// The `-StackName` parameter takes a value, which is not the folder.
pub(crate) const LOCATION: [Param; 4] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["pspath", "lp"]),
    Param::value("stackname", &[]),
    Param::switch("passthru", &[]),
];

/// Whether every argument of the location cmdlet `key` binds, so that it runs.
///
/// They bind when all of these hold:
///
/// - each parameter is its own or a common one, named once, and not a
///   prefix of more than one;
/// - a value parameter has its value;
/// - it is given no more folders than it takes (`Pop-Location` none,
///   `Push-Location` one, `Set-Location -StackName` none).
///
/// One that does not bind stops the cmdlet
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

/// Whether a function or an alias named `name` stands in for a location cmdlet.
///
/// Examples are `Pop-Location`, `popd` and `global:cd`. The cmdlet then may not
/// run.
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

impl PowerShellWalker<'_> {
    /// Whether a function definition is named as a location cmdlet.
    ///
    /// Examples are `function Pop-Location { }` and `function global:popd { }`.
    pub(super) fn names_location(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let name = node
            .named_children(&mut cursor)
            .find(|child| child.kind() == node_kinds::FUNCTION_NAME);
        name.is_some_and(|name| names_location(unit::text(&name, self.source)))
    }

    /// Reads a move of the session to a place the guard cannot read.
    ///
    /// The move may be of its process too. Where the line is then is dynamic.
    /// It is added as a `Set-Location` there, which the walk follows as it does
    /// any.
    pub(super) fn moves_unknown(&mut self, node: Node<'_>) {
        let target = Arg::Unknown(unit::text(&node, self.source).to_string());
        self.location_unit("Set-Location", vec![target]);
    }

    /// Adds a location cmdlet a .NET call stands for, with `args`.
    fn location_unit(&mut self, cmdlet: &str, args: Vec<Arg>) {
        let unit = Unit::new(
            Shell::PowerShell,
            Arg::Known(cmdlet.to_string()),
            args,
            None,
        );
        launch::add(self.split, unit, self.depth);
    }

    /// Judges a method call that moves the line or keeps its location stacks.
    ///
    /// The method is one of the session's paths
    /// (`$ExecutionContext.SessionState.Path`), or of the process's folder
    /// (`[IO.Directory]::SetCurrentDirectory`). It is the location cmdlet it
    /// stands for. It is given the string it is given, when that is written
    /// out. Called on another object (a variable that may hold the paths), the
    /// place, or the stack, is dynamic. The answer is true when `method` is one
    /// of them.
    pub(super) fn location_call(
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
            // On another object the stack is not known. Popping from it leaves
            // every stack unknown, and where the line is dynamic.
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
}
