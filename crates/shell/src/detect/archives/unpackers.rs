//! The other archivers, read for the folder they fill and the archive they write.
//!
//! They are the archivers other than `tar`, `zip`, `unzip`, `7z`,
//! `Expand-Archive` and `Compress-Archive`. These are read for the folder
//! they fill:
//! - `cpio -i` (`-D`) and `cpio -p`;
//! - `ditto -x`;
//! - `pax -r` and `pax -rw`;
//! - `unrar x` and `rar x`;
//! - `unar -o`;
//! - `jar x` (`-C`);
//! - `aunpack -X`;
//! - Python's `zipfile` and `tarfile` modules (`python -m zipfile -e`).
//!
//! These are read for the archive they write: `cpio -o -F`, `pax -w -f`,
//! `rar a`, `jar cf`, `ditto -c`, `apack` and `python -m zipfile -c`.
//!
//! Each gives the folders as written, with `.` for the working directory.
//! The caller judges them as the destination of `cp`. Each gives the
//! archives as written, judged as any file written.

use super::packers::rar_written;
use super::{Archiving, Unpack, ABSOLUTE};
use crate::launch::{is_python, options, own_args};
use crate::path::within;
use crate::programs::archives::long_option;
use crate::programs::archives::tar::unknown_long;
use crate::programs::archives::zip::readable;
use crate::unit::{could_be, may_split, unknown_start, Arg};
use crate::Shell;

mod atool;

use atool::atool;

/// Returns where the archiver `key` writes.
///
/// That is the folder it unpacks into, if it does, and the archives it writes.
pub(super) fn archiving(key: &str, args: &[Arg], shell: Shell) -> Archiving {
    match key {
        "cpio" | "gcpio" | "bsdcpio" => cpio(args, shell, key),
        "ditto" => ditto(args),
        "pax" => pax(args),
        "unrar" => Archiving::unpacking(rar(args)),
        // WinRAR.exe takes the commands and switches of `rar`.
        "rar" | "winrar" => {
            let written = rar_written(args);
            Archiving {
                unpack: rar(args),
                written: written.archives,
                may_write: written.by_dynamic_command,
                ..Archiving::default()
            }
        }
        "unar" => Archiving::unpacking(unar(args, shell)),
        "jar" => jar(args),
        "aunpack" | "atool" | "apack" | "arepack" => atool(key, args, shell),
        // Any Python of the interpreter table, past its own options.
        _ if is_python(key) => {
            let args = own_args(key, args);
            let Some((module, start)) = options(key, args).module else {
                return Archiving::default();
            };
            let args = args.get(start..).unwrap_or_default();
            match module.known() {
                Some("zipfile") => python_module(args, zipfile),
                Some("tarfile") => python_module(args, tarfile),
                _ => Archiving::default(),
            }
        }
        _ => Archiving::default(),
    }
}

/// Returns the working directory, as a folder.
fn here() -> Arg {
    Arg::Known(".".to_string())
}

/// Returns an unpack that copies files into `folders` rather than out of an archive.
fn copies(folders: Vec<Arg>) -> Unpack {
    Unpack {
        verb: "copies into",
        ..Unpack::filling(folders)
    }
}

/// What `cpio` is asked to do.
///
/// Copy-in (`-i`, `--extract`) unpacks into the folder `-D` (`--directory`)
/// names, or the working directory; listing (`-t`), writing to the screen
/// (`--to-stdout`) and checking (`--only-verify-crc`) write nothing.
/// Pass-through (`-p`) copies the files its input names into the folder of its
/// first operand, under the one `-D` names. Copy-out (`-o`) writes the archive
/// `-F` or `-O` (`--file`) names, or its output. A dynamic mode may be copy-in,
/// or copy-out. GNU cpio keeps an absolute path stored in the archive unless
/// told not to (`--no-absolute-filenames`), and `--absolute-filenames` (GNU)
/// and `--insecure` (bsdcpio) keep the stored paths as they are.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one thing an argument of cpio may say, read in any order"
)]
#[derive(Default)]
struct Cpio {
    extract: bool,
    pass: bool,
    create: bool,
    other_mode: bool,
    writes_nothing: bool,
    absolute: bool,
    relative: bool,
    unknown: bool,
    folders: Vec<Arg>,
    archives: Vec<Arg>,
    operands: Vec<Arg>,
}

