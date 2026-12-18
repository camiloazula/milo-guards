//! What `7z`, `rar`, `Expand-Archive` and `Compress-Archive` write and remove.
//!
//! For each program this finds the folder it unpacks into, the archive it
//! writes and the files it removes.

use crate::powershell::Params;
use crate::programs::archives::tar::from_list;
use crate::programs::archives::zip::readable;
use crate::programs::archives::{git_reached, may_be_switch, NameCase, Recursion};
use crate::unit::{may_be_option, Arg};
use crate::Shell;

/// Returns the folders `7z x` and `7z e` unpack into: `-oDIR`, or the working directory.
pub(super) fn seven_zip(args: &[Arg]) -> Option<Vec<Arg>> {
    let command = args.iter().find_map(|arg| {
        arg.known()
            .filter(|text| !text.starts_with('-'))
            .map(str::to_ascii_lowercase)
    })?;
    if !matches!(command.as_str(), "x" | "e") {
        return None;
    }
    let mut folders = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (text, known) = match arg {
            Arg::Known(text) => (text.as_str(), true),
            Arg::Unknown(_) | Arg::Template { .. } => (arg.text(), false),
            Arg::Input | Arg::Null => continue,
        };
        // Switches are not case-sensitive; `-ao` is another switch.
        let Some(folder) = text
            .get(..2)
            .filter(|prefix| prefix.eq_ignore_ascii_case("-o"))
            .map(|_| &text[2..])
            .filter(|folder| !folder.is_empty())
        else {
            continue;
        };
        // PowerShell reads `-oC:\Windows` as `-oC:` and `\Windows`; the
        // program may get either, so the folder is the two together.
        let folder = match iter.clone().next() {
            Some(rest) if folder.ends_with(':') && known => format!("{folder}{}", rest.text()),
            _ => folder.to_string(),
        };
        folders.push(if known {
            Arg::Known(folder)
        } else {
            Arg::Unknown(folder)
        });
    }
    if folders.is_empty() {
        folders.push(Arg::Known(".".to_string()));
    }
    Some(folders)
}

/// Returns the folder `Expand-Archive` unpacks into.
///
/// It is `-DestinationPath`, or the second positional argument. It is the
/// first one when `-Path` is named. Without either, it is the working
/// directory.
pub(super) fn expand_archive(args: &[Arg]) -> Vec<Arg> {
    let params = Params::read(args);
    let named = params.values(&["destinationpath"]);
    if let Some(folder) = named.first() {
        return vec![(*folder).clone()];
    }
    let path_named = !params.values(&["path", "literalpath"]).is_empty();
    let folder = params
        .positional
        .get(usize::from(!path_named))
        .map_or_else(|| Arg::Known(".".to_string()), |folder| (*folder).clone());
    vec![folder]
}

/// Returns the archive `Compress-Archive` writes.
///
/// It is `-DestinationPath`, or the second positional argument. It is the
/// first one when `-Path` or `-LiteralPath` is named.
pub(super) fn compress_archive(args: &[Arg]) -> Vec<Arg> {
    let params = Params::read(args);
    let named = params.values(&["destinationpath"]);
    if let Some(archive) = named.first() {
        return vec![(*archive).clone()];
    }
    let path_named = !params.values(&["path", "literalpath"]).is_empty();
    params
        .positional
        .get(usize::from(!path_named))
        .map(|archive| (*archive).clone())
        .into_iter()
        .collect()
}

/// The archives a packer writes, and whether it writes them only by a dynamic command.
pub(super) struct ArchivesWritten {
    /// The archives, each as written.
    pub(super) archives: Vec<Arg>,
    /// Whether the command is dynamic, so the packer only may write them.
    pub(super) by_dynamic_command: bool,
}

impl ArchivesWritten {
    /// Returns the answer for a packer that writes no archive.
    fn none() -> Self {
        Self {
            archives: Vec::new(),
            by_dynamic_command: false,
        }
    }
}

/// The members a packer deletes once it has packed them.
pub(super) struct PackedAndRemoved {
    /// The members, each as written.
    pub(super) members: Vec<Arg>,
    /// Whether only an argument that may be the deleting option deletes them.
    pub(super) by_unseen_option: bool,
}

impl PackedAndRemoved {
    /// Returns the answer the `removed` of `tar` or `zip` gives as a pair.
    ///
    /// The pair holds the members, then whether only an argument that may be
    /// the option deletes them.
    pub(super) fn from_pair((members, by_unseen_option): (Vec<Arg>, bool)) -> Self {
        Self {
            members,
            by_unseen_option,
        }
    }
}

