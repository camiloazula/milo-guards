//! Building a resolver from the caller's directories.

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

use super::land::Prepared;
use super::matching::same_fold;
use super::mount;
use super::mount::{Budget, Mounts, MOST_WORK};
use super::tables::{
    POSIX_SECRETS, POSIX_SYSTEM, ROOT_HOMES, SENSITIVE, WINDOWS_SECRETS, WINDOWS_SYSTEM,
};
use super::{
    above, below, is_mac, CwdClear, Loc, NamedPlace, Resolver, Root, SensitivePlace, Workspace,
};
use crate::{Paths, ProtectedKind, Sensitivity};

/// The mounts and links a build lands paths through, and the budget it spends.
struct Landing {
    /// Whether this is a Mac: see [`Loc::firm`].
    mac: bool,
    tree: Mounts,
    links: Option<Arc<Prepared>>,
    /// Whether any mount or link is named.
    ///
    /// Without one, a path lands where its spelling says.
    active: bool,
    budget: Budget,
}

impl Landing {
    /// Returns the landing of the mounts and links `paths` names.
    ///
    /// The root a POSIX `/` is read on is `slash`.
    fn new(paths: &Paths, slash: &Root, mac: bool) -> Self {
        let links = (!paths.links.is_empty()).then(|| paths.links.prepared(paths));
        let mut tree = Mounts::new(&paths.drive_mounts, slash, mac);
        // A mount's folder is also where it lands through the links: a
        // drive is a folder of it there too.
        for place in links.iter().flat_map(|links| links.mount_places()) {
            tree.add(place, slash);
        }
        Self {
            mac,
            active: tree.any() || links.is_some(),
            tree,
            links,
            budget: Budget::new(MOST_WORK),
        }
    }

    /// Returns `text` as an absolute location, with a Mac's links dropped on a Mac.
    fn absolute(&self, text: &Path) -> Loc {
        let loc = Loc::absolute(&text.to_string_lossy());
        if self.mac {
            loc.firm()
        } else {
            loc
        }
    }

    /// Returns where `loc` lands through the mounts and links.
    fn land(&self, loc: Loc) -> Loc {
        if !self.active {
            return loc;
        }
        let mapping = matches!(loc.root, Root::Unix).then_some(Root::Unix);
        match &self.links {
            Some(links) => links
                .tree()
                .land(&self.tree, loc.clone(), mapping, None, &self.budget)
                .map_or(loc, |landed| landed.loc),
            None => self
                .tree
                .land(loc.clone(), mapping, None, &self.budget)
                .unwrap_or(loc),
        }
    }

    /// Lands `loc` as [`land`](Self::land) does, with a Mac's links dropped on a Mac.
    fn land_on_this_machine(&self, loc: Loc) -> Loc {
        let landed = self.land(loc);
        if self.mac {
            landed.firm()
        } else {
            landed
        }
    }

    /// Whether `workspace` holds a mount's folder or a link.
    ///
    /// Such a link is named in it, or lands in or above it.
    ///
    /// Then a plain name in it may be a drive, or go through a link, or be a
    /// name another link lends a key.
    fn reaches_into(&self, workspace: &Workspace) -> bool {
        let budget = &self.budget;
        self.active
            && (self.tree.holds_mount(&workspace.loc, budget)
                || self.tree.holds_mount(&workspace.spelled, budget)
                || self.links.as_ref().is_some_and(|links| {
                    links.tree().overflow()
                        || links.tree().links_at_or_below(&workspace.loc, budget)
                        || links.tree().links_at_or_below(&workspace.spelled, budget)
                        || links.tree().lands_around(&workspace.loc, budget)
                }))
    }
}

/// The places a home directory and its machine hold.
///
/// They are the temporary and system folders, the sensitive places, and the
/// folders of users' homes.
struct Folders {
    temps: Vec<Loc>,
    system: Vec<Loc>,
    sensitive: Vec<SensitivePlace>,
    neighbours: Vec<Loc>,
    root_homes: Vec<Loc>,
}

impl Folders {
    /// Returns the places of a machine whose home directory is `home`, by
    /// machine kind.
    fn of(home: &Loc) -> Self {
        let root = Loc::of_root(if home.windows() {
            home.root.clone()
        } else {
            Root::Unix
        });
        let (temps, system) = temporary_and_system_folders(home);
        Self {
            temps,
            system,
            sensitive: sensitive_places(home, &root),
            neighbours: neighbour_folders(home, &root),
            root_homes: if home.windows() {
                Vec::new()
            } else {
                ROOT_HOMES.iter().map(|parts| root.join(parts)).collect()
            },
        }
    }

