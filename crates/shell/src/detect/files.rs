//! The rules about files: what a line deletes, moves, copies and writes.

use super::{
    certutil_writes, dd_outputs, downloads_to, formats_from_files, hidden_matches, logged_to,
    or_here, sources_and_destination, Checker, Pattern, CONTENTS, COPY_VALUED,
};
use crate::launch::{find_may_act_on, find_outputs, find_targets, find_unread_primary, perl_edits};
use crate::path::{self, Access, Place};
use crate::powershell::{
    Param, Params, CLEAR_CONTENT, EXPORT_CLIXML, EXPORT_CSV, FOREACH_OBJECT, NEW_ITEM, OUT_FILE,
    SET_CONTENT, TEE_OBJECT,
};
use crate::unit::{
    could_be, flagged, has_flag, has_switch, may_be_option, operands, operands_split,
    option_values, plain, switch_names, switch_value, unread_option, Arg, Flagged, Scope, Unit,
};
use crate::{Rule, Shell};
use milo_guards_core::spelling::{glob, verbatim};
use milo_guards_core::Flavour;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

impl Checker<'_> {
    /// A write to a key, a credential or a file a tool runs on its own below
    /// a folder only known when it runs (`of=$X/.ssh/authorized_keys`) is a
    /// write to that file in the home directory, which the folder may be: the
    /// finding says so, in the words of the place, as a read of the key does.
    /// Whether it found one. A name that is no such file (`of=$X/out`) is not.
    pub(super) fn written_in_home(&mut self, shell: Shell, scope: Scope<'_>, file: &Arg) -> bool {
        let windows = shell != Shell::Posix || self.split.on_windows();
        for home in Self::home_places(file, shell, windows) {
            let place = self
                .resolver
                .place_into(None, &home, shell, scope.hidden, Access::Content);
            // A path under a folder the caller protects is `Protected` to
            // core, which hides a key it is: the write keeps the caller's
            // words, as a write of the key written out does.
            let words = match place {
                Place::Sensitive(words, _) => Some(words),
                Place::Protected(words) => self
                    .resolver
                    .named_secret(None, &home, shell)
                    .map(|_| words),
                _ => None,
            };
            if let Some(words) = words {
                self.add(Rule::Overwrite, format!("writes to {words}"), Some(&home));
                return true;
            }
        }
        false
    }

    /// Deleting, moving, copying and writing files.
    #[expect(
        clippy::too_many_lines,
        reason = "a table of programs, one arm each, read top to bottom"
    )]
    pub(super) fn files(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        match key {
            // Deleting.
            // `rm` and `unlink` delete a link they are given; `srm`
            // overwrites what it points to first.
            "rm" | "unlink" if shell == Shell::Posix => {
                self.delete_link(unit, &operands(args, &[]), "deletes");
            }
            "rm" | "unlink" | "srm" => self.delete(unit, &operands(args, &[]), "deletes"),
            // Sysinternals' secure delete overwrites what it deletes, and
            // with `-z` or `-c` the free space of a drive.
            "sdelete" | "sdelete64" => {
                let (targets, free) = sdelete(args);
                if free {
                    self.add(
                        Rule::WipeDisk,
                        super::system::FREE_SPACE,
                        targets.first().copied(),
                    );
                } else {
                    self.delete(unit, &targets, "deletes");
                }
            }
            "shred" => self.delete(
                unit,
                &operands_split(args, &["-n", "-s", "--iterations", "--size"], shell),
                "shreds",
            ),
            // Delete tools that come as packages (`npx rimraf dist`): the
            // paths are the operands, as for `rm`. `del --dry-run` only lists.
            "rimraf" | "del-cli" | "premove" | "rmrf" | "del"
                if key != "del" || shell == Shell::Posix =>
            {
                let dry = matches!(key, "del" | "del-cli") && has_flag(args, None, Some("dry-run"));
                if !dry {
                    self.delete(unit, &operands(args, &[]), "deletes");
                }
            }
            // An argument only known when it runs that may be the option
            // that deletes (`-delete`, `--delete`, `/MIR`) or edits in place
            // (`-i`) is taken as given, and the finding says it may: one
            // that may split into words, one that starts with `-`, and in
            // find's expression any that is not a test's value.
            "find" if shell == Shell::Posix => {
                let flagged = Flagged::of(
                    args.iter().any(|arg| arg.known() == Some("-delete")),
                    unread_option(args, shell) || find_unread_primary(args),
                );
                // `-delete` removes a file or an empty folder, never what a
                // folder holds: a protected file whose name the search never
                // acts on is not among what it deletes.
                self.flagged(flagged, |checker| {
                    let found = find_targets(args);
                    let picks = find_may_act_on(args);
                    checker.delete_found(
                        unit,
                        &found.iter().collect::<Vec<_>>(),
                        "deletes",
                        &picks,
                    );
                });
                // `find -L` follows the links it meets: what `-delete`
                // removes below a folder includes what the links the caller
                // names there land on.
                let follows = args
                    .iter()
                    .any(|arg| matches!(arg.known(), Some("-L" | "-follow") | None));
                if follows && args.iter().any(|arg| arg.known() == Some("-delete")) {
                    for target in &crate::launch::find_starts(args) {
                        if let Some(words) =
                            self.resolver.linked(unit.dir.as_deref(), target, shell)
                        {
                            self.add(Rule::Delete, format!("deletes {words}"), Some(target));
                        }
                    }
                }
                // `-fprint FILE` and its kin write the file as `>` would,
                // and `-fprintf FILE FORMAT` writes any text it is given.
                for file in find_outputs(args) {
                    self.write(shell, unit.scope(), file, "writes to");
                }
            }
            "del" | "erase" if shell == Shell::Cmd => {
                let targets = builtin(key, args);
                let search = has_switch(args, "s");
                for target in &targets {
                    let before = self.found.len();
                    self.delete(unit, &[target.as_ref()], "deletes");
                    // `/s` deletes the names that match in every folder
                    // below too, as a search finds them (`del /s *.yaml`).
                    if search && self.found.len() == before {
                        if let Some(text) = target.known() {
                            let at = text.rfind(['/', '\\', ':']).map_or(0, |at| at + 1);
                            let found = path::found_in(&folder_of(&text[..at]));
                            self.delete(unit, &[&Arg::Known(found)], "deletes");
                        }
                    }
                }
                if search {
                    let targets: Vec<Arg> = targets.into_iter().map(Cow::into_owned).collect();
                    self.search_deletes(unit, &targets);
                }
            }
            "rd" | "rmdir" if shell == Shell::Cmd && has_switch(args, "s") => {
                let targets = builtin(key, args);
                let targets: Vec<&Arg> = targets.iter().map(AsRef::as_ref).collect();
                // `rd /s` of a junction removes the junction, not what it
                // points to.
                self.delete_link(unit, &targets, "deletes");
            }
            "remove-item" => {
                let params = Params::read(args);
                let mut targets: Vec<&Arg> = params
                    .values(&["path", "literalpath"])
                    .into_iter()
                    .flat_map(|value| unit.list(value).unwrap_or_else(|| vec![value]))
                    .collect();
                targets.extend(free(unit, &params));
                if targets.is_empty() && from_pipe(unit) {
                    self.delete(unit, &[&Arg::Input], "deletes");
                } else {
                    let mut targets = narrowed(unit, &params, dedup(targets));
                    // With `-Recurse`, a wildcard path's last part matches in
                    // every folder below (`Remove-Item *.yaml -Recurse`).
                    if params
                        .named
                        .iter()
                        .any(|(name, _)| "recurse".starts_with(name.as_str()))
                    {
                        let below: Vec<Arg> = targets
                            .iter()
                            .filter_map(|target| target.known())
                            .filter(|text| glob::has_wildcard(text))
                            .map(|text| Arg::Known(path::found_below(text)))
                            .collect();
                        targets.extend(below.into_iter().map(Cow::Owned));
                    }
                    let targets: Vec<&Arg> = targets.iter().map(AsRef::as_ref).collect();
                    self.delete(unit, &targets, "deletes");
                }
            }
            "patch" => self.patch(unit),
            "clear-recyclebin" => self.add(Rule::Delete, "empties the recycle bin", None),

            // Moving and copying: what is moved away, and where it lands.
            "mv" if shell != Shell::PowerShell => {
                let (sources, destination) =
                    sources_and_destination(args, &["-S", "--suffix"], shell);
                if shell == Shell::Posix {
                    self.move_link(unit, &sources, "moves");
                } else {
                    self.move_away(unit, &sources, "moves");
                }
                if let Some(destination) = destination {
                    self.copy_to(
                        shell,
                        unit.scope(),
                        &leaves(unit, &sources),
                        &destination,
                        false,
                    );
                }
            }
            "cp" | "install" if shell != Shell::PowerShell => {
                let recursive = key == "cp"
                    && (has_flag(args, Some('r'), Some("recursive"))
                        || has_flag(args, Some('R'), None)
                        || has_flag(args, Some('a'), Some("archive")));
                if let (sources, Some(destination)) =
                    sources_and_destination(args, &COPY_VALUED, shell)
                {
                    let leaves = leaves(unit, &sources);
                    self.copy_to(shell, unit.scope(), &leaves, &destination, recursive);
                }
            }
            "ln" if shell != Shell::PowerShell => {
                // A link reaches its target through a name inside the
                // workspace, so a later write or delete of the link lands on
                // whatever it points at.
                let (sources, destination) =
                    sources_and_destination(args, &["-S", "--suffix"], shell);
                for source in &sources {
                    self.links_to(shell, unit.scope(), source);
                }
                if let Some(destination) = destination {
                    self.copy_to(
                        shell,
                        unit.scope(),
                        &leaves(unit, &sources),
                        &destination,
                        false,
                    );
                }
            }
            "copy" | "xcopy" | "move" if shell == Shell::Cmd => {
                // `xcopy /exclude:list.txt` names a file of strings to skip,
                // which it reads: no operand.
                let kept = args
                    .iter()
                    .filter(|arg| key != "xcopy" || !valued(arg, &["exclude"]));
                let operands = builtin(key, kept);
                let mut operands: Vec<&Arg> = operands.iter().map(AsRef::as_ref).collect();
                if key == "move" && operands.len() >= 2 {
                    self.move_away(unit, &operands[..operands.len() - 1], "moves");
                }
                // `copy` and `xcopy` given only a source copy it into the
                // folder the line is in.
                let here = Arg::Known(".".to_string());
                if key != "move" && operands.len() == 1 {
                    operands.push(&here);
                }
                if operands.len() >= 2 {
                    if let Some(destination) = operands.last() {
                        let recursive =
                            key == "xcopy" && (has_switch(args, "s") || has_switch(args, "e"));
                        let sources = &operands[..operands.len() - 1];
                        let leaves = leaves(unit, sources);
                        self.copy_to(shell, unit.scope(), &leaves, destination, recursive);
                    }
                }
            }
            "robocopy" => {
                // A log or a job file it writes, and a job file it reads, are
                // switches with a value, not folders or files to copy.
                // A value known only when it runs (`/LOG:%X%`) is a write to
                // a place known only then.
                for arg in args {
                    let Some(text) = written(arg) else {
                        continue;
                    };
                    let text = text.as_ref();
                    let known = arg.known().is_some();
                    let file = |value: String| {
                        if known {
                            Arg::Known(value)
                        } else {
                            Arg::Unknown(value)
                        }
                    };
                    if let Some(value) = switch_value(text, &ROBOCOPY_LOGS) {
                        let log = file(value.to_string());
                        self.write(shell, unit.scope(), &log, "writes a log to");
                    }
                    if let Some(value) = switch_value(text, &["save"]) {
                        let job = file(format!("{value}.rcj"));
                        self.write(shell, unit.scope(), &job, "writes to");
                    }
                }
                // A job file holds folders and switches of its own, which the
                // guard never sees.
                if let Some(job) = args.iter().find(|arg| valued(arg, &["job"])) {
                    self.add(
                        Rule::Unknown,
                        "copies by a job file the guard does not read",
                        Some(job),
                    );
                }
                let operands: Vec<&Arg> = plain(args)
                    .into_iter()
                    .filter(|arg| !valued(arg, &ROBOCOPY_LOGS) && !valued(arg, &["save", "job"]))
                    .collect();
                if let Some(destination) = operands.get(1) {
                    let flagged = Flagged::of(
                        has_switch(args, "mir") || has_switch(args, "purge"),
                        unread_option(args, shell),
                    );
                    self.flagged(flagged, |checker| {
                        checker.delete(unit, &[destination], "deletes files in");
                    });
                    // `/MOV` and `/MOVE` delete each file of the first folder
                    // once it is copied.
                    if has_switch(args, "mov") || has_switch(args, "move") {
                        self.move_away(unit, &operands[..1], "moves");
                    }
                    // What it names after the two folders is what it copies;
                    // with none, every file of the first.
                    let named: Vec<String> = leaves(unit, &operands[2..])
                        .into_iter()
                        .filter(|leaf| *leaf != CONTENTS)
                        .collect();
                    let leaves = if named.is_empty() {
                        vec!["*".to_string()]
                    } else {
                        named
                    };
                    let recursive =
                        has_switch(args, "e") || has_switch(args, "s") || has_switch(args, "mir");
                    self.copy_to(shell, unit.scope(), &leaves, destination, recursive);
                }
            }
            "rsync" => {
                let operands = rsync_operands(args);
                // `--remove-source-files` deletes each file it has sent, on
                // this machine or on the one a source is on.
                if operands.len() >= 2
                    && args.iter().any(|arg| {
                        matches!(
                            arg.known(),
                            Some("--remove-source-files" | "--remove-sent-files")
                        )
                    })
                {
                    let sources = &operands[..operands.len() - 1];
                    let (away, here): (Vec<&Arg>, Vec<&Arg>) =
                        sources.iter().copied().partition(|source| remote(source));
                    for source in away {
                        self.add(
                            Rule::Delete,
                            "deletes files on another machine",
                            Some(source),
                        );
                    }
                    self.delete(unit, &here, "deletes");
                }
                if operands.len() >= 2 {
                    if let Some(destination) =
                        operands.last().filter(|destination| !remote(destination))
                    {
                        let flagged = Flagged::of(
                            args.iter().any(|arg| {
                                arg.known().is_some_and(|text| text.starts_with("--delete"))
                            }),
                            may_be_option(args, shell, |start| {
                                could_be(start, None, Some("delete"))
                                    || start.starts_with("--delete")
                            }),
                        );
                        self.flagged(flagged, |checker| {
                            checker.delete(unit, &[destination], "deletes files in");
                        });
                        let recursive = has_flag(args, Some('r'), Some("recursive"))
                            || has_flag(args, Some('a'), Some("archive"));
                        let sources = &operands[..operands.len() - 1];
                        let leaves = leaves(unit, sources);
                        self.copy_to(shell, unit.scope(), &leaves, destination, recursive);
                    }
                }
            }
            "copy-item" | "move-item" => self.copy_item(unit, key),
            "foreach-object" if shell == Shell::PowerShell && from_pipe(unit) => {
                self.file_method(unit);
            }

            // Renaming: the new name is a name in the source's folder, and
            // that is where the file lands.
            "rename-item" if shell == Shell::PowerShell => {
                // `-NewName` (and what abbreviates it) is read as `-Name`,
                // which takes a value: the shared list of value parameters
                // is not changed for one cmdlet's own.
                let renamed_args: Vec<Arg> = args
                    .iter()
                    .map(|arg| {
                        let named = arg.known().and_then(|text| text.strip_prefix('-'));
                        let (name, colon) = match named {
                            Some(name) => match name.strip_suffix(':') {
                                Some(name) => (name, ":"),
                                None => (name, ""),
                            },
                            None => return arg.clone(),
                        };
                        if name.len() >= 2 && "newname".starts_with(&name.to_ascii_lowercase()) {
                            Arg::Known(format!("-Name{colon}"))
                        } else {
                            arg.clone()
                        }
                    })
                    .collect();
                let params = Params::read(&renamed_args);
                // Every path and positional is the item or the new name; a
                // new name made at run time (`$name`, `($a + 'x')`) after
                // the first positional is not a place of the item, unless the
                // guard cannot tell which is which: a bare `-n` (read as a
                // switch, it leaves its value among the positionals), a
                // `--`, or a splat (`@p` may bind `-Path` or `-NewName`).
                let doubtful =
                    params.named.iter().any(|(name, value)| {
                        value.is_none() && "newname".starts_with(name.as_str())
                    }) || params.ended
                        || splatted(args);
                // What is renamed away is judged as the items the cmdlet
                // works on: a path, else what the stage before lists.
                let mut paths = params.values(&["path", "literalpath"]);
                paths.extend(
                    params
                        .positional
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|(at, arg)| *at == 0 || doubtful || arg.known().is_some())
                        .map(|(_, arg)| arg),
                );
                let items = self.listed_paths(unit, paths);
                self.move_away(unit, &items.iter().collect::<Vec<_>>(), "renames");
                let mut sources = params.values(&["path", "literalpath"]);
                let mut positional = params.positional.iter().copied();
                if sources.is_empty() {
                    sources.extend(positional.next());
                }
                if sources.is_empty() && from_pipe(unit) {
                    sources.push(&Arg::Input);
                }
                let name = params
                    .values(&["name"])
                    .first()
                    .copied()
                    .or_else(|| positional.next());
                self.renamed_to(unit, &sources, name);
                // The new name is a name, not a path; one that holds a
                // separator is also a place the item is moved to.
                if let Some(name) = name.filter(|name| {
                    name.known()
                        .is_some_and(|name| name.contains(['\\', '/', ':']))
                }) {
                    self.write_as(shell, unit.scope(), name, "renames to", Access::Item);
                }
            }
            "ren" | "rename" if shell == Shell::Cmd => {
                let operands = builtin(key, args);
                if let [source, name, ..] = operands.as_slice() {
                    self.rename(unit, &[source.as_ref()], Some(name.as_ref()));
                }
            }
            // `rename` is util-linux's or perl's; the others are only perl's.
            "rename" | "rename.ul" if shell == Shell::Posix => self.rename_files(unit, false),
            "perl-rename" | "prename" | "file-rename" if shell == Shell::Posix => {
                self.rename_files(unit, true);
            }
            // `mklink [/d|/h|/j] link target` makes `link`.
            "mklink" if shell == Shell::Cmd => {
                if let [link, target, ..] = taken(key, args).as_slice() {
                    self.write(shell, unit.scope(), link, "writes to");
                    self.links_to(shell, unit.scope(), target);
                }
            }
            // A registry key or an item of another provider: judged by where
            // its path lands, as `Remove-Item` is.
            "clear-item" | "set-item" => {
                let verb = if key == "clear-item" {
                    "clears"
                } else {
                    "changes"
                };
                let params = Params::read(args);
                // `Set-Item Env:JAVA_HOME 'C:\Program Files\Java'`: on the
                // session's own drives the place after the item is its value,
                // as `-Value` is, and no path.
                let items = item_paths(unit, &params, &["path", "literalpath"]);
                let session = key == "set-item"
                    && !items.is_empty()
                    && items.iter().all(|item| {
                        matches!(
                            self.place(shell, unit.scope(), item, Access::Item),
                            Place::Session(_)
                        )
                    });
                let targets = if session {
                    self.listed_paths(unit, items)
                } else {
                    self.list_items(unit, &params)
                };
                for target in targets {
                    self.write_as(shell, unit.scope(), &target, verb, Access::Item);
                }
            }

            // Unpacking an archive writes into the folder it unpacks to, and
            // packing one writes the archive; packing with
            // `--remove-files`, `-m` or `-sdel` deletes what it packs, as
            // `rar m` does.
            "tar" | "gtar" | "bsdtar" | "7z" | "7za" | "7zr" | "7zz" | "rar" | "zip" => {
                self.archive(unit, key);
                self.pack_and_remove(unit, key);
            }
            "unzip" | "bsdunzip" | "expand-archive" | "compress-archive" | "cpio" | "gcpio"
            | "bsdcpio" | "ditto" | "pax" | "unrar" | "winrar" | "unar" | "jar" | "aunpack"
            | "atool" | "apack" | "arepack" => self.archive(unit, key),
            // `python3 -m zipfile -e a.zip DIR`.
            key if crate::launch::is_python(key) => self.archive(unit, key),
            // A compressor replaces the file it is given with the file it
            // writes.
            key if super::compressors::spec(key, shell).is_some() => self.compress(unit, key),
            // Windows' own `compress` writes its last operand.
            "compress" => self.windows_compress(unit),

            // Writing into files.
            "truncate" => {
                for target in operands(args, &["-s", "--size", "-r", "--reference"]) {
                    self.write(shell, unit.scope(), target, "truncates");
                }
            }
            // Creating a file or folder beyond the workspace: `touch
            // ~/.hushlogin` changes what login does.
            "mkdir" | "touch" | "mkfifo" if shell != Shell::PowerShell => {
                for target in operands(
                    args,
                    &["-m", "--mode", "-r", "--reference", "-d", "--date", "-t"],
                ) {
                    if key == "mkdir" {
                        self.make_folder(shell, unit.scope(), target, Access::Content);
                    } else {
                        self.write(shell, unit.scope(), target, "creates");
                    }
                }
            }
            "md" if shell == Shell::Cmd => {
                for target in taken(key, args) {
                    self.make_folder(shell, unit.scope(), target, Access::Content);
                }
            }
            "sed" | "gsed" => {
                let flagged = flagged(args, shell, Some('i'), Some("in-place"));
                self.flagged(flagged, |checker| {
                    for file in sed_files(args) {
                        checker.write(shell, unit.scope(), file, "edits");
                    }
                });
                // The commands of the script that run a program or write a
                // file; one it cannot split or read is not read.
                let script_args = self.sed_script_args(shell, args);
                let acts = crate::sed::read(&script_args);
                if let Some(script) = acts.runs {
                    self.add(
                        Rule::Unknown,
                        "runs a command the guard does not read",
                        Some(script),
                    );
                }
                if let Some(file) = acts.script_file {
                    self.add(
                        Rule::Unknown,
                        "runs a sed script the guard does not read",
                        Some(file),
                    );
                }
                if let Some(script) = acts.unread {
                    self.add(
                        Rule::Unknown,
                        "runs a sed script the guard cannot read",
                        Some(script),
                    );
                }
                for file in &acts.writes {
                    self.write(shell, unit.scope(), file, "writes to");
                }
            }
            "perl" if shell == Shell::Posix => {
                for file in perl_edits(args).unwrap_or_default() {
                    self.write(shell, unit.scope(), file, "edits");
                }
            }
            "tee" if shell != Shell::PowerShell => {
                for target in operands(args, &[]) {
                    self.write(shell, unit.scope(), target, "writes to");
                }
            }
            "set-content" | "add-content" | "out-file" | "tee-object" | "new-item"
            | "clear-content" => {
                let params = Params::cmdlet(args, content_params(key));
                let mut targets: Vec<Arg> = if key == "new-item" {
                    // Only `-Path` is positional, so with no `-Path` named
                    // every positional is judged (an extra one only makes
                    // the command fail).
                    let mut folders = named_lists(unit, &params, &["path"]);
                    if folders.is_empty() {
                        folders = free(unit, &params);
                    }
                    folders.extend(unit.args.iter().filter(|arg| is_splat(arg)));
                    let folders = dedup(folders);
                    if folders.is_empty() && from_pipe(unit) {
                        self.listed_paths(unit, Vec::new())
                    } else {
                        folders.into_iter().cloned().collect()
                    }
                } else {
                    let files = item_paths(unit, &params, &["path", "literalpath", "filepath"]);
                    // `Out-File` and `Tee-Object` take no path from the
                    // pipeline: what they are handed is what they write.
                    if matches!(key, "out-file" | "tee-object") {
                        files.into_iter().cloned().collect()
                    } else {
                        self.listed_paths(unit, files)
                    }
                };
                let verb = if key == "clear-content" {
                    "empties"
                } else {
                    "writes to"
                };
                // `Out-File` and `Tee-Object` need a file system path. `New-Item`
                // makes a key in the registry, and `Set-Content`, `Add-Content`
                // and `Clear-Content` take an item of the `Env:`, `Variable:`,
                // `Function:` and `Alias:` providers (`Set-Content NUL ...`
                // in `Function:` defines a function named NUL).
                let access = if matches!(key, "out-file" | "tee-object") {
                    Access::Content
                } else {
                    Access::Item
                };
                if key == "new-item" {
                    // With `-Name` the path is optional: no path, or a `$null`
                    // one, makes the item in the folder the line is in.
                    targets = targets.iter().map(or_here).collect();
                    if targets.is_empty() {
                        targets.push(Arg::Known(".".to_string()));
                    }
                    // The item is `Path\Name`, with any `..` in the name
                    // applied, so a device path is never the item itself.
                    // `-Name` is one name: a list given to it is joined
                    // into one, with a space between the items.
                    // Every path with a long name is more text than the line
                    // holds: past that, the item is a path only known when
                    // it runs.
                    if let Some(name) = params.values(&["name"]).first() {
                        let name = one_name(unit, name);
                        targets = if targets.len().saturating_mul(name.text().len()) > MAX_ITEM_TEXT
                        {
                            vec![Arg::Unknown(name.text().to_string())]
                        } else {
                            targets.iter().map(|path| item_path(path, &name)).collect()
                        };
                    }
                }
                let kind = params.values(&["itemtype"]);
                let kind = kind.first().and_then(|kind| kind.known());
                // `New-Item -ItemType Directory` makes a folder, not a file.
                let folder = key == "new-item"
                    && kind.is_some_and(|kind| kind.to_ascii_lowercase().starts_with('d'));
                for target in &targets {
                    if folder {
                        self.make_folder(shell, unit.scope(), target, access);
                    } else {
                        self.write_as(shell, unit.scope(), target, verb, access);
                    }
                }
                // A link reaches what it names, as `ln` does. A type only
                // known when it runs may be a link's. With no `-Value`, the
                // target is what the stage before hands on.
                let link = params.values(&["itemtype"]).first().is_some_and(|kind| {
                    kind.known().is_none_or(|kind| {
                        let kind = kind.to_ascii_lowercase();
                        ["s", "h", "j"].iter().any(|first| kind.starts_with(first))
                    })
                });
                if key == "new-item" && link {
                    let values = params.values(&["value"]);
                    let handed = if values.is_empty() && from_pipe(unit) {
                        self.listed_paths(unit, Vec::new())
                    } else {
                        values.into_iter().cloned().collect()
                    };
                    for value in &handed {
                        self.links_to(shell, unit.scope(), value);
                    }
                }
            }
            "set-itemproperty"
            | "new-itemproperty"
            | "remove-itemproperty"
            | "clear-itemproperty"
            | "rename-itemproperty" => {
                let params = Params::read_property(args);
                let mut targets = params.values(&["path", "literalpath"]);
                // The first positional and every known one are judged; every
                // positional when the guard cannot tell which is the path: a
                // bare named parameter that may take a value (`-n`, read as
                // a switch, leaves its value among the positionals), a `--`
                // or a splat (`@p` may bind `-Path`).
                let doubtful = params.unclear() || params.ended || splatted(args);
                targets.extend(
                    params
                        .positional
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|(at, arg)| *at == 0 || doubtful || arg.known().is_some())
                        .map(|(_, arg)| arg),
                );
                // With no path, the items the stage before hands on.
                for target in self.listed_paths(unit, targets) {
                    self.write_as(shell, unit.scope(), &target, "changes", Access::Item);
                }
            }
            // A value moved or copied between keys: the path, the destination and
            // any argument that may stand for either are judged.
            "copy-itemproperty" | "move-itemproperty" => {
                let params = Params::read(args);
                let mut targets = params.values(&["path", "literalpath", "destination"]);
                targets.extend(params.positional.iter().copied());
                for target in targets {
                    self.write_as(shell, unit.scope(), target, "changes", Access::Item);
                }
            }
            // An output only known when it runs may be a disk: an unknown
            // output of `cp` is a write, and one of `dd` writes over a disk.
            "dd" => {
                for file in dd_outputs(args, shell) {
                    if self.written_in_home(shell, unit.scope(), &file) {
                        continue;
                    }
                    let place = self.place_into(shell, unit.scope(), &file, Access::Content);
                    // Another user's home directory may be kept anywhere, in
                    // `/dev` too.
                    let other = file
                        .known()
                        .is_some_and(|text| self.resolver.other_home(text, shell));
                    if file.known().is_some() && place != Place::Unknown && !other {
                        self.write(shell, unit.scope(), &file, "writes to");
                    } else {
                        self.add(
                            Rule::WipeDisk,
                            "writes over a disk or file only known when it runs",
                            Some(&file),
                        );
                    }
                }
            }
            // In PowerShell the key is `curl` only for the program itself
            // (`curl.exe`): a bare `curl` is `Invoke-WebRequest`.
            "curl" | "wget" => {
                for file in downloads_to(key, args) {
                    self.write(shell, unit.scope(), &file, "writes to");
                }
                // And the files they log to and keep state in: curl's
                // `-D` and `-c`, wget's `-o` and `-a`.
                for file in logged_to(key, args, shell) {
                    self.write(shell, unit.scope(), &file, "writes to");
                }
                // curl's `-K` and wget's `--config` hold options the line
                // does not show: a file to upload, one to write, a URL. So
                // does a file a variable names in front of it (`WGETRC`,
                // `CURL_HOME`'s `.curlrc`), and a wgetrc command `-e` runs
                // that the guard does not read. A `-w @FILE` format is read
                // from a file, as options are.
                let options = super::secrets::option_files(key, args)
                    .into_iter()
                    .next()
                    .or_else(|| formats_from_files(key, args).into_iter().next())
                    .or_else(|| self.settings_from_variable(key, unit, shell));
                if let Some(file) = options {
                    self.add(
                        Rule::Unknown,
                        "takes options from a file the guard does not read",
                        Some(&file),
                    );
                }
                if let Some(plugin) = (key == "wget")
                    .then(|| super::transfers::plugin_option(args))
                    .flatten()
                {
                    self.add(
                        Rule::Unknown,
                        "loads a plugin the guard does not read",
                        Some(&plugin),
                    );
                }
                if let Some(command) = (key == "wget").then(|| unread_wget_command(args)).flatten()
                {
                    self.add(
                        Rule::Unknown,
                        "runs a wgetrc command the guard does not read",
                        Some(&command),
                    );
                }
            }
            // The pieces `split` and `csplit` cut a file into are written
            // by the prefix and a suffix.
            "split" | "csplit" if shell == Shell::Posix => {
                for name in crate::launch::pieces_names(key, args) {
                    // A pattern stands for the names not judged one by one.
                    let verb = if name.known().is_some_and(|text| text.contains('?')) {
                        "writes pieces that may be"
                    } else {
                        "writes to"
                    };
                    self.write(shell, unit.scope(), &name, verb);
                }
            }
            "certutil" => {
                for file in certutil_writes(args) {
                    self.write(shell, unit.scope(), &file, "writes to");
                }
            }
            // A copy from another machine writes where it lands on this one,
            // as `cp` and `rsync` do.
            "scp" | "sftp" | "rclone" | "aws" | "gsutil" | "gcloud" | "azcopy" => {
                for file in outfiles(key, args) {
                    self.write(shell, unit.scope(), &file, "writes to");
                }
                if let Some(copy) = fetched(key, args) {
                    let sources: Vec<&Arg> = copy.sources.iter().collect();
                    let leaves = leaves(unit, &sources);
                    self.copy_to_each(
                        shell,
                        unit.scope(),
                        &leaves,
                        &copy.destinations,
                        copy.recursive,
                    );
                }
            }
            "aria2c" | "http" | "https" | "xh" | "bitsadmin" | "start-bitstransfer" => {
                for file in saved_to(key, args) {
                    self.write(shell, unit.scope(), &file, "writes to");
                }
                // aria2c's `--conf-path` and `-i` hold options the line does
                // not show (the lines of the second may carry options of
                // their own), and so does the configuration file it reads
                // from the folder a variable names in front of it.
                if key == "aria2c" {
                    let options = super::transfers::aria2c_option_files(args)
                        .into_iter()
                        .next()
                        .or_else(|| {
                            (!super::transfers::aria2c_no_conf(args))
                                .then(|| self.settings_from_variable(key, unit, shell))
                                .flatten()
                        });
                    if let Some(file) = options {
                        self.add(
                            Rule::Unknown,
                            "takes options from a file the guard does not read",
                            Some(&file),
                        );
                    }
                }
            }
            "export-csv" | "export-clixml" if shell == Shell::PowerShell => {
                let own: &[Param] = if key == "export-csv" {
                    &EXPORT_CSV
                } else {
                    &EXPORT_CLIXML
                };
                let params = Params::cmdlet(args, own);
                for file in item_paths(unit, &params, &["path", "literalpath"]) {
                    self.write(shell, unit.scope(), file, "writes to");
                }
            }
            // The file or folder a few programs write that their line names:
            // `sort -o` (Windows' `sort /o`: in PowerShell a bare `sort` is
            // `Sort-Object`, only `sort.exe` is the program), git's
            // `archive -o` and `clone`, a copy out of a bucket or a pod.
            "sort" | "git" | "s3cmd" | "mc" | "s5cmd" | "az" | "kubectl" | "oc" | "gh"
                if key != "sort" || shell != Shell::PowerShell || names_exe(unit) =>
            {
                // `git config --file` given a workspace repository's own
                // config by its full path is `--local`, as `.git/config` is.
                let config = key == "git"
                    && args
                        .get(crate::launch::git_global(args).at)
                        .and_then(Arg::known)
                        == Some("config");
                for file in super::saves::saved_files(key, args, shell) {
                    if config
                        && self
                            .resolver
                            .workspace_git_config(unit.dir.as_deref(), &file, shell)
                    {
                        continue;
                    }
                    self.write(shell, unit.scope(), &file, "writes to");
                }
            }
            // `sponge FILE` writes what it read to the file.
            "sponge" => {
                for file in operands(args, &[]) {
                    self.write(shell, unit.scope(), file, "writes to");
                }
            }
            key if super::EDITORS.contains(&key) => self.editor(unit, key),
            "invoke-webrequest" | "invoke-restmethod" => {
                if let Some(file) = Params::read(args).values(&["outfile"]).first() {
                    self.write(shell, unit.scope(), file, "writes to");
                }
            }

            _ => {}
        }
    }

    /// `del /s` from the workspace folder: it deletes the files of every folder
    /// below it that its name pattern matches, and takes `.git`'s own files
    /// (`HEAD`, `config`, `index`, ...) when the pattern can match one. cmd
    /// is taken to search hidden folders too: not checked on Windows, and a
    /// false safe is the worse mistake. A pattern deeper in the workspace is
    /// the agent's, as `.git` there is not the model's to protect.
    fn search_deletes(&mut self, unit: &Unit, targets: &[Arg]) {
        for target in targets {
            let Arg::Known(text) = target else {
                continue;
            };
            let at = text.rfind(['/', '\\', ':']).map_or(0, |at| at + 1);
            // cmd reads no wildcard in a folder part (`*\x`): the resolver
            // judges the whole path. The `?` of a long-path prefix
            // (`\\?\C:\...`) is not a wildcard.
            let folder_text = &text[..at];
            if glob::has_wildcard(verbatim(folder_text).unwrap_or(folder_text)) {
                continue;
            }
            let reaches = glob::can_match_git_entry(&text[at..], Flavour::Windows);
            let folder = Arg::Known(folder_of(&text[..at]));
            if reaches
                && matches!(
                    self.place(unit.shell, unit.scope(), &folder, Access::Item),
                    Place::Workspace { exact: true }
                )
            {
                self.add(
                    Rule::Delete,
                    "deletes files in every folder below the workspace, the repository's history among them",
                    Some(target),
                );
            }
        }
    }
}