/// Returns the archive `7z a`, `u`, `d` and `rn` write: the operand after the command.
///
/// A dynamic command may be one of them. An argument whose readable start is
/// `-` is a switch.
pub(super) fn seven_zip_written(args: &[Arg]) -> ArchivesWritten {
    let mut positional = args.iter().filter(|arg| {
        let start = readable(arg);
        !(start.starts_with('-') && start.len() > 1)
    });
    let command = positional.next();
    let unsure = command.is_some_and(|command| command.known().is_none());
    let writes = command.is_some_and(|command| {
        command.known().is_none_or(|command| {
            matches!(
                command.to_ascii_lowercase().as_str(),
                "a" | "u" | "d" | "rn"
            )
        })
    });
    if !writes {
        return ArchivesWritten::none();
    }
    ArchivesWritten {
        archives: positional.next().cloned().into_iter().collect(),
        by_dynamic_command: unsure,
    }
}

/// Returns the files `7z a` and `7z u` delete after adding them, as `-sdel` asks.
///
/// They are the operands after the archive's name, the patterns of `-i`,
/// and the lists named with `@`. With none of them, they are `*`. `-si`
/// packs its input, not files, so with it there is no `*`.
///
/// An argument whose readable start is `-` is a switch whatever follows
/// (`-p"$PASS"`). One that may be `-i` adds a dynamic member. An argument
/// wholly unknown (`$OPTS`) may be a switch too. So the default `*` stays among
/// the members when the operands that are known leave none. One that may be
/// `-sdel` (see [`may_be_option`]) may delete them.
pub(super) fn seven_zip_removes(args: &[Arg], shell: Shell) -> PackedAndRemoved {
    let unread = may_be_switch_from(args, shell, "-sdel");
    let recurses = if may_be_switch_from(args, shell, "-r") {
        Recursion::Every
    } else {
        Recursion::None
    };
    let mut read = SevenZipAdd::new(recurses);
    for arg in args {
        read.arg(arg);
    }
    let SevenZipAdd {
        recurses,
        deletes,
        adds,
        included,
        input,
        positional,
        definite,
        mut members,
        recursive_members,
        ..
    } = read;
    // Given no names and no `-i`, `a` and `u` pack everything under the
    // working directory (the default wildcard `*`). An argument that may be
    // a switch leaves it as one reading, so it stays when the operands that
    // are certain are no more than the command and the archive.
    let all_known = members.iter().all(|member| member.known().is_some());
    if !included && !input && positional >= 2 && definite <= 2 && all_known {
        members.push(Arg::Known("*".to_string()));
    }
    if (deletes || unread) && adds {
        members.extend(git_members(&members, &recursive_members, recurses, shell));
        PackedAndRemoved {
            members,
            by_unseen_option: !deletes,
        }
    } else {
        PackedAndRemoved {
            members: Vec::new(),
            by_unseen_option: false,
        }
    }
}

/// Returns whether a dynamic argument may be the `7z` switch `switch`, in any case.
///
/// See [`may_be_option`].
fn may_be_switch_from(args: &[Arg], shell: Shell, switch: &str) -> bool {
    may_be_option(args, shell, |start| {
        let start = start.to_ascii_lowercase();
        switch.starts_with(&start) || start.starts_with(switch)
    })
}

/// What the arguments of `7z a` or `7z u` say.
///
/// They are read one by one for [`seven_zip_removes`].
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one thing a switch of 7z may say, read in any order"
)]
struct SevenZipAdd {
    recurses: Recursion,
    /// Says whether `-sdel` deletes the files once they are added.
    deletes: bool,
    /// The command adds files (`a`, `u`), or may.
    adds: bool,
    /// An `-i` names members, or may.
    included: bool,
    /// Says whether `-si` packs the input.
    input: bool,
    positional: usize,
    /// The operands that cannot be a switch.
    ///
    /// They are the command, the archive and the names after it.
    definite: usize,
    members: Vec<Arg>,
    /// The `-i!` patterns, and how each is looked for in the folders below.
    recursive_members: Vec<(Arg, Recursion)>,
    /// A `--` ended the switches.
    options_done: bool,
}

