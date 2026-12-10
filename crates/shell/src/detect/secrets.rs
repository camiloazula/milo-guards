//! The rule about reading a key or a credential: a program the guard knows
//! opens a file's contents, or a `<` redirect, and the file is a place core
//! marks `Secret` (or a disk, or what the kernel serves), the answers the
//! file guard gives a read of the same path.
//!
//! What a program opens is the operand table `effect` keeps (see
//! [`crate::effect::operands`]), with the programs that show or pass on what
//! they open but are not reads-only (`base64`, `cp`, `tar`, `awk`).
//! A file known only when the line runs is not judged: the answer for it is
//! `effect`'s `Unknown`.

use std::borrow::Cow;

use super::files::{remote, rsync_operands};
use super::{listed, sources_and_destination, Checker, COPY_VALUED};
use crate::brace::{braces, spelled_out};
use crate::effect::{operands as table, received};
use crate::powershell::Params;
use crate::unit::{has_flag, option_values, plain, Arg, Split, Unit};
use crate::{Rule, Shell};

impl Checker<'_> {
    /// A file a `<` redirect reads: `base64 < ~/.ssh/id_rsa`, `< file`.
    pub(super) fn redirected_read(&mut self, at: usize) {
        let split = self.split;
        if let Some(read) = split.reads.get(at) {
            let scope = Scope {
                shell: read.shell,
                dir: read.dir.as_deref(),
                hidden: read.hidden,
            };
            // In a `for` over words written out, with each word in place of
            // the variable: as a unit whose one argument is the target.
            let enclosing: Vec<_> = split
                .bindings
                .iter()
                .filter(|binding| binding.reads.contains(&at))
                .collect();
            // With the values the line gives the variables in the target.
            let held = crate::values::held(&split.values, std::slice::from_ref(&read.target));
            if held.lost {
                self.add(
                    Rule::Unknown,
                    "reads more values of variables than the guard reads".to_string(),
                    Some(&read.target),
                );
            }
            for group in held.groups {
                let held: Vec<&crate::unit::Binding> = group.iter().collect();
                let target = Unit::new(
                    read.shell,
                    Arg::Known(String::new()),
                    vec![read.target.clone()],
                    None,
                );
                for copy in table::substituted(&target, &held).unwrap_or_default() {
                    if let Some(each) = copy.args.first() {
                        self.secret_in(&scope, each, &read.target, Reach::default());
                    }
                }
            }
            if enclosing.is_empty() {
                self.secret_in(&scope, &read.target, &read.target, Reach::default());
                return;
            }
            let target = Unit::new(
                read.shell,
                Arg::Known(String::new()),
                vec![read.target.clone()],
                None,
            );
            match table::substituted(&target, &enclosing) {
                Some(copies) => {
                    for copy in &copies {
                        if let Some(each) = copy.args.first() {
                            self.secret_in(&scope, each, &read.target, Reach::default());
                        }
                    }
                }
                None => self.secret_in(&scope, &read.target, &read.target, Reach::default()),
            }
        }
    }

    /// A file PowerShell is given as the program: `. FILE` dot-sources it and
    /// `& FILE` runs it, so it reads what is in the file.
    pub(super) fn called(&mut self, unit: &Unit) {
        if unit.shell != Shell::PowerShell {
            return;
        }
        let scope = Scope {
            shell: unit.shell,
            dir: unit.dir.as_deref(),
            hidden: unit.hidden,
        };
        match &unit.program {
            Arg::Known(program) if program.contains(['/', '\\']) => {
                self.secret_in(&scope, &unit.program, &unit.program, Reach::default());
            }
            // A bare `$HOME\.ssh\id_rsa`, which the grammar cannot read into,
            // spelled out.
            Arg::Unknown(source) => {
                if let Some(path) = crate::powershell::bare_path(source, self.split) {
                    let spelled = Arg::Known(path);
                    self.secret_in(&scope, &spelled, &unit.program, Reach::default());
                }
            }
            _ => {}
        }
    }

    /// The files a unit's program opens to show or pass on, when one is a
    /// key or a credential. `at` is the unit's place in the split, to find
    /// the `for` loops around it.
    pub(super) fn secrets(&mut self, at: usize, unit: &Unit, key: &str) {
        // A bare `curl` or `wget` in PowerShell is `Invoke-WebRequest` in
        // Windows PowerShell and the program itself in pwsh, so it is read as
        // the program too, as what it sends is.
        let key = super::send::native_web(unit, key).unwrap_or(key);
        // Only the programs that open a file's contents are looked into: a
        // listing or a check of metadata (`ls`, `stat`, `test -f`) names a
        // file without reading it.
        if !opens(unit.shell, key) {
            return;
        }
        // A key below a folder only known when it runs is a key in the home
        // directory, which that folder may be: read besides the words as
        // they are, as a POSIX word is read by the name it ends in.
        // The words as they are say no more of a word read so, and would
        // name its key again by another spelling.
        let before = self.found.len();
        if unit.shell == Shell::Posix {
            if let Cow::Owned(homed) = self.homed_unit(unit) {
                self.read_named(at, &homed, key);
            }
        }
        if self.found.len() == before {
            self.read_named(at, unit, key);
        }
    }

    /// The files `unit` opens, with each word that names a file under a
    /// folder only known when it runs read by its name.
    fn read_named(&mut self, at: usize, unit: &Unit, key: &str) {
        // A file named under a folder only known when it runs is read by
        // its name (`cat "$x/.env"`).
        let named = super::named(unit);
        let unit: &Unit = &named;
        let split = self.split;
        // A `for` over words written out is read with each word in place of
        // its variable, as if the body were written out.
        let enclosing: Vec<_> = split
            .bindings
            .iter()
            .filter(|binding| binding.units.contains(&at))
            .collect();
        match table::substituted(unit, &enclosing) {
            Some(copies) => {
                for copy in &copies {
                    self.opened_by(copy, key);
                }
            }
            None => self.opened_by(unit, key),
        }
    }

    /// `arg` as the path in the home directory it may be, when it is a name
    /// below a folder only known when it runs and that path is a key or a
    /// credential (see [`crate::path::below_unknown_folder`]): the folder is
    /// any folder, the home directory or one that holds it or sits below it
    /// among them. What stands before the file in the word, an option's name
    /// and `=` and what curl puts before the name of a file in a value (see
    /// [`Via`]), stays. Nothing when the word names no file, as a value of a
    /// curl option that reads none does not.
    pub(super) fn homed(&self, arg: &Arg, shell: Shell, hidden: bool, via: Via) -> Option<Arg> {
        let (prefix, value) = before_file(arg, via, shell)?;
        // An option with its value attached (`-i$d/.ssh/id_rsa`) that is no
        // option of curl's is read as the program reads it, not as a file of
        // its own: the file it names is the option's, not an operand.
        if prefix.is_empty()
            && matches!(arg, Arg::Template { text, .. } | Arg::Unknown(text) if text.starts_with('-'))
        {
            return None;
        }
        let windows = shell != Shell::Posix || self.split.on_windows();
        let (homes, partly): (Vec<String>, Vec<String>) =
            crate::path::below_unknown_folder(&value, shell, windows)
                .into_iter()
                .partition(|home| !home.contains(crate::posix::OPAQUE));
        // A field whose file is a name only partly known, in a folder of the
        // home directory that holds keys (`f=@$X/.ssh/id_$U`), is a name in
        // that folder, as the read rule reads it (see [`Self::home_places`]):
        // the word is that path, with its name as written, which names a
        // file in that folder.
        if matches!(via, Via::Plain) {
            if let Some(home) = self.partly_homed(arg, &partly, shell, hidden) {
                return Some(Arg::Known(format!("{prefix}{home}")));
            }
        }
        let home = homes
            .iter()
            .find(|home| {
                let home = Arg::Known((*home).clone());
                self.resolver.secret(None, &home, shell, hidden).is_some()
            })
            .cloned()
            // Or one the system keeps, below the root of its disk or a folder
            // on the way to it: a POSIX word is read as that path, as the
            // name it ends in would otherwise be read from the folder the
            // line is in (`cat "$X"/etc/shadow`).
            .or_else(|| {
                homes
                    .iter()
                    .find_map(|home| self.resolver.system_secret_rooted(home, shell))
            })?;
        Some(Arg::Known(format!("{prefix}{home}")))
    }

    /// The first of `partly`, the paths in the home directory `arg` may be
    /// whose name is only partly known (see [`Self::homed`]), that is a name
    /// in a folder holding keys or credentials, with each expansion in it as
    /// `arg` spells it (`~/.ssh/id_$U`).
    fn partly_homed(
        &self,
        arg: &Arg,
        partly: &[String],
        shell: Shell,
        hidden: bool,
    ) -> Option<String> {
        let Arg::Template { text, source, .. } = arg else {
            return None;
        };
        partly.iter().find_map(|home| {
            let at = home.find(crate::posix::OPAQUE)?;
            let end = home[..at].rfind(['/', '\\'])?;
            let folder = Arg::Known(home[..=end].to_string());
            self.resolver.secret(None, &folder, shell, hidden)?;
            let (top, tail) = (home.get(..2)?, home.get(2..)?);
            let written = crate::effect::operands::as_written(tail, text, source);
            // A tail the word does not spell as it is (one `..` took a name
            // off) cannot be told apart from the word: it is not read.
            (written != source.as_ref()).then(|| format!("{top}{written}"))
        })
    }

    /// The paths in the home directory `arg` may be a name below (see
    /// [`Self::homed`]), a name only partly known in them read as the folder
    /// it is a name in, whatever the rest is.
    pub(super) fn home_places(arg: &Arg, shell: Shell, windows: bool) -> Vec<Arg> {
        crate::path::below_unknown_folder(arg, shell, windows)
            .into_iter()
            .filter_map(|home| match home.find(crate::posix::OPAQUE) {
                None => Some(Arg::Known(home)),
                Some(at) => home
                    .get(..at)
                    .and_then(|known| known.rfind(['/', '\\']).map(|end| &known[..=end]))
                    .map(|folder| Arg::Known(folder.to_string())),
            })
            .collect()
    }

    /// `unit` with each word that is a key below a folder only known when it
    /// runs as the path in the home directory it may be (see [`Self::homed`]).
    pub(super) fn homed_unit<'u>(&self, unit: &'u Unit) -> Cow<'u, Unit> {
        let curl = unit.key().as_deref() == Some("curl");
        let homes: Vec<Option<Arg>> = unit
            .args
            .iter()
            .enumerate()
            .map(|(at, arg)| {
                // The value of curl's `--variable` is `name@file`, given as
                // the next word or after `=`: the name stays, as the file it
                // reads is read from the value.
                let after = at
                    .checked_sub(1)
                    .and_then(|before| unit.args.get(before))
                    .and_then(Arg::known)
                    .is_some_and(is_variable_option);
                let joined = matches!(arg, Arg::Template { text, .. } | Arg::Unknown(text)
                    if text.split_once('=').is_some_and(|(option, _)| is_variable_option(option)));
                let via = match (curl, after, joined) {
                    (true, true, _) => Via::Curl(Some('u')),
                    (true, false, true) => Via::Curl(None),
                    _ => Via::Read,
                };
                self.homed(arg, unit.shell, unit.hidden, via)
            })
            .collect();
        if homes.iter().all(Option::is_none) {
            return Cow::Borrowed(unit);
        }
        let args = unit
            .args
            .iter()
            .zip(homes)
            .map(|(arg, home)| home.unwrap_or_else(|| arg.clone()))
            .collect();
        Cow::Owned(Unit {
            args,
            ..Unit::clone(unit)
        })
    }

    fn opened_by(&mut self, unit: &Unit, key: &str) {
        // As the program receives them (PowerShell takes quotes off a word,
        // a POSIX shell spells a brace list out into more words).
        let unit = received(unit);
        let spelled;
        let unit: &Unit = match spelled_args(&unit, self.split, self.resolver.wild_links()) {
            Some(args) => {
                spelled = Unit {
                    args,
                    ..Unit::clone(&unit)
                };
                &spelled
            }
            None => &unit,
        };
        let places = opened(unit, key);
        let scope = Scope {
            shell: unit.shell,
            dir: unit.dir.as_deref(),
            hidden: unit.hidden,
        };
        // `find -exec` runs the program for each file it finds, so a place
        // it names stands for what is under it.
        let found = unit.wrappers.iter().any(|wrapper| wrapper == "find");
        let own = Reach {
            recursive: found || recursive(unit, key),
            found,
            follows: crate::effect::follows_links(unit, key),
        };
        for place in places {
            match place.as_ref() {
                Arg::Input => {
                    let (handed, down) = self.handed(unit);
                    let reach = Reach {
                        recursive: own.recursive || down.is_some(),
                        found: found || down == Some(true),
                        follows: own.follows,
                    };
                    for each in handed {
                        self.secret_in(&scope, &each, &place, reach);
                    }
                }
                other => self.secret_in(&scope, other, other, own),
            }
        }
    }

    /// Judge one place a read lands on, and add the finding. `written` is
    /// the argument it came from (what a pipeline handed on is not one).
    fn secret_in(&mut self, scope: &Scope<'_>, arg: &Arg, written: &Arg, reach: Reach) {
        // A value inside the word may be empty when it runs, as a variable
        // the shell has not set is: the word is also the path without it
        // (`~/.ssh$Y/id_rsa` is `~/.ssh/id_rsa`).
        if let Some(emptied) = crate::path::emptied(arg, scope.shell) {
            let before = self.found.len();
            self.secret_in(scope, &emptied, written, reach);
            if self.found.len() > before {
                return;
            }
        }
        // A key below a folder only known when it runs is a key in the home
        // directory, which that folder may be.
        // A word that starts as an option is read as the program reads its
        // options, as in `Self::homed` (`cat -$X/.ssh/id_rsa`).
        let windows = scope.shell != Shell::Posix || self.split.on_windows();
        // A share of a server only known when it runs may be this machine's
        // disk, and a folder only known when it runs below it is that
        // drive's (`\\%X%\C$\%Y%\.ssh\id_rsa` is `C:\%Y%\.ssh\id_rsa`).
        if windows {
            if let Some(drive @ Arg::Unknown(_)) =
                crate::path::share_on_unknown_server(arg, scope.shell)
            {
                let before = self.found.len();
                self.secret_in(scope, &drive, written, reach);
                if self.found.len() > before {
                    return;
                }
            }
        }
        let option = matches!(arg, Arg::Template { text, .. } if text.starts_with('-'));
        let homes = if option {
            Vec::new()
        } else {
            Self::home_places(arg, scope.shell, windows)
        };
        for home in homes {
            if let Some(words) = self.resolver.secret(None, &home, scope.shell, scope.hidden) {
                self.add(Rule::ReadSecret, format!("reads {words}"), Some(written));
                return;
            }
            // Or one the system keeps, below the root of its disk or a folder
            // on the way to it (`$env:FOO\System32\config\SAM`).
            let system = home.known().and_then(|home| {
                self.resolver
                    .system_secret_below_unknown_folder(home, scope.shell)
            });
            if let Some(words) = system {
                self.add(Rule::ReadSecret, format!("reads {words}"), Some(written));
                return;
            }
        }
        let name = super::named_in_unknown_folder(arg);
        let arg = name.as_ref().unwrap_or(arg);
        // Most words are one path as written.
        let spelled;
        let each: &[Arg] = if one_path(arg, scope.shell) {
            std::slice::from_ref(arg)
        } else {
            spelled = {
                let mut spelled = candidates(arg, scope.shell, self.split);
                // A link the caller named may be named with braces, and a
                // quoted word is that name.
                if self.resolver.wild_links()
                    && arg.known().is_some_and(|text| text.contains('{'))
                    && !spelled.contains(arg)
                {
                    spelled.push(arg.clone());
                }
                spelled
            };
            &spelled
        };
        for candidate in each {
            let words = self
                .resolver
                .secret(scope.dir, candidate, scope.shell, scope.hidden);
            if let Some(words) = words {
                self.add(Rule::ReadSecret, format!("reads {words}"), Some(written));
                return;
            }
            // Through more links than any system follows, a link the caller
            // could not read, or past the work a line may spend: the read is
            // of a place the line does not show.
            if self.resolver.lost(scope.dir, candidate, scope.shell) {
                self.add(
                    Rule::Unknown,
                    "reads a path only known when it runs".to_string(),
                    Some(written),
                );
                return;
            }
            // A folder read all the way down holds what is in it: the home
            // directory, a folder holding it, the root of the disk.
            if reach.recursive {
                let parent = match (candidate, reach.found) {
                    (Arg::Known(text), true) => Arg::Known(format!("{text}/..")),
                    _ => candidate.clone(),
                };
                let holds = [candidate, &parent].into_iter().find_map(|folder| {
                    self.resolver.holder(
                        scope.dir,
                        folder,
                        scope.shell,
                        scope.hidden,
                        reach.follows,
                    )
                });
                if let Some(words) = holds {
                    self.add(
                        Rule::ReadSecret,
                        format!("reads {words}, and the keys in it"),
                        Some(written),
                    );
                    return;
                }
            }
        }
        // A name that only partly is known, below a folder that holds keys,
        // is a name in the folder it starts in, whatever the rest is.
        if let Some(folder) = partial_folder(arg, scope.shell).filter(|_| !reach.recursive) {
            if let Some(words) = self
                .resolver
                .secret(scope.dir, &folder, scope.shell, scope.hidden)
            {
                self.add(Rule::ReadSecret, format!("reads {words}"), Some(written));
            }
        }
    }

    /// What the stage before `unit` hands it: the places a listing found,
    /// through any stage that only selects or orders them, and whether the
    /// listing went all the way down (`Some(true)`: the places are entries
    /// of the folders it searched, as `find` lists them). Nothing when the stage is not one of
    /// those (a pipeline of text is not a list of paths).
    fn handed(&self, unit: &Unit) -> (Vec<Arg>, Option<bool>) {
        let mut at = unit.stage;
        while let Some(stage) = at.filter(|stage| stage.index > 0) {
            let Some(producer) = self
                .producers
                .get(&(stage.pipeline, stage.index - 1))
                .and_then(|&index| self.split.units.get(index))
            else {
                return (Vec::new(), None);
            };
            if let Some(found) = lister(producer) {
                return (found, lists_down(producer));
            }
            if !table::passes(producer) {
                return (Vec::new(), None);
            }
            at = producer.stage;
        }
        (Vec::new(), None)
    }
}

