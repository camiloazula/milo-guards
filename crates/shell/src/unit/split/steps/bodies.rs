//! The bodies of functions, loops and code that runs later.
//!
//! It covers beginning one, ending it and settling where its calls run.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::unit::cd_target::{add_folder, same_folder, spread, Dir, Folders, AGAIN};
use crate::unit::limits::MAX_ELSEWHERE;
use crate::unit::split::state::LoopEnd;
use crate::unit::split::{
    ActionCopied, Began, Body, BodyStart, FunctionRun, Later, RedirectRead, RepeatBody, Repeating,
    Repeats, Split,
};
use crate::unit::variables::RubyValue;
use crate::unit::{key, Arg, Unit, Write};
use crate::{Rule, Shell};

/// How the script reached the end of a zsh `repeat` body.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RepeatEnd {
    /// Its body closed in the script.
    Closed,
    /// The script ended with it still open.
    LeftOpen,
}

/// The builtins that may run a function the line defines (see
/// [`Split::calls_end`]).
const CALLS_RUNS: [&str; 11] = [
    "eval",
    "trap",
    "alias",
    "command",
    "builtin",
    "exec",
    "fc",
    "sched",
    "autoload",
    "add-zsh-hook",
    "zle",
];

/// Whether `name` runs what the walk does not see.
///
/// It runs a file it sources, or zsh's `repeat` runs its body.
fn unseen(name: &str) -> bool {
    ["source", ".", "repeat"].contains(&key(name, Shell::Posix).as_str())
}

/// Whether `arg` may be an option word that holds `letter`.
fn flag(arg: &Arg, letter: char) -> bool {
    arg.known()
        .is_none_or(|text| text.starts_with(['-', '+']) && text.contains(letter))
}

/// Whether `unit`, run as `key`, exports functions to the line's programs.
///
/// Examples are `export -f` and `set -a`.
fn exports_functions(unit: &Unit, key: &str) -> bool {
    const DECLARES: [&str; 5] = ["export", "declare", "typeset", "local", "readonly"];
    (DECLARES.contains(&key) && unit.args.iter().any(|arg| flag(arg, 'f')))
        || (key == "set"
            && unit
                .args
                .iter()
                .any(|arg| flag(arg, 'a') || arg.known() == Some("allexport")))
}

/// Whether `unit` is zsh's `functions` with an option (`functions -c f g`).
fn function_options(unit: &Unit, key: &str) -> bool {
    key == "functions"
        && unit
            .args
            .iter()
            .any(|arg| arg.known().is_none_or(|text| text.starts_with(['-', '+'])))
}

impl Split {
    /// Notes where an action that runs later begins.
    ///
    /// The walk is about to read it in place.
    pub(crate) fn begin_later(&self) -> Began {
        Began {
            units: self.output.units.len(),
            writes: self.output.writes.len(),
            reads: self.output.reads.len(),
            findings: self.output.findings.len(),
            importing: self.output.importing.len(),
            moved: self.cds.all,
            location_steps: self.powershell.stack_steps,
            variables: self.program_env.argument_variables.len(),
        }
    }

    /// Notes where a loop or a function body begins.
    ///
    /// The walk is about to read it in place (see [`Self::end_body`]). It is
    /// kept off the frame of the walk, which the deepest nesting recurses
    /// through.
    #[inline(never)]
    pub(crate) fn begin_body(&mut self) {
        let places = std::iter::once(&self.locations.dir)
            .chain(&self.locations.elsewhere)
            .chain(&self.locations.stayed)
            .cloned()
            .collect();
        self.bodies.began.push(BodyStart {
            units: self.output.units.len(),
            writes: self.output.writes.len(),
            reads: self.output.reads.len(),
            moves: self.cds.in_shell,
            moved: self.cds.all,
            redirects: None,
            places,
            adrift: self.locations.adrift,
            relative_moves: self.cds.relative,
            variables: self.program_env.argument_variables.len(),
        });
    }