impl SevenZipAdd {
    fn new(recurses: Recursion) -> Self {
        Self {
            recurses,
            deletes: false,
            adds: false,
            included: false,
            input: false,
            positional: 0,
            definite: 0,
            members: Vec::new(),
            recursive_members: Vec::new(),
            options_done: false,
        }
    }

    /// Reads the next argument, `arg`.
    fn arg(&mut self, arg: &Arg) {
        let start = readable(arg);
        let is_switch = !self.options_done && start.starts_with('-') && start.len() > 1;
        match arg.known() {
            Some(text) if is_switch => self.switch(text),
            None if is_switch => {
                // A dynamic switch, which may be `-i`.
                let letter = start[1..].chars().next();
                if letter.is_none_or(|c| c.eq_ignore_ascii_case(&'i') || !c.is_ascii_alphabetic()) {
                    self.included = true;
                    self.members.push(Arg::Unknown(arg.text().to_string()));
                }
            }
            _ => {
                self.positional += 1;
                self.definite += usize::from(!may_be_switch(arg));
                seven_zip_operand(self.positional, arg, &mut self.adds, &mut self.members);
            }
        }
    }

    /// Reads the switch `text`.
    fn switch(&mut self, text: &str) {
        if text == "--" {
            self.options_done = true;
        } else if text.eq_ignore_ascii_case("-sdel") {
            self.deletes = true;
        } else if text.eq_ignore_ascii_case("-r") {
            self.recurses = Recursion::Every;
        } else if text.eq_ignore_ascii_case("-r0") {
            self.recurses = Recursion::Patterns;
        } else if text.eq_ignore_ascii_case("-r-") {
            self.recurses = Recursion::None;
        } else if text
            .get(..3)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("-si"))
        {
            // `-si` and `-si{name}`: what it packs is its input.
            self.input = true;
        } else if text
            .get(..2)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("-i"))
        {
            // `-i!pattern`, `-ir!pattern`, `-ir0!pattern`, `-i@list`.
            self.included = true;
            add_included(text, &mut self.members, &mut self.recursive_members);
        }
    }
}

/// Returns the members a list of `7z` names (`@list`) stands for.
///
/// They are files the line does not show.
fn seven_zip_list() -> Arg {
    Arg::Unknown("<files from a list>".to_string())
}

/// Reads the operand `arg` of `7z`, its `positional`th.
///
/// The first is the command, which says whether it `adds`. Then come the
/// archive and the members.
fn seven_zip_operand(positional: usize, arg: &Arg, adds: &mut bool, members: &mut Vec<Arg>) {
    match positional {
        // The command: one that is not known may add.
        1 => {
            *adds = arg
                .known()
                .is_none_or(|text| matches!(text.to_ascii_lowercase().as_str(), "a" | "u"));
        }
        2 => {}
        _ => members.push(match arg.known() {
            Some(text) if text.starts_with('@') => seven_zip_list(),
            _ => arg.clone(),
        }),
    }
}

/// Adds the members a `7z` `-i` switch `text` includes.
///
/// Each pattern is added with how it is looked for in the folders below.
fn add_included(text: &str, members: &mut Vec<Arg>, recursive_members: &mut Vec<(Arg, Recursion)>) {
    match include_switch(text) {
        Include::Pattern(pattern, recursion) => {
            recursive_members.push((Arg::Known(pattern.to_string()), recursion));
            members.push(Arg::Known(pattern.to_string()));
        }
        Include::List => members.push(seven_zip_list()),
        Include::Nothing => {}
    }
}

/// What a `-i` switch of 7-Zip includes.
enum Include<'a> {
    /// Holds `-i!pattern`, with how the name is looked for in the folders below.
    Pattern(&'a str, Recursion),
    /// Holds `-i@list`: the names a file lists.
    List,
    Nothing,
}

/// Reads the `-i` switch `text`: `-i!pattern`, `-ir!pattern`, `-ir0!pattern`,
/// `-i@list`.
fn include_switch(text: &str) -> Include<'_> {
    let rest =
        text[2..].trim_start_matches(|c: char| matches!(c, 'r' | 'R' | '-') || c.is_ascii_digit());
    // `-ir!` looks for the name in every folder below, and `-ir0!`
    // for a wildcard.
    let own = text[2..].len() - rest.len();
    let recursion = match text[2..2 + own].to_ascii_lowercase().as_str() {
        "r" => Recursion::Every,
        "r0" => Recursion::Patterns,
        _ => Recursion::None,
    };
    if let Some(pattern) = rest.strip_prefix('!') {
        Include::Pattern(pattern, recursion)
    } else if rest.starts_with('@') {
        Include::List
    } else {
        Include::Nothing
    }
}

