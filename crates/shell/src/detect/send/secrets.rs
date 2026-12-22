//! Which secret a word names.
//!
//! It may be a file by its place or its name, the environment, a GPG key, or
//! a variable that holds one.

use super::archives::archive;
use super::cloud_uploads::aws_file;
use super::copies::{candidates, list_file};
use super::tables::{ENCRYPTED, HISTORIES, NAMES_ONLY};
use super::{Hit, DOTENV, ENVIRONMENT, ENVRC, GPG, HISTORY, HOME, LOST, TEMPLATES, WORKSPACE};
use crate::detect::Checker;
use crate::path::{Access, Place, TopKind};
use crate::unit::{has_flag, operands, referenced, Arg, Unit};
use crate::Shell;
use milo_guards_core::spelling::glob;
use milo_guards_core::{Flavour, Sensitivity};
use std::borrow::Cow;
use std::collections::HashMap;

/// How a word is looked up for a secret.
#[derive(Clone, Copy)]
pub(super) struct Lookup {
    /// Whether the home folder and any folder holding it count for a copy.
    ///
    /// They hold secrets, so they count for what copies a folder.
    pub(super) home: bool,
    /// Whether the shell expands a wildcard in the word.
    ///
    /// It does for a word of its own, not for a part of one (`@f`).
    pub(super) glob: bool,
}

impl Lookup {
    /// A word of its own that names a file.
    pub(super) const FILE: Self = Self {
        home: false,
        glob: true,
    };
    /// A word of its own that names a folder copied whole.
    pub(super) const FOLDER: Self = Self {
        home: true,
        glob: true,
    };
}

/// How the name of a file is matched against the names of secrets.
#[derive(Clone, Copy)]
struct Matching {
    /// Whether a wildcard matches a leading dot.
    hidden: bool,
    /// Whether the shell expands a wildcard in the name.
    glob: bool,
}