    /// Notes that a zsh `repeat` starts here; its body runs again and again.
    ///
    /// The body is one of:
    /// - the command after the count;
    /// - the group that command opens (`repeat 3 { … }`, `repeat 3 time { … }`);
    /// - the list after `do` (`repeat 3 do …; done`), when `body` is
    ///   [`RepeatBody::Do`].
    ///
    /// The grammar has no `repeat`. It reads the `{` or `do` and the first
    /// command of the body as words of the one command. It reads the rest of
    /// the body as the commands after it, up to a `}` or `done` of their own.
    /// The body is read as a loop's (see [`Self::end_body`]) from here to
    /// where the walk takes that `}` or `done` off.
    ///
    /// A [`RepeatBody::Short`] body is a command that opens neither
    /// (`repeat 3 rm -rf build && cd /`, `repeat 3 time { … } && …`). It is
    /// zsh's `repeat N` and a sublist. It ends with the chain of `&&`, `||`
    /// and `|` where the groups it opens close (see [`Self::end_repeats`]).
    ///
    /// Called before the groups the command opens are counted. Gives where
    /// the body is among those open.
    pub(crate) fn begin_repeat(&mut self, body: RepeatBody) -> usize {
        self.depth.branches += 1;
        self.depth.bodies += 1;
        self.depth.repeats += 1;
        self.zsh_repeat.repeating.push(Repeating {
            groups: self.zsh_repeat.open_groups,
            dos: self.zsh_repeat.open_dos,
            body: self.bodies.began.len(),
            read: false,
            short: body == RepeatBody::Short,
        });
        self.begin_body();
        self.zsh_repeat.open_dos += usize::from(body == RepeatBody::Do);
        self.zsh_repeat.repeating.len() - 1
    }

    /// Notes that a command has been read, and ends the `repeat`s it started.
    ///
    /// The walk of the command began with `open` `repeat` bodies open. The
    /// `chain` is the node id of the chain of `&&`, `||` and `|` the command
    /// is in, if it is in one. Of the `repeat`s the command started:
    /// - one whose body is that command alone (`repeat 3 eval '…'`) ends here;
    /// - a short one in a chain (`repeat 3 rm -rf build && cd /`) ends where
    ///   the walk leaves the chain.
    pub(crate) fn end_repeats(&mut self, open: usize, chain: Option<usize>) {
        for repeating in self.zsh_repeat.repeating.iter_mut().skip(open) {
            repeating.read = true;
        }
        self.close_repeats(chain);
    }

    /// Notes that the walk left the statement whose node id is `node`.
    ///
    /// The statement is in the chain `chain`, if it is in one. Each `repeat`
    /// body that waited for it may close.
    pub(crate) fn left(&mut self, node: usize, chain: Option<usize>) {
        let mut any = false;
        while self
            .zsh_repeat
            .waits
            .last()
            .is_some_and(|(id, _)| *id == node)
        {
            if let Some((_, at)) = self.zsh_repeat.waits.pop() {
                if let Some(repeating) = self.zsh_repeat.repeating.get_mut(at) {
                    repeating.read = true;
                }
                any = true;
            }
        }
        if any {
            self.close_repeats(chain);
        }
    }

    /// Ends each `repeat` body that closes now, the innermost first.
    ///
    /// Its command is read, and the groups and lists open are those that were
    /// open before it. A short body in the chain `chain` waits for the walk to
    /// leave the chain instead.
    fn close_repeats(&mut self, chain: Option<usize>) {
        while let Some(repeating) = self.zsh_repeat.repeating.last_mut() {
            if !(repeating.read
                && repeating.groups == self.zsh_repeat.open_groups
                && repeating.dos == self.zsh_repeat.open_dos)
            {
                break;
            }
            if let (true, Some(chain)) = (repeating.short, chain) {
                repeating.read = false;
                let at = self.zsh_repeat.repeating.len() - 1;
                self.zsh_repeat.waits.push((chain, at));
                break;
            }
            if let Some(repeating) = self.zsh_repeat.repeating.pop() {
                self.end_repeat(&repeating, RepeatEnd::Closed);
            }
        }
    }

