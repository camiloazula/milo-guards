//! The options of git's read-only subcommands, and which of them name a file.
//!
//! Each subcommand lists the options it knows are reading ones. Any other
//! option is `Unknown`, since a new option could write, run a program or
//! open a file the guard cannot name. Git refuses abbreviated long options,
//! so a name matches exactly. An option in the list that takes a file is judged
//! as a place, where a dynamic value is `Unknown`.

use std::borrow::Cow;

use super::operands::inert;
use super::OptionKind;
use crate::arg::dashed;
use crate::unit::Arg;

/// The options a subcommand knows as reading ones.
struct Opts {
    /// Long options that take no value, or one attached with `=`.
    ///
    /// They are kept as groups so that `log`, `diff` and `show` share what they
    /// share. A leading `no-` is taken off when the name itself is not listed.
    flags: &'static [&'static [&'static str]],
    /// Long options whose value is data, attached or the next argument.
    ///
    /// The data is a revision, a pattern or a number.
    valued: &'static [&'static str],
    /// Long options whose value is a file, attached or the next argument.
    files: &'static [&'static str],
    /// Short options that stand alone, in a bundle or with digits after
    /// (`-5`, `-M90`).
    shorts: &'static str,
    /// Short options whose value is data, attached or the next argument.
    short_valued: &'static str,
    /// Short options that take a value only attached (`-uno`, `-M90%`), and
    /// stand alone without one.
    attached: &'static str,
    /// Short options whose value is a file.
    short_files: &'static str,
}

/// What `diff`, `show` and `log` print about a change.
const DIFF: &[&str] = &[
    "stat",
    "numstat",
    "shortstat",
    "dirstat",
    "cumulative",
    "summary",
    "patch",
    "patch-with-raw",
    "patch-with-stat",
    "raw",
    "name-only",
    "name-status",
    "check",
    "compact-summary",
    "full-index",
    "binary",
    "text",
    "minimal",
    "patience",
    "histogram",
    "diff-algorithm",
    "renames",
    "find-renames",
    "find-copies",
    "find-copies-harder",
    "break-rewrites",
    "irreversible-delete",
    "ignore-space-change",
    "ignore-all-space",
    "ignore-space-at-eol",
    "ignore-blank-lines",
    "ignore-cr-at-eol",
    "inter-hunk-context",
    "unified",
    "abbrev",
    "color",
    "color-words",
    "color-moved",
    "word-diff",
    "word-diff-regex",
    "diff-filter",
    "relative",
    "function-context",
    "src-prefix",
    "dst-prefix",
    "line-prefix",
    "default-prefix",
    "no-ext-diff",
    "no-textconv",
    "ita-invisible-in-index",
    "ws-error-highlight",
    "submodule",
    "ignore-submodules",
    "stat-width",
    "stat-name-width",
    "stat-count",
    "stat-graph-width",
    "output-indicator-new",
    "output-indicator-old",
    "output-indicator-context",
    "exit-code",
    "quiet",
    "cc",
    "combined-all-paths",
    "diff-merges",
    "remerge-diff",
];

/// What `log` and `show` walk and how they show a commit.
const WALK: &[&str] = &[
    "oneline",
    "graph",
    "all",
    "branches",
    "tags",
    "remotes",
    "decorate",
    "abbrev-commit",
    "reverse",
    "merges",
    "merge",
    "first-parent",
    "follow",
    "full-history",
    "simplify-merges",
    "simplify-by-decoration",
    "sparse",
    "dense",
    "ancestry-path",
    "topo-order",
    "date-order",
    "author-date-order",
    "left-right",
    "left-only",
    "right-only",
    "cherry",
    "cherry-pick",
    "cherry-mark",
    "boundary",
    "parents",
    "children",
    "walk-reflogs",
    "relative-date",
    "source",
    "notes",
    "standard-notes",
    "show-notes",
    "invert-grep",
    "regexp-ignore-case",
    "extended-regexp",
    "fixed-strings",
    "perl-regexp",
    "all-match",
    "show-pulls",
    "mailmap",
    "use-mailmap",
    "log-size",
    "no-walk",
    "do-walk",
    "expand-tabs",
    "encoding",
    "pretty",
    "format",
    "date",
    "stdin",
    "count",
    "glob",
];

/// The options of `log` whose value is data, given attached or as the next
/// word.
///
/// The options `--pretty`, `--format`, `--date`, `--encoding` and `--glob`
/// take a value only after `=`, so they are with the flags. (`--pretty`
/// alone is a format of its own.)
const LOG_VALUED: &[&str] = &[
    "author",
    "committer",
    "grep",
    "since",
    "until",
    "after",
    "before",
    "max-count",
    "skip",
    "min-parents",
    "max-parents",
    "decorate-refs",
    "decorate-refs-exclude",
    "exclude",
    "grep-reflog",
];

/// The short options of `diff` and its kin.
///
/// - `-p -u -q -s -R -w -b -z -a -c -m -i -t -E -F -P -g -W` and the digits
///   (`-5`) are alone.
/// - `-M`, `-C`, `-B` and `-l` take a number attached.
/// - `-n`, `-S`, `-G`, `-L` and `-U` take data.
/// - `-O` takes a file (the order file of a diff).
const DIFF_SHORTS: &str = "puqsRwbzacmitEFPgW";

