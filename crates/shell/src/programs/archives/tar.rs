//! What `tar` is asked to do.
//!
//! This covers its mode, the folders it unpacks into, the files it packs and
//! the commands it runs.

use super::zip::readable;
use super::{long_option, Removed};
use crate::arg::{could_be, may_be_option, may_split, option_start, Arg, Flagged};
use crate::path::within;
use crate::Shell;

/// What a `tar` line does, as far as its arguments show.
pub(crate) struct Tar {
    /// Whether it extracts to the disk.
    ///
    /// It does with `-x`, `--extract` or `--get`, no other mode and no `-O`. It
    /// may also with a dynamic mode that no mode letter rules out.
    pub(crate) unpacks: bool,
    /// Whether `--remove-files` is given to a mode that makes or adds to an archive.
    ///
    /// Such modes are `-c`, `-r` and `-u`. A dynamic mode that no mode letter
    /// rules out counts too. It is `Unread` when only a dynamic argument may be
    /// `--remove-files` (`$OPTS`, `"--$X"`).
    pub(crate) removes: Flagged,
    /// Whether `-P` (`--absolute-names`) keeps the archive's stored paths as
    /// they are.
    ///
    /// They stay absolute and keep their `..`.
    pub(crate) absolute: bool,
    /// The folders `-C`, `--directory` and `--one-top-level` name, in order.
    pub(crate) folders: Vec<Arg>,
    /// The files and folders it is asked to pack.
    ///
    /// Each is seen from where the line runs, so a member after `-C dir` is
    /// under `dir`. The value of an option that may split into words when it
    /// runs (`-f $A`) is one too, since a word after the first is a member.
    pub(crate) members: Vec<Arg>,
    /// The commands it runs through a shell (see [`commands`](super::commands)).
    pub(crate) commands: Vec<Arg>,
    /// The archives it writes: the files `-f` (`--file`) names, when the mode
    /// writes an archive.
    ///
    /// Such a mode makes, adds to or rewrites one (`-c`, `-r`, `-u`, `-A`,
    /// `--delete`). It is also a dynamic mode, when no mode letter rules that
    /// out.
    pub(crate) written: Vec<Arg>,
    /// Whether it writes them only with a dynamic mode.
    pub(crate) may_write: bool,
}

impl Tar {
    /// Returns the folders `tar` unpacks into.
    ///
    /// They are the folders `-C dir` names (`-Cdir`, `--directory dir`,
    /// `--directory=dir`), wherever it stands, or the working folder.
    pub(crate) fn unpacks_into(mut self) -> Option<Vec<Arg>> {
        if !self.unpacks {
            return None;
        }
        if self.folders.is_empty() {
            self.folders.push(Arg::Known(".".to_string()));
        }
        Some(self.folders)
    }

    /// Returns the members `--remove-files` deletes after packing them.
    pub(crate) fn removed(self) -> Removed {
        match self.removes {
            Flagged::Absent => Removed::NONE,
            Flagged::Unread => Removed {
                members: self.members,
                option_unsure: true,
            },
            Flagged::Written => Removed {
                members: self.members,
                option_unsure: false,
            },
        }
    }
}

/// The long options of `tar` that take a value.
///
/// The value stands in the next argument when it is not attached with `=`. The
/// ones that name members are read apart, and the one-letter forms are in
/// [`tar`].
const TAR_LONG_VALUES: &[&str] = &[
    "after-date",
    "blocking-factor",
    "checkpoint-action",
    "exclude",
    "exclude-from",
    "exclude-ignore",
    "exclude-ignore-recursive",
    "exclude-tag",
    "exclude-tag-all",
    "exclude-tag-under",
    "format",
    "group",
    "group-map",
    "hole-detection",
    "index-file",
    "info-script",
    "label",
    "level",
    "listed-incremental",
    "mode",
    "mtime",
    "new-volume-script",
    "newer",
    "newer-mtime",
    "owner",
    "owner-map",
    "pax-option",
    "quote-chars",
    "quoting-style",
    "record-size",
    "rmt-command",
    "rsh-command",
    "sort",
    "sparse-version",
    "starting-file",
    "strip-components",
    "suffix",
    "tape-length",
    "to-command",
    "transform",
    "use-compress-program",
    "volno-file",
    "warning",
    "xattrs-exclude",
    "xattrs-include",
    "xform",
    "include",
    "options",
    "newer-than",
    "newer-mtime-than",
    "gid",
    "gname",
    "uid",
    "uname",
    "passphrase",
];

