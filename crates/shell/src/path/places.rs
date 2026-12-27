//! The places a path names, and how a spelling is read into one.

use milo_guards_core::{Flavour, Place, Spelling};

use super::Scope;
use super::{
    brace_list, device, device_in_any_folder, flavour, in_temp, marked_folder, session, start,
    user_homes, Access, Hold, LocateMode, Machine, PathStart, PlacedKey, ShellResolver, FOUND,
    LONGEST_PLACED, MOST_PLACED, REGISTRY, WHOLE,
};
use crate::arg::Arg;
use crate::Shell;

impl ShellResolver {
    /// Returns where `arg` lands when `shell` runs it in `scope`.
    ///
    /// The folder `scope.dir` is where an earlier `cd` moved. `scope.dotglob`
    /// says a wildcard in `arg` may match a leading dot (`dotglob`). A device
    /// is the same in any folder, so it is taken as written, before `arg` is
    /// joined to the folder. In PowerShell that holds only in some cases (see
    /// [`Access`]).
    pub(crate) fn place(&self, scope: Scope<'_>, arg: &Arg, shell: Shell, access: Access) -> Place {
        self.locate(scope, arg, shell, access, LocateMode::Holding)
    }

    /// Places what a search finds, as [`place`](Self::place) does (see
    /// [`FOUND`]).
    ///
    /// Here `picks` tells which names of file the search may act on. A
    /// protected file whose name it never acts on is not among what it finds
    /// (see [`milo_guards_core::Resolver::holds_protected_picked`]).
    pub(crate) fn place_picked(
        &self,
        scope: Scope<'_>,
        arg: &Arg,
        shell: Shell,
        picks: &dyn Fn(&str) -> bool,
    ) -> Place {
        self.locate(scope, arg, shell, Access::Item, LocateMode::Picked(picks))
    }

    /// Places a path something is written into, as [`place`](Self::place) does.
    ///
    /// A folder that only holds a protected path is not a write of it.
    pub(crate) fn place_into(
        &self,
        scope: Scope<'_>,
        arg: &Arg,
        shell: Shell,
        access: Access,
    ) -> Place {
        self.locate(scope, arg, shell, access, LocateMode::Into)
    }

    /// Places what acts on the name itself (`rm`, `unlink`, `mv`), as
    /// [`place`](Self::place) does.
    ///
    /// A path that ends at a link the caller named is the link, unless a
    /// trailing separator says to go through it.
    pub(crate) fn place_name(
        &self,
        scope: Scope<'_>,
        arg: &Arg,
        shell: Shell,
        access: Access,
    ) -> Place {
        let through = arg.known().is_some_and(|text| text.ends_with(['/', '\\']));
        let reading = if through {
            LocateMode::Holding
        } else {
            LocateMode::Name
        };
        self.locate(scope, arg, shell, access, reading)
    }

    /// Returns where `arg` lands, a path already joined to where the line runs.
    ///
    /// A bare device name is taken as written, as it is with no `cd` before it.
    pub(crate) fn place_joined(&self, arg: &Arg, shell: Shell, dotglob: bool) -> Place {
        self.locate(
            Scope { dir: None, dotglob },
            arg,
            shell,
            Access::Item,
            LocateMode::Holding,
        )
    }

    /// Returns where `arg` lands, read as `reading` sets.
    pub(super) fn locate(
        &self,
        scope: Scope<'_>,
        arg: &Arg,
        shell: Shell,
        access: Access,
        reading: LocateMode<'_>,
    ) -> Place {
        let place = self.locate_here(scope, arg, shell, access, reading);
        match self.machine {
            Machine::This => place,
            Machine::Another => self.counted_elsewhere(place, scope.dir, arg, shell),
        }
    }