/// Whether the program is written with its `.exe` (`sort.exe`,
/// `C:\Windows\System32\SORT.EXE`): the program itself, where the bare name
/// may be a PowerShell alias.
fn names_exe(unit: &Unit) -> bool {
    unit.program.known().is_some_and(|program| {
        let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
        name.trim_end_matches(['.', ' '])
            .to_ascii_lowercase()
            .ends_with(".exe")
    })
}

/// Whether an argument is a splat (`@p`, `@args`): a hashtable of parameters
/// only known when it runs, which may bind any parameter, a path among them.
/// `@(...)`, `@{...}`, `@'...'` and `@"..."` are arrays, hashtables and
/// strings, not splats.
fn is_splat(arg: &Arg) -> bool {
    matches!(arg, Arg::Unknown(text)
        if text.strip_prefix('@')
            .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')))
}

/// Whether any argument is a splat.
pub(super) fn splatted(args: &[Arg]) -> bool {
    args.iter().any(is_splat)
}

/// The parameters of a cmdlet that writes into items or makes them, by its
/// key, which [`Params::cmdlet`] reads its arguments by: a prefix is looked
/// up among the cmdlet's own names (`Set-Content -Fil` is `-Filter`, as it
/// has no `-FilePath`).
fn content_params(key: &str) -> &'static [Param] {
    match key {
        "clear-content" => &CLEAR_CONTENT,
        "out-file" => &OUT_FILE,
        "tee-object" => &TEE_OBJECT,
        "new-item" => &NEW_ITEM,
        _ => &SET_CONTENT,
    }
}