/// Where a read is made from.
struct Scope<'a> {
    shell: Shell,
    dir: Option<&'a Arg>,
    hidden: bool,
}

/// How far down a place reaches: a program that goes through every folder
/// below the one it is given, and what `find` found (`found`: the place is
/// one of the files it walked to, so the folder it started from is
/// the place's parent).
#[derive(Clone, Copy, Default)]
struct Reach {
    recursive: bool,
    found: bool,
    /// Whether the program opens what it finds through the links it meets
    /// (`grep -R`, `find -L`, `cp -rL`): then a folder holds what the links
    /// below it land on.
    follows: bool,
}

/// Whether the program reads every folder below the ones it is given:
/// `grep -r`, `rg`, `cp -r`, `rsync -a`, `tar`, `zip -r`, `diff -r`; in cmd
/// `findstr /s`, `xcopy /s`, `robocopy /s`; in PowerShell `Copy-Item
/// -Recurse`.
fn recursive(unit: &Unit, key: &str) -> bool {
    let args = unit.args.as_slice();
    match (unit.shell, key) {
        (Shell::Posix, "rg" | "tar") => true,
        (Shell::Posix, "grep" | "egrep" | "fgrep") => {
            has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None)
                || has_flag(args, None, Some("dereference-recursive"))
        }
        (Shell::Posix, "cp" | "rsync") => {
            has_flag(args, Some('r'), Some("recursive"))
                || has_flag(args, Some('R'), None)
                || has_flag(args, Some('a'), Some("archive"))
        }
        (Shell::Posix, "diff" | "zip") => has_flag(args, Some('r'), Some("recursive")),
        (Shell::PowerShell, "copy-item") => Params::read(args)
            .named
            .iter()
            .any(|(name, _)| "recurse".starts_with(name.as_str())),
        (Shell::PowerShell | Shell::Cmd, "tar") => true,
        // `findstr` takes `-` for `/`, and runs its switches together.
        (Shell::PowerShell | Shell::Cmd, "findstr") => findstr_recursive(args),
        (Shell::PowerShell | Shell::Cmd, "xcopy" | "robocopy") => ["s", "e", "mir"]
            .iter()
            .any(|switch| crate::unit::has_switch(args, switch)),
        _ => false,
    }
}

