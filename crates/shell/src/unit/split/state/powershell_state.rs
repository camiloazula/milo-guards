//! What the walk knows of a PowerShell line.
//!
//! It holds its location stacks, aliases, default parameter values and drives.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::unit::split::LocationStacks;
use crate::unit::Arg;
use crate::unit::Split;

/// What the walk knows of a PowerShell line.
///
/// It holds its location stacks, aliases, default parameter values and drives.
#[derive(Debug, Default)]
pub(crate) struct PowerShellState {
    /// The folders PowerShell's `Push-Location` saved (see [`LocationStacks`]).
    pub(in crate::unit) stacks: LocationStacks,
    /// How many times the line has used a location stack.
    ///
    /// A use is each time it saved or took a folder of one, or picked the
    /// stack.
    ///
    /// An action that runs later and does either leaves every stack unknown.
    pub(in crate::unit) stack_steps: usize,
    /// The aliases and functions a PowerShell line sets.
    ///
    /// A command of that name may run one (see [`crate::powershell::Aliases`]).
    pub(in crate::unit) aliases: crate::powershell::Aliases,
    /// The default parameter values of the PowerShell session the walk is
    /// in (see [`crate::powershell::Defaults`]).
    ///
    /// Text `Invoke-Expression` runs in the same session takes them, and adds
    /// its own. A script a new process runs (`powershell -c`) starts with
    /// none.
    pub(in crate::unit) defaults: crate::powershell::Defaults,
    /// Whether the line sets `$PSDefaultParameterValues`, or may.
    ///
    /// - An assignment to it or to one of its entries.
    /// - An entry added by its method (`.Add(key, value)`).
    /// - A cmdlet that sets a variable by its name
    ///   (`Set-Variable PSDefaultParameterValues @{…}`).
    ///
    /// A cmdlet it runs may then take a parameter the line does not write for
    /// it (`'Stop-EC2Instance:Terminate'`).
    pub(in crate::unit) sets_defaults: bool,
    /// Whether the line makes a PowerShell drive anywhere.
    ///
    /// That counts before or after a `cd` in its text.
    ///
    /// Drives are made by `New-PSDrive`, `ndr` and `mount`. A single letter
    /// in a `cd` may then be a drive of another provider, not a disk.
    pub(in crate::unit) psdrive: bool,
    /// The drives the line makes with `New-PSDrive`, for the paths on them.
    pub(in crate::unit) drives: Vec<crate::path::MadeDrive>,
    /// The lookalike characters a backtick `u{…}` made in a PowerShell string.
    ///
    /// Each is a space that is not an ASCII one, a dash or a typographic
    /// quote. As a path or an argument each is the text it holds. A script
    /// that holds one is not. Noted while a string is read, which only
    /// borrows the walker.
    pub(in crate::unit) splitting: RefCell<Vec<char>>,
    /// The PowerShell double-quoted strings with unknown expansions, by source.
    ///
    /// Their expansions are dynamic. Each holds the text with every expansion
    /// standing as `${}` (see [`Self::template`]). It is `None` for a string
    /// that holds a `$` or a backtick that is no expansion, since a reader of
    /// the text would take it for one. It is noted while a string is read, as
    /// `splitting` is.
    pub(in crate::unit) templates: RefCell<HashMap<String, Option<StringTemplate>>>,
}

/// The text of a PowerShell double-quoted string, with each expansion as `${}`.
#[derive(Debug, Clone)]
pub(crate) struct StringTemplate {
    /// The text, with each variable and subexpression standing as `${}`.
    pub(crate) text: String,
    /// Whether one of its expansions is a subexpression (`$(…)`), which runs a command.
    pub(crate) runs: bool,
}

impl PowerShellState {
    /// Returns the aliases and functions a PowerShell line sets.
    pub(in crate::unit) fn aliases(&self) -> &crate::powershell::Aliases {
        &self.aliases
    }

    /// Returns the aliases and functions a PowerShell line sets, to change.
    ///
    /// The PowerShell walk notes each it reads and resolves a name through
    /// them.
    pub(in crate::unit) fn aliases_mut(&mut self) -> &mut crate::powershell::Aliases {
        &mut self.aliases
    }

    /// Returns the default parameter values of the PowerShell session the walk is in.
    pub(in crate::unit) fn defaults(&self) -> &crate::powershell::Defaults {
        &self.defaults
    }

    /// Returns the default parameter values of the session, to add to.
    ///
    /// The PowerShell walk adds to them as the line sets them.
    pub(in crate::unit) fn defaults_mut(&mut self) -> &mut crate::powershell::Defaults {
        &mut self.defaults
    }

    /// Whether the line sets `$PSDefaultParameterValues`, or may.
    pub(in crate::unit) fn sets_defaults(&self) -> bool {
        self.sets_defaults
    }

    /// Notes that the line sets `$PSDefaultParameterValues`, or may, when
    /// `sets` is true.
    pub(in crate::unit) fn note_sets_defaults(&mut self, sets: bool) {
        self.sets_defaults |= sets;
    }

    /// Returns the drives the line makes with `New-PSDrive`.
    pub(in crate::unit) fn drives(&self) -> &[crate::path::MadeDrive] {
        &self.drives
    }

