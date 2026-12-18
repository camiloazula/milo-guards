//! The rules about what a line deletes and moves away.
//!
//! They cover `rm`, `Remove-Item`, `mv`, and the links they follow.

use milo_guards_core::reasons::DELETE_INSIDE;

use super::{beyond_workspace, Checker};
use crate::finding_message::Message;
use crate::path::{Access, Place};
use crate::unit::{Arg, Scope, Unit};
use crate::{path, Rule};

/// How the wildcards of a delete match. It holds whether the program matches
/// names that start with a dot itself. When it is a search, it also holds which
/// names of file it may act on.
#[derive(Clone, Copy, Default)]
struct DeleteMatch<'a> {
    hidden: bool,
    picks: Option<&'a dyn Fn(&str) -> bool>,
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
    pub(super) fn delete(&mut self, unit: &Unit, targets: &[&Arg], verb: &str) {
        self.delete_picked(unit, targets, verb, &DeleteMatch::default());
    }

    /// [`Checker::delete`] by a program that deletes a link, not what it points to.
    ///
    /// Such programs are `rm`, `unlink` and `rd /s`. A path that ends at a
    /// link the caller named is the link, unless a trailing separator says to
    /// go through it. Every other delete is judged through the link:
    /// - one that overwrites first (`shred`);
    /// - one that empties a folder it is given (`del`);
    /// - one that may follow a junction (`Remove-Item` in Windows PowerShell
    ///   5.1, which the line does not tell from 7).
    pub(super) fn delete_link(&mut self, unit: &Unit, targets: &[&Arg], verb: &str) {
        for target in targets {
            self.judging(target, |checker| {
                let link = if unit.acts.followed {
                    LinkTarget::Followed
                } else {
                    LinkTarget::Itself
                };
                checker.delete_one(unit, target, verb, &DeleteMatch::default(), link);
            });
        }
    }

    /// Runs [`Checker::delete`] for a program that matches wildcards itself.
    ///
    /// `hidden` says the names it matches include those that start with a dot.
    pub(super) fn delete_matching(
        &mut self,
        unit: &Unit,
        targets: &[&Arg],
        verb: &str,
        hidden: bool,
    ) {
        self.delete_picked(
            unit,
            targets,
            verb,
            &DeleteMatch {
                hidden,
                picks: None,
            },
        );
    }

    /// Runs [`Checker::delete`] on what a search finds.
    ///
    /// `picks` says which names of file it may act on (see
    /// [`ShellResolver::place_picked`]).
    pub(super) fn delete_found(
        &mut self,
        unit: &Unit,
        targets: &[&Arg],
        verb: &str,
        picks: &dyn Fn(&str) -> bool,
    ) {
        self.delete_picked(
            unit,
            targets,
            verb,
            &DeleteMatch {
                hidden: false,
                picks: Some(picks),
            },
        );
    }

    fn delete_picked(
        &mut self,
        unit: &Unit,
        targets: &[&Arg],
        verb: &str,
        matching: &DeleteMatch<'_>,
    ) {
        for target in targets {
            self.judging(target, |checker| {
                checker.delete_one(unit, target, verb, matching, LinkTarget::Followed);
            });
        }
    }

    /// Runs [`Checker::delete_picked`] on one target.
    ///
    /// `link` says whether the program deletes a link it is given (see
    /// [`Checker::delete_link`]).
    fn delete_one(
        &mut self,
        unit: &Unit,
        target: &Arg,
        verb: &str,
        matching: &DeleteMatch<'_>,
        link: LinkTarget,
    ) {
        let DeleteMatch { hidden, picks } = *matching;
        {
            let (found, listed_hidden) = self.pipeline_places(unit, target);
            let scope = Scope {
                hidden: unit.standing.hidden || listed_hidden || hidden,
                ..unit.scope()
            };
            for arg in found {
                // A folder handed on whole is deleted whole, in its own words.
                let arg = match arg.known().and_then(path::whole_folder) {
                    Some(folder) => Arg::Known(folder.to_string()),
                    None => arg,
                };
                let place = match picks {
                    Some(picks) => {
                        self.resolver
                            .place_picked(scope.dir, &arg, unit.shell, scope.hidden, picks)
                    }
                    None if link == LinkTarget::Itself => self.resolver.place_name(
                        scope.dir,
                        &arg,
                        unit.shell,
                        scope.hidden,
                        Access::Item,
                    ),
                    None => self.landing_of(unit.shell, scope, &arg, Access::Item),
                };
                match place {
                    place if place.harmless() => {}
                    Place::Registry => {
                        self.add(Rule::SystemSettings, "changes the registry", Some(&arg));
                    }
                    Place::Disk => self.add(Rule::WipeDisk, format!("{verb} a disk"), Some(&arg)),
                    place => {
                        let reason = format!("{verb} {}", place.words());
                        let said = if beyond_workspace(place) {
                            Message::instead(reason, DELETE_INSIDE)
                        } else {
                            Message::from(reason)
                        };
                        self.add(Rule::Delete, said, Some(&arg));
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
    pub(super) fn move_away(&mut self, unit: &Unit, sources: &[&Arg], verb: &str) {
        self.move_from(unit, sources, verb, LinkTarget::Followed);
    }

    /// Runs [`Checker::move_away`] for POSIX `mv`, which moves a link itself.
    ///
    /// `mv` moves a link it is given, not what it points to. A source that ends
    /// at a link the caller named is the link, unless a trailing separator says
    /// to go through it. Every other move is judged through the link.
    pub(super) fn move_link(&mut self, unit: &Unit, sources: &[&Arg], verb: &str) {
        let link = if unit.acts.followed {
            LinkTarget::Followed
        } else {
            LinkTarget::Itself
        };
        self.move_from(unit, sources, verb, link);
    }

    /// [`Checker::move_away`]; `link` says what the program moves of a link
    /// it is given (see [`Checker::move_link`]).
    fn move_from(&mut self, unit: &Unit, sources: &[&Arg], verb: &str, link: LinkTarget) {
        for source in sources {
            let scope = unit.scope();
            let place = if link == LinkTarget::Itself {
                self.resolver
                    .place_name(scope.dir, source, unit.shell, scope.hidden, Access::Item)
            } else {
                self.landing_of(unit.shell, scope, source, Access::Item)
            };
            match place {
                place if place.harmless() => {}
                Place::Registry => {
                    self.add(Rule::SystemSettings, "changes the registry", Some(source));
                }
                place => self.add(
                    Rule::Delete,
                    format!("{verb} {}", place.words()),
                    Some(source),
                ),
            }
        }
    }
}