/// Long `tar` options that take no value but share a start with valued ones.
///
/// Examples are `--sparse`, `--checkpoint[=N]` and `--xattrs`. Two names
/// differ between the tars:
/// - `--inc` is `--incremental` in GNU tar and `--include` in bsdtar;
/// - `--mod` is `--mode` in GNU tar, which takes a value, and the only
///   prefix of `--modification-time` in bsdtar, which takes none.
///
/// A name that may be one of them is read as the flag, which takes no
/// argument. The next one is then a member, the riskier reading.
const TAR_LONG_FLAGS: [&str; 5] = [
    "sparse",
    "checkpoint",
    "xattrs",
    "incremental",
    "modification-time",
];

/// The longest folder, in bytes, that a chain of `-C` is followed to.
///
/// Each `-C` is joined to the one before it, so a longer chain is a dynamic
/// path. That bounds the cost of reading a long line of them.
const TAR_FOLDER_LIMIT: usize = 512;

/// Returns where `-C folder` moves the members that follow, from where `under` had
/// moved them.
fn moved(under: Option<&Arg>, folder: &Arg, shell: Shell) -> Arg {
    match within(under, folder, shell) {
        Arg::Known(text) if text.len() > TAR_FOLDER_LIMIT => Arg::Unknown(text),
        folder => folder,
    }
}

/// Takes an option's value as a member when it may split into words.
///
/// It may split when it runs (see [`may_split`]). So `-f $A`, with `A='x.tar
/// /etc'`, packs `/etc`. It returns whether the value was taken.
fn split_member(value: &Arg, under: Option<&Arg>, shell: Shell, members: &mut Vec<Arg>) -> bool {
    let splits = may_split(value, shell);
    if splits {
        members.push(within(under, value, shell));
    }
    splits
}

/// Returns what `tar` is asked to do.
///
/// A mode that only the line's run shows (`tar "$mode" -f x.tar`) counts as
/// extracting, and as packing. The argument `key` is the program's name.
/// The option `-I` is a command to GNU tar and a list of members to bsdtar,
/// and `tar` may be either.
pub(crate) fn tar(args: &[Arg], shell: Shell, key: &str) -> Tar {
    let mut read = TarRead::new(shell, key);
    let mut iter = args.iter().enumerate();
    while let Some((at, arg)) = iter.next() {
        let Some(text) = arg.known() else {
            read.unread_arg(arg, &mut iter);
            continue;
        };
        if text == "--" {
            let under = read.under.clone();
            read.members.extend(
                iter.by_ref()
                    .map(|(_, arg)| within(under.as_ref(), arg, shell)),
            );
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = match long.split_once('=') {
                Some((name, value)) => (name, Some(Arg::Known(value.to_string()))),
                None => (long, None),
            };
            read.long(name, attached, &mut iter);
            continue;
        }
        // The first argument may be a bundle without a dash: `tar xzf x.tgz`,
        // whose valued letters take the arguments after it, in order.
        let old_style = at == 0 && !text.starts_with('-');
        if !old_style && !text.starts_with('-') {
            read.members.push(within(read.under.as_ref(), arg, shell));
            continue;
        }
        let letters = text.strip_prefix('-').unwrap_or(text);
        if !old_style && letters.is_empty() {
            continue;
        }
        read.short(letters, old_style, &mut iter);
    }
    read.finish(args)
}

/// The state of [`tar`] while it reads the arguments.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one thing an argument of tar may say, read in any order"
)]
pub(crate) struct TarRead<'a> {
    pub(crate) shell: Shell,
    pub(crate) key: &'a str,
    pub(crate) extract: bool,
    pub(crate) other_mode: bool,
    pack: bool,
    to_stdout: bool,
    removes_files: bool,
    pub(crate) absolute: bool,
    /// A dynamic argument, which may hold the mode.
    pub(crate) unknown: bool,
    pub(crate) folders: Vec<Arg>,
    /// Where `-C` moved the members that follow.
    ///
    /// It is relative to the line's own folder, and to the `-C` before it.
    under: Option<Arg>,
    pub(crate) members: Vec<Arg>,
    pub(crate) commands: Vec<Arg>,
    /// Whether the mode rewrites an archive it is given: `-A`
    /// (`--catenate`, `--concatenate`), `--delete`.
    rewrites: bool,
    /// The files `-f` (`--file`) names, in order.
    pub(crate) archives: Vec<Arg>,
}

