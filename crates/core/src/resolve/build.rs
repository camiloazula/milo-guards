//! Building a resolver from the caller's directories.

use super::matching::same_fold;
use super::mount;
use super::mount::{Budget, Mounts, MOST_WORK};
use super::tables::{
    POSIX_SECRETS, POSIX_SYSTEM, ROOT_HOMES, SENSITIVE, WINDOWS_SECRETS, WINDOWS_SYSTEM,
};
use super::{above, below, is_mac, CwdClear, Loc, Resolver, Root, Workspace};
use crate::{Paths, ProtectedKind, Sensitivity};

impl Resolver {
    /// A resolver for the directories in `paths`. A Windows home directory
    /// makes it a Windows machine (its temporary and system folders are
    /// Windows ones); any other makes it a POSIX one.
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    pub fn new(paths: &Paths) -> Self {
        // The home directory, protected paths and secrets are looked up with a
        // Mac's links dropped on every system (see `Loc::firm`). The
        // workspace, the working directory and the temporary folders are only
        // on a Mac: its home is under `/Users` (or root's, `/var/root`).
        let home = Loc::absolute(&paths.home.to_string_lossy()).firm();
        let mac = is_mac(&home);
        let absolute = |text: &std::path::Path| {
            let loc = Loc::absolute(&text.to_string_lossy());
            if mac {
                loc.firm()
            } else {
                loc
            }
        };
        let cwd = absolute(&paths.cwd);
        // The drive mounts the caller names (see `mount`): each directory is
        // compared both as spelled and where it lands, and keeps its spelling
        // for what is walked from it and handed back.
        let windows_home = paths
            .windows_home
            .as_ref()
            .map(|home| Loc::absolute(&home.to_string_lossy()));
        let mut letters = vec!['C'];
        if let Some(Root::Drive(letter)) = windows_home.as_ref().map(|home| &home.root) {
            if !letters.contains(letter) {
                letters.push(*letter);
            }
        }
        let slash = if cwd.windows() {
            cwd.root.clone()
        } else {
            Root::Unix
        };
        let links = (!paths.links.is_empty()).then(|| paths.links.prepared(paths));
        let mut tree = Mounts::new(&paths.drive_mounts, &slash, mac);
        // A mount's folder is also where it lands through the links: a
        // drive is a folder of it there too.
        for place in links.iter().flat_map(|links| links.mount_places()) {
            tree.add(place, &slash);
        }
        let landing = tree.any() || links.is_some();
        let mounts: Vec<Loc> = if cwd.windows() {
            paths
                .drive_mounts
                .iter()
                .filter_map(|mount| mount::folder(&mount.to_string_lossy()))
                .map(|loc| Loc {
                    root: cwd.root.clone(),
                    parts: loc.parts,
                })
                .collect()
        } else {
            Vec::new()
        };
        let building = Budget::new(MOST_WORK);
        let land = |loc: Loc| -> Loc {
            if !landing {
                return loc;
            }
            let mapping = matches!(loc.root, Root::Unix).then_some(Root::Unix);
            match &links {
                Some(links) => links
                    .tree()
                    .land(&tree, loc.clone(), mapping, None, &building)
                    .map_or(loc, |landed| landed.loc),
                None => tree
                    .land(loc.clone(), mapping, None, &building)
                    .unwrap_or(loc),
            }
        };
        let spelled_home = home.clone();
        let home = land(home).firm();
        let windows_home = windows_home
            .map(|loc| land(loc).firm())
            .filter(|loc| loc.windows() && !spelled_home.windows());
        let spelled_workspaces: Vec<Loc> = paths.workspaces.iter().map(|f| absolute(f)).collect();
        // Each workspace folder where it lands, and as spelled when that is
        // elsewhere: a path is in it by either name.
        let mut workspaces: Vec<(Loc, Loc)> = Vec::new();
        for spelled in &spelled_workspaces {
            let landed = land(spelled.clone());
            let landed = if mac { landed.firm() } else { landed };
            let moved = !(landed.is(spelled) && landed.root.same(&spelled.root));
            workspaces.push((landed, spelled.clone()));
            if moved {
                workspaces.push((spelled.clone(), spelled.clone()));
            }
        }
        let landed_cwd = if mac {
            land(cwd.clone()).firm()
        } else {
            land(cwd.clone())
        };
        let (mut temps, mut system): (Vec<Loc>, Vec<Loc>) = if home.windows() {
            let drive = Loc::at(home.root.clone());
            (
                vec![
                    home.join(&["AppData", "Local", "Temp"]),
                    drive.join(&["Windows", "Temp"]),
                ],
                WINDOWS_SYSTEM
                    .iter()
                    .map(|folder| drive.join(&[folder]))
                    .collect(),
            )
        } else {
            let root = Loc::at(Root::Unix);
            (
                [
                    &["tmp"][..],
                    &["private", "tmp"],
                    &["var", "tmp"],
                    &["private", "var", "tmp"],
                    &["var", "folders"],
                    &["private", "var", "folders"],
                ]
                .iter()
                .map(|parts| root.join(parts))
                .collect(),
                POSIX_SYSTEM
                    .iter()
                    .map(|folder| root.join(&[folder]))
                    .collect(),
            )
        };
        let mut sensitive: Vec<(Loc, &'static str, Sensitivity)> = SENSITIVE
            .iter()
            .map(|(parts, words, kind)| (home.join(parts), *words, *kind))
            .collect();
        let root = Loc::at(if home.windows() {
            home.root.clone()
        } else {
            Root::Unix
        });
        if home.windows() {
            sensitive.extend(
                WINDOWS_SECRETS
                    .iter()
                    .map(|(parts, words)| (root.join(parts), *words, Sensitivity::Secret)),
            );
        } else {
            for (parts, words) in POSIX_SECRETS {
                for under in [&[][..], &["private"]] {
                    let at = root.join(under).join(parts);
                    sensitive.push((at, words, Sensitivity::Secret));
                }
            }
        }
        let root_homes = if home.windows() {
            Vec::new()
        } else {
            ROOT_HOMES.iter().map(|parts| root.join(parts)).collect()
        };
        let mut neighbours: Vec<Loc> = Vec::new();
        if home.parts.len() > 1 {
            neighbours.push(Loc {
                root: home.root.clone(),
                parts: home.parts[..home.parts.len() - 1].to_vec(),
            });
        }
        if home.windows() {
            neighbours.push(root.join(&["Users"]));
            neighbours.push(Loc::at(Root::Drive('C')).join(&["Users"]));
        } else {
            neighbours.push(root.join(&["home"]));
            neighbours.push(root.join(&["Users"]));
        }
        // A POSIX machine that sees Windows drives (WSL, through a mount) or
        // names the user's Windows home: the Windows side is judged as a
        // Windows machine judges it. Without the Windows home, its drive is
        // `C:`, and the folders under `C:\Users` are homes, as they always
        // are on Windows, so a key in any of them is one.
        if !home.windows() && (windows_home.is_some() || tree.any()) {
            let drive = Loc::at(
                windows_home
                    .as_ref()
                    .map_or(Root::Drive('C'), |home| home.root.clone()),
            );
            if let Some(windows) = &windows_home {
                sensitive.extend(
                    SENSITIVE
                        .iter()
                        .map(|(parts, words, kind)| (windows.join(parts), *words, *kind)),
                );
                temps.push(windows.join(&["AppData", "Local", "Temp"]));
                if windows.parts.len() > 1 {
                    neighbours.push(Loc {
                        root: windows.root.clone(),
                        parts: windows.parts[..windows.parts.len() - 1].to_vec(),
                    });
                }
            }
            sensitive.extend(
                WINDOWS_SECRETS
                    .iter()
                    .map(|(parts, words)| (drive.join(parts), *words, Sensitivity::Secret)),
            );
            temps.push(drive.join(&["Windows", "Temp"]));
            system.extend(WINDOWS_SYSTEM.iter().map(|folder| drive.join(&[folder])));
            neighbours.push(drive.join(&["Users"]));
            if !matches!(drive.root, Root::Drive('C')) {
                neighbours.push(Loc::at(Root::Drive('C')).join(&["Users"]));
            }
        }
        let mut resolver = Self {
            cwd,
            mac,
            home: home.clone(),
            spelled_home,
            windows_home,
            tree: tree.clone(),
            links: links.clone(),
            landing,
            budget: Budget::new(MOST_WORK),
            letters,
            mounts,
            workspaces: Vec::new(),
            temps: Vec::new(),
            sensitive,
            neighbours,
            root_homes,
            protected: Vec::new(),
            secrets: Vec::new(),
            system: Vec::new(),
            cwd_clear: CwdClear::No,
            wild_names: false,
        };
        let workspaces: Vec<Workspace> = workspaces
            .into_iter()
            .map(|(loc, spelled)| Workspace {
                in_sensitive: resolver.sensitive_at(&loc).is_some(),
                holds_sensitive: resolver.holds_sensitive(&loc),
                loc,
                spelled,
            })
            .collect();
        // Each named path once for each spelling it is looked up by: as
        // spelled, where it lands, and a Mac's other side of `/private`.
        let mut wild_names = false;
        let mut named = |entries: &mut Vec<(Loc, &'static str, bool)>,
                         path: &std::path::Path,
                         words: &'static str,
                         kind: ProtectedKind| {
            let folder = kind == ProtectedKind::Folder;
            let text = path.to_string_lossy();
            wild_names |= text.contains('[') || text.contains('*') || text.contains('?');
            let spelled = Loc::absolute(&text).firm();
            let landed = land(spelled.clone()).firm();
            let moved = !(landed.is(&spelled) && landed.root.same(&spelled.root));
            for loc in std::iter::once(landed).chain(moved.then_some(spelled)) {
                if let Some(other) = loc.other_spelling() {
                    entries.push((other, words, folder));
                }
                entries.push((loc, words, folder));
            }
        };
        let mut protected = Vec::with_capacity(paths.protected.len());
        for entry in &paths.protected {
            named(&mut protected, &entry.path, entry.words, entry.kind);
        }
        let mut secrets = Vec::with_capacity(paths.secrets.len());
        for entry in &paths.secrets {
            named(&mut secrets, &entry.path, entry.words, entry.kind);
        }
        resolver.wild_names = wild_names;
        // A workspace that holds a secret the caller named, or is under one,
        // is not clear: a plain name there may be the secret. A workspace
        // that holds a mount's folder is not clear either: a plain name there
        // may be a drive (`c/Users` from `/mnt`).
        // A workspace the caller names a link in, or one a link lands in or
        // above (through other links or not), is not clear either: a plain
        // name there may go through the link to anywhere, or be a name
        // another link lends a key.
        let mounted = |workspace: &Workspace| {
            landing
                && (tree.holds_mount(&workspace.loc, &building)
                    || tree.holds_mount(&workspace.spelled, &building)
                    || links.as_ref().is_some_and(|links| {
                        links.tree().overflow()
                            || links.tree().links_at_or_below(&workspace.loc, &building)
                            || links
                                .tree()
                                .links_at_or_below(&workspace.spelled, &building)
                            || links.tree().lands_around(&workspace.loc, &building)
                    }))
        };
        let own = |workspace: &Workspace| {
            !workspace.holds_sensitive && workspace.loc.holds(&landed_cwd) && !mounted(workspace)
        };
        let named_in = |workspace: &Workspace| {
            let folder = workspace.loc.clone().firm();
            secrets
                .iter()
                .any(|(secret, ..)| above(&folder, secret) || below(&folder, secret))
        };
        let kernel = matches!(landed_cwd.root, Root::Unix)
            && landed_cwd
                .parts
                .first()
                .is_some_and(|top| same_fold(top, "dev") || same_fold(top, "proc"));
        resolver.cwd_clear = if kernel || !workspaces.iter().any(own) {
            CwdClear::No
        } else if workspaces
            .iter()
            .any(|workspace| own(workspace) && !named_in(workspace))
        {
            CwdClear::Clear
        } else {
            CwdClear::ButForNamed
        };
        resolver.workspaces = workspaces;
        resolver.temps = temps;
        resolver.protected = protected;
        resolver.secrets = secrets;
        resolver.system = system;
        resolver
    }
}
