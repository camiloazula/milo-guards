//! The rule about reading a key or a credential.
//!
//! It finds a program the guard knows that opens a file's contents, or a
//! `<` redirect, where the file is a place core marks `Secret`. A disk, or
//! what the kernel serves, counts too. The answers are the ones the file
//! guard gives a read of the same path.
//!
//! What a program opens is the operand table `effect` keeps (see
//! [`crate::effect::operands`]). It adds the programs that show or pass on what
//! they open but are not reads-only (`base64`, `cp`, `tar`, `awk`). A dynamic
//! file is not judged: the answer for it is `effect`'s `Unknown`.

use std::borrow::Cow;

use milo_guards_core::reasons::LOST;

use super::Checker;
use crate::effect::{operands as table, received};
use crate::path::Links;
use crate::unit::{Arg, Binding, Unit};
use crate::variable_values::substituted;
use crate::{Rule, Shell};

mod fetchers;
mod homes;
mod programs;
mod reaches;
mod spelling;

pub(super) use fetchers::{curl_kind, curl_variable_files, option_files, Via};
use programs::{opened, opens};
use reaches::{lists_down, recursive, ReadOrigin, WalkReach};
pub(super) use spelling::brace_words;
use spelling::{brace_expanded_args, candidates, lister, one_path, partial_folder};