/// A long option of `tar` that sets a mode which packs or unpacks.
struct TarMode {
    /// The option's name, without `--`.
    name: &'static str,
    /// The fewest letters of a prefix no other long option starts with.
    ///
    /// The other options are those of GNU tar and bsdtar (`--ex` may be
    /// `--exclude`).
    least: usize,
    /// Whether the mode extracts, rather than packs.
    extracts: bool,
}

impl TarMode {
    /// Returns a mode named `name` that packs and may be shortened to `least` letters.
    const fn packing(name: &'static str, least: usize) -> Self {
        Self {
            name,
            least,
            extracts: false,
        }
    }

    /// Returns a mode named `name` that extracts and may be shortened to `least` letters.
    const fn extracting(name: &'static str, least: usize) -> Self {
        Self {
            name,
            least,
            extracts: true,
        }
    }
}

/// The modes of `tar` that pack or unpack.
const TAR_MODES: [TarMode; 5] = [
    TarMode::packing("create", 2),
    TarMode::packing("append", 2),
    TarMode::packing("update", 2),
    TarMode::extracting("extract", 3),
    TarMode::extracting("get", 2),
];

/// The long options of `tar` whose value is a command it runs through a shell:
///
/// - a filter for each member
/// - a compressor
/// - a script at the end of a volume
/// - the remote shell for an archive on another machine
const TAR_COMMANDS: [&str; 5] = [
    "to-command",
    "use-compress-program",
    "info-script",
    "new-volume-script",
    "rsh-command",
];

impl<'a> TarRead<'a> {
    /// Returns a reading of the program `key`'s arguments in `shell`, with nothing
    /// read yet.
    fn new(shell: Shell, key: &'a str) -> Self {
        TarRead {
            shell,
            key,
            extract: false,
            other_mode: false,
            pack: false,
            to_stdout: false,
            removes_files: false,
            absolute: false,
            unknown: false,
            folders: Vec::new(),
            under: None,
            members: Vec::new(),
            commands: Vec::new(),
            rewrites: false,
            archives: Vec::new(),
        }
    }

    /// Returns what [`tar`] was asked to do, once every argument is read.
    fn finish(self, args: &[Arg]) -> Tar {
        // With no mode read, a dynamic argument may be `-x`, or `-c`.
        let mode_unknown = self.unknown && !self.other_mode && !self.extract;
        let removes = if self.pack || mode_unknown {
            Flagged::written(self.removes_files).or_unread(may_be_option(
                args,
                self.shell,
                |start| could_be(start, None, Some("remove-files")),
            ))
        } else {
            Flagged::Absent
        };
        let may_write = mode_unknown && !self.pack && !self.rewrites;
        let written = if self.pack || self.rewrites || mode_unknown {
            self.archives
        } else {
            Vec::new()
        };
        Tar {
            unpacks: (self.extract || mode_unknown) && !self.other_mode && !self.to_stdout,
            removes,
            absolute: self.absolute,
            folders: self.folders,
            members: self.members,
            commands: self.commands,
            written,
            may_write,
        }
    }

