//! The aliases and functions a PowerShell line sets.
//!
//! Examples are `Set-Alias x Remove-Item` and `$function:f = $b`. A command
//! of that name may run what the name was set to, so it is judged as that
//! too.

use std::collections::HashMap;
use std::rc::Rc;

use crate::unit;
use crate::Shell;

/// How many names a line may set before the guard stops reading them.
///
/// The line is then unknown, as a command of a name past them is not judged.
const MAX_SET: usize = 64;

/// How many more readings of its commands a line's set names may add in all.
///
/// Each is one more unit to judge. So this bounds the work, whatever the line
/// does.
const MAX_READINGS: usize = 256;

/// What a name the line sets stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stands {
    /// An alias to the command of this name, as written (`Remove-Item`,
    /// `rm`, `C:\tools\x.exe`).
    Command(String),
    /// An alias to a dynamic command (`Set-Alias x $t`).
    Unknown,
    /// A function whose body is dynamic (`$function:f = $b`).
    Function,
}

/// What [`Aliases::set`] did with a name.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum AliasSet {
    /// It is noted.
    Noted,
    /// The line had set the name to the same before.
    Again,
    /// The line has set as many names as the guard reads.
    ///
    /// The flag `first` is true the first time, so the finding is said once.
    Over { first: bool },
}

/// The names a command may stand for, worked out by [`Aliases::resolve`].
#[derive(Debug, Default)]
pub(super) struct Resolved {
    /// The commands it may run past the name itself, each as written.
    ///
    /// They are in the order the line set them, one for each key. None has
    /// the name's own key, as that is the command already read.
    pub(super) commands: Vec<String>,
    /// Whether it may run a dynamic command.
    pub(super) unknown: bool,
    /// Whether it may run a function whose body is dynamic.
    pub(super) function: bool,
}

/// A name the line sets, what it stands for, and that command's key.
///
/// The key is of the command it stands for, worked out when it is set.
#[derive(Debug)]
struct AliasEntry {
    /// In lower case: PowerShell's names ignore case.
    name: String,
    stands: Stands,
    key: Option<String>,
}

/// A name that a command or an assignment of the line sets.
///
/// It is found before the line is judged.
pub(super) struct Setting {
    /// It is `None` when the name is dynamic.
    pub(super) name: Option<String>,
    pub(super) stands: Stands,
    /// The text of the command or assignment that sets it.
    pub(super) text: String,
}

impl Setting {
    pub(super) fn new(name: Option<String>, stands: Stands, text: String) -> Self {
        Self { name, stands, text }
    }
}

/// The aliases and functions a line sets.
///
/// They are read from the whole line before its commands are judged (see
/// [`super::PowerShellWalker::define`]). So a command written before the name is set
/// is judged by it too: in a function body, a loop or a trap.
#[derive(Debug, Default)]
pub(crate) struct Aliases {
    /// Each name with what it stands for, each pair once.
    ///
    /// The name is in lower case, since PowerShell's names ignore case. It
    /// comes with the key of the command it stands for, worked out when it
    /// is set.
    set: Vec<AliasEntry>,
    /// What each name a command was named by resolves to.
    ///
    /// It is worked out once, and forgotten when the line sets one more name.
    /// So a command costs one lookup however many targets its name has.
    resolved: HashMap<String, Rc<Resolved>>,
    /// How many names were refused for being past [`MAX_SET`].
    refused: usize,
    /// How many readings have been added.
    readings: usize,
}

impl Aliases {
    /// Whether the line sets any name at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    /// Notes that the line sets `name` to stand for `stands`.
    pub(super) fn set(&mut self, name: &str, stands: Stands) -> AliasSet {
        let name = name.to_ascii_lowercase();
        if self
            .set
            .iter()
            .any(|set| set.name == name && set.stands == stands)
        {
            return AliasSet::Again;
        }
        if self.set.len() >= MAX_SET {
            self.refused += 1;
            return AliasSet::Over {
                first: self.refused == 1,
            };
        }
        let key = match &stands {
            Stands::Command(command) => Some(unit::key(command, Shell::PowerShell)),
            Stands::Unknown | Stands::Function => None,
        };
        self.set.push(AliasEntry { name, stands, key });
        self.resolved.clear();
        AliasSet::Noted
    }

