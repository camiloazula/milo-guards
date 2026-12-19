//! Where a path lands: its readings, cuts and landings, and the place each one is.

use std::borrow::Cow;

use super::device::through_fd;
use super::device::{device, parts};
use super::land::Landed;
use super::matching::{climbing, pattern_matches};
use super::mount::{MountPicked, Pattern};
use super::severity::Severity;
use super::startup::{runs_on_its_own, STARTUP_WORDS};
use super::windows::{
    disk_share, known_when_run, share_disk, share_drive, share_of, without_stream,
};
use super::{
    respell, Cut, Dots, Flavour, Follow, Holding, Loc, Resolver, Root, Spelling, Touch, Writes,
};
use crate::spelling::glob::Dotglob;
use crate::spelling::glob::{self, WILDCARDS};
use crate::{Place, Sensitivity, TopKind};
use std::collections::HashSet;

/// How a pattern's parts are matched.
///
/// It holds the system's rules for names, and whether a leading dot is picked.
#[derive(Clone, Copy)]
pub(super) struct NameRules {
    pub(super) flavour: Flavour,
    pub(super) dotglob: Dotglob,
}

/// Where a path lands, and the startup file a write there plants, if any.
#[derive(Debug, Clone)]
pub(super) struct Placed {
    /// Where the path lands.
    pub(super) place: Place,
    /// The words of a file a tool runs on its own (`.envrc`).
    ///
    /// They are set only when a write lands on such a file in the workspace,
    /// so only with [`Place::Inside`]. Otherwise they are `None`.
    pub(super) startup_words: Option<Cow<'static, str>>,
}

impl Placed {
    /// Returns a place with no startup file.
    fn bare(place: Place) -> Self {
        Self {
            place,
            startup_words: None,
        }
    }
}

/// Returns the device a plain path names as spelled, `..` applied past
/// `/dev/fd`.
///
/// As spelled, a path past `/dev/fd` is the device its parts name once `..`
/// is applied: `/dev/fd/../null` is `/dev/null`.
fn spelled_device(text: &str, flavour: Flavour) -> Option<Place> {
    if let Some(device) = device(text, flavour) {
        return Some(device);
    }
    if flavour == Flavour::Posix && through_fd(text) {
        let spelled = format!("/{}", parts(text, flavour).join("/"));
        if let Some(device) = device(&spelled, flavour) {
            return Some(device);
        }
    }
    None
}

/// Returns `kept` with each `..` before the part at `at` applied to the text.
///
/// The parts from `at` on stay as they are.
fn dots_applied_before(kept: &Loc, at: usize) -> Loc {
    let mut raw = Loc::of_root(kept.root.clone());
    for part in &kept.parts[..at] {
        if part == ".." {
            raw.parts.pop();
        } else {
            raw.parts.push(part.clone());
        }
    }
    raw.parts.extend(kept.parts[at..].iter().cloned());
    raw
}

impl Resolver {
    /// Returns where `path` lands.
    ///
    /// It never answers [`Place::Registry`]: a path this spelled out is a file
    /// path. The guard that reads the syntax around it says when it is not. It
    /// answers [`Place::Unknown`] only for a Windows spelling that does not say
    /// which name it is. Such a spelling has a `:` in a part before the last,
    /// or a part before the last that ends in a space. A stream
    /// (`x.txt:stream`, `.git::$INDEX_ALLOCATION`) lands where its path does.
    #[must_use]
    pub fn place(&self, path: Spelling<'_>, flavour: Flavour) -> Place {
        self.place_dotglob(path, flavour, Dotglob::Off)
    }

    /// Places `path` as [`place`](Self::place) does, with the leading-dot rule given.
    ///
    /// A pattern matches hidden names when `dotglob` is [`Dotglob::On`].
    fn place_dotglob(&self, path: Spelling<'_>, flavour: Flavour, dotglob: Dotglob) -> Place {
        self.place_as(path, flavour, dotglob, Holding::Judged, Writes::No)
            .place
    }