/// Returns the names a tracked-file listing adds to what 7-Zip packs.
///
/// They are the files git reaches below the members. They are also those
/// below each `-i!` pattern, as it is looked for.
fn git_members(
    members: &[Arg],
    recursive_members: &[(Arg, Recursion)],
    recurses: Recursion,
    shell: Shell,
) -> Vec<Arg> {
    let mut git = git_reached(members, recurses, shell, NameCase::Folded);
    for (pattern, recursion) in recursive_members {
        for found in git_reached(
            std::slice::from_ref(pattern),
            (*recursion).max(recurses),
            shell,
            NameCase::Folded,
        ) {
            if !git.contains(&found) {
                git.push(found);
            }
        }
    }
    git
}

/// Returns the archive `rar` (and `WinRAR.exe`) writes with a command that changes one.
///
/// Such a command makes an archive, adds to one or changes one. It is `a`,
/// `m`, `mf`, `u`, `f`, `d`, `c`, `ch`, `k`, `rn`, `rr` or `s`, in any case.
/// The archive is the operand after the command. A dynamic command may be one
/// of them. Switches are single words that start with `-`, anywhere before
/// `--`.
pub(crate) fn rar_written(args: &[Arg]) -> ArchivesWritten {
    let mut options_done = false;
    let mut positional = args.iter().filter(|arg| {
        let start = readable(arg);
        if options_done || !start.starts_with('-') || start.len() < 2 {
            return true;
        }
        options_done |= arg.known() == Some("--");
        false
    });
    let command = positional.next();
    let unsure = command.is_some_and(|command| command.known().is_none());
    let writes = command.is_some_and(|command| {
        command.known().is_none_or(|command| {
            matches!(
                command.to_ascii_lowercase().as_str(),
                "a" | "m" | "mf" | "u" | "f" | "d" | "c" | "ch" | "k" | "rn" | "rr" | "s"
            )
        })
    });
    if !writes {
        return ArchivesWritten::none();
    }
    ArchivesWritten {
        archives: positional.next().cloned().into_iter().collect(),
        by_dynamic_command: unsure,
    }
}

/// Returns the files `rar` deletes after adding them.
///
/// They are those of `m` and `mf`. They are also those of `a`, `u` and `f`
/// given `-df`, `-dr` (to the recycle bin) or `-dw` (wiped). They are the
/// operands after the archive's name, and the lists named with `@`. With
/// none, they are everything under the working directory (`*`). Switches are
/// single words, not case-sensitive, and may stand anywhere before `--`. A
/// dynamic command may be `m`, and a dynamic switch may be `-df`.
pub(super) fn rar_removes(args: &[Arg]) -> Vec<Arg> {
    let mut deletes = false;
    let mut positional: Vec<&Arg> = Vec::new();
    let mut options_done = false;
    for arg in args {
        let start = readable(arg);
        if options_done || !start.starts_with('-') || start.len() < 2 {
            positional.push(arg);
            continue;
        }
        match arg.known().map(str::to_ascii_lowercase).as_deref() {
            Some("--") => options_done = true,
            Some("-df" | "-dr" | "-dw") => deletes = true,
            Some(_) => {}
            None => {
                let letter = start[1..].chars().next();
                deletes |=
                    letter.is_none_or(|c| c.eq_ignore_ascii_case(&'d') || !c.is_ascii_alphabetic());
            }
        }
    }
    let Some((command, rest)) = positional.split_first() else {
        return Vec::new();
    };
    let removes =
        command
            .known()
            .is_none_or(|command| match command.to_ascii_lowercase().as_str() {
                "m" | "mf" => true,
                "a" | "u" | "f" => deletes,
                _ => false,
            });
    if !removes {
        return Vec::new();
    }
    // The first operand after the command is the archive, unless it is not
    // known which it is.
    let skip = usize::from(rest.first().is_some_and(|first| first.known().is_some()));
    let mut members: Vec<Arg> = rest
        .iter()
        .skip(skip)
        .map(|arg| match arg.known() {
            Some(text) if text.starts_with('@') => from_list(),
            _ => (*arg).clone(),
        })
        .collect();
    if members.is_empty() && !rest.is_empty() {
        members.push(Arg::Known("*".to_string()));
    }
    members
}
