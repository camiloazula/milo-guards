//! Reading a word into the text the shell would give a program.
//!
//! That covers quotes, escapes, tildes, expansions, and the words a brace or a
//! glob spells out.

use std::ops::Range;

use tree_sitter::Node;

use super::grammar_cuts::{after_name, cut_after, cut_chain};
use super::{bare_balance, PosixWalker};
use crate::arg::OPAQUE;
use crate::launch;
use crate::posix::node_kinds;
use crate::unit::{self, Arg, WordSpan};
use crate::words::brace_expansion::{self, BraceSpelling, BraceWord};
use crate::words::source_text;
use crate::words::QuotedChar;

/// A brace word spelled out into the arguments it is.
///
/// They stand instead of the `count` arguments the line as written has from
/// `at` on. Each comes with where it is.
pub(super) struct Alt {
    pub(super) at: usize,
    pub(super) count: usize,
    pub(super) args: Vec<Arg>,
    pub(super) spots: Vec<Option<usize>>,
}

/// Where a word ends, and how many nodes after its first are part of it.
pub(super) struct WordEnd {
    /// Where the word ends.
    pub(super) end: usize,
    /// How many of the nodes after its first the word takes in.
    pub(super) joined: usize,
}

/// The arguments of a command read with its brace words spelled out.
///
/// Each comes with the word it is in the line, and whether it only reads as an
/// assignment.
pub(super) struct SpelledArguments {
    /// The arguments.
    pub(super) args: Vec<Arg>,
    /// The word of each, in step with `args`.
    pub(super) spots: Vec<Option<usize>>,
    /// Whether each only reads as an assignment.
    pub(super) looks: Vec<bool>,
}

/// Returns the arguments of a command with its brace words spelled out.
///
/// `args` are as the line writes them. `words` are in step with them when
/// the line is read for its ranges. Each of `alts` takes the place of the
/// arguments it spells out. After `before_lost`, each word the grammar took
/// for a redirect's is put in place of `lost_alts`, where it has one.
pub(super) fn spelled_arguments(
    args: &[Arg],
    words: &[Option<usize>],
    looks: &[bool],
    before_lost: usize,
    alts: &[Alt],
    lost_alts: &[Option<Alt>],
) -> SpelledArguments {
    let (mut spelled, mut spots) = (Vec::new(), Vec::new());
    // Which of `spelled` only read as assignments. The words a brace word is
    // spelled out as all do: the shell takes its words off before it
    // spells the list out, so none of them is one.
    let mut spelled_looks = Vec::new();
    let reads_as = |arg: &Arg| arg.known().is_some_and(launch::is_assignment);
    let mut alts = alts.iter().peekable();
    let mut skip = 0;
    for (at, arg) in args.iter().enumerate() {
        if let Some(lost) = at.checked_sub(before_lost) {
            if let Some(Some(alt)) = lost_alts.get(lost) {
                spelled.extend(alt.args.iter().cloned());
                spots.extend(alt.spots.iter().copied());
                spelled_looks.extend(alt.args.iter().map(reads_as));
                continue;
            }
        } else if skip > 0 {
            skip -= 1;
            continue;
        } else if let Some(alt) = alts.next_if(|alt| alt.at == at) {
            spelled.extend(alt.args.iter().cloned());
            spots.extend(alt.spots.iter().copied());
            spelled_looks.extend(alt.args.iter().map(reads_as));
            skip = alt.count - 1;
            continue;
        }
        spelled.push(arg.clone());
        spots.push(words.get(at).copied().flatten());
        spelled_looks.push(looks.get(at).copied().unwrap_or(false));
    }
    SpelledArguments {
        args: spelled,
        spots,
        looks: spelled_looks,
    }
}