/// Whether a `findstr` argument is the switch `s`, which searches every
/// folder below, alone or run on to others (`/sI`, `-s`, `/s/b`), with `/` or
/// `-`.
fn findstr_recursive(args: &[Arg]) -> bool {
    args.iter().filter_map(Arg::known).any(|text| {
        text.strip_prefix(['/', '-']).is_some_and(|body| {
            body.split(':')
                .next()
                .is_some_and(|names| names.to_ascii_lowercase().contains('s'))
        })
    })
}

/// Whether a listing goes through every folder below the places it is given:
/// `Some(true)` when what it hands on is entries of those folders, as `find`
/// does (the folder it started from is the place's parent), `Some(false)`
/// when it hands on the folders themselves; `None` when it lists one level.
fn lists_down(unit: &Unit) -> Option<bool> {
    let args = unit.args.as_slice();
    let down = match (unit.shell, unit.key().as_deref()) {
        (Shell::Posix, Some("find")) => return Some(true),
        (Shell::Posix, Some("fd")) => true,
        (Shell::Posix, Some("ls")) => has_flag(args, Some('R'), Some("recursive")),
        (Shell::PowerShell, Some("get-childitem")) => Params::read(args)
            .named
            .iter()
            .any(|(name, _)| "recurse".starts_with(name.as_str())),
        (Shell::Cmd, Some("dir")) => crate::unit::has_switch(args, "s"),
        _ => false,
    };
    down.then_some(false)
}