impl Checker<'_> {
    /// Judges a file a `<` redirect reads: `base64 < ~/.ssh/id_rsa`, `< file`.
    pub(super) fn judge_redirected_read(&mut self, at: usize) {
        let split = self.split;
        if let Some(read) = split.redirect_reads().get(at) {
            let scope = ReadOrigin {
                shell: read.shell,
                dir: read.dir.as_deref(),
                hidden: read.dotglob,
            };
            // In a `for` over words written out, with each word instead of
            // the variable.
            let enclosing: Vec<_> = split
                .loop_bindings()
                .iter()
                .filter(|binding| binding.reads.contains(&at))
                .collect();
            // With the values the line gives the variables in the target.
            let held = crate::variable_values::held(
                split.variable_values(),
                std::slice::from_ref(&read.target),
            );
            if held.lost {
                self.add_finding(
                    Rule::Unknown,
                    "reads more values of variables than the guard reads".to_string(),
                    Some(&read.target),
                );
            }
            for group in held.groups {
                let held: Vec<&Binding> = group.iter().collect();
                self.judge_if_secret_in_substituted(&scope, &read.target, &held);
            }
            if enclosing.is_empty()
                || !self.judge_if_secret_in_substituted(&scope, &read.target, &enclosing)
            {
                self.judge_secret_in(&scope, &read.target, &read.target, WalkReach::default());
            }
        }
    }

    /// Reports a secret `target` reads with each set of values `bindings` give
    /// its variables.
    ///
    /// It returns whether the guard could put the values in.
    fn judge_if_secret_in_substituted(
        &mut self,
        scope: &ReadOrigin<'_>,
        target: &Arg,
        bindings: &[&Binding],
    ) -> bool {
        // As a unit whose one argument is the target.
        let unit = Unit::new(
            scope.shell,
            Arg::Known(String::new()),
            vec![target.clone()],
            None,
        );
        let Some(copies) = substituted(&unit, bindings) else {
            return false;
        };
        for copy in &copies {
            if let Some(each) = copy.args.first() {
                self.judge_secret_in(scope, each, target, WalkReach::default());
            }
        }
        true
    }

    /// Judges a file PowerShell is given as the program, which reads it.
    ///
    /// `. FILE` dot-sources it and `& FILE` runs it, so it reads what is in
    /// the file.
    pub(super) fn judge_powershell_program_secret(&mut self, unit: &Unit) {
        if unit.shell != Shell::PowerShell {
            return;
        }
        let scope = ReadOrigin {
            shell: unit.shell,
            dir: unit.dir.as_deref(),
            hidden: unit.standing.dotglob,
        };
        match &unit.program {
            Arg::Known(program) if program.contains(['/', '\\']) => {
                self.judge_secret_in(&scope, &unit.program, &unit.program, WalkReach::default());
            }
            // A bare `$HOME\.ssh\id_rsa`, which the grammar cannot read into,
            // taken as the path it names.
            Arg::Unknown(source) => {
                if let Some(path) = crate::powershell::bare_path(source, self.split) {
                    let named = Arg::Known(path);
                    self.judge_secret_in(&scope, &named, &unit.program, WalkReach::default());
                }
            }
            _ => {}
        }
    }

    /// Judges the files a unit's program opens to show or pass on.
    ///
    /// It reports one that is a key or a credential. The index `at` is the unit's
    /// position in the split, used to find the `for` loops around it.
    pub(super) fn judge_secrets(&mut self, at: usize, unit: &Unit, key: &str) {
        // A bare `curl` or `wget` in PowerShell is `Invoke-WebRequest` in
        // Windows PowerShell, and the program itself in pwsh. So it is taken as
        // the program too, as what it sends is.
        let key = super::send::native_web(unit, key).unwrap_or(key);
        // Only the programs that open a file's contents are looked into: a
        // listing or a check of metadata (`ls`, `stat`, `test -f`) names a
        // file without reading it.
        if !opens(unit.shell, key) {
            return;
        }
        // A key below a dynamic folder is a key in the home folder, which
        // that folder may be. It is read besides the words as they are, as a
        // POSIX word is read by the name it ends in. The words as they are say
        // no more of a word read so, and would name its key again by another
        // spelling.
        let before = self.found.len();
        if unit.shell == Shell::Posix {
            if let Cow::Owned(homed) = self.unit_with_homes_placed(unit) {
                self.judge_read_named(at, &homed, key);
            }
        }
        if self.found.len() == before {
            self.judge_read_named(at, unit, key);
        }
    }

    /// Judges the files `unit` opens.
    ///
    /// Each word that names a file under a dynamic folder is read by its name.
    fn judge_read_named(&mut self, at: usize, unit: &Unit, key: &str) {
        // A file named under a dynamic folder is read by its name (`cat
        // "$x/.env"`).
        let named = super::named(unit, self.resolver);
        let unit: &Unit = &named;
        let split = self.split;
        // A `for` over words written out is read with each word instead of
        // its variable, as if the body were written out.
        let enclosing: Vec<_> = split
            .loop_bindings()
            .iter()
            .filter(|binding| binding.units.contains(&at))
            .collect();
        match substituted(unit, &enclosing) {
            Some(copies) => {
                for copy in &copies {
                    self.judge_files_opened(copy, key);
                }
            }
            None => self.judge_files_opened(unit, key),
        }
    }

    fn judge_files_opened(&mut self, unit: &Unit, key: &str) {
        // As the program receives them (PowerShell takes quotes off a word,
        // a POSIX shell spells a brace list out into more words).
        let unit = received(unit);
        let expanded;
        let unit: &Unit = match brace_expanded_args(&unit, self.split, self.resolver.wild_links()) {
            Some(args) => {
                expanded = Unit {
                    args,
                    ..Unit::clone(&unit)
                };
                &expanded
            }
            None => &unit,
        };
        let places = opened(unit, key);
        let scope = ReadOrigin {
            shell: unit.shell,
            dir: unit.dir.as_deref(),
            hidden: unit.standing.dotglob,
        };
        // `find -exec` runs the program for each file it finds, so a place
        // it names stands for what is under it.
        let found = unit.wrappers.iter().any(|wrapper| wrapper == "find");
        let own = WalkReach {
            recursive: found || recursive(unit, key),
            found,
            follows: crate::effect::follows_links(unit, key),
        };
        for place in places {
            match place.as_ref() {
                Arg::Input => {
                    let ListingHanded {
                        places: handed,
                        down,
                    } = self.handed_by_stage_before(unit);
                    let reach = WalkReach {
                        recursive: own.recursive || down.is_some(),
                        found: found || down == Some(true),
                        follows: own.follows,
                    };
                    for each in handed {
                        self.judge_secret_in(&scope, &each, &place, reach);
                    }
                }
                other => self.judge_secret_in(&scope, other, other, own),
            }
        }
    }

    /// Judges one place a read lands on, and adds the finding.
    ///
    /// `written` is the argument it came from. What a pipeline passed on is not
    /// one.
    fn judge_secret_in(
        &mut self,
        scope: &ReadOrigin<'_>,
        arg: &Arg,
        written: &Arg,
        reach: WalkReach,
    ) {
        // A value inside the word may be empty when it runs, as a variable the
        // shell has not set is. So the word is also the path without it
        // (`~/.ssh$Y/id_rsa` is `~/.ssh/id_rsa`).
        if let Some(emptied) = crate::path::emptied(arg, scope.shell) {
            let before = self.found.len();
            self.judge_secret_in(scope, &emptied, written, reach);
            if self.found.len() > before {
                return;
            }
        }
        // A key below a dynamic folder is a key in the home folder, which
        // that folder may be. A word that starts as an option is taken as the
        // program reads its options, as in `Self::home_path_of` (`cat
        // -$X/.ssh/id_rsa`).
        let windows = scope.shell != Shell::Posix || self.split.on_windows();
        // A dynamic server's share may be this machine's disk. A dynamic folder
        // below it is then that drive's (`\\%X%\C$\%Y%\.ssh\id_rsa` is
        // `C:\%Y%\.ssh\id_rsa`).
        if windows {
            if let Some(drive @ Arg::Unknown(_)) =
                crate::path::share_on_unknown_server(arg, scope.shell)
            {
                let before = self.found.len();
                self.judge_secret_in(scope, &drive, written, reach);
                if self.found.len() > before {
                    return;
                }
            }
        }
        if self.judge_if_secret_in_homes(scope, arg, written, windows) {
            return;
        }
        let name = super::named_in_unknown_folder(&self.resolver.slashed(arg, scope.shell));
        let arg = name.as_ref().unwrap_or(arg);
        if self.judge_if_secret_in_candidates(scope, arg, written, reach) {
            return;
        }
        // A name that only partly is known, below a folder that holds keys,
        // is a name in the folder it starts in, whatever the rest is.
        if let Some(folder) = partial_folder(arg, scope.shell).filter(|_| !reach.recursive) {
            if let Some(words) = self
                .resolver
                .secret(scope.dir, &folder, scope.shell, scope.hidden)
            {
                self.add_finding(Rule::ReadSecret, format!("reads {words}"), Some(written));
            }
        }
    }

    /// Reports a secret the word names below a dynamic folder.
    ///
    /// The folder may be the home folder or the root of the disk. It
    /// returns whether it reported one.
    fn judge_if_secret_in_homes(
        &mut self,
        scope: &ReadOrigin<'_>,
        arg: &Arg,
        written: &Arg,
        windows: bool,
    ) -> bool {
        let option = matches!(arg, Arg::Template { text, .. } if text.starts_with('-'));
        let homes = if option {
            Vec::new()
        } else {
            self.home_places(arg, scope.shell, windows)
        };
        for home in homes {
            if let Some(words) = self.resolver.secret(None, &home, scope.shell, scope.hidden) {
                self.add_finding(Rule::ReadSecret, format!("reads {words}"), Some(written));
                return true;
            }
            // Or one the system keeps, below the root of its disk or a folder
            // on the way to it (`$env:FOO\System32\config\SAM`).
            let system = home.known().and_then(|home| {
                self.resolver
                    .system_secret_below_unknown_folder(home, scope.shell)
            });
            if let Some(words) = system {
                self.add_finding(Rule::ReadSecret, format!("reads {words}"), Some(written));
                return true;
            }
        }
        false
    }

    /// Reports a secret one of the word's possible paths reads.
    ///
    /// A folder it reads all the way down that holds one also counts. This
    /// returns whether it reported one.
    fn judge_if_secret_in_candidates(
        &mut self,
        scope: &ReadOrigin<'_>,
        arg: &Arg,
        written: &Arg,
        reach: WalkReach,
    ) -> bool {
        // Most words are one path as written.
        let candidates;
        let each: &[Arg] = if one_path(arg, scope.shell) {
            std::slice::from_ref(arg)
        } else {
            candidates = self.path_candidates(arg, scope.shell);
            &candidates
        };
        for candidate in each {
            let words = self
                .resolver
                .secret(scope.dir, candidate, scope.shell, scope.hidden);
            if let Some(words) = words {
                self.add_finding(Rule::ReadSecret, format!("reads {words}"), Some(written));
                return true;
            }
            // The read is of a place the line does not show in these cases:
            // - through more links than any system follows
            // - a link the caller could not read
            // - past the work a line may spend
            if self.resolver.lost(scope.dir, candidate, scope.shell) {
                self.add_finding(Rule::Unknown, LOST.to_string(), Some(written));
                return true;
            }
            // A folder read all the way down holds what is in it: the home
            // directory, a folder holding it, the root of the disk.
            if reach.recursive && self.judge_if_secret_held_below(scope, candidate, written, reach)
            {
                return true;
            }
        }
        false
    }

    /// Returns the paths a word that is not one path as written may be.
    fn path_candidates(&self, arg: &Arg, shell: Shell) -> Vec<Arg> {
        let mut paths = candidates(arg, shell, self.split);
        // A link the caller named may be named with braces, and a quoted word
        // is that name.
        if self.resolver.wild_links()
            && arg.known().is_some_and(|text| text.contains('{'))
            && !paths.contains(arg)
        {
            paths.push(arg.clone());
        }
        paths
    }

    /// Reports a secret in the folder `candidate`, read all the way down.
    ///
    /// It also reports one in its parent when the read found it. This returns
    /// whether it reported one.
    fn judge_if_secret_held_below(
        &mut self,
        scope: &ReadOrigin<'_>,
        candidate: &Arg,
        written: &Arg,
        reach: WalkReach,
    ) -> bool {
        let parent = match (candidate, reach.found) {
            (Arg::Known(text), true) => Arg::Known(format!("{text}/..")),
            _ => candidate.clone(),
        };
        let links = if reach.follows {
            Links::Followed
        } else {
            Links::Kept
        };
        let holds = [candidate, &parent].into_iter().find_map(|folder| {
            self.resolver
                .key_holder(scope.dir, folder, scope.shell, scope.hidden, links)
        });
        let Some(words) = holds else {
            return false;
        };
        self.add_finding(
            Rule::ReadSecret,
            format!("reads {words}, and the keys in it"),
            Some(written),
        );
        true
    }

    /// Returns what the stage before `unit` hands it.
    ///
    /// It is the places a listing found, through any stage that only selects
    /// or orders them. It is empty when the stage is not one of those, since
    /// a pipeline of text is not a list of paths.
    fn handed_by_stage_before(&self, unit: &Unit) -> ListingHanded {
        let mut at = unit.stage;
        while let Some(stage) = at.filter(|stage| stage.index > 0) {
            let Some(producer) = self
                .pipeline_index
                .first_unit_at((stage.pipeline, stage.index - 1))
                .and_then(|index| self.split.unit(index))
            else {
                return ListingHanded::default();
            };
            if let Some(found) = lister(producer) {
                return ListingHanded {
                    places: found,
                    down: lists_down(producer),
                };
            }
            if !table::passes(producer) {
                return ListingHanded::default();
            }
            at = producer.stage;
        }
        ListingHanded::default()
    }
}

/// The places a listing in an earlier stage hands to a command.
#[derive(Default)]
struct ListingHanded {
    /// The places the listing found.
    places: Vec<Arg>,
    /// Whether the listing went all the way down.
    ///
    /// `Some(true)` means the places are entries of the folders it searched,
    /// as `find` lists them.
    down: Option<bool>,
}
