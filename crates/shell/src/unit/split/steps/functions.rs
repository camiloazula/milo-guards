//! The functions and aliases a line defines.
//!
//! It holds their bodies, and what a call to one reaches.

use std::collections::HashSet;
use std::ops::Range;

use crate::unit::limits::{MAX_BODIES, MAX_MOVING_FUNCTIONS};
use crate::unit::split::{Notice, Split};
use crate::unit::walk_types::{Defining, Reaching};
use crate::unit::Unit;
use crate::Rule;

impl Split {
    /// Notes that the definition of the function `name` begins.
    ///
    /// `opens` says its redirect names a file by a folder (see
    /// [`Self::defined`]).
    pub(crate) fn defining(&self, name: &str, opens: bool) -> Defining {
        Defining {
            name: name.to_string(),
            // Only a definition the line surely runs, in its own shell,
            // takes the place of an earlier one of the same name. So it is
            // in none of these:
            // - the right side of `&&` or `||`;
            // - a branch, a loop or a function body;
            // - the background, a subshell or a substitution;
            // - a pipeline stage, or a script in a process of its own.
            replaces: self.depth.branches == 0
                && self.depth.repeats == 0
                && self.depth.subshell == 0,
            dir: self.locations.dir.clone(),
            moves: self.cds.in_shell,
            first: self.output.units.len(),
            unsure: self.locations.maybe_moved || self.depth.repeats > 0,
            opens,
            here: self.opens_here(),
        }
    }

    /// Notes that `command` are the units of the last command of an alias's
    /// value.
    ///
    /// The alias is `alias name=…`. When `replaces`, the definition takes the
    /// place of every one before it. Its own unit is the last of the outermost
    /// among them (`sudo rm` is `rm`, `bash -c '…'` is `bash`).
    pub(crate) fn alias_command(&mut self, name: &str, command: Range<usize>, replaces: bool) {
        let at = self.output.units.get(command.clone()).and_then(|units| {
            let depth = units.iter().map(|unit| unit.depth).min()?;
            units
                .iter()
                .rposition(|unit| unit.depth == depth)
                .map(|at| command.start + at)
        });
        let commands = self
            .definitions
            .alias_commands
            .entry(name.to_string())
            .or_insert_with(|| Some(Vec::new()));
        if replaces {
            *commands = Some(Vec::new());
        }
        match (commands.as_mut(), at) {
            (Some(known), Some(_)) if known.len() >= MAX_BODIES => *commands = None,
            (Some(known), Some(at)) => known.push(at),
            _ => {}
        }
    }

    /// Notes that the definition which began at `defining` has been read.
    ///
    /// Some calls start in a folder the walk has to work out from where the
    /// function was defined. That is a call to a function whose body moves
    /// the line, or that calls one that does, or whose definition is
    /// redirected.
    pub(crate) fn defined(&mut self, defining: Defining) {
        self.definitions.function_bodies.push((
            defining.name.clone(),
            defining.first..self.output.units.len(),
        ));
        let Defining {
            name,
            dir,
            moves: moves_before,
            first,
            unsure,
            opens,
            replaces,
            ..
        } = defining;
        self.definitions.body(&name, first..self.output.units.len());
        // The walk moves its own line for every `cd` it reads. So a body
        // moves it as far as the walk is concerned, unless a subshell or a
        // substitution gave the `cd` back. A `cd` in a pipeline stage, the
        // background or behind a wrapper may or may not reach the line. The
        // walk reads it as moving. The call is placed from the folder of the
        // definition, and from where the walk's line is.
        let moves = self.cds.in_shell != moves_before || self.calls_moving_function(first);
        if (moves || opens) && self.definitions.reaching.len() >= MAX_MOVING_FUNCTIONS {
            // However the names are kept, a line that defines this many is
            // not worked out call by call. A name defined again counts again.
            // The function is not kept, and the line says so, once.
            if self.notices.first(Notice::MovingFunctions) {
                self.problem(
                    Rule::Unknown,
                    "defines more functions that move the line or redirect their definition than it reads, so a call to one is placed from a folder only known when it runs",
                    None,
                );
            }
        } else if moves || opens {
            self.definitions
                .names
                .add(&name, self.definitions.reaching.len(), replaces);
            self.definitions.moving_definitions += usize::from(moves);
            self.definitions.reaching.push(Reaching {
                name,
                dir,
                moved: self.cds.all,
                unsure,
                moves,
                opens,
                calls: 0,
                looped: false,
                flagged: false,
            });
        }
    }

    /// Whether a unit from `first` on calls a function the walk knows moves
    /// the line.
    fn calls_moving_function(&self, first: usize) -> bool {
        self.output
            .units
            .get(first..)
            .into_iter()
            .flatten()
            .any(|unit| {
                self.definitions
                    .names
                    .calling(unit)
                    .into_iter()
                    .any(|index| {
                        self.definitions
                            .reaching
                            .get(index)
                            .is_some_and(|function| function.moves)
                    })
            })
    }

    /// Notes a unit that may call a function whose definition is redirected.
    ///
    /// The redirect is opened at each call, from the folder the call is made
    /// in. That is where the definition was read only when all of these
    /// hold:
    /// - nothing has moved the line since;
    /// - no earlier call moved it;
    /// - the line was surely there when the function was defined.
    pub(super) fn note_call(&mut self, unit: &Unit) {
        let (moved, repeats) = (self.cds.all, self.depth.repeats);
        let mut unsure = Vec::new();
        let at = self.output.units.len();
        for index in self.definitions.names.note(unit, at) {
            let Some(function) = self.definitions.reaching.get_mut(index) else {
                continue;
            };
            if function.opens && !function.flagged {
                function.looped |= repeats > 0;
                let again = function.moves && (function.calls > 0 || repeats > 0);
                if function.unsure || function.moved != moved || again {
                    function.flagged = true;
                    unsure.push(function.name.clone());
                }
            }
            function.calls += 1;
        }
        self.problems_once(
            unsure,
            "calls a function whose redirect opens a file from a folder only known when it runs",
        );
    }

    /// Says `reason` of each of `names`, once for each name.
    ///
    /// It is said once however many calls or definitions found the name.
    pub(super) fn problems_once(&mut self, names: Vec<String>, reason: &str) {
        let mut seen = HashSet::new();
        for name in names {
            if !seen.contains(&name) {
                self.problem(Rule::Unknown, reason, Some(&name));
                seen.insert(name);
            }
        }
    }

    /// After the whole line is read, call some functions again after later
    /// `cd`s.
    ///
    /// That is a function whose redirected definition is called in a loop or
    /// a function body. It is called again after any `cd` that comes later in
    /// it.
    pub(crate) fn settle_functions(&mut self) {
        let moved = self.cds.all;
        let mut unsure = Vec::new();
        for function in &mut self.definitions.reaching {
            if function.opens && function.looped && !function.flagged && function.moved != moved {
                function.flagged = true;
                unsure.push(function.name.clone());
            }
        }
        self.problems_once(
            unsure,
            "calls a function whose redirect opens a file from a folder only known when it runs",
        );
    }
}
