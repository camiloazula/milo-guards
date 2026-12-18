//! What the walk learned of a unit as it added it, in groups.

/// What the line was like where the unit stands.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct LineStateAtUnit {
    /// Whether an earlier unit turned on an option letting a wildcard match a
    /// dot.
    ///
    /// The option is a shell option, and the dot is a leading one.
    ///
    /// Such options are `shopt -s dotglob`, `setopt globdots` and a non-empty
    /// `GLOBIGNORE`. Then its patterns can match `.git`.
    pub(crate) dotglob: bool,
    /// Whether it sits in a loop or a function body.
    ///
    /// Such a body runs it again with other values.
    ///
    /// A variable it reads can name a different thing each time, so it stands
    /// for every one of them together.
    pub(crate) repeated: bool,
    /// Whether failed `cd`s left the line in more folders than the guard
    /// follows.
    ///
    /// These are the plain `cd`s before it that may have failed (see
    /// [`Locations::adrift`]).
    ///
    /// It may then be in a dynamic folder.
    pub(crate) adrift: bool,
}

/// How the walk came to read the unit.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ReadAs {
    /// Whether it reads a command with the words its brace lists make.
    ///
    /// Those are the words the shell makes of the command's brace lists.
    ///
    /// It is read besides the one as the line writes it. What it finds that
    /// the other found too is said once. It is set as the unit is added.
    pub(crate) spelled: bool,
    /// Whether it may run as an `autocd`.
    ///
    /// It may be a POSIX command of one word, no builtin, run after the line
    /// may have turned zsh's `autocd` on.
    ///
    /// Zsh runs it as a `cd` to the word when that names a folder (see
    /// [`Autocd::on`]).
    pub(crate) autocd: bool,
    /// Whether it is what a use of an alias the line defines runs.
    ///
    /// Such a unit is the alias's last command with the use's words after its
    /// own (see [`Split::alias_command`]). It is not expanded again.
    pub(crate) aliased: bool,
}

/// What shape the unit's program word has.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Form {
    /// Whether its program is the program `time`, not the shell's word `time`.
    ///
    /// The shell's word steps over assignments. The program is meant when
    /// the word is written as a path, quoted or escaped (`/usr/bin/time`,
    /// `'time'`, `\time`). It is meant too when the shell has no such word
    /// (dash). Its first word is the program to run, whatever it looks like.
    pub(crate) plain_time: bool,
    /// Whether it is `exec` with no command to run, only options.
    ///
    /// Examples are `exec`, `exec -a name`, `exec --` and `exec -c -l`. Its
    /// redirects are the shell's own for the rest of the line. It is set once,
    /// when the unit is added, so asking is no read of its arguments.
    pub(crate) bare_exec: bool,
    /// Whether PowerShell's call operator or dot-sourcing runs it (`& x`, `. x`).
    ///
    /// Then a name that is a path is run whatever it is called, and as a
    /// script when it has no extension. A bare path alone is run as the
    /// program it names.
    pub(crate) called: bool,
}

/// What running the unit does beyond what its words say.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct UnitActs {
    /// Whether the script it runs is a download.
    ///
    /// An example is `Invoke-Expression` given `(iwr url)`. Such a script is
    /// only fetched when it runs.
    pub(crate) downloaded: bool,
    /// Whether it may move a PowerShell session to a place the guard cannot follow.
    ///
    /// A script block or a script run by a dynamic name (`& $b`, `. $b`) may
    /// hold a `cd`. The session has one location, whatever scope the block runs
    /// in.
    pub(crate) relocates: bool,
    /// Whether it is run for each file a `find` that follows links finds.
    ///
    /// An example is `find -L data -exec rm -rf {} +`. A link among the
    /// places it searches is gone through. So a program that acts on a link
    /// it is given acts on what the link points to.
    pub(crate) followed: bool,
}