impl Checker<'_> {
    /// Returns a secret the unit itself reads.
    ///
    /// It may read the environment or the GPG secret keys. It may also read a
    /// file it is given, has on its input, or is handed the names of by `xargs`.
    /// A program that only prints names, a listing or a hash reads none.
    pub(super) fn secret_unit_reads(
        &self,
        unit: &Unit,
        stdin: Option<&Hit>,
        written: &HashMap<String, Hit>,
    ) -> Option<Hit> {
        let named = self.unit_with_unknown_folders_named(unit);
        let unit: &Unit = &named;
        let key = unit.key()?;
        // They print or list keys the machine holds, which are public.
        if matches!(key.as_str(), "ssh-keygen" | "ssh-add") {
            return None;
        }
        if unit.shell != Shell::PowerShell && NAMES_ONLY.contains(&key.as_str()) {
            // Under `xargs` the words it prints are what its input holds
            // (`xargs echo < .env`). A list of names it is given is read and
            // printed a name to a line (`file -f .env`).
            if unit.wrappers.iter().any(|wrapper| wrapper == "xargs") {
                return stdin.cloned();
            }
            return list_file(&unit.args, &key).and_then(|file| {
                self.secret_named_by_given_writes(unit, &file, Lookup::FILE, written)
            });
        }
        if dumps_environment(unit, &key) {
            return Some(Hit {
                words: Cow::Borrowed(ENVIRONMENT),
                target: key,
                from: None,
            });
        }
        if let Some(target) = exports_secret_keys(unit, &key) {
            return Some(Hit {
                words: Cow::Borrowed(GPG),
                target,
                from: None,
            });
        }
        // `ls ~/.ssh | xargs cat`: the names the stage before lists.
        let listed =
            if unit.args.contains(&Arg::Input) && unit.wrappers.iter().any(|w| w == "xargs") {
                self.pipeline_places(unit, &Arg::Input).places
            } else {
                Vec::new()
            };
        let emptied = Self::unit_with_empty_values_dropped(unit);
        candidates(unit, &key)
            .iter()
            .map(AsRef::as_ref)
            .chain(&listed)
            .find_map(|arg| self.secret_named_by_given_writes(unit, arg, Lookup::FILE, written))
            .or_else(|| {
                let emptied = emptied.as_ref()?;
                candidates(emptied, &key)
                    .iter()
                    .find_map(|arg| {
                        self.secret_named_by_given_writes(emptied, arg, Lookup::FILE, written)
                    })
                    .map(|hit| self.name_hit_as_written(unit, hit))
            })
            .or_else(|| self.archived_secret(unit, &key, written))
            .or_else(|| stdin.cloned())
    }

    /// Returns what `tar` or `zip` packs onto its output that no name calls a secret.
    ///
    /// It packs the home folder, or the workspace, which may hold an `.env`
    /// file. It is none when an exclude leaves every secret name out
    /// (`tar czf - . | ssh host …`). `tar -C dist .` packs `dist`.
    fn archived_secret(
        &self,
        unit: &Unit,
        key: &str,
        written: &HashMap<String, Hit>,
    ) -> Option<Hit> {
        let archive = archive(unit, key)?;
        if !(archive.whole && archive.to.iter().all(|to| to == "-")) {
            return None;
        }
        archive.members.iter().find_map(|member| {
            self.secret_named_by_given_writes(unit, member, Lookup::FOLDER, written)
                .or_else(|| {
                    (!archive.leaves_out)
                        .then(|| self.hit_if_holds_workspace(unit, member))
                        .flatten()
                })
        })
    }

    /// Returns `unit` with words under an unknown folder read by the name they end in.
    ///
    /// The folder is dynamic (see [`crate::detect::named`]). So `curl -T
    /// "$PWD/.env"` sends `.env`. The folder may be the home folder, so a
    /// name that is a secret there is read as there: `"$x/.ssh/id_rsa"` is
    /// `~/.ssh/id_rsa`. So is the file an option names after its `=`
    /// (`--post-file=$x/.ssh/id_rsa`). In PowerShell that is
    /// `--post-file=$x\.ssh\id_rsa`, which its walk reads so.
    ///
    /// A word that is a share of a dynamic server (`\\%X%\\C$\\x`) may be this
    /// machine's disk, and is taken as the drive's path.
    pub(super) fn unit_with_unknown_folders_named<'u>(&self, unit: &'u Unit) -> Cow<'u, Unit> {
        let named = self.unit_with_words_named(unit);
        if unit.shell == Shell::Posix && !self.split.on_windows() {
            return named;
        }
        // A dynamic folder below the share is the drive's, and a key below it a
        // key in the home folder, which that folder may be
        // (`\\%X%\C$\%Y%\.ssh\id_rsa`).
        let shares: Vec<Option<Arg>> = named
            .args
            .iter()
            .map(|arg| {
                let drive = crate::path::share_on_unknown_server(arg, unit.shell)?;
                Some(match drive {
                    Arg::Unknown(_) => self
                        .home_path_of(
                            &drive,
                            unit.shell,
                            unit.standing.dotglob,
                            crate::detect::secrets::Via::Plain,
                        )
                        .unwrap_or(drive),
                    known => known,
                })
            })
            .collect();
        if shares.iter().all(Option::is_none) {
            return named;
        }
        let args = named
            .args
            .iter()
            .zip(shares)
            .map(|(arg, share)| share.unwrap_or_else(|| arg.clone()))
            .collect();
        Cow::Owned(Unit {
            args,
            ..Unit::clone(&named)
        })
    }

    /// Returns `unit` with each value that may be empty dropped from its words.
    ///
    /// A value inside a name may be empty when the line runs (see
    /// [`crate::path::emptied`]). So `scp ~/.ssh$Y/id_rsa h:` sends
    /// `~/.ssh/id_rsa` when `Y` is not set. It is `None` when no word holds
    /// such a value.
    pub(super) fn unit_with_empty_values_dropped(unit: &Unit) -> Option<Unit> {
        let mut changed = false;
        let args = unit
            .args
            .iter()
            .map(|arg| match crate::path::emptied(arg, unit.shell) {
                Some(emptied @ Arg::Known(_)) => {
                    changed = true;
                    emptied
                }
                _ => arg.clone(),
            })
            .collect();
        changed.then(|| Unit {
            args,
            ..Unit::clone(unit)
        })
    }

    /// Returns `hit` with its target named as its word is written, and with that word.
    ///
    /// `hit` was found in a word of `unit`, read as [`Self::unit_with_empty_values_dropped`] reads it.
    /// The target is named as written (`~/.ssh$Y/id_rsa`, not `~/.ssh/id_rsa`).
    pub(super) fn name_hit_as_written(&self, unit: &Unit, hit: Hit) -> Hit {
        for arg in &unit.args {
            let Some(Arg::Known(emptied)) = crate::path::emptied(arg, unit.shell) else {
                continue;
            };
            let Arg::Template { text, source, .. } = arg else {
                continue;
            };
            // What stands before the file in the word (`@`, `-T`, `f=@`),
            // the same in the word as it is written.
            let Some(prefix) = emptied.strip_suffix(hit.target.as_str()) else {
                continue;
            };
            let Some(part) = text.strip_prefix(prefix) else {
                continue;
            };
            return Hit {
                target: crate::words::expansions::as_written(part, text, source),
                from: self.word_of(arg),
                ..hit
            };
        }
        hit
    }

    /// Returns `unit` with each word read by the name it ends in.
    ///
    /// See [`Self::unit_with_unknown_folders_named`].
    fn unit_with_words_named<'u>(&self, unit: &'u Unit) -> Cow<'u, Unit> {
        let curl = unit.key().as_deref() == Some("curl");
        let aws = unit.key().as_deref() == Some("aws");
        let names: Vec<Option<Arg>> = unit
            .args
            .iter()
            .enumerate()
            .map(|(at, arg)| {
                let arg = &*self.resolver.slashed(arg, unit.shell);
                // A file the AWS command line reads is named after its
                // scheme, which is read where the upload is judged.
                if aws.then(|| aws_file(arg)).flatten().is_some() {
                    return None;
                }
                // A key below a dynamic folder is a key in the home folder,
                // which that folder may be. For curl, a value an option reads a
                // file from is read as the option reads it.
                let via = if curl {
                    crate::detect::secrets::Via::Curl(
                        at.checked_sub(1)
                            .and_then(|before| unit.args.get(before))
                            .and_then(Arg::known)
                            .and_then(crate::detect::secrets::curl_kind),
                    )
                } else {
                    crate::detect::secrets::Via::Plain
                };
                if let Some(home) = self.home_path_of(arg, unit.shell, unit.standing.dotglob, via) {
                    return Some(home);
                }
                // A word of cmd has no name to read, only a key below it.
                let name = crate::detect::named_in_unknown_folder(arg)
                    .filter(|_| unit.shell != Shell::Cmd)?;
                let text = name.known()?;
                // An option with the file attached (`--post-file=$d/.env`)
                // names it after its `=`.
                let (option, path) = crate::unit::attached(text).unwrap_or(("", text));
                let equals = if option.is_empty() { "" } else { "=" };
                let separator = if unit.shell == Shell::Posix {
                    '/'
                } else {
                    '\\'
                };
                let home = Arg::Known(format!("~{separator}{path}"));
                let secret = !path.starts_with(['/', '\\', '~'])
                    && self.secret_words_of_place(unit, &home).is_some();
                Some(if secret {
                    Arg::Known(format!("{option}{equals}~{separator}{path}"))
                } else {
                    name
                })
            })
            .collect();
        if names.iter().all(Option::is_none) {
            return Cow::Borrowed(unit);
        }
        let args = unit
            .args
            .iter()
            .zip(names)
            .map(|(arg, name)| name.unwrap_or_else(|| arg.clone()))
            .collect();
        Cow::Owned(Unit {
            args,
            ..Unit::clone(unit)
        })
    }

    /// Returns the words of the key or the credential `arg` is, as its place says.
    ///
    /// It is one core knows, or one the caller named. A path under a folder the
    /// caller protects is `Protected` to core, which hides the key it is. So
    /// core's own words for it are asked for apart (`named_secret`).
    fn secret_words_of_place(&self, unit: &Unit, arg: &Arg) -> Option<Cow<'static, str>> {
        match self.landing_of(unit.shell, unit.scope(), arg, Access::Item) {
            Place::Sensitive(words, Sensitivity::Secret) => Some(words),
            Place::Protected(_) => self.resolver.named_secret(None, arg, unit.shell),
            Place::Sensitive(_, Sensitivity::Startup | Sensitivity::History)
            | Place::Inside
            | Place::Temp { .. }
            | Place::Null
            | Place::Session(_)
            | Place::Workspace { .. }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Registry
            | Place::Disk
            | Place::Outside
            | Place::Unknown => None,
        }
    }

    /// Returns the secret `arg` names, when it names one (see
    /// [`Self::secret_named_by_given_writes`]).
    ///
    /// The files the line wrote from a secret count too.
    pub(super) fn secret_named_by(&self, unit: &Unit, arg: &Arg, lookup: Lookup) -> Option<Hit> {
        self.secret_named_by_given_writes(unit, arg, lookup, &self.secret_flow.written)
    }

    /// Returns the secret `arg` names, when it names one, looked up as `lookup` says.
    ///
    /// A file in `written` holds the secret it was written from.
    pub(super) fn secret_named_by_given_writes(
        &self,
        unit: &Unit,
        arg: &Arg,
        lookup: Lookup,
        written: &HashMap<String, Hit>,
    ) -> Option<Hit> {
        let Lookup { home, glob } = lookup;
        let from = self.word_of(arg);
        // A brace list the shell spells out hands the program each word it
        // makes (`scp ~/.ssh/id_rsa{,.pub} host:`). Each is read, as the read
        // rule reads them, and a secret among them is the word's.
        // The program curl reads its own lists in `-T` (see `curl_glob`),
        // which `-g` turns off, and the guard cannot tell a quoted list from a
        // bare one.
        if glob && unit.shell == Shell::Posix && unit.key().as_deref() != Some("curl") {
            if let Some(list) = crate::detect::secrets::brace_words(arg, self.split) {
                let target = arg.text().to_string();
                return list
                    .iter()
                    .find_map(|word| self.secret_named_by_given_writes(unit, word, lookup, written))
                    .map(|hit| Hit {
                        target: target.clone(),
                        from,
                        ..hit
                    });
            }
        }
        // A value inside the word may be empty when it runs, as a variable the
        // shell has not set is. So the word is also the path without it
        // (`~/.ssh$Y/id_rsa` is `~/.ssh/id_rsa`).
        if let Some(emptied) = crate::path::emptied(arg, unit.shell) {
            if let Some(hit) = self.secret_named_by_given_writes(unit, &emptied, lookup, written) {
                return Some(Hit {
                    target: arg.text().to_string(),
                    from,
                    ..hit
                });
            }
        }
        let behind = self.place_behind_dynamic_folder(unit, arg);
        let arg = behind.as_ref().unwrap_or(arg);
        let text = arg.known().filter(|text| *text != "-")?;
        // A wildcard in the name of a file the shell does not expand is a
        // letter: it names no other secret.
        let last = text.rsplit(['/', '\\']).next().unwrap_or(text);
        let letter = !glob && glob::has_wildcard(last);
        let named = self.secret_named_by_caller(unit, arg, letter);
        if named.is_none() && letter {
            return None;
        }
        let words = match named {
            Some(words) => Some(words),
            None => match self.words_of_place(unit, arg, text, lookup) {
                PlaceWords::Public => return None,
                PlaceWords::Secret(words) => Some(words),
                PlaceWords::None => None,
            },
        };
        let words = words
            .or_else(|| self.words_through_links(unit, arg, home))
            .or_else(|| self.words_written(unit, arg, written))?;
        Some(Hit {
            words,
            target: text.to_string(),
            from,
        })
    }

    /// Returns the place `arg` stands for, when a folder in it is dynamic.
    ///
    /// It is `None` when it is the place as written.
    fn place_behind_dynamic_folder(&self, unit: &Unit, arg: &Arg) -> Option<Arg> {
        // A share of a dynamic server may be this machine's disk: the path
        // after it is that drive's.
        let share = (unit.shell != Shell::Posix || self.split.on_windows())
            .then(|| crate::path::share_on_unknown_server(arg, unit.shell))
            .flatten();
        let arg = share.as_ref().unwrap_or(arg);
        // A key below a dynamic folder is a key in the home folder, which
        // that folder may be.
        let homed = self.home_path_of(
            arg,
            unit.shell,
            unit.standing.dotglob,
            crate::detect::secrets::Via::Plain,
        );
        let arg = homed.as_ref().unwrap_or(arg);
        crate::detect::named_in_unknown_folder(&self.resolver.slashed(arg, unit.shell))
            .or(homed)
            .or(share)
    }

    /// Returns the secret the caller named in the word, read before a look-alike name.
    ///
    /// It is read even where the place is protected too, as the name written
    /// (`-d @sec[prod].json`). After a `cd` the guard cannot follow, a name may
    /// be one wherever it is.
    ///
    /// A `letter` is a wildcard the shell does not expand: it names no other
    /// secret. These are dynamic:
    ///
    /// - a link through more links than any system follows
    /// - a link the caller could not read
    /// - a link past the work a line may spend
    fn secret_named_by_caller(
        &self,
        unit: &Unit,
        arg: &Arg,
        letter: bool,
    ) -> Option<Cow<'static, str>> {
        let named = self
            .resolver
            .named_secret(unit.dir.as_deref(), arg, unit.shell)
            .or_else(|| {
                (!letter)
                    .then(|| {
                        self.resolver.named_from_unknown_folder(
                            unit.dir.as_deref(),
                            arg,
                            unit.shell,
                            unit.standing.dotglob,
                        )
                    })
                    .flatten()
            });
        if named.is_none() && !letter && self.resolver.lost(unit.dir.as_deref(), arg, unit.shell) {
            return Some(Cow::Borrowed(LOST));
        }
        named
    }

    /// Returns what the word is by its text and its place.
    ///
    /// It is the environment, a secret by its name, or a secret place. Or it is
    /// a public key, which is no secret at all.
    fn words_of_place(&self, unit: &Unit, arg: &Arg, text: &str, lookup: Lookup) -> PlaceWords {
        let Lookup { home, glob } = lookup;
        if is_environ(text) {
            return PlaceWords::Secret(Cow::Borrowed(ENVIRONMENT));
        }
        // The name is read by the rules of the shell the word is read in: a
        // Windows one drops a stream and the dots and spaces at its end.
        let (_, read) = self.resolver.respelled(text, unit.shell);
        if let Some(words) = secret_name(
            text,
            read,
            Matching {
                hidden: unit.standing.dotglob,
                glob,
            },
        ) {
            return PlaceWords::Secret(Cow::Borrowed(words));
        }
        if public_key(text) {
            return PlaceWords::Public;
        }
        let place = self.landing_of(unit.shell, unit.scope(), arg, Access::Item);
        let words = match place {
            Place::Sensitive(words, Sensitivity::Secret) => Some(words),
            Place::Home { .. } if home => Some(Cow::Borrowed(HOME)),
            Place::Top(TopKind::DiskRoot) if home => Some(Cow::Borrowed(HOME)),
            Place::Inside
            | Place::Temp { .. }
            | Place::Null
            | Place::Session(_)
            | Place::Workspace { .. }
            | Place::Home { .. }
            | Place::Top(_)
            | Place::Sensitive(..)
            | Place::Protected(_)
            | Place::Registry
            | Place::Disk
            | Place::Outside
            | Place::Unknown => {
                let is_pattern =
                    (glob || matches!(place, Place::Protected(_))) && glob::has_wildcard(text);
                self.words_of_pattern(unit, arg, is_pattern)
            }
        };
        words.map_or(PlaceWords::None, PlaceWords::Secret)
    }

    /// Returns a secret a pattern the shell expands can pick, as for a read.
    ///
    /// The pattern picks it where its folder's place does not say (`keys/*`,
    /// `~/.netr*`). A protected one is among them.
    ///
    /// A pattern in a protected path is read so wherever it is written, as its
    /// place says (`curl -d @.*/.*/.ssh/id_rsa`). From a dynamic folder, a name
    /// may be one in the home folder, which that folder may be.
    fn words_of_pattern(
        &self,
        unit: &Unit,
        arg: &Arg,
        is_pattern: bool,
    ) -> Option<Cow<'static, str>> {
        let windows = unit.shell != Shell::Posix || self.split.on_windows();
        is_pattern
            .then(|| {
                self.resolver.picks_secret(
                    unit.dir.as_deref(),
                    arg,
                    unit.shell,
                    unit.standing.dotglob,
                )
            })
            .flatten()
            .or_else(|| {
                let folder = unit
                    .dir
                    .as_deref()
                    .map(|dir| self.resolver.slashed(dir, unit.shell));
                let name = self.resolver.slashed(arg, unit.shell);
                crate::path::in_unknown_folders(folder.as_deref(), &name, unit.shell, windows)
                    .iter()
                    .find_map(|homed| {
                        self.secret_words_of_place(unit, homed).or_else(|| {
                            self.resolver
                                .system_secret_from_unknown_folder(homed, unit.shell)
                        })
                    })
            })
            // The read rule's own lookup. A Windows name the spelling does not
            // settle (a stream, a part that ends in a space or a dot) is the
            // file it is a name of. So is a device path a POSIX line on
            // Windows passes on.
            .or_else(|| {
                windows
                    .then(|| {
                        self.resolver.secret(
                            unit.dir.as_deref(),
                            arg,
                            unit.shell,
                            unit.standing.dotglob,
                        )
                    })
                    .flatten()
            })
    }

    /// Returns what a folder copied whole holds when the tool follows links.
    ///
    /// The tool follows the links it meets (`scp -r`, `rsync -L`). The folder
    /// then holds what the links below it land on.
    fn words_through_links(&self, unit: &Unit, arg: &Arg, home: bool) -> Option<Cow<'static, str>> {
        let follows = home
            && self.copy_follows_links.get().unwrap_or_else(|| {
                unit.key()
                    .is_some_and(|key| crate::effect::follows_links(unit, &key))
            });
        follows
            .then(|| self.resolver.linked(unit.dir.as_deref(), arg, unit.shell))
            .flatten()
    }

    /// Returns the secret's words when `arg` is a file the line wrote a secret to.
    fn words_written(
        &self,
        unit: &Unit,
        arg: &Arg,
        written: &HashMap<String, Hit>,
    ) -> Option<Cow<'static, str>> {
        if written.is_empty() {
            return None;
        }
        let key = self
            .resolver
            .file_key(unit.dir.as_deref(), arg, unit.shell)?;
        written.get(&key).map(|hit| hit.words.clone())
    }

    /// Returns a folder that holds the workspace, which may hold an `.env` file.
    pub(super) fn hit_if_holds_workspace(&self, unit: &Unit, arg: &Arg) -> Option<Hit> {
        let text = arg.known()?;
        matches!(
            self.landing_of(unit.shell, unit.scope(), arg, Access::Item),
            Place::Workspace { .. }
        )
        .then(|| Hit {
            words: Cow::Borrowed(WORKSPACE),
            target: text.to_string(),
            from: self.word_of(arg),
        })
    }
}