/// Returns the text a here-document feeds, from the lines of its body as written.
///
/// The `<<-` form takes the tabs off the front of each line, whatever the
/// delimiter. With a quoted delimiter the body is fed as it is. With an
/// unquoted one the shell reads it as the inside of a double-quoted word,
/// without the quotes:
/// - a backslash before a newline joins the lines;
/// - a backslash before `$`, a backtick or a backslash goes, and leaves the
///   character;
/// - any other backslash stays.
///
/// What is left of `$` or a backtick is an expansion, so the text is a
/// template. The `$$` is the shell's process id, and tree-sitter does not read
/// it as an expansion. A body with both an escaped and an expanding `$` or
/// backtick is dynamic. A template reads each `$` it holds as an expansion. It
/// would take a character the client gets as it is for one.
pub(super) fn heredoc_fed(raw: &str, strips: Tabs, delimiter: Delimiter) -> Arg {
    let lines: String = if strips == Tabs::Stripped {
        raw.split_inclusive('\n')
            .map(|line| line.trim_start_matches('\t'))
            .collect()
    } else {
        raw.to_string()
    };
    let Delimiter::Unquoted { runs } = delimiter else {
        return Arg::Known(lines);
    };
    let mut text = String::with_capacity(lines.len());
    let (mut escaped, mut expands) = (false, false);
    let mut chars = lines.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek().copied()) {
            ('\\', Some('\n')) => {
                chars.next();
            }
            ('\\', Some(next @ ('$' | '`' | '\\'))) => {
                chars.next();
                text.push(next);
                escaped |= next != '\\';
            }
            ('$' | '`', _) => {
                expands = true;
                text.push(c);
            }
            _ => text.push(c),
        }
    }
    match (escaped, expands) {
        (true, true) => Arg::Unknown(raw.to_string()),
        (false, true) => Arg::Template {
            text,
            source: raw.into(),
            runs,
        },
        (_, false) => Arg::Known(text),
    }
}

/// Whether a here-document's operator takes the tabs off its lines.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tabs {
    /// Marks `<<`, which keeps the lines as written.
    Kept,
    /// Marks `<<-`, which takes off the tabs in front of each line.
    Stripped,
}

/// How a here-document's delimiter is written.
#[derive(Clone, Copy)]
pub(super) enum Delimiter {
    /// Any part of it is quoted: the body is fed as it is.
    Quoted,
    /// Unquoted: the body is read as the inside of a double-quoted word.
    Unquoted {
        /// Whether an expansion in the body runs a command, as the grammar reads it.
        runs: bool,
    },
}

/// Whether `node` is or holds a command substitution.
///
/// A substitution is `$(…)` or a backtick. It may be held as in `${x:-$(…)}` or
/// `$(( $(…) ))`. It is an expansion that runs a command.
pub(super) fn runs_command(node: Node<'_>) -> bool {
    let mut runs = false;
    unit::for_each_node(node, |inner| {
        runs |= inner.kind() == node_kinds::COMMAND_SUBSTITUTION;
    });
    runs
}

/// Returns a bare word as the program receives it.
///
/// A backslash keeps the next character, so `\rm` is `rm`.
fn unescape(word: &str) -> String {
    source_text::unescape_with(word, '\\')
}

/// Returns the path that `value`, the word at `node`, names when its `~` is
/// quoted.
///
/// The `~` it starts with may be quoted or escaped (`"~/x"`, `'~'/x`,
/// `\~/x`). The shell leaves it, so the program is handed a name in the
/// working directory (`./~/x`).
/// A program that expands `~` itself reads the home directory, as the word
/// is read too, so each is judged. `None` for any other word.
pub(super) fn literal_tilde(value: &Arg, node: Node<'_>, source: &str) -> Option<Arg> {
    // A dynamic part of the prefix (`~"$x"/y`) is a name of one part, the
    // folder the word is read through.
    let text = match value {
        Arg::Template { text, .. } => text.replace(OPAQUE, "_"),
        other => other.known()?.to_string(),
    };
    if !text.starts_with('~') {
        return None;
    }
    quotes_tilde(node, source).then(|| Arg::Known(format!("./{text}")))
}