    /// Ends the body of `repeating`.
    ///
    /// It ends as a loop's when `end` says it closes where it began.
    ///
    /// It closes where it began when no loop or function body the grammar
    /// read has begun since and is still open. Nor has a body that began
    /// before it ended since, as in `while …; do repeat 3 do …; done; …;
    /// done`, where the grammar's `done` closes the `while`. A body that
    /// does not close where it began cannot be read.
    fn end_repeat(&mut self, repeating: &Repeating, end: RepeatEnd) {
        if end == RepeatEnd::Closed && self.bodies.began.len() == repeating.body + 1 {
            self.end_body(None);
        } else {
            if repeating.body < self.bodies.began.len() {
                self.bodies.began.remove(repeating.body);
            }
            self.problem(
                Rule::Unreadable,
                "repeats a body that cannot be read",
                Some("repeat"),
            );
        }
        self.depth.repeats -= 1;
        self.depth.bodies -= 1;
        self.depth.branches -= 1;
    }

    /// Puts back what `ZshRepeat::take_repeats` set aside, once the script is
    /// read.
    ///
    /// A body or a `do` list it left open is a script the shell does not run as
    /// written.
    pub(crate) fn restore_repeats(
        &mut self,
        Repeats {
            repeating,
            dos,
            waits,
        }: Repeats,
    ) {
        // The node ids a body waited for are the script's own.
        self.zsh_repeat.waits = waits;
        if std::mem::replace(&mut self.zsh_repeat.open_dos, dos) > 0 {
            self.problem(
                Rule::Unreadable,
                "opens a loop that never closes",
                Some("do"),
            );
        }
        let left = std::mem::replace(&mut self.zsh_repeat.repeating, repeating);
        for repeating in left.iter().rev() {
            self.end_repeat(repeating, RepeatEnd::LeftOpen);
        }
    }

    /// Notes that the redirects on the definition of the last function read come next.
    ///
    /// Each is opened where a call is made, which [`Self::defined`] works
    /// out. So they are not the body's.
    pub(crate) fn definition_redirects(&mut self) {
        let (writes, reads) = (self.output.writes.len(), self.output.reads.len());
        if let Some(start) = self.bodies.began.last_mut() {
            start.redirects.get_or_insert((writes, reads));
        }
    }

    /// Notes that the loop or function body begun last has been read in place.
    ///
    /// `function` is the function's name as a call names it, `None` for a
    /// loop.
    ///
    /// Each pass of a loop after the first starts where the last left the line.
    /// A `cd` this shell runs in the loop may leave the line in a folder it was
    /// not in when the loop began. Then each path of the loop is judged from
    /// there, and also from a dynamic folder. A `cd` that comes back where it
    /// began (`cd sub; …; cd ..`) does not count.
    ///
    /// A function body runs where it is called, after its definition. So the
    /// same holds for its paths when a `cd` is read anywhere from the start
    /// of the body on. That `cd` may be in the body itself, which a second
    /// call starts from. It may also be later in the line, a subshell's too,
    /// since that part may call the function. Its paths are then also judged
    /// from where each call is made.
    ///
    /// This is the rule of an action that runs later. Each path is still
    /// judged from where the walk has it too (see [`Self::settle_bodies`]).
    #[inline(never)]
    pub(crate) fn end_body(&mut self, function: Option<&str>) {
        let Some(start) = self.bodies.began.pop() else {
            return;
        };
        let (writes, reads) = start
            .redirects
            .unwrap_or((self.output.writes.len(), self.output.reads.len()));
        let mut body = Body {
            units: start.units..self.output.units.len(),
            writes: start.writes..writes,
            reads: start.reads..reads,
            from: Vec::new(),
            again: true,
        };
        if let Some(name) = function {
            self.bodies.function_runs.push(FunctionRun {
                body,
                moved: start.moved,
                name: name.to_string(),
            });
            return;
        }
        // A later pass runs the commands before a variable is set with the
        // value the pass before gave it.
        let values = self.program_env.ruby_values_since(start.variables);
        if !values.is_empty() {
            self.bodies
                .loop_values
                .push((start.units..self.output.units.len(), values));
        }
        if self.cds.in_shell != start.moves {
            let LoopEnd {
                new,
                from,
                unknown: lost,
            } = self.locations.ends_elsewhere(&start);
            if new {
                // A pass may start in a folder the first pass may end in.
                // It ends in one of those folders again when every `cd`
                // goes to a whole path and none of them is lost. Otherwise
                // each pass may go on further (`cd sub` goes to `sub/sub`).
                body.again = lost
                    || from.len() >= MAX_ELSEWHERE
                    || self.cds.relative != start.relative_moves;
                body.from = from;
                self.bodies.reruns.push(body);
            }
        }
    }