    /// Reads a dynamic argument.
    ///
    /// In `--file="$OUT"`, an option whose value is dynamic is that option. It
    /// is not a member, and not the mode. Its value may still split into words
    /// (`--file=$A`), a member among them.
    fn unread_arg<'b>(&mut self, arg: &Arg, iter: &mut impl Iterator<Item = (usize, &'b Arg)>) {
        if let Some((name, value)) = unknown_long(arg) {
            self.split(&value);
            self.long(name, Some(value), iter);
            return;
        }
        self.unknown |= arg.is_unknown();
        // One that starts as an option (`"--$X"`) is no member, unless it may
        // split into words (`-cf$A`).
        if option_start(arg, self.shell).is_none() || may_split(arg, self.shell) {
            self.members
                .push(within(self.under.as_ref(), arg, self.shell));
        }
    }

    /// Takes an option's value as a member when it may split into words.
    ///
    /// It may split when it runs (see [`split_member`]). The words may then
    /// hold the mode.
    pub(crate) fn split(&mut self, value: &Arg) {
        self.unknown |= split_member(value, self.under.as_ref(), self.shell, &mut self.members);
    }

    /// Reads the long option `name`, with the value attached with `=` if any.
    ///
    /// One that takes a value and has none attached takes the next argument.
    pub(crate) fn long<'b>(
        &mut self,
        name: &str,
        attached: Option<Arg>,
        iter: &mut impl Iterator<Item = (usize, &'b Arg)>,
    ) {
        // Each option may be written as a prefix of it, of at least three
        // letters (`--ext`, `--dir`), as the programs take the unique one.
        let is = |full: &str| long_option(name, full, 3);
        // A name that may be a flag (`--checkpoint`) takes no value of its
        // own: the next argument is then a member, the riskier reading.
        let flag = TAR_LONG_FLAGS.iter().any(|flag| is(flag));
        let mut value = |attached: Option<Arg>| match attached {
            Some(value) => Some(value),
            None => iter.next().map(|(_, value)| value.clone()),
        };
        if self.long_mode(name) {
            return;
        }
        if is("file") {
            if let Some(archive) = value(attached) {
                self.split(&archive);
                self.archives.push(archive);
            }
        } else if long_option(name, "to-stdout", 4) {
            self.to_stdout = true;
        } else if is("remove-files") {
            self.removes_files = true;
        } else if is("absolute-names") || is("absolute-paths") {
            self.absolute = true;
        } else if long_option(name, "one-top-level", 7) {
            self.folders.extend(attached);
        } else if is("directory") || name == "cd" {
            // `--cd` is bsdtar's other name for `-C`.
            if let Some(folder) = value(attached) {
                self.split(&folder);
                self.under = Some(moved(self.under.as_ref(), &folder, self.shell));
                self.folders.push(folder);
            }
        } else if is("add-file") {
            // A member, named as the value of the option.
            if let Some(member) = value(attached) {
                self.members
                    .push(within(self.under.as_ref(), &member, self.shell));
            }
        } else if long_option(name, "files-from", 5) {
            // The members are in a file the line does not show.
            if let Some(list) = value(attached) {
                self.split(&list);
            }
            self.members.push(from_list());
        } else if (attached.is_some() || !flag) && TAR_COMMANDS.iter().any(|full| is(full)) {
            if let Some(command) = value(attached) {
                self.split(&command);
                self.commands.push(command);
            }
        } else if (attached.is_some() || !flag) && is("checkpoint-action") {
            if let Some(action) = value(attached) {
                self.split(&action);
                self.commands.extend(checkpoint_command(&action));
            }
        } else if attached.is_none() && !flag && TAR_LONG_VALUES.iter().any(|full| is(full)) {
            if let Some((_, value)) = iter.next() {
                self.split(value);
            }
        }
    }

    /// Reads the long option `name` when it sets the mode.
    ///
    /// Whether it did.
    fn long_mode(&mut self, name: &str) -> bool {
        let is = |full: &str| long_option(name, full, 3);
        if let Some(mode) = TAR_MODES
            .iter()
            .find(|mode| long_option(name, mode.name, mode.least))
        {
            if mode.extracts {
                self.extract = true;
            } else {
                self.other_mode = true;
                self.pack = true;
            }
        } else if ["list", "diff", "compare"].iter().any(|mode| is(mode)) {
            self.other_mode = true;
        } else if is("delete") || is("catenate") || is("concatenate") {
            self.other_mode = true;
            self.rewrites = true;
        } else {
            return false;
        }
        true
    }

    /// Reads a bundle of one-letter options.
    ///
    /// It is `old_style` when it is the first argument, written without a dash.
    /// Then its valued letters take the arguments after it in order.
    pub(crate) fn short<'b>(
        &mut self,
        letters: &str,
        old_style: bool,
        iter: &mut (impl Iterator<Item = (usize, &'b Arg)> + Clone),
    ) {
        // Short options that take a value, whose bundle ends with it.
        const VALUES: &str = "CfbILKNTXFgHV";
        for (position, letter) in letters.char_indices() {
            let rest = &letters[position + letter.len_utf8()..];
            if matches!(letter, 'H' | 'L') {
                // A format or a tape length to GNU tar, a flag to bsdtar.
                // GNU tar refuses a value that is an option or holds a `C`, and
                // no format or length does. So then the next word, or the rest
                // of the bundle, is read as bsdtar reads it.
                let attached = !old_style && !rest.is_empty();
                if attached && !rest.contains('C') {
                    break;
                }
                let option = iter
                    .clone()
                    .next()
                    .and_then(|(_, next)| next.known())
                    .is_some_and(|next| next.starts_with('-'));
                if !attached && !option {
                    iter.next();
                }
                continue;
            }
            if VALUES.contains(letter) {
                let value = if !old_style && !rest.is_empty() {
                    Some(Arg::Known(rest.to_string()))
                } else {
                    iter.next().map(|(_, value)| value.clone())
                };
                self.valued_letter(letter, value);
                if !old_style {
                    break;
                }
                continue;
            }
            match letter {
                'x' => self.extract = true,
                'c' | 'r' | 'u' => {
                    self.other_mode = true;
                    self.pack = true;
                }
                't' | 'd' => self.other_mode = true,
                'A' => {
                    self.other_mode = true;
                    self.rewrites = true;
                }
                'O' => self.to_stdout = true,
                'P' => self.absolute = true,
                _ => {}
            }
        }
    }

    /// Reads the one-letter option `letter`, which takes a value, with its value.
    fn valued_letter(&mut self, letter: char, value: Option<Arg>) {
        if let Some(value) = &value {
            self.split(value);
        }
        match (letter, value) {
            ('C', Some(folder)) => {
                self.under = Some(moved(self.under.as_ref(), &folder, self.shell));
                self.folders.push(folder);
            }
            // The members are in a file the line does not show.
            ('T', _) => self.members.push(from_list()),
            // A compressor to GNU tar, the file of members to
            // bsdtar; `tar` may be either, unless the value names a
            // compressor (`-I zstd`, `-I 'xz -9'`).
            ('I', value) => {
                let compressor = value.as_ref().is_some_and(names_compressor);
                if self.key != "gtar" && !compressor {
                    self.members.push(from_list());
                }
                if self.key != "bsdtar" {
                    self.commands.extend(value);
                }
            }
            // The script GNU tar runs at the end of each volume.
            ('F', value) => self.commands.extend(value),
            ('f', Some(archive)) => self.archives.push(archive),
            _ => {}
        }
    }
}