/// Whether the program opens the contents of the files it is given, for the
/// rule to look at them. The list is what the guard knows: a program named
/// here and not in `effect`'s table is not reads-only, but it shows or passes
/// on what it opens.
fn opens(shell: Shell, key: &str) -> bool {
    match shell {
        Shell::Posix => matches!(
            key,
            "cat"
                | "head"
                | "tail"
                | "wc"
                | "grep"
                | "egrep"
                | "fgrep"
                | "rg"
                | "diff"
                | "sort"
                | "less"
                | "git"
                | "source"
                | "."
                | "dd"
                | "cp"
                | "install"
                | "rsync"
                | "openssl"
                | "tac"
                | "rev"
                | "more"
                | "most"
                | "comm"
                | "nl"
                | "fold"
                | "paste"
                | "cut"
                | "expand"
                | "unexpand"
                | "uniq"
                | "cmp"
                | "od"
                | "xxd"
                | "hexdump"
                | "hd"
                | "strings"
                | "base64"
                | "base32"
                | "basenc"
                | "bat"
                | "batcat"
                | "awk"
                | "gawk"
                | "mawk"
                | "nawk"
                | "sed"
                | "gsed"
                | "tar"
                | "gzip"
                | "gunzip"
                | "zcat"
                | "gzcat"
                | "bzip2"
                | "bunzip2"
                | "bzcat"
                | "xz"
                | "unxz"
                | "xzcat"
                | "zstd"
                | "unzstd"
                | "zstdcat"
                | "lz4"
                | "brotli"
                | "zip"
                | "gpg"
                | "gpg2"
                | "7z"
                | "7za"
                | "7zz"
                | "curl"
                | "wget"
                | "aria2c"
                | "docker"
                | "podman"
                | "nerdctl"
                | "split"
                | "csplit"
        ),
        Shell::PowerShell => matches!(
            key,
            "get-content"
                | "cat"
                | "gc"
                | "type"
                | "select-string"
                | "sls"
                | "import-clixml"
                | "import-csv"
                | "compress-archive"
                | "copy-item"
                | "more"
                | "findstr"
                | "certutil"
                | "tar"
                | "xcopy"
                | "robocopy"
                | "git"
                | "curl"
                | "wget"
        ),
        Shell::Cmd => matches!(
            key,
            "type"
                | "more"
                | "sort"
                | "findstr"
                | "find"
                | "fc"
                | "comp"
                | "copy"
                | "xcopy"
                | "robocopy"
                | "certutil"
                | "tar"
                | "git"
                | "curl"
                | "wget"
        ),
    }
}

/// The places the program opens, as the operand table says (see [`opens`]).
fn opened<'u>(unit: &'u Unit, key: &str) -> Vec<Cow<'u, Arg>> {
    let args = unit.args.as_slice();
    match unit.shell {
        Shell::Posix => posix(unit, key, args),
        Shell::PowerShell => powershell(unit, key, args),
        Shell::Cmd => cmd(unit, key, args),
    }
}

fn posix<'u>(unit: &'u Unit, key: &str, args: &'u [Arg]) -> Vec<Cow<'u, Arg>> {
    let borrowed = |args: Vec<&'u Arg>| args.into_iter().map(Cow::Borrowed).collect();
    match key {
        // What a search shows of a file; `rg --files` lists names only.
        "rg" if has_flag(args, None, Some("files")) => Vec::new(),
        "cat" | "head" | "tail" | "wc" | "grep" | "egrep" | "fgrep" | "rg" | "diff" | "sort"
        | "less" => {
            let mut places = table::path_places(unit, key);
            // The file `sort --files0-from` reads the names of its files from.
            if key == "sort" {
                places.extend(
                    option_values(args, "", &["files0-from"], "ktST")
                        .into_iter()
                        .filter(|file| file.known() != Some("-"))
                        .map(Cow::Owned),
                );
            }
            // A search that goes down into folders and is given none is of
            // the working directory, unless a pipeline gives it its text.
            if places.is_empty() && recursive(unit, key) && !from_pipe(unit) {
                places.push(Cow::Owned(Arg::Known(".".to_string())));
            }
            places
        }
        // A work tree's files, and what an option or `--no-index` names;
        // the folder `-C` names is only looked in.
        "git" => {
            let mut places = table::git_reads(args);
            places.extend(git_objects(args));
            places
        }
        // `source FILE` runs what the file holds.
        "source" | "." => crate::launch::sourced(args),
        "dd" => args
            .iter()
            .filter_map(|arg| arg.known()?.strip_prefix("if="))
            .map(|file| Cow::Owned(Arg::Known(file.to_string())))
            .collect(),
        // The sources of a copy are read whatever the destination is.
        "cp" | "install" => borrowed(sources_and_destination(args, &COPY_VALUED, unit.shell).0),
        "rsync" => {
            let operands = rsync_operands(args);
            match operands.split_last() {
                Some((_, sources)) if !sources.is_empty() => {
                    borrowed(sources.iter().copied().filter(|arg| !remote(arg)).collect())
                }
                _ => Vec::new(),
            }
        }
        "openssl" => table::openssl_paths(args),
        "curl" | "wget" => fetched(unit.shell, key, args),
        // `docker cp FILE CONTAINER:PATH` reads the file to put in the
        // container.
        "docker" | "podman" | "nerdctl" => super::elsewhere::container_copy(key, args)
            .0
            .into_iter()
            .map(Cow::Owned)
            .collect(),
        // aria2c reads the files it takes options and addresses from
        // (`-i`, `--conf-path`), its cookies, `netrc`, keys and certificates.
        "aria2c" => super::transfers::aria2c_read_files(args)
            .into_iter()
            .map(Cow::Owned)
            .collect(),
        // `split` and `csplit` read the file they cut into pieces.
        "split" | "csplit" => crate::launch::split_input(key, args)
            .map(Cow::Owned)
            .into_iter()
            .collect(),
        // The files a script reads with `r` and `R`, besides the ones it is
        // given to edit.
        "sed" | "gsed" => {
            let mut places = table::extra_paths(unit, key).unwrap_or_default();
            places.extend(crate::sed::read(args).reads.into_iter().map(Cow::Owned));
            places
        }
        _ => table::extra_paths(unit, key).unwrap_or_default(),
    }
}

/// The files `curl` and `wget` read, in every shell: `curl file:///etc/shadow`
/// reads the file it names, `-K` the file it takes its options from, `-b` the
/// file it takes cookies from and `--netrc-file` the logins it sends; wget
/// reads its options from `--config`, the addresses it fetches from `-i`
/// (`--input-file`), and the cookies, key and certificate it is given.
fn fetched<'u>(shell: Shell, key: &str, args: &'u [Arg]) -> Vec<Cow<'u, Arg>> {
    let urls = args
        .iter()
        .filter(|_| key == "curl")
        .filter_map(|arg| file_url(arg.known()?, shell))
        .map(Arg::Known);
    urls.chain(config_files(key, args))
        .chain(credential_files(key, args))
        .map(Cow::Owned)
        .collect()
}

/// The files `curl` and `wget` take their options or addresses from:
/// curl's `-K` (`--config`) and the files of its `--variable name@file`,
/// wget's `--config` and `-i` (`--input-file`), as a word of their own,
/// after `=`, attached or at the end of a cluster of flags (`-sK f`,
/// `-qi f`); `-` is the input.
pub(super) fn config_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    let mut files = option_files(key, args);
    if key == "curl" {
        files.extend(curl_variable_files(args));
    } else {
        let args = &super::transfers::expanded(key, args);
        files.extend(option_values(
            args,
            "i",
            &["input-file"],
            super::send::WGET_VALUES,
        ));
    }
    files.retain(|file| file.known() != Some("-"));
    files
}

/// The long options of wget (and of wget2) that name a file of cookies, a
/// private key or a certificate it presents, as aria2c's do. The type of a key
/// or a certificate (`--private-key-type`) is no file, and the authorities it
/// trusts are no secret.
const WGET_CREDENTIALS: [&str; 3] = ["load-cookies", "private-key", "certificate"];

