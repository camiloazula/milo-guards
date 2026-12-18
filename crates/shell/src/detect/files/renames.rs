//! A rename or a link.
//!
//! This finds the new name of each source, and where a write through a link
//! lands.

use milo_guards_core::reasons::UNREAD;

use crate::detect::Checker;
use crate::path::{Access, Place};
use crate::unit::{Arg, Scope, Unit};
use crate::{Rule, Shell};
use std::collections::HashSet;

/// Whose `rename` a line runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RenameTool {
    /// Marks util-linux's `rename`, or perl's when its operands are an expression.
    UtilLinuxOrPerl,
    /// Perl's only (`perl-rename`, `prename`, `file-rename`).
    Perl,
}

impl Checker<'_> {
    /// Judges a link the line makes to `source`, by where `source` lands.
    ///
    /// A later write through the link lands on whatever it points at. So a target
    /// beyond the workspace is a finding.
    pub(super) fn judge_link_to(&mut self, shell: Shell, scope: Scope<'_>, source: &Arg) {
        let place = self.landing_of(shell, scope, source, Access::Item);
        if !place.harmless() && !matches!(place, Place::Workspace { exact: true }) {
            self.add_finding(
                Rule::Overwrite,
                format!("links to {}", place.words()),
                Some(source),
            );
        }
    }

    /// Judges a rename of `sources` to the name `name`.
    ///
    /// What is moved away is judged as `mv` judges it. The new name, in each
    /// source's folder, is written. A name that is not known, or a source whose
    /// folder is not, is a dynamic file.
    pub(super) fn judge_rename(&mut self, unit: &Unit, sources: &[&Arg], name: Option<&Arg>) {
        let moved: Vec<&Arg> = sources
            .iter()
            .copied()
            .filter(|source| **source != Arg::Input)
            .collect();
        self.judge_move_away(unit, &moved, "moves");
        self.judge_renamed_to(unit, sources, name);
    }

    /// Judges the write of a rename's new name, in each source's folder.
    pub(super) fn judge_renamed_to(&mut self, unit: &Unit, sources: &[&Arg], name: Option<&Arg>) {
        let Some(name) = name else { return };
        let none = Arg::Known(String::new());
        let sources = if sources.is_empty() {
            vec![&none]
        } else {
            sources.to_vec()
        };
        // Many items of one folder land on the same name: each is judged once.
        let mut seen = HashSet::new();
        for source in sources {
            let found = self.pipeline_places(unit, source).places;
            for from in found {
                let to = renamed(&from, name);
                if seen.insert((to.known().is_some(), to.text().to_string())) {
                    self.judge_write_as(unit.shell, unit.scope(), &to, "writes to", Access::Item);
                }
            }
        }
    }

    /// Judges the `rename` of util-linux, or perl's, as `tool` says.
    ///
    /// It is `rename FROM TO file...`, whose new names are plain text. The first
    /// `FROM` in each name becomes `TO`, or every one with `-a`.
    ///
    /// Only these options are read: `-v`, `-n`, `-o`, `-s`, `-i`, `-a` and
    /// their long forms. Any other changes what the new name is. So does an
    /// expression, which is perl's `rename` and code the guard does not read.
    /// Both leave the new name of each file, in its own folder, unknown. What
    /// is renamed away is judged as `mv` judges it.
    pub(super) fn judge_rename_tool(&mut self, unit: &Unit, tool: RenameTool) {
        let RenameArgs {
            all,
            unread,
            operands,
        } = RenameArgs::read(&unit.args);
        // An expression is perl's: it takes the place of `FROM TO`, so there
        // are fewer than three operands, or the first is not plain text.
        let code = tool == RenameTool::Perl
            || operands.len() < 3
            || operands[0].known().is_none_or(|first| {
                first.contains(|c: char| "$@;(){}=|\\[]*+?^'\"`".contains(c) || c.is_whitespace())
            });
        if code && !unread && !operands.is_empty() {
            self.add_finding(Rule::Unknown, UNREAD, operands.first().copied());
        } else if unread {
            self.add_finding(
                Rule::Unknown,
                "renames with options the guard does not read",
                operands.first().copied(),
            );
        }
        let pair = match operands.as_slice() {
            [from, to, ..] if !code && !unread => from.known().zip(to.known()),
            _ => None,
        };
        let Some((from, to)) = pair else {
            // Every operand can be a file, and what it becomes is unknown: a
            // dynamic `TO` is no better. The expression is the first operand,
            // and no file.
            let named = if code && !unread && !operands.is_empty() {
                &operands[1..]
            } else {
                &operands[..]
            };
            self.judge_move_away(unit, named, "moves");
            for operand in named {
                let to = Arg::Unknown(operand.text().to_string());
                self.judge_content_write(unit.shell, unit.scope(), &to, "writes to");
            }
            return;
        };
        let files = &operands[2..];
        for file in files {
            let new = match file.known() {
                Some(text) if !from.is_empty() => Arg::Known(replace(text, from, to, all)),
                Some(text) => Arg::Known(text.to_string()),
                None => Arg::Unknown(file.text().to_string()),
            };
            if file.known() == new.known() && new.known().is_some() {
                continue;
            }
            self.judge_move_away(unit, &[file], "moves");
            self.judge_content_write(unit.shell, unit.scope(), &new, "writes to");
        }
    }
}

/// Returns `text` with the first `from` in it replaced, or every one with `all`.
pub(super) fn replace(text: &str, from: &str, to: &str, all: bool) -> String {
    if all {
        text.replace(from, to)
    } else {
        text.replacen(from, to, 1)
    }
}

/// Returns the path of the name `name` in the folder `from` is in.
///
/// `from` itself ends in a separator when it is the folder. It is unknown
/// when either is.
fn renamed(from: &Arg, name: &Arg) -> Arg {
    let (Some(from), Some(name)) = (from.known(), name.known()) else {
        return Arg::Unknown(name.text().to_string());
    };
    let folder = from.rfind(['/', '\\']).map_or("", |at| &from[..=at]);
    Arg::Known(format!("{folder}{name}"))
}

/// What the arguments of util-linux's `rename` say.
struct RenameArgs<'a> {
    /// Says whether `-a` (`--all`) is given, so every `FROM` in a name becomes `TO`.
    all: bool,
    /// An option the guard does not read.
    unread: bool,
    /// The words that are no option: `FROM`, `TO` and the files.
    operands: Vec<&'a Arg>,
}

impl<'a> RenameArgs<'a> {
    fn read(args: &'a [Arg]) -> Self {
        const KNOWN: [&str; 6] = [
            "--verbose",
            "--no-act",
            "--no-overwrite",
            "--symlink",
            "--interactive",
            "--all",
        ];
        let mut all = false;
        let mut unread = false;
        let mut operands: Vec<&Arg> = Vec::new();
        let mut options = true;
        for arg in args {
            let Some(text) = arg.known().filter(|_| options) else {
                operands.push(arg);
                continue;
            };
            if text == "--" {
                options = false;
            } else if let Some(long) = text.strip_prefix("--") {
                unread |= !KNOWN.contains(&text) || long.contains('=');
                all |= text == "--all";
            } else if let Some(bundle) = text.strip_prefix('-').filter(|b| !b.is_empty()) {
                unread |= !bundle.chars().all(|c| "vnosia".contains(c));
                all |= bundle.contains('a');
            } else {
                operands.push(arg);
            }
        }
        Self {
            all,
            unread,
            operands,
        }
    }
}