impl Cpio {
    /// Reads the long option `name`, with its value attached with `=` if any.
    ///
    /// GNU cpio takes a unique prefix. The modes and the options that write
    /// nothing are read only from a prefix no other option starts with.
    fn long<'a>(
        &mut self,
        name: &str,
        attached: Option<Arg>,
        iter: &mut impl Iterator<Item = &'a Arg>,
    ) {
        const VALUES: [&str; 10] = [
            "format",
            "pattern-file",
            "message",
            "owner",
            "io-size",
            "block-size",
            "rsh-command",
            "rename-batch-file",
            "passphrase",
            "warning",
        ];
        let mut value = |attached: Option<Arg>| attached.or_else(|| iter.next().cloned());
        if long_option(name, "extract", 2) {
            self.extract = true;
        } else if long_option(name, "pass-through", 3) {
            self.pass = true;
        } else if long_option(name, "create", 2) {
            self.create = true;
            self.other_mode = true;
        } else if long_option(name, "list", 3) {
            self.other_mode = true;
        } else if long_option(name, "to-stdout", 2) || long_option(name, "only-verify-crc", 2) {
            self.writes_nothing = true;
        } else if long_option(name, "absolute-filenames", 2) || long_option(name, "insecure", 3) {
            self.absolute = true;
        } else if long_option(name, "no-absolute-filenames", 4) {
            self.relative = true;
        } else if long_option(name, "file", 2) {
            self.archives.extend(value(attached));
        } else if long_option(name, "directory", 2) {
            self.folders.extend(value(attached));
        } else if attached.is_none() && VALUES.iter().any(|full| long_option(name, full, 3)) {
            value(None);
        }
    }

    /// Reads a bundle of one-letter options (`-idm`, `-iD dir`, `-iDdir`).
    fn short<'a>(&mut self, letters: &str, iter: &mut impl Iterator<Item = &'a Arg>) {
        // The letters that take a value, which ends the bundle.
        const VALUES: &str = "CDEFHIMORW";
        for (at, letter) in letters.char_indices() {
            if VALUES.contains(letter) {
                let rest = &letters[at + letter.len_utf8()..];
                let value = if rest.is_empty() {
                    iter.next().cloned()
                } else {
                    Some(Arg::Known(rest.to_string()))
                };
                match letter {
                    'D' => self.folders.extend(value),
                    'F' | 'O' => self.archives.extend(value),
                    _ => {}
                }
                return;
            }
            match letter {
                'i' => self.extract = true,
                'p' => self.pass = true,
                'o' => {
                    self.create = true;
                    self.other_mode = true;
                }
                't' => self.other_mode = true,
                _ => {}
            }
        }
    }
}

fn cpio(args: &[Arg], shell: Shell, key: &str) -> Archiving {
    let mut read = Cpio::read(args);
    if read.pass && !read.extract && !read.other_mode {
        return read.pass_through(shell);
    }
    let mode_unknown = read.unknown && !read.extract && !read.pass && !read.other_mode;
    // Copy-out writes the archive `-F` or `-O` names; `-F` is the archive
    // read in the other modes.
    let written = if read.create || mode_unknown {
        std::mem::take(&mut read.archives)
    } else {
        Vec::new()
    };
    let may_write = mode_unknown && !read.create;
    if !(read.extract || mode_unknown) || read.other_mode || read.writes_nothing {
        return Archiving {
            written,
            may_write,
            ..Archiving::default()
        };
    }
    if read.folders.is_empty() {
        read.folders.push(here());
    }
    // GNU cpio (`cpio` may be it) restores a stored absolute path as it is,
    // unless `--no-absolute-filenames` says not to; bsdcpio strips it.
    let stored = key != "bsdcpio" && !read.relative;
    Archiving {
        unpack: Some(Unpack::filling(read.folders).absolute(read.absolute || stored)),
        written,
        may_write,
        ..Archiving::default()
    }
}