/// Returns the word `value` at `node`, as a name in the working directory.
///
/// That is its reading when its `~` is quoted.
///
/// This holds when its `~` is quoted or escaped and a user's name follows it
/// (`\~user`, `~"user"`, `~'user'`). The shell leaves it. So the program is
/// handed a name that is no one's home directory (`./~user`). There is no
/// home to read for it, as there is for a quoted `~` alone, which a program
/// may expand. Any other word is itself.
pub(super) fn literal_user_tilde(value: Arg, node: Node<'_>, source: &str) -> Arg {
    let named = match &value {
        Arg::Known(text) => {
            crate::path::user_homes(text, milo_guards_core::Flavour::Posix).is_some()
        }
        _ => false,
    };
    if !named || !quotes_tilde(node, source) {
        return value;
    }
    match value {
        Arg::Known(text) => Arg::Known(format!("./{text}")),
        other => other,
    }
}

/// Whether the word at `node` starts with a `~` the shell does not expand.
///
/// The shell does not expand a `~` that is:
/// - escaped (`\~`);
/// - in quotes (`"~"`, `'~'`);
/// - after quotes that hold nothing (`""~`);
/// - one whose tilde-prefix holds a quoted or escaped character: `~"/x"`,
///   `~'/x'`, `~\/x`, `~a"b"/x`. The prefix is the text up to the first
///   slash the shell reads as one.
///
/// Asked only of a word whose value starts with `~`. One from `$HOME`
/// (`"$HOME"/x`) is the home directory.
fn quotes_tilde(node: Node<'_>, source: &str) -> bool {
    let concatenated = node.kind() == node_kinds::CONCATENATION;
    let first = if concatenated {
        node.named_child(0)
    } else {
        Some(node)
    };
    let Some(first) = first else {
        return false;
    };
    let text = unit::text(&first, source);
    match first.kind() {
        node_kinds::WORD | node_kinds::NUMBER => {
            let prefix = text.split('/').next().unwrap_or(text);
            text.starts_with("\\~")
                || prefix.contains('\\')
                // `~` and a quoted part before any slash: the prefix holds
                // the quoted text.
                || (concatenated && !text.contains('/') && node.named_child_count() > 1)
        }
        node_kinds::RAW_STRING | node_kinds::ANSI_C_STRING => true,
        node_kinds::STRING => text.starts_with("\"~") || text == "\"\"",
        _ => false,
    }
}

/// Unescapes text in double quotes.
///
/// There a backslash escapes only `"`, `\`, `$` and `` ` ``.
fn unescape_quoted(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && chars
                .peek()
                .is_some_and(|next| matches!(next, '"' | '\\' | '$' | '`'))
        {
            if let Some(next) = chars.next() {
                value.push(next);
            }
        } else {
            value.push(c);
        }
    }
    value
}

/// Whether `value` reads as a `NAME=value` assignment but is not written as one.
///
/// `written` is the word as written. A name that is quoted or escaped
/// (`'X'=v`, `"X"=v`, `X\=v`) is no assignment to the shell. It takes the
/// word for the program (see [`crate::unit::Unit::lookalike`]).
pub(super) fn only_reads_as_assignment(value: &Arg, written: &str) -> bool {
    matches!(value, Arg::Known(text) if launch::is_assignment(text) && !launch::is_assignment(written))
}

/// Whether `value`, written `written`, is `time` quoted or escaped.
///
/// Examples are `'time'` and `\time`. The shell finds its reserved word only
/// unquoted, so the word is the program `time`.
pub(super) fn quoted_time(value: &Arg, written: &str) -> bool {
    matches!(value, Arg::Known(text) if text == "time") && written != "time"
}

/// How the walk reads the brace lists of a word (see [`PosixWalker::spelled_words`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BraceReading {
    /// Spelled out into words, as bash and zsh do.
    Spelled,
    /// As each element of its lists alone.
    ///
    /// This is for a word that zsh reads another way with `extendedglob` on.
    ZshElements,
}