    /// Adds the Windows side of a POSIX machine that sees Windows.
    ///
    /// The machine sees Windows drives, or names the user's Windows home.
    ///
    /// The machine sees the drives in WSL, through a mount. That side is
    /// judged as a Windows machine judges it. Without the Windows home, its
    /// drive is `C:`. The folders under `C:\Users` are homes, as they always
    /// are on Windows, so a key in any of them is one.
    fn add_windows_side(&mut self, windows_home: Option<&Loc>) {
        let drive = Loc::of_root(windows_home.map_or(Root::Drive('C'), |home| home.root.clone()));
        if let Some(windows) = windows_home {
            self.sensitive
                .extend(SENSITIVE.iter().map(|(parts, words, kind)| SensitivePlace {
                    loc: windows.join(parts),
                    words: Cow::Borrowed(*words),
                    kind: *kind,
                }));
            self.temps.push(windows.join(&["AppData", "Local", "Temp"]));
            if let Some(folder) = parent_folder(windows) {
                self.neighbours.push(folder);
            }
        }
        self.sensitive
            .extend(WINDOWS_SECRETS.iter().map(|(parts, words)| SensitivePlace {
                loc: drive.join(parts),
                words: Cow::Borrowed(*words),
                kind: Sensitivity::Secret,
            }));
        self.temps.push(drive.join(&["Windows", "Temp"]));
        self.system
            .extend(WINDOWS_SYSTEM.iter().map(|folder| drive.join(&[folder])));
        self.neighbours.push(drive.join(&["Users"]));
        if !matches!(drive.root, Root::Drive('C')) {
            self.neighbours
                .push(Loc::of_root(Root::Drive('C')).join(&["Users"]));
        }
    }
}

/// Returns the folder holding `home`, when it has one below the root.
fn parent_folder(home: &Loc) -> Option<Loc> {
    (home.parts.len() > 1).then(|| Loc {
        root: home.root.clone(),
        parts: home.parts[..home.parts.len() - 1].to_vec(),
    })
}

/// Returns the temporary folders and the system folders of the machine `home`
/// is on.
fn temporary_and_system_folders(home: &Loc) -> (Vec<Loc>, Vec<Loc>) {
    if home.windows() {
        let drive = Loc::of_root(home.root.clone());
        let temps = vec![
            home.join(&["AppData", "Local", "Temp"]),
            drive.join(&["Windows", "Temp"]),
        ];
        let system = WINDOWS_SYSTEM
            .iter()
            .map(|folder| drive.join(&[folder]))
            .collect();
        (temps, system)
    } else {
        let root = Loc::of_root(Root::Unix);
        let temps = [
            &["tmp"][..],
            &["private", "tmp"],
            &["var", "tmp"],
            &["private", "var", "tmp"],
            &["var", "folders"],
            &["private", "var", "folders"],
        ]
        .iter()
        .map(|parts| root.join(parts))
        .collect();
        let system = POSIX_SYSTEM
            .iter()
            .map(|folder| root.join(&[folder]))
            .collect();
        (temps, system)
    }
}

/// Returns what is sensitive under `home`, and the system's own secrets under
/// `root`.
///
/// The system's secrets are kept by their full place.
fn sensitive_places(home: &Loc, root: &Loc) -> Vec<SensitivePlace> {
    let mut sensitive: Vec<SensitivePlace> = SENSITIVE
        .iter()
        .map(|(parts, words, kind)| SensitivePlace {
            loc: home.join(parts),
            words: Cow::Borrowed(*words),
            kind: *kind,
        })
        .collect();
    if home.windows() {
        sensitive.extend(WINDOWS_SECRETS.iter().map(|(parts, words)| SensitivePlace {
            loc: root.join(parts),
            words: Cow::Borrowed(*words),
            kind: Sensitivity::Secret,
        }));
    } else {
        for (parts, words) in POSIX_SECRETS {
            for under in [&[][..], &["private"]] {
                let at = root.join(under).join(parts);
                sensitive.push(SensitivePlace {
                    loc: at,
                    words: Cow::Borrowed(words),
                    kind: Sensitivity::Secret,
                });
            }
        }
    }
    sensitive
}

/// Returns the folders whose entries are users' home directories.
///
/// They are the one holding `home`, and the places systems keep them.
fn neighbour_folders(home: &Loc, root: &Loc) -> Vec<Loc> {
    let mut neighbours: Vec<Loc> = parent_folder(home).into_iter().collect();
    if home.windows() {
        neighbours.push(root.join(&["Users"]));
        neighbours.push(Loc::of_root(Root::Drive('C')).join(&["Users"]));
    } else {
        neighbours.push(root.join(&["home"]));
        neighbours.push(root.join(&["Users"]));
    }
    neighbours
}