    /// Judges the bodies that may run again from a dynamic folder.
    ///
    /// This runs after the whole line is read and the bodies' hidden names are
    /// settled. A loop or function body may run again from a dynamic folder
    /// (see [`Self::end_body`]). Each unit of such a body is judged from there
    /// too (see [`Unit::rerun`]). Each of its redirects is made from there as
    /// well, once for each file. The bodies nest, so their ranges are joined
    /// first and each unit and redirect is read once.
    pub(crate) fn settle_bodies(&mut self) {
        self.place_calls();
        let reruns = std::mem::take(&mut self.bodies.reruns);
        if reruns.is_empty() {
            return;
        }
        let again = Some(Rc::new(Arg::Unknown(AGAIN.to_string())));
        let folders = |body: &Body| {
            let mut folders = Vec::new();
            if body.again {
                folders.push(again.clone());
            }
            for folder in &body.from {
                add_folder(&mut folders, folder);
            }
            folders
        };
        let ranges = |range: fn(&Body) -> Range<usize>| {
            spread(reruns.iter().map(|body| (range(body), folders(body))))
        };
        for (range, folders) in ranges(|body| body.units.clone()) {
            for unit in self.output.units.get_mut(range).unwrap_or_default() {
                unit.rerun = Rc::clone(&folders);
            }
        }
        self.rerun_writes(ranges(|body| body.writes.clone()));
        self.rerun_reads(ranges(|body| body.reads.clone()));
    }

    /// Makes each redirect write in `spread` again from each of its folders.
    ///
    /// It writes once for each file (see [`Self::settle_bodies`]).
    fn rerun_writes(&mut self, spread: Vec<(Range<usize>, Folders)>) {
        let mut seen = HashSet::new();
        let mut writes = Vec::new();
        for (range, folders) in spread {
            for write in self.output.writes.get(range).unwrap_or_default() {
                for folder in folders.iter() {
                    if !same_folder(write.dir.as_deref(), folder.as_deref())
                        && seen.insert((
                            write.shell,
                            write.target.clone(),
                            write.dotglob,
                            folder.clone(),
                        ))
                    {
                        writes.push(Write {
                            dir: folder.clone(),
                            in_other_folder: false,
                            other_folder_by_value: false,
                            ..write.clone()
                        });
                    }
                }
            }
        }
        self.output.writes.extend(writes);
    }

    /// Makes each redirect read in `spread` again from each of its folders.
    ///
    /// It reads once for each file (see [`Self::settle_bodies`]).
    fn rerun_reads(&mut self, spread: Vec<(Range<usize>, Folders)>) {
        let mut seen = HashSet::new();
        let mut reads = Vec::new();
        for (range, folders) in spread {
            for read in self.output.reads.get(range).unwrap_or_default() {
                for folder in folders.iter() {
                    if !same_folder(read.dir.as_deref(), folder.as_deref())
                        && seen.insert((
                            read.shell,
                            read.target.clone(),
                            read.dotglob,
                            folder.clone(),
                        ))
                    {
                        reads.push(RedirectRead {
                            dir: folder.clone(),
                            ..read.clone()
                        });
                    }
                }
            }
        }
        self.output.reads.extend(reads);
    }

