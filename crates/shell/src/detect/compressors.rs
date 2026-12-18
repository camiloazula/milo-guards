//! The rule about compressors.
//!
//! `gzip x` writes `x.gz` and deletes `x`. So a compressor run on a file
//! deletes that file and writes the one it makes. Both are judged where they
//! land, as `rm` judges what it deletes and any write what it writes.
//!
//! - `-c` (`--stdout`) writes to the screen and deletes nothing.
//! - `-k` (`--keep`) keeps the file.
//! - `zstd`, `lz4`, `lzop` and `brotli` keep it unless told not to (`--rm`).
//! - Decompressing (`-d`, `gunzip`) deletes `x.gz` and writes `x`.
//!
//! The last mode given wins (`xz -t -z x` compresses). A file `-o` names is
//! written whatever else the line says, even with no file given
//! (`zstd -o x < y`). Each program's own ways are in its [`Spec`]: `pixz`
//! ignores `-c`, `bzip3` keeps the file and writes a second operand, and
//! `zopfli` reads only whole options. Windows' own `compress` writes its last operand
//! ([`Checker::judge_windows_compress`]).

use super::Checker;
use crate::path::within;
use crate::unit::{could_be, may_split, option_start, Arg, Flagged, Unit};
use crate::Shell;
use std::collections::HashSet;

