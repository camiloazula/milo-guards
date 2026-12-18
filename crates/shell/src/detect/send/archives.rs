//! The archive `tar` or `zip` writes, and the files it packs.

use super::copies::leaves_out_secrets;
use crate::unit::{Arg, Unit};

/// What `tar` (creating) or `zip` packs.
///
/// - the files it writes the archive to (`-` for its output);
/// - the members, each under the folder a `-C` before it moves to;
/// - whether it packs folders whole;
/// - whether its exclude patterns leave every secret name out.
pub(super) struct Archive {
    pub(super) to: Vec<String>,
    pub(super) members: Vec<Arg>,
    pub(super) whole: bool,
    pub(super) leaves_out: bool,
}

/// Returns the archive `unit` writes, when it is `tar` creating one or `zip`.
pub(super) fn archive(unit: &Unit, key: &str) -> Option<Archive> {
    match key {
        "tar" | "bsdtar" | "gtar" => tar_archive(&unit.args),
        "zip" => zip_archive(&unit.args),
        _ => None,
    }
}

/// Returns the archive of `tar`, read from its options in any of their forms:
///
/// - a first word of letters with no dash (`tar czf x.tgz .`)
/// - a bundle (`-czf`)
/// - long options (`--create --file=x.tgz`)
///
/// Its value-taking letters take the next words in turn.
fn tar_archive(args: &[Arg]) -> Option<Archive> {
    let mut reading = TarReading {
        whole: true,
        ..TarReading::default()
    };
    let mut iter = args.iter().enumerate();
    while let Some((at, arg)) = iter.next() {
        let Some(text) = arg.known() else {
            if reading.pending.is_empty() {
                reading.members.push(arg.clone());
            } else {
                reading.pending.remove(0);
            }
            continue;
        };
        if !reading.pending.is_empty() {
            reading.take_pending(text);
            continue;
        }
        if let Some(long) = text.strip_prefix("--") {
            reading.long_option(long, &mut iter);
            continue;
        }
        let bundle = match text.strip_prefix('-') {
            Some(bundle) if !bundle.is_empty() => Some((bundle, true)),
            None if at == 0 && text.chars().all(|letter| letter.is_ascii_alphabetic()) => {
                Some((text, false))
            }
            _ => None,
        };
        if let Some((bundle, dashed)) = bundle {
            reading.bundle(bundle, dashed);
            continue;
        }
        reading.member(text);
    }
    reading.create.then(|| Archive {
        to: reading.file.into_iter().collect(),
        members: reading.members,
        whole: reading.whole,
        leaves_out: leaves_out_secrets(&reading.excludes),
    })
}

/// What `tar` has read of its command line.
#[derive(Default)]
struct TarReading {
    create: bool,
    file: Option<String>,
    folder: Option<String>,
    members: Vec<Arg>,
    excludes: Vec<String>,
    /// Whether it goes into the folders it is given (`--no-recursion` stops
    /// it).
    whole: bool,
    /// The letters of a bundle whose value is the next word.
    pending: Vec<char>,
}

impl TarReading {
    /// Gives the next word to the first letter of a bundle that waits for one.
    fn take_pending(&mut self, text: &str) {
        match self.pending.remove(0) {
            'f' => self.file = Some(text.to_string()),
            'C' => self.folder = Some(text.to_string()),
            _ => {}
        }
    }

