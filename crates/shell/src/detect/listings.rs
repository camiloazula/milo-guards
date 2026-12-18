//! What a listing passes on.
//!
//! The listings are `Get-ChildItem`, `Get-Item` and the other PowerShell
//! stages that list files. This also covers the hidden files and patterns they
//! match.

use super::pipeline_input::PipelinePlaces;
use super::Checker;
use crate::launch::find_targets;
use crate::path::{Access, Place, WILDCARD_MATCHES_DOT};
use crate::powershell::Params;
use crate::unit::{operands, plain, Arg, Between, Scope, Split, Unit};
use crate::{path, Shell};
use milo_guards_core::spelling::glob;
use milo_guards_core::Flavour;

/// Returns the parameters of a listing stage.
///
/// `Get-ChildItem` has switch aliases that a prefix of a value parameter
/// would take the folder for.
fn read_listing(unit: &Unit) -> Params<'_> {
    match unit.key().as_deref() {
        Some("get-childitem") => Params::read_listing(&unit.args),
        Some("get-item") => Params::read_item_listing(&unit.args),
        _ => Params::read(&unit.args),
    }
}

/// Returns whether a PowerShell listing passes on the hidden files and folders (`.git`) as well.
///
/// It does when it is `-Force` or `-Hidden` (`-ah`), or has an `-Attributes`
/// value that may name hidden files. Any value it cannot read may.
pub(super) fn lists_hidden(unit: &Unit) -> bool {
    if unit.shell != Shell::PowerShell
        || !matches!(unit.key().as_deref(), Some("get-childitem" | "get-item"))
    {
        return false;
    }
    let params = read_listing(unit);
    // The rest of a list (`-Attributes Directory,Hidden`) is a positional.
    let list_holds = |arg: &Arg| arg.known().is_none_or(holds_hidden);
    params.named.iter().any(|(name, value)| {
        (name.len() > 1 && "force".starts_with(name.as_str()))
            || "hidden".starts_with(name.as_str())
            || name == "ah"
            || ("attributes".starts_with(name.as_str())
                && (value.is_none_or(list_holds)
                    || params.positional.iter().any(|arg| list_holds(arg))))
    })
}

/// Returns whether an `-Attributes` value has a term that begins like `Hidden`.
///
/// The case does not matter. Examples are `Hidden`, `h`, `!Directory+Hidden`
/// and `Directory,Hidden`.
fn holds_hidden(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|term| term.starts_with(['h', 'H']))
}

/// Returns `name` inside the folder a listing of `text` passes on.
///
/// The folder's last part, a wildcard or not, is taken as the folder itself.
fn inside(text: &str, name: &str) -> String {
    let last = text.rfind(['/', '\\']).map_or(0, |at| at + 1);
    let folder = if glob::has_wildcard(&text[last..]) {
        &text[..last]
    } else {
        text
    };
    let separator = if folder.is_empty() || folder.ends_with(['/', '\\']) {
        ""
    } else {
        "/"
    };
    format!("{folder}{separator}{name}")
}

/// Returns the hidden files of a folder a listing passes on whole, taken as `.*`.
fn hidden_files_of(arg: Arg) -> Arg {
    match &arg {
        Arg::Known(text) => Arg::Known(inside(path::whole_folder(text).unwrap_or(text), ".*")),
        _ => arg,
    }
}

/// A pattern a hidden listing is filtered by, and whether it is a `-Filter`.
///
/// Windows PowerShell hands a `-Filter` value to the file system's own
/// matching.
pub(super) struct Pattern {
    pub(super) arg: Arg,
    pub(super) filter: bool,
}

impl Pattern {
    /// Returns a `-Filter` value, matched against the short name too.
    pub(super) fn filter(arg: &Arg) -> Self {
        Self {
            arg: arg.clone(),
            filter: true,
        }
    }

    /// Returns an `-Include` value, matched against the long name only.
    pub(super) fn include(arg: &Arg) -> Self {
        Self {
            arg: arg.clone(),
            filter: false,
        }
    }
}