/// The files `curl` and `wget` read cookies, saved logins, a key or a
/// certificate from: curl's `-b` (`--cookie`), a file only when its value has
/// no `=` (with one it is the cookies themselves), and `--netrc-file`, the
/// file of logins it sends to the host that matches the address; wget's
/// `--load-cookies`, `--private-key` and `--certificate`. Each value is read as
/// the option's is: after `=`, attached, or at the end of a cluster of flags.
pub(super) fn credential_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    let args = &super::transfers::expanded(key, args);
    if key == "curl" {
        let mut files = option_values(args, "b", &["cookie"], super::send::CURL_VALUES);
        files.retain(|value| value.known().is_none_or(|text| !text.contains('=')));
        files.extend(option_values(
            args,
            "",
            &["netrc-file"],
            super::send::CURL_VALUES,
        ));
        files
    } else {
        option_values(args, "", &WGET_CREDENTIALS, super::send::WGET_VALUES)
    }
}

/// The files `curl` and `wget` take options from that the line does not
/// show: curl's `-K` (`--config`), wget's `--config`.
pub(super) fn option_files(key: &str, args: &[Arg]) -> Vec<Arg> {
    let mut files = if key == "curl" {
        // curl's `--expand-config` is `--config`, its value as it is where it
        // runs.
        let args = &super::transfers::expanded(key, args);
        option_values(args, "K", &["config"], super::send::CURL_VALUES)
    } else {
        // wget's `--conf` is `--config`, and a value attached to its option
        // is read as a word of its own.
        let args = &super::transfers::expanded(key, args);
        option_values(args, "", &["config"], super::send::WGET_VALUES)
    };
    files.retain(|file| file.known() != Some("-"));
    files
}

/// The files curl's `--variable name@file` reads into a variable, `-` the
/// input. A value (`name=text`) with an `@` in its text is no file. The value
/// of a `--variable` or `--expand-variable` that is only known when it runs
/// (`"$X"`, `k@"$F"`, or one that holds `{{`, which is expanded where the
/// line runs) is read as it is written: a name that holds an expansion may be
/// any `name@file`, so any file, and a file that holds one is a file only
/// known when it runs.
pub(super) fn curl_variable_files(args: &[Arg]) -> Vec<Arg> {
    let args = &super::transfers::expanded("curl", args);
    option_values(args, "", &["variable"], super::send::CURL_VALUES)
        .into_iter()
        .filter_map(|value| match &value {
            Arg::Unknown(_) | Arg::Template { .. } => {
                let (text, template) = match &value {
                    Arg::Template { text, .. } => (text.as_str(), true),
                    other => {
                        let text = other.text();
                        let text = text
                            .strip_prefix('"')
                            .and_then(|inner| inner.strip_suffix('"'))
                            .filter(|inner| !inner.contains('"'))
                            .unwrap_or(text);
                        (text, false)
                    }
                };
                // A file that holds a variable the guard cannot name is the
                // template it is, its target the word as written.
                match (expanded_variable_file(text, template)?, &value) {
                    (Arg::Unknown(file), Arg::Template { source, .. }) => {
                        let written = crate::effect::operands::as_written(&file, text, source);
                        Some(Arg::Template {
                            text: file,
                            source: written.into(),
                            runs: false,
                        })
                    }
                    (file, _) => Some(file),
                }
            }
            _ => {
                let text = value.known()?;
                let (name, file) = text.split_once('@')?;
                // A name of its own before the `@`: `%NAME` imports one, and
                // `name=text` sets one.
                (!name.contains('=') && !file.is_empty()).then(|| Arg::Known(file.to_string()))
            }
        })
        .collect()
}

/// The file a `--variable` value only known when it runs reads, as it is
/// written: any file when the name before the first `=` or `@` holds an
/// expansion (what it expands to may be `name@file`), else the part after an
/// `@`, which holds one or is written out (`k@build.log`, when the value is
/// a `template` the guard read: any other is not known past its text).
/// `%NAME` imports a variable of the environment.
fn expanded_variable_file(text: &str, template: bool) -> Option<Arg> {
    if text.starts_with('%') {
        return None;
    }
    let separator = text.find(['@', '=']);
    let name = &text[..separator.unwrap_or(text.len())];
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Some(Arg::Unknown(text.to_string()));
    }
    let file = text[separator?..].strip_prefix('@')?;
    if file.is_empty() {
        return None;
    }
    Some(
        if !template || file.contains(['$', '`', '%', '!', '(', '"', '\'', '{']) {
            Arg::Unknown(file.to_string())
        } else {
            Arg::Known(file.to_string())
        },
    )
}

/// The files of the repository's history git shows by their path: `show`,
/// `cat-file` and `grep`'s `REV:path` (`HEAD:.env`, `:.env` for the index),
/// read from the working directory as git reads a `./` path, and the file
/// `blame` names. A secret there is in the history as it is in the work
/// tree.
fn git_objects(args: &[Arg]) -> Vec<Cow<'_, Arg>> {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.known() {
            Some("-C" | "-c") => at += 2,
            Some(text) if text.starts_with('-') => at += 1,
            _ => break,
        }
    }
    let Some(subcommand) = args.get(at).and_then(Arg::known) else {
        return Vec::new();
    };
    let rest = args.get(at + 1..).unwrap_or_default();
    let mut words = rest
        .iter()
        .filter_map(Arg::known)
        .filter(|text| !text.starts_with('-'));
    match subcommand {
        "show" | "cat-file" | "grep" => words
            .filter(|text| !text.contains("://"))
            .filter_map(|text| text.split_once(':'))
            .map(|(_, path)| path.strip_prefix("./").unwrap_or(path))
            .filter(|path| !path.is_empty())
            .map(|path| Cow::Owned(Arg::Known(path.to_string())))
            .collect(),
        "blame" | "annotate" => words
            .next_back()
            .map(|path| Cow::Owned(Arg::Known(path.to_string())))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

fn powershell<'u>(unit: &'u Unit, key: &str, args: &'u [Arg]) -> Vec<Cow<'u, Arg>> {
    if key == "git" {
        let mut places = table::git_reads(args);
        places.extend(git_objects(args));
        return places;
    }
    if matches!(key, "curl" | "wget") {
        return fetched(unit.shell, key, args);
    }
    if key == "copy-item" {
        let params = Params::read(args);
        let mut operands = params.values(&["path", "literalpath"]);
        operands.extend(params.positional.iter().copied());
        // `-Path` is position 0 and `-Destination` position 1, so with no
        // `-Destination` the last operand is the destination.
        if params.values(&["destination"]).is_empty() && operands.len() > 1 {
            operands.pop();
        }
        if operands.is_empty() && from_pipe(unit) {
            return vec![Cow::Owned(Arg::Input)];
        }
        return operands.into_iter().map(Cow::Borrowed).collect();
    }
    let places = table::path_places(unit, key);
    // A cmdlet given no path of its own opens what the pipeline hands it.
    if places.is_empty() && table::binds_pipeline(key) && from_pipe(unit) {
        return vec![Cow::Owned(Arg::Input)];
    }
    places
}

fn cmd<'u>(unit: &'u Unit, key: &str, args: &'u [Arg]) -> Vec<Cow<'u, Arg>> {
    match key {
        "git" => table::git_reads(args),
        // `curl.exe` and `wget.exe` are the programs themselves.
        "curl" | "wget" => fetched(unit.shell, key, args),
        // `copy a+b dest`, and `copy a dest`: every operand but the last is
        // read; one alone is copied to the working directory.
        "copy" | "xcopy" => {
            let operands = split_operands(&plain(args));
            let sources = match operands.split_last() {
                Some((_, sources)) if !sources.is_empty() => sources,
                _ => operands.as_slice(),
            };
            sources.to_vec()
        }
        // The folder it copies from comes first.
        "robocopy" => plain(args).into_iter().take(1).map(Cow::Borrowed).collect(),
        // What `find` searches for comes first.
        "find" => args
            .iter()
            .skip_while(|arg| arg.known().is_some_and(|t| t.starts_with('/')))
            .skip(1)
            .map(Cow::Borrowed)
            .collect(),
        // A hash shows nothing of what it hashes.
        "certutil"
            if args.iter().filter_map(Arg::known).any(|text| {
                matches!(
                    text.to_ascii_lowercase().as_str(),
                    "-hashfile" | "/hashfile"
                )
            }) =>
        {
            Vec::new()
        }
        // `findstr` takes switches of its own, which the table reads.
        "findstr" => table::path_places(unit, key),
        // Any other word may be a path: `type /dev/sda` is not a switch, and a
        // switch (`/s`) is no place a secret is at.
        _ => args.iter().map(Cow::Borrowed).collect(),
    }
}

/// The path a `file:` URL names, for a program that opens it:
/// `file:///etc/shadow`, `file://localhost/etc/shadow` and `file:/etc/shadow`
/// are `/etc/shadow`. A word may be the URL or hold it after an `=`
/// (`--url=file://...`). `$HOME` in it is already `~` (`file://$HOME/.ssh/x`),
/// which is the home directory as in a plain path. In PowerShell and cmd a
/// drive stands after the slashes (`file:///C:/Users/me`), and the path is
/// the drive's (`C:/Users/me`).
fn file_url(text: &str, shell: Shell) -> Option<String> {
    let value = text.split_once('=').map(|(_, value)| value);
    [Some(text), value].into_iter().flatten().find_map(|url| {
        let rest = url
            .get(..5)
            .filter(|scheme| scheme.eq_ignore_ascii_case("file:"))
            .map(|_| &url[5..])?;
        let rest = rest.strip_prefix("//").unwrap_or(rest);
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        let drive = match path.as_bytes() {
            [b'/', letter, b':', ..] => letter.is_ascii_alphabetic(),
            _ => false,
        };
        if drive && shell != Shell::Posix {
            return Some(path[1..].to_string());
        }
        path.starts_with(['/', '~']).then(|| path.to_string())
    })
}

/// cmd's `copy` ends an operand at `,`, `;` and `=`, and joins files with `+`.
fn split_operands<'a>(args: &[&'a Arg]) -> Vec<Cow<'a, Arg>> {
    args.iter()
        .flat_map(|arg| match arg {
            // A word cmd does not split is the argument itself.
            Arg::Known(text) if !text.is_empty() && !text.contains([',', ';', '=', '+']) => {
                vec![Cow::Borrowed(*arg)]
            }
            Arg::Known(text) => text
                .split([',', ';', '=', '+'])
                .filter(|part| !part.is_empty())
                .map(|part| Cow::Owned(Arg::Known(part.to_string())))
                .collect::<Vec<_>>(),
            other => vec![Cow::Borrowed(*other)],
        })
        .collect()
}

