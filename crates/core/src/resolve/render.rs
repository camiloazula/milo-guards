//! A path's key and absolute text, and where it is located.

use super::device::device;
use super::windows::verbatim;
use super::windows::{drive, windows_root};
use super::{Dots, Flavour, Loc, Resolver, Root, Spelling};
use crate::spelling::glob::{self};
use std::path::PathBuf;

impl Resolver {
    /// Returns a string that is the same for two spellings of the one file.
    ///
    /// It is for matching a script a line both writes and runs. It is `None`
    /// when `path` is not one definite file: a device or a wildcard.
    #[must_use]
    pub fn key(&self, path: Spelling<'_>, flavour: Flavour) -> Option<String> {
        let device = matches!(path, Spelling::Plain(text) if device(text, flavour).is_some());
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if device || glob::has_wildcard(path.text()) || self.elsewhere(path, flavour) {
            return None;
        }
        self.locate(path, flavour).map(|loc| loc.key())
    }

    /// Returns the absolute path `path` names, as it is spelled.
    ///
    /// `~` and `..` are applied, and the working directory is put in front
    /// of a relative one. Nothing else is read. So a symbolic link is not
    /// followed, and a name is not folded to the case the disk keeps. A
    /// Windows long path is written as the plain path it names (`\\?\C:\x` is
    /// `C:\x`). It is `None` when the path is not one definite place on a
    /// disk: a device, or a path on another drive's own working directory
    /// (`D:x` from `C:`). A wildcard is not read: it is a part of the name, so
    /// the caller says the folder it expands in.
    #[must_use]
    pub fn absolute(&self, path: Spelling<'_>, flavour: Flavour) -> Option<PathBuf> {
        self.render_absolute(path, flavour, Dots::Applied)
    }

    /// Returns the absolute path the system opens when it is handed `path`.
    ///
    /// It is like [`absolute`](Self::absolute), with `~` expanded, `.`
    /// dropped and the working directory put in front of a relative one. But
    /// a `..` is kept where it was written. The system applies a `..` after
    /// it has followed the link before it. So `link/../x` is the parent of
    /// what `link` points to, not the folder `link` is in. Only a caller that
    /// can look at the disk can say where it lands. It walks the parts in
    /// order and follows each link before the next `..` (what `canonicalize`
    /// does). A `..` with nothing above it (`/..`) is dropped, as the system
    /// does. `None` in the same cases as `absolute`.
    #[must_use]
    pub fn opened(&self, path: Spelling<'_>, flavour: Flavour) -> Option<PathBuf> {
        self.render_absolute(path, flavour, Dots::Kept)
    }

    pub(super) fn render_absolute(
        &self,
        path: Spelling<'_>,
        flavour: Flavour,
        dots: Dots,
    ) -> Option<PathBuf> {
        let device = matches!(path, Spelling::Plain(text) if device(text, flavour).is_some());
        let long = self.plain(path, flavour);
        let path = long.as_deref().map_or(path, Spelling::Plain);
        if device || self.elsewhere(path, flavour) {
            return None;
        }
        Some(PathBuf::from(
            self.locate_dots(path, flavour, dots).render(),
        ))
    }

    /// Returns the plain path a Windows long path names.
    ///
    /// So `\\?\C:\x` is `C:\x`, and `\\?\UNC\server\share\x` is
    /// `\\server\share\x`. It is `None` for a path that is not one.
    pub(super) fn plain(&self, path: Spelling<'_>, flavour: Flavour) -> Option<String> {
        let Spelling::Plain(text) = path else {
            return None;
        };
        if flavour != Flavour::Windows || verbatim(text).is_none() {
            return None;
        }
        match windows_root(text)? {
            (Root::Drive(letter), rest) => Some(format!("{letter}:\\{rest}")),
            (Root::Unc(share), rest) => Some(format!("\\\\{}\\{rest}", share.replace('/', "\\"))),
            (Root::Unix, _) => None,
        }
    }

    /// Whether `path` is on a drive's own working directory, off the working
    /// drive.
    ///
    /// Examples are `C:x` and `C:`. The working directory is not on that drive.
    ///
    /// Then which folder it is depends on the process: it is dynamic.
    pub(super) fn elsewhere(&self, path: Spelling<'_>, flavour: Flavour) -> bool {
        let Spelling::Plain(text) = path else {
            return false;
        };
        flavour == Flavour::Windows
            && drive(text).is_some_and(|(letter, rest)| {
                !rest.starts_with(flavour.separators())
                    && !matches!(self.cwd.root, Root::Drive(cwd) if cwd == letter)
            })
    }

    /// Returns the location a path names, made absolute and landed.
    ///
    /// It is made absolute however it was spelled, and landed as the first of
    /// [`landings`](Self::landings). It is `None` for a landing past the
    /// budget.
    pub(super) fn locate(&self, path: Spelling<'_>, flavour: Flavour) -> Option<Loc> {
        self.landings(path, flavour)
            .into_iter()
            .next()
            .flatten()
            .map(|landed| landed.loc.firm())
    }
}