impl Cpio {
    /// Returns what the arguments of `cpio` say.
    fn read(args: &[Arg]) -> Self {
        let mut read = Self::default();
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            let Some(text) = arg.known() else {
                if let Some((name, value)) = unknown_long(arg) {
                    read.long(name, Some(value), &mut iter);
                } else {
                    read.unknown |= arg.is_unknown();
                    read.operands.push(arg.clone());
                }
                continue;
            };
            if text == "--" {
                read.operands.extend(iter.by_ref().cloned());
                break;
            }
            if let Some(long) = text.strip_prefix("--") {
                let (name, attached) = match long.split_once('=') {
                    Some((name, value)) => (name, Some(Arg::Known(value.to_string()))),
                    None => (long, None),
                };
                read.long(name, attached, &mut iter);
            } else if let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.is_empty()) {
                read.short(letters, &mut iter);
            } else {
                read.operands.push(arg.clone());
            }
        }
        read
    }

    /// Returns what the pass-through mode (`-p`) writes: the folder its first operand names.
    ///
    /// GNU cpio moves to `-D` first, so the folder is under it.
    fn pass_through(&self, shell: Shell) -> Archiving {
        let Some(target) = self.operands.first() else {
            return Archiving::default();
        };
        let folders = if self.folders.is_empty() {
            vec![target.clone()]
        } else {
            self.folders
                .iter()
                .map(|folder| within(Some(folder), target, shell))
                .collect()
        };
        Archiving::unpacking(Some(copies(folders)))
    }
}

/// Returns the folder `ditto -x` unpacks into: its last operand, after the archives.
///
/// With neither `-x` nor `-c`, `ditto` copies its sources into the last
/// operand, which is judged as the destination of `cp`. `ditto -c` writes the
/// archive its last operand names. A dynamic mode may be `-x`.
fn ditto(args: &[Arg]) -> Archiving {
    const VALUES: [&str; 3] = ["--arch", "--bom", "--zlibCompressionLevel"];
    let mut extract = false;
    let mut create = false;
    let mut unknown = false;
    let mut operands = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            unknown |= arg.is_unknown();
            operands.push(arg);
            continue;
        };
        if text == "--" {
            operands.extend(iter.by_ref());
            break;
        }
        if VALUES.contains(&text) {
            iter.next();
        } else if let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.is_empty()) {
            // A long option (`--keepParent`) holds no mode.
            if !letters.starts_with('-') {
                extract |= letters.contains('x');
                create |= letters.contains('c');
            }
        } else {
            operands.push(arg);
        }
    }
    let last = match operands.as_slice() {
        [_, .., last] => (*last).clone(),
        _ => return Archiving::default(),
    };
    if create {
        return Archiving::writing(vec![last]);
    }
    let folder = vec![last];
    Archiving::unpacking(Some(if extract || unknown {
        Unpack::filling(folder)
    } else {
        copies(folder)
    }))
}