    /// Adds the function bodies a `cd` came after to [`Bodies::reruns`].
    ///
    /// Such a body (see [`Self::end_body`]) may run again from where each
    /// call of its name is made. A zsh `TRAP…` function, which zsh calls
    /// itself when the signal comes, may also run from where the line ends.
    /// Each body joins [`Bodies::reruns`] with those folders. The folders
    /// are kept by name, at most [`MAX_ELSEWHERE`] of them, so a line of
    /// many calls is read once.
    fn place_calls(&mut self) {
        // (A trap function's folders are where the line ends: see
        // `Locations::note_end`.)
        let moved = self.cds.all;
        let calls_end = self
            .bodies
            .function_runs
            .iter()
            .any(|run| run.moved != moved)
            .then(|| self.calls_end())
            .flatten();
        let runs: Vec<FunctionRun> = std::mem::take(&mut self.bodies.function_runs)
            .into_iter()
            .filter(|run| run.moved != moved && !self.cds.uncalled_since(run, calls_end))
            .collect();
        if runs.is_empty() {
            return;
        }
        let mut called: HashMap<&str, Vec<Dir>> = runs
            .iter()
            .map(|run| (run.name.as_str(), Vec::new()))
            .collect();
        for unit in &self.output.units {
            let Some(program) = unit.program.known() else {
                continue;
            };
            let name = if unit.shell == Shell::Posix {
                Cow::Borrowed(program)
            } else {
                Cow::Owned(program.to_ascii_lowercase())
            };
            let Some(folders) = called.get_mut(name.as_ref()) else {
                continue;
            };
            if folders.len() < MAX_ELSEWHERE {
                add_folder(folders, &unit.dir);
                for folder in unit.moved_off() {
                    add_folder(folders, &folder);
                }
            }
        }
        let end = std::mem::take(&mut self.locations.at_end);
        let mut bodies = Vec::with_capacity(runs.len());
        for run in &runs {
            let mut from = called.get(run.name.as_str()).cloned().unwrap_or_default();
            if run
                .name
                .strip_prefix("TRAP")
                .is_some_and(|signal| !signal.is_empty())
            {
                for folder in &end {
                    add_folder(&mut from, folder);
                }
            }
            bodies.push(from);
        }
        for (run, from) in runs.into_iter().zip(bodies) {
            self.bodies.reruns.push(Body { from, ..run.body });
        }
    }

    /// Notes where the `cd` read now is among the units (see
    /// [`Cds::places`]).
    pub(super) fn note_moved(&mut self) {
        let at = if self.depth.repeats > 0 {
            self.bodies.began.first().map_or(0, |body| body.units)
        } else {
            self.output.units.len()
        };
        self.cds.unit_places.push(at);
    }

    /// Returns one past the last unit that may call a function the line defines.
    ///
    /// A unit may call such a function when its program is:
    /// - named as a function the line defines (any, since one may call
    ///   another);
    /// - dynamic;
    /// - a builtin that runs code it is given (`eval`, `command`);
    /// - given a word that names such a function or is dynamic. A builtin may
    ///   call a function by a name it is given (`mapfile -C f`, `compgen -F f`,
    ///   `complete -F f`, `bind -x '"\C-x": f'`).
    ///
    /// `None` when the line may call a function in a way no unit shows:
    /// - a line that is not all POSIX;
    /// - an action that runs later (a `trap`'s, which may run after any `cd`);
    /// - an alias;
    /// - a variable that names hooks or holds a prompt the shell runs
    ///   (`chpwd_functions`, `PROMPT_COMMAND`, `PS1`, zsh's `PROMPT`);
    /// - a function exported to the programs the line starts (`export -f`,
    ///   `set -a`);
    /// - a file it sources, which may set a trap or a hook;
    /// - zsh's `functions` with an option: `functions -c f g` copies one to a
    ///   name the line does not define, and `functions -M f` lets arithmetic
    ///   call it;
    /// - zsh's `repeat`, which runs what comes before a `cd` in it again
    ///   after it. The grammar does not read its body as one, so the walk
    ///   reads it as a loop from the words around it (see
    ///   [`Self::begin_repeat`]).
    fn calls_end(&self) -> Option<usize> {
        if self.bodies.ever_later || self.sets_hooks() || self.definitions.renames_builtins() {
            return None;
        }
        let defined: HashSet<&str> = self
            .definitions
            .functions
            .iter()
            .map(String::as_str)
            .collect();
        let mut end = 0;
        for (at, unit) in self.output.units.iter().enumerate() {
            if unit.shell != Shell::Posix {
                return None;
            }
            let Some(program) = unit.program.known() else {
                end = at + 1;
                continue;
            };
            let key = unit.key().unwrap_or_default();
            if exports_functions(unit, &key)
                || function_options(unit, &key)
                || unseen(program)
                || unit.wrappers.iter().any(|w| unseen(w))
            {
                return None;
            }
            let names_one = unit.args.iter().any(|arg| {
                arg.known().is_none_or(|text| {
                    text.split(|c: char| c.is_whitespace() || "\"';:|&(){}<>=`$,".contains(c))
                        .any(|word| defined.contains(word))
                })
            });
            if self.definitions.defines_function(program)
                || CALLS_RUNS.contains(&key.as_str())
                || names_one
            {
                end = at + 1;
            }
        }
        Some(end)
    }