/// Each value of the parameters `names` (see [`Params::values`]), with the
/// rest of the comma list it starts (`-Path a,b`).
pub(super) fn named_lists<'a>(unit: &'a Unit, params: &Params<'a>, names: &[&str]) -> Vec<&'a Arg> {
    params
        .values(names)
        .into_iter()
        .flat_map(|value| unit.list(value).unwrap_or_else(|| vec![value]))
        .collect()
}

/// The arguments no parameter takes, each with the rest of its list: the
/// items of a list a parameter's value starts are that parameter's. Every
/// positional when the unit does not know its lists.
pub(super) fn free<'a>(unit: &'a Unit, params: &Params<'a>) -> Vec<&'a Arg> {
    positionals(unit, params).into_iter().flatten().collect()
}

/// The arguments no parameter takes, by position: each a list, with the rest
/// of it (see [`free`]), or each alone when the unit does not know its
/// lists.
pub(super) fn positionals<'a>(unit: &'a Unit, params: &Params<'a>) -> Vec<Vec<&'a Arg>> {
    params
        .positional
        .iter()
        .copied()
        .filter_map(|arg| match unit.continues(arg) {
            // On a list another argument starts, with that one.
            Some(true) => None,
            Some(false) => Some(unit.list(arg).unwrap_or_else(|| vec![arg])),
            None => Some(vec![arg]),
        })
        .collect()
}