/// Returns what `pax` is asked to do.
///
/// - `-r` unpacks into the working directory, and restores a stored absolute
///   path as it is.
/// - `-r -w` copies its operands into the folder of the last one.
/// - `-w` alone writes the archive `-f` names, or its output.
/// - Neither lists.
///
/// `-s` renames each path by a rule the archive's names meet only when it runs,
/// so they land anywhere. A dynamic mode may be `-r`, `-rw` or `-w`.
fn pax(args: &[Arg]) -> Archiving {
    let Pax {
        reads,
        writes,
        renames,
        unknown,
        operands,
        archives,
    } = Pax::read(args);
    let mode_unknown = unknown && !reads && !writes;
    let written = if (writes && !reads) || mode_unknown {
        archives
    } else {
        Vec::new()
    };
    let may_write = mode_unknown;
    let mut folders = Vec::new();
    if (reads && !writes) || mode_unknown {
        folders.push(here());
    }
    if (reads && writes) || (mode_unknown && operands.len() >= 2) {
        folders.extend(operands.last().map(|folder| (*folder).clone()));
    }
    if folders.is_empty() {
        return Archiving::writing(written);
    }
    let copy = reads && writes;
    let mut unpack = if copy {
        copies(folders)
    } else {
        Unpack::filling(folders)
    };
    if renames {
        unpack.anywhere = Some(if copy {
            "copies to paths only known when it runs"
        } else {
            "unpacks to paths only known when it runs"
        });
    } else if !copy {
        // `pax -r` restores a stored absolute path as it is.
        unpack.anywhere = Some(ABSOLUTE);
    }
    Archiving {
        unpack: Some(unpack),
        written,
        may_write,
        ..Archiving::default()
    }
}

/// What the arguments of `pax` say.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one thing an argument of pax may say, read in any order"
)]
struct Pax<'a> {
    /// Says whether `-r` is given.
    reads: bool,
    /// Says whether `-w` is given.
    writes: bool,
    /// Says whether `-s` is given, which renames each path by a rule.
    renames: bool,
    /// A dynamic argument, which may be a mode.
    unknown: bool,
    operands: Vec<&'a Arg>,
    /// The archives `-f` names.
    archives: Vec<Arg>,
}

impl<'a> Pax<'a> {
    fn read(args: &'a [Arg]) -> Self {
        // The letters that take a value, which ends the bundle.
        const VALUES: &str = "bfopsxBEGTU";
        let mut read = Self {
            reads: false,
            writes: false,
            renames: false,
            unknown: false,
            operands: Vec::new(),
            archives: Vec::new(),
        };
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            let Some(text) = arg.known() else {
                read.unknown |= arg.is_unknown();
                read.operands.push(arg);
                continue;
            };
            if text == "--" {
                read.operands.extend(iter.by_ref());
                break;
            }
            let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.is_empty()) else {
                read.operands.push(arg);
                continue;
            };
            for (at, letter) in letters.char_indices() {
                if VALUES.contains(letter) {
                    let rest = &letters[at + letter.len_utf8()..];
                    let value = if rest.is_empty() {
                        iter.next().cloned()
                    } else {
                        Some(Arg::Known(rest.to_string()))
                    };
                    if letter == 'f' {
                        read.archives.extend(value);
                    }
                    read.renames |= letter == 's';
                    break;
                }
                read.reads |= letter == 'r';
                read.writes |= letter == 'w';
            }
        }
        read
    }
}

/// Returns the folders `unrar`, `rar` and `WinRAR.exe` unpack into with `x` and `e`.
///
/// An operand after the archive's name that ends with a separator is the
/// folder. Any other may be a folder that exists, which the line does not show,
/// so each is a folder. With none that ends with a separator, and no `-op`, the
/// working directory is one too. The switch `-op<path>` names it as well, and
/// `-ep3` restores the full paths stored in the archive. Switches are single
/// words, not case-sensitive, anywhere before `--`. A dynamic command may be
/// `x`, and a dynamic switch may be `-op`.
fn rar(args: &[Arg]) -> Option<Unpack> {
    let mut positional: Vec<&Arg> = Vec::new();
    let mut folders = Vec::new();
    let mut absolute = false;
    let mut options_done = false;
    for arg in args {
        let start = readable(arg);
        if options_done || !start.starts_with('-') || start.len() < 2 {
            positional.push(arg);
            continue;
        }
        let Some(text) = arg.known() else {
            let lower = start.to_ascii_lowercase();
            let letter = lower[1..].chars().next();
            if letter.is_none_or(|c| !c.is_ascii_alphabetic())
                || lower == "-o"
                || lower.starts_with("-op")
            {
                folders.push(Arg::Unknown(arg.text().to_string()));
            }
            continue;
        };
        let lower = text.to_ascii_lowercase();
        if lower == "--" {
            options_done = true;
        } else if lower == "-ep3" {
            absolute = true;
        } else if lower.starts_with("-op") {
            folders.push(Arg::Known(text[3..].to_string()));
        }
    }
    let (command, rest) = positional.split_first()?;
    let extracts = command
        .known()
        .is_none_or(|command| matches!(command.to_ascii_lowercase().as_str(), "x" | "e"));
    if !extracts {
        return None;
    }
    let named = !folders.is_empty();
    let mut separator = false;
    for operand in rest.iter().skip(1) {
        match operand.known() {
            Some(text) if text.starts_with('@') => {}
            Some(text) => {
                separator |= text.ends_with(['/', '\\']);
                folders.push((*operand).clone());
            }
            None => folders.push((*operand).clone()),
        }
    }
    if !named && !separator {
        folders.push(here());
    }
    Some(Unpack::filling(folders).absolute(absolute))
}

