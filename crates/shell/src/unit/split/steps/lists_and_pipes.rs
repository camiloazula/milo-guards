//! The walk of lists and pipes.
//!
//! It covers where a list starts and ends, what `&&`, `||` and `;` carry, and
//! what a line that exits leaves behind.

use crate::unit::split::{Exit, Link, List, Split};

impl Split {
    /// Begins a list of commands joined by `&&` or `||`; [`Self::list_end`] ends
    /// it.
    ///
    /// When `Lists::list_head` said it is the left side of the list being read,
    /// it is part of that one's chain.
    pub(crate) fn list_start(&mut self) -> List {
        let outer = if std::mem::take(&mut self.lists.joins) {
            None
        } else {
            Some(std::mem::take(&mut self.lists.chain))
        };
        List {
            moves: self.cds.in_shell,
            places: self.locations.places(),
            outer,
        }
    }

    /// Ends `list`.
    ///
    /// The line may now be in any folder the list may have stopped in (see
    /// [`Chain::stops`]). This does not hold when the list is the left side of
    /// another, which says so when it ends.
    pub(crate) fn list_end(&mut self, list: List) {
        if let Some(outer) = list.outer {
            self.add_stops();
            self.lists.chain = outer;
        }
    }

    /// Notes an `||` in `list`.
    ///
    /// Its right side runs only when the left failed. So a `cd` on the left
    /// may not have moved the line. The line may be where the list began, or
    /// in any folder the list may have stopped in. A plain `cd` just before
    /// the `||` that failed is when the right side runs (see
    /// [`Locations::stayed`]).
    pub(crate) fn list_or(&mut self, list: &List) {
        self.locations.last_cd_stayed.clear();
        self.lists.chain.or = true;
        if self.cds.in_shell != list.moves {
            self.locations.maybe_moved = true;
            self.lists.chain.stops.extend(list.places.iter().cloned());
        }
        self.add_stops();
    }

    /// Notes where the line is when the right side of the `||` ends the shell.
    ///
    /// An example is `cd s || exit`. The rest of the line runs only when the
    /// left side did not fail. So these ran:
    /// - a plain `cd` that ends the left side. None of the folders it may
    ///   have stayed in count (see [`Locations::stayed`]).
    /// - every right side of `&&` in it. None of the folders it may have
    ///   stopped in count (see [`Chain`]).
    ///
    /// The note is made before [`Self::list_or`] says the left side may have
    /// failed, which only the right side reads. [`Self::exited`] puts it
    /// back when that side ends.
    pub(crate) fn exits_after(&self) -> Exit {
        let mut stayed = self.locations.stayed.clone();
        stayed.retain(|folder| !self.locations.last_cd_stayed.contains(folder));
        Exit {
            dir: self.locations.dir.clone(),
            dir_code: self.locations.dir_holds_code,
            drive: self.cmd.current,
            drive_guess: self.cmd.guess,
            maybe_moved: self.locations.maybe_moved,
            elsewhere: self.locations.elsewhere.clone(),
            stayed,
        }
    }

    /// Puts the line back after the right side of `||` ended the shell.
    ///
    /// That right side has been read. The line goes back where
    /// [`Self::exits_after`] noted it, for what comes after. The `cd`s read
    /// since still count as read (see [`Cds::in_shell`]). That only makes a
    /// later action less certain of where it runs.
    pub(crate) fn exited(&mut self, exit: Exit) {
        self.locations.dir = exit.dir;
        self.locations.dir_holds_code = exit.dir_code;
        self.cmd.current = exit.drive;
        self.cmd.guess = exit.drive_guess;
        self.locations.maybe_moved = exit.maybe_moved;
        self.locations.elsewhere = exit.elsewhere;
        self.locations.stayed = exit.stayed;
        self.locations.last_cd_stayed.clear();
        self.lists.chain.stops.clear();
        self.lists.chain.stayed.clear();
    }

    /// Begins a right side of `&&` or `||` in a list.
    ///
    /// The method [`Self::link_end`] ends it. It may not run, so it is a
    /// branch. After `&&` it runs only when the left side did. A plain `cd`
    /// may end the left side and fail. The folders it stayed in are then left
    /// for after the list (see [`Chain::stayed`]).
    pub(crate) fn link_start(&mut self) -> Link {
        let held = std::mem::take(&mut self.locations.last_cd_stayed);
        let after_cd = !held.is_empty();
        if after_cd {
            self.locations
                .stayed
                .retain(|folder| !held.contains(folder));
            self.lists.chain.stayed.extend(held);
        }
        self.depth.branches += 1;
        self.depth.links += 1;
        Link {
            moves: self.cds.in_shell,
            places: self.locations.places(),
            after_cd,
        }
    }

    /// Ends `link`, a right side of `list`.
    ///
    /// When it moved the line, it may not have run. So the list may have
    /// stopped where the line was before it. It may also have stopped where
    /// the list began, if the left side did not move it.
    ///
    /// After a plain `cd` that may have failed, this side does not run only
    /// when that `cd` failed. That leaves the line where it stayed
    /// ([`Chain::stayed`]), not where the `cd` went: `cd a && cd ..` ends
    /// where it began.
    ///
    /// A command later in the list runs only when this side did. So these
    /// folders are left for after the list (see [`Chain::stops`]). A chain
    /// of `n` `cd`s leaves the line in at most `n + 1` folders.
    pub(crate) fn link_end(&mut self, list: &List, link: Link) {
        self.depth.branches -= 1;
        self.depth.links -= 1;
        if self.cds.in_shell != link.moves {
            self.locations.maybe_moved = true;
            if !link.after_cd {
                self.lists.chain.stops.extend(link.places);
            }
            self.lists.chain.stops.extend(list.places.iter().cloned());
            if self.lists.chain.or {
                self.add_stops();
            }
        }
    }

    /// Says the line may be in any folder the current list may have stopped in.
    ///
    /// See [`Chain::stops`].
    fn add_stops(&mut self) {
        let stops = std::mem::take(&mut self.lists.chain.stops);
        if !stops.is_empty() {
            let mut folders = std::mem::take(&mut self.locations.elsewhere);
            folders.extend(stops);
            self.locations.set_elsewhere(folders);
        }
        let stayed = std::mem::take(&mut self.lists.chain.stayed);
        if !stayed.is_empty() {
            let mut folders = std::mem::take(&mut self.locations.stayed);
            folders.extend(stayed);
            self.set_stayed(folders);
        }
    }
}
