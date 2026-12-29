//! The rules about files: what a line deletes, moves, copies and writes.

use super::{certutil_writes, Checker};
use crate::launch::perl_edits;
use crate::path::{Access, Place};
use crate::powershell::Params;
use crate::unit::{has_flag, has_switch, operands, operands_split, Arg, Scope, Unit};
use crate::{Rule, Shell};

mod cmd_commands;
mod copy_tools;
mod handlers;
mod items;
mod outputs;
mod renames;
mod sed;

use cmd_commands::{builtin, names_exe, taken};
pub(super) use copy_tools::{remote, rsync_operands};
use items::from_pipe;
pub(super) use items::{item_paths, splatted, MAX_ITEM_PAIRS};
use renames::RenameTool;
pub(super) use sed::sed_files;

impl Checker<'_> {
    /// Judges a write to a sensitive file below a dynamic folder.
    ///
    /// The file is a key, a credential or a file a tool runs on its own
    /// (`of=$X/.ssh/authorized_keys`). The write is a write to that file in
    /// the home folder, which the folder may be. The finding says so, in
    /// the words of the place, as a read of the key does. The answer is
    /// whether it found one. A name that is no such file (`of=$X/out`) is not.
    pub(super) fn judge_if_write_in_home(
        &mut self,
        shell: Shell,
        scope: Scope<'_>,
        file: &Arg,
    ) -> bool {
        let windows = shell != Shell::Posix || self.split.on_windows();
        for home in self.home_places(file, shell, windows) {
            let place = self.resolver.place_into(
                Scope { dir: None, ..scope },
                &home,
                shell,
                Access::Content,
            );
            // A path under a folder the caller protects is `Protected` to core,
            // which hides a key it is. So the write keeps the caller's words,
            // as a write of the key written out does.
            let words = match place {
                Place::Sensitive(words, _) => Some(words),
                Place::Protected(words) => self
                    .resolver
                    .named_secret(None, &home, shell)
                    .map(|_| words),
                Place::Inside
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
            };
            if let Some(words) = words {
                self.add_finding(Rule::Overwrite, format!("writes to {words}"), Some(&home));
                return true;
            }
        }
        false
    }

    /// Judges a program that deletes, moves, copies, packs or writes files.
    ///
    /// Each `judge_if_*` method below tries one kind of program in turn. The
    /// first that knows `key` judges it, and the rest are skipped.
    pub(super) fn judge_file_ops(&mut self, unit: &Unit, key: &str) {
        let _ = self.judge_if_deletes(unit, key)
            || self.judge_if_moves_or_copies(unit, key)
            || self.judge_if_archives(unit, key)
            || self.judge_if_writes_content(unit, key)
            || self.judge_if_writes_elsewhere(unit, key);
    }

    /// Judges `key` if it is a program that deletes files.
    ///
    /// Returns whether it is one.
    pub(super) fn judge_if_deletes(&mut self, unit: &Unit, key: &str) -> bool {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        match key {
            // Deleting.
            // `rm` and `unlink` delete a link they are given; `srm`
            // overwrites what it points to first.
            "rm" | "unlink" if shell == Shell::Posix => {
                self.judge_delete_link(unit, &operands(args, &[]), "deletes");
            }
            "rm" | "unlink" | "srm" => self.judge_delete(unit, &operands(args, &[]), "deletes"),
            // Sysinternals' secure delete overwrites what it deletes, and
            // with `-z` or `-c` the free space of a drive.
            "sdelete" | "sdelete64" => self.judge_sdelete(unit),
            "shred" => self.judge_delete(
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
                    self.judge_delete(unit, &operands(args, &[]), "deletes");
                }
            }
            // A dynamic argument may be the option that deletes (`-delete`,
            // `--delete`, `/MIR`) or edits in place (`-i`). Such an argument is
            // taken as given, and the finding says it may. A dynamic argument
            // may be that option when it is one of these:
            // - one that may split into words;
            // - one that starts with `-`;
            // - in the expression of `find`, any that is not a test's value.
            "find" if shell == Shell::Posix => self.judge_find_deletes(unit),
            "del" | "erase" if shell == Shell::Cmd => self.judge_cmd_del(unit, key),
            "rd" | "rmdir" if shell == Shell::Cmd && has_switch(args, "s") => {
                let targets = builtin(key, args);
                let targets: Vec<&Arg> = targets.iter().map(AsRef::as_ref).collect();
                // `rd /s` of a junction removes the junction, not what it
                // points to.
                self.judge_delete_link(unit, &targets, "deletes");
            }
            "remove-item" => self.judge_remove_item(unit),
            "patch" => self.judge_patch(unit),
            "clear-recyclebin" => self.add_finding(Rule::Delete, "empties the recycle bin", None),
            _ => return false,
        }
        true
    }

    /// Judges `key` if it is a program that moves, copies, renames or links files.
    ///
    /// Returns whether it is one.
    fn judge_if_moves_or_copies(&mut self, unit: &Unit, key: &str) -> bool {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        match key {
            // Moving and copying: what is moved away, and where it lands.
            "mv" if shell != Shell::PowerShell => self.judge_mv(unit),
            "cp" | "install" if shell != Shell::PowerShell => self.judge_cp(unit, key),
            "ln" if shell != Shell::PowerShell => self.judge_ln(unit),
            "copy" | "xcopy" | "move" if shell == Shell::Cmd => self.judge_cmd_copy(unit, key),
            "robocopy" => self.judge_robocopy(unit),
            "rsync" => self.judge_rsync(unit),
            "copy-item" | "move-item" => self.judge_copy_item(unit, key),
            "foreach-object" if shell == Shell::PowerShell && from_pipe(unit) => {
                self.judge_file_method(unit);
            }

            // Renaming: the new name is a name in the source's folder, and
            // that is where the file lands.
            "rename-item" if shell == Shell::PowerShell => self.judge_rename_item(unit),
            "ren" | "rename" if shell == Shell::Cmd => {
                let operands = builtin(key, args);
                if let [source, name, ..] = operands.as_slice() {
                    self.judge_rename(unit, &[source.as_ref()], Some(name.as_ref()));
                }
            }
            // `rename` is util-linux's or perl's; the others are only perl's.
            "rename" | "rename.ul" if shell == Shell::Posix => {
                self.judge_rename_tool(unit, RenameTool::UtilLinuxOrPerl);
            }
            "perl-rename" | "prename" | "file-rename" if shell == Shell::Posix => {
                self.judge_rename_tool(unit, RenameTool::Perl);
            }
            // `mklink [/d|/h|/j] link target` makes `link`.
            "mklink" if shell == Shell::Cmd => {
                if let [link, target, ..] = taken(key, args).as_slice() {
                    self.judge_content_write(shell, unit.scope(), link, "writes to");
                    self.judge_link_to(shell, unit.scope(), target);
                }
            }
            // A registry key or an item of another provider: judged by where
            // its path lands, as `Remove-Item` is.
            "clear-item" | "set-item" => self.judge_item_content(unit, key),
            _ => return false,
        }
        true
    }

    /// Judges `key` if it is a program that packs, unpacks or compresses files.
    ///
    /// Returns whether it is one.
    fn judge_if_archives(&mut self, unit: &Unit, key: &str) -> bool {
        let shell = unit.shell;
        match key {
            // Unpacking an archive writes into the folder it unpacks to, and
            // packing one writes the archive; packing with
            // `--remove-files`, `-m` or `-sdel` deletes what it packs, as
            // `rar m` does.
            "tar" | "gtar" | "bsdtar" | "7z" | "7za" | "7zr" | "7zz" | "rar" | "zip" => {
                self.judge_archiver(unit, key);
                self.judge_pack_and_remove(unit, key);
            }
            "unzip" | "bsdunzip" | "expand-archive" | "compress-archive" | "cpio" | "gcpio"
            | "bsdcpio" | "ditto" | "pax" | "unrar" | "winrar" | "unar" | "jar" | "aunpack"
            | "atool" | "apack" | "arepack" => self.judge_archiver(unit, key),
            // `python3 -m zipfile -e a.zip DIR`.
            key if crate::launch::is_python(key) => self.judge_archiver(unit, key),
            // A compressor replaces the file it is given with the file it
            // writes.
            key if super::compressors::spec(key, shell).is_some() => {
                self.judge_compressor(unit, key);
            }
            // Windows' own `compress` writes its last operand.
            "compress" => self.judge_windows_compress(unit),
            _ => return false,
        }
        true
    }

    /// Judges `key` if it is a program that writes into files or registry items.
    ///
    /// Returns whether it is one.
    fn judge_if_writes_content(&mut self, unit: &Unit, key: &str) -> bool {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        match key {
            // Writing into files.
            "truncate" => {
                for target in operands(args, &["-s", "--size", "-r", "--reference"]) {
                    self.judge_content_write(shell, unit.scope(), target, "truncates");
                }
            }
            // Creating a file or folder beyond the workspace: `touch
            // ~/.hushlogin` changes what login does.
            "mkdir" | "touch" | "mkfifo" if shell != Shell::PowerShell => {
                self.judge_make_files(unit, key);
            }
            "md" if shell == Shell::Cmd => {
                for target in taken(key, args) {
                    self.judge_make_folder(shell, unit.scope(), target, Access::Content);
                }
            }
            "sed" | "gsed" => self.judge_sed(unit),
            "perl" if shell == Shell::Posix => {
                for file in perl_edits(args).unwrap_or_default() {
                    self.judge_content_write(shell, unit.scope(), file, "edits");
                }
            }
            "tee" if shell != Shell::PowerShell => {
                for target in operands(args, &[]) {
                    self.judge_content_write(shell, unit.scope(), target, "writes to");
                }
            }
            "set-content" | "add-content" | "out-file" | "tee-object" | "new-item"
            | "clear-content" => self.judge_write_content(unit, key),
            "set-itemproperty"
            | "new-itemproperty"
            | "remove-itemproperty"
            | "clear-itemproperty"
            | "rename-itemproperty" => self.judge_set_item_property(unit),
            // A value moved or copied between keys: the path, the destination and
            // any argument that may stand for either are judged.
            "copy-itemproperty" | "move-itemproperty" => {
                let params = Params::read(args);
                let mut targets = params.values(&["path", "literalpath", "destination"]);
                targets.extend(params.positional.iter().copied());
                for target in targets {
                    self.judge_write_as(shell, unit.scope(), target, "changes", Access::Item);
                }
            }
            _ => return false,
        }
        true
    }

    /// Judges `key` if it saves a download, a copy from another machine or an edit.
    ///
    /// Returns whether it is one.
    fn judge_if_writes_elsewhere(&mut self, unit: &Unit, key: &str) -> bool {
        let args = unit.args.as_slice();
        let shell = unit.shell;
        match key {
            // A dynamic output may be a disk: an unknown output of `cp` is a
            // write, and one of `dd` writes over a disk.
            "dd" => self.judge_dd(unit),
            // In PowerShell the key is `curl` only for the program itself
            // (`curl.exe`): a bare `curl` is `Invoke-WebRequest`.
            "curl" | "wget" => self.judge_downloader_files(unit, key),
            // The pieces `split` and `csplit` cut a file into are written
            // by the prefix and a suffix.
            "split" | "csplit" if shell == Shell::Posix => self.judge_file_splitters(unit, key),
            "certutil" => {
                for file in certutil_writes(args) {
                    self.judge_content_write(shell, unit.scope(), &file, "writes to");
                }
            }
            // A copy from another machine writes where it lands on this one,
            // as `cp` and `rsync` do.
            "scp" | "sftp" | "rclone" | "aws" | "gsutil" | "gcloud" | "azcopy" => {
                self.judge_remote_copies(unit, key);
            }
            "aria2c" | "http" | "https" | "xh" | "bitsadmin" | "start-bitstransfer" => {
                self.judge_other_downloads(unit, key);
            }
            "export-csv" | "export-clixml" if shell == Shell::PowerShell => {
                self.judge_export_files(unit, key);
            }
            // The file or folder a few programs write that their line names:
            // `sort -o`, and Windows' `sort /o`. In PowerShell a bare `sort`
            // is `Sort-Object`, and only `sort.exe` is the program. Also git's
            // `archive -o` and `clone`, and a copy out of a bucket or a pod.
            "sort" | "git" | "s3cmd" | "mc" | "s5cmd" | "az" | "kubectl" | "oc" | "gh"
                if key != "sort" || shell != Shell::PowerShell || names_exe(unit) =>
            {
                self.judge_named_outputs(unit, key);
            }
            // `sponge FILE` writes what it read to the file.
            "sponge" => {
                for file in operands(args, &[]) {
                    self.judge_content_write(shell, unit.scope(), file, "writes to");
                }
            }
            key if crate::programs::editors::EDITORS.contains(&key) => self.judge_editor(unit, key),
            "invoke-webrequest" | "invoke-restmethod" => {
                if let Some(file) = Params::read(args).values(&["outfile"]).first() {
                    self.judge_content_write(shell, unit.scope(), file, "writes to");
                }
            }
            _ => return false,
        }
        true
    }
}