/// Returns the folder `unar` unpacks into.
///
/// It is the value of `-o` (`-output-directory`), or the working directory. `-o
/// -` writes to the screen. Its options take one dash or two. A dynamic word
/// that may be `-o` takes the word after it as the folder (`unar "$o" ~
/// a.zip`). One that may split into words (`unar $OPTS a.zip`) may hold `-o`
/// and a dynamic folder.
fn unar(args: &[Arg], shell: Shell) -> Option<Unpack> {
    const VALUES: [&str; 8] = [
        "p",
        "password",
        "e",
        "encoding",
        "E",
        "password-encoding",
        "k",
        "forks",
    ];
    let mut folders = Vec::new();
    let mut maybe = Vec::new();
    let mut to_screen = false;
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            if may_split(arg, shell) {
                maybe.push(Arg::Unknown(arg.text().to_string()));
            } else if unknown_start(arg, shell).is_none_or(|start| {
                (start.is_empty() || start.starts_with('-'))
                    && could_be(&start, Some('o'), Some("output-directory"))
            }) {
                maybe.extend(
                    iter.peek()
                        .filter(|next| !next.known().is_some_and(|t| t.starts_with('-')))
                        .map(|next| (*next).clone()),
                );
            }
            continue;
        };
        if text == "--" {
            break;
        }
        let Some(name) = text
            .strip_prefix("--")
            .or_else(|| text.strip_prefix('-'))
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        if matches!(name, "o" | "output-directory") {
            match iter.next() {
                Some(folder) if folder.known() == Some("-") => to_screen = true,
                Some(folder) => folders.push(folder.clone()),
                None => {}
            }
        } else if VALUES.contains(&name) {
            iter.next();
        }
    }
    if folders.is_empty() && !to_screen {
        folders.push(here());
    }
    folders.extend(maybe);
    if folders.is_empty() {
        return None;
    }
    Some(Unpack::filling(folders))
}

