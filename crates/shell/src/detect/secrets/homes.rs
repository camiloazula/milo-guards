//! A word as a path in the home folder it may be.

use super::fetchers::{before_file, is_variable_option, Via};
use crate::detect::Checker;
use crate::unit::{Arg, Unit};
use crate::Shell;
use std::borrow::Cow;

impl Checker<'_> {
    /// Returns `arg` as the path in the home folder it may be.
    ///
    /// It may be one when it is a name below a dynamic folder, and that path is a key
    /// or a credential (see [`crate::path::below_unknown_folder`]). The folder
    /// is any folder, the home folder or one that holds it or sits below it
    /// among them. What stands before the file in the word stays: an
    /// option's name and `=`, and what curl puts before the name of a file in a
    /// value (see [`Via`]). Nothing when the word names no file, as a value of
    /// a curl option that reads none does not.
    pub(crate) fn home_path_of(
        &self,
        arg: &Arg,
        shell: Shell,
        hidden: bool,
        via: Via,
    ) -> Option<Arg> {
        let arg = &*self.resolver.slashed(arg, shell);
        let (prefix, value) = before_file(arg, via, shell)?;
        // An option with its value attached (`-i$d/.ssh/id_rsa`) that is no
        // option of curl's is read as the program reads it. It is not a file of
        // its own: the file it names is the option's, not an operand.
        if prefix.is_empty()
            && matches!(arg, Arg::Template { text, .. } | Arg::Unknown(text) if text.starts_with('-'))
        {
            return None;
        }
        let windows = shell != Shell::Posix || self.split.on_windows();
        let (homes, partly): (Vec<String>, Vec<String>) =
            crate::path::below_unknown_folder(&value, shell, windows)
                .into_iter()
                .partition(|home| !home.contains(crate::arg::OPAQUE));
        // A field whose file is a name only partly known, in a folder of the
        // home folder that holds keys (`f=@$X/.ssh/id_$U`), is a name in
        // that folder. The read rule reads it the same way (see
        // [`Self::home_places`]). The word is that path, with its name as
        // written, which names a file in that folder.
        if matches!(via, Via::Plain) {
            if let Some(home) = self.first_name_in_secret_folder(arg, &partly, shell, hidden) {
                return Some(Arg::Known(format!("{prefix}{home}")));
            }
        }
        let home = homes
            .iter()
            .find(|home| {
                let home = Arg::Known((*home).clone());
                self.resolver.secret(None, &home, shell, hidden).is_some()
            })
            .cloned()
            // Or one the system keeps, below the root of its disk or a folder
            // on the way to it. A POSIX word is taken as that path. Otherwise
            // the name it ends in would be read from the folder the line is in
            // (`cat "$X"/etc/shadow`).
            .or_else(|| {
                homes
                    .iter()
                    .find_map(|home| self.resolver.system_secret_rooted(home, shell))
            })?;
        Some(Arg::Known(format!("{prefix}{home}")))
    }

    /// Returns the first of `partly` whose folder holds keys or credentials.
    ///
    /// `partly` are the paths in the home folder `arg` may be whose name
    /// is only partly known (see [`Self::home_path_of`]). Each expansion in it is as
    /// `arg` spells it (`~/.ssh/id_$U`).
    fn first_name_in_secret_folder(
        &self,
        arg: &Arg,
        partly: &[String],
        shell: Shell,
        hidden: bool,
    ) -> Option<String> {
        let Arg::Template { text, source, .. } = arg else {
            return None;
        };
        partly.iter().find_map(|home| {
            let at = home.find(crate::arg::OPAQUE)?;
            let end = home[..at].rfind(['/', '\\'])?;
            let folder = Arg::Known(home[..=end].to_string());
            self.resolver.secret(None, &folder, shell, hidden)?;
            let (top, tail) = (home.get(..2)?, home.get(2..)?);
            let written = crate::words::expansions::as_written(tail, text, source);
            // A tail the word does not spell as it is (one `..` took a name
            // off) cannot be told apart from the word: it is not read.
            (written != source.as_ref()).then(|| format!("{top}{written}"))
        })
    }

    /// Returns the paths in the home folder `arg` may be a name below (see
    /// [`Self::home_path_of`]).
    ///
    /// A name only partly known in them is taken as the folder it is a name in,
    /// whatever the rest is.
    pub(crate) fn home_places(&self, arg: &Arg, shell: Shell, windows: bool) -> Vec<Arg> {
        let arg = self.resolver.slashed(arg, shell);
        crate::path::below_unknown_folder(&arg, shell, windows)
            .into_iter()
            .filter_map(|home| match home.find(crate::arg::OPAQUE) {
                None => Some(Arg::Known(home)),
                Some(at) => home
                    .get(..at)
                    .and_then(|known| known.rfind(['/', '\\']).map(|end| &known[..=end]))
                    .map(|folder| Arg::Known(folder.to_string())),
            })
            .collect()
    }

    /// Returns `unit` with each key below a dynamic folder put in the home folder.
    ///
    /// Each such word becomes the path in the home folder it may be (see
    /// [`Self::home_path_of`]).
    pub(crate) fn unit_with_homes_placed<'u>(&self, unit: &'u Unit) -> Cow<'u, Unit> {
        let curl = unit.key().as_deref() == Some("curl");
        let homes: Vec<Option<Arg>> = unit
            .args
            .iter()
            .enumerate()
            .map(|(at, arg)| {
                // The value of curl's `--variable` is `name@file`, given as
                // the next word or after `=`: the name stays, as the file it
                // reads is read from the value.
                let after = at
                    .checked_sub(1)
                    .and_then(|before| unit.args.get(before))
                    .and_then(Arg::known)
                    .is_some_and(is_variable_option);
                let joined = matches!(arg, Arg::Template { text, .. } | Arg::Unknown(text)
                    if text.split_once('=').is_some_and(|(option, _)| is_variable_option(option)));
                let via = match (curl, after, joined) {
                    (true, true, _) => Via::Curl(Some('u')),
                    (true, false, true) => Via::Curl(None),
                    _ => Via::Read,
                };
                self.home_path_of(arg, unit.shell, unit.standing.dotglob, via)
            })
            .collect();
        if homes.iter().all(Option::is_none) {
            return Cow::Borrowed(unit);
        }
        let args = unit
            .args
            .iter()
            .zip(homes)
            .map(|(arg, home)| home.unwrap_or_else(|| arg.clone()))
            .collect();
        Cow::Owned(Unit {
            args,
            ..Unit::clone(unit)
        })
    }
}