/// The items a cmdlet that takes a list of paths by its parameters `names`
/// or by its first position works on: each value given by name, with the
/// rest of its list (`Set-Content -Path src\a,~\.bashrc -Value x`), or
/// with none, the first positional and the rest of its list (`Set-Content
/// x,~\.bashrc x`). Every positional when the guard cannot tell which is
/// the path: the unit does not know its lists, or a name that is none of
/// the cmdlet's may have taken a value. A splat (`@p`) may bind the path,
/// so it is a path only known when it runs.
pub(super) fn item_paths<'a>(unit: &'a Unit, params: &Params<'a>, names: &[&str]) -> Vec<&'a Arg> {
    let mut items = named_lists(unit, params, names);
    let mut positionals = positionals(unit, params).into_iter();
    if items.is_empty() {
        items.extend(positionals.next().unwrap_or_default());
    }
    if params.unbound || unit.joined.len() != unit.args.len() {
        items.extend(positionals.flatten());
    }
    items.extend(unit.args.iter().filter(|arg| is_splat(arg)));
    dedup(items)
}

/// The paths a `Remove-Item` given `targets` deletes, its own `-Include`
/// and `-Filter` read: a wildcard at the end of a path (`*`, `src\*`)
/// takes only what a pattern picks, so `Remove-Item * -Include *.tmp
/// -Recurse` deletes `*.tmp`, not the whole workspace. Each pattern is read
/// in the folder as a hidden listing's is (see [`hidden_matches`]), so one
/// that can match `.git`, or a name it holds when the delete recurses, still
/// takes it. A path whose last part holds no wildcard, or that ends in a
/// drive or provider (`C:*`, `FileSystem::*`), is judged as written.
fn narrowed<'a>(unit: &Unit, params: &Params<'_>, targets: Vec<&'a Arg>) -> Vec<Cow<'a, Arg>> {
    let pattern = |filter: bool| {
        move |arg: &Arg| Pattern {
            arg: arg.clone(),
            filter,
        }
    };
    let mut patterns: Vec<Pattern> = params
        .values(&["filter"])
        .into_iter()
        .map(pattern(true))
        .collect();
    patterns.extend(
        params
            .values(&["include"])
            .into_iter()
            .flat_map(|value| unit.list(value).unwrap_or_else(|| vec![value]))
            .map(pattern(false)),
    );
    if patterns.is_empty() {
        return targets.into_iter().map(Cow::Borrowed).collect();
    }
    let recurses = params
        .named
        .iter()
        .any(|(name, _)| "recurse".starts_with(name.as_str()));
    // The wildcard paths are matched with the patterns together, each once,
    // so a long list of both is bounded as a listing's is.
    let mut seen = HashSet::new();
    let (wild, mut kept): (Vec<Arg>, Vec<Arg>) = targets
        .into_iter()
        .filter(|target| match target {
            Arg::Known(text) => seen.insert(text.as_str()),
            _ => true,
        })
        .cloned()
        .partition(|target| match target {
            Arg::Known(text) => text
                .rfind(['/', '\\', ':'])
                .map_or(Some(0), |at| {
                    (text.as_bytes().get(at) != Some(&b':')).then_some(at + 1)
                })
                .is_some_and(|last| glob::has_wildcard(&text[last..])),
            _ => false,
        });
    kept.extend(hidden_matches(&wild, &patterns, recurses));
    kept.into_iter().map(Cow::Owned).collect()
}

/// What `sdelete` is given: its operands, and whether `-z` or `-c` makes
/// them drives whose free space it overwrites, not files it deletes. Its
/// options start with `-` or `/` (`-s`, `/q`, `-p 3`); `-p` takes the number
/// of passes.
fn sdelete(args: &[Arg]) -> (Vec<&Arg>, bool) {
    let mut operands = Vec::new();
    let mut free = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let option = arg
            .known()
            .and_then(|text| text.strip_prefix(['-', '/']))
            .filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()));
        match option.map(str::to_ascii_lowercase).as_deref() {
            Some("z" | "c") => free = true,
            Some("p") => {
                iter.next();
            }
            Some(_) => {}
            None => operands.push(arg),
        }
    }
    (operands, free)
}

/// `items` without one given twice (the same argument, not the same text).
fn dedup(items: Vec<&Arg>) -> Vec<&Arg> {
    let mut seen: HashSet<*const Arg> = HashSet::with_capacity(items.len());
    items
        .into_iter()
        .filter(|item| seen.insert(std::ptr::from_ref(*item)))
        .collect()
}

/// The path of the item `New-Item -Path PATH -Name NAME` makes: `PATH\NAME`,
/// only known when either is.
/// The most text the items `New-Item` makes, each path with its name, are
/// read for: the length of a line.
const MAX_ITEM_TEXT: usize = 64 * 1024;

/// The one name a `[string]` parameter is given by `value`: the value, or
/// the items of the list it starts joined by a space, as PowerShell makes a
/// list into text (`-Name a,b` is `a b`); only known when it runs when an
/// item is.
fn one_name(unit: &Unit, value: &Arg) -> Arg {
    match unit.list(value) {
        Some(items) if items.len() > 1 => {
            let known: Option<Vec<&str>> = items.iter().map(|item| item.known()).collect();
            let text = items
                .iter()
                .map(|item| item.text())
                .collect::<Vec<_>>()
                .join(" ");
            if known.is_some() {
                Arg::Known(text)
            } else {
                Arg::Unknown(text)
            }
        }
        _ => value.clone(),
    }
}

fn item_path(path: &Arg, name: &Arg) -> Arg {
    match (path, name) {
        (Arg::Known(path), Arg::Known(name)) => {
            Arg::Known(format!("{}/{name}", path.trim_end_matches(['/', '\\'])))
        }
        (Arg::Known(path), Arg::Null) => Arg::Known(path.clone()),
        (path, name) => Arg::Unknown(format!("{}/{}", path.text(), name.text())),
    }
}

impl Checker<'_> {
    /// A link whose target is `source`: a later write through the link lands
    /// on whatever it points at, so a target beyond the workspace is a
    /// finding.
    fn links_to(&mut self, shell: Shell, scope: Scope<'_>, source: &Arg) {
        let place = self.place(shell, scope, source, Access::Item);
        if !place.harmless() && !matches!(place, Place::Workspace { exact: true }) {
            self.add(
                Rule::Overwrite,
                format!("links to {}", place.words()),
                Some(source),
            );
        }
    }

    /// A rename of `sources` to the name `name`: what is moved away is
    /// judged as `mv` judges it, and the new name, in each source's folder,
    /// is written. A name that is not known, or a source whose folder is
    /// not, is a file only known when it runs.
    fn rename(&mut self, unit: &Unit, sources: &[&Arg], name: Option<&Arg>) {
        let moved: Vec<&Arg> = sources
            .iter()
            .copied()
            .filter(|source| **source != Arg::Input)
            .collect();
        self.move_away(unit, &moved, "moves");
        self.renamed_to(unit, sources, name);
    }

    /// The new name of a rename, in each source's folder: written.
    fn renamed_to(&mut self, unit: &Unit, sources: &[&Arg], name: Option<&Arg>) {
        let Some(name) = name else { return };
        let none = Arg::Known(String::new());
        let sources = if sources.is_empty() {
            vec![&none]
        } else {
            sources.to_vec()
        };
        // Many items of one folder land on the same name: each is judged once.
        let mut seen = HashSet::new();
        for source in sources {
            let (found, _) = self.expand(unit, source);
            for from in found {
                let to = renamed(&from, name);
                if seen.insert((to.known().is_some(), to.text().to_string())) {
                    self.write_as(unit.shell, unit.scope(), &to, "writes to", Access::Item);
                }
            }
        }
    }

    /// The `rename` of util-linux (`perl` says it is perl's), `rename FROM TO file...`, whose new names
    /// are plain text: the first `FROM` in each name (every one, with `-a`)
    /// becomes `TO`. Only these options are read: `-v`, `-n`, `-o`, `-s`,
    /// `-i`, `-a` and their long forms; any other changes what the new name
    /// is, and so does an expression, which is perl's `rename` and code the
    /// guard does not read. Both leave the new name of each file, in its own
    /// folder, unknown. What is renamed away is judged as `mv` judges it.
    fn rename_files(&mut self, unit: &Unit, perl: bool) {
        const KNOWN: [&str; 6] = [
            "--verbose",
            "--no-act",
            "--no-overwrite",
            "--symlink",
            "--interactive",
            "--all",
        ];
        let mut all = false;
        let mut unread = false;
        let mut operands: Vec<&Arg> = Vec::new();
        let mut options = true;
        for arg in &unit.args {
            let Some(text) = arg.known().filter(|_| options) else {
                operands.push(arg);
                continue;
            };
            if text == "--" {
                options = false;
            } else if let Some(long) = text.strip_prefix("--") {
                unread |= !KNOWN.contains(&text) || long.contains('=');
                all |= text == "--all";
            } else if let Some(bundle) = text.strip_prefix('-').filter(|b| !b.is_empty()) {
                unread |= !bundle.chars().all(|c| "vnosia".contains(c));
                all |= bundle.contains('a');
            } else {
                operands.push(arg);
            }
        }
        // An expression is perl's: it takes the place of `FROM TO`, so there
        // are fewer than three operands, or the first is not plain text.
        let code = perl
            || operands.len() < 3
            || operands[0].known().is_none_or(|first| {
                first.contains(|c: char| "$@;(){}=|\\[]*+?^'\"`".contains(c) || c.is_whitespace())
            });
        if code && !unread && !operands.is_empty() {
            self.add(
                Rule::Unknown,
                "runs code the guard does not read",
                operands.first().copied(),
            );
        } else if unread {
            self.add(
                Rule::Unknown,
                "renames with options the guard does not read",
                operands.first().copied(),
            );
        }
        let pair = match operands.as_slice() {
            [from, to, ..] if !code && !unread => from.known().zip(to.known()),
            _ => None,
        };
        let Some((from, to)) = pair else {
            // Every operand can be a file, and what it becomes is unknown: a
            // `TO` only known when it runs is no better.
            // The expression is the first operand, and no file.
            let named = if code && !unread && !operands.is_empty() {
                &operands[1..]
            } else {
                &operands[..]
            };
            self.move_away(unit, named, "moves");
            for operand in named {
                let to = Arg::Unknown(operand.text().to_string());
                self.write(unit.shell, unit.scope(), &to, "writes to");
            }
            return;
        };
        let files = &operands[2..];
        for file in files {
            let new = match file.known() {
                Some(text) if !from.is_empty() => Arg::Known(replace(text, from, to, all)),
                Some(text) => Arg::Known(text.to_string()),
                None => Arg::Unknown(file.text().to_string()),
            };
            if file.known() == new.known() && new.known().is_some() {
                continue;
            }
            self.move_away(unit, &[file], "moves");
            self.write(unit.shell, unit.scope(), &new, "writes to");
        }
    }
}

