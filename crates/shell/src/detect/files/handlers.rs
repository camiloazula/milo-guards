//! The handlers of the files table that take more than a few lines.
//!
//! They are for the programs that delete, move, copy, link and write files.

use super::cmd_commands::{
    builtin, folder_of, is_switch_with_value, sdelete, written, ROBOCOPY_LOGS,
};
use super::copy_tools::{fetched, leaves, rsync_leaves};
use super::copy_tools::{remote, rsync_operands};
use super::items::{
    content_params, dedup, from_pipe, is_splat, item_path, narrowed, one_name, MAX_ITEM_TEXT,
};
use super::items::{item_paths, splatted};
use super::outputs::{outfiles, unread_wget_command};
use super::sed::sed_files;
use crate::detect::writes::CopyDepth;
use crate::detect::{
    dd_outputs, downloads_to, formats_from_files, logged_to, or_here, sources_and_destination,
    Checker, CONTENTS, COPY_VALUED,
};
use crate::launch::{find_may_act_on, find_outputs, find_targets, find_unread_primary};
use crate::path::{self, Access, Place};
use crate::powershell::{Param, Params, EXPORT_CLIXML, EXPORT_CSV};
use crate::programs::downloaders::saved_to;
use crate::programs::item_cmdlets::{free, named_lists};
use crate::unit::{
    could_be, flagged, has_flag, has_switch, may_be_option, operands, plain, switch_value,
    unread_option, Arg, Flagged, Unit,
};
use crate::{Rule, Shell};
use milo_guards_core::spelling::glob;
use std::borrow::Cow;