/// Returns what `gpg --export-secret-keys` (or `--export-secret-subkeys`) is told to print.
///
/// It prints the private keys of the keyring, which no path names.
fn exports_secret_keys(unit: &Unit, key: &str) -> Option<String> {
    if !matches!(key, "gpg" | "gpg2") {
        return None;
    }
    unit.args
        .iter()
        .filter_map(Arg::known)
        .find(|text| text.starts_with("--export-secret-"))
        .map(str::to_string)
}

/// Returns a secret a variable the unit's arguments read holds (see [`Unit::variables`]).
pub(super) fn mentions(unit: &Unit, held: &HashMap<String, Hit>) -> Option<Hit> {
    if held.is_empty() {
        return None;
    }
    unit.variables()
        .iter()
        .find_map(|name| held.get(name).cloned())
}

/// Returns a secret that a variable in `text` holds.
///
/// `text` is an expansion the guard cannot resolve. It names the variable as
/// `$k`, `"$k"` or `${k}`, but not as `$key`.
pub(super) fn text_mentions(text: &str, held: &HashMap<String, Hit>) -> Option<Hit> {
    if held.is_empty() {
        return None;
    }
    referenced(text)
        .iter()
        .find_map(|name| held.get(name).cloned())
}

/// Returns whether `unit` prints the whole environment.
///
/// Such programs are `env`, `printenv`, `set`, `export -p`, `declare -x` and
/// PowerShell's `Get-ChildItem env:`.
fn dumps_environment(unit: &Unit, key: &str) -> bool {
    let args = unit.args.as_slice();
    let none = operands(args, &[]).is_empty();
    match (unit.shell, key) {
        (Shell::Posix, "env") => true,
        (Shell::Posix, "printenv") => none,
        (Shell::Posix, "set") => args.is_empty(),
        (Shell::Posix, "export") => none,
        (Shell::Posix, "declare" | "typeset") => {
            none && (has_flag(args, Some('p'), None) || has_flag(args, Some('x'), None))
        }
        // `env:`, `env:\`, `env:*`, and a wildcard that may match many
        // (`env:AWS*`), listed or printed (`Get-Content env:*`).
        (
            Shell::PowerShell,
            "get-childitem" | "get-item" | "get-content" | "gc" | "cat" | "type",
        ) => args.iter().any(|arg| {
            arg.known().is_some_and(|text| {
                text.to_ascii_lowercase()
                    .strip_prefix("env:")
                    .is_some_and(|rest| {
                        let rest = rest.trim_matches(['\\', '/']);
                        rest.is_empty() || glob::has_wildcard(rest)
                    })
            })
        }),
        _ => false,
    }
}