const STATUS: Opts = Opts {
    flags: &[&[
        "short",
        "branch",
        "porcelain",
        "long",
        "verbose",
        "ignored",
        "untracked-files",
        "ignore-submodules",
        "ahead-behind",
        "renames",
        "column",
        "show-stash",
        "find-renames",
        "null",
    ]],
    valued: &[],
    files: &[],
    shorts: "sbvz",
    short_valued: "",
    attached: "u",
    short_files: "",
};

const LOG: Opts = Opts {
    flags: &[DIFF, WALK],
    valued: LOG_VALUED,
    files: &["orderfile"],
    shorts: DIFF_SHORTS,
    short_valued: "nSGLU",
    attached: "MCBl",
    short_files: "O",
};

const SHOW: Opts = Opts {
    flags: &[DIFF, WALK],
    valued: LOG_VALUED,
    files: &["orderfile"],
    shorts: DIFF_SHORTS,
    short_valued: "nSGLU",
    attached: "MCBl",
    short_files: "O",
};

const GIT_DIFF: Opts = Opts {
    flags: &[
        DIFF,
        &[
            "cached",
            "staged",
            "merge-base",
            "no-index",
            "ours",
            "theirs",
            "base",
        ],
    ],
    valued: &[],
    files: &["orderfile"],
    shorts: DIFF_SHORTS,
    short_valued: "SGLU",
    attached: "MCBl",
    short_files: "O",
};

const BLAME: Opts = Opts {
    flags: &[&[
        "incremental",
        "porcelain",
        "line-porcelain",
        "root",
        "show-stats",
        "progress",
        "score-debug",
        "show-name",
        "show-number",
        "show-email",
        "minimal",
        "color-lines",
        "color-by-age",
        "abbrev",
        "first-parent",
        "follow",
        "reverse",
    ]],
    valued: &["ignore-rev", "date", "encoding"],
    files: &["contents", "ignore-revs-file"],
    shorts: "befnpstwl",
    short_valued: "L",
    attached: "MC",
    short_files: "S",
};

const REV_PARSE: Opts = Opts {
    flags: &[&[
        "show-toplevel",
        "show-prefix",
        "show-cdup",
        "git-dir",
        "git-common-dir",
        "absolute-git-dir",
        "is-inside-work-tree",
        "is-inside-git-dir",
        "is-bare-repository",
        "is-shallow-repository",
        "show-superproject-working-tree",
        "abbrev-ref",
        "short",
        "verify",
        "quiet",
        "symbolic",
        "symbolic-full-name",
        "all",
        "branches",
        "tags",
        "remotes",
        "default",
        "not",
        "revs-only",
        "no-revs",
        "flags",
        "no-flags",
        "path-format",
        "show-object-format",
        "local-env-vars",
        "since",
        "until",
        "after",
        "before",
    ]],
    valued: &["git-path"],
    files: &[],
    shorts: "q",
    short_valued: "",
    attached: "",
    short_files: "",
};

const LS_FILES: Opts = Opts {
    flags: &[&[
        "cached",
        "deleted",
        "modified",
        "others",
        "ignored",
        "stage",
        "directory",
        "empty-directory",
        "unmerged",
        "killed",
        "resolve-undo",
        "exclude-standard",
        "error-unmatch",
        "full-name",
        "recurse-submodules",
        "abbrev",
        "eol",
        "sparse",
        "deduplicate",
        "format",
        "with-tree",
    ]],
    valued: &["exclude", "exclude-per-directory"],
    files: &["exclude-from"],
    shorts: "cdmosuktzvf",
    short_valued: "x",
    attached: "",
    short_files: "X",
};

fn opts(subcommand: &str) -> Option<&'static Opts> {
    Some(match subcommand {
        "status" => &STATUS,
        "log" => &LOG,
        "show" => &SHOW,
        "diff" => &GIT_DIFF,
        "blame" => &BLAME,
        "rev-parse" => &REV_PARSE,
        "ls-files" => &LS_FILES,
        _ => return None,
    })
}

impl Opts {
    fn flag(&self, name: &str) -> bool {
        let listed = |name: &str| self.flags.iter().any(|group| group.contains(&name));
        listed(name) || name.strip_prefix("no-").is_some_and(listed)
    }
}

/// What reading a subcommand's arguments found: its effect, and the places it
/// names.
pub(super) struct GitArgsEffect<'a> {
    pub(super) effect: OptionKind,
    pub(super) paths: Vec<Cow<'a, Arg>>,
    /// The operands that are not options: revisions and pathspecs.
    pub(super) operands: Vec<&'a Arg>,
}