impl Checker<'_> {
    /// Judges `sdelete`, which deletes what it is given or wipes a drive's free space.
    ///
    /// Sysinternals' secure delete overwrites what it deletes, and
    /// with `-z` or `-c` the free space of a drive.
    pub(super) fn judge_sdelete(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let given = sdelete(args);
        if given.wipes_free_space {
            self.add_finding(
                Rule::WipeDisk,
                crate::detect::system::FREE_SPACE,
                given.operands.first().copied(),
            );
        } else {
            self.judge_delete(unit, &given.operands, "deletes");
        }
    }

    /// Judges `find` with `-delete`, which deletes what the search finds.
    ///
    /// Some dynamic arguments may be the option that deletes (`-delete`,
    /// `--delete`, `/MIR`) or edits in place (`-i`). Such an argument is taken
    /// as given, and the finding says it may. These are one that may split into
    /// words, one that starts with `-`, and in find's expression any that is
    /// not a test's value.
    pub(super) fn judge_find_deletes(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let flagged = Flagged::written(args.iter().any(|arg| arg.known() == Some("-delete")))
            .or_unread(unread_option(args, shell) || find_unread_primary(args));
        // `-delete` removes a file or an empty folder, never what a
        // folder holds: a protected file whose name the search never
        // acts on is not among what it deletes.
        self.judge_when_flagged(flagged, |checker| {
            let found = find_targets(args);
            let picks = find_may_act_on(args);
            checker.judge_delete_found(unit, &found.iter().collect::<Vec<_>>(), "deletes", &picks);
        });
        // `find -L` follows the links it meets: what `-delete`
        // removes below a folder includes what the links the caller
        // names there land on.
        let follows = args
            .iter()
            .any(|arg| matches!(arg.known(), Some("-L" | "-follow") | None));
        if follows && args.iter().any(|arg| arg.known() == Some("-delete")) {
            for target in &crate::launch::find_starts(args) {
                if let Some(words) = self.resolver.linked(unit.dir.as_deref(), target, shell) {
                    self.add_finding(Rule::Delete, format!("deletes {words}"), Some(target));
                }
            }
        }
        // `-fprint FILE` and its kin write the file as `>` would,
        // and `-fprintf FILE FORMAT` writes any text it is given.
        for file in find_outputs(args) {
            self.judge_content_write(shell, unit.scope(), file, "writes to");
        }
    }

    /// Judges cmd's `del` and `erase`, which delete the files named.
    pub(super) fn judge_cmd_del(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let targets = builtin(key, args);
        let search = has_switch(args, "s");
        for target in &targets {
            let before = self.found.len();
            self.judge_delete(unit, &[target.as_ref()], "deletes");
            // `/s` deletes the names that match in every folder
            // below too, as a search finds them (`del /s *.yaml`).
            if search && self.found.len() == before {
                if let Some(text) = target.known() {
                    let at = text.rfind(['/', '\\', ':']).map_or(0, |at| at + 1);
                    let found = path::found_in(&folder_of(&text[..at]));
                    self.judge_delete(unit, &[&Arg::Known(found)], "deletes");
                }
            }
        }
        if search {
            let targets: Vec<Arg> = targets.into_iter().map(Cow::into_owned).collect();
            self.judge_del_search(unit, &targets);
        }
    }

    /// Judges `Remove-Item`, which deletes the items its parameters or the pipeline name.
    pub(super) fn judge_remove_item(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let params = Params::read(args);
        let mut targets: Vec<&Arg> = params
            .values(&["path", "literalpath"])
            .into_iter()
            .flat_map(|value| unit.list(value).unwrap_or_else(|| vec![value]))
            .collect();
        targets.extend(free(unit, &params));
        if targets.is_empty() && from_pipe(unit) {
            self.judge_delete(unit, &[&Arg::Input], "deletes");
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
            self.judge_delete(unit, &targets, "deletes");
        }
    }

    /// Judges `mv`, which moves what is named away and writes where it lands.
    pub(super) fn judge_mv(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let (sources, destination) = sources_and_destination(args, &["-S", "--suffix"], shell);
        if shell == Shell::Posix {
            self.judge_move_link(unit, &sources, "moves");
        } else {
            self.judge_move_away(unit, &sources, "moves");
        }
        if let Some(destination) = destination {
            self.judge_copy_to(
                shell,
                unit.scope(),
                &leaves(unit, &sources),
                &destination,
                CopyDepth::Top,
            );
        }
    }

    /// Judges `cp` and `install`, which write where each source lands.
    pub(super) fn judge_cp(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let recursive = key == "cp"
            && (has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None)
                || has_flag(args, Some('a'), Some("archive")));
        if let (sources, Some(destination)) = sources_and_destination(args, &COPY_VALUED, shell) {
            let leaves = leaves(unit, &sources);
            self.judge_copy_to(
                shell,
                unit.scope(),
                &leaves,
                &destination,
                CopyDepth::recursive_if(recursive),
            );
        }
    }

    /// Judges `ln`, which reaches each target through the link and writes the link.
    pub(super) fn judge_ln(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // A link reaches its target through a name inside the
        // workspace, so a later write or delete of the link lands on
        // whatever it points at.
        let (sources, destination) = sources_and_destination(args, &["-S", "--suffix"], shell);
        for source in &sources {
            self.judge_link_to(shell, unit.scope(), source);
        }
        if let Some(destination) = destination {
            self.judge_copy_to(
                shell,
                unit.scope(),
                &leaves(unit, &sources),
                &destination,
                CopyDepth::Top,
            );
        }
    }

    /// Judges cmd's `copy`, `xcopy` and `move`, which write where each source lands.
    pub(super) fn judge_cmd_copy(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // `xcopy /exclude:list.txt` names a file of strings to skip,
        // which it reads: no operand.
        let kept = args
            .iter()
            .filter(|arg| key != "xcopy" || !is_switch_with_value(arg, &["exclude"]));
        let operands = builtin(key, kept);
        let mut operands: Vec<&Arg> = operands.iter().map(AsRef::as_ref).collect();
        if key == "move" && operands.len() >= 2 {
            self.judge_move_away(unit, &operands[..operands.len() - 1], "moves");
        }
        // `copy` and `xcopy` given only a source copy it into the
        // folder the line is in.
        let here = Arg::Known(".".to_string());
        if key != "move" && operands.len() == 1 {
            operands.push(&here);
        }
        if operands.len() >= 2 {
            if let Some(destination) = operands.last() {
                let recursive = key == "xcopy" && (has_switch(args, "s") || has_switch(args, "e"));
                let sources = &operands[..operands.len() - 1];
                let leaves = leaves(unit, sources);
                self.judge_copy_to(
                    shell,
                    unit.scope(),
                    &leaves,
                    destination,
                    CopyDepth::recursive_if(recursive),
                );
            }
        }
    }

    /// Judges the log and job files `robocopy` writes.
    ///
    /// A log or a job file it writes, and a job file it reads, are switches
    /// with a value, not folders or files to copy. A dynamic value (`/LOG:%X%`)
    /// is a write to a dynamic place.
    fn judge_robocopy_files(&mut self, unit: &Unit) {
        for arg in &unit.args {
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
                self.judge_content_write(unit.shell, unit.scope(), &log, "writes a log to");
            }
            if let Some(value) = switch_value(text, &["save"]) {
                let job = file(format!("{value}.rcj"));
                self.judge_content_write(unit.shell, unit.scope(), &job, "writes to");
            }
        }
    }

    /// Judges `robocopy`, which copies folders and writes the log and job files it names.
    pub(super) fn judge_robocopy(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        self.judge_robocopy_files(unit);
        // A job file holds folders and switches of its own, which the
        // guard never sees.
        if let Some(job) = args.iter().find(|arg| is_switch_with_value(arg, &["job"])) {
            self.add_finding(
                Rule::Unknown,
                "copies by a job file the guard does not read",
                Some(job),
            );
        }
        let operands: Vec<&Arg> = plain(args)
            .into_iter()
            .filter(|arg| {
                !is_switch_with_value(arg, &ROBOCOPY_LOGS)
                    && !is_switch_with_value(arg, &["save", "job"])
            })
            .collect();
        if let Some(destination) = operands.get(1) {
            let flagged = Flagged::written(has_switch(args, "mir") || has_switch(args, "purge"))
                .or_unread(unread_option(args, shell));
            self.judge_when_flagged(flagged, |checker| {
                checker.judge_delete(unit, &[destination], "deletes files in");
            });
            // `/MOV` and `/MOVE` delete each file of the first folder
            // once it is copied.
            if has_switch(args, "mov") || has_switch(args, "move") {
                self.judge_move_away(unit, &operands[..1], "moves");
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
            self.judge_copy_to(
                shell,
                unit.scope(),
                &leaves,
                destination,
                CopyDepth::recursive_if(recursive),
            );
        }
    }

    /// Judges `rsync`, which writes and deletes what it copies, here or on another machine.
    pub(super) fn judge_rsync(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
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
                self.add_finding(
                    Rule::Delete,
                    "deletes files on another machine",
                    Some(source),
                );
            }
            self.judge_delete(unit, &here, "deletes");
        }
        if operands.len() >= 2 {
            if let Some(destination) = operands.last().filter(|destination| !remote(destination)) {
                let flagged = Flagged::written(
                    args.iter()
                        .any(|arg| arg.known().is_some_and(|text| text.starts_with("--delete"))),
                )
                .or_unread(may_be_option(args, shell, |start| {
                    could_be(start, None, Some("delete")) || start.starts_with("--delete")
                }));
                self.judge_when_flagged(flagged, |checker| {
                    checker.judge_delete(unit, &[destination], "deletes files in");
                });
                let recursive = has_flag(args, Some('r'), Some("recursive"))
                    || has_flag(args, Some('a'), Some("archive"));
                let sources = &operands[..operands.len() - 1];
                let leaves = rsync_leaves(unit, sources);
                self.judge_copy_to(
                    shell,
                    unit.scope(),
                    &leaves,
                    destination,
                    CopyDepth::recursive_if(recursive),
                );
            }
        }
    }

    /// Judges `Rename-Item`, which writes the new name in each source's folder.
    ///
    /// Renaming: the new name is a name in the source's folder, and
    /// that is where the file lands.
    pub(super) fn judge_rename_item(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // `-NewName` (and what abbreviates it) is taken as `-Name`,
        // which takes a value: the shared list of value parameters
        // is not changed for one cmdlet's own.
        let renamed_args: Vec<Arg> = args.iter().map(new_name_as_name).collect();
        let params = Params::read(&renamed_args);
        // Every path and positional is the item or the new name. A new name
        // made at run time (`$name`, `($a + 'x')`) after the first positional
        // is not where the item is, unless the guard cannot tell which is
        // which. It cannot with a bare `-n`, which, taken as a switch, leaves
        // its value among the positionals. Nor can it with a `--`, or a splat
        // (`@p` may bind `-Path` or `-NewName`).
        let doubtful = params
            .named
            .iter()
            .any(|(name, value)| value.is_none() && "newname".starts_with(name.as_str()))
            || params.ended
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
        self.judge_move_away(unit, &items.iter().collect::<Vec<_>>(), "renames");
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
        self.judge_renamed_to(unit, &sources, name);
        // The new name is a name, not a path; one that holds a
        // separator also names a folder the item is moved to.
        if let Some(name) = name.filter(|name| {
            name.known()
                .is_some_and(|name| name.contains(['\\', '/', ':']))
        }) {
            self.judge_write_as(shell, unit.scope(), name, "renames to", Access::Item);
        }
    }

    /// Judges `Clear-Item` and `Set-Item`, which write the items they name.
    ///
    /// A registry key or an item of another provider: judged by where
    /// its path lands, as `Remove-Item` is.
    pub(super) fn judge_item_content(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let verb = if key == "clear-item" {
            "clears"
        } else {
            "changes"
        };
        let params = Params::read(args);
        // `Set-Item Env:JAVA_HOME 'C:\Program Files\Java'`: on the
        // session's own drives the word after the item is its value,
        // as `-Value` is, and no path.
        let items = item_paths(unit, &params, &["path", "literalpath"]);
        let session = key == "set-item"
            && !items.is_empty()
            && items.iter().all(|item| {
                matches!(
                    self.landing_of(shell, unit.scope(), item, Access::Item),
                    Place::Session(_)
                )
            });
        let targets = if session {
            self.listed_paths(unit, items)
        } else {
            self.items_of_list_cmdlet(unit, &params)
        };
        for target in targets {
            self.judge_write_as(shell, unit.scope(), &target, verb, Access::Item);
        }
    }

    /// Judges `mkdir`, `touch` and `mkfifo`, which create the files and folders named.
    ///
    /// Creating a file or folder beyond the workspace: `touch
    /// ~/.hushlogin` changes what login does.
    pub(super) fn judge_make_files(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for target in operands(
            args,
            &["-m", "--mode", "-r", "--reference", "-d", "--date", "-t"],
        ) {
            if key == "mkdir" {
                self.judge_make_folder(shell, unit.scope(), target, Access::Content);
            } else {
                self.judge_content_write(shell, unit.scope(), target, "creates");
            }
        }
    }

    /// Judges `sed`, which edits the files `-i` names and runs what its script runs.
    pub(super) fn judge_sed(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let flagged = flagged(args, shell, Some('i'), Some("in-place"));
        self.judge_when_flagged(flagged, |checker| {
            for file in sed_files(args) {
                checker.judge_content_write(shell, unit.scope(), file, "edits");
            }
        });
        // The commands of the script that run a program or write a
        // file; one it cannot split or read is not read.
        let script_args = self.sed_script_args(shell, args);
        let acts = crate::programs::sed_script::read(&script_args);
        if let Some(script) = acts.runs {
            self.add_finding(
                Rule::Unknown,
                "runs a command the guard does not read",
                Some(script),
            );
        }
        if let Some(file) = acts.script_file {
            self.add_finding(
                Rule::Unknown,
                "runs a sed script the guard does not read",
                Some(file),
            );
        }
        if let Some(script) = acts.unread {
            self.add_finding(
                Rule::Unknown,
                "runs a sed script the guard cannot read",
                Some(script),
            );
        }
        for file in &acts.writes {
            self.judge_content_write(shell, unit.scope(), file, "writes to");
        }
    }

    /// Returns the items a content cmdlet `key` writes, before `New-Item`'s `-Name`.
    ///
    /// They are its paths, or what the stage before it lists.
    fn content_targets(&self, unit: &Unit, key: &str, params: &Params<'_>) -> Vec<Arg> {
        if key == "new-item" {
            // Only `-Path` is positional, so with no `-Path` named
            // every positional is judged (an extra one only makes
            // the command fail).
            let mut folders = named_lists(unit, params, &["path"]);
            if folders.is_empty() {
                folders = free(unit, params);
            }
            folders.extend(unit.args.iter().filter(|arg| is_splat(arg)));
            let folders = dedup(folders);
            if folders.is_empty() && from_pipe(unit) {
                self.listed_paths(unit, Vec::new())
            } else {
                folders.into_iter().cloned().collect()
            }
        } else {
            let files = item_paths(unit, params, &["path", "literalpath", "filepath"]);
            // `Out-File` and `Tee-Object` take no path from the
            // pipeline: what they are handed is what they write.
            if matches!(key, "out-file" | "tee-object") {
                files.into_iter().cloned().collect()
            } else {
                self.listed_paths(unit, files)
            }
        }
    }

    /// Judges a cmdlet that writes content into items or makes them.
    ///
    /// Examples are `Set-Content` and `New-Item`.
    pub(super) fn judge_write_content(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let params = Params::cmdlet(args, content_params(key));
        let mut targets = self.content_targets(unit, key, &params);
        let verb = if key == "clear-content" {
            "empties"
        } else {
            "writes to"
        };
        // Only `Out-File` and `Tee-Object` need a file system path. A
        // `New-Item` makes a key in the registry. And `Set-Content`,
        // `Add-Content` and `Clear-Content` take an item of the `Env:`,
        // `Variable:`, `Function:` and `Alias:` providers (`Set-Content NUL
        // ...` in `Function:` defines a function named NUL).
        let access = if matches!(key, "out-file" | "tee-object") {
            Access::Content
        } else {
            Access::Item
        };
        if key == "new-item" {
            targets = new_item_paths(unit, &params, &targets);
        }
        let kind = params.values(&["itemtype"]);
        let kind = kind.first().and_then(|kind| kind.known());
        // `New-Item -ItemType Directory` makes a folder, not a file.
        let folder = key == "new-item"
            && kind.is_some_and(|kind| kind.to_ascii_lowercase().starts_with('d'));
        for target in &targets {
            if folder {
                self.judge_make_folder(shell, unit.scope(), target, access);
            } else {
                self.judge_write_as(shell, unit.scope(), target, verb, access);
            }
        }
        // A link reaches what it names, as `ln` does. A dynamic type may be a
        // link's. With no `-Value`, the target is what the stage before hands
        // on.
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
                self.judge_link_to(shell, unit.scope(), value);
            }
        }
    }

    /// Judges a cmdlet that writes the properties of an item, such as `Set-ItemProperty`.
    pub(super) fn judge_set_item_property(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let params = Params::read_property(args);
        let mut targets = params.values(&["path", "literalpath"]);
        // The first positional and every known one are judged. Every
        // positional is judged when the guard cannot tell which is the path.
        // It cannot with a bare named parameter that may take a value: `-n`,
        // taken as a switch, leaves its value among the positionals. Nor can it
        // with a `--` or a splat (`@p` may bind `-Path`).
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
        // With no path, the items the stage before passes on.
        for target in self.listed_paths(unit, targets) {
            self.judge_write_as(shell, unit.scope(), &target, "changes", Access::Item);
        }
    }

    /// Judges `dd`, which writes the files its operands name.
    ///
    /// A dynamic output may be a disk: an unknown output of `cp` is a write,
    /// and one of `dd` writes over a disk.
    pub(super) fn judge_dd(&mut self, unit: &Unit) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for file in dd_outputs(args, shell) {
            if self.judge_if_write_in_home(shell, unit.scope(), &file) {
                continue;
            }
            let place = self.write_landing_of(shell, unit.scope(), &file, Access::Content);
            // Another user's home folder may be kept anywhere, in
            // `/dev` too.
            let other = file
                .known()
                .is_some_and(|text| self.resolver.other_home(text, shell));
            if file.known().is_some() && place != Place::Unknown && !other {
                self.judge_content_write(shell, unit.scope(), &file, "writes to");
            } else {
                self.add_finding(
                    Rule::WipeDisk,
                    "writes over a disk or file only known when it runs",
                    Some(&file),
                );
            }
        }
    }

    /// Judges the files `curl` and `wget` save, log to and read options from.
    ///
    /// In PowerShell the key is `curl` only for the program itself
    /// (`curl.exe`): a bare `curl` is `Invoke-WebRequest`.
    pub(super) fn judge_downloader_files(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for file in downloads_to(key, args) {
            self.judge_content_write(shell, unit.scope(), &file, "writes to");
        }
        // And the files they log to and keep state in: curl's
        // `-D` and `-c`, wget's `-o` and `-a`.
        for file in logged_to(key, args, shell) {
            self.judge_content_write(shell, unit.scope(), &file, "writes to");
        }
        // curl's `-K` and wget's `--config` hold options the line
        // does not show: a file to upload, one to write, a URL. So
        // does a file a variable names in front of it (`WGETRC`,
        // `CURL_HOME`'s `.curlrc`), and a wgetrc command `-e` runs
        // that the guard does not read. A `-w @FILE` format is read
        // from a file, as options are.
        let options = crate::detect::secrets::option_files(key, args)
            .into_iter()
            .next()
            .or_else(|| formats_from_files(key, args).into_iter().next())
            .or_else(|| self.settings_from_variable(key, unit, shell));
        if let Some(file) = options {
            self.add_finding(
                Rule::Unknown,
                "takes options from a file the guard does not read",
                Some(&file),
            );
        }
        if let Some(plugin) = (key == "wget")
            .then(|| crate::programs::downloaders::plugin_option(args))
            .flatten()
        {
            self.add_finding(
                Rule::Unknown,
                "loads a plugin the guard does not read",
                Some(&plugin),
            );
        }
        if let Some(command) = (key == "wget").then(|| unread_wget_command(args)).flatten() {
            self.add_finding(
                Rule::Unknown,
                "runs a wgetrc command the guard does not read",
                Some(&command),
            );
        }
    }

    /// Judges `split` and `csplit`, which write the pieces of a file.
    ///
    /// The pieces `split` and `csplit` cut a file into are written
    /// by the prefix and a suffix.
    pub(super) fn judge_file_splitters(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for name in crate::launch::pieces_names(key, args) {
            // A pattern stands for the names not judged one by one.
            let verb = if name.known().is_some_and(|text| text.contains('?')) {
                "writes pieces that may be"
            } else {
                "writes to"
            };
            self.judge_content_write(shell, unit.scope(), &name, verb);
        }
    }

    /// Judges where a copy by `scp`, `sftp`, `rclone` or a cloud copier lands here.
    ///
    /// A copy from another machine writes where it lands on this one,
    /// as `cp` and `rsync` do.
    pub(super) fn judge_remote_copies(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for file in outfiles(key, args) {
            self.judge_content_write(shell, unit.scope(), &file, "writes to");
        }
        if let Some(copy) = fetched(key, args) {
            let sources: Vec<&Arg> = copy.sources.iter().collect();
            let leaves = leaves(unit, &sources);
            self.judge_copy_to_each(
                shell,
                unit.scope(),
                &leaves,
                &copy.destinations,
                CopyDepth::recursive_if(copy.recursive),
            );
        }
    }

    /// Judges the files `aria2c`, `http`, `xh` and the BITS tools save.
    pub(super) fn judge_other_downloads(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        for file in saved_to(key, args) {
            self.judge_content_write(shell, unit.scope(), &file, "writes to");
        }
        // aria2c's `--conf-path` and `-i` hold options the line does not show,
        // and the lines of the second may carry options of their own. So does
        // the configuration file it reads from the folder a variable names in
        // front of it.
        if key == "aria2c" {
            let options = crate::programs::downloaders::aria2c_option_files(args)
                .into_iter()
                .next()
                .or_else(|| {
                    (!crate::programs::downloaders::aria2c_no_conf(args))
                        .then(|| self.settings_from_variable(key, unit, shell))
                        .flatten()
                });
            if let Some(file) = options {
                self.add_finding(
                    Rule::Unknown,
                    "takes options from a file the guard does not read",
                    Some(&file),
                );
            }
        }
    }

    /// Judges `Export-Csv` and `Export-Clixml`, which write the file they name.
    pub(super) fn judge_export_files(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        let own: &[Param] = if key == "export-csv" {
            &EXPORT_CSV
        } else {
            &EXPORT_CLIXML
        };
        let params = Params::cmdlet(args, own);
        for file in item_paths(unit, &params, &["path", "literalpath"]) {
            self.judge_content_write(shell, unit.scope(), file, "writes to");
        }
    }

    /// Judges a file a program writes because its line names it (`sort -o`).
    ///
    /// These are the file or folder a few programs write that their line
    /// names:
    /// - `sort -o`, and Windows' `sort /o`. In PowerShell a bare `sort` is
    ///   `Sort-Object`, and only `sort.exe` is the program.
    /// - git's `archive -o` and `clone`.
    /// - A copy out of a bucket or a pod.
    pub(super) fn judge_named_outputs(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        // `git config --file` given a workspace repository's own
        // config by its full path is `--local`, as `.git/config` is.
        let config = key == "git"
            && args
                .get(crate::launch::git_global(args).at)
                .and_then(Arg::known)
                == Some("config");
        for file in crate::detect::saves::saved_files(key, args, shell) {
            if config
                && self
                    .resolver
                    .workspace_git_config(unit.dir.as_deref(), &file, shell)
            {
                continue;
            }
            self.judge_content_write(shell, unit.scope(), &file, "writes to");
        }
    }
}

/// Returns `arg` of `Rename-Item` with `-NewName`, or what abbreviates it, taken as `-Name`.
fn new_name_as_name(arg: &Arg) -> Arg {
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
}

/// Returns the items `New-Item` makes at `targets`, its paths.
fn new_item_paths(unit: &Unit, params: &Params<'_>, targets: &[Arg]) -> Vec<Arg> {
    // With `-Name` the path is optional: no path, or a `$null`
    // one, makes the item in the folder the line is in.
    let mut targets: Vec<Arg> = targets.iter().map(or_here).collect();
    if targets.is_empty() {
        targets.push(Arg::Known(".".to_string()));
    }
    // The item is `Path\Name`, with any `..` in the name applied, so a device
    // path is never the item itself. The `-Name` parameter is one name: a list
    // given to it is joined into one, with a space between the items. Every
    // path with a long name is more text than the line holds. Past that, the
    // item is a dynamic path.
    if let Some(name) = params.values(&["name"]).first() {
        let name = one_name(unit, name);
        targets = if targets.len().saturating_mul(name.text().len()) > MAX_ITEM_TEXT {
            vec![Arg::Unknown(name.text().to_string())]
        } else {
            targets.iter().map(|path| item_path(path, &name)).collect()
        };
    }
    targets
}