impl PosixWalker<'_> {
    /// Returns the words the shell makes of the word at `range` with a brace list.
    ///
    /// The list or sequence is outside quotes (`x.{a,b}`, `{1..3}`). Each word
    /// is an argument of its own. It is read as the walk reads a plain word: a
    /// tilde, a quoted empty word, a dynamic part as a template.
    ///
    /// A word that zsh reads another way with `extendedglob` on
    /// ([`BraceReading::ZshElements`]) is read as each element of its lists
    /// alone. A word the guard cannot read at all is dynamic, and a finding of
    /// its own. That is a list too long to read, or a form the guard does not
    /// model. The answer is `None` for a word with no list, which is read as it
    /// is written.
    pub(super) fn spelled_words(
        &mut self,
        range: Range<usize>,
        reading: BraceReading,
    ) -> Option<Vec<Arg>> {
        let text: &str = self.source;
        let source = text.get(range)?;
        let spelled = if reading == BraceReading::ZshElements {
            brace_expansion::elements(source, self.split)
        } else {
            brace_expansion::spell(source, self.split)
        };
        match spelled {
            BraceSpelling::Plain => None,
            BraceSpelling::Words(words) => Some(
                words
                    .into_iter()
                    .map(|made| self.made_arg(made, source))
                    .collect(),
            ),
            // Each element alone, in no order: the words are read as well,
            // and the word is one the guard does not spell out too.
            BraceSpelling::Alone(words) => {
                self.split.unspelled(Some(source));
                Some(
                    words
                        .into_iter()
                        .map(|made| self.made_arg(made, source))
                        .collect(),
                )
            }
            // The command is read as written, and a word the guard cannot
            // read is no word it can call safe.
            BraceSpelling::Unknown => {
                self.split.unspelled(Some(source));
                Some(vec![Arg::Unknown(source.to_string())])
            }
        }
    }

    /// Returns one word of a spelled-out brace word, read as a word of the line.
    ///
    /// A dynamic part makes it a template. A `~+` is `$PWD`. A `~` is dynamic
    /// once the line sets `HOME`.
    fn made_arg(&self, made: BraceWord, source: &str) -> Arg {
        let BraceWord { text, hole, runs } = made;
        if hole {
            return Arg::Template {
                text,
                source: source.into(),
                runs,
            };
        }
        if let Some(rest) = text
            .strip_prefix("~+")
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        {
            return match self.variable("$PWD") {
                Arg::Known(pwd) => Arg::Known(format!("{pwd}{rest}")),
                _ if rest.is_empty() => Arg::Unknown(text),
                _ => Arg::Template {
                    text: format!("{OPAQUE}{rest}"),
                    source: source.into(),
                    runs: false,
                },
            };
        }
        if text.starts_with('~') && self.split.is_reassigned("HOME") {
            Arg::Unknown(text)
        } else {
            Arg::Known(text)
        }
    }

    /// Returns where the word that starts at `start` ends.
    ///
    /// It also says how many nodes `after` it take part.
    ///
    /// So far the word ends at `end`. While it holds a bare `{` that is not
    /// closed, the nodes that touch it are the rest of it. The grammar cuts a
    /// word that has a substitution in backticks inside a list, or an escape
    /// after its `{`.
    pub(super) fn word_end(&self, start: usize, end: usize, after: &[Node<'_>]) -> WordEnd {
        let mut open = bare_balance(source_text::slice(self.source, start..end));
        let (mut end, mut joined) = (end, 0);
        while open > 0 {
            let Some(next) = after.get(joined).filter(|next| next.start_byte() == end) else {
                break;
            };
            open += bare_balance(unit::text(next, self.source));
            end = next.end_byte();
            joined += 1;
        }
        WordEnd { end, joined }
    }

    /// Returns the argument at `node`, read as the words the shell makes of it.
    ///
    /// It comes with its place in `args`.
    ///
    /// The grammar cuts in two a word that is a substitution in backticks
    /// inside a list. The first part has the list's `{` unclosed
    /// (`{a,`x`}`). The nodes that touch it are the same word, read as one.
    /// So the reading takes the arguments of all of them.
    pub(super) fn spelled(
        &mut self,
        node: Node<'_>,
        after: &[Node<'_>],
        at: usize,
    ) -> (usize, Option<Alt>) {
        let chain = cut_chain(node, self.source);
        let WordEnd { end, joined } = self.word_end(
            node.start_byte(),
            chain.end,
            after.get(chain.joined..).unwrap_or_default(),
        );
        let count = 1 + joined;
        let reading = if self.zsh_reading(node).is_some() {
            BraceReading::ZshElements
        } else {
            BraceReading::Spelled
        };
        let range = node.start_byte()..end;
        let Some(args) = self.spelled_words(range.clone(), reading) else {
            return (end, None);
        };
        let spots = args
            .iter()
            .map(|word| self.spot(range.clone(), word, WordSpan::Part))
            .collect();
        (
            end,
            Some(Alt {
                at,
                count,
                args,
                spots,
            }),
        )
    }

    /// Collects the characters of the word at `node` into `chars`.
    ///
    /// Each comes with whether the shell reads it as written.
    ///
    /// An escaped or quoted character is itself. So is what an expansion gives:
    /// in `$PWD/.gi#t`, zsh does not read the value as a pattern, but the rest
    /// of the word still is one. An expansion with a dynamic value stands as
    /// one character that is itself, and sets `unknown`. The answer is `None`
    /// for a word of another kind.
    pub(super) fn word_chars(
        &self,
        node: Node<'_>,
        chars: &mut Vec<QuotedChar>,
        unknown: &mut bool,
    ) -> Option<()> {
        let source = unit::text(&node, self.source);
        match node.kind() {
            node_kinds::WORD | node_kinds::NUMBER => {
                let mut escaped = false;
                for c in source.chars() {
                    if escaped {
                        chars.push(QuotedChar::quoted(c));
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else {
                        chars.push(QuotedChar::bare(c));
                    }
                }
            }
            node_kinds::RAW_STRING
            | node_kinds::STRING
            | node_kinds::SIMPLE_EXPANSION
            | node_kinds::EXPANSION
            | node_kinds::COMMAND_SUBSTITUTION
            | node_kinds::ARITHMETIC_EXPANSION => {
                if let Arg::Known(text) = self.arg(node) {
                    chars.extend(text.chars().map(QuotedChar::quoted));
                } else {
                    chars.push(QuotedChar::quoted('\0'));
                    *unknown = true;
                }
            }
            node_kinds::CONCATENATION => {
                let mut cursor = node.walk();
                for part in node.children(&mut cursor) {
                    if !part.is_named() {
                        return None;
                    }
                    self.word_chars(part, chars, unknown)?;
                }
            }
            _ => return None,
        }
        Some(())
    }

    /// Returns an argument's value, where its spelling gives it.
    pub(super) fn arg(&self, node: Node<'_>) -> Arg {
        if cut_after(node, self.source).is_some() {
            return self.cut_arg(node);
        }
        self.plain_arg(node)
    }

    /// Returns the word the grammar cut at a `$`, as the one word it is.
    ///
    /// See [`cut_after`].
    ///
    /// The parts of each piece stand side by side. The variable the `$` starts
    /// stands as a dynamic one. The word is a template when anything in it is.
    /// A piece that does not start with a variable's name makes the whole word
    /// dynamic.
    fn cut_arg(&self, node: Node<'_>) -> Arg {
        let end = cut_chain(node, self.source).end;
        let source = source_text::slice(self.source, node.start_byte()..end);
        let mut template = String::new();
        let mut runs = false;
        let mut piece = Some(node);
        let mut first = true;
        while let Some(part) = piece {
            let (text, hole) = match self.plain_arg(part) {
                Arg::Known(text) => (text, false),
                Arg::Template { text, runs, .. } => (text, runs),
                Arg::Unknown(_) | Arg::Input | Arg::Null => {
                    return Arg::Unknown(source.to_string())
                }
            };
            runs |= hole;
            if first {
                template.push_str(&text);
            } else {
                let Some(rest) = after_name(&text) else {
                    return Arg::Unknown(source.to_string());
                };
                template.push_str(OPAQUE);
                template.push_str(rest);
            }
            first = false;
            piece = cut_after(part, self.source);
        }
        Arg::Template {
            text: template,
            source: source.into(),
            runs,
        }
    }

    /// Returns one node's own reading, as the word it is.
    ///
    /// It pays no regard to a word the grammar cut it from (see [`Self::arg`]).
    fn plain_arg(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        match node.kind() {
            node_kinds::WORD | node_kinds::NUMBER => self.written_word(source),
            node_kinds::RAW_STRING => Arg::Known(
                source
                    .strip_prefix('\'')
                    .and_then(|inner| inner.strip_suffix('\''))
                    .unwrap_or(source)
                    .to_string(),
            ),
            node_kinds::STRING => self.string(node),
            // `'rm -rf '"$d"`: known text and expansions side by side. A
            // value only when every part is; otherwise a template, which a
            // script can still be read from.
            node_kinds::CONCATENATION => self.concatenation(node, source),
            node_kinds::SIMPLE_EXPANSION | node_kinds::EXPANSION => self.variable(source),
            node_kinds::COMMAND_NAME => match node.named_child(0) {
                Some(child) => self.arg(child),
                None => Arg::Unknown(source.to_string()),
            },
            _ => Arg::Unknown(source.to_string()),
        }
    }

    /// Returns a word or number as written: `~+` read as `$PWD`, and `~` as `$HOME`.
    fn written_word(&self, source: &str) -> Arg {
        // `~+` is `$PWD`, and read as `$PWD` is (see `variable`).
        if let Some(rest) = source
            .strip_prefix("~+")
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        {
            let rest = unescape(rest);
            return match self.variable("$PWD") {
                Arg::Known(pwd) => Arg::Known(format!("{pwd}{rest}")),
                _ if rest.is_empty() => Arg::Unknown(source.to_string()),
                _ => Arg::Template {
                    text: format!("{OPAQUE}{rest}"),
                    source: source.into(),
                    runs: false,
                },
            };
        }
        let value = unescape(source);
        // `~` is `$HOME`: once the line sets `HOME`, it is unknown.
        if value.starts_with('~') && self.split.is_reassigned("HOME") {
            Arg::Unknown(source.to_string())
        } else {
            Arg::Known(value)
        }
    }

    /// Returns a concatenation: known text and expansions side by side, as in
    /// `'rm -rf '"$d"`.
    fn concatenation(&self, node: Node<'_>, source: &str) -> Arg {
        let mut value = String::new();
        let mut template = String::new();
        let mut partial = false;
        let mut runs = false;
        let mut cursor = node.walk();
        for part in node.children(&mut cursor) {
            if !part.is_named() {
                if self.dashed_pid(part, &value) {
                    partial = true;
                    template.push_str("$$");
                }
                continue;
            }
            match self.arg(part) {
                Arg::Known(text) => {
                    value.push_str(&text);
                    template.push_str(&text);
                }
                Arg::Template {
                    text, runs: hole, ..
                } => {
                    partial = true;
                    runs |= hole;
                    template.push_str(&text);
                }
                Arg::Unknown(_) | Arg::Input | Arg::Null
                    if matches!(
                        part.kind(),
                        node_kinds::SIMPLE_EXPANSION
                            | node_kinds::EXPANSION
                            | node_kinds::COMMAND_SUBSTITUTION
                    ) =>
                {
                    partial = true;
                    runs |= runs_command(part);
                    template.push_str(OPAQUE);
                }
                Arg::Unknown(_) | Arg::Input | Arg::Null => {
                    return Arg::Unknown(source.to_string())
                }
            }
        }
        if partial {
            Arg::Template {
                text: template,
                source: source.into(),
                runs,
            }
        } else {
            Arg::Known(value)
        }
    }

    /// Whether `part` is a `$$` after dashes alone, such as `-$$`.
    ///
    /// The `part` is a part of a concatenation the grammar left unnamed.
    /// Another example is `kill -- -$$`. The `before` text is the text before
    /// it.
    ///
    /// It is the shell's own process id, which `kill` reads as its own
    /// process group. After other text (`/tmp/x$$`) it only names a file,
    /// and is left as it was read.
    fn dashed_pid(&self, part: Node<'_>, before: &str) -> bool {
        unit::text(&part, self.source) == "$$"
            && !before.is_empty()
            && before.bytes().all(|b| b == b'-')
    }

    /// Returns a double-quoted string: its text with the variables the guard can name
    /// put in.
    ///
    /// Anything else expanded inside makes it a template. That is the text
    /// with each such expansion replaced by an opaque variable. It is not a
    /// value, but it can be read as a script. The expansion's own source is
    /// not kept. A `$(…)` in it is read where it stands. Reading it again in
    /// the script would double the work at each level of nesting.
    pub(super) fn string(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        let start = node.start_byte() + 1;
        let end = node.end_byte().saturating_sub(1).max(start);
        let mut value = String::new();
        let mut template = String::new();
        let mut partial = false;
        let mut runs = false;
        let mut at = start;
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            let gap = unescape_quoted(source_text::slice(self.source, at..child.start_byte()));
            value.push_str(&gap);
            template.push_str(&gap);
            let written = unit::text(&child, self.source);
            match child.kind() {
                node_kinds::STRING_CONTENT => {
                    let text = unescape_quoted(written);
                    value.push_str(&text);
                    template.push_str(&text);
                }
                node_kinds::SIMPLE_EXPANSION | node_kinds::EXPANSION => {
                    match self.variable(written) {
                        Arg::Known(text) => {
                            value.push_str(&text);
                            template.push_str(&text);
                        }
                        Arg::Unknown(_) | Arg::Template { .. } | Arg::Input | Arg::Null => {
                            partial = true;
                            runs |= runs_command(child);
                            template.push_str(OPAQUE);
                        }
                    }
                }
                _ => {
                    partial = true;
                    runs |= runs_command(child);
                    template.push_str(OPAQUE);
                }
            }
            at = child.end_byte();
        }
        let rest = unescape_quoted(source_text::slice(self.source, at..end));
        value.push_str(&rest);
        template.push_str(&rest);
        if partial {
            Arg::Template {
                text: template,
                source: source.into(),
                runs,
            }
        } else {
            Arg::Known(value)
        }
    }

    /// Returns `$HOME`, `${HOME}`, `$PWD` or `$TMPDIR` as a path the resolver
    /// reads.
    ///
    /// That is so unless the line sets them, or, for `$PWD`, moves to a name
    /// that may hold code. Any other variable is dynamic.
    pub(super) fn variable(&self, source: &str) -> Arg {
        let name = source
            .strip_prefix("${")
            .and_then(|rest| rest.strip_suffix('}'))
            .or_else(|| source.strip_prefix('$'))
            .filter(|name| !self.split.is_reassigned(name));
        match name {
            Some("HOME") => Arg::Known("~".to_string()),
            // After a `cd` to a name the line chose that may hold code, `$PWD`
            // is that name. Such names are `d$(rm -rf ~)`, or a dynamic one. It
            // is text a `PS4` or `BASH_ENV` expands again.
            Some("PWD") if self.split.pwd_is_plain() => Arg::Known(".".to_string()),
            Some("TMPDIR") => Arg::Known("/tmp".to_string()),
            _ => Arg::Unknown(source.to_string()),
        }
    }
}