/// Returns the hidden files a `-Force` or `-Hidden` listing with a filter passes on.
///
/// It passes on each pattern as written, and `.git` itself when the pattern
/// can match it (`*`, `.g*`, `.git`). The file system matches a `-Filter`
/// against the 8.3 short name too. So one that can match `GIT~1` (`g*`,
/// `*~1`, `?????`) passes on `.git` as well. `-Include` is matched against
/// the long name only.
///
/// When the listing recurses, the folders below are searched too. So `.git`
/// is passed on when a pattern can match one of the names it holds:
/// - a top-level entry or a well-known file (`config` finds `.git\config`);
/// - a well-known folder (`pack`, `heads`, `tags`, `remotes`, `origin`);
/// - an object by the shape of its name (`??` finds a loose object's folder,
///   `1*` a loose object or a pack).
///
/// A pattern that is not known passes on every hidden folder. What the
/// pattern keeps that is not hidden is judged as written, so `*.tmp` stays
/// the files of the folder.
pub(super) fn hidden_matches(places: &[Arg], patterns: &[Pattern], recurses: bool) -> Vec<Arg> {
    let mut found = Vec::new();
    if patterns.is_empty() {
        return found;
    }
    // Every place is matched with every pattern, and each path is resolved:
    // a long list of both is not read, and is passed on as unknown.
    if places.len().saturating_mul(patterns.len()) > MAX_HIDDEN_MATCHES {
        return vec![Arg::Unknown("<hidden listing>".to_string())];
    }
    for place in places {
        let Arg::Known(folder) = place else {
            continue;
        };
        for pattern in patterns {
            match &pattern.arg {
                Arg::Known(text) => {
                    // The resolver reads a wildcard with a `~` (`*~1`) as
                    // possibly a short name, which `-Include` never matches.
                    let written = if pattern.filter {
                        text.clone()
                    } else {
                        long_names_only(text)
                    };
                    found.push(Arg::Known(inside(folder, &written)));
                    // A `-Filter` is the file system's own matching: cmd's
                    // wildcards, the short name and all. `-Include` is
                    // PowerShell's, against the long name.
                    let names_git = if pattern.filter {
                        glob::can_match_git_folder(text)
                    } else {
                        glob::matches(text, ".git", Flavour::Windows, WILDCARD_MATCHES_DOT)
                    };
                    let reaches_below = recurses
                        && if pattern.filter {
                            glob::can_match_git_entry(text, Flavour::Windows)
                        } else {
                            glob::can_match_git_entry_powershell(text)
                        };
                    if names_git || reaches_below {
                        found.push(Arg::Known(inside(folder, ".git")));
                    }
                }
                other => {
                    found.push(other.clone());
                    if recurses {
                        found.push(Arg::Known(inside(folder, ".*")));
                    }
                }
            }
        }
    }
    found
}

/// Returns an `-Include` pattern rewritten so the resolver reads it against long names only.
///
/// Each `~` of a wildcard is put in a class (`*~1` is `*[~]1`). So it is no
/// longer a pattern for an 8.3 short name (`GIT~1`), which `-Include` is
/// never matched against. It picks the same long names. A text with no
/// wildcard is as written. So is one with a class of its own, since a `~`
/// there is a member and is not to be put in another class.
fn long_names_only(text: &str) -> String {
    if glob::has_wildcard(text) && !text.contains('[') {
        text.replace('~', "[~]")
    } else {
        text.to_string()
    }
}

/// The most pairs of places and patterns a hidden listing is matched for.
///
/// More are not read, as every pair is a path to resolve.
const MAX_HIDDEN_MATCHES: usize = 256;

/// What a `Get-ChildItem` or `Get-Item` lists, as [`listed`] reads it.
struct ItemListing {
    places: Vec<Arg>,
    /// A filter or `-Exclude` narrows it to files inside each place.
    filtered: bool,
    /// What a hidden listing's filter may name.
    patterns: Vec<Pattern>,
    /// Says whether `-Recurse` or `-Depth` is given.
    recurses: bool,
}