/// Whether `value`, given to `tar -I`, is a command that runs a compressor.
///
/// Examples are `zstd`, `xz -9` and `/usr/bin/pigz`, as GNU tar reads it. It is
/// not a file of members, as bsdtar would read it.
fn names_compressor(value: &Arg) -> bool {
    const COMPRESSORS: [&str; 18] = [
        "brotli", "bzip2", "bzip3", "compress", "gzip", "lbzip2", "lrzip", "lz4", "lzip", "lzma",
        "lzop", "pbzip2", "pigz", "pixz", "plzip", "xz", "zstd", "pzstd",
    ];
    let Some(text) = value.known() else {
        return false;
    };
    let program = text.split_whitespace().next().unwrap_or_default();
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let name = name.strip_suffix(".exe").unwrap_or(name);
    COMPRESSORS.contains(&name)
}

/// Returns the members read from a list the line does not show.
pub(crate) fn from_list() -> Arg {
    Arg::Unknown("<files from a list>".to_string())
}

/// Returns a dynamic argument that starts as a long option with a value.
///
/// An example is `--file="$OUT"`. It gives the option's name and its value.
pub(crate) fn unknown_long(arg: &Arg) -> Option<(&str, Arg)> {
    let (name, _) = readable(arg).strip_prefix("--")?.split_once('=')?;
    let plain = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    // The value as written, for the reason.
    let value = arg
        .text()
        .split_once('=')
        .map_or(arg.text(), |(_, value)| value);
    plain.then(|| (name, Arg::Unknown(value.to_string())))
}

/// Returns the command `--checkpoint-action` runs: the one after `exec=`.
///
/// A dynamic value may be one, unless it starts with the name of an action that
/// runs nothing.
fn checkpoint_command(value: &Arg) -> Option<Arg> {
    const HARMLESS: [&str; 8] = [
        "bell", "dot", ".", "echo", "sleep", "totals", "ttyout", "wait",
    ];
    if let Some(text) = value.known() {
        return text
            .strip_prefix("exec=")
            .map(|command| Arg::Known(command.to_string()));
    }
    let start = readable(value).trim_start_matches(['"', '\'']);
    let harmless = HARMLESS.iter().any(|action| {
        start
            .strip_prefix(action)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
    });
    (!harmless).then(|| Arg::Unknown(value.text().to_string()))
}