    /// Places `path` as [`place`](Self::place) does, with a pattern that may match hidden names.
    ///
    /// It does when `hidden` is set.
    ///
    /// The flag `hidden` is the dotglob setting. It is set when the shell has
    /// `dotglob` (or `globdots`, or `GLOBIGNORE`) on. Then a wildcard matches
    /// a leading dot, as it does on the `Windows` flavour. It changes nothing on `Windows`, whose
    /// wildcards always do, and nothing for a path without a wildcard.
    #[must_use]
    pub fn place_hidden(&self, path: Spelling<'_>, flavour: Flavour, hidden: bool) -> Place {
        self.place_dotglob(path, flavour, Dotglob::from(hidden))
    }

    /// Places `path` as [`place_hidden`](Self::place_hidden) does, for a path written *into*.
    ///
    /// Examples are a copy's destination and a redirect's target.
    ///
    /// A folder that merely holds a protected path is not a write of that
    /// path. So it is not `Protected` here, where `place_hidden` answers
    /// `Protected` for it.
    ///
    /// A file a tool runs on its own (see [`startup`](Self::startup)) is
    /// `Sensitive` with [`Sensitivity::Startup`]: writing it plants code. So
    /// a path that only a write reaches says so. A delete or a read, which
    /// use [`place`](Self::place), do not. Everything else is the same.
    ///
    /// `hidden` is the dotglob setting, as for [`place_hidden`](Self::place_hidden).
    #[must_use]
    pub fn place_into(&self, path: Spelling<'_>, flavour: Flavour, hidden: bool) -> Place {
        let dotglob = Dotglob::from(hidden);
        match self.place_as(path, flavour, dotglob, Holding::Ignored, Writes::To) {
            Placed {
                place: Place::Inside,
                startup_words: Some(words),
            } => Place::Sensitive(words, Sensitivity::Startup),
            Placed { place, .. } => place,
        }
    }

    /// Places `path` as [`place_hidden`](Self::place_hidden) does, for an act on a name itself.
    ///
    /// Such acts are a delete, a rename and `unlink`.
    ///
    /// A path that ends at a link the caller named is the link, not what it
    /// points to. A pattern reads the links it can pick as names. Without a
    /// link named it is `place_hidden`.
    // Not API: a question the guards ask of the links, which may change in
    // any release.
    #[doc(hidden)]
    #[must_use]
    pub fn place_name(&self, path: Spelling<'_>, flavour: Flavour, hidden: bool) -> Place {
        let dotglob = Dotglob::from(hidden);
        self.place_following(
            path,
            flavour,
            dotglob,
            Touch {
                holding: Holding::Judged,
                writes: Writes::No,
                follow: Follow::Link,
            },
        )
        .place
    }

    /// Returns the words of the startup file that a write to `path` writes, if
    /// any.
    ///
    /// A startup file is a file a tool runs on its own.
    ///
    /// Such a file is in a workspace folder, at any depth:
    /// `.vscode/tasks.json`, `.envrc`, `.husky/pre-commit`,
    /// `.github/workflows/ci.yml`... The list is `STARTUP`. A pattern that
    /// can pick one is one too.
    ///
    /// It is `None` for any other path. It is `None` too for one that is
    /// already something else: the repository's history, a protected path, a
    /// key, beyond the workspace. What those are is their own place's to say.
    /// Names compare as the sensitive places do: without case on every host,
    /// by Windows short name on Windows. Reading one is the agent's everyday
    /// work and is not judged here.
    ///
    /// `hidden` is the dotglob setting, as for [`place_hidden`](Self::place_hidden).
    #[must_use]
    pub fn startup(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<Cow<'static, str>> {
        let dotglob = Dotglob::from(hidden);
        self.place_as(path, flavour, dotglob, Holding::Judged, Writes::To)
            .startup_words
    }

