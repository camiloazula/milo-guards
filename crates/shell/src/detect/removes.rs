//! The rules about what a line deletes and moves away.
//!
//! They cover `rm`, `Remove-Item`, `mv`, and the links they follow.

use milo_guards_core::reasons::DELETE_INSIDE;

use super::pipeline_input::PipelinePlaces;
use super::{beyond_workspace, Checker};
use crate::finding_message::Message;
use crate::path::{Access, Place};
use crate::unit::{Arg, Scope, Unit};
use crate::{path, Rule};

/// How the wildcards of a delete match.
///
/// It holds whether the program matches names that start with a dot itself.
/// When it is a search, it also holds which names of file it may act on.
#[derive(Clone, Copy, Default)]
struct DeleteMatch<'a> {
    hidden: bool,
    picks: Option<&'a dyn Fn(&str) -> bool>,
}

/// Whether a program's own wildcards match names that start with a dot.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DotNames {
    /// They do (`7z`, `rar`, and `zip` on Windows).
    Matched,
    /// They do not, as for a POSIX shell's wildcards.
    Skipped,
}

/// What a program deletes or moves of a link it is given.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkTarget {
    /// The link itself, not what it points to.
    Itself,
    /// What the link points to, as every other delete or move is judged.
    Followed,
}

impl Checker<'_> {
    /// Judges a delete of each of `targets`, through any link it meets.
    ///
    /// It is the plain delete. The program's own wildcards match no name that
    /// starts with a dot, and it acts on every name it is given. The word
    /// `verb` is how a finding names the deletion, such as "deletes".
    pub(super) fn judge_delete(&mut self, unit: &Unit, targets: &[&Arg], verb: &str) {
        self.judge_delete_picked(unit, targets, verb, &DeleteMatch::default());
    }

    /// Judges a delete by a program that deletes a link, not what it points to.
    ///
    /// It judges each target with [`Checker::judge_delete_one`]. Such programs
    /// are `rm`, `unlink` and `rd /s`. A path that ends at a link the caller
    /// named is the link, unless a trailing separator says to go through it.
    /// Every other delete is judged through the link:
    /// - one that overwrites first (`shred`);
    /// - one that empties a folder it is given (`del`);
    /// - one that may follow a junction (`Remove-Item` in Windows PowerShell
    ///   5.1, which the line does not tell from 7).
    pub(super) fn judge_delete_link(&mut self, unit: &Unit, targets: &[&Arg], verb: &str) {
        for target in targets {
            self.judge_values_of(target, |checker| {
                let link = if unit.acts.followed {
                    LinkTarget::Followed
                } else {
                    LinkTarget::Itself
                };
                checker.judge_delete_one(unit, target, verb, &DeleteMatch::default(), link);
            });
        }
    }

    /// Judges a delete by a program that matches wildcards itself.
    ///
    /// It judges the targets with [`Checker::judge_delete_picked`]. `dot_names`
    /// says whether the names it matches include those that start with a dot.
    pub(super) fn judge_delete_matching(
        &mut self,
        unit: &Unit,
        targets: &[&Arg],
        verb: &str,
        dot_names: DotNames,
    ) {
        self.judge_delete_picked(
            unit,
            targets,
            verb,
            &DeleteMatch {
                hidden: dot_names == DotNames::Matched,
                picks: None,
            },
        );
    }

    /// Judges a delete of what a search finds.
    ///
    /// It judges the targets with [`Checker::judge_delete_picked`]. `picks`
    /// says which names of file it may act on (see
    /// [`ShellResolver::place_picked`]).
    pub(super) fn judge_delete_found(
        &mut self,
        unit: &Unit,
        targets: &[&Arg],
        verb: &str,
        picks: &dyn Fn(&str) -> bool,
    ) {
        self.judge_delete_picked(
            unit,
            targets,
            verb,
            &DeleteMatch {
                hidden: false,
                picks: Some(picks),
            },
        );
    }

    /// Judges a delete of each of `targets`, as `matching` says its wildcards match.
    ///
    /// Each target is judged through any link it meets, by
    /// [`Checker::judge_delete_one`].
    fn judge_delete_picked(
        &mut self,
        unit: &Unit,
        targets: &[&Arg],
        verb: &str,
        matching: &DeleteMatch<'_>,
    ) {
        for target in targets {
            self.judge_values_of(target, |checker| {
                checker.judge_delete_one(unit, target, verb, matching, LinkTarget::Followed);
            });
        }
    }

    /// Judges a delete of one target, by where each path it stands for lands.
    ///
    /// `link` says whether the program deletes a link it is given (see
    /// [`Checker::judge_delete_link`]).
    fn judge_delete_one(
        &mut self,
        unit: &Unit,
        target: &Arg,
        verb: &str,
        matching: &DeleteMatch<'_>,
        link: LinkTarget,
    ) {
        let DeleteMatch { hidden, picks } = *matching;
        {
            let PipelinePlaces {
                places: found,
                listed_hidden,
            } = self.pipeline_places(unit, target);
            let scope = Scope {
                dotglob: unit.standing.dotglob || listed_hidden || hidden,
                ..unit.scope()
            };
            for arg in found {
                // A folder handed on whole is deleted whole, in its own words.
                let arg = match arg.known().and_then(path::whole_folder) {
                    Some(folder) => Arg::Known(folder.to_string()),
                    None => arg,
                };
                let place = match picks {
                    Some(picks) => self.resolver.place_picked(scope, &arg, unit.shell, picks),
                    None if link == LinkTarget::Itself => {
                        self.resolver
                            .place_name(scope, &arg, unit.shell, Access::Item)
                    }
                    None => self.landing_of(unit.shell, scope, &arg, Access::Item),
                };
                match place {
                    Place::Inside
                    | Place::Temp { exact: false }
                    | Place::Null
                    | Place::Session(_) => {}
                    Place::Registry => {
                        self.add_finding(Rule::SystemSettings, "changes the registry", Some(&arg));
                    }
                    Place::Disk => {
                        self.add_finding(Rule::WipeDisk, format!("{verb} a disk"), Some(&arg));
                    }
                    place @ (Place::Temp { exact: true }
                    | Place::Workspace { .. }
                    | Place::Home { .. }
                    | Place::Top(_)
                    | Place::Sensitive(..)
                    | Place::Protected(_)
                    | Place::Outside
                    | Place::Unknown) => {
                        let reason = format!("{verb} {}", place.words());
                        let message = if beyond_workspace(place) {
                            Message::instead(reason, DELETE_INSIDE)
                        } else {
                            Message::from(reason)
                        };
                        self.add_finding(Rule::Delete, message, Some(&arg));
                    }
                }
            }
        }
    }

    /// Judges the sources a move takes away.
    ///
    /// Anything beyond the workspace and its temporary files is lost where it
    /// was. For example, `mv ~/x /tmp` and then `rm -rf /tmp/x` deletes it. A
    /// registry key moved is a registry change.
    pub(super) fn judge_move_away(&mut self, unit: &Unit, sources: &[&Arg], verb: &str) {
        self.judge_move_from(unit, sources, verb, LinkTarget::Followed);
    }

    /// Judges the sources POSIX `mv` takes away, where a link is moved itself.
    ///
    /// It judges them with [`Checker::judge_move_from`]. `mv` moves a link it
    /// is given, not what it points to. A source that ends at a link the caller
    /// named is the link, unless a trailing separator says to go through it.
    /// Every other move is judged through the link.
    pub(super) fn judge_move_link(&mut self, unit: &Unit, sources: &[&Arg], verb: &str) {
        let link = if unit.acts.followed {
            LinkTarget::Followed
        } else {
            LinkTarget::Itself
        };
        self.judge_move_from(unit, sources, verb, link);
    }

    /// Judges the sources a move takes away, each link moved as `link` says.
    ///
    /// It is the body of both [`Checker::judge_move_away`] and
    /// [`Checker::judge_move_link`].
    fn judge_move_from(&mut self, unit: &Unit, sources: &[&Arg], verb: &str, link: LinkTarget) {
        for source in sources {
            let scope = unit.scope();
            let place = if link == LinkTarget::Itself {
                self.resolver
                    .place_name(scope, source, unit.shell, Access::Item)
            } else {
                self.landing_of(unit.shell, scope, source, Access::Item)
            };
            match place {
                Place::Inside | Place::Temp { exact: false } | Place::Null | Place::Session(_) => {}
                Place::Registry => {
                    self.add_finding(Rule::SystemSettings, "changes the registry", Some(source));
                }
                place @ (Place::Temp { exact: true }
                | Place::Workspace { .. }
                | Place::Home { .. }
                | Place::Top(_)
                | Place::Sensitive(..)
                | Place::Protected(_)
                | Place::Disk
                | Place::Outside
                | Place::Unknown) => self.add_finding(
                    Rule::Delete,
                    format!("{verb} {}", place.words()),
                    Some(source),
                ),
            }
        }
    }
}