/// How one compressor reads its arguments and names what it writes.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one way a compressor's own behaviour differs"
)]
pub(super) struct Spec {
    /// The suffix it adds to the name of a file it compresses.
    suffix: &'static str,
    /// The suffixes it replaces in the name of a file it compresses.
    ///
    /// Each comes with what stands in its place: `pixz` writes `x.tar` as
    /// `x.tpxz`.
    renames: &'static [(&'static str, &'static str)],
    /// The long options that choose the format it writes.
    ///
    /// Each comes with the suffix it then adds (`zopfli --zlib`).
    formats: &'static [(&'static str, &'static str)],
    /// The suffixes it takes off a file it decompresses.
    ///
    /// Each comes with what stands in its place: `.tgz` becomes `.tar`.
    strips: &'static [(&'static str, &'static str)],
    /// What it adds when decompressing a name that has none of those suffixes.
    ///
    /// An example is `bzip2 -d x`, which writes `x.out`. Without one it writes
    /// nothing new.
    fallback: Option<&'static str>,
    /// Whether its name decompresses (`gunzip`).
    decompresses: bool,
    /// The letters and long names that decompress (`-d`, `--decompress`;
    /// `bzip3 -r`, `--recover`).
    decompress: (&'static str, &'static [&'static str]),
    /// The letters and long names that compress (`-z`, `--compress`).
    compress: (&'static str, &'static [&'static str]),
    /// Whether `-c` (`--stdout`) writes to the screen; `pixz` ignores it.
    screen: bool,
    /// Whether it reads only whole options, one to a word (`zopfli`).
    ///
    /// Of its letters it reads only `-c`. A bundle (`-vc`) is no option it knows.
    whole: bool,
    /// Whether it deletes what it compresses unless told to keep it.
    removes: bool,
    /// Whether `-k` (`--keep`) keeps it.
    keeps: bool,
    /// The option that deletes what it compresses, when it keeps it by default.
    ///
    /// It is a letter and long names (`zstd --rm`, `lzop -U`).
    remove: (Option<char>, &'static [&'static str]),
    /// The option that names the file it writes (`-o`).
    output: (Option<char>, &'static [&'static str]),
    /// Whether a file it is given keeps its usual output when `-o` names another.
    ///
    /// Such a file still gets the name it makes, and is deleted. An example is
    /// `pixz -o x y`, which writes `y.xz`.
    operand_overrides_output: bool,
    /// The option that names the folder it writes into (`zstd
    /// --output-dir-flat`, `lzop -p`).
    folder: (Option<char>, &'static [&'static str]),
    /// The option that gives its suffix (`-S`, `--suffix`).
    suffix_option: (Option<char>, &'static [&'static str]),
    /// The letters and long names of its other options that take a value.
    ///
    /// A letter that takes a value ends the bundle.
    valued: (&'static str, &'static [&'static str]),
    /// The letters and long names that test or list, and write nothing.
    nothing: (&'static str, &'static [&'static str]),
    /// The long options that take the files from a list the line does not show.
    ///
    /// Examples are `xz --files` and `zstd --filelist`.
    lists: &'static [&'static str],
    /// Whether a second operand is the file it writes (`lz4 in out`).
    ///
    /// It is not when the option `multiple` names (`lz4 -m`, `bzip3 -B`) or `-r`
    /// makes every operand an input.
    positional_output: bool,
    /// Whether that second operand is written also with `-c` (`bzip3 -c in
    /// out` writes `out`).
    positional_wins: bool,
    /// Whether it keeps the file when a second operand names its output.
    ///
    /// An example is `pixz in out`.
    positional_keeps: bool,
    /// The option that makes every operand an input.
    multiple: (Option<char>, &'static [&'static str]),
    /// The option that compresses every file in each folder it is given
    /// (`-r`, `--recursive`).
    recursive: (Option<char>, &'static [&'static str]),
}

/// A compressor with none of the options: what each one is built from.
const BASE: Spec = Spec {
    suffix: "",
    renames: &[],
    formats: &[],
    strips: &[],
    fallback: None,
    decompresses: false,
    decompress: ("d", &["decompress", "uncompress"]),
    compress: ("z", &["compress"]),
    screen: true,
    whole: false,
    removes: true,
    keeps: true,
    remove: (None, &[]),
    output: (None, &[]),
    operand_overrides_output: false,
    folder: (None, &[]),
    suffix_option: (None, &[]),
    valued: ("", &[]),
    nothing: ("t", &["test"]),
    lists: &[],
    positional_output: false,
    positional_wins: false,
    positional_keeps: false,
    multiple: (None, &[]),
    recursive: (Some('r'), &["recursive"]),
};

const GZIP: Spec = Spec {
    suffix: ".gz",
    strips: &[
        (".gz", ""),
        ("-gz", ""),
        (".z", ""),
        ("-z", ""),
        ("_z", ""),
        (".tgz", ".tar"),
        (".taz", ".tar"),
    ],
    suffix_option: (Some('S'), &["suffix"]),
    // `pigz -b`, `-p`, `-I`, `-J` and `-C` too.
    valued: (
        "bpIJC",
        &[
            "blocksize",
            "processes",
            "iterations",
            "maxsplits",
            "comment",
        ],
    ),
    nothing: ("tl", &["test", "list"]),
    ..BASE
};

const XZ: Spec = Spec {
    suffix: ".xz",
    strips: &[
        (".xz", ""),
        (".txz", ".tar"),
        (".lzma", ""),
        (".tlz", ".tar"),
        (".lz", ""),
    ],
    suffix_option: (Some('S'), &["suffix"]),
    valued: (
        "FCMT",
        &[
            "format",
            "check",
            "memlimit",
            "memlimit-compress",
            "memlimit-decompress",
            "memlimit-mt",
            "memory",
            "threads",
            "block-size",
            "block-list",
            "filters",
            "flush-timeout",
        ],
    ),
    nothing: ("tl", &["test", "list"]),
    lists: &["files", "files0"],
    ..BASE
};

const BZIP2: Spec = Spec {
    suffix: ".bz2",
    strips: &[
        (".bz2", ""),
        (".bz", ""),
        (".tbz2", ".tar"),
        (".tbz", ".tar"),
    ],
    fallback: Some(".out"),
    // `lbzip2 -n`.
    valued: ("n", &[]),
    ..BASE
};

const ZSTD: Spec = Spec {
    suffix: ".zst",
    strips: &[
        (".zst", ""),
        (".tzst", ".tar"),
        (".gz", ""),
        (".tgz", ".tar"),
        (".xz", ""),
        (".txz", ".tar"),
        (".lzma", ""),
        (".lz4", ""),
    ],
    removes: false,
    remove: (None, &["rm"]),
    output: (Some('o'), &[]),
    folder: (None, &["output-dir-flat", "output-dir-mirror"]),
    // `pzstd -p`.
    valued: ("Dp", &["patch-from", "filelist", "trace"]),
    nothing: ("tl", &["test", "list"]),
    lists: &["filelist"],
    ..BASE
};

const LZ4: Spec = Spec {
    suffix: ".lz4",
    strips: &[(".lz4", ""), (".tlz4", ".tar")],
    removes: false,
    remove: (None, &["rm"]),
    nothing: ("t", &["test", "list"]),
    positional_output: true,
    multiple: (Some('m'), &["multiple"]),
    ..BASE
};

const COMPRESS: Spec = Spec {
    suffix: ".Z",
    strips: &[(".Z", ""), (".taZ", ".tar")],
    keeps: false,
    valued: ("b", &[]),
    nothing: ("", &[]),
    ..BASE
};

const LZIP: Spec = Spec {
    suffix: ".lz",
    strips: &[(".lz", ""), (".tlz", ".tar")],
    output: (Some('o'), &["output"]),
    valued: (
        "bmsSBn",
        &[
            "member-size",
            "match-length",
            "dictionary-size",
            "volume-size",
            "data-size",
            "threads",
        ],
    ),
    nothing: ("tl", &["test", "list"]),
    ..BASE
};

const LZOP: Spec = Spec {
    suffix: ".lzo",
    strips: &[(".lzo", ""), (".tzo", ".tar")],
    removes: false,
    remove: (Some('U'), &["unlink", "delete"]),
    output: (Some('o'), &["output"]),
    folder: (Some('p'), &["path"]),
    suffix_option: (Some('S'), &["suffix"]),
    nothing: ("tl", &["test", "list", "ls", "info"]),
    ..BASE
};

const BROTLI: Spec = Spec {
    suffix: ".br",
    strips: &[(".br", "")],
    removes: false,
    remove: (Some('j'), &["rm"]),
    output: (Some('o'), &["output"]),
    suffix_option: (Some('S'), &["suffix"]),
    valued: ("qwD", &["quality", "lgwin", "dictionary", "large_window"]),
    ..BASE
};

/// Describes `pixz`, which deletes the file unless `-k` keeps it.
///
/// It writes `x.tar` as `x.tpxz`, and ignores `-c`.
///
/// - `-t` says the input is no tarball.
/// - `-l` (list) and `-x` (extract to the screen) write no file of their own.
/// - A second operand is the file it writes, and then it keeps the first.
/// - With one operand, `-o` gives way to the name it makes.
const PIXZ: Spec = Spec {
    suffix: ".xz",
    renames: &[(".tar", ".tpxz")],
    strips: &[(".tar.xz", ".tar"), (".tpxz", ".tar"), (".xz", "")],
    compress: ("", &[]),
    screen: false,
    output: (Some('o'), &[]),
    operand_overrides_output: true,
    valued: ("ipfq", &[]),
    nothing: ("lx", &[]),
    positional_output: true,
    positional_keeps: true,
    recursive: (None, &[]),
    ..BASE
};

/// Describes `bzip3`, which keeps the file unless `--rm` says not to.
///
/// - `-r` (`--recover`) decompresses.
/// - `-e` (`--encode`) compresses.
/// - A second operand is the file it writes, `-c` or not, unless `-B`
///   (`--batch`) makes every operand an input.
const BZIP3: Spec = Spec {
    suffix: ".bz3",
    strips: &[(".bz3", "")],
    decompress: ("dr", &["decode", "recover"]),
    compress: ("ez", &["encode"]),
    removes: false,
    remove: (None, &["rm"]),
    valued: ("bj", &["block", "jobs"]),
    positional_output: true,
    positional_wins: true,
    multiple: (Some('B'), &["batch"]),
    recursive: (None, &[]),
    ..BASE
};

/// Describes `zopfli`, which keeps the file and writes `x.gz` beside it.
///
/// With `--zlib` or `--deflate` it writes `.zlib` or `.deflate` instead. With
/// `-c` it writes to the screen. It reads only whole options, and only
/// compresses.
const ZOPFLI: Spec = Spec {
    suffix: ".gz",
    formats: &[("gzip", ".gz"), ("zlib", ".zlib"), ("deflate", ".deflate")],
    decompress: ("", &[]),
    compress: ("", &[]),
    whole: true,
    removes: false,
    keeps: false,
    nothing: ("", &[]),
    recursive: (None, &[]),
    ..BASE
};

/// Returns how the compressor `key` reads its arguments, or `None` for any other program.
///
/// The POSIX programs are `compress` and `uncompress`. In cmd and PowerShell,
/// `compress` is Windows' own, which writes the file it is given second and
/// keeps the first.
pub(super) fn spec(key: &str, shell: Shell) -> Option<Spec> {
    let decompressing = |spec: Spec| Spec {
        decompresses: true,
        ..spec
    };
    Some(match key {
        "gzip" | "pigz" => GZIP,
        "gunzip" | "unpigz" => decompressing(GZIP),
        "xz" => XZ,
        "lzma" => Spec {
            suffix: ".lzma",
            ..XZ
        },
        "unxz" | "unlzma" => decompressing(XZ),
        "bzip2" | "pbzip2" | "lbzip2" => BZIP2,
        "bunzip2" => decompressing(BZIP2),
        "zstd" | "pzstd" | "zstdmt" => ZSTD,
        "unzstd" => decompressing(ZSTD),
        "lz4" | "lz4c" => LZ4,
        "unlz4" => decompressing(LZ4),
        "compress" if shell == Shell::Posix => COMPRESS,
        "uncompress" if shell == Shell::Posix => decompressing(COMPRESS),
        "lzip" | "plzip" => LZIP,
        "lunzip" => decompressing(LZIP),
        "lzop" => LZOP,
        "brotli" => BROTLI,
        "pixz" => PIXZ,
        "bzip3" => BZIP3,
        "zopfli" => ZOPFLI,
        _ => return None,
    })
}

/// Returns whether `name`, a long option as written, is `full`, or a prefix of it.
///
/// A prefix counts only when `spelled` is [`Spelled::PrefixToo`], and only of
/// three letters or more. The programs that read long options with
/// `getopt_long` take a unique prefix. So one that may raise what the line
/// does is read from a prefix, and one that may lower it only from the whole
/// name.
fn long_is(name: &str, fulls: &[&str], spelled: Spelled) -> bool {
    let prefix = spelled == Spelled::PrefixToo;
    fulls
        .iter()
        .any(|full| name == *full || (prefix && name.len() >= 3 && full.starts_with(name)))
}

/// Which spellings of a long option [`long_is`] takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spelled {
    /// The whole name, or a prefix of three letters or more.
    PrefixToo,
    /// The whole name only.
    Whole,
}