    /// Says what [`startup`](Self::startup) says, for a write that can replace anything below `path`.
    ///
    /// An example is a recursive copy.
    ///
    /// A folder that holds one counts too, when the path itself ends in the
    /// first names of a place on the list. So `.github` holds
    /// `.github/workflows`, and `.vscode` holds `.vscode/tasks.json`. A
    /// workspace folder or any other folder holds some below it that a name
    /// cannot tell, so it does not count.
    ///
    /// `hidden` is the dotglob setting, as for [`place_hidden`](Self::place_hidden).
    #[must_use]
    pub fn startup_below(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        hidden: bool,
    ) -> Option<Cow<'static, str>> {
        let dotglob = Dotglob::from(hidden);
        self.place_as(path, flavour, dotglob, Holding::Judged, Writes::Below)
            .startup_words
    }
    /// Returns where `path` lands, and the words of the startup file a write
    /// there is.
    ///
    /// `holding` says whether a harmless folder that holds a protected path is
    /// judged as that path. `writes` says whether the path is written. Then the
    /// words of a file a tool runs on its own come with the place, when it is
    /// the workspace's own. They come for every reading, if any gives them: the
    /// most serious place wins, and only an `Inside` one has them.
    ///
    /// A POSIX pattern with a part that can match `..` (`.*`, `.?`, `.[.]`) is
    /// judged as every way that part can be read. The part may be `.` and `..`
    /// as well as a name. The most serious place wins. An old shell (bash 3.2,
    /// dash) expands `.*/.*/.ssh/id_rsa` to `../../.ssh/id_rsa`. The guard
    /// cannot know which shell runs the line.
    pub(super) fn place_as(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        dotglob: Dotglob,
        holding: Holding,
        writes: Writes,
    ) -> Placed {
        let touch = Touch {
            holding,
            writes,
            follow: Follow::Through,
        };
        self.place_following(path, flavour, dotglob, touch)
    }

    /// Places `path` as [`place_as`](Self::place_as) does, with `follow` for a path that ends at a link.
    ///
    /// The value `follow` says whether such a path is read through the link (a
    /// read, a write) or is the link itself (a delete, a move).
    pub(super) fn place_following(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        dotglob: Dotglob,
        touch: Touch,
    ) -> Placed {
        let mut readings = self.readings(path, flavour, dotglob, touch).into_iter();
        let mut best = readings
            .next()
            .unwrap_or_else(|| Placed::bare(Place::Unknown));
        let mut words = best.startup_words.take();
        // With a mount named, a disk's root that a reading reaches through it
        // says more than another top-level folder of the same weight. So
        // `/mnt/*` picks the drives, and `/mnt/c/d` with `/mnt/c` a mount too
        // is `D:`.
        let drive = Place::Top(TopKind::DiskRoot);
        for reading in readings {
            let Placed {
                place,
                startup_words,
            } = reading;
            words = words.or(startup_words);
            if Severity::of(&place) > Severity::of(&best.place)
                || (self.landing
                    && place == drive
                    && Severity::of(&place) == Severity::of(&best.place))
            {
                best.place = place;
            }
        }
        let words = words.filter(|_| best.place == Place::Inside);
        Placed {
            place: best.place,
            startup_words: words,
        }
    }

    /// Returns every place a path can land.
    ///
    /// The first is where it is read as written. Then come the places each
    /// other reading of a POSIX pattern part that can match `..` puts it (see
    /// `place_as`). Some guards ask a different question of the places than
    /// `place` does. The shell guard asks whether a folder read all the way
    /// down holds a secret. Such a guard asks it of each place, so none keeps
    /// its own reading of a pattern.
    ///
    /// `hidden` is the dotglob setting, as for [`place_hidden`](Self::place_hidden).
    #[must_use]
    pub fn places(&self, path: Spelling<'_>, flavour: Flavour, hidden: bool) -> Vec<Place> {
        let dotglob = Dotglob::from(hidden);
        self.readings(
            path,
            flavour,
            dotglob,
            Touch {
                holding: Holding::Judged,
                writes: Writes::No,
                follow: Follow::Through,
            },
        )
        .into_iter()
        .map(|placed| placed.place)
        .collect()
    }

    pub(super) fn readings(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        dotglob: Dotglob,
        touch: Touch,
    ) -> Vec<Placed> {
        let mut places = Vec::new();
        self.place_one(path, flavour, dotglob, touch, &mut places);
        for variant in climbing(path.text(), flavour) {
            self.place_one(
                respell(path, &variant),
                flavour,
                dotglob,
                touch,
                &mut places,
            );
        }
        // A path that goes on past `/dev/fd` lands where only the system
        // knows (see `through_fd`): as spelled, and as unknown.
        if flavour == Flavour::Posix && matches!(path, Spelling::Plain(text) if through_fd(text)) {
            places.push(Placed::bare(Place::Unknown));
        }
        // An administrative share is a disk, which may be this machine's (see
        // `share_drive`). It is also a share as spelled, which is outside. The
        // more serious wins. A share of the caller's own is read as spelled
        // (see `on_callers_share`). It is read as the disk too, unless that is
        // a path of the workspace: the caller's own place, whatever the disk.
        if let Spelling::Plain(text) = path {
            if flavour == Flavour::Windows && disk_share(text) {
                let own = share_of(text).is_some_and(|(share, _)| self.on_callers_share(&share));
                if !own {
                    places.push(Placed::bare(Place::Outside));
                }
                let held = own
                    && places.iter().any(|placed| {
                        matches!(placed.place, Place::Inside | Place::Workspace { .. })
                    });
                // A `C$` share not the caller's own is already the disk.
                let spelled_as_disk =
                    !own && share_of(text).is_some_and(|(s, _)| share_drive(&s).is_some());
                if let Some(disk) = share_disk(text).filter(|_| !held && !spelled_as_disk) {
                    self.place_one(Spelling::Plain(&disk), flavour, dotglob, touch, &mut places);
                }
            }
        }
        places
    }

    /// Adds to `places` where one spelling of a path lands, so the most serious
    /// wins.
    ///
    /// It lands where it is read as written. A pattern whose parts can pick
    /// a drive in a mount also lands where each such drive lands, with the
    /// rest of the pattern (see `mount`).
    pub(super) fn place_one(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        dotglob: Dotglob,
        touch: Touch,
        places: &mut Vec<Placed>,
    ) {
        if let Spelling::Plain(text) = path {
            if let Some(device) = spelled_device(text, flavour) {
                places.push(Placed::bare(device));
                return;
            }
        }
        // A long path (`\\?\C:\x`) is the plain path it names.
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        // A stream of a file is that file, and one of a folder is in it.
        let streamless = without_stream(path, flavour);
        let path = streamless
            .as_deref()
            .map_or(path, |text| respell(path, text));
        let text = path.text();
        if self.elsewhere(path, flavour) || known_when_run(path, flavour) {
            places.push(Placed::bare(Place::Unknown));
            return;
        }
        let named = self.named_literally(path, flavour);
        for cut in self.cuts(path, text, flavour) {
            let Some(cut) = cut else {
                // Through more links than any system follows, through a link
                // that cannot be read or placed, or past the budget: the path
                // is dynamic.
                places.push(Placed::bare(Place::Unknown));
                continue;
            };
            // What acts on the name itself (a delete, a move) acts on the
            // link a path ends at, not on what it points to.
            let unfollowed = touch.follow == Follow::Link && cut.itself.is_some();
            if !unfollowed {
                let found = self.place_cut(
                    &cut,
                    named.as_ref(),
                    text,
                    NameRules { flavour, dotglob },
                    touch,
                );
                // A name a link lends counts only for what it means by name:
                // a key, a protected path, a file that runs on its own.
                // Where the name is otherwise (beyond the workspace, a system
                // folder, a share) is not where the file is.
                if !cut.lent || meant_by_name(&found) {
                    places.push(found);
                }
            }
            // A path that ends at a link is also the link itself, which a
            // delete or a rename acts on: the more serious of the two wins.
            if let Some(itself) = &cut.itself {
                places.push(self.place_link(itself, text, NameRules { flavour, dotglob }, touch));
            }
            // A pattern a program expands for what acts on the names reads
            // the links it meets as names: only a drive in a mount is read
            // through.
            let picked = if touch.follow == Follow::Through {
                self.picked(path, &cut, flavour, dotglob)
            } else {
                self.picked_drives(path, &cut, flavour, dotglob)
            };
            self.place_picked(picked, NameRules { flavour, dotglob }, touch, places);
        }
    }

    /// Returns the place of the link `itself` a path ends at.
    ///
    /// A delete or a rename acts on that link.
    fn place_link(&self, itself: &Loc, text: &str, rules: NameRules, touch: Touch) -> Placed {
        let link = Cut {
            loc: itself.clone(),
            tail: None,
            moved: false,
            itself: None,
            lent: false,
        };
        self.place_cut(&link, None, text, rules, touch)
    }

    /// Adds a place to `places` for each reading in `picked`.
    ///
    /// Each reading is a folder that the pattern's parts picked, with the rest
    /// of the pattern below it. Its place is where that lands. A reading that
    /// is not known is an unknown place.
    fn place_picked(
        &self,
        picked: Vec<MountPicked>,
        rules: NameRules,
        touch: Touch,
        places: &mut Vec<Placed>,
    ) {
        for reading in picked {
            let Some((loc, tail)) = reading else {
                places.push(Placed::bare(Place::Unknown));
                continue;
            };
            let text = tail.as_ref().map(|tail| tail.join("/")).unwrap_or_default();
            let cut = Cut {
                loc,
                tail,
                moved: true,
                itself: None,
                lent: false,
            };
            places.push(self.place_cut(&cut, None, &text, rules, touch));
        }
    }

    /// Returns where a path cut at `cut` lands.
    ///
    /// `named` is the secret the caller named that the spelling it was cut
    /// from names, read literally. It is `None` for a reading through a drive
    /// a pattern picks. `text` is its text: the pattern's, for its shape.
    pub(super) fn place_cut(
        &self,
        cut: &Cut,
        named: Option<&Cow<'static, str>>,
        text: &str,
        matching: NameRules,
        touch: Touch,
    ) -> Placed {
        let NameRules { flavour, dotglob } = matching;
        let (loc, tail) = (&cut.loc, cut.tail.as_deref());
        // Where a link lands may be a device: `/dev/null` through a link
        // is the null device.
        if cut.moved && tail.is_none() && matches!(loc.root, Root::Unix) {
            if let Some(device) = device(&loc.render(), Flavour::Posix) {
                return Placed::bare(device);
            }
        }
        let pattern = tail.is_some();
        // A pattern is judged by the folder before its first wildcard part,
        // and what it can pick is read from its parts below.
        let holding = if pattern {
            Holding::Ignored
        } else {
            touch.holding
        };
        let place = self.judge(loc, flavour, holding);
        let place = if pattern {
            let place = Self::pattern_place(place, text, tail, flavour, dotglob);
            let stripped = loc.stripped();
            let strip = stripped.as_ref().unwrap_or(loc);
            match self.picks_protected(strip, tail, matching, &place, touch.holding) {
                Some(words) => Place::Protected(words),
                // A pattern that spells out a secret the caller named (`rm
                // 'app/[id]/secret.json'`) is that secret. A shell hands it
                // on as written when it matches nothing. A quoted word is
                // that name.
                None => named.map_or(place, |words| {
                    Place::Sensitive(words.clone(), Sensitivity::Secret)
                }),
            }
        } else {
            place
        };
        // Only the workspace's own paths: what is beyond it is risky already.
        let startup = (touch.writes != Writes::No && place == Place::Inside)
            .then(|| runs_on_its_own(loc, tail, flavour, dotglob, touch.writes))
            .and_then(|runs| runs.then_some(Cow::Borrowed(STARTUP_WORDS)));
        Placed {
            place,
            startup_words: startup,
        }
    }

    /// Returns where a path cut at its first wildcard part lands, for each
    /// place.
    ///
    /// See [`landings`](Self::landings).
    ///
    /// A cut is the location before that part, or the whole path when there
    /// is none. For a pattern it also holds the text of each part from there
    /// on. `None` among them is a landing past the budget.
    ///
    /// Each part holding a wildcard stands for one entry. So a `..` after it
    /// (`src/*/../../x`) still climbs. What a pattern matches lies in the
    /// folder before its first wildcard part that no `..` cancels.
    pub(super) fn cuts(
        &self,
        path: Spelling<'_>,
        text: &str,
        flavour: Flavour,
    ) -> Vec<Option<Cut>> {
        let marked = mark_wildcards(text, flavour);
        let wildcards: Vec<&str> = text
            .split(flavour.separators())
            .filter(|part| part.contains(WILDCARDS))
            .collect();
        let mut cuts = Cuts::default();
        let spelled = path.with(marked.as_deref().unwrap_or(text));
        // Once a link's name holds a wildcard character, a pattern is also
        // the path its text spells.
        let literal =
            marked.is_some() && self.links.as_ref().is_some_and(|links| links.tree().wild());
        for (landings, read) in [(self.landings(spelled, flavour), Wildcards::Marked)]
            .into_iter()
            .chain(literal.then(|| (self.landings(path, flavour), Wildcards::Literal)))
        {
            for landed in landings {
                match landed {
                    Some(landed) => cuts.add_landed(landed, &wildcards, read),
                    None => cuts.push(None),
                }
            }
        }
        cuts.cuts
    }

    /// Returns every place `path` lands, each a landing.
    ///
    /// The guard does not know which program reads the path, so each of
    /// these is a place it may land:
    ///
    /// - The path with its `..` applied, and each drive in a mount read as
    ///   the drive (see `mount`).
    /// - For a relative POSIX path on Windows, the path walked from each
    ///   drive mount's folder above the drive. Git Bash's `..` from `C:\` is
    ///   `/`, where a Windows program's is `C:\`.
    /// - With a link named (see `land`), the path walked part by part. A
    ///   `..` after a link climbs from where it points, as a system opens a
    ///   path and a shell's `cd -P` goes.
    /// - With a link named, the path walked with its `..` applied to the text
    ///   first, as Windows applies them and a shell's `cd` goes.
    /// - With a link named, for each `..` after the first link, the path with
    ///   the `..` before it applied to the text and the rest walked. This is a
    ///   shell that went by the text with `cd`, then opened a path from there.
    ///
    /// Without a mount or a link named, it is only the path as spelled, its
    /// `..` applied. `None` among them is a landing that cannot be finished.
    pub(super) fn landings(&self, path: Spelling<'_>, flavour: Flavour) -> Vec<Option<Landed>> {
        let spelled = self.locate_dots(path, flavour, Dots::Applied);
        if !self.landing {
            return vec![Some(Landed::plain(spelled))];
        }
        let mapping = self.mapping(path, flavour);
        let relative =
            matches!(path, Spelling::Plain(text) if !text.starts_with(flavour.separators()));
        let git_bash = self.cwd.windows() && flavour == Flavour::Posix && relative;
        let Some(links) = self.links.as_ref().map(|links| links.tree()) else {
            return self.landings_without_links(path, flavour, spelled, mapping, git_bash);
        };
        let kept = self.locate_dots(path, flavour, Dots::Kept);
        let walked = links.land(
            &self.tree,
            kept.clone(),
            mapping.clone(),
            None,
            &self.budget,
        );
        let first = walked.as_ref().and_then(|landed| landed.first_hop);
        // Where one mount's folder is below another's, the walk through the
        // mounts alone reads each (see `mount`): a path no link is on lands
        // there too.
        let overlapping: Vec<Option<Landed>> = if self.tree.any() {
            self.tree
                .lands(spelled.clone(), mapping.clone(), None, &self.budget)
                .into_iter()
                .skip(1)
                .map(|landed| landed.map(Landed::plain))
                .collect()
        } else {
            Vec::new()
        };
        let mut landings = vec![
            walked,
            links.land(&self.tree, spelled, mapping.clone(), None, &self.budget),
        ];
        landings.extend(overlapping);
        if let Some(first) = first {
            for (at, part) in kept.parts.iter().enumerate().skip(first) {
                if part != ".." {
                    continue;
                }
                let raw = dots_applied_before(&kept, at);
                landings.push(links.land(&self.tree, raw, mapping.clone(), None, &self.budget));
            }
        }
        if git_bash {
            for folder in &self.mounts {
                landings.push(links.land(
                    &self.tree,
                    kept.clone(),
                    None,
                    Some((folder.clone(), self.cwd.root.clone())),
                    &self.budget,
                ));
            }
        }
        landings
    }

    /// Returns every place `path` lands when no link is named.
    ///
    /// It lands through the mounts alone, and for Git Bash from each drive
    /// mount's folder.
    fn landings_without_links(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        spelled: Loc,
        mapping: Option<Root>,
        git_bash: bool,
    ) -> Vec<Option<Landed>> {
        let mut landings: Vec<Option<Landed>> = self
            .tree
            .lands(spelled, mapping, None, &self.budget)
            .into_iter()
            .map(|landed| landed.map(Landed::plain))
            .collect();
        if git_bash {
            for folder in &self.mounts {
                landings.extend(
                    self.tree
                        .lands(
                            self.locate_dots(path, flavour, Dots::Kept),
                            None,
                            Some((folder.clone(), self.cwd.root.clone())),
                            &self.budget,
                        )
                        .into_iter()
                        .map(|landed| landed.map(Landed::plain)),
                );
            }
        }
        landings
    }

    /// Returns every location `path` names, each made absolute and landed.
    ///
    /// See [`landings`](Self::landings). Each comes with each name it has on
    /// the way, each name a link lends it, and the link it ends at. A `None`
    /// among them is a landing that cannot be finished.
    pub(super) fn locations(&self, path: Spelling<'_>, flavour: Flavour) -> Vec<Option<Loc>> {
        let mut locations = Vec::new();
        for landed in self.landings(path, flavour) {
            let Some(landed) = landed else {
                locations.push(None);
                continue;
            };
            locations.push(Some(landed.loc.firm()));
            locations.extend(landed.names.into_iter().map(|name| Some(name.firm())));
            locations.extend(landed.lent.into_iter().map(|name| Some(name.firm())));
            locations.extend(landed.itself.map(|itself| Some(itself.firm())));
        }
        locations
    }

    /// Returns the readings of a pattern cut at `cut` that can pick a mounted
    /// drive.
    ///
    /// The drive is below the folder the pattern starts in (see `mount`).
    ///
    /// Each is where the drive lands, with what is left of the pattern
    /// there. `None` is one past the budget. It is empty for a path that is
    /// no pattern, and when no mount is named.
    ///
    /// It is [`picked`](Self::picked), of the drives in a mount alone. A link
    /// a pattern can pick is read as a name.
    pub(super) fn picked_drives(
        &self,
        path: Spelling<'_>,
        cut: &Cut,
        flavour: Flavour,
        dotglob: Dotglob,
    ) -> Vec<MountPicked> {
        let Some(tail) = cut.tail.as_deref().filter(|_| self.landing) else {
            return Vec::new();
        };
        let dotglob = dotglob.on(flavour);
        let matches = |part: &str, name: &str, windows: bool| {
            pattern_matches(part, name, flavour, dotglob, windows)
        };
        let mapping = self.mapping(path, flavour);
        let pattern = Pattern {
            folder: &cut.loc,
            tail,
            mapping: mapping.as_ref(),
            letters: &self.letters,
        };
        self.tree.picked(&pattern, &matches, &self.budget)
    }

    pub(super) fn picked(
        &self,
        path: Spelling<'_>,
        cut: &Cut,
        flavour: Flavour,
        dotglob: Dotglob,
    ) -> Vec<MountPicked> {
        let Some(tail) = cut.tail.as_deref().filter(|_| self.landing) else {
            return Vec::new();
        };
        let dotglob = dotglob.on(flavour);
        let matches = |part: &str, name: &str, windows: bool| {
            pattern_matches(part, name, flavour, dotglob, windows)
        };
        let mapping = self.mapping(path, flavour);
        let pattern = Pattern {
            folder: &cut.loc,
            tail,
            mapping: mapping.as_ref(),
            letters: &self.letters,
        };
        match &self.links {
            Some(links) => links
                .tree()
                .picked(&self.tree, &pattern, &matches, &self.budget),
            None => self.tree.picked(&pattern, &matches, &self.budget),
        }
    }
}