/// Whether a PowerShell cmdlet given no path works on its pipeline input.
fn from_pipe(unit: &Unit) -> bool {
    unit.stage.is_some_and(|stage| stage.index > 0)
}

/// What a listing hands on, as places: `ls ~/.ssh`, `find ~/.ssh`, `fd`,
/// `git ls-files`, `Get-ChildItem`.
fn lister(unit: &Unit) -> Option<Vec<Arg>> {
    if let Some(found) = listed(unit) {
        return Some(found);
    }
    let key = unit.key()?;
    let places = match key.as_str() {
        // What a line writes out as words is a list of paths when a reader
        // is handed it (`echo ~/.ssh/id_rsa | xargs cat`); a word the guard
        // cannot place is no finding.
        "echo" if unit.shell == Shell::Posix => {
            let words = unit.args.iter().skip_while(|arg| {
                arg.known().is_some_and(|text| {
                    text.len() > 1
                        && text.starts_with('-')
                        && text[1..].chars().all(|c| matches!(c, 'n' | 'e' | 'E'))
                })
            });
            return Some(words.cloned().collect());
        }
        "printf" if unit.shell == Shell::Posix => {
            return Some(unit.args.iter().skip(1).cloned().collect());
        }
        "write-output" | "echo" if unit.shell == Shell::PowerShell => {
            let params = Params::read(&unit.args);
            return Some(params.positional.into_iter().cloned().collect());
        }
        "fd" if unit.shell == Shell::Posix => table::path_places(unit, "fd"),
        "git" if table::lists(unit) => table::git_reads(&unit.args),
        _ => return None,
    };
    let mut found: Vec<Arg> = places.into_iter().map(Cow::into_owned).collect();
    if found.is_empty() {
        found.push(Arg::Known(".".to_string()));
    }
    Some(found)
}

/// Whether a word is the one path it is written as: no brace list, no `~name`,
/// no partly known value.
fn one_path(arg: &Arg, shell: Shell) -> bool {
    shell != Shell::Posix
        || matches!(arg, Arg::Known(text)
            if !text.contains('{')
                && (!text.starts_with('~') || text == "~" || text.starts_with("~/")))
}

/// The paths an argument can be, for the places to be judged: itself; a brace
/// list in a POSIX shell (`~/.ssh/{id_rsa,x}`) spelled out; another user's
/// home directory (`~alice/.ssh/id_rsa`) wherever a system keeps one; or the
/// folder a word is under when it only ends in something known when the line
/// runs (`~/.ssh/$f`), which lands in that folder whatever `$f` is.
fn candidates(arg: &Arg, shell: Shell, split: &Split) -> Vec<Arg> {
    if shell != Shell::Posix {
        return vec![arg.clone()];
    }
    let listed: Vec<Arg> = match arg {
        Arg::Unknown(source) if source.contains(['{', '\'']) => {
            braces(source, split).unwrap_or_default()
        }
        Arg::Known(text) if text.contains('{') => words(text).unwrap_or_else(|| vec![arg.clone()]),
        Arg::Template { text, .. } => {
            let known = text
                .find(crate::posix::OPAQUE)
                .map_or(text.as_str(), |at| &text[..at]);
            if known.ends_with('/') {
                vec![Arg::Known(known.to_string())]
            } else {
                Vec::new()
            }
        }
        other => vec![other.clone()],
    };
    listed.into_iter().flat_map(homes).collect()
}

/// The folder a word is a name in when the name is only partly known when
/// the line runs: what is written up to the last separator before the part
/// that is not. `None` for any other word, and for one whose
/// name is wholly unknown, which [`candidates`] reads.
fn partial_folder(arg: &Arg, shell: Shell) -> Option<Arg> {
    let Arg::Template { text, .. } = arg else {
        return None;
    };
    if shell != Shell::Posix {
        return None;
    }
    let known = text.find(crate::posix::OPAQUE).map(|at| &text[..at])?;
    if known.ends_with('/') {
        return None;
    }
    known
        .rfind('/')
        .map(|at| Arg::Known(known[..=at].to_string()))
}