/// Returns what `jar` is asked to do.
///
/// - `x` (`-x`, `--extract`) unpacks into the working directory, and into
///   the folder `-C` (`--dir`) names. A JDK from 21 on unpacks into that
///   folder instead.
/// - `P` keeps the stored paths as they are.
/// - `c` and `u` (`--create`, `--update`) write the archive `f` (`--file`)
///   names, or its output.
///
/// The first argument may be a bundle without a dash (`jar xf a.jar`). Its
/// letters that take a value (`f`, `m`, `e`) take the arguments after it, in
/// order. A dynamic mode may be `x`, or `c`. An argument that starts with `@`
/// names a file of more arguments, which the line does not show.
fn jar(args: &[Arg]) -> Archiving {
    let mut modes = JarModes::default();
    let mut absolute = false;
    let mut unknown = false;
    let mut folders = vec![here()];
    let mut archives = Vec::new();
    let unread = args.iter().any(|arg| readable(arg).starts_with('@'));
    let mut iter = args.iter().enumerate();
    while let Some((at, arg)) = iter.next() {
        let Some(text) = arg.known() else {
            unknown |= arg.is_unknown();
            continue;
        };
        if let Some(long) = text.strip_prefix("--") {
            jar_long_option(
                long,
                text,
                &mut iter,
                &mut modes,
                &mut folders,
                &mut archives,
            );
            continue;
        }
        if text == "-C" {
            folders.extend(iter.next().map(|(_, folder)| folder.clone()));
            continue;
        }
        let old_style = at == 0 && !text.starts_with('-');
        let Some(letters) = text
            .strip_prefix('-')
            .or(old_style.then_some(text))
            .filter(|letters| !letters.is_empty())
        else {
            continue;
        };
        jar_letters(letters, &mut iter, &mut modes, &mut absolute, &mut archives);
    }
    let JarModes {
        extract,
        other_mode,
        writes,
    } = modes;
    let mode_unknown = unknown && !extract && !other_mode;
    let written = if writes || mode_unknown {
        archives
    } else {
        Vec::new()
    };
    let unpack = ((extract || mode_unknown) && !other_mode)
        .then(|| Unpack::filling(folders).absolute(absolute));
    Archiving {
        unpack,
        written,
        unread,
        may_write: mode_unknown && !writes,
        ..Archiving::default()
    }
}

/// The long options of `jar` that take a value.
const JAR_LONG_VALUES: [&str; 9] = [
    "--file",
    "--manifest",
    "--main-class",
    "--module-version",
    "--hash-modules",
    "--module-path",
    "--release",
    "--date",
    "--generate-index",
];

/// The modes a `jar` line names.
#[derive(Default)]
struct JarModes {
    /// Says whether `x` is given, so it unpacks.
    extract: bool,
    /// Any other mode: it lists, creates or updates.
    other_mode: bool,
    /// Says whether `c` or `u` is given, so it writes the archive.
    writes: bool,
}

/// Reads one long option of `jar`, `long` after its `--` (`text` whole).
///
/// Its value is taken from `iter` when it is not attached.
fn jar_long_option(
    long: &str,
    text: &str,
    iter: &mut std::iter::Enumerate<std::slice::Iter<'_, Arg>>,
    modes: &mut JarModes,
    folders: &mut Vec<Arg>,
    archives: &mut Vec<Arg>,
) {
    let (name, attached) = match long.split_once('=') {
        Some((name, value)) => (name, Some(Arg::Known(value.to_string()))),
        None => (long, None),
    };
    match name {
        "extract" => modes.extract = true,
        "create" | "update" => {
            modes.other_mode = true;
            modes.writes = true;
        }
        "list" | "describe-module" | "validate" => modes.other_mode = true,
        "generate-index" => {
            modes.other_mode = true;
            if attached.is_none() {
                iter.next();
            }
        }
        "dir" => folders.extend(attached.or_else(|| iter.next().map(|(_, v)| v.clone()))),
        "file" => {
            archives.extend(attached.or_else(|| iter.next().map(|(_, v)| v.clone())));
        }
        _ if attached.is_none() && JAR_LONG_VALUES.contains(&text) => {
            iter.next();
        }
        _ => {}
    }
}

/// Reads a bundle of `jar`'s letters, each value taken from `iter`.
fn jar_letters(
    letters: &str,
    iter: &mut std::iter::Enumerate<std::slice::Iter<'_, Arg>>,
    modes: &mut JarModes,
    absolute: &mut bool,
    archives: &mut Vec<Arg>,
) {
    for letter in letters.chars() {
        match letter {
            'x' => modes.extract = true,
            'c' | 'u' => {
                modes.other_mode = true;
                modes.writes = true;
            }
            't' | 'i' | 'd' => modes.other_mode = true,
            'P' => *absolute = true,
            // The value of each comes in the arguments after the bundle.
            'f' => archives.extend(iter.next().map(|(_, archive)| archive.clone())),
            'm' | 'e' | 'p' => {
                iter.next();
            }
            _ => {}
        }
    }
}