    /// Returns what a command named `name` may run, past the name itself.
    ///
    /// That is every target the line sets the name to. When a target is a
    /// name the line sets too, it is also what that one may run, as
    /// PowerShell looks an alias up again when it runs. Each name is read
    /// once. The answer is worked out once for each name, until the line
    /// sets one more.
    pub(super) fn resolve(&mut self, name: &str) -> Rc<Resolved> {
        let name = name.to_ascii_lowercase();
        if let Some(resolved) = self.resolved.get(&name) {
            return Rc::clone(resolved);
        }
        let mut resolved = Resolved::default();
        let mut keys = vec![unit::key(&name, Shell::PowerShell)];
        let mut seen = vec![name.clone()];
        let mut next = 0;
        while let Some(from) = seen.get(next).cloned() {
            next += 1;
            for AliasEntry { stands, key, .. } in self.set.iter().filter(|set| set.name == from) {
                match stands {
                    Stands::Command(command) => {
                        if let Some(key) = key.as_ref().filter(|key| !keys.contains(key)) {
                            keys.push(key.clone());
                            resolved.commands.push(command.clone());
                        }
                        let lower = command.to_ascii_lowercase();
                        if !seen.contains(&lower) {
                            seen.push(lower);
                        }
                    }
                    Stands::Unknown => resolved.unknown = true,
                    Stands::Function => resolved.function = true,
                }
            }
        }
        let resolved = Rc::new(resolved);
        self.resolved.insert(name, Rc::clone(&resolved));
        resolved
    }

    /// Whether the line has added as many readings as the guard reads.
    ///
    /// Then it is unreadable, and no more names are worked out.
    pub(super) fn exhausted(&self) -> bool {
        self.readings > MAX_READINGS
    }

    /// Counts one more reading of a command.
    ///
    /// The answer is `None` while the line is within [`MAX_READINGS`], and
    /// `Some(first)` past it. The flag `first` is true the first time, so the
    /// finding is said once.
    pub(super) fn reading(&mut self) -> Option<bool> {
        self.readings += 1;
        (self.readings > MAX_READINGS).then_some(self.readings == MAX_READINGS + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_resolves_through_the_names_it_is_set_to() {
        let mut aliases = Aliases::default();
        assert_eq!(
            aliases.set("x", Stands::Command("Remove-Item".into())),
            AliasSet::Noted
        );
        assert_eq!(
            aliases.set("Y", Stands::Command("X".into())),
            AliasSet::Noted
        );
        aliases.set("y", Stands::Unknown);
        aliases.set("z", Stands::Command("z".into()));
        let resolved = aliases.resolve("y");
        assert_eq!(resolved.commands, ["X", "Remove-Item"]);
        assert!(resolved.unknown);
        assert!(!resolved.function);
        // A target of the name's own key is the command already read.
        assert!(aliases.resolve("z").commands.is_empty());
        assert!(aliases.resolve("w").commands.is_empty());
        // Setting one more name is seen by a name resolved before.
        aliases.set("w", Stands::Command("Stop-Process".into()));
        assert_eq!(aliases.resolve("W").commands, ["Stop-Process"]);
    }

    #[test]
    fn the_names_set_and_the_readings_are_bounded() {
        let mut aliases = Aliases::default();
        for at in 0..MAX_SET {
            assert_eq!(
                aliases.set(&format!("n{at}"), Stands::Function),
                AliasSet::Noted
            );
        }
        // The same name and target again is not one more.
        assert_eq!(aliases.set("N0", Stands::Function), AliasSet::Again);
        assert_eq!(
            aliases.set("m", Stands::Function),
            AliasSet::Over { first: true }
        );
        assert_eq!(
            aliases.set("m", Stands::Function),
            AliasSet::Over { first: false }
        );
        for _ in 0..MAX_READINGS {
            assert_eq!(aliases.reading(), None);
        }
        assert!(!aliases.exhausted());
        assert_eq!(aliases.reading(), Some(true));
        assert!(aliases.exhausted());
        assert_eq!(aliases.reading(), Some(false));
    }
}