/// The arguments of a unit in a POSIX shell with each brace list spelled out
/// into the words it makes, which is what the program is given (`cp
/// ~/.ssh/id_rsa{,.bak} /tmp` has three operands, not two); `None` when none
/// has one.
fn spelled_args(unit: &Unit, split: &Split, literal: bool) -> Option<Vec<Arg>> {
    let braced = |arg: &Arg| match arg {
        Arg::Known(text) => text.contains('{'),
        Arg::Unknown(source) => source.contains(['{', '\'']),
        Arg::Template { .. } | Arg::Input | Arg::Null => false,
    };
    if unit.shell != Shell::Posix || !unit.args.iter().any(braced) {
        return None;
    }
    let mut changed = false;
    let mut args = Vec::with_capacity(unit.args.len());
    for arg in &unit.args {
        let list = match arg {
            Arg::Unknown(source) => braces(source, split),
            Arg::Known(text) => words(text),
            Arg::Template { .. } | Arg::Input | Arg::Null => None,
        };
        // A list that makes no word is read as the word it is written as.
        match list.filter(|list| !list.is_empty()) {
            Some(list) => {
                changed = true;
                // With a link named, a word with braces is also the name it
                // spells: a link may be named so, and a quoted word is that
                // name.
                if literal && matches!(arg, Arg::Known(_)) && !list.contains(arg) {
                    args.push(arg.clone());
                }
                args.extend(list);
            }
            None => args.push(arg.clone()),
        }
    }
    changed.then_some(args)
}

/// The words a POSIX word stands for when the shell spells a brace list in
/// it out (`~/.ssh/id_rsa{,.pub}` is `~/.ssh/id_rsa` and
/// `~/.ssh/id_rsa.pub`), as the read rule reads them: for a sender handed
/// one. `None` for a word with none, and for a list too big to spell out.
pub(super) fn brace_words(arg: &Arg, split: &Split) -> Option<Vec<Arg>> {
    let list = match arg {
        Arg::Known(text) if text.contains('{') => words(text),
        Arg::Unknown(source) if source.contains(['{', '\'']) => braces(source, split),
        _ => None,
    }?;
    (!list.is_empty() && list.as_slice() != std::slice::from_ref(arg)).then_some(list)
}

/// The words a brace list in `text`, a word whose quotes are off, stands for:
/// a brace in it is read as a bare one, as the shell reads `{a,b}`.
fn words(text: &str) -> Option<Vec<Arg>> {
    let chars: Vec<(char, bool)> = text.chars().map(|c| (c, true)).collect();
    spelled_out(&chars).map(|found| found.into_iter().map(Arg::Known).collect())
}

/// `~alice/.ssh/id_rsa` as the paths it can be (see
/// [`crate::path::user_homes`]), and `~-/.ssh/id_rsa`, a folder only known
/// when it runs, as the home directory it may be (see
/// [`crate::path::stack_home`]). Any other word is itself.
fn homes(arg: Arg) -> Vec<Arg> {
    let Arg::Known(text) = &arg else {
        return vec![arg];
    };
    let mut found: Vec<Arg> = crate::path::stack_home(text)
        .into_iter()
        .map(Arg::Known)
        .collect();
    if let Some(homes) = crate::path::user_homes(text, false) {
        found.extend(homes.into_iter().map(Arg::Known));
    }
    if found.is_empty() {
        vec![arg]
    } else {
        found
    }
}

/// How the word of a unit is read by the program it is given to.
#[derive(Clone, Copy)]
pub(super) enum Via {
    /// A word as it is, for a program that may read a mark in it (`f=@…`,
    /// `f@…`): all that is written before the part that holds the variable
    /// stays.
    Plain,
    /// A word as it is, for a program that opens the file it names: a name
    /// and `=` before the variable (`if=$d/…`) stays, and what follows `=`
    /// is the file.
    Read,
    /// A word of curl: the value of an option that reads a file from its
    /// value (`-d`, `-F`, `--data-urlencode`, `-H`, each by its kind as curl
    /// reads it, see [`curl_kind`]) or any other word, whose kind is `None`.
    Curl(Option<char>),
}

/// Whether `option` is curl's `--variable` or `--expand-variable`, which takes
/// `name@file` to read a file into a variable.
fn is_variable_option(option: &str) -> bool {
    matches!(option, "--variable" | "--expand-variable")
}

/// The kind of file-reading option the curl word `option` is, by the letter
/// of `curl_file`: `d` for `-d` and the options that read data like it, `u`
/// for `--data-urlencode`, `F` for a form field, `H` for a header; `None`
/// for any other, `-T` among them (it names the file as a word of its own).
pub(super) fn curl_kind(option: &str) -> Option<char> {
    match option {
        "--data" | "--data-binary" | "--data-ascii" | "--json" => Some('d'),
        "--data-urlencode" => Some('u'),
        "--form" => Some('F'),
        "--header" => Some('H'),
        // A variable read from a file is `name@file`, as a value to urlencode.
        option if is_variable_option(option) => Some('u'),
        long if long.starts_with("--") => None,
        short => {
            let bundle = short.strip_prefix('-')?;
            let at = bundle.find(['d', 'F', 'T', 'H'])?;
            match bundle.get(at..at + 1)? {
                "d" => Some('d'),
                "F" => Some('F'),
                "H" => Some('H'),
                _ => None,
            }
        }
    }
}

/// A short option of curl with the value attached to it (`-T…`, `-sd@…`,
/// `-Ff=@…`) as the letters up to the letter of the option that reads a file
/// (see [`curl_kind`]) and the value after it. Nothing for any other word, and
/// for an option written with `=` after the letter, which is read at the `=`.
fn attached_short(text: &str) -> Option<(&str, &str)> {
    if text.starts_with("--") {
        return None;
    }
    let bundle = text.strip_prefix('-')?;
    let at = bundle.find(['d', 'F', 'T', 'H'])?;
    let (option, value) = text.split_at(at + 2);
    (!value.is_empty() && !value.starts_with('=')).then_some((option, value))
}

/// The letters of a short option and the value attached to them, when the
/// value starts with the first expansion of the word (`-f` and `$__v/…` in
/// `-f$d/…`): a dash and ASCII letters, nothing else, before it.
fn letters_before_variable(text: &str) -> Option<(&str, &str)> {
    let at = text.find(crate::posix::OPAQUE)?;
    let (option, value) = text.split_at(at);
    let letters = option.strip_prefix('-')?;
    letters
        .chars()
        .all(|c| c.is_ascii_alphabetic())
        .then_some((option, value))
}

/// What a word of a program is written as up to its first expansion (an
/// expansion of PowerShell or cmd as it stands as [`crate::posix::OPAQUE`]):
/// the text before the part that holds the variable.
fn written_head(text: &str, shell: Shell) -> &str {
    let held;
    let seen = if shell == Shell::Posix {
        text
    } else {
        held = crate::path::with_holes(text, shell);
        held.as_str()
    };
    // What is before the first expansion is the same text in both.
    seen.find(crate::posix::OPAQUE)
        .and_then(|variable| text.get(..variable))
        .unwrap_or_default()
}

/// A word only known when it runs that a program reads a file field from (see
/// [`mark_end`]), as the text of its mark and the text after it, the quotes
/// taken off (see [`Via::Plain`]). Only a word of PowerShell or cmd is one:
/// the text of a POSIX word has its variables as they are written, not as
/// [`crate::posix::OPAQUE`], and names none before the first.
fn unknown_mark(arg: &Arg, via: Via, shell: Shell) -> Option<(&str, &str)> {
    let Arg::Unknown(source) = arg else {
        return None;
    };
    if !matches!(via, Via::Plain) {
        return None;
    }
    let text = source.trim_matches(['"', '\'']);
    let end = mark_end(written_head(text, shell), true)?;
    Some((text.get(..end)?, text.get(end..)?))
}