    /// Returns where `arg` lands on the machine the resolver's paths describe.
    fn locate_here(
        &self,
        scope: Scope<'_>,
        arg: &Arg,
        shell: Shell,
        access: Access,
        reading: LocateMode<'_>,
    ) -> Place {
        let Scope { dir, dotglob } = scope;
        if matches!(arg, Arg::Null) {
            return Place::Null;
        }
        let (joined, shell) = self.read_from(dir, arg, shell);
        // On a drive the line makes, a device name is an item's name there.
        let made = dir
            .and_then(Arg::known)
            .is_some_and(|dir| self.made_drive(dir, shell).is_some());
        if let Some(device) = arg
            .known()
            .filter(|_| !made && device_in_any_folder(dir, shell, access))
            .and_then(|text| device(text, shell))
        {
            return device;
        }
        match joined.known() {
            Some(text) => {
                let (holding, picks) = match reading {
                    LocateMode::Into => (Hold::Into, None),
                    LocateMode::Holding => (Hold::Whole, None),
                    LocateMode::Picked(picks) => (Hold::Whole, Some(picks)),
                    LocateMode::Name => (Hold::Name, None),
                };
                self.place_found(text, shell, dotglob, holding, picks)
            }
            None => Place::Unknown,
        }
    }
}

impl ShellResolver {
    pub(super) fn place_of(&self, text: &str, shell: Shell, dotglob: bool, holding: Hold) -> Place {
        self.place_found(text, shell, dotglob, holding, None)
    }

    /// Places what a search finds, as [`Self::place_of`] places a path.
    ///
    /// `picks` is as for [`place_picked`](Self::place_picked).
    pub(super) fn place_found(
        &self,
        text: &str,
        shell: Shell,
        dotglob: bool,
        holding: Hold,
        picks: Option<&dyn Fn(&str) -> bool>,
    ) -> Place {
        // A folder a search or a listing passes on whole is the folder, and
        // everything it holds, a protected path among them.
        if let Some(folder) = marked_folder(text, WHOLE) {
            return match self.place_spelled(folder, shell, dotglob, holding) {
                place
                    if place.harmless()
                        || matches!(
                            place,
                            Place::Workspace { exact: true } | Place::Temp { exact: true }
                        ) =>
                {
                    self.holds_protected_of(folder, shell, dotglob)
                        .map_or(place, Place::Protected)
                }
                place => place,
            };
        }
        let place = self.place_spelled(text, shell, dotglob, holding);
        // What a search or a filtered listing finds in a folder may be any
        // entry below it, a protected one among them.
        match marked_folder(text, FOUND) {
            Some(folder) if place.harmless() => self
                .holds_protected_picked(folder, shell, dotglob, picks)
                .map_or(place, Place::Protected),
            _ => place,
        }
    }

    /// Returns where `text` lands, kept for the line.
    ///
    /// The drives the line makes are known before any path is placed. So a
    /// spelling lands at one place for the whole line. A pattern is matched
    /// against every protected and secret path, a tenth of a millisecond each
    /// time. Without the cache, PowerShell's `sc *a x;.\b;` repeated to the
    /// length limit placed `*a` thousands of times: half a second.
    pub(super) fn place_spelled(
        &self,
        text: &str,
        shell: Shell,
        dotglob: bool,
        holding: Hold,
    ) -> Place {
        let (text, shell) = self.respelled(text, shell);
        let text = &*text;
        if text.len() > LONGEST_PLACED {
            return self.place_spelled_now(text, shell, dotglob, holding);
        }
        let key = PlacedKey {
            text: text.to_string(),
            shell,
            dotglob,
            holding,
        };
        if let Some(place) = self.placed.borrow().get(&key) {
            return place.clone();
        }
        let place = self.place_spelled_now(text, shell, dotglob, holding);
        let mut placed = self.placed.borrow_mut();
        if placed.len() < MOST_PLACED {
            placed.insert(key, place.clone());
        }
        place
    }