/// The mode `-d` or `-z` sets.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CompressMode {
    /// Compress (`-z`).
    Compress,
    /// Decompress (`-d`).
    Decompress,
}

/// What a compressor's arguments ask for.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one thing an argument of a compressor may say, read in any order"
)]
#[derive(Default)]
struct CompressRun {
    /// Whether it decompresses (`-d`), as the name or the last of `-d` and `-z` says.
    decompress: bool,
    /// A dynamic argument may be `-d`.
    maybe_decompress: bool,
    /// Whether it writes to the screen (`-c`).
    screen: bool,
    /// Whether it keeps the files (`-k`).
    keep: bool,
    /// Whether it deletes the files, for one that keeps them by default (`--rm`).
    remove: bool,
    /// A dynamic argument may be the option that deletes them.
    maybe_remove: bool,
    /// A dynamic argument may name the file, the folder or the suffix it writes.
    maybe_output: bool,
    /// A dynamic argument may choose the format, and so the suffix.
    ///
    /// An example is `zopfli "--$f"`.
    maybe_format: bool,
    /// Test or list (`-t`, `-l`), unless a later `-d` or `-z` says
    /// otherwise: write nothing.
    nothing: bool,
    /// A dynamic argument after the last `-t` or `-l` may undo it.
    ///
    /// It may be `-d` or `-z`.
    maybe_mode: bool,
    /// Every operand is a folder whose files it compresses (`-r`).
    recursive: bool,
    /// Every operand is an input (`lz4 -m`, `bzip3 -B`).
    multiple: bool,
    /// The files `-o` names.
    outputs: Vec<Arg>,
    /// The folder `--output-dir-flat` (`lzop -p`) names.
    folder: Option<Arg>,
    /// The suffix `-S` gives.
    suffix: Option<Arg>,
    /// The files it is given, `-` (its input) among them.
    ///
    /// Each list of files it reads adds one dynamic file.
    operands: Vec<Arg>,
}