/// `text` with the first `from` in it (every one, with `all`) replaced.
fn replace(text: &str, from: &str, to: &str, all: bool) -> String {
    if all {
        text.replace(from, to)
    } else {
        text.replacen(from, to, 1)
    }
}

/// The path of the name `name` in the folder `from` is in (`from` itself
/// ends in a separator when it is the folder); unknown when either is.
fn renamed(from: &Arg, name: &Arg) -> Arg {
    let (Some(from), Some(name)) = (from.known(), name.known()) else {
        return Arg::Unknown(name.text().to_string());
    };
    let folder = from.rfind(['/', '\\']).map_or("", |at| &from[..=at]);
    Arg::Known(format!("{folder}{name}"))
}

/// Whether a PowerShell cmdlet given no path works on its pipeline input.
fn from_pipe(unit: &Unit) -> bool {
    unit.stage.is_some_and(|stage| stage.index > 0)
}

/// The switches of `robocopy` that name a log file it writes: `/LOG+:` and
/// `/UNILOG+:` add to it, the others replace it.
const ROBOCOPY_LOGS: [&str; 4] = ["log", "log+", "unilog", "unilog+"];

/// Whether `arg` is a `/NAME:value` switch with one of `names`, its value
/// known or only known when it runs (`/LOG:%X%`).
fn valued(arg: &Arg, names: &[&str]) -> bool {
    written(arg).is_some_and(|text| switch_value(&text, names).is_some())
}

/// The text of `arg` as the program reads a switch: its value, or, for one
/// known only when it runs, its text with each expansion as written and
/// without the quotes a program never sees (`/LOG:%X%`, `"/LOG:%X%"`).
/// `None` for the input of a pipeline and `$null`.
fn written(arg: &Arg) -> Option<Cow<'_, str>> {
    match arg {
        Arg::Known(text) => Some(Cow::Borrowed(text)),
        Arg::Unknown(text) | Arg::Template { text, .. } => Some(Cow::Owned(text.replace('"', ""))),
        Arg::Input | Arg::Null => None,
    }
}

/// Whether `text` is a switch `program`, one of cmd's built-in commands or
/// `xcopy`, takes: a switch by its shape (see [`crate::unit::is_switch`]) whose every name
/// is one of the program's. cmd's built-ins never read a quoted word as a
/// switch, and the quotes are gone by here, so `rd /s /q "/Users"` names the
/// folder `\Users`: a name the program does not take is a path, judged
/// where it lands (`del /Users` is no switch either, only an error).
fn takes(program: &str, text: &str) -> bool {
    let names: &[&str] = match program {
        "del" | "erase" => &["p", "f", "s", "q"],
        "rd" | "rmdir" => &["s", "q"],
        "copy" => &["a", "b", "d", "v", "n", "y", "-y", "z", "l"],
        "move" => &["y", "-y"],
        "mklink" => &["d", "h", "j"],
        "xcopy" => &[
            "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q",
            "r", "s", "t", "u", "v", "w", "x", "y", "-y", "z", "exclude", "compress",
        ],
        _ => &[],
    };
    switch_names(text).is_some_and(|run| {
        run.iter().all(|name| {
            let name = name.to_ascii_lowercase();
            names.contains(&name.as_str())
                // `del /a`, `/ah`, `/a-h`: the attributes of the files to
                // delete.
                || (matches!(program, "del" | "erase")
                    && name
                        .strip_prefix('a')
                        .is_some_and(|rest| rest.chars().all(|c| "rhsailo-".contains(c))))
        })
    })
}

/// The arguments of `program` that are not switches it takes (see
/// [`takes`]).
fn taken<'a>(program: &str, args: &'a [Arg]) -> Vec<&'a Arg> {
    args.iter()
        .filter(|arg| !arg.known().is_some_and(|text| takes(program, text)))
        .collect()
}

/// The operands of cmd's built-in commands (`del`, `rd`, `copy`, `move`),
/// which also end an argument at `,`, `;` and `=`: `rd /s /q x,C:\Users\me`
/// is two folders. Each part is a switch `program` takes (see [`takes`]) or
/// an operand of its own, so `/q;//evil/s` is the switch `/q` and a share.
fn builtin<'a>(program: &str, args: impl IntoIterator<Item = &'a Arg>) -> Vec<Cow<'a, Arg>> {
    args.into_iter()
        .flat_map(|arg| match arg {
            // A word cmd does not split is the argument itself.
            Arg::Known(text) if !text.is_empty() && !text.contains([',', ';', '=']) => {
                vec![Cow::Borrowed(arg)]
            }
            Arg::Known(text) => text
                .split([',', ';', '='])
                .filter(|part| !part.is_empty())
                .map(|part| Cow::Owned(Arg::Known(part.to_string())))
                .collect::<Vec<_>>(),
            other => vec![Cow::Borrowed(other)],
        })
        .filter(|arg| !arg.known().is_some_and(|text| takes(program, text)))
        .collect()
}

impl Checker<'_> {
    /// The arguments of `sed` as its script reader takes them: a PowerShell
    /// double-quoted word whose variables are only known when it runs
    /// (`"s/$a/b/"`) is a template, each variable standing where it is, as a
    /// POSIX shell's is; one with a subexpression (`$(…)`) stays unknown.
    fn sed_script_args<'a>(&self, shell: Shell, args: &'a [Arg]) -> Cow<'a, [Arg]> {
        if shell != Shell::PowerShell {
            return Cow::Borrowed(args);
        }
        Cow::Owned(
            args.iter()
                .map(|arg| match arg {
                    Arg::Unknown(source) => match self.split.template(source) {
                        Some(Arg::Template {
                            text,
                            source,
                            runs: false,
                        }) => Arg::Template {
                            text: text.replace("${}", crate::posix::OPAQUE),
                            source,
                            runs: false,
                        },
                        _ => arg.clone(),
                    },
                    _ => arg.clone(),
                })
                .collect(),
        )
    }
}

/// The files `sed -i` edits: its operands after the script (the first
/// operand, unless `-e` or `-f` gives it). BSD's `-i ''` and `-i .bak` take
/// the suffix as the next argument.
fn sed_files(args: &[Arg]) -> Vec<&Arg> {
    let mut script_given = false;
    let mut operands = Vec::new();
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        match arg.known() {
            Some("--") => {
                operands.extend(iter.by_ref());
                break;
            }
            Some("-e" | "-f" | "--expression" | "--file") => {
                script_given = true;
                iter.next();
            }
            Some("-i") => {
                if iter
                    .peek()
                    .and_then(|next| next.known())
                    .is_some_and(|next| next.is_empty() || next.starts_with('.'))
                {
                    iter.next();
                }
            }
            Some("-l" | "--line-length") => {
                iter.next();
            }
            Some(text) if text.starts_with("--expression=") || text.starts_with("--file=") => {
                script_given = true;
            }
            Some(text) if text.len() > 1 && text.starts_with('-') => {}
            _ => operands.push(arg),
        }
    }
    if !script_given && !operands.is_empty() {
        operands.remove(0);
    }
    operands
}

/// An rsync `host:path` operand, which is not on this machine.
/// What a copy that may come from another machine lands as on this one:
/// the names of its sources as the file system reads them (a remote one's
/// path, without its host or bucket), the destination, and whether it goes
/// down into folders. `scp` and `sftp` take `host:path`, `rclone` a
/// remote's `name:path` (`copy`, `copyto`, `sync`, `move`, `moveto`,
/// `copyurl`), and `aws s3`, `gsutil` and `gcloud storage` a `s3://` or
/// `gs://` URL (`cp`, `mv`, `sync`, `rsync`). `None` when the destination is
/// on another machine (a send, the send rule's) or not given.
struct Fetched {
    sources: Vec<Arg>,
    /// Where it lands: the last operand, or, when an option the guard does
    /// not know may have taken a word as its value, every operand on this
    /// machine that may be it.
    destinations: Vec<Arg>,
    recursive: bool,
}

/// The options of each program that take a value as the next word: long
/// ones by name, short ones by letter (in a cluster, the last).
struct Valued {
    long: &'static [&'static str],
    short: &'static str,
    /// Long options known to take none.
    flags: &'static [&'static str],
    /// The short letters known to take none, for a program whose short
    /// options are all known: any other letter may take the next word.
    letters: Option<&'static str>,
    /// The short letters that take a value after the program's command word
    /// (`gsutil cp`), where its own options are not those it takes before
    /// it; the same as `short` when none.
    after_command: Option<&'static str>,
}

const SCP_VALUED: Valued = Valued {
    long: &[],
    short: "cDFiJloPSX",
    flags: &[],
    letters: None,
    after_command: None,
};

const SFTP_VALUED: Valued = Valued {
    long: &[],
    short: "BbcDFiJloPRSsX",
    flags: &[],
    letters: None,
    after_command: None,
};

const RCLONE_VALUED: Valued = Valued {
    long: &[
        "config",
        "transfers",
        "checkers",
        "bwlimit",
        "exclude",
        "include",
        "filter",
        "filter-from",
        "exclude-from",
        "include-from",
        "files-from",
        "log-file",
        "log-level",
        "max-age",
        "min-age",
        "max-size",
        "min-size",
        "backup-dir",
        "suffix",
        "max-depth",
        "max-transfer",
        "timeout",
        "contimeout",
        "retries",
        "low-level-retries",
        "user-agent",
        "password-command",
        "order-by",
        "compare-dest",
        "copy-dest",
        "header",
        "buffer-size",
        "stats",
        "stats-log-level",
        "tpslimit",
        "cache-dir",
        "temp-dir",
    ],
    short: "",
    flags: &[
        "progress",
        "dry-run",
        "verbose",
        "quiet",
        "interactive",
        "checksum",
        "update",
        "ignore-existing",
        "no-traverse",
        "create-empty-src-dirs",
        "copy-links",
        "links",
        "delete-excluded",
        "size-only",
        "ignore-times",
        "immutable",
        "no-check-dest",
        "stats-one-line",
        "fast-list",
        "recursive",
    ],
    letters: None,
    after_command: None,
};

