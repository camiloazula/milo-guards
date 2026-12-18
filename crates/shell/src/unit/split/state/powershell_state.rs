//! What the walk knows of a PowerShell line: its location stacks, aliases,
//! default parameter values and drives.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::unit::split::LocationStacks;
use crate::unit::Arg;

/// What the walk knows of a PowerShell line: its location stacks, aliases,
/// default parameter values and drives.
#[derive(Debug, Default)]
pub(crate) struct PowerShellState {
    /// The folders PowerShell's `Push-Location` saved (see [`LocationStacks`]).
    pub(in crate::unit) stacks: LocationStacks,
    /// How many times the line has saved or taken a folder of a location
    /// stack, or picked the stack.
    ///
    /// An action that runs later and does either leaves every stack unknown.
    pub(in crate::unit) stack_steps: usize,
    /// The aliases and functions a PowerShell line sets, which a command of
    /// that name may run (see [`crate::powershell::Aliases`]).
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
    /// Whether the line makes a PowerShell drive anywhere, before or after a
    /// `cd` in its text.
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
    /// Their expansions are only known when they run. Each holds the text
    /// with every expansion standing as `${}` (see [`Self::template`]). It is
    /// `None` for a string that holds a `$` or a backtick that is no
    /// expansion, since a reader of the text would take it for one. It is
    /// noted while a string is read, as `splitting` is.
    pub(in crate::unit) templates: RefCell<HashMap<String, Option<(String, bool)>>>,
}

impl PowerShellState {
    /// The aliases and functions a PowerShell line sets.
    pub(crate) fn aliases(&self) -> &crate::powershell::Aliases {
        &self.aliases
    }

    /// The aliases and functions a PowerShell line sets, for the PowerShell
    /// walk to note each it reads and to resolve a name through them.
    pub(crate) fn aliases_mut(&mut self) -> &mut crate::powershell::Aliases {
        &mut self.aliases
    }

    /// The default parameter values of the PowerShell session the walk is in.
    pub(crate) fn defaults(&self) -> &crate::powershell::Defaults {
        &self.defaults
    }

    /// The default parameter values of the session, for the PowerShell walk
    /// to add to as the line sets them.
    pub(crate) fn defaults_mut(&mut self) -> &mut crate::powershell::Defaults {
        &mut self.defaults
    }

    /// Whether the line sets `$PSDefaultParameterValues`, or may.
    pub(crate) fn sets_defaults(&self) -> bool {
        self.sets_defaults
    }

    /// Note that the line sets `$PSDefaultParameterValues`, or may, when
    /// `sets` is true.
    pub(crate) fn note_sets_defaults(&mut self, sets: bool) {
        self.sets_defaults |= sets;
    }

    /// The drives the line makes with `New-PSDrive`.
    pub(crate) fn drives(&self) -> &[crate::path::MadeDrive] {
        &self.drives
    }

    /// Note the characters a backtick `u{…}` made in a PowerShell string that
    /// PowerShell reads as more than a character when the text runs as code.
    pub(crate) fn note_splitting(&self, made: &[char]) {
        let mut splitting = self.splitting.borrow_mut();
        for c in made {
            if !splitting.contains(c) {
                splitting.push(*c);
            }
        }
    }

    /// Note the text the PowerShell double-quoted string `source` holds.
    ///
    /// Its expansions stand as `${}`. The note also says whether one of them
    /// runs a command (`$(…)`). It is `None` when the string cannot be read
    /// so.
    pub(crate) fn note_template(&self, source: &str, text: Option<(String, bool)>) {
        self.templates
            .borrow_mut()
            .entry(source.to_string())
            .or_insert(text);
    }

    /// The PowerShell double-quoted string `source` as a template.
    ///
    /// The string's expansions are only known when it runs. The template is
    /// the text it holds with each expansion standing as `${}`. A reader of
    /// a database statement reads it as it reads a POSIX shell's. There an
    /// expansion is a value, and where a statement starts, a statement only
    /// known when it runs. `None` when `source` is no such string.
    pub(crate) fn template(&self, source: &str) -> Option<Arg> {
        let (text, runs) = self.templates.borrow().get(source).cloned().flatten()?;
        Some(Arg::Template {
            text,
            source: source.into(),
            runs,
        })
    }

    /// Whether `script` holds a character noted by [`Self::note_splitting`]:
    /// run as code, its words are not the ones the guard's reading of the
    /// text finds. The script need not be a whole noted string: one reached
    /// through `cmd /c` or `bash -c` is only part of the string that holds it.
    pub(crate) fn splits_script(&self, script: &str) -> bool {
        let splitting = self.splitting.borrow();
        !splitting.is_empty() && script.chars().any(|c| splitting.contains(&c))
    }

    /// Note that a step came before that the line may or may not take.
    ///
    /// A function or an alias that stands in for a location cmdlet is such a
    /// step. No location stack can be read after it.
    pub(crate) fn lose_locations(&mut self) {
        self.stack_steps += 1;
        self.stacks.lost = true;
    }

    /// Start a runspace of its own, whose location stacks are empty.
    ///
    /// Examples are a thread job's and a `-Parallel` block's. It gives back
    /// the line's stacks, to put back with [`Self::restore_locations`] once
    /// it is read.
    pub(crate) fn take_locations(&mut self) -> LocationStacks {
        std::mem::take(&mut self.stacks)
    }

    /// Put back the line's location stacks, from [`Self::take_locations`].
    pub(crate) fn restore_locations(&mut self, locations: LocationStacks) {
        self.stacks = locations;
    }
}