impl CompressRun {
    /// Notes `-d` or `-z`, which undoes a `-t` or `-l` before it.
    ///
    /// The last mode given wins.
    fn mode(&mut self, mode: CompressMode) {
        self.decompress = mode == CompressMode::Decompress;
        self.nothing = false;
        self.maybe_mode = false;
    }

    /// Reads `-t` or `-l` as a test or a listing, unless a later mode differs.
    fn test(&mut self) {
        self.nothing = true;
        self.maybe_mode = false;
    }

    /// Reads the long option `name`, with its value attached with `=` if any.
    fn long<'a>(
        &mut self,
        spec: &Spec,
        name: &str,
        attached: Option<Arg>,
        iter: &mut impl Iterator<Item = &'a Arg>,
    ) {
        let mut value = |attached: Option<Arg>| attached.or_else(|| iter.next().cloned());
        // `zopfli --zlib`: read whole, as it reads every option.
        if let Some((_, suffix)) = spec.formats.iter().find(|(format, _)| *format == name) {
            self.suffix = Some(Arg::Known((*suffix).to_string()));
            return;
        }
        if spec.whole {
            return;
        }
        if long_is(name, spec.decompress.1, Spelled::PrefixToo) {
            self.mode(CompressMode::Decompress);
        } else if long_is(name, spec.compress.1, Spelled::Whole) {
            self.mode(CompressMode::Compress);
        } else if spec.screen && long_is(name, &["stdout", "to-stdout"], Spelled::Whole) {
            self.screen = true;
        } else if spec.keeps && long_is(name, &["keep"], Spelled::Whole) {
            self.keep = true;
        } else if long_is(name, spec.remove.1, Spelled::PrefixToo) {
            self.remove = true;
        } else if long_is(name, spec.nothing.1, Spelled::Whole) {
            self.test();
        } else if long_is(name, spec.recursive.1, Spelled::PrefixToo) {
            self.recursive = true;
        } else if long_is(name, spec.multiple.1, Spelled::PrefixToo) {
            self.multiple = true;
        } else if long_is(name, spec.lists, Spelled::PrefixToo) {
            // `--files=list` and `--filelist list`: the files are in a
            // list the line does not show. `xz --files` takes its list
            // only attached, and reads its input without one.
            if !spec.lists.contains(&"files") {
                value(attached);
            }
            self.operands
                .push(Arg::Unknown("<files from a list>".to_string()));
        } else if long_is(name, spec.output.1, Spelled::PrefixToo) {
            self.outputs.extend(value(attached));
        } else if long_is(name, spec.folder.1, Spelled::PrefixToo) {
            self.folder = value(attached);
        } else if long_is(name, spec.suffix_option.1, Spelled::PrefixToo) {
            self.suffix = value(attached);
        } else if attached.is_none() && long_is(name, spec.valued.1, Spelled::Whole) {
            value(None);
        }
    }

    /// Reads a bundle of one-letter options (`-kd9`, `-S.x`, `-o out`).
    fn short<'a>(&mut self, spec: &Spec, letters: &str, iter: &mut impl Iterator<Item = &'a Arg>) {
        // `zopfli -c` is the one letter it reads, and only alone.
        if spec.whole {
            self.screen |= spec.screen && letters == "c";
            return;
        }
        for (at, letter) in letters.char_indices() {
            let is = |option: (Option<char>, &[&str])| option.0 == Some(letter);
            if is(spec.output)
                || is(spec.folder)
                || is(spec.suffix_option)
                || spec.valued.0.contains(letter)
            {
                let rest = &letters[at + letter.len_utf8()..];
                let value = if rest.is_empty() {
                    iter.next().cloned()
                } else {
                    Some(Arg::Known(rest.to_string()))
                };
                if is(spec.output) {
                    self.outputs.extend(value);
                } else if is(spec.folder) {
                    self.folder = value;
                } else if is(spec.suffix_option) {
                    self.suffix = value;
                }
                return;
            }
            match letter {
                _ if spec.decompress.0.contains(letter) => self.mode(CompressMode::Decompress),
                _ if spec.compress.0.contains(letter) => self.mode(CompressMode::Compress),
                'c' if spec.screen => self.screen = true,
                'k' if spec.keeps => self.keep = true,
                _ if spec.recursive.0 == Some(letter) => self.recursive = true,
                _ if spec.multiple.0 == Some(letter) => self.multiple = true,
                _ if spec.remove.0 == Some(letter) => self.remove = true,
                _ if spec.nothing.0.contains(letter) => self.test(),
                _ => {}
            }
        }
    }

    /// Reads a dynamic argument that starts as an option (`"-$L"`).
    ///
    /// It may be any option its start allows.
    fn unknown_option(&mut self, spec: &Spec, start: &str) {
        let any = |(letter, longs): (Option<char>, &[&str])| {
            could_be(start, letter, None)
                || longs.iter().any(|long| could_be(start, None, Some(long)))
        };
        let any_of = |(letters, longs): (&str, &[&str])| {
            letters
                .chars()
                .any(|letter| could_be(start, Some(letter), None))
                || any((None, longs))
        };
        let decompress = any_of(spec.decompress);
        self.maybe_decompress |= decompress;
        self.maybe_mode |= self.nothing && (decompress || any_of(spec.compress));
        self.maybe_remove |= any(spec.remove);
        self.maybe_output |= any(spec.output) || any(spec.folder) || any(spec.suffix_option);
        self.maybe_format |= spec
            .formats
            .iter()
            .any(|(format, _)| could_be(start, None, Some(format)));
    }
}