    /// Notes the characters a backtick `u{…}` made in a PowerShell string.
    ///
    /// These are characters PowerShell reads as more than a character when the
    /// text runs as code.
    pub(in crate::unit) fn note_splitting(&self, made: &[char]) {
        let mut splitting = self.splitting.borrow_mut();
        for c in made {
            if !splitting.contains(c) {
                splitting.push(*c);
            }
        }
    }

    /// Notes the text the PowerShell double-quoted string `source` holds.
    ///
    /// Its expansions stand as `${}`. The note also tells whether one of them
    /// runs a command (`$(…)`). It is `None` when the string cannot be read
    /// so.
    pub(in crate::unit) fn note_template(&self, source: &str, text: Option<StringTemplate>) {
        self.templates
            .borrow_mut()
            .entry(source.to_string())
            .or_insert(text);
    }

    /// Returns the PowerShell double-quoted string `source` as a template.
    ///
    /// The string's expansions are dynamic. The template is the text it holds
    /// with each expansion standing as `${}`. A reader of a database statement
    /// reads it as it reads a POSIX shell's. There an expansion is a value, and
    /// where a statement starts, a dynamic statement. It is `None` when
    /// `source` is no such string.
    pub(in crate::unit) fn template(&self, source: &str) -> Option<Arg> {
        let StringTemplate { text, runs } =
            self.templates.borrow().get(source).cloned().flatten()?;
        Some(Arg::Template {
            text,
            source: source.into(),
            runs,
        })
    }

    /// Whether `script` holds a character noted by [`Self::note_splitting`].
    ///
    /// Run as code, such a script's words are not the ones the guard's reading
    /// of the text finds. The script need not be a whole noted string. One
    /// reached through `cmd /c` or `bash -c` is only part of the string that
    /// holds it.
    pub(in crate::unit) fn splits_script(&self, script: &str) -> bool {
        let splitting = self.splitting.borrow();
        !splitting.is_empty() && script.chars().any(|c| splitting.contains(&c))
    }

    /// Notes that a step came before that the line may or may not take.
    ///
    /// A function or an alias that stands in for a location cmdlet is such a
    /// step. No location stack can be read after it.
    pub(in crate::unit) fn lose_locations(&mut self) {
        self.stack_steps += 1;
        self.stacks.lost = true;
    }

    /// Starts a runspace of its own, whose location stacks are empty.
    ///
    /// Examples are a thread job's and a `-Parallel` block's. It gives back
    /// the line's stacks, to put back with [`Self::restore_locations`] once
    /// it is read.
    pub(in crate::unit) fn take_locations(&mut self) -> LocationStacks {
        std::mem::take(&mut self.stacks)
    }

    /// Puts back the line's location stacks, from [`Self::take_locations`].
    pub(in crate::unit) fn restore_locations(&mut self, locations: LocationStacks) {
        self.stacks = locations;
    }
}

/// What the rest of the crate may read and change of the group `powershell`.
impl Split {
    /// Notes that a step came before that the line may or may not take.
    pub(crate) fn lose_location_stacks(&mut self) {
        self.powershell.lose_locations();
    }

    /// Notes that the line sets `$PSDefaultParameterValues`, or may, when `sets` is true.
    pub(crate) fn note_sets_defaults(&mut self, sets: bool) {
        self.powershell.note_sets_defaults(sets);
    }

    /// Notes the characters a backtick `u{…}` made that PowerShell code splits.
    pub(crate) fn note_splitting(&self, made: &[char]) {
        self.powershell.note_splitting(made);
    }

    /// Notes the text the PowerShell double-quoted string `source` holds.
    pub(crate) fn note_template(&self, source: &str, text: Option<StringTemplate>) {
        self.powershell.note_template(source, text);
    }

    /// Returns the aliases and functions a PowerShell line sets.
    pub(crate) fn powershell_aliases(&self) -> &crate::powershell::Aliases {
        self.powershell.aliases()
    }

    /// Returns the aliases and functions a PowerShell line sets, for the walk to add to.
    pub(crate) fn powershell_aliases_mut(&mut self) -> &mut crate::powershell::Aliases {
        self.powershell.aliases_mut()
    }

    /// Returns the default parameter values of the PowerShell session the walk is in.
    pub(crate) fn powershell_defaults(&self) -> &crate::powershell::Defaults {
        self.powershell.defaults()
    }

    /// Returns the default parameter values of the session, for the walk to add to.
    pub(crate) fn powershell_defaults_mut(&mut self) -> &mut crate::powershell::Defaults {
        self.powershell.defaults_mut()
    }

    /// Returns the drives the line makes with `New-PSDrive`.
    pub(crate) fn powershell_drives(&self) -> &[crate::path::MadeDrive] {
        self.powershell.drives()
    }

    /// Returns the PowerShell double-quoted string `source` as a template.
    pub(crate) fn powershell_template(&self, source: &str) -> Option<Arg> {
        self.powershell.template(source)
    }

    /// Puts back the line's location stacks, from [`Split::take_location_stacks`].
    pub(crate) fn restore_location_stacks(&mut self, locations: LocationStacks) {
        self.powershell.restore_locations(locations);
    }

    /// Whether the line sets `$PSDefaultParameterValues`, or may.
    pub(crate) fn sets_defaults(&self) -> bool {
        self.powershell.sets_defaults()
    }

    /// Starts a runspace of its own, whose location stacks are empty.
    pub(crate) fn take_location_stacks(&mut self) -> LocationStacks {
        self.powershell.take_locations()
    }
}