/// Says whether `text` is `/proc/self/environ` or the like: the environment, as a file.
fn is_environ(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.starts_with("/proc/") && lower.ends_with("/environ")
}

/// Returns a public key is meant to be shared.
fn public_key(text: &str) -> bool {
    text.to_ascii_lowercase().ends_with(".pub")
}

/// Returns the secret a file's name says it holds:
///
/// - an `.env` file (`.env`, `.env.local`, `config/.env.production`,
///   `prod.env`)
/// - an `.envrc`
/// - a shell's or a prompt's history
/// - when the shell expands it (`glob`), a pattern that can name an `.env` or
///   `.envrc` file
///
/// Not a folder, a template (`.env.example`, `example.env`) or an encrypted
/// copy (`.env.gpg`, `.env.vault`). Those are made to be committed or sent.
fn secret_name(text: &str, shell: Shell, matching: Matching) -> Option<&'static str> {
    let Matching { hidden, glob } = matching;
    let windows = shell != Shell::Posix;
    let separators: &[char] = if windows { &['/', '\\'] } else { &['/'] };
    if text.ends_with(separators) {
        return None;
    }
    let name = text.rsplit(separators).next().unwrap_or(text);
    // Windows reads `.env.`, `.env ` and `.env:stream` as `.env`.
    let name = if windows {
        name.split(':')
            .next()
            .unwrap_or(name)
            .trim_end_matches(['.', ' '])
    } else {
        name
    };
    if glob::has_wildcard(name) {
        // A wildcard in a name the shell does not expand is a letter.
        if !glob {
            return None;
        }
        let flavour = if windows {
            Flavour::Windows
        } else {
            Flavour::Posix
        };
        let matches = |file: &str| glob::matches(name, file, flavour, hidden);
        return if matches(".env") || matches(".env.local") {
            Some(DOTENV)
        } else if matches(".envrc") {
            Some(ENVRC)
        } else {
            None
        };
    }
    let lower = name.to_ascii_lowercase();
    if lower == ".envrc" {
        return Some(ENVRC);
    }
    if HISTORIES.contains(&lower.as_str()) {
        return Some(HISTORY);
    }
    let encrypted = lower
        .rsplit_once('.')
        .is_some_and(|(_, extension)| ENCRYPTED.contains(&extension));
    let dotenv = match lower.strip_prefix(".env") {
        Some("") => true,
        Some(rest) => rest
            .strip_prefix('.')
            .is_some_and(|suffix| !TEMPLATES.contains(&suffix) && !encrypted),
        None => lower
            .strip_suffix(".env")
            .is_some_and(|stem| !stem.is_empty() && !TEMPLATES.contains(&stem)),
    };
    dotenv.then_some(DOTENV)
}

/// What a word's text and place tell about the secret it names.
enum PlaceWords {
    /// A secret, told in these words.
    Secret(Cow<'static, str>),
    /// A public key, which no rule keeps.
    Public,
    /// No secret.
    None,
}