/// What a wildcard part becomes while a path is resolved.
///
/// It is followed by its number among the wildcard parts. No real file name
/// holds a NUL.
pub(super) const WILDCARD: &str = "\u{0}*";

/// Returns `text` with each wildcard part replaced by [`WILDCARD`] and its number.
///
/// It is `None` when the text holds no wildcard.
pub(super) fn mark_wildcards(text: &str, flavour: Flavour) -> Option<String> {
    if !glob::has_wildcard(text) {
        return None;
    }
    let mut count = 0;
    Some(
        text.split(flavour.separators())
            .map(|part| {
                if part.contains(WILDCARDS) {
                    count += 1;
                    format!("{WILDCARD}{}", count - 1)
                } else {
                    part.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// Whether a place a link lends a path means something by its name alone.
///
/// The place is `found`. It counts when it is a key or another sensitive
/// place, a protected path, or a file a tool runs on its own.
pub(super) fn meant_by_name(found: &Placed) -> bool {
    matches!(found.place, Place::Sensitive(..) | Place::Protected(_))
        || found.startup_words.is_some()
}

/// The cuts [`Resolver::cuts`] gathers, each once.
#[derive(Default)]
struct Cuts {
    /// The cuts, `None` for a landing past the budget.
    cuts: Vec<Option<Cut>>,
    /// The cuts kept so far.
    seen: HashSet<CutKey>,
}

impl Cuts {
    /// Keeps `cut` unless it is kept already; keep one `None` at most.
    fn push(&mut self, cut: Option<Cut>) {
        match cut {
            Some(cut) => {
                let key = CutKey {
                    loc: cut.loc.key(),
                    tail: cut.tail.clone(),
                    lent: cut.lent,
                };
                if self.seen.insert(key) {
                    self.cuts.push(Some(cut));
                }
            }
            None => {
                if !self.cuts.iter().any(Option::is_none) {
                    self.cuts.push(None);
                }
            }
        }
    }

    /// Keeps the cuts of one landing, and of each name links give or lend it.
    ///
    /// The cuts are where it lands, each name of it a link gives, and each name
    /// a link lends it.
    fn add_landed(&mut self, landed: Landed, wildcards: &[&str], read: Wildcards) {
        let mut first = cut_of(landed.loc, wildcards, read);
        first.moved = landed.hopped;
        if first.tail.is_none() {
            first.itself = landed.itself;
        }
        self.push(Some(first));
        for name in landed.names {
            let mut cut = cut_of(name, wildcards, read);
            cut.moved = true;
            self.push(Some(cut));
        }
        for name in landed.lent {
            let mut cut = cut_of(name, wildcards, read);
            cut.moved = true;
            cut.lent = true;
            self.push(Some(cut));
        }
    }
}

/// What makes two cuts the same, for [`Resolver::cuts`] to keep one.
#[derive(PartialEq, Eq, Hash)]
struct CutKey {
    /// Where the path lands, up to its first wildcard part.
    loc: String,
    /// The text of each part from the first wildcard part on.
    tail: Option<Vec<String>>,
    /// Whether it is a name a link lends the place.
    lent: bool,
}

/// How [`cut_of`] reads the parts of a path.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Wildcards {
    /// Each part [`mark_wildcards`] marked is a wildcard part.
    Marked,
    /// The path is its text: no part is a wildcard part.
    Literal,
}

/// Cuts `loc` at its first wildcard part (see [`Resolver::cuts`]).
///
/// Each part [`mark_wildcards`] marked is one, when they are read so. The
/// argument `wildcards` gives its text back.
pub(super) fn cut_of(mut loc: Loc, wildcards: &[&str], read: Wildcards) -> Cut {
    let first = (read == Wildcards::Marked)
        .then(|| loc.parts.iter().position(|part| part.starts_with(WILDCARD)))
        .flatten();
    let tail = first.map(|at| {
        loc.parts[at..]
            .iter()
            .map(|part| match part.strip_prefix(WILDCARD) {
                Some(n) => n
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| wildcards.get(n).copied())
                    .unwrap_or("*")
                    .to_string(),
                None => part.clone(),
            })
            .collect()
    });
    if let Some(at) = first {
        loc.parts.truncate(at);
    }
    Cut {
        loc,
        tail,
        moved: false,
        itself: None,
        lent: false,
    }
}