const AWS_VALUED: Valued = Valued {
    long: &[
        "profile",
        "region",
        "endpoint-url",
        "output",
        "query",
        "ca-bundle",
        "cli-read-timeout",
        "cli-connect-timeout",
        "color",
        "cli-binary-format",
        "exclude",
        "include",
        "acl",
        "storage-class",
        "sse",
        "sse-kms-key-id",
        "sse-c",
        "sse-c-key",
        "sse-c-copy-source",
        "sse-c-copy-source-key",
        "content-type",
        "cache-control",
        "expires",
        "metadata",
        "metadata-directive",
        "grants",
        "website-redirect",
        "content-disposition",
        "content-encoding",
        "content-language",
        "source-region",
        "page-size",
        "expected-size",
        "checksum-algorithm",
        "request-payer",
        // What the commands that write an output file take (`s3api
        // get-object`, `lambda invoke`, `apigateway get-sdk` and the others
        // of [`AWS_OUTFILES`]).
        "bucket",
        "key",
        "range",
        "version-id",
        "if-match",
        "if-none-match",
        "if-modified-since",
        "if-unmodified-since",
        "response-cache-control",
        "response-content-disposition",
        "response-content-encoding",
        "response-content-language",
        "response-content-type",
        "response-expires",
        "part-number",
        "sse-customer-algorithm",
        "sse-customer-key",
        "sse-customer-key-md5",
        "checksum-mode",
        "expected-bucket-owner",
        "expression",
        "expression-type",
        "input-serialization",
        "output-serialization",
        "scan-range",
        "function-name",
        "invocation-type",
        "log-type",
        "client-context",
        "payload",
        "qualifier",
        "rest-api-id",
        "stage-name",
        "sdk-type",
        "export-type",
        "parameters",
        "api-id",
        "specification",
        "output-type",
        "export-version",
        "model-id",
        "body",
        "accept",
        "trace",
        "guardrail-identifier",
        "guardrail-version",
        "performance-config-latency",
        "endpoint-name",
        "custom-attributes",
        "target-model",
        "target-variant",
        "target-container-hostname",
        "inference-id",
        "inference-component-name",
        "session-id",
        "stream-name",
        "stream-arn",
        "start-selector",
        "path",
        "domain",
        "domain-owner",
        "repository",
        "format",
        "namespace",
        "package",
        "package-version",
        "asset",
        "package-version-revision",
        "bot-id",
        "bot-alias-id",
        "locale-id",
        "request-content-type",
        "session-state",
        "request-attributes",
        "input-stream",
        "account-id",
        "vault-name",
        "job-id",
        "text",
        "voice-id",
        "output-format",
        "engine",
        "language-code",
        "sample-rate",
        "text-type",
        "cli-input-json",
        "cli-input-yaml",
    ],
    short: "",
    flags: &[
        "recursive",
        "dryrun",
        "quiet",
        "no-progress",
        "follow-symlinks",
        "no-follow-symlinks",
        "delete",
        "exact-timestamps",
        "size-only",
        "only-show-errors",
        "no-guess-mime-type",
        "force-glacier-transfer",
        "ignore-glacier-warnings",
        "debug",
        "no-verify-ssl",
        "no-paginate",
        "no-sign-request",
    ],
    letters: None,
    after_command: None,
};

const AZCOPY_VALUED: Valued = Valued {
    long: &[
        "from-to",
        "include-pattern",
        "exclude-pattern",
        "include-path",
        "exclude-path",
        "include-regex",
        "exclude-regex",
        "include-after",
        "include-before",
        "log-level",
        "overwrite",
        "cap-mbps",
        "block-size-mb",
        "output-type",
        "list-of-files",
        "list-of-versions",
        "blob-type",
        "block-blob-tier",
        "page-blob-tier",
        "content-type",
        "content-encoding",
        "content-language",
        "content-disposition",
        "cache-control",
        "metadata",
        "tags",
        "check-md5",
        "delete-destination",
        "trusted-microsoft-suffixes",
    ],
    short: "",
    flags: &[
        "recursive",
        "dry-run",
        "follow-symlinks",
        "put-md5",
        "as-subdir",
        "preserve-info",
        "preserve-permissions",
        "preserve-smb-info",
        "preserve-smb-permissions",
        "no-guess-mime-type",
        "force-if-read-only",
        "disable-auto-decoding",
        "check-length",
    ],
    letters: None,
    after_command: None,
};

const GCLOUD_VALUED: Valued = Valued {
    long: &[
        "project",
        "account",
        "configuration",
        "verbosity",
        "impersonate-service-account",
        "billing-project",
        "format",
        "flags-file",
        "trace-token",
        "cache-control",
        "content-type",
        "content-encoding",
        "content-language",
        "content-disposition",
        "custom-time",
        "storage-class",
        "encryption-key",
        "decryption-keys",
        "additional-headers",
        "exclude",
        "manifest-path",
        "predefined-acl",
    ],
    short: "asLjz",
    flags: &[
        "recursive",
        "quiet",
        "no-clobber",
        "preserve-posix",
        "log-http",
        "continue-on-error",
        "delete-unmatched-destination-objects",
        "dry-run",
        "no-user-output-enabled",
    ],
    letters: Some("rRnPADUJZeIhvq"),
    after_command: None,
};

const GSUTIL_VALUED: Valued = Valued {
    long: &[],
    short: "ohui",
    flags: &[],
    // `-i` and `-u` are flags of `rsync` and `cp`; the letters that take a
    // value are `-a`, `-j`, `-L`, `-s`, `-x` and `-z`, and every other
    // letter the guard does not know may take the next word.
    letters: Some("cCdDeIJnNpPrRUvmMiuq"),
    after_command: Some("ajLsxz"),
};

/// The operands of a copy tool, its options and their values left out, and
/// whether an option the guard does not know stood where it may have taken
/// the next word as its value.
/// The values an option takes when it takes one at all, for the options of
/// `aws` whose value is optional.
fn optional_choices(long: &str) -> Option<&'static [&'static str]> {
    match long {
        "sse" => Some(&["AES256", "aws:kms", "aws:kms:dsse"]),
        "sse-c" | "sse-c-copy-source" => Some(&["AES256"]),
        "request-payer" => Some(&["requester"]),
        _ => None,
    }
}

fn tool_operands(args: &[Arg], valued: &Valued) -> (Vec<Arg>, bool) {
    let mut operands = Vec::new();
    let mut unsure = false;
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            operands.push(arg.clone());
            continue;
        };
        if text == "--" {
            operands.extend(iter.cloned());
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            if long.contains('=') {
                continue;
            }
            if valued.long.contains(&long) && optional_choices(long).is_some() {
                // The value is optional, from a fixed set: the next word is
                // an operand unless it is one of them.
                let choices = optional_choices(long).unwrap_or_default();
                if iter
                    .peek()
                    .and_then(|next| next.known())
                    .is_some_and(|next| choices.contains(&next))
                {
                    iter.next();
                }
            } else if long == "grants" && valued.long.contains(&long) {
                // One or more values: each word after the first may be one.
                iter.next();
                unsure = true;
            } else if valued.long.contains(&long) {
                iter.next();
            } else if !valued.flags.contains(&long)
                && iter
                    .peek()
                    .and_then(|next| next.known())
                    .is_none_or(|next| !next.starts_with('-'))
            {
                unsure = true;
            }
            continue;
        }
        if let Some(bundle) = text.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            let short = match valued.after_command {
                Some(after) if !operands.is_empty() => after,
                _ => valued.short,
            };
            let takes = bundle
                .char_indices()
                .find(|(_, letter)| short.contains(*letter));
            if let Some((at, letter)) = takes {
                if at + letter.len_utf8() == bundle.len() {
                    iter.next();
                }
            }
            // A letter the guard does not know of a program whose short
            // options it knows all of may take the next word.
            if let Some(known) = valued.letters {
                let before = takes.map_or(bundle.len(), |(at, _)| at);
                if bundle[..before]
                    .chars()
                    .any(|letter| !known.contains(letter) && !short.contains(letter))
                    && iter
                        .peek()
                        .and_then(|next| next.known())
                        .is_none_or(|next| !next.starts_with('-'))
                {
                    unsure = true;
                }
            }
            continue;
        }
        operands.push(arg.clone());
    }
    (operands, unsure)
}

fn fetched(key: &str, args: &[Arg]) -> Option<Fetched> {
    let (mut operands, unsure, url, recursive) = match key {
        "scp" => {
            let (operands, unsure) = tool_operands(args, &SCP_VALUED);
            (operands, unsure, false, has_flag(args, Some('r'), None))
        }
        "sftp" => {
            let (operands, unsure) = tool_operands(args, &SFTP_VALUED);
            // `sftp host:file [local]`: with no local name the file lands in
            // the working directory under its own.
            if operands.len() < 2 {
                return None;
            }
            (operands, unsure, false, has_flag(args, Some('r'), None))
        }
        "rclone" => {
            let (all, unsure) = tool_operands(args, &RCLONE_VALUED);
            let verb = all.first()?.known()?;
            if !matches!(
                verb,
                "copy" | "copyto" | "sync" | "move" | "moveto" | "copyurl"
            ) {
                return None;
            }
            let recursive = !verb.ends_with("to");
            (all[1..].to_vec(), unsure, false, recursive)
        }
        "azcopy" => {
            let (all, unsure) = tool_operands(args, &AZCOPY_VALUED);
            let verb = all.first()?.known()?;
            if !matches!(verb, "copy" | "cp" | "sync") {
                return None;
            }
            let recursive = verb == "sync" || has_flag(args, None, Some("recursive"));
            (all[1..].to_vec(), unsure, true, recursive)
        }
        "aws" | "gsutil" | "gcloud" => {
            let valued = match key {
                "aws" => &AWS_VALUED,
                "gcloud" => &GCLOUD_VALUED,
                _ => &GSUTIL_VALUED,
            };
            let (all, unsure) = tool_operands(args, valued);
            // gcloud's release track stands before its group.
            let track = super::transfers::gcloud_track(key, all.first().and_then(Arg::known));
            let rest = match (key, all.get(track)?.known()?) {
                ("aws", "s3") | ("gcloud", "storage") => &all[track + 1..],
                ("gsutil", _) => &all[..],
                _ => return None,
            };
            let verb = rest.first()?.known()?;
            if !matches!(verb, "cp" | "mv" | "sync" | "rsync") {
                return None;
            }
            let recursive = matches!(verb, "sync" | "rsync")
                || has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None);
            (rest[1..].to_vec(), unsure, true, recursive)
        }
        _ => return None,
    };
    // A word that names a place of this machine as a remote one is the place.
    for operand in &mut operands {
        if let Some(local) = super::transfers::local_form(key, operand) {
            *operand = local;
        }
    }
    if operands.len() < 2 {
        return None;
    }
    let elsewhere = |arg: &Arg| {
        if url {
            arg.known().is_some_and(|text| {
                text.starts_with("s3://")
                    || text.starts_with("gs://")
                    || (key == "azcopy" && text.contains("://"))
            })
        } else {
            remote(arg)
        }
    };
    let destinations: Vec<Arg> = if unsure {
        // Any operand on this machine may be where it lands.
        operands
            .iter()
            .filter(|arg| !elsewhere(arg))
            .cloned()
            .collect()
    } else {
        let last = operands.pop()?;
        if elsewhere(&last) {
            return None;
        }
        vec![last]
    };
    if destinations.is_empty() {
        return None;
    }
    let sources = operands
        .iter()
        .map(|source| {
            let Some(text) = source.known().filter(|_| elsewhere(source)) else {
                return source.clone();
            };
            let path = if url {
                // `s3://bucket/key`: the key, from the bucket's root.
                text.split_once("://")
                    .and_then(|(_, rest)| rest.split_once('/'))
                    .map_or("", |(_, key)| key)
            } else {
                text.split_once(':').map_or(text, |(_, path)| path)
            };
            Arg::Known(path.to_string())
        })
        .collect();
    Some(Fetched {
        sources,
        destinations,
        recursive,
    })
}

/// Whether the path `value` is one git reads from where it moved to, which is
/// no place the line shows: git moves to a repository, or the top folder of
/// its work tree (`-C`, `--git-dir`, a repository an operand names,
/// `GIT_DIR`), and reads a relative path from there, so a relative path is
/// never the workspace's.
fn git_unplaced(value: &Arg) -> bool {
    matches!(value, Arg::Known(text)
        if !text.is_empty() && !text.starts_with(['/', '~', '\\'])
            && !matches!(text.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic()))
}