/// Where the mark of a file field ends in the text written before a
/// variable: the end of `f=@` (the file's content as a value), `f:=@` (JSON
/// from a file) or `f@` (a file upload) after a field name, with `-Ff=@` and
/// `--field=f=@` for the field an option of `gh` takes. The text up to the
/// first separator holds nothing but the name and the mark, so `me@box:/…`,
/// a host of `scp`, is none, and a name with an `=` or a `:` in it is none.
/// An upload (`f@`) is a mark only when a path follows it, a separator, a
/// drive (`C:\`, in a shell of Windows: in a POSIX one `h:/` is a host) or the
/// variable itself.
fn mark_end(head: &str, windows: bool) -> Option<usize> {
    let lead = head.split(['/', '\\']).next().unwrap_or(head);
    let at = lead.find('@')?;
    let name = lead.get(..at)?;
    let (name, valued) = name
        .strip_suffix(":=")
        .or_else(|| name.strip_suffix('='))
        .map_or((name, false), |field| (field, true));
    // `--field=f`: the field is what follows the option's own `=`.
    let field = if name.starts_with("--") {
        name.split_once('=').map_or("", |(_, field)| field)
    } else {
        name
    };
    let rest = head.get(at + 1..)?;
    let drive = rest
        .strip_prefix(|c: char| c.is_ascii_alphabetic())
        .and_then(|after| after.strip_prefix(':'))
        .is_some_and(|after| after.is_empty() || after.starts_with(['/', '\\']));
    let path = rest.is_empty() || rest.starts_with(['/', '\\']) || (windows && drive);
    let plain = !field.is_empty() && !field.contains(['=', ':']);
    (plain && (valued || path)).then_some(at + 1)
}

/// What stands before the file `arg` names, and the rest of the word: an
/// option's name and `=` (`--post-file=…`), and, in a value of a curl option
/// that reads a file from it, what marks the file (`@`, `name=@`, `name=<`,
/// `name@`), put back as the mark with any name. Nothing when the value of
/// such an option has no mark, so names no file.
fn before_file(arg: &Arg, via: Via, shell: Shell) -> Option<(String, Arg)> {
    let mut prefix = String::new();
    let mut word = arg.clone();
    let mut kind = match via {
        Via::Curl(kind) => kind,
        Via::Plain | Via::Read => None,
    };
    if let Arg::Template { text, .. } | Arg::Unknown(text) = arg {
        // A word of PowerShell or cmd only known when it runs is kept as it is
        // written, its quotes on: a quoted option is read as the option
        // (`"--upload-file=$d\…"` as `--upload-file=$d\…`).
        let text = match arg {
            Arg::Unknown(_) => text.trim_matches(['"', '\'']),
            _ => text.as_str(),
        };
        // A short option of curl with its value attached (`-T…`, `-d@…`,
        // `-sd@…`, `-Ff=@…`): the option's letters stay before the file, as
        // curl reads them.
        let attached = matches!(via, Via::Curl(_))
            .then(|| attached_short(text))
            .flatten();
        if let Some((option, value)) = attached {
            kind = curl_kind(option);
            prefix = option.to_string();
            word = match arg {
                Arg::Template { .. } => Arg::Template {
                    text: value.to_string(),
                    source: value.into(),
                    runs: false,
                },
                _ => Arg::Unknown(value.to_string()),
            };
        } else if let Some((mark, file)) = unknown_mark(arg, via, shell) {
            // A file field a word of PowerShell or cmd only known when it
            // runs holds, quoted or with a drive before the variable
            // (`"f=@$d\…"`, `f=@C:\Users\%U%\…`): its name and mark stay.
            prefix = mark.to_string();
            word = Arg::Unknown(file.to_string());
        } else if !text.starts_with('-')
            && matches!(via, Via::Plain | Via::Read)
            && matches!(arg, Arg::Template { .. })
        {
            // An operand with a name before the variable (`if=$d/…`,
            // `f=@$d/…`, `f@$d/…`): the name stays, as the program reads the
            // operand, and for a program that reads a mark in it (see
            // [`Via::Plain`]) all that is written before the part that holds
            // the variable, its mark among it. (A value of a curl option is
            // read below, by its own marks.)
            let head = text
                .find(crate::posix::OPAQUE)
                .and_then(|variable| text.get(..variable))
                .unwrap_or_default();
            let named = head
                .find('=')
                .filter(|equals| !head.get(..*equals).unwrap_or(head).contains(['/', '\\']));
            let marked = matches!(via, Via::Plain);
            let keep = match (named, head.contains(['/', '\\'])) {
                (Some(_), false) if marked => head.len(),
                (Some(equals), _) => equals + 1,
                (None, false) if marked && head.contains('@') => head.len(),
                (None, _) => 0,
            };
            // The mark of a file field stays with its name even when a path
            // is written after it and before the variable (`f=@/home/$U/…`),
            // and in PowerShell and cmd, whose words keep their variables as
            // written, so that `head` is empty, it is read the same.
            let keep = marked
                .then(|| mark_end(written_head(text, shell), shell != Shell::Posix))
                .flatten()
                .unwrap_or(keep);
            if let (Some(before), Some(value)) = (text.get(..keep), text.get(keep..)) {
                if !before.is_empty() {
                    prefix = before.to_string();
                    word = Arg::Template {
                        text: value.to_string(),
                        source: value.into(),
                        runs: false,
                    };
                }
            }
        } else if let Some(end) = matches!((via, arg), (Via::Plain, Arg::Template { .. }))
            .then(|| mark_end(written_head(text, shell), false))
            .flatten()
        {
            // A file field the option of a program takes, attached to it
            // (`gh api -Ff=@$d/…`, `--field=f=@$d/…`; any other word is an
            // operand, read above): the option and the mark stay before the
            // file.
            prefix = text.get(..end).unwrap_or_default().to_string();
            word = Arg::Template {
                text: text.get(end..).unwrap_or_default().to_string(),
                source: text.get(end..).unwrap_or_default().into(),
                runs: false,
            };
        } else if let Some((option, value)) =
            letters_before_variable(text).filter(|_| matches!(via, Via::Plain | Via::Read))
        {
            // A short option of any other program with its value attached
            // (`-f$d/…`, `-A$d/…`, `-nf$d/…`): the letters stay before the
            // file, as the program reads them, and the opener of the
            // program decides which one of them takes it.
            prefix = option.to_string();
            word = Arg::Template {
                text: value.to_string(),
                source: value.into(),
                runs: false,
            };
        } else if text.starts_with('-') {
            if let Some((option, value)) = text.split_once('=') {
                if matches!(via, Via::Curl(_)) {
                    kind = curl_kind(option);
                }
                prefix = format!("{option}=");
                word = match arg {
                    Arg::Template { .. } => Arg::Template {
                        text: value.to_string(),
                        source: value.into(),
                        runs: false,
                    },
                    _ => Arg::Unknown(value.to_string()),
                };
            }
        }
    }
    let Some(kind) = kind else {
        return Some((prefix, word));
    };
    let (text, template) = match &word {
        Arg::Template { text, .. } => (text.as_str(), true),
        Arg::Unknown(source) => (source.trim_matches(['"', '\'']), false),
        _ => return None,
    };
    let (mark, rest) = match kind {
        'd' | 'H' => ("@", text.strip_prefix('@')?),
        'u' => {
            let (name, rest) = text.split_once('@')?;
            if name.contains('=') {
                return None;
            }
            ("f@", rest)
        }
        'F' => {
            let (_, field) = text.split_once('=')?;
            match field.chars().next()? {
                '@' => ("f=@", field.get(1..)?),
                '<' => ("f=<", field.get(1..)?),
                _ => return None,
            }
        }
        _ => return None,
    };
    prefix.push_str(mark);
    let rest = if template {
        Arg::Template {
            text: rest.to_string(),
            source: rest.into(),
            runs: false,
        }
    } else {
        Arg::Unknown(rest.to_string())
    };
    Some((prefix, rest))
}
