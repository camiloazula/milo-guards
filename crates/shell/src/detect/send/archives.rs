//! The archive `tar` or `zip` writes, and the files it packs.

use super::copies::leaves_out_secrets;
use crate::unit::{Arg, Unit};

/// What `tar` (creating) or `zip` packs: the files it writes the archive to
/// (`-` for its output), the members, each under the folder a `-C` before
/// it moves to, whether it packs folders whole, and whether its exclude
/// patterns leave every secret name out.
pub(super) struct Archive {
    pub(super) to: Vec<String>,
    pub(super) members: Vec<Arg>,
    pub(super) whole: bool,
    pub(super) leaves_out: bool,
}

/// The archive `unit` writes, when it is `tar` creating one or `zip`.
pub(super) fn archive(unit: &Unit, key: &str) -> Option<Archive> {
    match key {
        "tar" | "bsdtar" | "gtar" => tar_archive(&unit.args),
        "zip" => zip_archive(&unit.args),
        _ => None,
    }
}

/// `tar`'s archive, read from its options in any of their forms: a first
/// word of letters with no dash (`tar czf x.tgz .`), a bundle (`-czf`), or
/// long options (`--create --file=x.tgz`). Its value-taking letters take
/// the next words in turn.
fn tar_archive(args: &[Arg]) -> Option<Archive> {
    const VALUED: &str = "fCbTXgKLNV";
    let mut create = false;
    let mut file: Option<String> = None;
    let mut folder: Option<String> = None;
    let mut members = Vec::new();
    let mut excludes = Vec::new();
    let mut whole = true;
    let mut iter = args.iter().enumerate().peekable();
    // A letter's value, from the rest of its bundle or the next word.
    let mut pending: Vec<char> = Vec::new();
    while let Some((at, arg)) = iter.next() {
        let Some(text) = arg.known() else {
            if pending.is_empty() {
                members.push(arg.clone());
            } else {
                pending.remove(0);
            }
            continue;
        };
        if let Some(letter) = (!pending.is_empty()).then(|| pending.remove(0)) {
            match letter {
                'f' => file = Some(text.to_string()),
                'C' => folder = Some(text.to_string()),
                _ => {}
            }
            continue;
        }
        if let Some(long) = text.strip_prefix("--") {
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
                "create" => create = true,
                "no-recursion" => whole = false,
                "file" => file = value(),
                "directory" => folder = value(),
                "exclude" => excludes.extend(value()),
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
                    iter.next();
                }
                _ => {}
            }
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
            for (index, letter) in bundle.char_indices() {
                if letter == 'c' {
                    create = true;
                }
                if VALUED.contains(letter) {
                    let rest = &bundle[index + 1..];
                    if dashed && !rest.is_empty() {
                        match letter {
                            'f' => file = Some(rest.to_string()),
                            'C' => folder = Some(rest.to_string()),
                            _ => {}
                        }
                        break;
                    }
                    pending.push(letter);
                    if dashed {
                        break;
                    }
                }
            }
            continue;
        }
        let member = match &folder {
            Some(folder) if !text.starts_with('/') => {
                format!("{}/{text}", folder.trim_end_matches('/'))
            }
            _ => text.to_string(),
        };
        members.push(Arg::Known(member));
    }
    create.then(|| Archive {
        to: file.into_iter().collect(),
        members,
        whole,
        leaves_out: leaves_out_secrets(&excludes),
    })
}

/// `zip`'s archive: its first operand (with `.zip` added when it has no
/// extension), and the files after it, recursed into with `-r`; `-x` names
/// patterns to leave out, up to the next option.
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

/// What `tar` packs from a folder `-C` (`--directory`) moved it to, joined
/// to that folder: `tar czf - -C ~ .ssh` packs `~/.ssh`.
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
