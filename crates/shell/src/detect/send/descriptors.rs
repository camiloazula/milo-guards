//! What a redirect's target may open, and where the line's descriptors point.
//!
//! A descriptor a bare `exec` opens on a network connection stays open for the
//! commands after it (`exec 3>/dev/tcp/host/1`). What they copy their output
//! onto it (`>&3`) is then sent.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::copies::network_device;
use super::secrets::Lookup;
use super::{Flow, Hit};
use crate::detect::Checker;
use crate::path;
use crate::unit::{Arg, Redirect, Unit};

/// What a redirect leaves a descriptor open on.
#[derive(Clone, Copy)]
enum Opens {
    /// A copy of another descriptor.
    Copy(u64),
    /// A file, which may be a network connection.
    ///
    /// A close or a text is none.
    File { network: bool },
}

/// One redirect that changes where a descriptor points.
struct Move {
    /// The units the shell opens it for.
    units: Range<usize>,
    number: u64,
    opens: Opens,
    /// Whether the line surely runs it once, so it replaces what was open.
    once: bool,
    /// The width of what it is written on: the shell opens the wider first.
    width: usize,
}

/// The descriptors that point at a network connection.
type Connected = HashSet<u64>;

impl Checker<'_> {
    /// Returns the words a dynamic target of `redirect` may open.
    ///
    /// They are the target with each value the line gives its variables, and
    /// with the words of a `for` around its units, as the read rule reads it.
    fn redirect_targets(&self, redirect: &Redirect) -> Vec<Arg> {
        let target = &redirect.target;
        if target.known().is_some() {
            return Vec::new();
        }
        let Some(first) = self.split.units().get(redirect.units.start) else {
            return Vec::new();
        };
        // As a unit whose one argument is the target.
        let unit = Unit::new(
            first.shell,
            Arg::Known(String::new()),
            vec![target.clone()],
            None,
        );
        let held = crate::variable_values::held(
            self.split.variable_values(),
            std::slice::from_ref(target),
        );
        let enclosing: Vec<_> = self
            .split
            .loop_bindings()
            .iter()
            .filter(|binding| binding.units.contains(&redirect.units.start))
            .collect();
        let groups = held.groups.iter().map(|group| group.iter().collect());
        let mut targets = Vec::new();
        for bindings in groups.chain([enclosing]) {
            let copies = crate::variable_values::substituted(&unit, &bindings);
            targets.extend(copies.into_iter().flatten().flat_map(|copy| copy.args));
        }
        targets
    }

    /// Returns whether `redirect` may open a network connection.
    ///
    /// A target written out as one connects whatever its variables hold
    /// (`/dev/tcp/$HOST/80`).
    pub(super) fn may_open_network(&self, redirect: &Redirect) -> bool {
        let opens = |target: &Arg| target.known().is_some_and(network_device);
        let target = &redirect.target;
        // A quote may stand anywhere in it (`'/dev/tcp/'$H/1`).
        network_device(&target.text().replace(['"', '\''], ""))
            || self.redirect_targets(redirect).iter().any(opens)
    }

    /// Returns the secret the input redirect `redirect` of `first` reads.
    ///
    /// The finding names the target as the line writes it.
    pub(super) fn secret_redirected_in(
        &self,
        first: &Unit,
        redirect: &Redirect,
        written: &HashMap<String, Hit>,
    ) -> Option<Hit> {
        let named =
            |target: &Arg| self.secret_named_by_given_writes(first, target, Lookup::FILE, written);
        if let Some(hit) = named(&redirect.target) {
            return Some(hit);
        }
        let hit = self.redirect_targets(redirect).iter().find_map(named)?;
        Some(Hit {
            target: redirect.target.text().to_string(),
            from: self.word_of(&redirect.target),
            ..hit
        })
    }

    /// Notes each unit whose output is copied onto a network connection.
    ///
    /// A bare `exec` opens, copies and closes the shell's own descriptors, for
    /// the units after it. A close or a reopening in a branch, a loop, a
    /// subshell or a script may not happen, so the connection stays. A loop or
    /// a function body may run after any `exec` of the line.
    pub(super) fn trace_descriptors(&self, flow: &mut Flow) {
        let moves = self.descriptor_moves();
        let connects = |one: &Move| matches!(one.opens, Opens::File { network: true });
        if !moves.iter().any(connects) {
            return;
        }
        let units = self.split.units();
        let bare_exec = |one: &Move| {
            let at = one.units.start;
            let alone = one.units.len() == 1;
            units.get(at).filter(|unit| alone && unit.form.bare_exec)?;
            Some(at)
        };
        let mut own: Vec<Vec<&Move>> = vec![Vec::new(); units.len()];
        let mut shell_moves: Vec<Vec<&Move>> = vec![Vec::new(); units.len()];
        // What any `exec` of the line connects.
        let mut ever = Connected::new();
        for one in &moves {
            if let Some(at) = bare_exec(one) {
                shell_moves[at].push(one);
                if opens_connection(one.opens, &ever) {
                    ever.insert(one.number);
                }
            } else if let Some(slot) = own.get_mut(one.units.start) {
                slot.push(one);
            }
        }
        let mut now = Connected::new();
        // The units whose output a redirect of their own takes elsewhere.
        let mut elsewhere = vec![false; units.len()];
        for (at, unit) in units.iter().enumerate() {
            let repeated = unit.standing.repeated;
            own[at].sort_by_key(|one| std::cmp::Reverse(one.width));
            // Whether each descriptor these redirects open is a connection. A
            // later one copies it (`3<>/dev/tcp/host/1 >&3`).
            let mut opened: HashMap<u64, bool> = HashMap::new();
            for one in &own[at] {
                let inherited = if repeated { &ever } else { &now };
                let network = match one.opens {
                    Opens::Copy(number) => opened.get(&number).copied(),
                    Opens::File { .. } => None,
                }
                .unwrap_or_else(|| opens_connection(one.opens, inherited));
                opened.insert(one.number, network);
                // Only the output carries what a command prints of a file.
                if network && matches!(one.opens, Opens::Copy(_)) && one.number == 1 {
                    set_range(&mut flow.to_network, &one.units);
                } else if !network && one.number == 1 {
                    set_range(&mut elsewhere, &one.units);
                }
            }
            for one in &shell_moves[at] {
                if opens_connection(one.opens, &now) {
                    now.insert(one.number);
                } else if one.once && unit.depth == 0 {
                    now.remove(&one.number);
                }
            }
            // `exec >&3` copies the output of every command after it.
            if shell_moves[at].is_empty() && now.contains(&1) && !elsewhere[at] {
                set_range(&mut flow.to_network, &(at..at + 1));
            }
        }
    }

    /// Returns what each redirect of the line does to a descriptor, in line order.
    ///
    /// A redirect on a descriptor by number is one. So is one that writes no
    /// number, which moves the output (`> file`).
    fn descriptor_moves(&self) -> Vec<Move> {
        let redirects = self.split.redirects();
        let mut numbered = vec![false; redirects.len()];
        let mut moves = Vec::new();
        for opening in self.split.descriptor_openings() {
            if let Some(slot) = opening.redirect.and_then(|at| numbered.get_mut(at)) {
                *slot = true;
            }
            let opens = match opening.copies {
                Some(number) => Opens::Copy(number),
                None => opening
                    .redirect
                    .and_then(|at| redirects.get(at))
                    .map_or(Opens::File { network: false }, |redirect| {
                        self.redirect_opens(redirect)
                    }),
            };
            moves.push(Move {
                units: opening.units.clone(),
                number: opening.number,
                opens,
                once: opening.once,
                width: opening.width,
            });
        }
        for (redirect, numbered) in redirects.iter().zip(numbered) {
            if !numbered && !redirect.input && !redirect.text {
                moves.push(Move {
                    units: redirect.units.clone(),
                    number: 1,
                    opens: self.redirect_opens(redirect),
                    once: redirect.once,
                    width: 0,
                });
            }
        }
        moves
    }

    /// Returns what the file of `redirect` is to the descriptor it opens.
    fn redirect_opens(&self, redirect: &Redirect) -> Opens {
        let shell = self
            .split
            .units()
            .get(redirect.units.start)
            .map(|unit| unit.shell);
        let copied = redirect
            .target
            .known()
            .zip(shell)
            .and_then(|(text, shell)| path::descriptor(text, shell));
        copied.map_or_else(
            || Opens::File {
                network: self.may_open_network(redirect),
            },
            Opens::Copy,
        )
    }
}

/// Returns whether what `opens` is a network connection, given those `connected`.
fn opens_connection(opens: Opens, connected: &Connected) -> bool {
    match opens {
        Opens::Copy(number) => connected.contains(&number),
        Opens::File { network } => network,
    }
}

/// Sets each of `flags` in `range`.
fn set_range(flags: &mut [bool], range: &Range<usize>) {
    for flag in flags.iter_mut().take(range.end).skip(range.start) {
        *flag = true;
    }
}