/// Reads a compressor's arguments as `spec` says.
fn read(spec: &Spec, args: &[Arg], shell: Shell) -> CompressRun {
    let mut run = CompressRun {
        decompress: spec.decompresses,
        ..CompressRun::default()
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            // One that may split into words may be options and files; one
            // that starts as an option is one. What a pipeline hands it
            // (`xargs gzip`) is the files the stage before lists.
            let split = may_split(arg, shell) && *arg != Arg::Input;
            let start = option_start(arg, shell);
            if split || start.is_some() {
                run.unknown_option(spec, start.as_deref().unwrap_or(""));
            }
            if split || start.is_none() {
                run.operands.push(arg.clone());
            }
            continue;
        };
        // `zopfli` ends no options at `--`: it is an option it does not
        // know, and `-c` after it still writes to the screen.
        if text == "--" && !spec.whole {
            run.operands.extend(iter.by_ref().cloned());
            break;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = match long.split_once('=') {
                Some((name, value)) => (name, Some(Arg::Known(value.to_string()))),
                None => (long, None),
            };
            run.long(spec, name, attached, &mut iter);
        } else if let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.is_empty()) {
            run.short(spec, letters, &mut iter);
        } else {
            run.operands.push(arg.clone());
        }
    }
    run
}

/// Returns the file a compressor writes for the file `input`.
///
/// The suffix is added, or taken off when `decompress`. `suffix` is the one
/// `-S` gives.
fn written_for(spec: &Spec, input: &Arg, decompress: bool, suffix: Option<&Arg>) -> Arg {
    let Some(text) = input.known() else {
        return Arg::Unknown(input.text().to_string());
    };
    let unknown = || Arg::Unknown(format!("{text}{}", suffix.map_or("", Arg::text)));
    if !decompress {
        return match suffix {
            None => {
                for (from, to) in spec.renames {
                    if let Some(stem) = text.strip_suffix(from).filter(|stem| !stem.is_empty()) {
                        return Arg::Known(format!("{stem}{to}"));
                    }
                }
                Arg::Known(format!("{text}{}", spec.suffix))
            }
            Some(Arg::Known(suffix)) => Arg::Known(format!("{text}{suffix}")),
            Some(_) => unknown(),
        };
    }
    match suffix {
        Some(Arg::Known(suffix)) if !suffix.is_empty() && text.len() > suffix.len() => {
            if let Some(stem) = text.strip_suffix(suffix.as_str()) {
                return Arg::Known(stem.to_string());
            }
        }
        Some(Arg::Known(_)) | None => {}
        Some(_) => return unknown(),
    }
    for (from, to) in spec.strips {
        if let Some(stem) = text.strip_suffix(from).filter(|stem| !stem.is_empty()) {
            return Arg::Known(format!("{stem}{to}"));
        }
    }
    Arg::Known(match spec.fallback {
        Some(fallback) => format!("{text}{fallback}"),
        None => text.to_string(),
    })
}