/// Returns the drives a pattern in a mount is read as picking.
///
/// They are `C`, and the drive of the Windows home.
fn drive_letters(windows_home: Option<&Loc>) -> Vec<char> {
    let mut letters = vec!['C'];
    if let Some(Root::Drive(letter)) = windows_home.map(|home| &home.root) {
        if !letters.contains(letter) {
            letters.push(*letter);
        }
    }
    letters
}

/// Returns each drive mount's folder on Windows, on the root a POSIX `/` reads.
///
/// It is none elsewhere.
fn mount_folders(paths: &Paths, cwd: &Loc) -> Vec<Loc> {
    if !cwd.windows() {
        return Vec::new();
    }
    paths
        .drive_mounts
        .iter()
        .filter_map(|mount| mount::folder(&mount.to_string_lossy()))
        .map(|loc| Loc {
            root: cwd.root.clone(),
            parts: loc.parts,
        })
        .collect()
}

/// Returns each workspace folder where it lands, paired with its spelling.
///
/// A folder is also kept as spelled when that is elsewhere: a path is in it by
/// either name.
fn workspace_folders(paths: &Paths, landing: &Landing) -> Vec<(Loc, Loc)> {
    let mut workspaces = Vec::new();
    for folder in &paths.workspaces {
        let spelled = landing.absolute(folder);
        let landed = landing.land_on_this_machine(spelled.clone());
        let moved = !(landed.is(&spelled) && landed.root.same(&spelled.root));
        workspaces.push((landed, spelled.clone()));
        if moved {
            workspaces.push((spelled.clone(), spelled));
        }
    }
    workspaces
}

/// The paths the caller named, each once for each spelling it is looked up by.
///
/// The spellings are as spelled, where it lands, and a Mac's other side of
/// `/private`.
struct NamedPaths {
    places: Vec<NamedPlace>,
    /// Whether one has a `[`, a `*` or a `?` in it.
    wild: bool,
}

impl NamedPaths {
    /// Returns the protected paths `paths` names.
    fn protected(paths: &Paths, landing: &Landing) -> Self {
        Self::of(
            paths
                .protected
                .iter()
                .map(|entry| (entry.path.as_path(), &entry.words, entry.kind)),
            landing,
        )
    }

    /// Returns the paths that `paths` names as secrets.
    fn secrets(paths: &Paths, landing: &Landing) -> Self {
        Self::of(
            paths
                .secrets
                .iter()
                .map(|entry| (entry.path.as_path(), &entry.words, entry.kind)),
            landing,
        )
    }

    fn of<'a>(
        entries: impl IntoIterator<Item = (&'a Path, &'a Cow<'static, str>, ProtectedKind)>,
        landing: &Landing,
    ) -> Self {
        let mut named = Self {
            places: Vec::new(),
            wild: false,
        };
        for (path, words, kind) in entries {
            let is_folder = kind == ProtectedKind::Folder;
            let place = |loc: Loc| NamedPlace {
                loc,
                words: words.clone(),
                is_folder,
            };
            let text = path.to_string_lossy();
            named.wild |= text.contains('[') || text.contains('*') || text.contains('?');
            let spelled = Loc::absolute(&text).firm();
            let landed = landing.land(spelled.clone()).firm();
            let moved = !(landed.is(&spelled) && landed.root.same(&spelled.root));
            for loc in std::iter::once(landed).chain(moved.then_some(spelled)) {
                if let Some(other) = loc.other_spelling() {
                    named.places.push(place(other));
                }
                named.places.push(place(loc));
            }
        }
        named
    }
}

/// Whether `cwd`, where the working directory lands, is the kernel's.
///
/// The kernel's folders are under `/dev` or `/proc`, where a plain name is no
/// workspace file.
fn in_kernel_folder(cwd: &Loc) -> bool {
    matches!(cwd.root, Root::Unix)
        && cwd
            .parts
            .first()
            .is_some_and(|top| same_fold(top, "dev") || same_fold(top, "proc"))
}