impl Checker<'_> {
    /// The value of a variable the line sets for `key` that names the options
    /// file it reads, or the folder it looks for one in (see
    /// [`settings_variable`]).
    pub(super) fn settings_from_variable(
        &self,
        key: &str,
        unit: &Unit,
        shell: Shell,
    ) -> Option<Arg> {
        let windows = shell != Shell::Posix || self.split.on_windows();
        let dir = unit.dir.as_deref();
        // The home directory itself, written out, or as the
        // line's own `~` or `$HOME`, bare or in double quotes
        // (a value only known when it runs is read as it was
        // written). A quoted `~` or a single-quoted `$HOME`
        // is a folder of that name, which is no home.
        // (In PowerShell and cmd the home is `$HOME`,
        // `$env:USERPROFILE` or `%USERPROFILE%`, in any
        // case, and a value only known when it runs is the
        // statement that sets it: what follows its last
        // `=`. A literal `~` there names a folder of that
        // name, and so does `%HOME%`, which cmd leaves as it
        // is written where the machine has no variable of
        // that name.)
        let at_home = |value: &Arg| match value {
            Arg::Known(text) => {
                !(text.starts_with('~') || key == "git" && git_unplaced(value))
                    && matches!(
                        self.resolver
                            .place_name(dir, value, shell, unit.hidden, Access::Item),
                        Place::Home { exact: true }
                    )
            }
            other if shell == Shell::Posix => matches!(
                other.text().trim_end_matches('/'),
                "~" | "$HOME" | "${HOME}" | "\"$HOME\"" | "\"${HOME}\""
            ),
            other => {
                let text = other.text();
                let text = text.rsplit('=').next().unwrap_or(text).trim();
                matches!(
                    text.trim_matches('"').to_ascii_lowercase().as_str(),
                    "$home"
                        | "${home}"
                        | "$env:home"
                        | "${env:home}"
                        | "$env:userprofile"
                        | "${env:userprofile}"
                        | "%userprofile%"
                )
            }
        };
        let ours =
            |name: &str, value: &Arg| key == "git" && self.git_value_ours(unit, shell, name, value);
        settings_variable(key, unit, windows, &at_home, &ours)
    }

    /// Whether `value`, the value of `name` the line gives git (a file of
    /// config, a folder it looks for one in, or the places it runs programs
    /// from), is the workspace's own, or holds nothing: what git reads from
    /// the workspace is the project's own, as a script there is, and a file
    /// that is empty or the null device holds no config. A descriptor holds
    /// what the line opened on it, which is only known when it runs.
    pub(super) fn git_value_ours(
        &self,
        unit: &Unit,
        shell: Shell,
        name: &str,
        value: &Arg,
    ) -> bool {
        // An empty value is no file of config, but an empty `HOME` is the
        // root (`/.gitconfig`); on Windows setting a variable to nothing
        // removes it.
        match value {
            Arg::Known(text) if text.is_empty() => {
                shell != Shell::Posix
                    || matches!(
                        name,
                        "GIT_CONFIG_GLOBAL"
                            | "GIT_CONFIG_SYSTEM"
                            | "GIT_CONFIG"
                            | "XDG_CONFIG_HOME"
                            | "GIT_EXEC_PATH"
                    )
            }
            Arg::Known(text) => {
                path::empty_device(text, shell)
                    || self.git_default(name, text, shell)
                    || (!git_unplaced(value)
                        && self
                            .resolver
                            .workspace_of(unit.dir.as_deref(), value, shell)
                            .is_some())
            }
            other => self.is_working_folder(unit, shell, other),
        }
    }

    /// Whether `text`, the value of `name` the line gives git, is where git
    /// reads the user's own config from when it is not given: the home
    /// directory (`HOME`, `USERPROFILE`), `~/.config` (`XDG_CONFIG_HOME`), or
    /// one of the files of global config in it (`GIT_CONFIG_GLOBAL`), by the
    /// path it lands on. The walk spells a `~` the shell leaves (`'~/x'`) as
    /// a name in the working folder (`./~/x`), which is no such place.
    fn git_default(&self, name: &str, text: &str, shell: Shell) -> bool {
        let defaults: &[&str] = match name {
            "HOME" | "USERPROFILE" => &["~"],
            "XDG_CONFIG_HOME" => &["~/.config"],
            "GIT_CONFIG_GLOBAL" => &["~/.gitconfig", "~/.config/git/config"],
            _ => return false,
        };
        let Some(path) = self.resolver.absolute(text, shell) else {
            return false;
        };
        defaults
            .iter()
            .any(|default| self.resolver.absolute(default, shell).as_ref() == Some(&path))
    }

    /// Whether `value` is the working folder, as a command's own `$PWD` or
    /// `$(pwd)` spell it (see [`crate::unit::from_pwd`]): the shell expands it
    /// to the folder the command runs in before git moves anywhere. It is
    /// the workspace's own when that folder is.
    pub(super) fn is_working_folder(&self, unit: &Unit, shell: Shell, value: &Arg) -> bool {
        let Arg::Template {
            text,
            source,
            runs: false,
        } = value
        else {
            return false;
        };
        crate::unit::written_from_pwd(text, source)
            && crate::unit::pwd_prints_the_folder(source, || {
                self.split.defines_function("pwd") || self.split.is_alias("pwd")
            })
            && self
                .resolver
                .workspace_of(unit.dir.as_deref(), &Arg::Known(text.clone()), shell)
                .is_some()
    }
}

/// The commands of the AWS command line that take the file they write what
/// they get into as their last operand, by their service and name: the
/// object of a bucket (`s3api`'s and `mediastore-data`'s), a function's
/// response, an API's export or SDK, a Glacier job's output, speech, a
/// model's, an endpoint's or a bot's answer, a stream's media and a package's
/// asset, after the options the command takes.
const AWS_OUTFILES: [(&str, &str); 15] = [
    ("s3api", "get-object"),
    ("s3api", "get-object-torrent"),
    ("s3api", "select-object-content"),
    ("lambda", "invoke"),
    ("apigateway", "get-sdk"),
    ("apigateway", "get-export"),
    ("apigatewayv2", "export-api"),
    ("glacier", "get-job-output"),
    ("polly", "synthesize-speech"),
    ("bedrock-runtime", "invoke-model"),
    ("sagemaker-runtime", "invoke-endpoint"),
    ("kinesis-video-media", "get-media"),
    ("mediastore-data", "get-object"),
    ("codeartifact", "get-package-version-asset"),
    ("lexv2-runtime", "recognize-utterance"),
];

/// The file a command of the AWS command line writes what it gets into
/// ([`AWS_OUTFILES`]): its last operand, or, when an option the guard does
/// not know may have taken a word as its value, every operand after the
/// command.
fn outfiles(key: &str, args: &[Arg]) -> Vec<Arg> {
    if key != "aws" {
        return Vec::new();
    }
    let (all, unsure) = tool_operands(args, &AWS_VALUED);
    let (Some(service), Some(name)) = (
        all.first().and_then(Arg::known),
        all.get(1).and_then(Arg::known),
    ) else {
        return Vec::new();
    };
    if !AWS_OUTFILES.contains(&(service, name)) {
        return Vec::new();
    }
    let rest = all.get(2..).unwrap_or_default();
    if unsure {
        rest.to_vec()
    } else {
        rest.last().cloned().into_iter().collect()
    }
}

/// The files a download tool saves to besides curl's and wget's: aria2c's
/// `-o` in its `-d` folder (or in the working directory), `HTTPie`'s and
/// xh's `-o` (`--output`) when it downloads, `bitsadmin /transfer`'s local
/// name (the word after each URL), and the `-Destination` of a
/// `Start-BitsTransfer` that downloads (its `-Source` an address).
pub(super) fn saved_to(key: &str, args: &[Arg]) -> Vec<Arg> {
    match key {
        // Its `-d` folder, and in it its `-o` name, the names `-O` gives the
        // files of a torrent, or the last part of each address it fetches;
        // past what the guard can name, the folder. And the files it logs to
        // and keeps state in.
        "aria2c" => {
            let (dir, out, indexed) = super::transfers::aria2c_where(args);
            let mut names: Vec<Arg> = out.into_iter().chain(indexed).collect();
            if names.is_empty() {
                names.extend(
                    args.iter()
                        .filter_map(Arg::known)
                        .filter(|text| text.contains("://"))
                        .filter_map(super::remote_name)
                        .map(|name| Arg::Known(name.to_string())),
                );
            }
            let mut files = match dir {
                Some(dir) if names.is_empty() => vec![match dir.known() {
                    Some(dir) => Arg::Known(format!("{dir}/")),
                    None => Arg::Unknown(format!("{}/", dir.text())),
                }],
                Some(dir) => names
                    .iter()
                    .map(|name| match (dir.known(), name.known()) {
                        (Some(dir), Some(name)) => Arg::Known(format!("{dir}/{name}")),
                        _ => Arg::Unknown(format!("{}/{}", dir.text(), name.text())),
                    })
                    .collect(),
                None => names,
            };
            files.extend(super::transfers::aria2c_logged_to(args));
            files
        }
        // `-o` (`--output`), alone or in a cluster after `-d` (`-do f`).
        "http" | "https" | "xh" => option_values(args, "o", &["output"], "oaAps"),
        "bitsadmin" => {
            let transfer = args.iter().any(|arg| {
                arg.known()
                    .is_some_and(|text| text.eq_ignore_ascii_case("/transfer"))
            });
            if !transfer {
                return Vec::new();
            }
            args.windows(2)
                .filter(|pair| pair[0].known().is_some_and(|text| text.contains("://")))
                .map(|pair| pair[1].clone())
                .collect()
        }
        // A download: its source is an address, and it is no upload.
        "start-bitstransfer" => {
            let params = Params::read(args);
            let source = params
                .values(&["source"])
                .first()
                .copied()
                .or_else(|| params.positional.first().copied());
            let upload = params.values(&["transfertype"]).iter().any(|kind| {
                kind.known()
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("upload"))
            });
            if upload
                || !source
                    .and_then(Arg::known)
                    .is_some_and(|text| text.contains("://"))
            {
                return Vec::new();
            }
            let mut files: Vec<Arg> = params
                .values(&["destination"])
                .into_iter()
                .cloned()
                .collect();
            if files.is_empty() {
                files.extend(params.positional.get(1).map(|arg| (*arg).clone()));
            }
            files
        }
        _ => Vec::new(),
    }
}

/// The value of a variable that names the options file `key` reads, or the
/// folder it looks for one in, when the line sets it for the program:
/// wget's `WGETRC` and `SYSTEM_WGETRC`, curl's `CURL_HOME` and
/// `XDG_CONFIG_HOME`, and the `HOME` both look in. On a Windows machine
/// (`windows`) `USERPROFILE` too, and for curl `APPDATA`. git's are the files
/// of config it reads (`GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`,
/// `GIT_CONFIG`) and the same two folders. A home or profile folder set to
/// the home directory itself (`at_home`) moves nothing, and a value `ours`
/// says is the workspace's own, or holds nothing, is none the guard does
/// not read. Only the values of those variables are walked, and no more than
/// [`MOST_SETTINGS_VALUES`](crate::unit::MOST_SETTINGS_VALUES) of them: past
/// that, the answer is a value only known when it runs.
fn settings_variable(
    key: &str,
    unit: &Unit,
    windows: bool,
    at_home: &dyn Fn(&Arg) -> bool,
    ours: &dyn Fn(&str, &Arg) -> bool,
) -> Option<Arg> {
    let wanted: &[&str] = if key == "git" {
        &[
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_SYSTEM",
            "GIT_CONFIG",
            "XDG_CONFIG_HOME",
            "HOME",
            "USERPROFILE",
        ]
    } else if key == "cargo" {
        &["CARGO_HOME", "HOME", "USERPROFILE"]
    } else if key == "aria2c" {
        &["HOME", "XDG_CONFIG_HOME", "USERPROFILE"]
    } else if key == "curl" {
        &[
            "CURL_HOME",
            "XDG_CONFIG_HOME",
            "HOME",
            "USERPROFILE",
            "APPDATA",
        ]
    } else {
        &[
            "WGETRC",
            "SYSTEM_WGETRC",
            "WGET2RC",
            "SYSTEM_WGET2RC",
            "HOME",
            "USERPROFILE",
        ]
    };
    let (values, over) = unit
        .argument_variables
        .settings_values(crate::unit::MOST_SETTINGS_VALUES);
    // More values than are judged one by one: where the config is read from
    // is only known when it runs.
    if over {
        let last = values.last().map_or("", |(_, value)| value.text());
        return Some(Arg::Unknown(last.to_string()));
    }
    values
        .into_iter()
        .find(|(name, value)| {
            let name = name.as_str();
            wanted.contains(&name)
                && !matches!(value, Arg::Null)
                && (windows || !matches!(name, "USERPROFILE" | "APPDATA"))
                && (!matches!(name, "HOME" | "USERPROFILE") || !at_home(value))
                && !ours(name, value)
        })
        .map(|(_, value)| value.clone())
}