/// Returns the last part of a path, which a folder the output goes into takes.
fn file_name(arg: &Arg) -> Arg {
    match arg {
        Arg::Known(text) => Arg::Known(text.rsplit(['/', '\\']).next().unwrap_or(text).to_string()),
        other => Arg::Unknown(other.text().to_string()),
    }
}

/// Returns the file `name` makes in `folder` (`--output-dir-flat`).
///
/// It is the name's last part in that folder. The folder's text is kept when
/// either is dynamic (`$D/a.zst`).
fn in_folder(folder: &Arg, name: &Arg, shell: Shell) -> Arg {
    let name = file_name(name);
    match (folder, &name) {
        (Arg::Known(_), Arg::Known(_)) => within(Some(folder), &name, shell),
        _ => Arg::Unknown(format!(
            "{}/{}",
            folder.text().trim_end_matches(['/', '\\']),
            name.text()
        )),
    }
}

impl Checker<'_> {
    /// Judges a compressor (`gzip`, `xz`, `zstd`, …) run on files.
    ///
    /// It deletes each file unless it keeps it, and writes the file it makes.
    /// Each is judged where it lands.
    pub(super) fn judge_compressor(&mut self, unit: &Unit, key: &str) {
        let shell = unit.shell;
        let Some(spec) = spec(key, shell) else {
            return;
        };
        let mut run = read(&spec, &unit.args, shell);
        // `-t` or `-l` writes nothing but the file `-o` names, which `pixz -l`
        // opens, unless a dynamic argument after it is the mode that undoes it.
        if run.nothing && !run.maybe_mode {
            for output in run.outputs.iter().filter(|arg| arg.known() != Some("-")) {
                self.judge_content_write(shell, unit.scope(), output, "writes to");
            }
            return;
        }
        let since = self.findings_mark();
        self.judge_compressor_writes(unit, &spec, &mut run);
        if run.nothing {
            self.hedge_findings_since(since);
        }
    }

    /// Judges what a compressor that writes does, as `run` records it.
    fn judge_compressor_writes(&mut self, unit: &Unit, spec: &Spec, run: &mut CompressRun) {
        let shell = unit.shell;
        let scope = unit.scope();
        let stdin = |arg: &Arg| arg.known() == Some("-");
        let kept = self.judge_if_compressor_outputs(unit, spec, run);
        if run.screen && run.outputs.is_empty() {
            return;
        }
        if run.maybe_output {
            let since = self.findings_mark();
            self.judge_content_write(
                shell,
                scope,
                &Arg::Unknown("<a file named by an option>".to_string()),
                "writes to",
            );
            self.hedge_findings_since(since);
        }
        let inputs: Vec<Arg> = run
            .operands
            .iter()
            .filter(|arg| !stdin(arg))
            .cloned()
            .collect();
        // What it reads from its input it writes to `-o`, or the screen.
        if inputs.is_empty() {
            return;
        }
        let removes = if kept {
            Flagged::Absent
        } else if spec.removes {
            Flagged::written(!run.keep)
        } else {
            Flagged::written(run.remove).or_unread(run.maybe_remove)
        };
        self.judge_when_flagged(removes, |checker| {
            checker.judge_delete(unit, &inputs.iter().collect::<Vec<_>>(), "deletes");
        });
        if run.recursive {
            // The files it writes are in the folders it is given.
            for folder in &inputs {
                self.judge_folder_write(shell, scope, folder, "writes into");
            }
        } else if run.outputs.is_empty() {
            let written = self.files_written_beside(unit, spec, run, &inputs);
            for name in &written {
                self.judge_content_write(shell, scope, name, "writes to");
            }
        }
    }

    /// Judges the writes of the files a compressor's `-o` and its operands name.
    ///
    /// `run` says how the compressor reads them. It returns whether its
    /// operands name an output. Such an output keeps the input for a
    /// compressor that does so (`lz4 in out`).
    fn judge_if_compressor_outputs(
        &mut self,
        unit: &Unit,
        spec: &Spec,
        run: &mut CompressRun,
    ) -> bool {
        let shell = unit.shell;
        let scope = unit.scope();
        let stdin = |arg: &Arg| arg.known() == Some("-");
        // A file `-o` names is written whatever else the line says. So `zstd
        // -c -o x` and `brotli -o x -c` write `x`, and so does one that reads
        // its input (`zstd -o x < y`). Then `-c` deletes nothing only when no
        // `-o` names a file.
        let named = !run.outputs.is_empty();
        for output in run.outputs.iter().filter(|arg| !stdin(arg)) {
            self.judge_content_write(shell, scope, output, "writes to");
        }
        // `pixz -o x y` writes `y.xz` all the same.
        if spec.operand_overrides_output {
            run.outputs.clear();
        }
        // `lz4 in out` writes `out`; `-` is the input or the screen. `bzip3
        // -c in out` writes `out` too.
        let positional = spec.positional_output
            && !run.multiple
            && !run.recursive
            && !named
            && (spec.positional_wins || !run.screen);
        let mut kept = false;
        if positional && run.operands.len() >= 2 {
            let outputs: Vec<Arg> = run.operands.drain(1..).collect();
            for output in outputs.iter().filter(|arg| !stdin(arg)) {
                self.judge_content_write(shell, scope, output, "writes to");
            }
            run.outputs.extend(outputs);
            kept = spec.positional_keeps;
        }
        kept
    }

    /// Returns the files a compressor writes beside each of its `inputs`.
    ///
    /// Each name gets the suffix it adds or takes off. It is put in `-o`'s folder
    /// if one is named.
    fn files_written_beside(
        &mut self,
        unit: &Unit,
        spec: &Spec,
        run: &CompressRun,
        inputs: &[Arg],
    ) -> Vec<Arg> {
        let shell = unit.shell;
        let mut seen = HashSet::new();
        let mut written = Vec::new();
        // A dynamic format may give any of the suffixes.
        let mut suffixes = vec![run.suffix.clone()];
        if run.maybe_format {
            suffixes.extend(
                spec.formats
                    .iter()
                    .map(|(_, suffix)| Some(Arg::Known((*suffix).to_string()))),
            );
        }
        let modes: &[bool] = if run.maybe_decompress {
            &[run.decompress, !run.decompress]
        } else {
            std::slice::from_ref(&run.decompress)
        };
        for input in inputs {
            for found in self.pipeline_places(unit, input).places {
                for &decompress in modes {
                    for suffix in &suffixes {
                        let name = written_for(spec, &found, decompress, suffix.as_ref());
                        let name = match &run.folder {
                            Some(folder) => in_folder(folder, &name, shell),
                            None => name,
                        };
                        if seen.insert(name.clone()) {
                            written.push(name);
                        }
                    }
                }
            }
        }
        written
    }
}