/// Runs [`listed`] for `Get-ChildItem` and `Get-Item`.
fn item_listing(unit: &Unit) -> ItemListing {
    let params = read_listing(unit);
    let mut places: Vec<Arg> = params
        .values(&["path", "literalpath"])
        .into_iter()
        .cloned()
        .collect();
    let has_path = !places.is_empty();
    places.extend(params.positional.iter().map(|arg| (*arg).clone()));
    let include = params.values(&["include"]);
    let mut patterns: Vec<Pattern> = Vec::new();
    patterns.extend(params.values(&["filter"]).into_iter().map(Pattern::filter));
    patterns.extend(include.iter().copied().map(Pattern::include));
    let mut filtered = !patterns.is_empty();
    if lists_hidden(unit) {
        // `-Include a,b` and `-Attributes Directory,Hidden` leave `b`
        // among the positionals. It is not known to be a place, so the
        // folder listed is a place too. What is left of an `-Include`
        // list is a pattern as well.
        let list = !include.is_empty()
            || params
                .named
                .iter()
                .any(|(name, _)| "attributes".starts_with(name.as_str()));
        if list && !has_path && !params.positional.is_empty() {
            places.push(Arg::Known(".".to_string()));
        }
        if !include.is_empty() {
            patterns.extend(params.positional.iter().copied().map(Pattern::include));
        }
    } else {
        // A listing that passes on no hidden file keeps its reading:
        // a filter or `-Exclude` narrows it to files inside the
        // folder, which `found_by` reads.
        patterns.clear();
        filtered |= !params.values(&["exclude"]).is_empty();
    }
    let recurses = params.named.iter().any(|(name, _)| {
        "recurse".starts_with(name.as_str()) || "depth".starts_with(name.as_str()) || name == "s"
    });
    ItemListing {
        places,
        filtered,
        patterns,
        recurses,
    }
}

/// Returns the paths a listing stage passes on.
pub(super) fn listed(unit: &Unit) -> Option<Vec<Arg>> {
    if unit.key()?.as_str() == "find" && unit.shell == Shell::Posix {
        return Some(find_targets(&unit.args));
    }
    // What a hidden listing's filter may name, whether it recurses, and
    // whether a filter narrows it.
    let mut patterns: Vec<Pattern> = Vec::new();
    let mut recurses = false;
    let mut filtered = false;
    let mut places: Vec<Arg> = match unit.key()?.as_str() {
        "ls" if unit.shell != Shell::PowerShell => {
            operands(&unit.args, &[]).into_iter().cloned().collect()
        }
        "dir" if unit.shell == Shell::Cmd => plain(&unit.args).into_iter().cloned().collect(),
        "get-childitem" | "get-item" => {
            let listing = item_listing(unit);
            patterns = listing.patterns;
            recurses = listing.recurses;
            filtered = listing.filtered;
            listing.places
        }
        _ => return None,
    };
    if places.is_empty() {
        places.push(Arg::Known(".".to_string()));
    }
    let extra = hidden_matches(&places, &patterns, recurses);
    let whole = unit.key()?.as_str() != "get-item";
    let mut found = found_by(
        places,
        path::ListingShape {
            filtered,
            recurses,
            whole,
        },
    );
    found.extend(extra);
    Some(found)
}

/// Returns whether the stage of `stage_units` passes on some objects unchanged.
///
/// It must be one PowerShell command that passes on only some of the objects
/// it is handed, unchanged:
///
/// - `Where-Object`
/// - `Sort-Object`
/// - a `Select-Object` that only picks (see [`Between::select`])
/// - `Get-Unique` (see [`Checker::feeding_stage`])
pub(super) fn passes_on(split: &Split, stage_units: &[usize]) -> bool {
    let [only] = stage_units else {
        return false;
    };
    let Some(unit) = split.unit(*only) else {
        return false;
    };
    if unit.shell != Shell::PowerShell {
        return false;
    }
    match unit.key().as_deref() {
        Some("where-object" | "sort-object" | "sort" | "get-unique" | "gu") => true,
        Some("select-object" | "select") => Between::select(&unit.args) == Between::Narrows,
        _ => false,
    }
}

/// Returns what a listing of `places` finds, as paths the resolver reads.
fn found_by(places: Vec<Arg>, found: path::ListingShape) -> Vec<Arg> {
    places
        .into_iter()
        .flat_map(|place| match place {
            Arg::Known(text) => path::listed(&text, found)
                .into_iter()
                .map(Arg::Known)
                .collect(),
            other => vec![other],
        })
        .collect()
}