/// What the arguments of `python -m zipfile` or `python -m tarfile` ask for.
///
/// They are read as `argparse` reads them:
/// - a long option may be a unique prefix (`--ext`);
/// - a single-dash word is a bundle of letters (`-ve` is `-v -e`);
/// - the rest of the word after `-e` is the archive (`-ea.tar`).
struct ModuleArgs {
    /// What `-e` or `--extract` is given, or `None` without `-e`.
    extract: Option<ModuleExtract>,
    /// Whether a dynamic word stands where `-e` may be.
    unknown: bool,
    /// Whether the `--filter` of `tarfile` keeps the stored paths as they are.
    ///
    /// It does when it is `fully_trusted` or dynamic.
    trusted: bool,
    /// Whether `--filter` is given at all.
    ///
    /// Without one, `tarfile` before Python 3.14 keeps a stored absolute path.
    filtered: bool,
}

/// What the `-e` or `--extract` of `python -m zipfile` or `tarfile` is given.
struct ModuleExtract {
    /// Whether the archive is attached to the option (`--extract=a.tar`, `-ea.tar`).
    attached: bool,
    /// The attached archive, if any, then every word up to the next option.
    values: Vec<Arg>,
}

/// Returns what `python -m zipfile` or `python -m tarfile` writes.
///
/// It is the folder `unpack` reads from the module's arguments, or the archive
/// `-c` (`--create`) makes. That archive is the word after `-c`, or attached to
/// it.
fn python_module(args: &[Arg], unpack: fn(ModuleArgs) -> Option<Unpack>) -> Archiving {
    match module_args(args) {
        Ok(read) => Archiving::unpacking(unpack(read)),
        Err(created) => Archiving::writing(created),
    }
}

/// Reads the module's arguments.
///
/// For a listing, a test or an archive it makes, the error holds the archive
/// it writes, if any. Those are `-l`, `-t`, `-c`, `--list`, `--test` and
/// `--create`.
fn module_args(args: &[Arg]) -> Result<ModuleArgs, Vec<Arg>> {
    let mut read = ModuleArgs {
        extract: None,
        unknown: false,
        trusted: false,
        filtered: false,
    };
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            read.unknown |= arg.is_unknown();
            continue;
        };
        // What follows `-e` or `--extract`: `None` for a word that is
        // neither, a value attached to it, or nothing.
        let extract = if module_long(text, "extract") {
            Some(text.split_once('=').map(|(_, value)| value))
        } else if text.starts_with("--") {
            None
        } else if let Some(letters) = text.strip_prefix('-') {
            match module_bundle(letters, &mut iter)? {
                ModuleBundle::Extract(attached) => Some(attached),
                ModuleBundle::Other => None,
            }
        } else {
            None
        };
        if let Some(attached) = extract {
            let mut values: Vec<Arg> = attached
                .map(|archive| Arg::Known(archive.to_string()))
                .into_iter()
                .collect();
            // Every word up to the next option. After an attached archive
            // `argparse` refuses one, but it is read all the same.
            while let Some(next) =
                iter.next_if(|next| !next.known().is_some_and(|t| t.starts_with('-')))
            {
                values.push(next.clone());
            }
            read.extract = Some(ModuleExtract {
                attached: attached.is_some(),
                values,
            });
        } else if module_long(text, "create") {
            return Err(created_archive(
                text.split_once('=').map(|(_, value)| value),
                iter.next(),
            ));
        } else if ["list", "test"].iter().any(|mode| module_long(text, mode)) {
            return Err(Vec::new());
        } else if module_long(text, "filter") {
            read.filter(text, &mut iter);
        } else if module_long(text, "metadata-encoding") && !text.contains('=') {
            iter.next();
        }
    }
    Ok(read)
}

/// Returns whether `text` is the module's long option `full`, or a prefix of it.
fn module_long(text: &str, full: &str) -> bool {
    text.strip_prefix("--")
        .is_some_and(|name| long_option(name.split('=').next().unwrap_or(name), full, 1))
}