    pub(super) fn place_spelled_now(
        &self,
        text: &str,
        shell: Shell,
        dotglob: bool,
        holding: Hold,
    ) -> Place {
        let place_core = |spelling: Spelling<'_>, flavour: Flavour| {
            self.place_held(spelling, flavour, dotglob, holding)
        };
        // A brace list (`{~,x}`, `x{,/../..}`) expands to paths its spelling
        // does not show, so it is checked before the text is taken for a
        // device.
        if brace_list(text) {
            // A link the caller named may be named with braces (`{a,b}`),
            // and a quoted word is that name: where it lands is a place too.
            if self.wild_links() && matches!(start(text, shell), PathStart::Plain) {
                let place = place_core(Spelling::Plain(text), flavour(shell));
                if !place.harmless() {
                    return place;
                }
            }
            return Place::Unknown;
        }
        if let Some(device) = device(text, shell) {
            return device;
        }
        if let Some(place) = self.made_drive(text, shell) {
            return place;
        }
        // `Microsoft.PowerShell.Core\FileSystem::C:\x`: a provider-qualified
        // path is the provider's own path.
        if shell == Shell::PowerShell {
            if let Some((qualifier, rest)) = text.split_once("::") {
                return self.provider_place(qualifier, rest, dotglob, holding);
            }
        }
        let flavour = flavour(shell);
        match start(text, shell) {
            PathStart::Plain => place_core(Spelling::Plain(text), flavour),
            PathStart::Home(rest) => place_core(Spelling::Home(rest), flavour),
            PathStart::Temp(rest) => place_core(Spelling::Home(&in_temp(rest)), flavour),
            PathStart::Provider(name, _) if REGISTRY.contains(&name.as_str()) => Place::Registry,
            // `Env:` and `Variable:` are the session's own; `Alias:` and
            // `Function:` change what a later command runs, and any other
            // provider's items are beyond the workspace.
            PathStart::Provider(name, _) => session(&name).unwrap_or(Place::Outside),
            // cmd keeps a working folder for every drive, and the line never
            // shows where each is. So `C:x` is a dynamic place, whichever drive
            // the line is on. Read from the line's own folder it may land
            // somewhere that matters (`C:..\..\.ssh`). Then that is what it is
            // judged as.
            PathStart::DriveRelative(letter, rest) if shell == Shell::Cmd => self
                .on_cwd_drive(letter, rest)
                .map(|rest| place_core(Spelling::Plain(rest), flavour))
                .filter(|place| !place.harmless())
                .unwrap_or(Place::Unknown),
            PathStart::DriveRelative(letter, rest) => match self.on_cwd_drive(letter, rest) {
                Some(rest) => place_core(Spelling::Plain(rest), flavour),
                None => Place::Outside,
            },
            // The caller's own home directory, spelled with its name (`~me`),
            // is `~`. Another user's, in a POSIX shell, is a folder of the
            // user that no spelling says, wherever the system keeps it. It is
            // read as each place it may be, and lands where the most serious
            // of them does. It is never read as a path of the workspace, as
            // the home of another user is not one.
            PathStart::Unknown => match self.own_home(text, shell) {
                Some(rest) => place_core(Spelling::Home(rest), flavour),
                None if shell == Shell::Posix => self.other_home_place(text, dotglob, holding),
                None => Place::Unknown,
            },
        }
    }

    /// Returns where core places `spelling`, read as `holding` sets.
    fn place_held(
        &self,
        spelling: Spelling<'_>,
        flavour: Flavour,
        dotglob: bool,
        holding: Hold,
    ) -> Place {
        match holding {
            Hold::Whole => self.core.place_hidden(spelling, flavour, dotglob),
            Hold::Into => self.core.place_into(spelling, flavour, dotglob),
            Hold::Name => self.core.place_name(spelling, flavour, dotglob),
        }
    }

    /// Returns the place of the PowerShell path `rest`, qualified by the provider
    /// `qualifier` (`Microsoft.PowerShell.Core\FileSystem::C:\x`).
    fn provider_place(&self, qualifier: &str, rest: &str, dotglob: bool, holding: Hold) -> Place {
        let provider = qualifier
            .rsplit('\\')
            .next()
            .unwrap_or(qualifier)
            .to_ascii_lowercase();
        match provider.as_str() {
            "filesystem" => self.place_of(rest, Shell::PowerShell, dotglob, holding),
            "registry" => Place::Registry,
            other => session(other).unwrap_or(Place::Outside),
        }
    }

    /// Returns the place of another user's home in a POSIX shell (`~alice/x`).
    ///
    /// It is the most serious of the places the system may keep it. It is
    /// `Unknown` for a word that names none.
    fn other_home_place(&self, text: &str, dotglob: bool, holding: Hold) -> Place {
        let homes_flavour = if self.windows_machine() {
            Flavour::Windows
        } else {
            Flavour::Posix
        };
        user_homes(text, homes_flavour).map_or(Place::Unknown, |homes| {
            milo_guards_core::Resolver::most_serious_beyond(homes.iter().map(|home| {
                self.place_held(Spelling::Plain(home), homes_flavour, dotglob, holding)
            }))
        })
    }
}