impl Checker<'_> {
    /// Returns the items a PowerShell item cmdlet works on.
    ///
    /// They are its `-Path` or `-LiteralPath`, else its first positional
    /// argument, else what the stage before it lists. In a `ForEach-Object`
    /// block, `$_` is that too. A listing that takes in the whole workspace
    /// passes on what is inside it, so those are not the workspace itself.
    pub(super) fn item_cmdlet_targets(&self, unit: &Unit, params: &Params<'_>) -> Vec<Arg> {
        let mut paths = params.values(&["path", "literalpath"]);
        if paths.is_empty() {
            paths.extend(params.positional.first().copied());
        }
        self.listed_paths(unit, paths)
    }

    /// Returns the items a PowerShell item cmdlet that takes a list of paths acts on.
    ///
    /// Such cmdlets are `Clear-Item` and `Set-Item`. The items are every
    /// `-Path` and `-LiteralPath` value and every positional, as `Remove-Item`
    /// reads them. With none, they are what the stage before it lists, or `$_`
    /// in a `ForEach-Object` block.
    ///
    /// A positional may be the rest of a list (`-Path a,b`, `a, b`). It may
    /// also be an item pushed out of the first position by `--` or by a parameter
    /// the guard reads as a switch (`-n`). So each is judged. A value or a new
    /// name that is a position of its own (`Set-Item src\a HKLM:\x`) makes the
    /// cmdlet fail. So judging it costs only commands that do nothing.
    pub(super) fn items_of_list_cmdlet(&self, unit: &Unit, params: &Params<'_>) -> Vec<Arg> {
        let mut paths = params.values(&["path", "literalpath"]);
        paths.extend(params.positional.iter().copied());
        self.listed_paths(unit, paths)
    }

    pub(super) fn listed_paths(&self, unit: &Unit, paths: Vec<&Arg>) -> Vec<Arg> {
        if paths.is_empty() && unit.stage.is_some_and(|stage| stage.index > 0) {
            return self.listed_items(unit, &Arg::Input);
        }
        paths
            .into_iter()
            .flat_map(|arg| self.listed_items(unit, arg))
            .collect()
    }

    /// Returns `arg`, or the places the stage before lists when `arg` is the pipeline's input.
    ///
    /// A listing (`Get-ChildItem`, `ls`, `dir`) of the whole workspace hands
    /// on what is inside it, so that place is dropped. The exception is a
    /// listing with `-Force` or `-Hidden`, which passes on the hidden files too
    /// (`.git`). They are kept as the hidden files of the workspace.
    /// `Get-Item` passes on the item itself. So only a pattern of its
    /// (`Get-Item *`) is dropped, and a workspace root named as written is
    /// kept.
    fn listed_items(&self, unit: &Unit, arg: &Arg) -> Vec<Arg> {
        if *arg != Arg::Input {
            return vec![arg.clone()];
        }
        let PipelinePlaces {
            places: found,
            listed_hidden,
        } = self.pipeline_places(unit, arg);
        let scope = Scope {
            hidden: unit.standing.hidden || listed_hidden,
            ..unit.scope()
        };
        let item = self.is_handed_by_get_item(unit);
        found
            .into_iter()
            .filter_map(|arg| {
                let named = item && !matches!(&arg, Arg::Known(text) if glob::has_wildcard(text));
                if named
                    || !matches!(
                        self.landing_of(unit.shell, scope, &arg, Access::Item),
                        Place::Workspace { exact: true }
                    )
                {
                    Some(arg)
                } else if listed_hidden {
                    Some(hidden_files_of(arg))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Returns whether the stage that hands `unit` its input is `Get-Item`.
    ///
    /// `Get-Item` passes on the items it names, not what is in them.
    fn is_handed_by_get_item(&self, unit: &Unit) -> bool {
        self.feeding_stage(unit)
            .and_then(|stage| self.pipeline_index.first_unit_at(stage))
            .and_then(|first| self.split.unit(first))
            .and_then(Unit::key)
            .is_some_and(|key| key.as_str() == "get-item")
    }

    /// Returns the files the stage before hands `unit`, as a copy would name them.
    ///
    /// They are each item `Get-Item` names, and a pattern a listing matches by
    /// (`Get-ChildItem C:\x\*.ps1`). What else a listing finds is in a folder it
    /// names, by dynamic names.
    pub(super) fn handed_files(&self, unit: &Unit) -> Vec<Arg> {
        let item = self.is_handed_by_get_item(unit);
        self.pipeline_places(unit, &Arg::Input)
            .places
            .into_iter()
            .map(|arg| match arg {
                Arg::Known(text)
                    if !item
                        && !text
                            .rsplit(['/', '\\'])
                            .next()
                            .is_some_and(glob::has_wildcard) =>
                {
                    Arg::Unknown(text)
                }
                other => other,
            })
            .collect()
    }
}