    /// Reads a long option, `long` being what follows its `--`.
    fn long_option<'a>(&mut self, long: &str, iter: &mut impl Iterator<Item = (usize, &'a Arg)>) {
        let (name, attached) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        let mut value = || match attached {
            Some(value) => Some(value.to_string()),
            None => iter
                .next()
                .and_then(|(_, arg)| arg.known())
                .map(str::to_string),
        };
        match name {
            "create" => self.create = true,
            "no-recursion" => self.whole = false,
            "file" => self.file = value(),
            "directory" => self.folder = value(),
            "exclude" => self.excludes.extend(value()),
            "files-from"
            | "exclude-from"
            | "owner"
            | "group"
            | "mode"
            | "transform"
            | "xform"
            | "label"
            | "format"
            | "use-compress-program"
            | "newer"
            | "after-date"
            | "suffix"
            | "blocking-factor"
            | "record-size"
            | "volno-file"
            | "info-script"
            | "rsh-command"
            | "tape-length"
            | "add-file"
                if attached.is_none() =>
            {
                value();
            }
            _ => {}
        }
    }

    /// Reads a bundle of letters.
    ///
    /// It has a dash (`dashed`), or it is the first word without one.
    fn bundle(&mut self, bundle: &str, dashed: bool) {
        const VALUED: &str = "fCbTXgKLNV";
        for (index, letter) in bundle.char_indices() {
            if letter == 'c' {
                self.create = true;
            }
            if VALUED.contains(letter) {
                let rest = &bundle[index + 1..];
                if dashed && !rest.is_empty() {
                    match letter {
                        'f' => self.file = Some(rest.to_string()),
                        'C' => self.folder = Some(rest.to_string()),
                        _ => {}
                    }
                    break;
                }
                self.pending.push(letter);
                if dashed {
                    break;
                }
            }
        }
    }

    /// Reads a word that is a member, put below the folder `-C` names.
    fn member(&mut self, text: &str) {
        let member = match &self.folder {
            Some(folder) if !text.starts_with('/') => {
                format!("{}/{text}", folder.trim_end_matches('/'))
            }
            _ => text.to_string(),
        };
        self.members.push(Arg::Known(member));
    }
}

/// Returns the archive of `zip`: its first operand.
///
/// `.zip` is added when it has no extension.
///
/// Then the files after it, recursed into with `-r`. `-x` names patterns to
/// leave out, up to the next option.
fn zip_archive(args: &[Arg]) -> Option<Archive> {
    const VALUED: [&str; 8] = [
        "-b",
        "-n",
        "-t",
        "-tt",
        "-P",
        "-O",
        "--temp-path",
        "--suffixes",
    ];
    let mut operands = Vec::new();
    let mut excludes = Vec::new();
    let mut whole = false;
    let mut excluding = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            if !excluding {
                operands.push(arg.clone());
            }
            continue;
        };
        if VALUED.contains(&text) {
            iter.next();
            excluding = false;
        } else if matches!(text, "-x" | "--exclude") {
            excluding = true;
        } else if matches!(text, "-i" | "--include") {
            excluding = false;
            // What follows are patterns to keep, not files.
            for _ in iter
                .by_ref()
                .take_while(|arg| arg.known().is_none_or(|text| !text.starts_with('-')))
            {
            }
        } else if text.starts_with('-') && text.len() > 1 {
            excluding = false;
            if text == "--recurse-paths" || (!text.starts_with("--") && text.contains(['r', 'R'])) {
                whole = true;
            }
        } else if excluding {
            excludes.push(text.to_string());
        } else {
            operands.push(arg.clone());
        }
    }
    let (archive, members) = operands.split_first()?;
    let archive = archive.known()?;
    let mut to = vec![archive.to_string()];
    let name = archive.rsplit('/').next().unwrap_or(archive);
    if archive != "-" && !name.contains('.') {
        to.push(format!("{archive}.zip"));
    }
    Some(Archive {
        to,
        members: members.to_vec(),
        whole,
        leaves_out: leaves_out_secrets(&excludes),
    })
}

/// Returns what `tar` packs from a folder `-C` moved it to, joined to that folder.
///
/// `-C` is `--directory`. For example, `tar czf - -C ~ .ssh` packs `~/.ssh`.
pub(super) fn tar_members(args: &[Arg]) -> Vec<Arg> {
    let mut found = Vec::new();
    let mut folder: Option<String> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if matches!(text, "-C" | "--directory") {
            folder = iter.next().and_then(Arg::known).map(str::to_string);
        } else if let Some(value) = text.strip_prefix("--directory=") {
            folder = Some(value.to_string());
        } else if text.starts_with('-') {
            continue;
        } else if let Some(folder) = &folder {
            if text.starts_with('/') {
                continue;
            }
            let folder = folder.trim_end_matches('/');
            found.push(Arg::Known(format!("{folder}/{text}")));
        }
    }
    found
}