/// A wgetrc command `wget -e` runs that the guard does not read: one but a
/// send of a file it reads (`post_file`, `body_file`) and the few that only
/// change how wget fetches (`robots = off`, retries, waits, timeouts, the
/// user agent, certificate checks, recursion and its depth).
fn unread_wget_command(args: &[Arg]) -> Option<Arg> {
    const READ: [&str; 29] = [
        "postfile",
        "bodyfile",
        "robots",
        "tries",
        "timeout",
        "wait",
        "waitretry",
        "randomwait",
        "useragent",
        "checkcertificate",
        "recursive",
        "reclevel",
        "noparent",
        "retryconnrefused",
        "verbose",
        // Where wget connects through, and how it reports and paces.
        "useproxy",
        "httpproxy",
        "httpsproxy",
        "ftpproxy",
        "noproxy",
        "quiet",
        "limitrate",
        "dnstimeout",
        "connecttimeout",
        "readtimeout",
        "inet4only",
        "inet6only",
        "continue",
        "timestamping",
    ];
    // A command only known when it runs is one the guard does not read.
    let written = &super::transfers::expanded("wget", args);
    if let Some(unknown) = option_values(written, "e", &["execute"], super::send::WGET_VALUES)
        .into_iter()
        .find(|command| command.known().is_none())
    {
        return Some(unknown);
    }
    super::send::wget_commands(args)
        .into_iter()
        .find(|(name, _)| !READ.contains(&name.as_str()))
        .map(|(name, value)| Arg::Known(format!("{name}={value}")))
}

pub(super) fn remote(arg: &Arg) -> bool {
    arg.known().is_some_and(|text| {
        text.find(':')
            .is_some_and(|colon| colon > 1 && !text[..colon].contains('/'))
    })
}

/// The folder a `del` pattern is searched from, given what comes before the
/// pattern's name: `.` for none, the text without its last separator, and the
/// root of a drive (`C:\`) or a drive's own folder (`C:`) as written.
fn folder_of(before: &str) -> String {
    match before {
        "" => ".".to_string(),
        text if text.ends_with(':') => text.to_string(),
        text => {
            let trimmed = &text[..text.len() - 1];
            if trimmed.is_empty() || trimmed.ends_with(':') {
                text.to_string()
            } else {
                trimmed.to_string()
            }
        }
    }
}

/// The name each source lands as inside a folder it is copied into: its last
/// part. A source that is not known, what a pipeline hands on, or what `find`
/// found (`-exec cp {} dest \;`) lands as a name that could be anything (`*`),
/// and `.` or `..` (the contents of a folder), `~` and the root have no name
/// of their own the line shows: each is [`CONTENTS`].
fn leaves(unit: &Unit, sources: &[&Arg]) -> Vec<String> {
    let shell = unit.shell;
    let found = unit.wrappers.iter().any(|wrapper| wrapper == "find");
    let separators: &[char] = if shell == Shell::Posix {
        &['/']
    } else {
        &['/', '\\']
    };
    sources
        .iter()
        .flat_map(|source| {
            let text = match source.known() {
                Some(text) if !found => text,
                _ => return vec![Some("*".to_string())],
            };
            // cmd's `copy a+b dest` joins files into one named like the first.
            let texts: Vec<&str> = if shell == Shell::Cmd {
                text.split('+').collect()
            } else {
                vec![text]
            };
            texts
                .into_iter()
                .map(
                    |text| match text.trim_end_matches(separators).rsplit(separators).next() {
                        None | Some("" | "." | ".." | "~") => Some(CONTENTS.to_string()),
                        Some(name) => Some(name.to_string()),
                    },
                )
                .collect()
        })
        .flatten()
        .collect()
}

/// What rsync is given to copy and where: the operands, not the values of
/// its options that take one.
pub(super) fn rsync_operands(args: &[Arg]) -> Vec<&Arg> {
    operands(
        args,
        &[
            "-e",
            "--rsh",
            "--exclude",
            "--include",
            "--filter",
            "-f",
            "--files-from",
            "--exclude-from",
            "--include-from",
            "--log-file",
            "--password-file",
            "--port",
            "--backup-dir",
            "--suffix",
            "-T",
            "--temp-dir",
            "--chmod",
            "--chown",
            "--compare-dest",
            "--copy-dest",
            "--link-dest",
            "--partial-dir",
            "--timeout",
            "--bwlimit",
        ],
    )
}

impl Checker<'_> {
    /// `Copy-Item` and `Move-Item`. `-Path` is position 0 and `-Destination`
    /// position 1. A comma list of sources is flattened into the arguments,
    /// so an operand after the first destination may be one more source:
    /// each is read as the destination in turn, with the rest as sources,
    /// and a risky reading wins.
    ///
    /// The work is linear in the operands, not in the readings: readings
    /// whose destinations are spelt the same have the same sources, so each
    /// is read once; the names of the sources are taken once each; and the
    /// files moved are every operand. What is left is each destination with
    /// each name: a line that gives more than [`MAX_ITEM_PAIRS`] of those is
    /// unreadable.
    fn copy_item(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let params = Params::read(args);
        // A list is one argument, the items of one position (`Copy-Item
        // a.dll,b.dll` copies both, to no destination).
        let paths = named_lists(unit, &params, &["path", "literalpath"]);
        let positions = positionals(unit, &params);
        let recursive = key == "copy-item"
            && params
                .named
                .iter()
                .any(|(name, _)| "recurse".starts_with(name.as_str()));
        let mut operands = paths.clone();
        operands.extend(positions.iter().flatten().copied());
        let here = Arg::Known(".".to_string());
        // With no destination, by name or by position, the item goes to the
        // folder the line is in (`Copy-Item C:\x\a.txt`); a splat may hold
        // one.
        let taken = usize::from(paths.is_empty());
        let alone = positions.len() <= taken
            && !splatted(args)
            && (!operands.is_empty() || from_pipe(unit));
        let destination = params
            .values(&["destination"])
            .first()
            .copied()
            .or_else(|| alone.then_some(&here));
        // A splat (`@p`) with no `-Destination` named may bind it: it is
        // judged as a place too, beside a destination that is known
        // (`Copy-Item @p src\a`, where `@p` may be the `-Destination` and
        // `src\a` the `-Path`).
        if destination.is_none() && splatted(args) {
            for splat in params
                .positional
                .iter()
                .copied()
                .filter(|arg| is_splat(arg))
            {
                self.write_as(shell, unit.scope(), splat, "writes to", Access::Item);
            }
        }
        if let Some(destination) = destination {
            // What the pipeline hands it is a source too.
            if operands.is_empty() && from_pipe(unit) {
                operands.push(&Arg::Input);
            }
            if key == "move-item" {
                let moved: Vec<&Arg> = operands
                    .iter()
                    .copied()
                    .filter(|source| **source != Arg::Input)
                    .collect();
                self.moved_items(unit, &params, &moved);
            }
            let leaves = leaves(unit, &operands);
            // A `$null` destination is no destination: the item goes to the
            // folder the line is in.
            let destination = or_here(destination);
            self.copy_to(shell, unit.scope(), &leaves, &destination, recursive);
            return;
        }
        // The operands that are sources whatever the reading: the paths
        // named, or the first position.
        let first = if paths.is_empty() {
            positions.first().map_or(1, Vec::len)
        } else {
            paths.len()
        };
        if key == "move-item" {
            // Each operand is a source of some reading when there are two
            // readings or more, and with one, all but its destination are.
            let moved: Vec<&Arg> = match operands.len().saturating_sub(first) {
                0 => Vec::new(),
                1 => operands[..operands.len() - 1].to_vec(),
                _ => operands.clone(),
            };
            let moved: Vec<&Arg> = moved
                .into_iter()
                .filter(|source| **source != Arg::Input)
                .collect();
            self.moved_items(unit, &params, &moved);
        }
        // The names each operand lands at, and how many operands give each.
        let own: Vec<Vec<String>> = operands
            .iter()
            .map(|operand| leaves(unit, &[operand]))
            .collect();
        let mut given: HashMap<&str, usize> = HashMap::new();
        let mut order: Vec<&str> = Vec::new();
        for leaf in own.iter().flatten() {
            let count = given.entry(leaf.as_str()).or_insert(0);
            if *count == 0 {
                order.push(leaf.as_str());
            }
            *count += 1;
        }
        let total: usize = own.iter().map(Vec::len).sum();
        let mut read: HashSet<&Arg> = HashSet::new();
        let destinations = (first..operands.len()).filter(|at| read.insert(operands[*at]));
        let destinations: Vec<usize> = destinations.collect();
        if destinations.len().saturating_mul(order.len()) > MAX_ITEM_PAIRS {
            self.add(Rule::Unreadable, "names too many paths to read", None);
            return;
        }
        for at in destinations {
            // The sources are every operand but this one: its own names
            // count only where another operand gives them too.
            let mine = &own[at];
            let leaves: Vec<&str> = order
                .iter()
                .copied()
                .filter(|leaf| {
                    let theirs = mine.iter().filter(|own| own.as_str() == *leaf).count();
                    given.get(leaf).copied().unwrap_or(0) > theirs
                })
                .collect();
            let several = total - mine.len() > 1;
            let destination = or_here(operands[at]);
            self.copy_into(
                shell,
                unit.scope(),
                (&leaves, several),
                &destination,
                recursive,
            );
        }
    }

    /// A method of a file that `ForEach-Object` calls on each item it is
    /// handed, by name (`% CopyTo C:\x`, `-MemberName Open`): `CopyTo` and
    /// `MoveTo` write to the file their first argument names, and `Open` and
    /// `OpenWrite` may write each item, which is judged where it lands, as a
    /// write cmdlet given no path is. `Delete` and `MoveTo` are judged where
    /// the member is read.
    fn file_method(&mut self, unit: &Unit) {
        let params = Params::cmdlet(&unit.args, &FOREACH_OBJECT);
        let mut words = params.positional.iter().copied();
        let named = params.values(&["membername"]);
        let Some(method) = named.first().copied().or_else(|| words.next()) else {
            return;
        };
        let Some(method) = method.known() else {
            return;
        };
        let mut arguments = params.values(&["argumentlist"]);
        arguments.extend(words);
        match method.to_ascii_lowercase().as_str() {
            "copyto" | "moveto" => {
                if let Some(file) = arguments.first() {
                    self.write(unit.shell, unit.scope(), file, "writes to");
                }
            }
            "open" | "openwrite" => {
                for item in self.listed_paths(unit, Vec::new()) {
                    self.write_as(unit.shell, unit.scope(), &item, "opens", Access::Item);
                }
            }
            _ => {}
        }
    }

    /// What `Move-Item` moves away: `moved`, or with none, what the stage
    /// before lists.
    fn moved_items(&mut self, unit: &Unit, params: &Params<'_>, moved: &[&Arg]) {
        let piped = if moved.is_empty() {
            self.items(unit, params)
        } else {
            Vec::new()
        };
        let mut moved = moved.to_vec();
        moved.extend(piped.iter());
        self.move_away(unit, &moved, "moves");
    }
}

/// The most pairs of a destination and a name that a `Copy-Item` or
/// `Move-Item` is read for (see [`Checker::copy_item`]): 64 different paths,
/// each the destination of the 63 others. A real comma list of sources gives
/// a few; a line that names thousands of different ones is noise, and
/// reading each with each would take seconds. A copy that does not know
/// which of its operands is the destination (`aws s3 cp --zz a --zz b x y`,
/// where each may have taken the next word) is read for the same pairs of
/// the different words that may be one and the names of its files.
pub(super) const MAX_ITEM_PAIRS: usize = 64 * 64;