/// Returns the archive `-c` makes: the rest of its word, or the next one.
fn created_archive(rest: Option<&str>, next: Option<&Arg>) -> Vec<Arg> {
    match rest.filter(|rest| !rest.is_empty()) {
        Some(rest) => vec![Arg::Known(rest.to_string())],
        None => next.cloned().into_iter().collect(),
    }
}

/// What a bundle of a module's short options is.
///
/// It is read when the bundle neither lists, tests nor makes an archive.
enum ModuleBundle<'t> {
    /// Holds `-e`, and the value attached to it, if any.
    Extract(Option<&'t str>),
    /// Any other.
    Other,
}

/// Returns what the bundle `letters` (its `-` taken off) is.
///
/// A bundle that lists, tests or makes an archive is the archive it writes, if
/// any.
fn module_bundle<'t>(
    letters: &'t str,
    iter: &mut impl Iterator<Item = &'t Arg>,
) -> Result<ModuleBundle<'t>, Vec<Arg>> {
    for (at, letter) in letters.char_indices() {
        match letter {
            'e' => {
                let rest = &letters[at + 1..];
                return Ok(ModuleBundle::Extract((!rest.is_empty()).then_some(rest)));
            }
            'c' => return Err(created_archive(Some(&letters[at + 1..]), iter.next())),
            'l' | 't' => return Err(Vec::new()),
            'v' => {}
            _ => break,
        }
    }
    Ok(ModuleBundle::Other)
}

impl ModuleArgs {
    /// Reads `--filter`, with its value attached to `text` or in the next word.
    fn filter<'a>(&mut self, text: &str, iter: &mut impl Iterator<Item = &'a Arg>) {
        self.filtered = true;
        let filter = match text.split_once('=') {
            Some((_, value)) => Some(Arg::Known(value.to_string())),
            None => iter.next().cloned(),
        };
        self.trusted |= filter.is_none_or(|filter| {
            filter
                .known()
                .is_none_or(|filter| long_option(filter, "fully_trusted", 1))
        });
    }
}

/// Returns the folder `python -m zipfile -e ARCHIVE FOLDER` (`--extract`) unpacks into.
///
/// It is every word after the archive. A dynamic mode may be `-e`, into a
/// dynamic folder.
fn zipfile(read: ModuleArgs) -> Option<Unpack> {
    match read.extract {
        Some(ModuleExtract { values, .. }) => {
            let folders = values.get(1..).unwrap_or_default().to_vec();
            (!folders.is_empty()).then(|| Unpack::filling(folders))
        }
        None => read
            .unknown
            .then(|| Unpack::filling(vec![Arg::Unknown("<a folder>".to_string())])),
    }
}

/// Returns the folder `python -m tarfile -e ARCHIVE [FOLDER]` (`--extract`) unpacks into.
///
/// It is the one named, or the working directory. A value attached to the option
/// (`--extract=a.tar`, `-ea.tar`) is the archive. Then argparse takes no other, so
/// it unpacks into the working directory, and a word after it is judged too. The
/// filter `--filter fully_trusted` keeps the stored paths as they are, and so may
/// a dynamic filter. With no `--filter`, a Python before 3.14 keeps a stored
/// absolute path. A dynamic mode may be `-e`.
fn tarfile(read: ModuleArgs) -> Option<Unpack> {
    let folders = match read.extract {
        Some(ModuleExtract {
            attached: true,
            values,
        }) => {
            let mut folders = vec![here()];
            folders.extend(values.into_iter().skip(1));
            folders
        }
        Some(ModuleExtract {
            attached: false,
            values,
        }) => match values.as_slice() {
            [] => return None,
            [_] => vec![here()],
            [_, folders @ ..] => folders.to_vec(),
        },
        None if read.unknown => vec![Arg::Unknown("<a folder>".to_string())],
        None => return None,
    };
    Some(Unpack::filling(folders).absolute(read.trusted || !read.filtered))
}
