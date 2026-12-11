//! The rules about files: what a line deletes, moves, copies and writes.

use super::{
    certutil_writes, dd_outputs, downloads_to, formats_from_files, logged_to, or_here,
    sources_and_destination, Checker, CONTENTS, COPY_VALUED,
};
use crate::launch::{find_may_act_on, find_outputs, find_targets, find_unread_primary, perl_edits};
use crate::path::{self, Access, Place};
use crate::powershell::{Param, Params, EXPORT_CLIXML, EXPORT_CSV};
use crate::unit::{
    could_be, flagged, has_flag, has_switch, may_be_option, operands, operands_split, plain,
    switch_value, unread_option, Arg, Flagged, Scope, Unit,
};
use crate::{Rule, Shell};
use milo_guards_core::spelling::glob;
use std::borrow::Cow;

mod cmd_commands;
mod copy_tools;
mod items;
mod outputs;
mod renames;
mod sed;

use cmd_commands::{builtin, folder_of, names_exe, sdelete, taken, valued, written, ROBOCOPY_LOGS};
use copy_tools::{fetched, leaves};
pub(super) use copy_tools::{remote, rsync_operands};
use items::{
    content_params, dedup, from_pipe, is_splat, item_path, narrowed, one_name, MAX_ITEM_TEXT,
};
pub(super) use items::{free, item_paths, named_lists, positionals, splatted, MAX_ITEM_PAIRS};
pub(super) use outputs::saved_to;
use outputs::{outfiles, unread_wget_command};
use sed::sed_files;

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
}

impl Checker<'_> {}

impl Checker<'_> {}

impl Checker<'_> {}

impl Checker<'_> {}