    /// Whether the line sets a variable that names hooks or holds a prompt.
    ///
    /// The shell runs those hooks and that prompt (see [`Self::calls_end`]).
    fn sets_hooks(&self) -> bool {
        self.variables.reassigned.iter().any(|name| {
            name.ends_with("_functions")
                || name == "prompt_command"
                || name == "functions"
                || name.starts_with("ps")
                || matches!(name.as_str(), "prompt" | "rprompt" | "sprompt")
                || name.starts_with("rps")
        })
    }

    /// Notes that the action which began at `began` has been read.
    ///
    /// The action runs in this shell, after the rest of the line or between
    /// its commands. If the line moves with a `cd` after it, where its
    /// relative paths land is not known. [`Split::settle_later_actions`] says so
    /// once the line is read. A `cd` in the action itself may run before any
    /// of the line, so the rest of the line is read from somewhere unknown.
    pub(crate) fn end_later(&mut self, began: Began, copied: ActionCopied) {
        self.bodies.ever_later = true;
        if self.cds.all != began.moved {
            self.locations.dir = Some(Rc::new(Arg::Unknown(
                "where the action moves to".to_string(),
            )));
            self.locations.dir_holds_code = true;
        }
        // A location stack the action saves on or takes from is changed
        // whenever it runs.
        if self.powershell.stack_steps != began.location_steps {
            self.powershell.stacks.lost = true;
        }
        self.bodies.later.push(Later {
            units: began.units..self.output.units.len(),
            writes: began.writes..self.output.writes.len(),
            reads: began.reads..self.output.reads.len(),
            importing: began.importing..self.output.importing.len(),
            moves: self.cds.in_shell,
            moved: self.cds.all,
            inherited: copied == ActionCopied::BySubshells,
            own: self.program_env.ruby_values_since(began.variables),
            after: self.program_env.argument_variables.len(),
        });
    }

    /// Reads each action that runs later from where the line ends up.
    ///
    /// This runs after the whole line is read. When a `cd` came after an
    /// action, its relative paths are dynamic.
    pub(crate) fn settle_later_actions(&mut self) {
        // Ruby loads code through some variables. Their values reach these
        // commands, each kept as a range of units with its values:
        // - values the line gives after an action are in its environment
        //   when it runs;
        // - values a `DEBUG`, `ERR` or `RETURN` trap gives are in the
        //   environment of each command after it;
        // - values of a loop body are in each command of it.
        let mut grants: Vec<(Range<usize>, Vec<RubyValue>)> = Vec::new();
        for later in std::mem::take(&mut self.bodies.later) {
            let after = self.program_env.ruby_values_since(later.after);
            if !after.is_empty() {
                grants.push((later.units.clone(), after));
            }
            if later.inherited && !later.own.is_empty() {
                grants.push((later.units.end..self.output.units.len(), later.own.clone()));
            }
            if later.moved_since(self.cds.in_shell, self.cds.all) {
                self.output.move_later(&later);
            }
        }
        grants.extend(std::mem::take(&mut self.bodies.loop_values));
        self.output.give_granted(&grants);
    }

    /// Reads everything added since `began` from somewhere dynamic.
    pub(crate) fn unplace(&mut self, began: Began) {
        self.output.move_later(&Later {
            units: began.units..self.output.units.len(),
            writes: began.writes..self.output.writes.len(),
            reads: began.reads..self.output.reads.len(),
            importing: began.importing..self.output.importing.len(),
            moves: self.cds.in_shell,
            moved: self.cds.all,
            inherited: false,
            own: Vec::new(),
            after: self.program_env.argument_variables.len(),
        });
    }
}