impl Resolver {
    /// Returns a resolver for the directories in `paths`.
    ///
    /// A Windows home directory makes it a Windows machine (its temporary and
    /// system folders are Windows ones); any other makes it a POSIX one.
    #[must_use]
    pub fn new(paths: &Paths) -> Self {
        // The home directory, protected paths and secrets are looked up with a
        // Mac's links dropped on every system (see `Loc::firm`). The
        // workspace, the working directory and the temporary folders are only
        // on a Mac: its home is under `/Users` (or root's, `/var/root`).
        let home = Loc::absolute(&paths.home.to_string_lossy()).firm();
        let mac = is_mac(&home);
        let cwd = Loc::absolute(&paths.cwd.to_string_lossy());
        let cwd = if mac { cwd.firm() } else { cwd };
        // The drive mounts the caller names (see `mount`). Each folder is
        // compared both as spelled and where it lands. It keeps its spelling
        // for what is walked from it and handed back.
        let windows_home = paths
            .windows_home
            .as_ref()
            .map(|home| Loc::absolute(&home.to_string_lossy()));
        // The drives a pattern may pick: `C:` and the Windows home's drive as
        // the caller spelled it, before the home is landed and filtered below.
        let letters = drive_letters(windows_home.as_ref());
        let slash = if cwd.windows() {
            cwd.root.clone()
        } else {
            Root::Unix
        };
        let landing = Landing::new(paths, &slash, mac);
        let spelled_home = home.clone();
        let home = landing.land(home).firm();
        let windows_home = windows_home
            .map(|loc| landing.land(loc).firm())
            .filter(|loc| loc.windows() && !spelled_home.windows());
        let workspaces = workspace_folders(paths, &landing);
        let landed_cwd = landing.land_on_this_machine(cwd.clone());
        let mut folders = Folders::of(&home);
        if !home.windows() && (windows_home.is_some() || landing.tree.any()) {
            folders.add_windows_side(windows_home.as_ref());
        }
        let protected = NamedPaths::protected(paths, &landing);
        let secrets = NamedPaths::secrets(paths, &landing);
        let mounts = mount_folders(paths, &cwd);
        let mut resolver = Self {
            cwd,
            mac,
            home,
            spelled_home,
            letters,
            mounts,
            windows_home,
            tree: landing.tree.clone(),
            links: landing.links.clone(),
            landing: landing.active,
            budget: Budget::new(MOST_WORK),
            workspaces: Vec::new(),
            temps: folders.temps,
            sensitive: folders.sensitive,
            neighbours: folders.neighbours,
            root_homes: folders.root_homes,
            protected: protected.places,
            secrets: secrets.places,
            system: folders.system,
            cwd_clear: CwdClear::No,
            wild_names: protected.wild || secrets.wild,
        };
        resolver.workspaces = resolver.workspaces_in(workspaces);
        resolver.cwd_clear = resolver.clear_of(&landed_cwd, &landing);
        resolver
    }

    /// Returns the workspace folders `folders`, each with what is sensitive in
    /// it.
    ///
    /// Each folder is where it lands, with its spelling.
    fn workspaces_in(&self, folders: Vec<(Loc, Loc)>) -> Vec<Workspace> {
        folders
            .into_iter()
            .map(|(loc, spelled)| Workspace {
                in_sensitive: self.sensitive_at(&loc).is_some(),
                holds_sensitive: self.holds_sensitive(&loc),
                loc,
                spelled,
            })
            .collect()
    }

    /// Whether the working directory is in a clear workspace folder.
    ///
    /// The working directory lands at `landed_cwd`. A clear folder holds no
    /// sensitive place, and is not the kernel's.
    ///
    /// A workspace that holds a secret the caller named, or is under one, is
    /// not clear: a plain name there may be the secret. A workspace that
    /// holds a mount's folder is not clear either: a plain name there may
    /// be a drive (`c/Users` from `/mnt`). Nor is one the caller names a
    /// link in, or one a link lands in or above, through other links or not.
    /// A plain name there may go through the link to anywhere, or be a name
    /// another link lends a key.
    fn clear_of(&self, landed_cwd: &Loc, landing: &Landing) -> CwdClear {
        let own = |workspace: &Workspace| {
            !workspace.holds_sensitive
                && workspace.loc.holds(landed_cwd)
                && !landing.reaches_into(workspace)
        };
        let names_secret = |workspace: &Workspace| {
            let folder = workspace.loc.clone().firm();
            self.secrets
                .iter()
                .any(|secret| above(&folder, &secret.loc) || below(&folder, &secret.loc))
        };
        if in_kernel_folder(landed_cwd) || !self.workspaces.iter().any(own) {
            CwdClear::No
        } else if self
            .workspaces
            .iter()
            .any(|workspace| own(workspace) && !names_secret(workspace))
        {
            CwdClear::Clear
        } else {
            CwdClear::ButForNamed
        }
    }
}