/// Returns the arguments of `subcommand`, when it is one that only reads.
///
/// The option `--output` writes a file. A dynamic operand could be an option,
/// so it is `Unknown`. An operand that is known is a revision or a pathspec,
/// which git does not take outside the work tree. The exceptions are the
/// operands of `--no-index` and what follows `--`, which are places.
pub(super) fn read_only_args<'a>(subcommand: &str, args: &'a [Arg]) -> Option<GitArgsEffect<'a>> {
    let mut scan = GitScan {
        opts: opts(subcommand)?,
        changes: false,
        unknown: false,
        no_index: false,
        paths: Vec::new(),
        operands: Vec::new(),
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (head, tail) = match arg {
            Arg::Known(text) => (text.as_str(), false),
            Arg::Template { text, .. } => (
                &text[..text.find(crate::arg::OPAQUE).unwrap_or(text.len())],
                true,
            ),
            Arg::Unknown(_) | Arg::Input | Arg::Null => {
                scan.unknown = true;
                continue;
            }
        };
        if head == "--" && !tail {
            scan.paths.extend(iter.by_ref().map(Cow::Borrowed));
            break;
        }
        if let Some(long) = head.strip_prefix("--") {
            scan.long(arg, long, tail, &mut iter);
        } else if let Some(bundle) = head.strip_prefix('-').filter(|bundle| !bundle.is_empty()) {
            scan.bundle(arg, bundle, tail, &mut iter);
        } else {
            scan.unknown |= tail;
            scan.operands.push(arg);
        }
    }
    Some(scan.finish())
}

/// The state of reading the arguments of a git subcommand that only reads.
struct GitScan<'a> {
    opts: &'static Opts,
    /// An option that writes (`--output`).
    changes: bool,
    unknown: bool,
    /// Says whether `--no-index` makes the operands places.
    no_index: bool,
    paths: Vec<Cow<'a, Arg>>,
    operands: Vec<&'a Arg>,
}

impl<'a> GitScan<'a> {
    /// Takes the file the next argument gives.
    ///
    /// The file is unknown when the argument could be an option.
    fn file_next(&mut self, iter: &mut std::slice::Iter<'a, Arg>) {
        match iter.next() {
            Some(next) if dashed(next) => self.unknown = true,
            next => self.paths.extend(next.map(Cow::Borrowed)),
        }
    }

    /// Whether the next argument, as an option's value, may be an option or
    /// code.
    ///
    /// The code would run.
    fn value_unread(iter: &mut std::slice::Iter<'a, Arg>) -> bool {
        iter.next().is_some_and(|next| dashed(next) || !inert(next))
    }

    /// Reads a long option, with the value it holds or takes.
    ///
    /// `long` is what follows its `--`.
    fn long(&mut self, arg: &'a Arg, long: &str, tail: bool, iter: &mut std::slice::Iter<'a, Arg>) {
        let known = |text: &str| Cow::Owned(Arg::Known(text.to_string()));
        let (name, value) = long
            .split_once('=')
            .map_or((long, None), |(name, value)| (name, Some(value)));
        if tail && value.is_none() {
            self.unknown = true;
        } else if name == "output" {
            self.changes = true;
        } else if self.opts.files.contains(&name) {
            match value {
                Some(_) if tail => self.paths.push(Cow::Borrowed(arg)),
                Some(value) => self.paths.push(known(value)),
                None => self.file_next(iter),
            }
        } else if self.opts.valued.contains(&name) {
            match value {
                Some(_) => self.unknown |= tail && !inert(arg),
                None => self.unknown |= Self::value_unread(iter),
            }
        } else if self.opts.flag(name) {
            self.no_index |= name == "no-index";
            self.unknown |= value.is_some() && tail && !inert(arg);
        } else {
            self.unknown = true;
        }
    }

    /// Reads a bundle of short options (`bundle` is what follows its `-`).
    fn bundle(
        &mut self,
        arg: &'a Arg,
        bundle: &str,
        tail: bool,
        iter: &mut std::slice::Iter<'a, Arg>,
    ) {
        let opts = self.opts;
        for (at, letter) in bundle.char_indices() {
            let rest = &bundle[at + letter.len_utf8()..];
            let attached = !rest.is_empty() || tail;
            if opts.short_files.contains(letter) {
                if tail {
                    self.paths.push(Cow::Borrowed(arg));
                } else if attached {
                    self.paths.push(Cow::Owned(Arg::Known(rest.to_string())));
                } else {
                    self.file_next(iter);
                }
                break;
            }
            if opts.short_valued.contains(letter) {
                if attached {
                    self.unknown |= tail && !inert(arg);
                } else {
                    self.unknown |= Self::value_unread(iter);
                }
                break;
            }
            if opts.attached.contains(letter) {
                self.unknown |= tail && !inert(arg);
                break;
            }
            if !opts.shorts.contains(letter) && !letter.is_ascii_digit() {
                self.unknown = true;
                break;
            }
        }
    }

    fn finish(mut self) -> GitArgsEffect<'a> {
        if self.no_index {
            self.paths
                .extend(self.operands.iter().copied().map(Cow::Borrowed));
        }
        let effect = if self.changes {
            OptionKind::Changes
        } else if self.unknown {
            OptionKind::Unknown
        } else {
            OptionKind::Reads
        };
        GitArgsEffect {
            effect,
            paths: self.paths,
            operands: self.operands,
        }
    }
}