/// Returns the name Windows' `compress -r` gives the file it writes for `name`.
///
/// It is in the same folder:
/// - the last letter of an extension of three letters or more is made `_`
///   (`x.dll` is `x.dl_`);
/// - a shorter extension gets `_` added;
/// - a name with none gets `._`.
fn renamed(name: &Arg) -> Arg {
    let Some(text) = name.known() else {
        return Arg::Unknown(name.text().to_string());
    };
    let base = text.rsplit(['/', '\\']).next().unwrap_or(text);
    Arg::Known(match base.rfind('.') {
        Some(dot) if base.len() - dot > 3 => {
            let mut renamed = text.to_string();
            renamed.pop();
            renamed.push('_');
            renamed
        }
        Some(_) => format!("{text}_"),
        None => format!("{text}._"),
    })
}

impl Checker<'_> {
    /// Judges Windows' own `compress`, in cmd and PowerShell.
    ///
    /// `compress src dst` writes `dst`, a file or a folder, and keeps `src`. With
    /// one operand (`compress -r x.dll`) it writes `x.dl_` beside it. Its options
    /// start with `-` (`-r`, `-d`, `-z`, `-zx`) and take no value. A dynamic word
    /// is an operand unless it starts as an option.
    pub(super) fn judge_windows_compress(&mut self, unit: &Unit) {
        let shell = unit.shell;
        let operands: Vec<&Arg> = unit
            .args
            .iter()
            .filter(|arg| match arg.known() {
                Some(text) => !text.starts_with('-'),
                None => !option_start(arg, shell).is_some_and(|start| start.starts_with('-')),
            })
            .collect();
        let written = match operands.as_slice() {
            [] => return,
            [only] => renamed(only),
            [.., last] => (*last).clone(),
        };
        self.judge_content_write(shell, unit.scope(), &written, "writes to");
    }
}
