//! Splitting a POSIX shell line (`sh`, `bash`, `zsh`) with tree-sitter-bash.

use std::ops::Range;
use std::rc::Rc;

use tree_sitter::Node;

use crate::brace::{self, Made, Spelled};
use crate::dotglob;
use crate::extended::{self, Reading};
use crate::launch;
use crate::startup;
use crate::unit::{self, Arg, Attributes, Defining, Flag, OpensFrom, Split, Stage, Unit, Written};
use crate::{Rule, Shell};

mod fork_bomb;
mod values;

pub(crate) fn split(split: &mut Split, text: &str, depth: usize) {
    let joined = join_continuations(text, split.placing.is_some());
    let edits = if split.placing.is_some() {
        joined.edits(text)
    } else {
        Vec::new()
    };
    split.begin_text(text, &[(&joined.text, edits)]);
    read(split, &joined, depth);
    split.end_text();
}

/// Read `joined`, a line with its backslash-newlines joined, into `split`.
fn read(split: &mut Split, joined: &Joined, depth: usize) {
    let Joined {
        text,
        marks,
        near,
        open,
        ..
    } = joined;
    let (text, near, open) = (text.as_str(), *near, *open);
    // The grammar ends such a here-document at the near line, where the shell
    // does not: what the program reads is not what the guard reads.
    if near {
        split.problem(
            Rule::Unreadable,
            "has a here-document line that is only near its delimiter",
            None,
        );
    }
    let language = tree_sitter_bash::LANGUAGE.into();
    let Some(tree) = unit::parse(split, text, &language, unit::Recovery::Counted) else {
        return;
    };
    split.note_grammar(depth, &tree);
    split.text_read(!tree.root_node().has_error());
    // The grammar may read quotes that never close, and then says so; if it
    // does not, the scan above has misread the text, and what follows its
    // stopping place was not joined.
    if open && !tree.root_node().has_error() {
        split.problem(
            Rule::Unreadable,
            "has quotes or a substitution that never close",
            None,
        );
    }
    let mut walker = Walker {
        source: text,
        marks,
        depth,
        split,
        redirected: None,
        lost: None,
        last_command: 0..0,
        tail_of: Vec::new(),
        tail: None,
        unstaged: None,
        sets: std::collections::HashMap::new(),
        functions: std::collections::HashSet::new(),
        chained: std::collections::HashMap::new(),
        negations: std::collections::HashMap::new(),
        arithmetic: std::collections::HashMap::new(),
        chain: None,
        contexts: Vec::new(),
        awaiting: false,
        files: std::collections::HashMap::new(),
        opened: std::collections::HashMap::new(),
        gaps: std::collections::HashMap::new(),
        statement_redirects: None,
        counters: std::cell::OnceCell::new(),
    };
    // One walk of the tree finds the variables the line sets and the values
    // it gives them.
    let (names, looped, unread) = assigned(tree.root_node(), text, |node| walker.note_value(node));
    walker.noted();
    walker.split.declares_unread |= unread;
    for name in names {
        walker.split.reassign(&name);
    }
    for name in looped {
        walker.split.loop_variable(&name);
    }
    if walker.split.kept.on {
        environment(walker.split, tree.root_node(), text);
    }
    // A comment right after an escaped blank is the grammar's: to the shell
    // the `#` is inside a word, and what follows it runs.
    if comment_after_escaped_blank(tree.root_node(), text) {
        walker.split.read_as_two(None);
    }
    // A redirect is a redirect only where a `<` or a `>` is.
    if text.contains(['<', '>']) {
        walker.gaps = dropped_dashes(tree.root_node(), text);
    }
    walker.walk(tree.root_node(), None, 0);
    // `repeat 3` with no statement after it: zsh refuses the line.
    if walker.awaiting {
        walker.split.problem(
            Rule::Unreadable,
            "repeats a body that cannot be read",
            Some("repeat"),
        );
    }
    walker.fork_bombs(tree.root_node());
    walker.split.last_read = walker.last_command.clone();
}

/// Whether a character may stand in a zsh glob qualifier the guard reads:
/// the file tests and flags, digits for `m`, `u` and the like, `^` to
/// negate, `-` to follow links, `,` to separate. Not `e` (runs a string),
/// `+` (runs a function), `P` (adds a string it holds as a word before each
/// match: `*(DP./usr.)` is `/usr` and every name), `:` (a modifier), `[` (a
/// subscript) or anything that can hold a substitution.
fn qualifier_char(c: char) -> bool {
    (c.is_ascii_alphanumeric() && !"eP".contains(c)) || ".^/@=%*,-".contains(c)
}

/// How many characters of `rest`, the text after a `(`, make a zsh glob
/// qualifier that holds `D` (`*git(D)`, `*(.D)`), the `)` included. `word` is
/// the text in front of the `(`, back to the last space: it must end a word,
/// so not a space or what makes `$(`, `<(`, `>(`, `((`, `a=(`, `+(` and `!(`
/// something else. The `)` must end the word too.
///
/// A word that holds `^`, `#`, or a `~` that does not start it is left as it
/// is: with `extendedglob` they are operators, and `^x(D)`, `*git~x(D)` and
/// `.#git(D)` match `.git`, which a guard that reads them as plain text
/// would not see.
///
/// `word` gives the last character of the word and whether it holds one of
/// those operators; it is asked only once `rest` is a qualifier, and kept as
/// the text grows (see [`Word`]), so a line of many `(` in one long word is
/// not read back to its start at each.
fn qualifier(word: impl FnOnce() -> (Option<char>, bool), rest: &[char]) -> Option<usize> {
    // The body is qualifier characters only, so the scan for its `)` stops
    // at the first other one.
    let end = rest.iter().position(|c| !qualifier_char(*c))?;
    let body = &rest[..end];
    let ends = rest
        .get(end + 1)
        .is_none_or(|next| next.is_whitespace() || ";&|)<>".contains(*next));
    if rest[end] != ')' || !ends || !body.contains(&'D') {
        return None;
    }
    let (last, operators) = word();
    last.filter(|c| !c.is_whitespace() && !"$<>=(;&|{}`!+@)".contains(*c))?;
    (!operators).then_some(end + 1)
}

/// The last word of a text that only grows, the part after its last space,
/// as [`qualifier`] reads it: each part added is looked through once.
#[derive(Default)]
struct Word {
    /// How much of the text has been looked through.
    seen: usize,
    /// Whether the word has started (a character after the last space).
    started: bool,
    /// Its last character.
    last: Option<char>,
    /// Whether it holds `^` or `#`, or a `~` that does not start it.
    operators: bool,
}

impl Word {
    fn of(&mut self, text: &str) -> (Option<char>, bool) {
        for c in text.get(self.seen..).unwrap_or_default().chars() {
            if c.is_whitespace() {
                *self = Self {
                    last: Some(c),
                    ..Self::default()
                };
            } else {
                self.operators |= c == '^' || c == '#' || (c == '~' && self.started);
                self.started = true;
                self.last = Some(c);
            }
        }
        self.seen = text.len();
        (self.last.filter(|_| self.started), self.operators)
    }
}

/// `text` with each backslash-newline taken out, as the shell does before
/// it reads a line (`r\<newline>m` is `rm`), except inside single quotes,
/// comments and the bodies of here-documents with a quoted delimiter, where
/// it stays. Such a body is copied as it is, so a quote in it (`don't`)
/// cannot leave the rest of the line looking quoted. The body of an unquoted
/// delimiter is fed to the shell as the inside of a double-quoted word: a
/// backslash-newline in it is joined, before the body is expanded. A line that
/// took one in and is, or is near, the delimiter (joined, or in any piece) is
/// refused: bash, sh and zsh compare the joined line, dash and ksh do not, so
/// they disagree on where the body ends. With `<<-` the tabs of the line that
/// goes on stay, as in every shell.
///
/// It also takes out zsh's `(D)` glob qualifier (see [`qualifier`]), which
/// the grammar cannot read: `rm -rf *git(D)` becomes `rm -rf *git`. Each is
/// given back as the offset in the new text where it was, the end of its
/// word, for [`Walker::qualified`]. `keep` says what it took out is kept
/// too ([`Joined::cuts`]), for the ranges of the line's findings.
fn join_continuations(text: &str, keep: bool) -> Joined {
    let chars: Vec<char> = text.chars().collect();
    let mut marks = Vec::new();
    // What was taken out, as where in `joined` and which characters of
    // `text` (see [`Joined::cuts`]).
    let mut cuts: Vec<(usize, Range<usize>)> = Vec::new();
    // Whether a body has a line only near its delimiter (see
    // [`near_delimiter`]).
    let mut near = false;
    // Whether quotes or a substitution never close: a shell refuses such
    // text, so the scan has misread it, and what follows was not joined.
    let mut open = false;
    let mut joined = String::with_capacity(text.len());
    // The cuts of the bodies of here-documents, as they are read.
    let mut all = Vec::new();
    let (mut single, mut double) = (false, false);
    // Whether the open single quotes are `$'…'`, where a backslash escapes the
    // next character, so `\'` does not end them.
    let mut ansi = false;
    // The `$(…)`, `$((…))`, `((…))` and backticks open at this point, each
    // with whether it sits in double quotes: inside one the quoting starts
    // afresh, so a here-document in `"$(psql <<'EOF' …)"` is a here-document.
    let mut subs: Vec<(Sub, bool)> = Vec::new();
    // Here-documents opened on the current line, read from the next one:
    // each delimiter, whether `<<-` lets it be indented with tabs, and
    // whether the word had a quote or a backslash (a body fed as it is).
    let mut bodies: Vec<(String, bool, bool)> = Vec::new();
    // The last word of `joined` (see [`qualifier`]).
    let mut word = Word::default();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        at += 1;
        if single {
            joined.push(c);
            if ansi && c == '\\' {
                if let Some(&next) = chars.get(at) {
                    joined.push(next);
                    at += 1;
                }
            } else {
                single = c != '\'';
            }
            continue;
        }
        let in_brace = matches!(subs.last(), Some((Sub::Brace, _)));
        // zsh's `(D)` glob qualifier at the end of a word.
        if c == '(' && !double {
            let rest = chars.get(at..).unwrap_or_default();
            if let Some(length) = qualifier(|| word.of(&joined), rest) {
                if keep {
                    cuts.push((joined.len(), at - 1..at + length));
                }
                at += length;
                marks.push(joined.len());
                continue;
            }
        }
        match c {
            '\\' => match chars.get(at) {
                Some('\n') => {
                    if keep {
                        cuts.push((joined.len(), at - 1..at + 1));
                    }
                    at += 1;
                }
                Some(&next) => {
                    joined.push(c);
                    joined.push(next);
                    at += 1;
                }
                None => joined.push(c),
            },
            '\'' if !double => {
                single = true;
                ansi = ansi_quote(&joined);
                joined.push(c);
            }
            '"' => {
                double = !double;
                joined.push(c);
            }
            // Arithmetic, `$((…))`: a `<<` in it is a shift.
            '$' if chars.get(at) == Some(&'(') && chars.get(at + 1) == Some(&'(') => {
                joined.push_str("$((");
                at += 2;
                subs.push((Sub::Arith(2), double));
                double = false;
            }
            // A substitution: outside the quotes of the line around it.
            '$' if chars.get(at) == Some(&'(') => {
                joined.push_str("$(");
                at += 1;
                subs.push((Sub::Paren(1), double));
                double = false;
            }
            // A `${…}`: a parenthesis in it (`${x/(/y}`, `${x%(*}`) is text,
            // not the end of the substitution around it. The quotes in it
            // are the ones of the word around it, so it ends at a `}` in the
            // same state.
            '$' if chars.get(at) == Some(&'{') => {
                joined.push_str("${");
                at += 1;
                subs.push((Sub::Brace, double));
            }
            '}' if matches!(subs.last(), Some((Sub::Brace, outer)) if *outer == double) => {
                joined.push(c);
                subs.pop();
            }
            // Arithmetic, `((…))`, unless already in some.
            '(' if !double
                && !in_brace
                && chars.get(at) == Some(&'(')
                && !matches!(subs.last(), Some((Sub::Arith(_), _))) =>
            {
                joined.push_str("((");
                at += 1;
                subs.push((Sub::Arith(2), double));
            }
            '`' => {
                joined.push(c);
                if let Some(&(Sub::Backtick, outer)) = subs.last() {
                    subs.pop();
                    double = outer;
                } else {
                    subs.push((Sub::Backtick, double));
                    double = false;
                }
            }
            '(' if !double && !in_brace => {
                if let Some((Sub::Paren(depth) | Sub::Arith(depth), _)) = subs.last_mut() {
                    *depth += 1;
                }
                joined.push(c);
            }
            ')' if !double && !in_brace => {
                joined.push(c);
                if let Some((Sub::Paren(depth) | Sub::Arith(depth), outer)) = subs.last_mut() {
                    *depth = depth.saturating_sub(1);
                    if *depth == 0 {
                        double = *outer;
                        subs.pop();
                    }
                }
            }
            '#' if !double
                && !in_brace
                && joined
                    .chars()
                    .last()
                    .is_none_or(|before| before.is_whitespace() || ";&|()<>".contains(before)) =>
            {
                joined.push(c);
                while let Some(&next) = chars.get(at).filter(|next| **next != '\n') {
                    joined.push(next);
                    at += 1;
                }
            }
            // A `<<` in arithmetic is a shift (`$((1<<2))`), but the shell
            // reads `$((cat <<EOF` and the like as a subshell with a
            // here-document: a word and the end of the line after it could be
            // either, and is not guessed at.
            '<' if !double
                && !in_brace
                && chars.get(at) == Some(&'<')
                && matches!(subs.last(), Some((Sub::Arith(_), _))) =>
            {
                near |= ends_like_heredoc_start(chars.get(at + 1..).unwrap_or_default());
                joined.push(c);
            }
            // `<<WORD` (not `<<<`): a here-document whose body starts on
            // the next line.
            '<' if !double
                && !in_brace
                && chars.get(at) == Some(&'<')
                && chars.get(at + 1) != Some(&'<')
                && at.checked_sub(2).and_then(|before| chars.get(before)) != Some(&'<') =>
            {
                joined.push_str("<<");
                at += 1;
                let tabs = chars.get(at) == Some(&'-');
                if tabs {
                    joined.push('-');
                    at += 1;
                }
                while let Some(&space) = chars.get(at).filter(|c| **c == ' ' || **c == '\t') {
                    joined.push(space);
                    at += 1;
                }
                // The word: a quoted part is read through its closing quote
                // (`<<'E;F'` is `E;F`), the rest stops at a space or an
                // operator.
                let mut word = String::new();
                let mut quoted = false;
                while let Some(&next) = chars.get(at) {
                    if next.is_whitespace() || ";&|<>()".contains(next) {
                        break;
                    }
                    joined.push(next);
                    at += 1;
                    quoted |= matches!(next, '\\' | '\'' | '"');
                    match next {
                        '\\' => {
                            if let Some(&escaped) = chars.get(at).filter(|c| **c != '\n') {
                                joined.push(escaped);
                                word.push(escaped);
                                at += 1;
                            }
                        }
                        '\'' | '"' => {
                            let mut closed = false;
                            while let Some(&inner) = chars.get(at) {
                                joined.push(inner);
                                at += 1;
                                if inner == next {
                                    closed = true;
                                    break;
                                }
                                if inner == '\\' && next == '"' {
                                    if let Some(&escaped) = chars.get(at) {
                                        joined.push(escaped);
                                        word.push(escaped);
                                        at += 1;
                                    }
                                    continue;
                                }
                                word.push(inner);
                            }
                            // A quote that never closes is not a word the
                            // shell would take.
                            open |= !closed;
                        }
                        _ => word.push(next),
                    }
                }
                if !word.is_empty() {
                    bodies.push((word, tabs, quoted));
                }
            }
            '\n' if !double && !bodies.is_empty() => {
                joined.push('\n');
                for (delimiter, tabs, quoted) in std::mem::take(&mut bodies) {
                    while at < chars.len() {
                        let mut line = String::new();
                        // Where in `line` each backslash-newline was taken
                        // out: the pieces of the physical lines.
                        let mut cuts: Vec<usize> = Vec::new();
                        // The same, for the line's [`Joined::cuts`].
                        let mut taken = Vec::new();
                        while let Some(&c) = chars.get(at).filter(|c| **c != '\n') {
                            at += 1;
                            if c != '\\' || quoted {
                                line.push(c);
                            } else if let Some(&next) = chars.get(at) {
                                // An unquoted body: a backslash-newline is
                                // joined, any other escape (`\\`) is kept
                                // whole, so `\\<newline>` is not one. The
                                // tabs of the line that goes on stay, also
                                // with `<<-`: shells keep them.
                                at += 1;
                                if next == '\n' {
                                    cuts.push(line.len());
                                    if keep {
                                        taken.push((joined.len() + line.len(), at - 2..at));
                                    }
                                } else {
                                    line.push(c);
                                    line.push(next);
                                }
                            } else {
                                line.push(c);
                            }
                        }
                        joined.push_str(&line);
                        all.extend(taken);
                        if at < chars.len() {
                            joined.push('\n');
                            at += 1;
                        }
                        let content = if tabs {
                            line.trim_start_matches('\t')
                        } else {
                            line.as_str()
                        };
                        // A line that took in a backslash-newline: bash, sh
                        // and zsh join it before they compare it with the
                        // delimiter, dash and ksh do not (and then end the
                        // body at a piece that is the delimiter). If the
                        // joined line or any piece is, or is near, the
                        // delimiter, the shells disagree on where the body
                        // ends, so the line is refused.
                        if !cuts.is_empty() {
                            let mut start = 0;
                            let mut pieces = Vec::new();
                            for cut in cuts.iter().copied().chain([line.len()]) {
                                pieces.push(line.get(start..cut).unwrap_or_default());
                                start = cut;
                            }
                            near |= near_delimiter(content, &delimiter)
                                || pieces.iter().any(|piece| near_delimiter(piece, &delimiter));
                        }
                        if content == delimiter {
                            break;
                        }
                        near |= near_delimiter(content, &delimiter);
                    }
                }
            }
            _ => joined.push(c),
        }
    }
    open |= single || double || !subs.is_empty();
    cuts.extend(all);
    cuts.sort_by_key(|(at, _)| *at);
    Joined {
        text: joined,
        marks,
        near,
        open,
        cuts,
    }
}

/// A line with its backslash-newlines joined (see [`join_continuations`]).
struct Joined {
    text: String,
    /// Where a `(D)` glob qualifier was taken out.
    marks: Vec<usize>,
    /// Whether a here-document has a line only near its delimiter.
    near: bool,
    /// Whether quotes or a substitution never close.
    open: bool,
    /// What was taken out, in order: where in `text` (the bytes before it),
    /// and which characters of the line it was given.
    cuts: Vec<(usize, Range<usize>)>,
}

impl Joined {
    /// The cuts as edits of `line`, the text it was made of, in bytes.
    fn edits(&self, line: &str) -> Vec<crate::located::Edit> {
        if self.cuts.is_empty() {
            return Vec::new();
        }
        // The byte each character of the line starts at, and its end.
        let starts: Vec<usize> = line
            .char_indices()
            .map(|(at, _)| at)
            .chain(std::iter::once(line.len()))
            .collect();
        let edits: Vec<crate::located::Edit> = self
            .cuts
            .iter()
            .filter_map(|(at, chars)| {
                let old = *starts.get(chars.start)?..*starts.get(chars.end)?;
                Some(crate::located::Edit { old, new: *at..*at })
            })
            .collect();
        crate::located::verified(line, &self.text, edits)
    }
}

/// An open `$(…)`, `$((…))` or `((…))` (with the depth of the parentheses in
/// it) or backtick, see [`join_continuations`].
#[derive(Clone, Copy)]
enum Sub {
    Paren(usize),
    Arith(usize),
    Backtick,
    /// A `${…}`, in which a parenthesis is not counted.
    Brace,
}

/// Whether the quote that follows `before` opens `$'…'`: a `$` that is not
/// escaped and does not pair with another (`$$'` is the process id and a plain
/// quote). A backslash in `$'…'` escapes the next character.
fn ansi_quote(before: &str) -> bool {
    let dollars = before.chars().rev().take_while(|c| *c == '$').count();
    let rest = &before[..before.len() - dollars];
    let slashes = rest.chars().rev().take_while(|c| *c == '\\').count();
    let unescaped = if slashes % 2 == 1 {
        dollars.saturating_sub(1)
    } else {
        dollars
    };
    unescaped % 2 == 1
}

/// Whether `rest`, the text after a `<<` in arithmetic, has the look of a
/// here-document's start: an optional `-`, one word, then the end of the line.
fn ends_like_heredoc_start(rest: &[char]) -> bool {
    let mut rest = rest.iter().peekable();
    rest.next_if(|c| **c == '-');
    while rest.next_if(|c| **c == ' ' || **c == '\t').is_some() {}
    let mut word = 0;
    while rest
        .next_if(|c| !c.is_whitespace() && !";&|<>()".contains(**c))
        .is_some()
    {
        word += 1;
    }
    while rest.next_if(|c| **c == ' ' || **c == '\t').is_some() {}
    word > 0 && rest.next() == Some(&'\n')
}

/// Whether a line of a here-document's body is only near its delimiter: the
/// shell ends the body at a line that is exactly the delimiter (for `<<-`,
/// after its leading tabs), but the grammar also ends it at ` EOF`, `EOF `,
/// `EOF #…` and `EOF ;…`. The line's first word, without spaces, quotes and
/// backslashes, is the delimiter while the line is not. A line that is the
/// delimiter in quotes or with a backslash (`'EOF'`) ends the body for
/// neither the grammar nor the shell, but is refused too: it is no body
/// anyone writes, and one rule is simpler than two.
fn near_delimiter(line: &str, delimiter: &str) -> bool {
    let word = line
        .trim_start()
        .split(|c: char| c.is_whitespace() || ";&|()<>#".contains(c))
        .next()
        .unwrap_or_default();
    word.replace(['\'', '"', '\\'], "") == delimiter
}

/// The code of each backtick substitution in the body of an unquoted
/// here-document, which the shell runs and the grammar does not read. `skip`
/// are the byte ranges of the parts of the body the grammar read itself (a
/// `$(…)`, a `${…}`): a backtick in them is theirs. The shell takes the first
/// backtick that no backslash escapes as the end, whatever quotes lie between,
/// and then takes one backslash off `\``, `\\` and `\$` in what it found
/// (`\` and any other character stay). Shells differ on `\"`: bash keeps the
/// backslash, dash takes it off (its body is read as the inside of double
/// quotes, where `"` is special). A code that holds one is returned twice,
/// once for each reading, so that what either shell runs is judged. `None`
/// when a backtick never closes, which a shell refuses. With `strips` (`<<-`)
/// the tabs at the start of each line after the first are taken off, since
/// the shell strips them from the body before it reads any code in it.
fn backtick_codes(body: &str, skip: &[Range<usize>], strips: bool) -> Option<Vec<String>> {
    let bytes = body.as_bytes();
    let mut codes = Vec::new();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        if let Some(part) = skip.iter().find(|part| part.contains(&at)) {
            at = part.end;
            continue;
        }
        match byte {
            b'\\' => at += 2,
            b'`' => {
                // The code with a backslash kept before `"` (bash) and taken
                // off (dash).
                let mut code = Vec::new();
                let mut dash = Vec::new();
                at += 1;
                loop {
                    match bytes.get(at)? {
                        b'`' => break,
                        b'\\' => {
                            let next = *bytes.get(at + 1)?;
                            if matches!(next, b'`' | b'\\' | b'$') {
                                code.push(next);
                                dash.push(next);
                                at += 2;
                            } else if next == b'"' {
                                code.extend_from_slice(b"\\\"");
                                dash.push(b'"');
                                at += 2;
                            } else {
                                code.push(b'\\');
                                dash.push(b'\\');
                                at += 1;
                            }
                        }
                        other => {
                            code.push(*other);
                            dash.push(*other);
                            at += 1;
                        }
                    }
                }
                at += 1;
                let mut readings = vec![String::from_utf8(code).ok()?];
                if dash != readings[0].as_bytes() {
                    readings.push(String::from_utf8(dash).ok()?);
                }
                for code in readings {
                    codes.push(if strips {
                        code.split('\n')
                            .enumerate()
                            .map(|(line, text)| {
                                if line == 0 {
                                    text
                                } else {
                                    text.trim_start_matches('\t')
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        code
                    });
                }
            }
            _ => at += 1,
        }
    }
    Some(codes)
}

/// The node the grammar cut the word `node` is the first piece of: a word
/// that holds an expansion and then, after more text, a variable's `$`
/// followed by a name and more text is read as a concatenation that ends in
/// that bare `$` and, as the next node that touches it, a word that starts
/// with the variable's name. The shell reads them as one word. The word may
/// be an argument, a command's name, the value of a variable the command sets
/// or a redirect's file: the piece after the last two is the command's name,
/// and after a name, the first argument.
fn cut_after<'t>(node: Node<'t>, source: &str) -> Option<Node<'t>> {
    let node = match node.kind() {
        "command_name" => node.named_child(0)?,
        "variable_assignment" => node.child_by_field_name("value")?,
        "file_redirect" => {
            let mut cursor = node.walk();
            let last = node
                .children_by_field_name("destination", &mut cursor)
                .last();
            last?
        }
        "herestring_redirect" => {
            let mut cursor = node.walk();
            let last = node.named_children(&mut cursor).last();
            last?
        }
        _ => node,
    };
    if node.kind() != "concatenation" {
        return None;
    }
    let last = node.child(u32::try_from(node.child_count().checked_sub(1)?).ok()?)?;
    if last.is_named() || last.kind() != "$" || last.end_byte() != node.end_byte() {
        return None;
    }
    let next = node.next_sibling().or_else(|| {
        let parent = node.parent()?;
        matches!(
            parent.kind(),
            "variable_assignment" | "file_redirect" | "herestring_redirect" | "command_name"
        )
        .then(|| parent.next_sibling())
        .flatten()
    })?;
    (next.start_byte() == node.end_byte()
        && matches!(
            next.kind(),
            "word" | "number" | "concatenation" | "command_name"
        )
        && after_name(unit::text(&next, source)).is_some())
    .then_some(next)
}

/// How many nodes after `node` are the rest of the word it starts (see
/// [`cut_after`]), and where the word ends.
fn cut_chain(node: Node<'_>, source: &str) -> (usize, usize) {
    let (mut joined, mut end, mut at) = (0, node.end_byte(), node);
    while let Some(next) = cut_after(at, source) {
        joined += 1;
        end = next.end_byte();
        at = next;
    }
    (joined, end)
}

/// Whether `node` is a piece the grammar cut off a word, the one after it.
fn cut_off(node: Node<'_>, source: &str) -> bool {
    node.prev_sibling()
        .and_then(|before| cut_after(before, source))
        .is_some_and(|next| next.id() == node.id())
}

/// Whether `name`, the name of the command `command`, is the piece the
/// grammar cut off the value of a variable the command sets or off the file of
/// a redirect before it. The node before it is found among the command's own
/// children, which costs no walk down the tree from its root.
fn cut_before(command: Node<'_>, name: Node<'_>, source: &str) -> bool {
    let mut cursor = command.walk();
    let before = command
        .children(&mut cursor)
        .take_while(|child| child.id() != name.id())
        .last();
    before
        .and_then(|before| cut_after(before, source))
        .is_some_and(|next| next.id() == name.id())
}

/// What follows the name of the variable a `$` ends the piece before starts
/// in `text`: a name, a digit or one of the signs a variable is named by.
/// `None` when `text` starts with none of them.
fn after_name(text: &str) -> Option<&str> {
    let mut chars = text.chars();
    let first = chars.next()?;
    if first.is_ascii_alphabetic() || first == '_' {
        let end = text
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(text.len());
        text.get(end..)
    } else if first.is_ascii_digit() || matches!(first, '@' | '?' | '#' | '*' | '!' | '-') {
        Some(chars.as_str())
    } else {
        None
    }
}

/// Whether `text` is a number the shell takes for a descriptor when it is
/// written right against a redirect: all ASCII digits, and one an `int` holds
/// (a longer one, `0x1` or `16#10` is a word like any other).
fn is_descriptor(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && text.parse::<i32>().is_ok()
}

/// Whether `word` is the number the grammar took into the redirect before it
/// that is the descriptor of the redirect after it, written right against it
/// (`0` in `bash 3< x.sh 0<&3`): the shell reads it as that redirect's own.
fn names_redirect(word: Node<'_>, source: &str) -> bool {
    is_descriptor(unit::text(&word, source))
        && source
            .get(word.end_byte()..)
            .is_some_and(|rest| rest.starts_with(['<', '>']))
}

/// The lone `-` words the grammar drops before each redirect that starts with
/// a digit (`python3 - 2>x foo` is the command `python3` and the redirect, the
/// `-` in no node), by the node id of the redirect: where each is in the text,
/// to be put back as a word of the command. `None` when other text that is in
/// no node stands there, which the guard does not know. A redirect that does
/// not start with a digit, or follows nothing but blanks, and a line
/// continued, has no entry.
///
/// The gap of a redirect is what lies between the end of the node before it
/// (its previous sibling) and its start. One walk of the tree with a cursor
/// finds all of them, keeping the end of the node last left at each level and
/// scanning each gap once: asking each node for its previous sibling walks
/// from its parent, which a long line pays for at each redirect.
fn dropped_dashes(
    root: Node<'_>,
    source: &str,
) -> std::collections::HashMap<usize, Option<Vec<Range<usize>>>> {
    let mut gaps = std::collections::HashMap::new();
    let mut cursor = root.walk();
    // The end of the node before the one the cursor is on, at its level.
    let mut before = None;
    loop {
        let node = cursor.node();
        if let Some(from) = before.filter(|_| {
            matches!(
                node.kind(),
                "file_redirect" | "herestring_redirect" | "heredoc_redirect"
            ) && source
                .get(node.start_byte()..)
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        }) {
            let dashes = gap_dashes(from, node.start_byte(), source);
            if dashes.as_ref().is_none_or(|dashes| !dashes.is_empty()) {
                gaps.insert(node.id(), dashes);
            }
        }
        if cursor.goto_first_child() {
            before = None;
            continue;
        }
        loop {
            before = Some(cursor.node().end_byte());
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return gaps;
            }
        }
    }
}

/// The lone `-` words in the text from `from`, the end of the node before a
/// redirect, to `to`, where the redirect starts (see [`dropped_dashes`]);
/// `None` when other text stands there.
fn gap_dashes(from: usize, to: usize, source: &str) -> Option<Vec<Range<usize>>> {
    let gap = source.get(from..to)?.as_bytes();
    let mut dashes = Vec::new();
    let mut at = 0;
    while at < gap.len() {
        let rest = gap.get(at..).unwrap_or_default();
        if rest.starts_with(b"\\\n") {
            at += 2;
        } else if rest.first().is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        } else {
            let len = rest
                .iter()
                .position(u8::is_ascii_whitespace)
                .unwrap_or(rest.len());
            if rest.get(..len) != Some(b"-") {
                return None;
            }
            dashes.push(from + at..from + at + 1);
            at += len;
        }
    }
    Some(dashes)
}

/// The words the grammar took into `redirect` that the shell reads as
/// arguments of the command (see [`Lost`]): after the first file of a file
/// redirect, which the grammar reads each word after the operator as, and
/// after the delimiter of a here-document on the line it starts (`rm <<EOF
/// -rf ~`). None for any other redirect.
fn lost_in<'t>(redirect: Node<'t>, source: &str) -> Vec<Node<'t>> {
    let mut cursor = redirect.walk();
    match redirect.kind() {
        "file_redirect" => redirect
            .children_by_field_name("destination", &mut cursor)
            .skip(1)
            .filter(|word| !cut_off(*word, source) && !names_redirect(*word, source))
            .collect(),
        "heredoc_redirect" => {
            let opened = redirect
                .named_children(&mut cursor)
                .find(|child| child.kind() == "heredoc_start")
                .map(|start| start.end_position().row);
            let mut cursor = redirect.walk();
            redirect
                .children_by_field_name("argument", &mut cursor)
                .filter(|word| opened.is_some_and(|row| word.start_position().row <= row))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Whether `name`, a command's name, holds a wildcard the shell expands
/// (`./*`, `??`, `[r]m`): one outside quotes, an expansion and a backslash.
/// The program is then the first name it matches, only known when it runs.
fn names_by_pattern(name: Node<'_>, source: &str) -> bool {
    let start = name.start_byte();
    let mut plain = unit::text(&name, source).as_bytes().to_vec();
    unit::for_each_node(name, |part| {
        if part.is_named() && !matches!(part.kind(), "command_name" | "concatenation" | "word") {
            let from = part.start_byte().saturating_sub(start);
            let to = part.end_byte().saturating_sub(start).min(plain.len());
            for byte in plain.get_mut(from..to).unwrap_or_default() {
                *byte = b'_';
            }
        }
    });
    let mut escaped = false;
    let mut unquoted = Vec::with_capacity(plain.len());
    for byte in plain {
        if escaped {
            escaped = false;
            unquoted.push(b'_');
        } else if byte == b'\\' {
            escaped = true;
        } else {
            unquoted.push(byte);
        }
    }
    unit::pattern(&String::from_utf8_lossy(&unquoted))
}

/// The command a redirect after `node` belongs to, when `node` is a list, a
/// pipeline or a negated command: the grammar puts the redirect on the whole
/// of it, and the shell on the last command (`a && b < f` redirects `b`).
/// `None` when `node` is not one of those, or ends in something else than a
/// plain command.
fn last_simple(node: Node<'_>) -> Option<Node<'_>> {
    if !matches!(node.kind(), "list" | "pipeline" | "negated_command") {
        return None;
    }
    let mut last = node;
    while matches!(last.kind(), "list" | "pipeline" | "negated_command") {
        let mut cursor = last.walk();
        last = last
            .named_children(&mut cursor)
            .filter(|child| child.kind() != "comment")
            .last()?;
    }
    (last.kind() == "command").then_some(last)
}

/// Whether `node` is a plain word, or holds only plain words and the
/// descriptor of a redirect: nothing in it runs when the shell expands it (no
/// substitution, expansion or here-document). A command and a redirect are
/// plain when each of their parts is.
fn plain(node: Node<'_>) -> bool {
    let kind = node.kind();
    // A word holds no part; a number may (`1$(x)`), and is then not plain.
    let parts = matches!(
        kind,
        "command" | "command_name" | "file_redirect" | "herestring_redirect"
    );
    if !parts && !matches!(kind, "word" | "raw_string" | "number" | "file_descriptor") {
        return false;
    }
    let mut cursor = node.walk();
    let plain = node
        .named_children(&mut cursor)
        .all(|part| parts && plain(part));
    plain
}

/// Whether `node`, the left side of a list, is a list of its own (`a && b &&
/// c` is `(a && b) && c`), or one a redirect on its last command wraps
/// (`a && b > log && c` is `(a && b > log) && c`, the redirect on `b`): its
/// commands are then part of the same list, whose body is walked first.
/// So is a pipeline whose first stage is such a list (`a && b 2>&1 | c && d`,
/// see [`Walker::unstaged`]).
fn heads_list(node: Node<'_>) -> bool {
    match node.kind() {
        "list" => true,
        "redirected_statement" => redirected_list(node).is_some(),
        "pipeline" => first_named(node).and_then(redirected_list).is_some(),
        _ => false,
    }
}

/// The list a redirect on its last command wraps, when `node` is one.
fn redirected_list(node: Node<'_>) -> Option<Node<'_>> {
    (node.kind() == "redirected_statement")
        .then(|| node.child_by_field_name("body"))
        .flatten()
        .filter(|body| body.kind() == "list")
}

/// The first named child of `node` that is not a comment.
fn first_named(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    let first = node
        .named_children(&mut cursor)
        .find(|child| child.kind() != "comment");
    first
}

/// The last named child of `node` that is not a comment.
fn last_child(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    let last = node
        .named_children(&mut cursor)
        .filter(|child| child.kind() != "comment")
        .last();
    last
}

/// Whether a redirect the grammar holds on a statement whose last command
/// is the last command of the list `node` is on that command (`a || b 2> e`
/// is `a || (b 2> e)`).
fn redirected_last(node: Node<'_>) -> bool {
    let mut node = node;
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "redirected_statement" => {
                return parent
                    .child_by_field_name("body")
                    .is_some_and(|body| body.id() == node.id());
            }
            "list" if last_child(parent).is_some_and(|last| last.id() == node.id()) => {
                node = parent;
            }
            _ => return false,
        }
    }
    false
}

/// Whether `node` holds a negated command anywhere (`! cd a`, `{ ! cd a; }`,
/// `cd a && ! cd b`): it succeeds when what it negates fails, so a `cd` in it
/// may have failed while `node` succeeded.
fn negates(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    loop {
        if cursor.node().kind() == "negated_command" {
            return true;
        }
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return false;
            }
        }
    }
}

/// Whether the argument `text` of `exit` may stand for more than one word,
/// which zsh refuses with "too many arguments" and goes on past: a glob, `$@`
/// or `$*`, an array or a brace expansion. `$?` and `${name}` are one word.
fn many_words(text: &str) -> bool {
    text.char_indices().any(|(at, c)| match c {
        '*' | '[' | '@' => true,
        '?' | '{' => !text[..at].ends_with('$'),
        _ => false,
    })
}

/// The ids of the lists along the last command of `node`: the ones whose
/// last command a redirect after `node` is opened before.
fn list_ids(node: Node<'_>) -> Vec<usize> {
    let mut ids = Vec::new();
    let mut last = node;
    while matches!(last.kind(), "list" | "pipeline" | "negated_command") {
        if last.kind() == "list" {
            ids.push(last.id());
        }
        let Some(next) = last_child(last) else { break };
        last = next;
    }
    ids
}

/// Whether `node` is a here-document's redirect that holds the rest of its
/// pipeline: `<<EOF | nc host 1`.
fn piped_heredoc(node: Node<'_>) -> bool {
    node.kind() == "heredoc_redirect" && {
        let mut cursor = node.walk();
        let found = node
            .named_children(&mut cursor)
            .any(|part| part.kind() == "pipeline");
        found
    }
}

/// How many words of `rest`, the text after a command, are a lone `-` that
/// the grammar leaves out: those that stand between the command and a
/// here-document (`<<`, not the here-string `<<<`).
fn dashes_before_heredoc(rest: &str) -> usize {
    let mut rest = rest.trim_start_matches([' ', '\t']);
    let mut found = 0;
    while let Some(after) = rest.strip_prefix('-') {
        if !after.starts_with([' ', '\t', '<']) {
            return 0;
        }
        found += 1;
        rest = after.trim_start_matches([' ', '\t']);
    }
    if found > 0 && rest.starts_with("<<") && !rest.starts_with("<<<") {
        found
    } else {
        0
    }
}

/// The variables the line sets anywhere (assignments, also after `export`
/// or `local`, `for` variables, `unset` and `read`), and among them the ones
/// a `for` loop or a `read` sets: each of those holds one item of what the
/// loop walks or the input it reads. One walk of the tree finds both, and
/// hands each node to `also` on the way.
fn assigned<'t>(
    root: Node<'t>,
    source: &str,
    mut also: impl FnMut(Node<'t>),
) -> (Vec<String>, Vec<String>, bool) {
    let mut names = Vec::new();
    let mut looped = Vec::new();
    let mut unread = false;
    unit::for_each_node(root, |node| {
        also(node);
        match node.kind() {
            // `cdpath[1]=/` sets `cdpath`.
            "variable_assignment" => names.extend(node.child_by_field_name("name").map(|name| {
                let text = unit::text(&name, source);
                text.split('[').next().unwrap_or(text).to_string()
            })),
            // `: ${CDPATH:=/}` sets it when it is empty.
            "expansion" => names.extend(default_set(unit::text(&node, source))),
            // `declare -n r=CDPATH` makes `r` a name for another variable,
            // which an assignment to `r` sets.
            "declaration_command" => {
                names.extend(named_by_reference(node, source));
                unread |= declared(node, source, &mut names);
            }
            "unset_command" => {
                let mut cursor = node.walk();
                names.extend(
                    node.named_children(&mut cursor)
                        .map(|name| unit::text(&name, source).to_string()),
                );
            }
            _ => {
                names.extend(set_by_builtin(node, source));
                let found = loop_variables(node, source);
                names.extend(found.iter().cloned());
                looped.extend(found);
            }
        }
    });
    (names, looped, unread)
}

/// Read the words of a declaration (`export`, `declare` and the like) that
/// the grammar does not take for an assignment, as written: a plain name
/// before an `=` is one more variable it sets (into `names`), and a word whose
/// part before its `=` (all of it, without one) is not a plain name may set
/// any (`export "PATH=./bin"`, `export PA''TH=./bin`, `export {PATH,X}=./bin`,
/// `export "$v=./bin"`), which the result says. An option and a plain name
/// alone (`export PATH`) set nothing.
fn declared(node: Node<'_>, source: &str, names: &mut Vec<String>) -> bool {
    let plain = |name: &str| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let mut unread = false;
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let text = unit::text(&child, source);
        if child.kind() == "variable_assignment" || text.starts_with(['-', '+']) {
            continue;
        }
        match text.split_once('=') {
            Some((name, _)) if plain(name.strip_suffix('+').unwrap_or(name)) => {
                names.push(name.strip_suffix('+').unwrap_or(name).to_string());
            }
            Some(_) => unread = true,
            None => unread |= !plain(text),
        }
    }
    unread
}

/// The variable `${NAME:=…}` or `${NAME=…}` sets, from the expansion's text.
fn default_set(text: &str) -> Option<String> {
    let rest = text.strip_prefix("${")?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let (name, after) = rest.split_at(end);
    (!name.is_empty() && (after.starts_with(":=") || after.starts_with('=')))
        .then(|| name.to_string())
}

/// The variables a nameref declaration (`declare -n r=CDPATH`, `typeset
/// -n`, `local -n`) makes another name for: the name it is given, and,
/// when that is only known when it runs, `CDPATH`, which moves a `cd`.
fn named_by_reference(node: Node<'_>, source: &str) -> Vec<String> {
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
    let nameref = children.iter().any(|child| {
        let text = unit::text(child, source);
        child.kind() != "variable_assignment"
            && text.starts_with('-')
            && !text.starts_with("--")
            && text.contains('n')
    });
    if !nameref {
        return Vec::new();
    }
    let mut names = vec!["CDPATH".to_string()];
    for child in children
        .iter()
        .filter(|child| child.kind() == "variable_assignment")
    {
        if let Some(value) = child.child_by_field_name("value") {
            let text = unit::text(&value, source).trim_matches(['"', '\'']);
            names.push(text.split('[').next().unwrap_or(text).to_string());
        }
    }
    names
}

/// Whether `program`, one of the builtins that declare variables, may not set
/// what it is given, so that a value the line gives a variable with it is not
/// surely what the variable holds after: `local` outside a function fails (in
/// a function the line is not sure of the body anyway), and so does a builtin
/// that is given an option it does not know. Only the options that come
/// before the names are read; the options of bash's builtins that only set an
/// attribute are known, and `-f`, `-F` and `-p`, which name or print
/// functions and variables instead of setting them, are not. A word only
/// known when it runs, that is no assignment, may be an option.
fn declaration_fails<'w>(program: &str, words: impl IntoIterator<Item = &'w Arg>) -> bool {
    // The letters of the options, `-` and `+` (`+x` takes an attribute off).
    let (minus, plus) = match program {
        "local" => return true,
        "export" => ("n", ""),
        "declare" | "typeset" => ("aAgilrtux", "iltux"),
        "readonly" => ("aA", ""),
        _ => return true,
    };
    for word in words {
        match word.known() {
            Some("--") => return false,
            Some("-" | "+") => return true,
            Some(option) if option.starts_with(['-', '+']) => {
                let (sign, letters) = option.split_at(1);
                let known = if sign == "-" { minus } else { plus };
                if !letters.chars().all(|letter| known.contains(letter)) {
                    return true;
                }
            }
            // A name or an assignment: the options are over.
            Some(_) => return false,
            None if word.text().contains('=') => return false,
            None => return true,
        }
    }
    false
}

/// What a declaration does to the variables it names besides setting them.
#[derive(Default)]
struct Declared {
    /// The variables it names; `None` for one only known when it runs, which
    /// may be any.
    names: Vec<Option<String>>,
    /// Whether an assignment to one later fails: `readonly`, `declare -r`,
    /// and `local`, which outside a function names no variable of the line.
    locks: bool,
    /// What an assignment to one may give besides what it is given: the
    /// attributes of `declare` that change a value (`-l`, `-u`, `-i`, `-A`,
    /// `-n`).
    attributes: Option<Attributes>,
    /// `export -n` and `declare +x`: the variables are no longer handed to
    /// the programs.
    unexports: bool,
    /// What each `declare -n NAME=TARGET` makes `NAME` stand for; `None` for
    /// a target only known when it runs.
    references: Vec<Option<String>>,
}

/// The variable a word of a declaration names, as the shell reads it:
/// before an `=` or `+=`, without a subscript. `None` for a word that names
/// no variable, `Some(None)` for a name only known when it runs, which may
/// be any.
fn declared_name(word: &Arg) -> Option<Name> {
    let text = word.text();
    let name = text.split('=').next().unwrap_or(text);
    if word.known().is_none() && name.contains(['$', '`', '"', '\\', '\'']) {
        return Some(Name(None));
    }
    match plain_name(name) {
        Some(name) => Some(Name(Some(name))),
        None => word.known().is_none().then_some(Name(None)),
    }
}

/// A variable's name, or `None` for any variable (see [`declared_name`]).
struct Name(Option<String>);

/// `name` as a variable's name, `+` and subscript off.
fn plain_name(name: &str) -> Option<String> {
    let name = name.strip_suffix('+').unwrap_or(name);
    let name = name.split('[').next().unwrap_or(name);
    let mut chars = name.chars();
    let first = chars.next()?;
    ((first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_'))
    .then(|| name.to_string())
}

/// What the declaration `program` (one of [`DECLARERS`]) given `words`
/// does to the variables it names (see [`Declared`]).
fn declaration_effects(program: &str, words: &[Arg]) -> Declared {
    let mut flags = String::new();
    let mut unflags = String::new();
    // A word only known when it runs, before the names, may be an option or
    // a name.
    let mut unsure = false;
    let mut at = 0;
    while let Some(word) = words.get(at) {
        match word.known() {
            Some("--") => {
                at += 1;
                break;
            }
            Some(option) if option.len() > 1 && option.starts_with(['-', '+']) => {
                if let Some(letters) = option
                    .strip_prefix('-')
                    .filter(|rest| !rest.starts_with('-'))
                {
                    flags.push_str(letters);
                } else if let Some(letters) = option.strip_prefix('+') {
                    unflags.push_str(letters);
                }
                at += 1;
            }
            Some(_) => break,
            // A word only known when it runs, before the names, may be an
            // option.
            None if word.text().contains('=') || plain_name(word.text()).is_some() => break,
            None => {
                flags.push_str("rluA");
                unsure = true;
                at += 1;
            }
        }
    }
    // `-f`, `-F` and `-p` name functions or print.
    if flags.contains(['f', 'F', 'p']) && program != "readonly" {
        return Declared::default();
    }
    let attribute = matches!(program, "declare" | "typeset" | "local");
    let named = words.get(at..).unwrap_or_default();
    let mut names: Vec<Option<String>> = named
        .iter()
        .filter_map(declared_name)
        .map(|name| name.0)
        .collect();
    // With no name after it, the word only known when it runs may be one.
    if unsure && names.is_empty() {
        names.push(None);
    }
    let attributes = Attributes {
        lower: flags.contains('l'),
        upper: flags.contains('u'),
        other: flags.contains(['i', 'A', 'n', 'c']),
        reference: flags.contains('n'),
    };
    Declared {
        names,
        locks: matches!(program, "readonly" | "local") || (attribute && flags.contains('r')),
        attributes: (attribute && (attributes.lower || attributes.upper || attributes.other))
            .then_some(attributes),
        unexports: (program == "export" && flags.contains('n'))
            || (attribute && unflags.contains('x')),
        references: if attribute && flags.contains('n') {
            named
                .iter()
                .filter_map(|word| word.text().split_once('='))
                .map(|(_, target)| plain_name(target.trim_matches(['"', '\''])))
                .collect()
        } else {
            Vec::new()
        },
    }
}

/// The builtin `program` is once the `builtin` and `command` in front of it
/// are off, and where its own words start in `args` (`builtin` takes a `--`
/// before the name, as `command` takes its options); `None` for `command -v`
/// and `-V`, which only say what a name is.
fn behind_builtins<'a>(
    program: Option<&'a str>,
    args: &'a [Arg],
) -> Option<(Option<&'a str>, usize)> {
    let mut at = 0;
    let mut name = program;
    while matches!(name, Some("builtin" | "command")) {
        if name == Some("command") {
            while let Some(flags) = args
                .get(at)
                .and_then(Arg::known)
                .filter(|word| word.starts_with('-'))
            {
                if flags.contains(['v', 'V']) {
                    return None;
                }
                at += 1;
            }
        }
        if name == Some("builtin") && args.get(at).and_then(Arg::known) == Some("--") {
            at += 1;
        }
        name = args.get(at).and_then(Arg::known);
        at += 1;
    }
    Some((name, at.min(args.len())))
}

/// The variable `printf` sets, and where its format starts in `words` (the
/// words after `printf`), as bash reads them: only the words before the
/// format are options, `--` ends them, and `-v NAME` or `-vNAME` is the one
/// that sets a variable (the last of them is the one). Any other word before
/// the format that starts with `-` is an invalid option, and `printf` then
/// sets nothing, as it does with no `-v` and with no format, so `None`. The
/// first word that is not an option, or that is only known when it runs, is
/// the format.
fn printf_variable(words: &[Arg]) -> Option<(Arg, usize)> {
    let mut variable = None;
    let mut at = 0;
    while let Some(text) = words.get(at).and_then(Arg::known) {
        if text == "--" {
            at += 1;
            break;
        }
        if !text.starts_with('-') || text == "-" {
            break;
        }
        match text.strip_prefix("-v") {
            Some("") => {
                variable = Some(words.get(at + 1)?.clone());
                at += 2;
            }
            Some(name) => {
                variable = Some(Arg::Known(name.to_string()));
                at += 1;
            }
            None => return None,
        }
    }
    // With no format, `printf` only says how it is used.
    variable
        .filter(|_| at < words.len())
        .map(|variable| (variable, at))
}

/// The word before the format of `printf` that is only known when it runs, when
/// it may be `-v` and so make `printf` set the variable the word after it names
/// (`printf "$o" NAME %s x`, with `o=-v`): given the words after `printf`, the
/// first word of its options that is only known when it runs, when a name and a
/// format follow it and the name is one only known when it runs, or one a
/// program reads ([`reads_variable`]). The words before it are read as
/// [`printf_variable`] reads them.
fn printf_option_unknown(words: &[Arg]) -> Option<&Arg> {
    let mut at = 0;
    loop {
        let word = words.get(at)?;
        let Some(text) = word.known() else {
            let name = words.get(at + 1)?;
            words.get(at + 2)?;
            return name.known().is_none_or(reads_variable).then_some(word);
        };
        if text == "--" || text == "-" || !text.starts_with('-') {
            return None;
        }
        match text.strip_prefix("-v") {
            Some("") => at += 2,
            Some(_) => at += 1,
            None => return None,
        }
    }
}

/// Whether the variable `name` (an element of an array is the variable) is one
/// that the guard keeps the value of for the programs after it: the file a shell
/// runs first, a function a bash imports, `NODE_OPTIONS`, `PYTHONPATH`, the
/// options of `zip` and the variables a program reads as arguments or as a
/// command.
fn reads_variable(name: &str) -> bool {
    let name = name.split('[').next().unwrap_or(name);
    startup::named_file(name)
        || startup::function_variable(name, false)
        || matches!(name, "NODE_OPTIONS" | "PYTHONPATH" | "ZIPOPT" | "ZIP")
        || unit::read_as_arguments(name)
}

/// What `printf` puts in the variable of `-v NAME`, given the words after the
/// options (see [`printf_variable`]): its format and what it prints for them
/// when every word is known and the format is plain text, `%s` and `%%`;
/// otherwise only known when it runs.
fn printf_value(words: &[Arg]) -> Arg {
    let mut texts = Vec::new();
    for word in words {
        match word.known() {
            Some(text) => texts.push(text),
            None => return Arg::Unknown(word.text().to_string()),
        }
    }
    let Some((format, given)) = texts.split_first() else {
        return Arg::Unknown(String::new());
    };
    printf_text(format, given).map_or_else(|| Arg::Unknown(format.to_string()), Arg::Known)
}

/// The text `printf FORMAT WORDS…` prints, when `format` holds no escape and
/// no conversion but `%s` and `%%`: the format again for the words it did not
/// use, and an empty string for a word it lacks. What it prints is the format
/// as many times as it takes for the words, so a format and words of a line
/// that make more than the longest line (`unit::MAX_LEN`) are not printed
/// here: `None`, only known when it runs, before any of it is built.
fn printf_text(format: &str, words: &[&str]) -> Option<String> {
    if format.contains('\\') {
        return None;
    }
    // Each part of the format: its text and whether a word follows it.
    let mut parts: Vec<(String, bool)> = Vec::new();
    let mut text = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => text.push('%'),
            Some('s') => parts.push((std::mem::take(&mut text), true)),
            _ => return None,
        }
    }
    parts.push((text, false));
    let slots = parts.iter().filter(|(_, word)| *word).count();
    let passes = if slots == 0 {
        1
    } else {
        words.len().div_ceil(slots).max(1)
    };
    if passes.saturating_mul(format.len()) > unit::MAX_LEN {
        return None;
    }
    let mut out = String::new();
    let mut next = 0;
    for _ in 0..passes {
        for (text, word) in &parts {
            out.push_str(text);
            if *word {
                out.push_str(words.get(next).copied().unwrap_or_default());
                next += 1;
            }
        }
    }
    Some(out)
}

/// Whether `node` is a numeric comparison of a `[[ … ]]` (`-eq`, `-ne`, `-lt`,
/// `-le`, `-gt`, `-ge`), one of whose operands, as written, assigns: bash reads
/// the operands as arithmetic, so `[[ x=1 -eq 1 ]]` and `[[ a[x=1] -eq 1 ]]`
/// set `x`, as `(( x=1 ))` does. An operand that is an arithmetic expansion
/// is read where it stands.
fn assigns_in_test(node: Node<'_>, source: &str) -> bool {
    node.kind() == "binary_expression"
        && node
            .child_by_field_name("operator")
            .is_some_and(|operator| {
                matches!(
                    unit::text(&operator, source),
                    "-eq" | "-ne" | "-lt" | "-le" | "-gt" | "-ge"
                )
            })
        && ["left", "right"].into_iter().any(|side| {
            node.child_by_field_name(side).is_some_and(|operand| {
                let text = unit::text(&operand, source);
                operand.kind() != "arithmetic_expansion"
                    && (text.contains('=') || text.contains("++") || text.contains("--"))
            })
        })
}

/// Where in `words`, the arguments of a builtin, the variables that its
/// options `sets` name are: the word and the byte of it the name starts at.
/// The options are the words before the first that is not one (`--` ends
/// them), each a run of letters, and `takes` are the letters that take an
/// argument, the rest of the word or else the next word. `wait -p NAME`,
/// `wait -fp NAME`, `wait -pNAME`.
fn option_variables(words: &[Arg], takes: &str, sets: char) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(flags) = words
        .get(at)
        .and_then(Arg::known)
        .and_then(|word| word.strip_prefix('-'))
        .filter(|flags| !matches!(*flags, "" | "-"))
    {
        let mut next = at + 1;
        if let Some((offset, flag)) = flags.char_indices().find(|(_, flag)| takes.contains(*flag)) {
            let from = offset + flag.len_utf8();
            let attached = from < flags.len();
            if flag == sets {
                found.push(if attached {
                    (at, 1 + from)
                } else {
                    (at + 1, 0)
                });
            }
            if !attached {
                next = at + 2;
            }
        }
        at = next;
    }
    found
}

/// Where in `words`, the arguments of `zparseopts`, the arrays it sets are:
/// the word after `-a` and `-A`, the part after the last `=` of each word that
/// has one (a spec: `a=NAME`, `-flag:=NAME`), and any word only known when it
/// runs, which may be one.
fn zparseopts_arrays(words: &[Arg]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for (at, word) in words.iter().enumerate() {
        match word.known() {
            None => found.push((at, 0)),
            Some("-a" | "-A") => found.push((at + 1, 0)),
            Some(text) => {
                if let Some((before, _)) = text.rsplit_once('=') {
                    found.push((at, before.len() + 1));
                }
            }
        }
    }
    found
}

/// The variables a builtin that is not an assignment sets: `printf -v
/// NAME`, the array of `mapfile` and `readarray`, and the variable of
/// `getopts`. Any word that is not an option may be one.
fn set_by_builtin(node: Node<'_>, source: &str) -> Vec<String> {
    if node.kind() != "command" {
        return Vec::new();
    }
    let Some(name) = node.child_by_field_name("name") else {
        return Vec::new();
    };
    let program = unit::text(&name, source);
    let mut cursor = node.walk();
    let args: Vec<&str> = node
        .children_by_field_name("argument", &mut cursor)
        .map(|arg| unit::text(&arg, source).trim_matches(['"', '\'']))
        .collect();
    // A name only known when it runs may be `CDPATH`.
    let bare = |text: &str| {
        if text.contains(['$', '`']) {
            "CDPATH".to_string()
        } else {
            text.split('[').next().unwrap_or(text).to_string()
        }
    };
    match program {
        "printf" => {
            let mut names = Vec::new();
            for (at, arg) in args.iter().enumerate() {
                if *arg == "-v" {
                    names.extend(args.get(at + 1).map(|name| bare(name)));
                } else if let Some(name) = arg.strip_prefix("-v") {
                    names.push(bare(name));
                }
            }
            names
        }
        "mapfile" | "readarray" | "getopts" => args
            .iter()
            .filter(|arg| !arg.starts_with('-'))
            .map(|arg| bare(arg))
            .collect(),
        _ => Vec::new(),
    }
}

/// The variable of a `for` statement, or the names a `read` is given.
fn loop_variables(node: Node<'_>, source: &str) -> Vec<String> {
    match node.kind() {
        "for_statement" => node
            .child_by_field_name("variable")
            .map(|name| unit::text(&name, source).to_string())
            .into_iter()
            .collect(),
        "command"
            if node
                .child_by_field_name("name")
                .is_some_and(|name| unit::text(&name, source) == "read") =>
        {
            let mut cursor = node.walk();
            node.children_by_field_name("argument", &mut cursor)
                .map(|arg| unit::text(&arg, source).to_string())
                .filter(|arg| !arg.starts_with('-'))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// The variables the line sets or unsets, for `effect`: assignments (also
/// in front of a command, and after `export` or `local`, quoted or not),
/// `unset`, and the variable of a `for` loop, which is kept apart.
fn environment(split: &mut Split, root: Node<'_>, source: &str) {
    unit::for_each_node(root, |node| match node.kind() {
        "variable_assignment" => {
            if let Some(name) = node.child_by_field_name("name") {
                split.set(unit::text(&name, source));
            }
        }
        // `export "PATH=."`: a quoted assignment is a string, not an
        // assignment node.
        "declaration_command" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() != "variable_assignment" {
                    let text = unit::text(&child, source).trim_matches(['"', '\'']);
                    if let Some((name, _)) = text.split_once('=') {
                        split.set(name);
                    }
                }
            }
        }
        "unset_command" => {
            let mut cursor = node.walk();
            for name in node.named_children(&mut cursor) {
                let name = unit::text(&name, source);
                if !name.starts_with('-') {
                    split.set(name);
                }
            }
        }
        "for_statement" => {
            if let Some(name) = node.child_by_field_name("variable") {
                split.kept_loop(unit::text(&name, source));
            }
        }
        _ => {}
    });
}

/// Whether `body` may set `name`, or define a function, which runs later: an
/// assignment, `unset`, a loop of the same name, an arithmetic assignment or
/// increment, `${name:=…}`, or a declaration that mentions it.
fn reassigns(body: Node<'_>, name: &str, source: &str) -> bool {
    let mut found = false;
    let set = format!("${{{name}");
    unit::for_each_node(body, |node| {
        let text = unit::text(&node, source);
        found |= match node.kind() {
            "function_definition" => true,
            "variable_assignment" => node
                .child_by_field_name("name")
                .is_some_and(|assigned| unit::text(&assigned, source) == name),
            "unset_command" => text.split_whitespace().any(|word| word == name),
            "for_statement" => node
                .child_by_field_name("variable")
                .is_some_and(|inner| unit::text(&inner, source) == name),
            "binary_expression" => {
                node.child_by_field_name("left")
                    .is_some_and(|left| unit::text(&left, source) == name)
                    && node.children(&mut node.walk()).any(|part| {
                        !part.is_named() && {
                            let operator = unit::text(&part, source);
                            operator.ends_with('=')
                                && !matches!(operator, "==" | "!=" | "<=" | ">=")
                        }
                    })
            }
            "postfix_expression" | "unary_expression" => {
                text.contains(name) && (text.contains("++") || text.contains("--"))
            }
            "expansion" => text
                .strip_prefix(set.as_str())
                .is_some_and(|rest| rest.starts_with(":=") || rest.starts_with('=')),
            "declaration_command" => text.contains(name),
            _ => false,
        };
    });
    found
}

/// The nodes a chain of `&&`, `||` and `|` is made of, around the commands
/// in it: zsh's short `repeat N cmd` repeats the chain `cmd` starts.
const CHAINS: [&str; 4] = [
    "list",
    "pipeline",
    "negated_command",
    "redirected_statement",
];

/// The kinds of node that are a statement of their own: the right side of
/// an `&&` after one runs when it succeeded, whatever a `cd` before it did
/// (see [`Split::statement`]).
const STATEMENTS: [&str; 18] = [
    "command",
    "redirected_statement",
    "variable_assignment",
    "variable_assignments",
    "declaration_command",
    "unset_command",
    "test_command",
    "negated_command",
    "list",
    "pipeline",
    "subshell",
    "compound_statement",
    "if_statement",
    "case_statement",
    "while_statement",
    "for_statement",
    "c_style_for_statement",
    "function_definition",
];

/// Whether `name`, a command's name, is a bare `word`: `}`, the reserved
/// word that closes a group, or `done`, the one that closes a loop's list,
/// which the grammar reads as a command when it did not see the group or
/// the list open (`coproc { ls; }`, `repeat 3 do ls; done`). A quoted `'}'`
/// is a program's name.
fn bare_word(name: Node<'_>, source: &str, word: &str) -> bool {
    name.named_child_count() == 1
        && name
            .named_child(0)
            .is_some_and(|child| child.kind() == "word" && unit::text(&child, source) == word)
}

/// What stands for an expansion in a template: a variable the guard cannot
/// name, so a script read from the template finds a value known only when it
/// runs where the expansion was.
pub(crate) const OPAQUE: &str = "$__v";

/// What stands for a program's input when it is a process substitution
/// that downloads (`python3 < <(curl -s https://x)`): an interpreter that
/// reads it as code runs what it downloads.
pub(crate) const DOWNLOADED_INPUT: &str = "<downloaded input>";

struct Walker<'a> {
    source: &'a str,
    /// Where `source` had a `(D)` glob qualifier taken out (see
    /// [`join_continuations`]).
    marks: &'a [usize],
    depth: usize,
    split: &'a mut Split,
    /// The redirects of the statement being walked, for its body command.
    redirected: Option<Redirected>,
    /// The words the grammar took for more files of the redirects of the
    /// statement being walked, for the command they are arguments of.
    lost: Option<Lost>,
    /// The units of the command walked last (not what its arguments run):
    /// read right after a statement's body, it is the body's last command.
    last_command: Range<usize>,
    /// The lists a redirect on a statement is opened before the last command
    /// of (the node ids of the lists along the last command of its body):
    /// the walk notes where the line is just before that last command.
    tail_of: Vec<usize>,
    /// Where the line is, and how many `cd`s were read, just before the last
    /// command of the list in `tail_of` that was walked last.
    tail: Option<Tail>,
    /// The list the grammar holds as the first stage of a pipeline when a
    /// redirect is on its last command (`a && b 2>&1 | c` is `(a && b 2>&1)
    /// | c`; the shell reads `a && (b 2>&1 | c)`), by its node id, with the
    /// stage the pipeline itself is in: only its last command is in the
    /// pipeline, and the ones before it run where the pipeline does.
    unstaged: Option<(usize, Option<Stage>)>,
    /// The values each node of the tree gives variables, by node id, for the
    /// walk to read where the node runs (see [`values`]).
    sets: std::collections::HashMap<usize, Vec<(String, crate::values::Value)>>,
    /// The functions the line defines, as the tree is read before the walk.
    functions: std::collections::HashSet<String>,
    /// The assignments in `(( ))` of each chain read whole, by node id, with
    /// whether the chain gives `GLOBIGNORE` a value (see
    /// [`Walker::assigns_in_chain`]).
    chained: std::collections::HashMap<usize, bool>,
    /// Whether each list read down the left side of a chain holds a negated
    /// command, by node id (see [`Walker::negates`]).
    negations: std::collections::HashMap<usize, bool>,
    /// Whether each expression passed on the way up from an operand is in
    /// arithmetic, by node id (see [`Walker::in_arithmetic`]).
    arithmetic: std::collections::HashMap<usize, bool>,
    /// The chain of `&&`, `||` and `|` being walked, by the node id of its
    /// outermost list, pipeline, negation or redirected statement: where a
    /// short zsh `repeat` in it ends (see [`unit::Split::end_repeats`]).
    chain: Option<usize>,
    /// The chains a node that holds statements of its own (a group, a
    /// loop, a substitution, a word) set aside while the walk reads it, by
    /// that node's id: what it holds is in no chain of the line's.
    contexts: Vec<(usize, Option<usize>)>,
    /// Whether a zsh `repeat N` with nothing after its count was read last:
    /// the next statement is its body (see [`Walker::repeat_body`]).
    awaiting: bool,
    /// The word kept for the file of each redirect read, by the node id of
    /// its destination, when the line is read for its ranges.
    files: std::collections::HashMap<usize, usize>,
    /// The folders the shell opens the file of each redirect on a descriptor
    /// by number from (`3< f`), by the node id of the redirect.
    opened: std::collections::HashMap<usize, Vec<unit::Dir>>,
    /// The lone `-` words the grammar dropped before each redirect, by node
    /// id, and `None` for the one with other text in front of it (see
    /// [`dropped_dashes`]): found once, before the walk.
    gaps: std::collections::HashMap<usize, Option<Vec<Range<usize>>>>,
    /// The body of the redirected statement last entered, by node id, and the
    /// ranges of its redirects.
    statement_redirects: Option<(usize, Vec<Range<usize>>)>,
    /// Which of the counters (`$RANDOM` and the like) the line names only
    /// where it reads them, worked out once, when the first is asked about
    /// (see [`Walker::only_read`]).
    counters: std::cell::OnceCell<[bool; values::COUNTERS.len()]>,
}

/// The state just before the last command of a list: a redirect on a list
/// that ends in a group, a loop, a branch or a subshell is opened by the
/// shell after the commands before it ran, so from where they left the line.
struct Tail {
    here: OpensFrom,
    /// Where the line is then, for a last command that does not move it.
    now: OpensFrom,
    moved: usize,
    moves: usize,
    first: usize,
}

/// A list [`Walker::list`] is reading: the list and where its commands are.
struct Listed<'tree> {
    node: Node<'tree>,
    children: Vec<Node<'tree>>,
    /// The child to read next.
    next: usize,
    list: unit::List,
    /// How many commands of it were read.
    at: usize,
    /// The right side of `&&` or `||` being read.
    link: Option<unit::Link>,
    /// Where an `exit` on the right side of an `||` leaves the line.
    exit: Option<unit::Exit>,
    /// The last command, when a redirect on the whole list is on it.
    last: Option<usize>,
    /// The last command, when the list is the first stage of a pipeline,
    /// with the stage the pipeline is in.
    staged: Option<(usize, Option<Stage>)>,
    stage: Option<Stage>,
    level: usize,
}

/// The nodes of the arguments of a command, taken one at a time, with the
/// ones still to come in view.
struct Cursor<'t> {
    items: Vec<Node<'t>>,
    at: usize,
}

impl<'t> Cursor<'t> {
    fn new(items: Vec<Node<'t>>) -> Self {
        Self { items, at: 0 }
    }

    fn next(&mut self) -> Option<Node<'t>> {
        let item = self.items.get(self.at).copied();
        self.at += usize::from(item.is_some());
        item
    }

    fn peek(&self) -> Option<&Node<'t>> {
        self.items.get(self.at)
    }

    /// What has not been taken.
    fn rest(&self) -> &[Node<'t>] {
        self.items.get(self.at..).unwrap_or_default()
    }
}

/// Whether a comment of the tree of `text` starts right after `\` and a blank
/// (a space, tab, vertical tab or form feed) whose backslash is not itself
/// escaped, which never ends a word of the shell: the grammar takes it for
/// whitespace, and the `#` for a comment, wherever the word is. One pass over
/// the nodes, whatever they are.
fn comment_after_escaped_blank(root: Node<'_>, text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut cursor = root.walk();
    loop {
        let node = cursor.node();
        if node.kind() == "comment" {
            let at = node.start_byte();
            if at >= 2 && matches!(bytes[at - 1], b' ' | b'\t' | 0x0b | 0x0c) {
                // The run of backslashes before the blank is odd.
                let run = bytes[..at - 1]
                    .iter()
                    .rev()
                    .take_while(|&&byte| byte == b'\\')
                    .count();
                if run % 2 == 1 {
                    return true;
                }
            }
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return false;
            }
        }
    }
}

/// How many bare `{` of `text` are not closed by a bare `}` (negative: more
/// `}` than `{`), the quotes and escapes read as the shell reads them.
fn bare_balance(text: &str) -> i64 {
    if !text.contains(['{', '}']) {
        return 0;
    }
    let mut depth = 0_i64;
    let mut quote: Option<u8> = None;
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        match (quote, byte) {
            (Some(shut), byte) if byte == shut => quote = None,
            (Some(b'"'), b'\\') => {
                bytes.next();
            }
            (Some(_), _) => {}
            (None, b'\'' | b'"') => quote = Some(byte),
            (None, b'\\') => {
                bytes.next();
            }
            (None, b'{') => depth += 1,
            (None, b'}') => depth -= 1,
            (None, _) => {}
        }
    }
    depth
}

/// Whether what is between two nodes of a command, which the grammar leaves
/// out, holds an escaped blank (`\` and a space, tab, vertical tab or form
/// feed): it drops one from the middle of a word, so that the one word the line
/// writes is two nodes. A line continuation (`\` and a newline) is no blank.
fn gap_has_escaped_blank(gap: &str) -> bool {
    gap.as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'\\' && matches!(pair[1], b' ' | b'\t' | 0x0b | 0x0c))
}

/// A brace word spelled out: the arguments it is, instead of the `count`
/// arguments the line as written has from `at` on, and where each is.
struct Alt {
    at: usize,
    count: usize,
    args: Vec<Arg>,
    spots: Vec<Option<usize>>,
}

/// The arguments of a command with its brace words spelled out: `args` as
/// the line writes them (`words`, in step with them when the line is read
/// for its ranges), with each of `alts` in place of the arguments it spells
/// out, and each word the grammar took for a redirect's after `before_lost`
/// in place of `lost_alts`, where it has one.
fn spelled_arguments(
    args: &[Arg],
    words: &[Option<usize>],
    looks: &[bool],
    before_lost: usize,
    alts: &[Alt],
    lost_alts: &[Option<Alt>],
) -> (Vec<Arg>, Vec<Option<usize>>, Vec<bool>) {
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
    (spelled, spots, spelled_looks)
}

/// The words after the file of a redirect on a statement (`rm 2>/dev/null
/// -rf ~`, `command >out rm -rf ~`): the grammar reads every word after the
/// operator as one more file, and the shell only the first, so the rest are
/// arguments of the command the redirect is on, after the ones before it.
struct Lost {
    /// The node id of that command: the statement's body, or the last
    /// command of the list, pipeline or negation it is.
    command: usize,
    /// The node ids of the redirects the words were taken from.
    redirects: Vec<usize>,
    words: Vec<Arg>,
    /// Where each of `words` is in the text.
    ranges: Vec<Range<usize>>,
    /// Whether one of the words had a `(D)` glob qualifier.
    qualified: bool,
}

/// The redirects of a statement whose body is a command: the node id of
/// that command, what redirects its input, and where the redirects start.
struct Redirected {
    body: usize,
    inputs: Vec<Option<Arg>>,
    from: usize,
    /// Where the statement is: its command's words, with the redirects.
    range: Range<usize>,
}

impl Walker<'_> {
    /// Keep the word at `range`, read as `arg`, for the ranges of the
    /// line's findings (see [`crate::located`]).
    fn spot(&mut self, range: Range<usize>, arg: &Arg, whole: bool) -> Option<usize> {
        if self.split.placing.is_some() {
            let written = self.source.get(range.clone()).unwrap_or_default();
            let end = range.end;
            let at = self.split.spot(range, arg, written, whole);
            // A `(D)` taken out after the word is the word's.
            if self.marks.contains(&end) {
                self.split.spot_past_cut(at, end);
            }
            at
        } else {
            None
        }
    }

    /// Whether `node` is, or ends with, a word that had a `(D)` glob
    /// qualifier: its wildcards can match a leading dot.
    fn qualified(&self, node: Node<'_>) -> bool {
        self.marks
            .iter()
            .any(|mark| (node.start_byte()..=node.end_byte()).contains(mark))
    }

    /// Whether `node`, a `${…}`, gives its variable a value when it has
    /// none: `${X:=v}`, `${X=v}`, `${X[1]:=v}`. Whether it had one is not
    /// known, so the variable is taken as set.
    fn assigns_default(&self, node: Node<'_>) -> bool {
        let Some(inner) = unit::text(&node, self.source)
            .strip_prefix("${")
            .and_then(|inner| inner.strip_suffix('}'))
        else {
            return false;
        };
        let rest = inner.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
        let rest = match rest.strip_prefix('[') {
            Some(subscript) => subscript.split_once(']').map_or("", |(_, rest)| rest),
            None => rest,
        };
        rest.len() < inner.len() && (rest.starts_with('=') || rest.starts_with(":="))
    }

    /// Whether `node` is in arithmetic, `(( ))` or `$(( ))`, where `=`, `++`
    /// and `--` set a variable, and not in a `[` or `[[` test, where `=` is a
    /// comparison. Each expression passed on the way up keeps the answer
    /// (`arithmetic`): asked again from each operand of a chain (`x=x=…`),
    /// the walk up took time that grows with the cube of its depth.
    fn in_arithmetic(&mut self, node: Node<'_>) -> bool {
        let mut passed = Vec::new();
        let mut up = node.parent();
        let found = loop {
            let Some(parent) = up else {
                break false;
            };
            match parent.kind() {
                "arithmetic_expansion" | "c_style_for_statement" | "compound_statement" => {
                    break true
                }
                "binary_expression"
                | "unary_expression"
                | "postfix_expression"
                | "parenthesized_expression"
                | "ternary_expression" => {}
                _ => break false,
            }
            if let Some(&known) = self.arithmetic.get(&parent.id()) {
                break known;
            }
            passed.push(parent.id());
            up = parent.parent();
        };
        self.arithmetic
            .extend(passed.into_iter().map(|id| (id, found)));
        found
    }

    /// Whether `node`, a `${…}`, assigns `GLOBIGNORE` a value that is not
    /// empty: `${GLOBIGNORE:=x}` when it is unset or empty, `${GLOBIGNORE=x}`
    /// when it is unset. Whether it was is not known, so the assignment is
    /// taken as made.
    fn assigns_ignore(&self, node: Node<'_>) -> bool {
        let text = unit::text(&node, self.source);
        let Some(inner) = text
            .strip_prefix("${")
            .and_then(|inner| inner.strip_suffix('}'))
            .and_then(|inner| inner.strip_prefix(dotglob::GLOBIGNORE))
        else {
            return false;
        };
        // `GLOBIGNORE[0]`: an element of it is set, and the first is read.
        let inner = match inner.strip_prefix('[') {
            Some(subscript) => subscript.split_once(']').map_or("", |(_, rest)| rest),
            None => inner,
        };
        let value = inner.strip_prefix(":=").or_else(|| inner.strip_prefix('='));
        value.is_some_and(|value| {
            dotglob::assigns_hiding(&Arg::Unknown(format!("{}={value}", dotglob::GLOBIGNORE)))
        })
    }

    /// The operands of a chain of assignments in `(( ))`, in order, as the
    /// text each is written in: `x = y = 1` is `x`, `y` and `1`, however the
    /// parse nests it. Anything else is one operand.
    ///
    /// A chain nests a level for each assignment, so one at the length limit
    /// is thousands of levels deep, and the walk's depth limit does not bound
    /// this: the chain is taken apart in a loop over a stack on the heap,
    /// never by recursing. The assignments of the chain go to `links`.
    fn chain_operands<'t>(&self, node: Node<'t>, out: &mut Vec<Node<'t>>, links: &mut Vec<usize>) {
        let mut pending = vec![node];
        while let Some(node) = pending.pop() {
            let assigning = node.kind() == "binary_expression" && {
                let mut cursor = node.walk();
                let found = node
                    .children(&mut cursor)
                    .find(|child| !child.is_named())
                    .map(|child| unit::text(&child, self.source));
                found.is_some_and(|operator| {
                    operator.ends_with('=') && !matches!(operator, "==" | "!=" | "<=" | ">=")
                })
            };
            match (
                assigning,
                node.child_by_field_name("left"),
                node.child_by_field_name("right"),
            ) {
                // The left side is taken next, so the operands keep their
                // order.
                (true, Some(left), Some(right)) => {
                    links.push(node.id());
                    pending.push(right);
                    pending.push(left);
                }
                _ => out.push(node),
            }
        }
    }

    /// Whether `node`, an assignment in `(( ))`, gives `GLOBIGNORE` a value
    /// at any place of a chain: `GLOBIGNORE = 1`, `x = GLOBIGNORE = 1`. Every
    /// operand but the last is assigned to; the last is the value.
    ///
    /// A chain is read whole once, from the assignment the walk reaches
    /// first, and each assignment in it is then what the whole chain is:
    /// every operand one of them assigns to is one the chain does, so the
    /// answer is never `false` where reading it alone gave `true`. Read again
    /// from each, a chain at the length limit took time that grows with the
    /// square of its length.
    fn assigns_in_chain(&mut self, node: Node<'_>) -> bool {
        if let Some(&found) = self.chained.get(&node.id()) {
            return found;
        }
        let mut operands = Vec::new();
        let mut links = Vec::new();
        self.chain_operands(node, &mut operands, &mut links);
        let found = operands.split_last().is_some_and(|(_, targets)| {
            targets
                .iter()
                .any(|target| unit::text(target, self.source).trim() == dotglob::GLOBIGNORE)
        });
        self.chained
            .extend(links.into_iter().map(|link| (link, found)));
        found
    }

    /// Whether `node` holds a negated command anywhere (see [`negates`]),
    /// with each list down its left side read once for the whole line: the
    /// left side of a `||` in a chain is the whole chain before it, so read
    /// again at each `||`, `cd a || exit || …` at the length limit took a
    /// quarter of a second. A list holds one when its left side does or
    /// anything else in it does, so the answer is the one [`negates`] gives.
    fn negates(&mut self, node: Node<'_>) -> bool {
        let mut spine = Vec::new();
        let mut at = node;
        let mut found = loop {
            if let Some(&known) = self.negations.get(&at.id()) {
                break known;
            }
            if at.kind() != "list" {
                break negates(at);
            }
            spine.push(at);
            match first_named(at) {
                Some(left) => at = left,
                None => break false,
            }
        };
        for list in spine.into_iter().rev() {
            if !found {
                let mut cursor = list.walk();
                let rest: Vec<_> = list
                    .named_children(&mut cursor)
                    .filter(|child| child.kind() != "comment")
                    .skip(1)
                    .collect();
                found = rest.into_iter().any(negates);
            }
            self.negations.insert(list.id(), found);
        }
        found
    }

    /// Whether `node` or anything in it assigns `GLOBIGNORE` with a `${…}`:
    /// the shell expands the words of a command before it expands the
    /// command's own wildcards, so `rm -rf ${GLOBIGNORE:=x}*git` has it set
    /// when `*git` is read.
    fn holds_ignore_assignment(&self, node: Node<'_>) -> bool {
        let mut found = false;
        unit::for_each_node(node, |inner| {
            found |= inner.kind() == "expansion" && self.assigns_ignore(inner);
        });
        found
    }

    fn walk(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.walk_in(node, stage, level, false);
    }

    /// Walk `node`; `background` says it is followed by `&`, so it runs in a
    /// subshell and a change it makes is not certain to reach the rest of the
    /// line.
    fn walk_in(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize, background: bool) {
        if !self.enter(node, level, background) {
            return;
        }
        if node.kind() == "redirected_statement" {
            self.statement_redirects = node
                .child_by_field_name("body")
                .map(|body| (body.id(), Self::redirect_ranges(node)));
        }
        if matches!(
            node.kind(),
            "redirected_statement"
                | "variable_assignment"
                | "array"
                | "unset_command"
                | "case_item"
                | "test_command"
                | "expansion"
        ) && self.cut_named(node)
        {
            self.split.read_as_two(Some(node.kind()));
        }
        let above = std::mem::replace(&mut self.split.at, level);
        self.node(node, stage, level);
        self.split.at = above;
        self.leave(node, background);
    }

    /// Before the walk reads `node`, at `level`: `false` when it is not to
    /// read it, being too deep, or read here whole. Kept out of `node`, which
    /// the walk recurses through, and whose frame is the deepest nesting's.
    #[inline(never)]
    fn enter(&mut self, node: Node<'_>, level: usize, background: bool) -> bool {
        if level + self.split.base > unit::MAX_TREE_DEPTH {
            self.split
                .problem(Rule::Unreadable, "nests too deeply to read", None);
            return false;
        }
        if self.reads_again(node) {
            return false;
        }
        self.split.branches += usize::from(background);
        if STATEMENTS.contains(&node.kind()) {
            self.split.statement();
            if std::mem::take(&mut self.awaiting) {
                self.repeat_body(node);
            }
        }
        if CHAINS.contains(&node.kind()) {
            self.chain.get_or_insert(node.id());
        } else if node.kind() != "command" && self.chain.is_some() {
            self.contexts.push((node.id(), self.chain.take()));
        }
        true
    }

    /// Begin the body of a zsh `repeat N` that stood alone at `node`, the
    /// statement after it, which zsh reads past the separators (`repeat 3;
    /// do …; done`, `repeat 3` and a group or a command on the next line):
    /// a group that starts it is the body, a `do` that starts it opens the
    /// list up to a `done`, and anything else is the body whole, as zsh's
    /// `repeat N` and a sublist.
    fn repeat_body(&mut self, node: Node<'_>) {
        let mut first = node;
        while CHAINS.contains(&first.kind()) {
            let Some(child) = first
                .child_by_field_name("body")
                .or_else(|| first.named_child(0))
            else {
                break;
            };
            first = child;
        }
        if first.kind() == "compound_statement" {
            let at = self.split.begin_repeat(false, false);
            self.split.repeat_until(at, Some(first.id()));
        } else if first.kind() == "command"
            && first
                .child_by_field_name("name")
                .is_some_and(|name| bare_word(name, self.source, "do"))
        {
            let at = self.split.begin_repeat(true, false);
            self.split.repeat_until(at, None);
            self.split.repeat_do = true;
        } else {
            let at = self.split.begin_repeat(false, true);
            self.split.repeat_until(at, Some(node.id()));
        }
    }

    /// After the walk read `node`, which [`Walker::enter`] let it read.
    #[inline(never)]
    fn leave(&mut self, node: Node<'_>, background: bool) {
        if self.contexts.last().is_some_and(|(id, _)| *id == node.id()) {
            if let Some((_, chain)) = self.contexts.pop() {
                self.chain = chain;
            }
        } else if self.chain == Some(node.id()) {
            self.chain = None;
        }
        self.split.left(node.id(), self.chain);
        // `! cd s && rm -rf ../x` runs `rm` when the `cd` failed.
        if node.kind() == "negated_command" {
            self.split.statement();
        }
        self.split.branches -= usize::from(background);
    }

    fn node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        match node.kind() {
            // The assignments in front of a command are that command's, which
            // `command` reads; what they hold is still walked.
            "command" => self.command_node(node, stage, level),
            // `cmd < f`, `cmd > f`, `cmd <<EOF`.
            // The redirects of a command are for its input too: a
            // here-document it reads its code from.
            "redirected_statement" => self.statement(node, stage, level),
            // `GLOBIGNORE=x` on a line of its own, or after `export`: the
            // shell has it from here on.
            "variable_assignment" => {
                self.split.note_assigned(true);
                self.assignment(node);
                self.assigned(node, level);
            }
            // The right side of `&&` and `||` may not run.
            "list" => self.list(node, stage, level),
            // `unset GLOBIGNORE` turns bash's option off as `shopt -u` does;
            // `unset -f GLOBIGNORE` removes a function, not the variable.
            "unset_command" => self.unset_node(node, stage, level),
            // `export "GLOBIGNORE=x"`, `declare 'GLOBIGNORE=x'`: a quoted
            // assignment is a string, not an assignment node.
            "declaration_command" => self.declaration_node(node, stage, level),
            // `(( GLOBIGNORE=1 ))`
            "binary_expression" => self.binary_node(node, stage, level),
            // `: ${GLOBIGNORE:=x}`: the expansion sets it.
            "expansion" => self.expansion_node(node, stage, level),
            // `(( GLOBIGNORE++ ))`, `(( --GLOBIGNORE ))`: an empty variable
            // becomes 1 or -1.
            "postfix_expression" | "unary_expression" => self.counted_node(node, stage, level),
            // What may not run, may run more than once, or runs when the
            // line calls it. A function body or a loop may run after the
            // line has turned the option on, which the walk's end settles.
            "if_statement"
            | "case_statement"
            | "while_statement"
            | "for_statement"
            | "c_style_for_statement"
            | "function_definition" => self.compound_node(node, stage, level),
            "pipeline" => {
                let pipeline = self.split.pipeline(stage);
                self.pipeline_in(node, pipeline, 0, level);
            }
            "file_redirect" => {
                self.lost_unread(node);
                self.redirect(node);
                self.children(node, None, level);
            }
            "herestring_redirect" => {
                self.lost_unread(node);
                self.children(node, stage, level);
            }
            // The grammar reads `$(…)` in a here-document's body but not a
            // backtick substitution, which the shell runs when the delimiter
            // is not quoted: `heredoc_backticks` reads those as code.
            "heredoc_redirect" => self.walk_heredoc(node, stage, level, None),
            // `[[ 'a[$(cmd)]' -eq 0 ]]`: the shell evaluates an arithmetic
            // operand, subscript and all, so a quoted `$(…)` runs.
            "test_command" => self.test_node(node, stage, level),
            // A subshell's `cd` does not move the rest of the line.
            "subshell" | "command_substitution" | "process_substitution" => {
                self.apart_node(node, stage, level);
            }
            _ => self.children(node, stage, level),
        }
    }

    /// `unset`, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    fn unset_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.split.note_assigned(true);
        let mut cursor = node.walk();
        let names: Vec<&str> = node
            .named_children(&mut cursor)
            .map(|name| unit::text(&name, self.source))
            .collect();
        let function = names
            .iter()
            .any(|name| name.starts_with('-') && !name.starts_with("--") && name.contains('f'));
        if !function && names.contains(&dotglob::GLOBIGNORE) {
            self.split.show(Flag::Bash, stage.is_none());
        }
        if !function {
            self.forget_unset(node);
        }
        self.children(node, stage, level);
    }

    /// The variables `unset` takes out (see [`Self::forget`]).
    fn forget_unset(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let names: Vec<Arg> = node
            .named_children(&mut cursor)
            .filter(|word| !unit::text(word, self.source).starts_with('-'))
            .map(|word| self.arg(word))
            .collect();
        for name in names.iter().filter_map(declared_name) {
            self.forget(name.0.as_deref());
        }
    }

    /// `export`, `declare` and their kind, kept out of `node`, which the walk
    /// recurses through.
    #[inline(never)]
    fn declaration_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // What it gives a variable is not surely what the variable holds
        // when the declaration may fail (see [`declaration_fails`]).
        let fails = self.declaration_may_fail(node);
        let effects = self.declaration_effects(node);
        // What an attribute does to a value counts for the assignments of
        // the declaration that gives it, and what comes after.
        self.declares(&effects, true);
        self.split.failing += usize::from(fails);
        self.declaration_read(node, stage, level);
        self.split.failing -= usize::from(fails);
        self.declares(&effects, false);
    }

    /// What the declaration `node` does to the variables it names (see
    /// [`declaration_effects`]).
    fn declaration_effects(&self, node: Node<'_>) -> Declared {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return Declared::default();
        };
        let mut cursor = node.walk();
        let words: Vec<Arg> = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                "variable_assignment" => Arg::Unknown(unit::text(&child, self.source).to_string()),
                _ => self.arg(child),
            })
            .collect();
        declaration_effects(unit::text(&keyword, self.source), &words)
    }

    /// Note what a declaration does to the variables it names: `before` it
    /// is read, the attributes that change the values it gives; after, what
    /// makes the assignments after it fail or take the variable out of what
    /// programs are given (`export -n` of `ZIPOPT` leaves `ZIP` to read).
    fn declares(&mut self, effects: &Declared, before: bool) {
        if before {
            if effects.attributes.is_some() {
                for name in &effects.names {
                    self.split.lock(name.as_deref(), effects.attributes);
                }
            }
            return;
        }
        for target in &effects.references {
            self.refer(target.as_deref());
        }
        if effects.locks || effects.unexports {
            for name in &effects.names {
                self.split.lock(name.as_deref(), None);
            }
        }
        if effects.unexports {
            for name in &effects.names {
                self.forget(name.as_deref());
            }
        }
    }

    /// The value `value` an assignment gives `name`, when `name` is a
    /// nameref: a plain name makes it another name for that variable, as
    /// `declare -n NAME=target` does (see [`Self::refer`]).
    fn reference_assigned(&mut self, name: &str, value: &Arg) {
        let name = name.split('[').next().unwrap_or(name);
        if !self.split.is_reference(name) {
            return;
        }
        // A value that is no name (`R=-m`) is assigned to what `R` stands
        // for, which is known; one only known when it runs may be a name.
        match value.known() {
            Some(text) => {
                if let Some(target) = plain_name(text) {
                    self.refer(Some(&target));
                }
            }
            None => self.refer(None),
        }
    }

    /// A variable `declare -n` makes another name stand for is assigned
    /// through it, which the guard does not follow: what it holds is one
    /// more value only known when it runs. `None` for a variable only known
    /// when it runs.
    fn refer(&mut self, target: Option<&str>) {
        match target {
            None => self.forget(None),
            Some(name) if !startup::named_file(name) => {
                let value = Arg::Unknown(format!("{name} through a reference"));
                self.split.branches += 1;
                self.split.note_variable(name, value, false, self.depth);
                self.split.branches -= 1;
            }
            Some(_) => {}
        }
    }

    /// `unset` and `export -n` take the variable out (see [`Split::forget`]).
    fn forget(&mut self, name: Option<&str>) {
        self.split.forget(name, false);
    }

    /// Whether the declaration `node` may fail (see [`declaration_fails`]).
    fn declaration_may_fail(&self, node: Node<'_>) -> bool {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return false;
        };
        let mut cursor = node.walk();
        let words = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                "variable_assignment" => Arg::Unknown(unit::text(&child, self.source).to_string()),
                _ => self.arg(child),
            });
        // Only the words up to the first name are read.
        let mut options = Vec::new();
        for word in words {
            let name = word
                .known()
                .is_none_or(|text| !text.starts_with(['-', '+']))
                || matches!(word.known(), Some("--"));
            options.push(word);
            if name {
                break;
            }
        }
        declaration_fails(unit::text(&keyword, self.source), &options)
    }

    /// [`Self::declaration_node`]'s reading of the declaration.
    fn declaration_read(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if self.cut_children(node) {
            self.split.read_as_two(Some(node.kind()));
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() != "variable_assignment" && self.arg_hides(child) {
                self.split.hide();
            }
            if child.kind() != "variable_assignment" {
                self.exported_options(child);
                let text = unit::text(&child, self.source);
                // What the declaration is given is read as written: a brace
                // list in it makes words the guard does not read for what it
                // sets.
                if brace::spell(text, self.split) != Spelled::Plain {
                    self.split.unspelled(Some(text));
                }
                let written = startup::Written {
                    expanded: text.contains(['$', '`']),
                    pwd: text.contains("PWD"),
                };
                self.startup_words(&[self.arg(child)], written);
            }
        }
        let first = self.split.units.len();
        self.declaration(node, stage);
        let own = first..self.split.units.len();
        self.children(node, stage, level);
        // What its substitutions run is handed to it, as to a
        // command: `export $(cat .env)` sets what `cat` prints.
        self.split
            .nest(own.clone(), own.end..self.split.units.len());
    }

    /// An arithmetic or test expression of two operands, kept out of `node`,
    /// which the walk recurses through.
    #[inline(never)]
    fn binary_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        let assigns = operator.is_some_and(|operator| {
            operator.ends_with('=') && !matches!(operator, "==" | "!=" | "<=" | ">=")
        });
        if assigns && self.assigns_in_chain(node) {
            self.split.hide();
        }
        // `((PATH=1))` sets a variable the interpreter after it may
        // be given.
        let assigned = assigns && self.in_arithmetic(node);
        self.split.note_assigned(assigned);
        if let (true, Some(left)) = (assigned, node.child_by_field_name("left")) {
            self.set_by_operand(left);
        }
        self.children(node, stage, level);
    }

    /// The variable `operand`, the left side of an arithmetic assignment
    /// or the operand of one that counts, is set to a value only known when
    /// it runs. One spelled with an expansion may be any variable.
    fn set_by_operand(&mut self, operand: Node<'_>) {
        let text = unit::text(&operand, self.source).trim();
        let name = if text.contains(['$', '`']) {
            Arg::Unknown(text.to_string())
        } else {
            Arg::Known(text.to_string())
        };
        self.set_by_reading(&name, Arg::Unknown(text.to_string()));
    }

    /// A `${…}` expansion, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    fn expansion_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        if self.assigns_ignore(node) {
            self.split.hide();
        }
        let assigned = self.assigns_default(node);
        self.split.note_assigned(assigned);
        self.children(node, stage, level);
    }

    /// An arithmetic operand counted up or down, or a unary expression, kept
    /// out of `node`, which the walk recurses through.
    #[inline(never)]
    fn counted_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let text = unit::text(&node, self.source);
        let bare = text.replace("++", "").replace("--", "");
        if bare.len() < text.len() && bare.trim() == dotglob::GLOBIGNORE {
            self.split.hide();
        }
        let assigned = bare.len() < text.len() && self.in_arithmetic(node);
        self.split.note_assigned(assigned);
        if assigned {
            if let Some(operand) = node.named_child(0) {
                self.set_by_operand(operand);
            }
        }
        self.children(node, stage, level);
    }

    /// A branch, a loop or a function definition, kept out of `node`, which the
    /// walk recurses through.
    #[inline(never)]
    fn compound_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let body = !matches!(node.kind(), "if_statement" | "case_statement");
        if matches!(node.kind(), "for_statement" | "case_statement") && self.cut_children(node) {
            self.split.read_as_two(Some(node.kind()));
        }
        if node.kind() == "for_statement"
            && node
                .child_by_field_name("variable")
                .is_some_and(|name| unit::text(&name, self.source) == dotglob::GLOBIGNORE)
        {
            self.split.hide();
        }
        // `for f in *git(D); do rm -rf "$f"; done`: the body works
        // on names the qualifier let a wildcard match.
        let mut cursor = node.walk();
        if node.kind() == "for_statement"
            && node
                .children_by_field_name("value", &mut cursor)
                .any(|word| self.qualified(word))
        {
            self.split.hide_functions();
        }
        let function = self.function_start(node);
        // `if true; then …; fi` runs its body: a `cd` in it is no
        // `cd` that may not have run. It is still a branch for all
        // else (the option, a definition, where a `cd` is placed).
        let taken = self.always_taken(node);
        // The variable of `for` and `select` is set for the body
        // (`for PATH in /x; do …`).
        self.split.note_assigned(node.kind() == "for_statement");
        self.split.branches += 1;
        self.split.taken += usize::from(taken);
        self.split.bodies += usize::from(body);
        self.split.repeats += usize::from(body);
        let start = (self.split.units.len(), self.split.reads.len());
        if body {
            self.split.begin_body();
        }
        if let Some(function) = &function {
            let here = function.here.clone();
            self.function_children(node, stage, level, &here);
        } else if node.kind() == "for_statement" {
            self.loop_children(node, stage, level);
        } else {
            self.children(node, stage, level);
        }
        if node.kind() == "for_statement" {
            self.bind_loop(node, start);
        }
        if body {
            self.split
                .end_body(function.as_ref().map(|function| function.name.as_str()));
        }
        self.function_end(function);
        // A function defined here may stand for a program of the same
        // name (`node() { NODE_OPTIONS=… command node "$@"; }`) from
        // here on.
        self.split.assigned_earlier |= node.kind() == "function_definition";
        self.split.repeats -= usize::from(body);
        self.split.bodies -= usize::from(body);
        self.split.taken -= usize::from(taken);
        self.split.branches -= 1;
    }

    /// A test, kept out of `node`, which the walk recurses through.
    #[inline(never)]
    fn test_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut hidden = false;
        let mut assigns = false;
        unit::for_each_node(node, |inner| {
            hidden |= inner.kind() == "raw_string" && {
                let text = unit::text(&inner, self.source);
                text.contains("$(") || text.contains('`')
            };
            assigns |= assigns_in_test(inner, self.source);
        });
        if hidden {
            self.split.problem(
                Rule::Unknown,
                "may run a command hidden in a test's arithmetic",
                Some(unit::text(&node, self.source)),
            );
        }
        if assigns {
            self.split.problem(
                Rule::Unknown,
                "may set a variable in a test's arithmetic",
                Some(unit::text(&node, self.source)),
            );
        }
        self.children(node, stage, level);
    }

    /// A subshell or a substitution, kept out of `node`, which the walk
    /// recurses through.
    #[inline(never)]
    fn apart_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        self.substituted(node);
        let saved = self.save_apart();
        self.split.apart += 1;
        self.children(node, stage, level);
        self.split.apart -= 1;
        self.restore_apart(saved);
    }

    /// What [`Self::apart_node`] puts back after its children, held on the
    /// heap so that the frame of the walk, which nests as deep as the tree,
    /// does not hold it.
    #[inline(never)]
    fn save_apart(&mut self) -> Box<(unit::Place, unit::Hidden)> {
        Box::new((self.split.dir_snapshot(), self.split.hidden_snapshot()))
    }

    #[inline(never)]
    #[allow(
        clippy::boxed_local,
        reason = "the box keeps the saved state off the frame of the walk that recurses"
    )]
    fn restore_apart(&mut self, saved: Box<(unit::Place, unit::Hidden)>) {
        let (outer, hidden) = *saved;
        self.split.restore_dir(outer);
        self.split.restore_hidden(hidden);
    }

    /// A redirected statement, with its redirects and the words they took
    /// at hand for its body (kept out of `node`, which the walk recurses
    /// through).
    fn statement(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let outer = self.redirected.take();
        let outer_lost = self.lost.take();
        self.redirected = self.redirects(node);
        self.lost = self.lost_words(node);
        // A statement's redirects are read in it: a write is placed at the
        // statement, and the commands it redirects hold it (see
        // `Split::hold_redirect`).
        self.split.enter_command(node.byte_range());
        // When a redirect may fail the shell does not run the body, so what
        // it gives a variable is not surely what the variable holds.
        let fails = self.redirects_may_fail(node);
        self.split.failing += usize::from(fails);
        self.redirected(node, stage, level);
        self.split.failing -= usize::from(fails);
        self.split.leave_command();
        self.redirected = outer;
        self.lost = outer_lost;
    }

    /// Whether a redirect of the statement `node` may fail, so that the shell
    /// does not run its body. Only three kinds are relied on not to: a close
    /// (`>&-`, `3<&-`), a here-document or a here-string, and a file redirect
    /// to `/dev/null`. Any other file may not exist or not be one the line
    /// may open, a copy of a descriptor (`>&2`, `3>&1`) may be of one that is
    /// closed (the line does not say which it closed or opened), and a word
    /// only known when it runs may be anything.
    fn redirects_may_fail(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let mut fails = false;
        // A command holds the redirects written before its name, and any the
        // grammar puts among its words, as children of its own.
        let mut redirects: Vec<Node<'_>> = node
            .children_by_field_name("redirect", &mut cursor)
            .collect();
        if node.kind() == "command" {
            redirects.extend(node.named_children(&mut cursor).filter(|child| {
                matches!(
                    child.kind(),
                    "file_redirect" | "heredoc_redirect" | "herestring_redirect"
                )
            }));
        }
        for redirect in redirects {
            fails |= self.redirect_may_fail(redirect);
            // The grammar holds the redirects that follow a here-document's
            // in it (`cat <<EOF > out`).
            let mut inner = redirect.walk();
            for held in redirect.children_by_field_name("redirect", &mut inner) {
                fails |= self.redirect_may_fail(held);
            }
        }
        fails
    }

    /// Whether the redirect `redirect` may fail (see
    /// [`Self::redirects_may_fail`]).
    fn redirect_may_fail(&self, redirect: Node<'_>) -> bool {
        // A descriptor the shell may not have to give (above 9, or a
        // `{name}` it picks) may fail to open.
        let numbered = redirect
            .child_by_field_name("descriptor")
            .is_none_or(|descriptor| {
                unit::text(&descriptor, self.source)
                    .parse::<u32>()
                    .is_ok_and(|number| number <= 9)
            });
        if !numbered {
            return true;
        }
        if redirect.kind() != "file_redirect" {
            return false;
        }
        let mut cursor = redirect.walk();
        let operator = redirect
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        // The close has no destination of its own.
        if matches!(operator, Some(">&-" | "<&-")) {
            return false;
        }
        let Some(destination) = redirect.child_by_field_name("destination") else {
            return true;
        };
        match operator {
            Some(">&" | "<&") => unit::text(&destination, self.source) != "-",
            Some(">" | ">>" | ">|" | "<" | "&>" | "&>>") => {
                self.arg(destination).known() != Some("/dev/null")
            }
            _ => true,
        }
    }

    /// The lone `-` words the grammar dropped before `redirect` (see
    /// [`dropped_dashes`]), none for most; `None` when other text stands
    /// before it.
    fn dashes(&self, redirect: Node<'_>) -> Option<&[Range<usize>]> {
        match self.gaps.get(&redirect.id()) {
            Some(gap) => gap.as_deref(),
            None => Some(&[]),
        }
    }

    /// Whether `redirect`, written with a number the shell takes for a word
    /// (`99999999999>x`, more than an `int` holds), or after text that is in
    /// no node of the tree and is no lone `-` (see [`dropped_dashes`]), cannot
    /// be read: the grammar reads such a number as the descriptor, though the
    /// shell reads it as a word of the command. Neither is put back as a word,
    /// the line is unreadable.
    fn unreadable_number(&self, redirect: Node<'_>) -> bool {
        redirect
            .child_by_field_name("descriptor")
            .is_some_and(|number| !is_descriptor(unit::text(&number, self.source)))
            || self.dashes(redirect).is_none()
    }

    /// A redirect that cannot be read (see [`Walker::unreadable_number`]), and words
    /// after the file of `redirect` that are no command's arguments (see
    /// [`Lost`]): the shell refuses the line (`{ ls; } > out rm -rf ~`), or
    /// reads it in a way the grammar does not show, so they cannot be read.
    fn lost_unread(&mut self, redirect: Node<'_>) {
        if self.unreadable_number(redirect) {
            self.split.problem(
                Rule::Unreadable,
                "has a redirect the grammar reads differently from the shell",
                Some(unit::text(&redirect, self.source)),
            );
            return;
        }
        if (!lost_in(redirect, self.source).is_empty()
            || !self.dashes(redirect).unwrap_or_default().is_empty())
            && !self
                .lost
                .as_ref()
                .is_some_and(|lost| lost.redirects.contains(&redirect.id()))
        {
            self.split.problem(
                Rule::Unreadable,
                "has words after a redirect that cannot be read",
                Some(unit::text(&redirect, self.source)),
            );
        }
    }

    /// Whether `node` is an `if` that surely runs its one body: its condition
    /// is the command `true` or `:` alone, no `elif` or `else` follows, no
    /// function of that name is defined to stand in for it, and no alias,
    /// `enable` or `disable` may have changed what the name stands for.
    fn always_taken(&self, node: Node<'_>) -> bool {
        if node.kind() != "if_statement" {
            return false;
        }
        let mut cursor = node.walk();
        let other = node
            .named_children(&mut cursor)
            .any(|child| matches!(child.kind(), "elif_clause" | "else_clause"));
        let mut conditions = node
            .children_by_field_name("condition", &mut cursor)
            .filter(Node::is_named);
        let (Some(condition), None) = (conditions.next(), conditions.next()) else {
            return false;
        };
        let name = unit::text(&condition, self.source).trim();
        !other
            && condition.kind() == "command"
            && matches!(name, "true" | ":")
            && !self.split.defines_function(name)
            && !self.split.renames_builtins()
    }

    /// A list of commands joined by `&&` and `||`: the right side of either
    /// may not run.
    ///
    /// The grammar makes
    /// the left side of each `&&` and `||` a list of its own, a level deeper
    /// (`a && b && c` is `(a && b) && c`), so a chain is as deep as it is
    /// long. The lists on its left are read in a loop that holds each one on
    /// the heap, never by the walk recursing into them, so a chain at the
    /// length limit, thousands of lists, takes no more of the thread's stack
    /// than one list does. Each is still a level of the tree: past the depth
    /// limit the line is unreadable. Only the walk of a command recurses;
    /// all else is done in the helpers, so this frame, which lists nested in
    /// subshells recurse through, stays small.
    fn list(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut open = Vec::new();
        self.list_open(&mut open, node, stage, level);
        while let Some((child, stage, level)) = self.list_next(&mut open) {
            self.walk(child, stage, level);
            self.list_walked(&mut open);
        }
    }

    /// Begin reading the list `node`, on top of the lists `open` holds.
    #[inline(never)]
    fn list_open<'tree>(
        &mut self,
        open: &mut Vec<Listed<'tree>>,
        node: Node<'tree>,
        stage: Option<Stage>,
        level: usize,
    ) {
        let list = self.split.list_start();
        let last = self
            .tail_of
            .contains(&node.id())
            .then(|| last_child(node).map(|last| last.id()))
            .flatten();
        // The first stage of a pipeline that the grammar made of the list
        // before it (see [`Walker::unstaged`]): only the last command is in
        // the pipeline.
        let staged = match self.unstaged.take() {
            Some((id, outer)) if id == node.id() => last_child(node).map(|last| (last.id(), outer)),
            other => {
                self.unstaged = other;
                None
            }
        };
        let mut cursor = node.walk();
        let children = node.children(&mut cursor).collect();
        open.push(Listed {
            node,
            children,
            next: 0,
            list,
            at: 0,
            link: None,
            exit: None,
            last,
            staged,
            stage,
            level,
        });
    }

    /// The next command of the lists `open` holds for the walk, with the
    /// stage and level to walk it at, or `None` when all are read. A list on
    /// the left of the one being read is opened here, and a list read to the
    /// end is closed.
    #[inline(never)]
    fn list_next<'tree>(
        &mut self,
        open: &mut Vec<Listed<'tree>>,
    ) -> Option<(Node<'tree>, Option<Stage>, usize)> {
        loop {
            let reading = open.last_mut()?;
            let Some(child) = reading.children.get(reading.next).copied() else {
                let done = open.pop()?;
                self.split.list_end(done.list);
                if let Some(outer) = open.last_mut() {
                    // The list read was the left side of `outer`.
                    self.leave(done.node, false);
                    self.split.list_head(false);
                    outer.at += 1;
                }
                continue;
            };
            reading.next += 1;
            let Some((stage, level)) = self.list_child(reading, child) else {
                continue;
            };
            if reading.link.is_none() && child.kind() == "list" {
                if self.enter(child, level, false) {
                    self.list_open(open, child, stage, level);
                } else {
                    self.split.list_head(false);
                    reading.at += 1;
                }
                continue;
            }
            return Some((child, stage, level));
        }
    }

    /// Take `child`, the next child of the list `reading` holds: `None` when
    /// it is an operator, and otherwise the stage and level to read the
    /// command at, the link begun when it is on the right side of `&&` or
    /// `||`.
    #[inline(never)]
    fn list_child(
        &mut self,
        reading: &mut Listed<'_>,
        child: Node<'_>,
    ) -> Option<(Option<Stage>, usize)> {
        let stage = match reading.staged {
            Some((last, outer)) if child.id() != last => outer,
            _ => reading.stage,
        };
        // The right side of `||` only runs when the left failed: a `cd`
        // on the left may not have moved the line. When that side ends
        // the shell (`cd s || exit`), the rest of the line runs only
        // where the left side took it.
        if child.kind() == "||" {
            // A redirect the grammar holds on the whole list is on its
            // last command (`cd s || exit 2> e`).
            // A left side that may succeed when its `cd` failed (`! cd
            // s || exit`, or a `cd` the line made a function of) does
            // not say the `cd` ran.
            if reading.stage.is_none()
                && reading.staged.is_none()
                && child
                    .next_named_sibling()
                    .is_some_and(|right| self.exits(right))
                && !redirected_last(reading.node)
                && !child
                    .prev_named_sibling()
                    .is_none_or(|left| self.negates(left))
                && !["cd", "chdir", "pushd", "popd"]
                    .iter()
                    .any(|name| self.split.defines_function(name))
            {
                reading.exit = Some(self.split.exits_after());
            }
            self.split.list_or(&reading.list);
        }
        if !child.is_named() {
            return None;
        }
        // A `cd` on the right side runs only when the left let it: when
        // it did not (`cd sub && cd sub2`), the line may still be where
        // that side began, or where the list did.
        reading.link = (reading.at > 0).then(|| self.split.link_start());
        // A redirect on the whole list is opened before its last command
        // runs, and after the ones before it did: after `&&`, where a
        // plain `cd` before it that failed left the line is not one.
        if Some(child.id()) == reading.last {
            self.tail = Some(Tail {
                here: self.split.opens_here(),
                now: self.split.opens_now(),
                moved: self.split.moved_so_far(),
                moves: self.split.moves_so_far(),
                first: self.split.units.len(),
            });
        }
        if reading.link.is_none() {
            self.split.list_head(heads_list(child));
        }
        Some((stage, reading.level + 1))
    }

    /// After the walk read the command [`Walker::list_next`] gave it, of the
    /// list on top of `open`.
    #[inline(never)]
    fn list_walked(&mut self, open: &mut [Listed<'_>]) {
        let Some(reading) = open.last_mut() else {
            return;
        };
        if let Some(link) = reading.link.take() {
            self.split.link_end(&reading.list, link);
            if let Some(exit) = reading.exit.take() {
                self.split.exited(exit);
            }
        } else {
            self.split.list_head(false);
        }
        reading.at += 1;
    }

    /// Whether `node`, the right side of an `||`, ends the shell: the
    /// builtin `exit`, alone or last in a `{ …; }` group. Not `return`, which
    /// bash goes on past outside a function; not an `exit` with a redirect,
    /// before or after its name, which does not run when the redirect fails;
    /// not one with more than one argument, which zsh goes on past; not one
    /// in a subshell, a pipeline or the background, which ends only that
    /// process; and not after a function of that name, an alias, `enable` or
    /// `disable` may have changed what the name stands for.
    fn exits(&self, node: Node<'_>) -> bool {
        let mut node = node;
        while node.kind() == "compound_statement" {
            // `{ …; exit & }` ends only the background process.
            let Some(last) = last_child(node)
                .filter(|last| last.next_sibling().is_none_or(|next| next.kind() != "&"))
            else {
                return false;
            };
            node = last;
        }
        let mut cursor = node.walk();
        let mut arguments = node.children_by_field_name("argument", &mut cursor);
        let one = arguments
            .next()
            .is_none_or(|argument| !many_words(unit::text(&argument, self.source)))
            && arguments.next().is_none();
        let mut cursor = node.walk();
        let redirected = node.named_children(&mut cursor).any(|child| {
            matches!(
                child.kind(),
                "file_redirect" | "heredoc_redirect" | "herestring_redirect"
            )
        });
        node.kind() == "command"
            && node
                .child_by_field_name("name")
                .is_some_and(|name| unit::text(&name, self.source) == "exit")
            && one
            && !redirected
            && !self.split.defines_function("exit")
            && !self.split.renames_builtins()
    }

    /// Note a function definition before its body is read: its name, where
    /// the line is, and how many `cd`s were read (kept out of `node`, which
    /// the walk recurses through).
    fn function_start(&mut self, node: Node<'_>) -> Option<Box<Defining>> {
        let name = node
            .child_by_field_name("name")
            .filter(|_| node.kind() == "function_definition")?;
        let name = unit::text(&name, self.source);
        self.split.define_function(name);
        let opens = node
            .child_by_field_name("redirect")
            .is_some_and(|redirect| self.opens_by_folder(redirect));
        Some(Box::new(self.split.defining(name, opens)))
    }

    /// A call to a function whose body moves the line, or whose definition
    /// is redirected, opens its redirects from the folder the call is made
    /// in, which the walk works out from where the definition began.
    fn function_end(&mut self, start: Option<Box<Defining>>) {
        if let Some(start) = start {
            self.split.defined(*start);
        }
    }

    /// Whether `last`, the last argument of `command`, is the number written
    /// right against the redirect after the command (`0` in `exec 0<.env`):
    /// its descriptor, which the grammar reads apart.
    fn descriptor_of_redirect(&self, command: Node<'_>, last: Node<'_>) -> bool {
        if last.kind() != "number"
            || last.end_byte() != command.end_byte()
            || !is_descriptor(unit::text(&last, self.source))
        {
            return false;
        }
        let Some(statement) = command
            .parent()
            .filter(|parent| parent.kind() == "redirected_statement")
        else {
            return false;
        };
        let mut cursor = statement.walk();
        let found = statement
            .children_by_field_name("redirect", &mut cursor)
            .next()
            .is_some_and(|redirect| {
                redirect.kind() == "file_redirect"
                    && redirect.start_byte() == last.end_byte()
                    && redirect.child_by_field_name("descriptor").is_none()
            });
        found
    }

    /// Take off `nodes`, the arguments of `command`, the numbers written
    /// right against a redirect of the command that the grammar left them to
    /// (`0` in `bash 0<<< "cmd"`, `bash 0<<< "cmd" -s`): each is that
    /// redirect's descriptor, not an argument.
    fn drop_descriptors(&self, command: Node<'_>, nodes: &mut Vec<Node<'_>>) {
        if !nodes.iter().any(|arg| arg.kind() == "number") {
            return;
        }
        let mut cursor = command.walk();
        let mut starts: Vec<usize> = command
            .children_by_field_name("redirect", &mut cursor)
            .filter(|redirect| {
                matches!(
                    redirect.kind(),
                    "file_redirect" | "herestring_redirect" | "heredoc_redirect"
                ) && redirect.child_by_field_name("descriptor").is_none()
            })
            .map(|redirect| redirect.start_byte())
            .collect();
        starts.sort_unstable();
        nodes.retain(|arg| {
            arg.kind() != "number"
                || !is_descriptor(unit::text(arg, self.source))
                || starts.binary_search(&arg.end_byte()).is_err()
        });
    }

    /// Whether `redirect` opens a file that a relative name picks by the
    /// folder the shell is in.
    fn opens_by_folder(&self, redirect: Node<'_>) -> bool {
        let mut cursor = redirect.walk();
        let nodes: Vec<Node<'_>> = if redirect.kind() == "heredoc_redirect" {
            redirect.named_children(&mut cursor).collect()
        } else {
            vec![redirect]
        };
        nodes.into_iter().any(|node| {
            let mut cursor = node.walk();
            let operator = node
                .children(&mut cursor)
                .find(|child| !child.is_named())
                .map(|child| unit::text(&child, self.source));
            let Some((Arg::Known(target), _)) = self.file_redirect(node) else {
                return false;
            };
            // `2>&1` and `>&-` name a descriptor, not a file.
            let descriptor = target == "-" || target.chars().all(|c| c.is_ascii_digit());
            !target.starts_with(['/', '~'])
                && match operator {
                    Some("<" | ">" | ">>" | "&>" | "&>>" | ">|" | "<>") => true,
                    Some(">&" | "&>&") => !descriptor,
                    _ => false,
                }
        })
    }

    /// The parts of a function definition: the redirect on it is opened at
    /// each call, from the folder the call is made in, which the walk takes
    /// to be the one the line is in where it is defined (`from`).
    fn function_children(
        &mut self,
        node: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        from: &OpensFrom,
    ) {
        let mut cursor = node.walk();
        let all: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in all.iter().enumerate() {
            if !child.is_named() {
                continue;
            }
            if matches!(child.kind(), "file_redirect" | "heredoc_redirect") {
                self.split.definition_redirects();
            }
            match child.kind() {
                "file_redirect" => self.walk_redirect_from(*child, stage, level, from.clone()),
                "heredoc_redirect" => self.walk_heredoc(*child, stage, level, Some(from.clone())),
                _ => {
                    let background = all.get(at + 1).is_some_and(|next| next.kind() == "&");
                    self.walk_in(*child, stage, level + 1, background);
                }
            }
        }
    }

    /// The stages of `node`, numbered from `first` in `pipeline`, and the
    /// number after the last. A child that is itself a pipeline (the grammar
    /// nests the rest of a pipeline that follows a here-document) is part of
    /// the same pipeline, its stages numbered on from the ones before it.
    fn pipeline_in(
        &mut self,
        node: Node<'_>,
        pipeline: usize,
        first: usize,
        level: usize,
    ) -> usize {
        if level + self.split.base > unit::MAX_TREE_DEPTH {
            self.split
                .problem(Rule::Unreadable, "nests too deeply to read", None);
            return first;
        }
        let mut next = first;
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "pipeline" {
                next = self.pipeline_in(child, pipeline, next, level + 1);
            } else {
                let stage = Stage {
                    pipeline,
                    index: next,
                };
                // `a && b 2>&1 | c`: only `b` is in the pipeline.
                if next == 0 {
                    if let Some(list) = redirected_list(child) {
                        let outer = self.split.parents.get(&pipeline).copied();
                        self.unstaged = Some((list.id(), outer));
                    }
                }
                // A stage runs in a subshell of its own.
                self.split.apart += 1;
                self.walk(child, Some(stage), level + 1);
                self.split.apart -= 1;
                self.unstaged = None;
                next += 1;
            }
        }
        next
    }

    /// A `for` over words written out (no expansion in the list), whose body
    /// does not set the variable and defines no function: `effect` and the
    /// rule about reading a key read each body unit and each `<` redirect in
    /// it with every word in place of the variable.
    fn bind_loop(&mut self, node: Node<'_>, start: (usize, usize)) {
        let (Some(variable), Some(body)) = (
            node.child_by_field_name("variable"),
            node.child_by_field_name("body"),
        ) else {
            return;
        };
        let mut cursor = node.walk();
        let words: Vec<Arg> = node
            .children_by_field_name("value", &mut cursor)
            .map(|word| self.arg(word))
            .collect();
        if words.is_empty() || words.iter().any(|word| word.known().is_none()) {
            return;
        }
        let name = unit::text(&variable, self.source);
        if reassigns(body, name, self.source) {
            return;
        }
        let words = words
            .iter()
            .filter_map(Arg::known)
            .map(str::to_string)
            .collect();
        self.split.bind(name, words, start);
    }

    /// The children of a `for`, as [`Self::children`] walks them; the loop's
    /// variable is then set from what runs in its words and from the
    /// variables they name, as `k=$(cat f)` is (`for k in $(cat f)`).
    fn loop_children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let first = self.split.units.len();
        let mut cursor = node.walk();
        let values: Vec<Node<'_>> = node.children_by_field_name("value", &mut cursor).collect();
        let last = values.last().map(Node::id);
        let mut end = first;
        let all: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in all.iter().enumerate() {
            if child.is_named() {
                let background = all.get(at + 1).is_some_and(|next| next.kind() == "&");
                self.walk_in(*child, stage, level + 1, background);
            }
            if Some(child.id()) == last {
                end = self.split.units.len();
            }
        }
        if let Some(variable) = node.child_by_field_name("variable") {
            let text: Vec<&str> = values
                .iter()
                .map(|value| unit::text(value, self.source))
                .collect();
            let name = unit::text(&variable, self.source);
            self.split.assign(name, first..end, &text.join(" "));
        }
    }

    fn children(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let mut cursor = node.walk();
        let all: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for (at, child) in all.iter().enumerate() {
            if child.is_named() {
                let background = all.get(at + 1).is_some_and(|next| next.kind() == "&");
                self.walk_in(*child, stage, level + 1, background);
            }
        }
    }

    /// The words the shell makes of the word the line writes at `range` when
    /// it holds a brace list or a sequence outside quotes (`x.{a,b}`,
    /// `{1..3}`), each an argument of its own, as the walk reads a plain word
    /// (a tilde, a quoted empty word, a part only known when it runs as a
    /// template). A word that zsh reads another way with `extendedglob` on
    /// (`zsh`) is read as each element of its lists alone. A word the guard
    /// cannot read at all (a list too long to read, a form it does not model)
    /// is one only known when it runs, and a finding of its own. `None` for a
    /// word with no list, which is read as it is written.
    fn spelled_words(&mut self, range: Range<usize>, zsh: bool) -> Option<Vec<Arg>> {
        let text: &str = self.source;
        let source = text.get(range)?;
        let spelled = if zsh {
            brace::elements(source, self.split)
        } else {
            brace::spell(source, self.split)
        };
        match spelled {
            Spelled::Plain => None,
            Spelled::Words(words) => Some(
                words
                    .into_iter()
                    .map(|made| self.made_arg(made, source))
                    .collect(),
            ),
            // Each element alone, in no order: the words are read as well,
            // and the word is one the guard does not spell out too.
            Spelled::Alone(words) => {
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
            Spelled::Unknown => {
                self.split.unspelled(Some(source));
                Some(vec![Arg::Unknown(source.to_string())])
            }
        }
    }

    /// One word of a brace word spelled out, read as the walk reads a word
    /// of the line: a part only known when it runs makes it a template, `~+`
    /// is `$PWD`, and a `~` is only known when it runs once the line sets
    /// `HOME`.
    fn made_arg(&self, made: Made, source: &str) -> Arg {
        let Made { text, hole, runs } = made;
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
        if text.starts_with('~') && self.split.reassigned("HOME") {
            Arg::Unknown(text)
        } else {
            Arg::Known(text)
        }
    }

    /// Where the word that starts at `start` and so far ends at `end` ends, and
    /// how many of the nodes `after` it take part: while it holds a bare `{`
    /// that is not closed, the nodes that touch it are the rest of it (the
    /// grammar cuts a word that has a substitution in backticks inside a
    /// list, or an escape after its `{`).
    fn word_end(&self, start: usize, end: usize, after: &[Node<'_>]) -> (usize, usize) {
        let mut open = bare_balance(self.source.get(start..end).unwrap_or_default());
        let (mut end, mut joined) = (end, 0);
        while open > 0 {
            let Some(next) = after.get(joined).filter(|next| next.start_byte() == end) else {
                break;
            };
            open += bare_balance(unit::text(next, self.source));
            end = next.end_byte();
            joined += 1;
        }
        (end, joined)
    }

    /// The reading of the argument at `node` as the words the shell makes
    /// of it, and where it is in `args`. The grammar cuts a word that is a
    /// substitution in backticks inside a list in two, the first with the
    /// list's `{` unclosed (`{a,`x`}`): the nodes that touch it are the
    /// same word, read as one, so that the reading takes the arguments of
    /// all of them.
    fn spelled(&mut self, node: Node<'_>, after: &[Node<'_>], at: usize) -> (usize, Option<Alt>) {
        let (cut, cut_end) = cut_chain(node, self.source);
        let (end, joined) = self.word_end(
            node.start_byte(),
            cut_end,
            after.get(cut..).unwrap_or_default(),
        );
        let count = 1 + joined;
        let zsh = self.zsh_reading(node).is_some();
        let range = node.start_byte()..end;
        let Some(args) = self.spelled_words(range.clone(), zsh) else {
            return (end, None);
        };
        let spots = args
            .iter()
            .map(|word| self.spot(range.clone(), word, false))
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

    /// Whether the command at `node`, with the words after the file of a
    /// redirect (`lost`), holds a word the grammar cut apart (see
    /// [`Self::cut_in`]): its own nodes, and the redirects of the statement it
    /// is the body of, whose own text is not a gap.
    fn cut_apart(&self, node: Node<'_>, lost: &[Range<usize>]) -> bool {
        let mut cursor = node.walk();
        let mut ranges: Vec<Range<usize>> = node
            .children(&mut cursor)
            .map(|child| child.byte_range())
            .collect();
        // The redirects of the statement it is the body of (kept as it was
        // entered: the parent of a node is found by a search from the root).
        if let Some((body, redirects)) = &self.statement_redirects {
            if *body == node.id() {
                ranges.extend(redirects.iter().cloned());
            }
        }
        ranges.extend(lost.iter().cloned());
        self.cut_in(ranges)
    }

    /// The ranges of the redirects of `statement`, and of their named parts:
    /// the redirect, and its file, which a word cut after it is not part of.
    fn redirect_ranges(statement: Node<'_>) -> Vec<Range<usize>> {
        let mut cursor = statement.walk();
        let mut ranges = Vec::new();
        for redirect in statement
            .children(&mut cursor)
            .filter(|child| child.kind().ends_with("redirect"))
        {
            ranges.push(redirect.byte_range());
            let mut inner = redirect.walk();
            ranges.extend(
                redirect
                    .named_children(&mut inner)
                    .map(|child| child.byte_range()),
            );
        }
        ranges
    }

    /// [`Self::cut_in`] for the named parts of `node`, and of the redirects
    /// among them: the words of a statement, an assignment, an array, an
    /// `unset`, a `case` item, a test, an expansion.
    fn cut_named(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let mut ranges = Vec::new();
        for child in node.named_children(&mut cursor) {
            ranges.push(child.byte_range());
            if child.kind().ends_with("redirect") {
                let mut inner = child.walk();
                ranges.extend(
                    child
                        .named_children(&mut inner)
                        .map(|part| part.byte_range()),
                );
            }
        }
        self.cut_in(ranges)
    }

    /// [`Self::cut_in`] for the parts of `node`: the words of a `for` or a
    /// `case`, the arguments of a declaration.
    fn cut_children(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let ranges = node
            .children(&mut cursor)
            .map(|child| child.byte_range())
            .collect();
        self.cut_in(ranges)
    }

    /// Whether `ranges`, the nodes of a command in the line, show that the
    /// grammar cut a word in two: an escaped blank between two of them (it
    /// drops the blank, and the comment a `#` after it makes), or a backslash
    /// right after the end of one (a word is never over just before one). One
    /// pass over the gaps, with no model of what is quoted. A line
    /// continuation is no blank, and the line has none left to see.
    fn cut_in(&self, mut ranges: Vec<Range<usize>>) -> bool {
        ranges.sort_by_key(|range| range.start);
        let mut end = ranges.first().map_or(0, |range| range.start);
        for range in &ranges {
            if (range.start > end
                && self
                    .source
                    .get(end..range.start)
                    .is_some_and(gap_has_escaped_blank))
                || self.source.as_bytes().get(range.end) == Some(&b'\\')
            {
                return true;
            }
            end = end.max(range.end);
        }
        false
    }

    /// The program of `command`, which the cut of a word left with none
    /// (see [`cut_after`]), when a redirect on it holds words after its file
    /// (see [`Lost`]): the first of them that is no assignment is the
    /// program, taken out of them with `range` its place, and the rest are
    /// its arguments. An assignment among them is not read as one: the line
    /// is unknown. A program that is a pattern is only known when it runs.
    /// `None` when there is no such word.
    fn lost_program(&mut self, command: Node<'_>, range: &mut Range<usize>) -> Option<Arg> {
        let source = self.source;
        let lost = self
            .lost
            .as_mut()
            .filter(|lost| lost.command == command.id())?;
        let mut unknown = Vec::new();
        // The words taken so far, dropped once at the end.
        let mut taken = 0;
        let program = loop {
            let (Some(word), Some(at)) = (lost.words.get(taken), lost.ranges.get(taken)) else {
                break None;
            };
            taken += 1;
            let written = source.get(at.clone()).unwrap_or_default();
            if launch::is_assignment(written) {
                unknown.push(written.to_string());
                continue;
            }
            *range = at.clone();
            break Some(match word {
                Arg::Known(text) if text.contains(['*', '?', '[', '{']) => {
                    Arg::Unknown(text.clone())
                }
                word => word.clone(),
            });
        };
        lost.words.drain(..taken.min(lost.words.len()));
        lost.ranges.drain(..taken.min(lost.ranges.len()));
        for written in unknown {
            self.split.problem(
                Rule::Unknown,
                "sets a variable after a word the guard reads whole",
                Some(&written),
            );
        }
        program
    }

    fn command(&mut self, node: Node<'_>, stage: Option<Stage>) {
        let Some(name) = node.child_by_field_name("name") else {
            return;
        };
        // The words its brace lists are spelled out into are counted for it
        // alone: an earlier command cannot use up what it may spell.
        self.split.spelled_words = 0;
        // `rm -rf ${GLOBIGNORE:=x}*git`: set while the words are expanded,
        // before the wildcard is.
        if self.holds_ignore_assignment(node) {
            self.split.hide();
        }
        let mut cursor = node.walk();
        let mut nodes: Vec<Node<'_>> = node
            .children_by_field_name("argument", &mut cursor)
            .collect();
        // A word the grammar cut at a `$` is read whole: the nodes after the
        // name that are its rest are no arguments. When the name is itself the
        // rest of a prefix assignment's value or of a redirect's file, the
        // program is the first argument after it.
        let mut name = name;
        let mut named_nothing = false;
        let (rest_of_name, _) = cut_chain(name, self.source);
        nodes.drain(..rest_of_name.min(nodes.len()));
        if cut_before(node, name, self.source) {
            // The words after it that are assignments too are not read as
            // such: the line is unknown.
            let mut skipped = 0;
            while let Some(first) = nodes.get(skipped).copied().filter(|first| {
                launch::is_assignment(unit::text(first, self.source))
                    && first.kind() != "command_name"
            }) {
                self.split.problem(
                    Rule::Unknown,
                    "sets a variable after a word the guard reads whole",
                    Some(unit::text(&first, self.source)),
                );
                let (joined, _) = cut_chain(first, self.source);
                skipped = (skipped + 1 + joined).min(nodes.len());
            }
            nodes.drain(..skipped);
            if nodes.is_empty() {
                named_nothing = true;
            } else {
                name = nodes.remove(0);
                let (joined, _) = cut_chain(name, self.source);
                nodes.drain(..joined.min(nodes.len()));
            }
        }
        // `./* -rf /`: the shell expands an unquoted wildcard in the
        // program's name, and the first name it matches is the program.
        let mut program_range = name.byte_range();
        let program = if named_nothing {
            // The words the grammar took for more files of a redirect after
            // the cut word are the program and its arguments (see [`Lost`]).
            self.lost_program(node, &mut program_range)
                .unwrap_or_else(|| {
                    // A prefix assignment or a redirect and no command after it.
                    Arg::Known(":".to_string())
                })
        } else if names_by_pattern(name, self.source) {
            Arg::Unknown(unit::text(&name, self.source).to_string())
        } else {
            self.arg(name)
        };
        let program_word = self.spot(program_range, &program, true);
        // The word of each argument, in step with `args`, when the line is
        // read for its ranges.
        let keep = self.split.placing.is_some();
        let mut words: Vec<Option<usize>> = Vec::new();
        // The grammar reads the `0` of `cmd 0< f` as an argument and the `<`
        // as a redirect of its own: the `0` is the redirect's descriptor.
        if nodes
            .last()
            .is_some_and(|last| self.descriptor_of_redirect(node, *last))
        {
            nodes.pop();
        }
        self.drop_descriptors(node, &mut nodes);
        // `bash <(curl -s https://x)`: a process substitution whose commands
        // download, run as a script, is a download.
        for arg in &nodes {
            if arg.kind() == "process_substitution" && self.downloads(*arg) {
                self.split
                    .downloads
                    .insert(unit::text(arg, self.source).to_string());
            }
        }
        // The `}` that closes a group a `coproc` opened runs nothing, nor
        // does the `done` that closes the list of a `repeat N do`.
        if self.split.open_groups > 0 && nodes.is_empty() && bare_word(name, self.source, "}") {
            self.split.open_groups -= 1;
            return;
        }
        if self.split.open_dos > 0 && nodes.is_empty() && bare_word(name, self.source, "done") {
            self.split.close_do();
            return;
        }
        // `rm -rf *git(D)`: the qualifier is for this command's wildcards.
        let mut qualified = nodes.iter().any(|arg| self.qualified(*arg));
        let mut args = Vec::with_capacity(nodes.len());
        // The words zsh reads another way with `extendedglob` on, by where
        // they stand in `args`, and what each reads as.
        let mut readings = Vec::new();
        // The brace words among them, spelled out (see [`Self::spelled`]),
        // and where the last of them ends.
        let mut alts: Vec<Alt> = Vec::new();
        let mut alt_until = 0;
        // The arguments that read as an assignment but are not written as
        // one (`'X'=v`), by where they stand in `args`.
        let mut lookalikes: Vec<usize> = Vec::new();
        let mut nodes = Cursor::new(nodes);
        while let Some(arg) = nodes.next() {
            // `exec {fd}>out`: a `{NAME}` stuck to a redirect is where bash
            // puts the descriptor it opens, not an argument.
            if let Some(name) = self.names_descriptor(arg) {
                self.set_by_reading(
                    &Arg::Known(name),
                    Arg::Unknown(unit::text(&arg, self.source).to_string()),
                );
                continue;
            }
            // `$"text"` is a locale-translated string: its `$` comes apart
            // from the string, and the word is only known when it runs.
            let translated = !arg.is_named()
                && unit::text(&arg, self.source) == "$"
                && nodes
                    .peek()
                    .is_some_and(|next| next.start_byte() == arg.end_byte());
            // `coproc { {rm,-rf,~}; }`: the grammar reads `{ {` as one word
            // and the rest of the brace list its last `{` opens as the next
            // one. The shell reads a `{` for the first and the list for the
            // rest.
            let opening = arg.kind() == "word"
                && launch::opens_group(unit::text(&arg, self.source))
                && nodes.peek().is_some_and(|next| {
                    next.start_byte() == arg.end_byte()
                        && crate::path::brace_list(&format!("{{{}", unit::text(next, self.source)))
                });
            if let (true, Some(string)) = (translated, nodes.peek().copied()) {
                nodes.next();
                let word = self
                    .source
                    .get(arg.start_byte()..string.end_byte())
                    .unwrap_or_default();
                // Its text is a locale's translation, the text itself where
                // there is none: a `~` in it is a plain character there.
                if let Arg::Known(inner) = self.arg(string) {
                    if inner.starts_with('~') {
                        readings.push((args.len(), vec![Arg::Known(format!("./{inner}"))]));
                    }
                }
                let word = Arg::Unknown(word.to_string());
                let at = self.spot(arg.start_byte()..string.end_byte(), &word, true);
                if keep {
                    words.push(at);
                }
                args.push(word);
            } else if let (true, Some(next)) = (opening, nodes.peek().copied()) {
                nodes.next();
                let braces = unit::text(&arg, self.source).matches('{').count();
                let from = args.len();
                args.extend((1..braces).map(|_| Arg::Known("{".to_string())));
                args.push(match self.arg(next) {
                    Arg::Known(text) => Arg::Known(format!("{{{text}")),
                    _ => Arg::Unknown(
                        self.source
                            .get(arg.end_byte().saturating_sub(1)..next.end_byte())
                            .unwrap_or_default()
                            .to_string(),
                    ),
                });
                // Words the shell reads apart from what the grammar read:
                // each is in the two, not one of them as written.
                if self.split.placing.is_some() {
                    for word in args.get(from..).unwrap_or_default().to_vec() {
                        words.push(self.spot(arg.start_byte()..next.end_byte(), &word, false));
                    }
                }
                // A list that starts a word with an escape (`{\-c,x}`) is cut
                // so too, after its `{`: it is the one word the line writes.
                if unit::text(&arg, self.source) == "{" && arg.start_byte() >= alt_until {
                    let (end, joined) =
                        self.word_end(arg.start_byte(), next.end_byte(), nodes.rest());
                    let range = arg.start_byte()..end;
                    // The nodes joined are not read again one at a time,
                    // whether or not the word makes any.
                    alt_until = alt_until.max(end);
                    if let Some(made) = self.spelled_words(range.clone(), false) {
                        let spots = made
                            .iter()
                            .map(|word| self.spot(range.clone(), word, false))
                            .collect();
                        alts.push(Alt {
                            at: from,
                            count: args.len() - from + joined,
                            args: made,
                            spots,
                        });
                    }
                }
            } else {
                // A word the grammar cut at a `$` is read whole: the nodes
                // after it that are its rest are no words of their own.
                let (cut, cut_end) = cut_chain(arg, self.source);
                // The words the shell makes of a brace list in it are one
                // more way to read the command.
                if arg.start_byte() >= alt_until {
                    let (end, alt) = self.spelled(arg, nodes.rest(), args.len());
                    // Where its nodes that were joined end, whether or not it
                    // made words: they are not read again one at a time.
                    alt_until = alt_until.max(end);
                    alts.extend(alt);
                }
                let value = literal_user_tilde(self.arg(arg), arg, self.source);
                let written = unit::text(&arg, self.source);
                if only_reads_as_assignment(&value, written) || quoted_time(&value, written) {
                    lookalikes.push(args.len());
                }
                self.split
                    .note_ruby_pwd_word(&value, unit::text(&arg, self.source));
                if let Some(reading) = self.zsh_reading(arg) {
                    readings.push((args.len(), reading));
                } else if let Some(literal) = literal_tilde(&value, arg, self.source) {
                    readings.push((args.len(), vec![literal]));
                }
                let at = self.spot(arg.start_byte()..cut_end, &value, true);
                if keep {
                    words.push(at);
                }
                args.push(value);
                for _ in 0..cut {
                    nodes.next();
                }
            }
        }
        // `rm 2>/dev/null -rf ~`: the words the grammar took for more files
        // of a redirect after the command are its arguments.
        let before_lost = args.len();
        let mut lost_alts: Vec<Option<Alt>> = Vec::new();
        let lost_ranges: Vec<Range<usize>> = self
            .lost
            .as_ref()
            .filter(|lost| lost.command == node.id())
            .map(|lost| lost.ranges.clone())
            .unwrap_or_default();
        // Two nodes of the command with an escaped blank between them are
        // one word the grammar cut apart, where a quote ends before the
        // blank: the guard reads the pieces as two words, and says so.
        if self.cut_apart(node, &lost_ranges) {
            self.split.read_as_two(Some(program.text()));
        }
        let mut each = 0;
        while let Some(first) = lost_ranges.get(each) {
            // The grammar cuts these words as the others: the nodes that
            // touch, while a `{` is not closed, are one word.
            let start = first.start;
            let mut end = first.end;
            let mut last = each;
            let mut open = bare_balance(self.source.get(start..end).unwrap_or_default());
            while open > 0 {
                let Some(next) = lost_ranges.get(last + 1).filter(|next| next.start == end) else {
                    break;
                };
                open += bare_balance(self.source.get(next.start..next.end).unwrap_or_default());
                end = next.end;
                last += 1;
            }
            let at = args.len() + lost_alts.len();
            let range = start..end;
            let args_of = self.spelled_words(range.clone(), false);
            lost_alts.push(args_of.map(|args| {
                let spots = args
                    .iter()
                    .map(|word| self.spot(range.clone(), word, false))
                    .collect();
                Alt {
                    at,
                    count: last + 1 - each,
                    args,
                    spots,
                }
            }));
            // The other words of it are in the first's.
            for _ in each..last {
                lost_alts.push(Some(Alt {
                    at,
                    count: 1,
                    args: Vec::new(),
                    spots: Vec::new(),
                }));
            }
            each = last + 1;
        }
        if let Some(lost) = self.lost.as_ref().filter(|lost| lost.command == node.id()) {
            for (at, (range, word)) in lost.ranges.iter().zip(&lost.words).enumerate() {
                let written = self.source.get(range.clone()).unwrap_or_default();
                if only_reads_as_assignment(word, written) || quoted_time(word, written) {
                    lookalikes.push(args.len() + at);
                }
            }
            args.extend(lost.words.iter().cloned());
            qualified |= lost.qualified;
            if self.split.placing.is_some() {
                let lost_words: Vec<(Range<usize>, Arg)> = lost
                    .ranges
                    .iter()
                    .cloned()
                    .zip(lost.words.iter().cloned())
                    .collect();
                for (range, word) in lost_words {
                    words.push(self.spot(range, &word, true));
                }
            }
        }
        // The grammar leaves a `-` that is the last word before a
        // here-document out of the tree (`cat a - <<EOF` has the argument
        // `a` only): it is an argument all the same.
        let lost = dashes_before_heredoc(self.source.get(node.end_byte()..).unwrap_or_default());
        args.extend(std::iter::repeat_n(Arg::Known("-".to_string()), lost));
        // A here-document or here-string is the program's input. tree-sitter
        // drops a lone `-` before the redirect (`python3 - <<'PY'`), which
        // names that input, so it is put back when the lines above did not.
        let mut stdin = None;
        if let Some((input, from)) = self.input(node) {
            let gap = self.source.get(node.start_byte()..from).unwrap_or_default();
            if lost == 0
                && gap.split_whitespace().any(|word| word == "-")
                && !args.iter().any(|arg| arg.known() == Some("-"))
            {
                args.push(Arg::Known("-".to_string()));
            }
            stdin = Some(input);
        }
        // `read GLOBIGNORE`, `printf -v GLOBIGNORE`, `printf -vGLOBIGNORE`,
        // `let GLOBIGNORE=1`: set by a command whose value the line does not
        // show or reads as an assignment.
        let names = |at: usize| args.get(at).and_then(Arg::known) == Some(dotglob::GLOBIGNORE);
        let sets = match program.known() {
            Some("read" | "mapfile" | "readarray") => (0..args.len()).any(names),
            Some("printf") => {
                args.iter().any(|arg| {
                    arg.known().and_then(|word| word.strip_prefix("-v"))
                        == Some(dotglob::GLOBIGNORE)
                }) || args
                    .iter()
                    .enumerate()
                    .any(|(at, arg)| arg.known() == Some("-v") && names(at + 1))
            }
            Some("let") => args
                .iter()
                .any(|arg| dotglob::assigns_hiding(arg) || dotglob::arithmetic_hides(arg)),
            _ => false,
        };
        if sets {
            self.split.hide();
        }
        if program
            .known()
            .is_some_and(|name| startup::read_into(name, &args))
        {
            self.split.problem(
                Rule::Unknown,
                "sets a variable the shell runs later to a value only known when it runs",
                Some(program.text()),
            );
        }
        // `BASH_ENV=f bash -c '…'`: the shell it starts runs `f` first.
        let mut cursor = node.walk();
        let assignments: Vec<Node<'_>> = node
            .children(&mut cursor)
            .filter(|child| child.kind() == "variable_assignment")
            .collect();
        let mut startup = Rc::default();
        // In front of a special builtin the assignment outlives it: it stays
        // set, and exported, for the rest of the line (POSIX mode, and an
        // `EXIT` or `RETURN` trap that runs with it still set). It is read
        // as the line-level statement it then is.
        let outlives = program
            .known()
            .is_some_and(|name| startup::SPECIAL.contains(&name));
        for assignment in &assignments {
            if let Some(file) = self.startup(*assignment) {
                if outlives {
                    self.split.add_startup(file);
                } else if !startup::push(&mut startup, file) {
                    self.split.startup_overflow();
                }
            }
        }
        self.declared(program.known(), &args);
        self.set_by_builtin(program.known(), &args);
        self.foreign_export(program.known(), &args);
        // `GLOBIGNORE=x bash -c '…'`: the shell it starts has the option.
        let mut cursor = node.walk();
        let prefixed = node
            .children(&mut cursor)
            .filter(|child| child.kind() == "variable_assignment")
            .any(|assignment| self.sets_hiding(assignment));
        // In front of a call to a function the line defines, it is set while
        // the body runs.
        if prefixed
            && program
                .known()
                .is_some_and(|name| self.split.defines_function(name))
        {
            self.split.hide_functions();
        }
        let outer = self.split.scope_hidden(prefixed);
        // `NODE_OPTIONS=… node -e …`: node reads the value as its options.
        // The same for `PYTHONPATH=… python3 -c …` and `ZIPOPT=… zip`.
        let options = self.split.node_options.len();
        let paths = self.split.python_path.len();
        let zip = self.split.zip_env.clone();
        let terraform = self.split.argument_variables.len();
        let mut cursor = node.walk();
        let assignments: Vec<Node<'_>> = node
            .children(&mut cursor)
            .filter(|child| child.kind() == "variable_assignment")
            .collect();
        // In front of a call to a function the line defines (now or further
        // on), a variable is set while its body runs, which may hold inline
        // code: a variable the line sets, whatever its name.
        if !assignments.is_empty() {
            let words: Vec<&str> = program
                .known()
                .into_iter()
                .chain(args.iter().filter_map(Arg::known))
                .take(32)
                .collect();
            self.split.note_prefixed(&words);
        }
        // Inline code is not read whole by a program given an environment.
        let environed = assignments.len();
        self.split.environment += environed;
        // In front of git itself, a value written `$PWD` is expanded by the
        // shell that starts it; a function of the name may be run instead.
        let before_git = !assignments.is_empty()
            && program.known().is_some_and(|name| {
                (name == "git" || name.starts_with("git-")) && !self.split.defines_function(name)
            });
        for assignment in &assignments {
            self.value_spot(*assignment);
            self.node_options(*assignment, true, before_git);
        }
        // What a script this command runs in this shell (`eval`) sets stays
        // set past the assignments in front of the command.
        let boundary = self.split.variables_mark();
        let before = self.split.qualify(qualified);
        // On Windows, Git Bash and MSYS2 hand a word that is `//` and a
        // name to a Windows program with one `/` off (`cmd //c` is `cmd /c`),
        // read as the switch it is for every program, in the words a brace
        // list makes as in the line as written.
        // A word written with one `/` is kept, for a Windows program to be
        // read both as the option it is to Cygwin and as the path Git Bash
        // hands it (see [`crate::gitbash`]).
        let on_windows = self.split.on_windows();
        let mut slashed: Vec<String> = Vec::new();
        let mut msys = |args: &mut [Arg]| {
            for arg in args.iter() {
                if let Some(text) = arg.known().filter(|text| crate::gitbash::slashed(text)) {
                    slashed.push(text.to_string());
                }
            }
            if on_windows {
                for arg in args {
                    if let Some(switch) = arg.known().and_then(msys_switch) {
                        *arg = Arg::Known(switch);
                    } else if let Some(path) = arg.known().and_then(msys_drive) {
                        *arg = Arg::Known(path);
                    }
                }
            }
        };
        msys(&mut args);
        // The command read with the words the shell makes of its brace lists
        // in place of them, kept apart from the command as written.
        let mut looks = vec![false; args.len()];
        for at in &lookalikes {
            if let Some(look) = looks.get_mut(*at) {
                *look = true;
            }
        }
        let spelled_args = (!alts.is_empty() || lost_alts.iter().any(Option::is_some))
            .then(|| spelled_arguments(&args, &words, &looks, before_lost, &alts, &lost_alts))
            .map(|(mut spelled, spots, looks)| {
                msys(&mut spelled);
                (spelled, spots, looks)
            });
        self.split.slashed.extend(slashed);
        let plain_time = quoted_time(&program, unit::text(&name, self.source));
        let mut unit = Unit::new(Shell::Posix, program, args, stage);
        unit.lookalikes = looks;
        unit.plain_time = plain_time;
        if self.split.placing.is_some() {
            // The arguments the grammar left out of the tree (a `-`) have
            // no word of their own.
            words.resize(unit.args.len(), None);
            unit.words = crate::located::Worded::new(program_word, words);
        }
        unit.stdin = stdin;
        unit.startup = startup;
        let spelled = spelled_args
            .filter(|(spelled, _, _)| *spelled != unit.args)
            .map(|(spelled, mut spots, looks)| {
                let mut other = unit.clone();
                other.args = spelled;
                other.lookalikes = looks;
                if self.split.placing.is_some() {
                    spots.resize(other.args.len(), None);
                    other.words = crate::located::Worded::new(program_word, spots);
                }
                other
            });
        let valued = self.split.valued_units(&unit);
        // Kept out of `add_readings` when there are none: its frame is not
        // added to the deepest walk of a nested line.
        if readings.is_empty() {
            self.add_written(unit);
            self.add_spelled(spelled);
        } else {
            self.add_readings(unit, readings, spelled);
        }
        for copy in valued {
            self.add_valued(copy);
        }
        self.split.environment -= environed;
        self.split.restore_qualified(before);
        self.split.carry_since(&boundary);
        self.split.node_options.truncate(options);
        self.split.python_path.truncate(paths);
        self.split.zip_env = zip;
        self.split.truncate_argument_variables(terraform);
        self.split.restore_carried();
        self.split.unscope_hidden(outer);
        // In front of a special builtin the assignment outlives the command
        // in a POSIX shell, as one more value the variable may hold.
        if outlives {
            self.split.failing += 1;
            for assignment in &assignments {
                self.node_options(*assignment, false, false);
            }
            self.split.failing -= 1;
        }
    }

    /// Add `unit`, and, when zsh reads some of its words another way with
    /// `extendedglob` on (`readings`), the unit with those words as a second
    /// reading, and a third when a word reads as two patterns: a line run by
    /// bash, where `setopt` fails, reads them as written, so each is judged. A `cd` is not read twice, since the
    /// second would start where the first went: its words are only known
    /// when it runs.
    fn add_readings(
        &mut self,
        mut unit: Unit,
        readings: Vec<(usize, Vec<Arg>)>,
        spelled: Option<Unit>,
    ) {
        let moves = std::iter::once(&unit.program)
            .chain(&unit.args)
            .filter_map(Arg::known)
            .any(|word| {
                matches!(
                    unit::key(word, Shell::Posix).as_str(),
                    "cd" | "chdir" | "pushd" | "popd"
                )
            });
        if moves {
            for (at, _) in readings {
                if let Some(arg) = unit.args.get_mut(at) {
                    *arg = Arg::Unknown(arg.text().to_string());
                }
            }
            self.add_written(unit);
            self.add_spelled(spelled);
            return;
        }
        // One unit with the first reading of each word, and one more with the
        // second where a word has two (`x#.git`).
        let mut others = vec![unit.clone()];
        for (at, reading) in readings {
            for (one, arg) in reading.into_iter().enumerate() {
                if one == others.len() {
                    others.push(others[0].clone());
                }
                if let Some(slot) = others.get_mut(one).and_then(|other| other.args.get_mut(at)) {
                    *slot = arg;
                }
            }
        }
        let before = std::mem::replace(&mut self.split.spelled_reading, false);
        launch::add_either(self.split, unit, others, self.depth);
        self.split.spelled_reading = before;
        self.add_spelled(spelled);
    }

    /// Add `unit`, a command as the line writes it: not a reading of the
    /// words a brace list makes, whatever it is added inside.
    fn add_written(&mut self, unit: Unit) {
        let before = std::mem::replace(&mut self.split.spelled_reading, false);
        launch::add(self.split, unit, self.depth);
        self.split.spelled_reading = before;
    }

    /// Add `unit`, a command read with the values of its variables (see
    /// [`Split::valued_units`]): read as a reading with the words of its brace
    /// lists is, and what it would change twice is left out.
    fn add_valued(&mut self, unit: Unit) {
        let spelled = std::mem::replace(&mut self.split.spelled_reading, true);
        let valued = std::mem::replace(&mut self.split.valued_reading, true);
        launch::add(self.split, unit, self.depth);
        self.split.spelled_reading = spelled;
        self.split.valued_reading = valued;
    }

    /// Add `unit`, a command read with the words its brace lists make, if
    /// there is one: a program that changes how the shell reads the rest of
    /// the line is not read so (see [`launch::keeps_its_words`]).
    fn add_spelled(&mut self, unit: Option<Unit>) {
        let Some(unit) = unit else {
            return;
        };
        let before = std::mem::replace(&mut self.split.spelled_reading, true);
        launch::add(self.split, unit, self.depth);
        self.split.spelled_reading = before;
    }

    /// What the word at `node` reads as when zsh reads it with
    /// `extendedglob` on and that differs from the word as written (see
    /// [`extended::reading`]): a plain pattern, two that take its names
    /// between them, or a place only known when it runs. `None` while the
    /// option is off, and for a word with nothing the option changes.
    fn zsh_reading(&self, node: Node<'_>) -> Option<Vec<Arg>> {
        if !self.split.extended_glob() {
            return None;
        }
        let mut chars = Vec::new();
        let mut unknown_value = false;
        self.word_chars(node, &mut chars, &mut unknown_value)?;
        let reading = extended::reading(&chars)?;
        let unknown = || vec![Arg::Unknown(unit::text(&node, self.source).to_string())];
        if unknown_value {
            return Some(unknown());
        }
        let known = |text: &String| !(text.starts_with('~') && self.split.reassigned("HOME"));
        Some(match reading {
            Reading::Pattern(text) if known(&text) => vec![Arg::Known(text)],
            Reading::Either(hidden, rest) if known(&hidden) && known(&rest) => {
                vec![Arg::Known(hidden), Arg::Known(rest)]
            }
            _ => unknown(),
        })
    }

    /// The characters of the word at `node`, each with whether the shell
    /// reads it as written: an escaped or quoted one is itself, and so is
    /// what an expansion gives (`$PWD/.gi#t`: zsh does not read the value
    /// as a pattern, but the rest of the word still is one). An expansion
    /// whose value is only known when it runs stands as one character that is
    /// itself, and sets `unknown`. `None` for a word of another kind.
    fn word_chars(
        &self,
        node: Node<'_>,
        chars: &mut Vec<(char, bool)>,
        unknown: &mut bool,
    ) -> Option<()> {
        let source = unit::text(&node, self.source);
        match node.kind() {
            "word" | "number" => {
                let mut escaped = false;
                for c in source.chars() {
                    if escaped {
                        chars.push((c, false));
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else {
                        chars.push((c, true));
                    }
                }
            }
            "raw_string"
            | "string"
            | "simple_expansion"
            | "expansion"
            | "command_substitution"
            | "arithmetic_expansion" => {
                if let Arg::Known(text) = self.arg(node) {
                    chars.extend(text.chars().map(|c| (c, false)));
                } else {
                    chars.push(('\0', false));
                    *unknown = true;
                }
            }
            "concatenation" => {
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

    /// What redirects the input of the command at `node`: a here-document or
    /// here-string gives its text, and any other redirect of the input (a
    /// file, a second one) an unknown, since which one the program reads is
    /// not worth working out. The byte where the redirects start comes too.
    /// `None` when the input is not redirected, or the command is part of a
    /// pipeline, where the tree does not say which command a here-document
    /// is for.
    fn input(&self, node: Node<'_>) -> Option<(Arg, usize)> {
        // A here-string is a redirect of the command itself; the others are
        // the redirected statement's, whose body the command is.
        let mut inputs = Vec::new();
        let mut from = usize::MAX;
        let mut cursor = node.walk();
        for redirect in node.children_by_field_name("redirect", &mut cursor) {
            from = from.min(redirect.start_byte());
            self.inputs(redirect, &mut inputs);
        }
        if let Some(redirected) = self.redirected.as_ref().filter(|r| r.body == node.id()) {
            inputs.extend(redirected.inputs.iter().cloned());
            from = from.min(redirected.from);
        }
        let input = match inputs.len() {
            0 => return None,
            1 => inputs.pop().flatten(),
            _ => None,
        };
        Some((
            input.unwrap_or_else(|| Arg::Unknown("<input>".to_string())),
            from,
        ))
    }

    /// What the redirects of a redirected statement are for its body, when
    /// the body is a command; asking the tree for a node's parent walks it
    /// from the top, which a long line would pay for at each command.
    fn redirects(&self, statement: Node<'_>) -> Option<Redirected> {
        let body = statement
            .child_by_field_name("body")
            .filter(|body| body.kind() == "command")?;
        let mut inputs = Vec::new();
        let mut from = usize::MAX;
        let mut cursor = statement.walk();
        for redirect in statement.children_by_field_name("redirect", &mut cursor) {
            from = from.min(redirect.start_byte());
            self.inputs(redirect, &mut inputs);
        }
        Some(Redirected {
            body: body.id(),
            inputs,
            from,
            range: statement.byte_range(),
        })
    }

    /// The `NAME` of `word`, an argument, when it is a `{NAME}` (one word to
    /// the grammar, or a concatenation) stuck to the redirect operator after
    /// it (`exec {fd}>out`, `exec {fd}>&-`): bash opens a descriptor and puts
    /// its number in `NAME`.
    fn names_descriptor(&self, word: Node<'_>) -> Option<String> {
        let text = unit::text(&word, self.source);
        text.strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
            .filter(|name| {
                name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
            .filter(|_| {
                self.source
                    .get(word.end_byte()..)
                    .is_some_and(|rest| rest.starts_with(['<', '>']))
            })
            .map(str::to_string)
    }

    /// The words the grammar took for more files of the redirects of
    /// `statement` (see [`Lost`]), with the command they are arguments of.
    /// `None` when there are none, or when the statement's body is a group,
    /// a loop, a branch or a subshell, which takes no arguments: the
    /// redirects are then unreadable (see the `file_redirect` arm of
    /// [`Self::node`]).
    fn lost_words(&self, statement: Node<'_>) -> Option<Lost> {
        let mut redirects = Vec::new();
        let mut nodes = Vec::new();
        let mut dashes = Vec::new();
        let mut cursor = statement.walk();
        for redirect in statement.children_by_field_name("redirect", &mut cursor) {
            // The redirects the grammar holds inside a here-document's
            // (`cat <<EOF > out -n`) are the command's too.
            let mut inner = redirect.walk();
            let held: Vec<Node<'_>> = if redirect.kind() == "heredoc_redirect" {
                redirect
                    .children_by_field_name("redirect", &mut inner)
                    .collect()
            } else {
                Vec::new()
            };
            for redirect in std::iter::once(redirect).chain(held) {
                // A redirect the grammar reads differently from the shell
                // leaves the words unread: it is left to `lost_unread`.
                if self.unreadable_number(redirect) {
                    continue;
                }
                let dropped = self.dashes(redirect).unwrap_or_default().to_vec();
                let lost = lost_in(redirect, self.source);
                if lost.is_empty() && dropped.is_empty() {
                    continue;
                }
                redirects.push(redirect.id());
                nodes.extend(lost);
                // The `-` words the grammar dropped are put back, each in
                // its place.
                dashes.extend(dropped);
            }
        }
        if redirects.is_empty() {
            return None;
        }
        nodes.sort_by_key(Node::start_byte);
        let qualified = nodes.iter().any(|word| self.qualified(*word));
        let mut found: Vec<(Range<usize>, Arg)> = nodes
            .iter()
            .map(|word| (word.byte_range(), self.arg(*word)))
            .chain(
                dashes
                    .into_iter()
                    .map(|range| (range, Arg::Known("-".to_string()))),
            )
            .collect();
        found.sort_by_key(|(range, _)| range.start);
        let (ranges, words): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        let body = statement.child_by_field_name("body")?;
        let command = if body.kind() == "command" {
            body
        } else {
            last_simple(body)?
        };
        Some(Lost {
            command: command.id(),
            redirects,
            words,
            ranges,
            qualified,
        })
    }

    /// The redirects of the input at `redirect`, also the ones the tree
    /// nests inside a here-document: each is its text when it is one, and
    /// `None` when the program reads something else.
    fn inputs(&self, redirect: Node<'_>, inputs: &mut Vec<Option<Arg>>) {
        let on_input = match redirect.child_by_field_name("descriptor") {
            Some(descriptor) => unit::text(&descriptor, self.source) == "0",
            None => self
                .adjacent_descriptor(redirect)
                .is_none_or(|number| number == 0),
        };
        let mut cursor = redirect.walk();
        match redirect.kind() {
            "heredoc_redirect" => {
                if on_input {
                    inputs.push(self.heredoc(redirect));
                }
                for child in redirect.named_children(&mut cursor) {
                    if matches!(child.kind(), "file_redirect" | "herestring_redirect") {
                        self.inputs(child, inputs);
                    }
                }
            }
            "herestring_redirect" if on_input => {
                let text = redirect
                    .named_children(&mut cursor)
                    .find(|child| child.kind() != "file_descriptor");
                inputs.push(text.and_then(|text| match self.arg(text) {
                    Arg::Known(text) => Some(Arg::Known(format!("{text}\n"))),
                    _ => None,
                }));
            }
            "file_redirect" if on_input => {
                let operator = redirect
                    .children(&mut cursor)
                    .find(|child| !child.is_named())
                    .map(|child| unit::text(&child, self.source));
                if operator.is_some_and(|operator| operator.starts_with('<')) {
                    let downloads = redirect
                        .child_by_field_name("destination")
                        .filter(|to| to.kind() == "process_substitution")
                        .is_some_and(|to| self.downloads(to));
                    inputs.push(downloads.then(|| Arg::Unknown(DOWNLOADED_INPUT.to_string())));
                }
            }
            _ => {}
        }
    }

    /// The text of a here-document, when it is plain text: the delimiter is
    /// quoted, or the body has nothing the shell would expand. `<<-` takes
    /// the tabs off the front of each line.
    fn heredoc(&self, redirect: Node<'_>) -> Option<Arg> {
        let mut cursor = redirect.walk();
        let children: Vec<Node<'_>> = redirect.named_children(&mut cursor).collect();
        let start = children
            .iter()
            .find(|child| child.kind() == "heredoc_start")?;
        let body = children
            .iter()
            .find(|child| child.kind() == "heredoc_body")?;
        let delimiter = unit::text(start, self.source);
        let body = unit::text(body, self.source);
        let quoted = delimiter.contains(['\'', '"', '\\']);
        if !quoted && body.contains(['$', '`', '\\']) {
            return None;
        }
        let strips = redirect
            .children(&mut cursor)
            .any(|child| !child.is_named() && unit::text(&child, self.source) == "<<-");
        let text = if strips {
            body.lines()
                .map(|line| line.trim_start_matches('\t'))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            body.to_string()
        };
        Some(Arg::Known(text))
    }

    /// Whether `assignment` gives a variable a value that turns the option
    /// on: `GLOBIGNORE` not empty, `BASHOPTS` with `dotglob`.
    fn sets_hiding(&self, assignment: Node<'_>) -> bool {
        assignment.child_by_field_name("name").is_some_and(|name| {
            dotglob::hides(
                unit::text(&name, self.source),
                assignment
                    .child_by_field_name("value")
                    .map(|value| self.arg(value))
                    .as_ref(),
            )
        })
    }

    /// Whether `assignment` turns the zsh option on through its `options`
    /// table: `options[extendedglob]=on`, `options+=(extendedglob on)`,
    /// `options[autocd]=on` (see [`extended::assigns`]).
    fn sets_option(&self, assignment: Node<'_>, option: extended::ZshOption) -> bool {
        let Some(name) = assignment.child_by_field_name("name") else {
            return false;
        };
        let name = unit::text(&name, self.source);
        if !name.starts_with("options") {
            return false;
        }
        let values: Vec<Arg> = match assignment.child_by_field_name("value") {
            Some(value) if value.kind() == "array" => {
                let mut cursor = value.walk();
                value
                    .named_children(&mut cursor)
                    .map(|word| self.arg(word))
                    .collect()
            }
            Some(value) => vec![self.arg(value)],
            None => Vec::new(),
        };
        extended::assigns(option, name, &values)
    }

    /// `export "NODE_OPTIONS=x"` (a quoted assignment is a string), and
    /// `export NODE_OPTIONS` of a value the line set another way: what node
    /// gets then is not read. `export "TF_CLI_ARGS=x"` is noted too, and so
    /// is `export TF_CLI_ARGS` (also `declare -x`) of a name the line gave
    /// no value it reads: `read`, `mapfile` or `printf -v` may have set it,
    /// so what terraform gets is only known when it runs. The same for
    /// `npm_config_call`, the command `npx` runs.
    fn exported_options(&mut self, node: Node<'_>) {
        let word = self.arg(node);
        let source = unit::text(&node, self.source).trim_matches(['"', '\'']);
        self.exported_word(&word, source);
    }

    /// Note the value `value` of the variable `name` that `export` or the
    /// like gives, written `source`; whether it is one of the variables the
    /// guard reads whole, and nothing else is to be read of the word.
    fn exported_value(&mut self, name: &str, appends: bool, value: Arg, source: &str) -> bool {
        if unit::read_as_arguments(name) {
            // A value of a variable Ruby reads, written with the folder
            // the line is in, is judged against every move of the line.
            self.split.note_ruby_pwd(name, source);
            let sure = self.split.sure_named(name);
            if appends {
                let fish = self.split.dialect == Some("fish");
                self.split.note_append(name, value, source, fish, sure);
            } else {
                self.split
                    .note_argument_variable_as(name.to_string(), value, sure);
            }
            return true;
        }
        if name == "NODE_OPTIONS" {
            // An append adds to the value the line gave it, which may
            // make an option of the two.
            let value = if appends {
                match (self.split.node_options.values().last(), &value) {
                    (Some(Arg::Known(before)), Arg::Known(after)) => {
                        Arg::Known(format!("{before}{after}"))
                    }
                    (None, _) => value,
                    _ => Arg::Unknown(source.to_string()),
                }
            } else {
                value
            };
            self.split.node_options.push(value);
            return true;
        }
        if name == "PYTHONPATH" {
            self.split.python_path.push(value);
            return true;
        }
        let sure = self.split.sure_named(name);
        if appends {
            self.split.zip_env.append(name, &value, false, sure);
        } else {
            self.split.zip_env.set(name, &value, false, sure);
        }
        false
    }

    /// The word `word`, written as `source`, that an `export` or the like
    /// is given: see [`Self::exported_options`].
    fn exported_word(&mut self, word: &Arg, source: &str) {
        // The grammar reads a bare name as a variable, not a word.
        if let Some(name) = Some(word.known().unwrap_or(source))
            .filter(|name| !name.contains('=') && unit::read_as_arguments(name))
        {
            let noted = self
                .split
                .argument_variables
                .iter()
                .any(|(noted, _)| noted == name);
            if !noted {
                self.split
                    .note_argument_variable(name.to_string(), Arg::Unknown(source.to_string()));
            }
            return;
        }
        // The name is the word the shell makes of it, quotes and escapes
        // off (`"npm_config_call"=x`); one only known when it runs may be
        // any variable.
        let assigned = match word.known() {
            // A `~` in a quoted word is no home (see
            // [`unit::literal_settings_tilde`]).
            Some(text) => text
                .split_once('=')
                .map(|(name, value)| (name.to_string(), unit::literal_settings_tilde(name, value))),
            None => source.split_once('=').map(|(name, _)| {
                (
                    name.replace(['"', '\'', '\\'], ""),
                    Arg::Unknown(source.to_string()),
                )
            }),
        };
        if let Some((name, value)) = assigned {
            // `NAME+=x`, quoted or escaped, appends as it does bare: the
            // name is the part before the `+`.
            let (name, appends) = match name.strip_suffix('+') {
                Some(name) => (name.to_string(), true),
                None => (name, false),
            };
            if name.contains(['$', '`']) {
                self.split.problem(
                    Rule::Unknown,
                    "exports a variable only known when it runs",
                    Some(source),
                );
                return;
            }
            // What an attribute of the variable may make of the value is one
            // more it may hold, next to the value as written.
            let mut done = false;
            self.reference_assigned(&name, &value);
            for value in self.split.attributed(&name, value, source) {
                done = self.exported_value(&name, appends, value, source);
            }
            if done {
                return;
            }
        }
        match word.known() {
            Some(text) => {
                if let Some(value) = text.strip_prefix("NODE_OPTIONS=") {
                    self.split.node_options.push(Arg::Known(value.to_string()));
                } else if text == "NODE_OPTIONS" {
                    self.split.node_options.push(Arg::Unknown(text.to_string()));
                } else if let Some(value) = text.strip_prefix("PYTHONPATH=") {
                    self.split.python_path.push(Arg::Known(value.to_string()));
                } else if text == "PYTHONPATH" {
                    self.split.python_path.push(Arg::Unknown(text.to_string()));
                } else if !text.contains('=') {
                    self.split.zip_env.export(text, text);
                }
            }
            None if source.starts_with("NODE_OPTIONS") => {
                self.split
                    .node_options
                    .push(Arg::Unknown(source.to_string()));
            }
            None if source.starts_with("PYTHONPATH") => {
                self.split
                    .python_path
                    .push(Arg::Unknown(source.to_string()));
            }
            None => match source.split_once('=') {
                Some((name, _)) => {
                    let sure = self.split.sure_named(name);
                    self.split
                        .zip_env
                        .set(name, &Arg::Unknown(source.to_string()), false, sure);
                }
                None => {
                    self.split.zip_env.export(source, source);
                }
            },
        }
    }

    /// `setenv NAME VALUE` in csh and tcsh, and fish's `set`, in the commands
    /// those shells are given: the variable is exported as `export NAME=VALUE`
    /// exports it, with the same rules and notes. A fish `set` that gives a
    /// variable a value is one whether or not it says `--export` (`-x`): it
    /// keeps the export status of a variable the shell inherited, which the
    /// guard cannot see, as `NAME=value; cmd` does in bash. Only `-u`
    /// (`--unexport`) and the forms that erase, query, name, show or list
    /// set nothing. An append or a prepend (`-a`, `-p`) is the append of
    /// `NAME+=VALUE`. A name only known when it runs may be any variable, and
    /// a value of more than one word is only known when it runs. In csh and
    /// tcsh a `set` of one of the four variables they tie to the environment
    /// is the `setenv` of its twin ([`Self::tied_set`]).
    fn foreign_export(&mut self, program: Option<&str>, args: &[Arg]) {
        let Some(dialect) = self.split.dialect else {
            return;
        };
        // fish's `builtin set -x NAME …` is the `set` itself; a word of it
        // that is an option (`builtin -q set`) only asks.
        let (mut program, mut args) = (program, args);
        while dialect == "fish" && program == Some("builtin") {
            match args.split_first() {
                Some((first, rest)) if first.known().is_some_and(|word| !word.starts_with('-')) => {
                    (program, args) = (first.known(), rest);
                }
                _ => return,
            }
        }
        let mut appends = false;
        let at = match (dialect, program) {
            ("csh" | "tcsh", Some("setenv")) => 0,
            ("csh" | "tcsh", Some("set")) => {
                self.tied_set(args);
                return;
            }
            ("fish", Some("set")) => {
                let mut at = 0;
                let (mut exports, mut unexports, mut reads) = (false, false, false);
                while let Some(arg) = args.get(at) {
                    let Some(text) = arg.known() else {
                        // An option only known when it runs may export.
                        self.split.problem(
                            Rule::Unknown,
                            "exports a variable only known when it runs",
                            Some(arg.text()),
                        );
                        return;
                    };
                    if text == "--" {
                        at += 1;
                        break;
                    }
                    let Some(flags) = text.strip_prefix('-').filter(|flags| !flags.is_empty())
                    else {
                        break;
                    };
                    if let Some(long) = flags.strip_prefix('-') {
                        let is = |name: &str, least: usize| {
                            long.len() >= least && name.starts_with(long)
                        };
                        exports |= is("export", 2);
                        unexports |= is("unexport", 4);
                        appends |= is("append", 1) || is("prepend", 2);
                        reads |= is("erase", 2)
                            || is("query", 1)
                            || is("names", 1)
                            || is("show", 1)
                            || is("help", 1);
                    } else {
                        exports |= flags.contains('x');
                        unexports |= flags.contains('u');
                        appends |= flags.contains(['a', 'p']);
                        reads |= flags.contains(['e', 'q', 'n', 'S', 'h']);
                    }
                    at += 1;
                }
                // Erasing, querying, naming, showing and listing set
                // nothing, and `-u` takes the variable out of the
                // environment.
                if reads || (unexports && !exports) {
                    return;
                }
                at
            }
            _ => return,
        };
        let Some(name) = args.get(at) else {
            return;
        };
        self.exported_pair(name, &args[at + 1..], appends);
    }

    /// `set NAME=VALUE`, `set NAME = VALUE` and several of them in one `set`,
    /// in csh and tcsh: `home`, `path`, `term` and `user` are tied to the
    /// environment variables `HOME`, `PATH`, `TERM` and `USER`, which the
    /// programs after it read, so each is the `setenv` of its twin. Any other
    /// `set` sets a variable of the shell only, and a name only known when
    /// it runs may be one of the four. A list of words (`set path=(a $path)`)
    /// is not read by the grammar, and so is unreadable.
    fn tied_set(&mut self, args: &[Arg]) {
        let mut words = args.iter().peekable();
        while let Some(word) = words.next() {
            let (name, mut value) = match word.text().split_once('=') {
                Some((name, value)) => (name, Some((value, word))),
                None => (word.text(), None),
            };
            // `set name = value` and `set name =value`: the `=` is a word of
            // its own or starts the next one.
            if value.is_none() {
                if let Some(next) = words.next_if(|next| next.text().starts_with('=')) {
                    value = Some((&next.text()[1..], next));
                }
            }
            // `set name= value` and `set name = value`: the value is the
            // word after the `=`.
            if value.is_some_and(|(text, _)| text.is_empty()) {
                value = words.next().map(|next| (next.text(), next));
            }
            let values: Vec<Arg> = value
                .map(|(text, from)| match from.known() {
                    Some(_) => Arg::Known(text.to_string()),
                    None => Arg::Unknown(text.to_string()),
                })
                .into_iter()
                .collect();
            let tied = match name {
                "home" | "path" | "term" | "user" => Arg::Known(name.to_ascii_uppercase()),
                _ if name.contains(['$', '`']) => Arg::Unknown(name.to_string()),
                _ => continue,
            };
            self.exported_pair(&tied, &values, false);
        }
    }

    /// `NAME VALUE…` of a `setenv`, or an assignment of a `set` read as one:
    /// see [`Self::foreign_export`].
    fn exported_pair(&mut self, name: &Arg, values: &[Arg], appends: bool) {
        let Some(name_text) = name.known() else {
            self.split.problem(
                Rule::Unknown,
                "exports a variable only known when it runs",
                Some(name.text()),
            );
            return;
        };
        let operator = if appends { "+=" } else { "=" };
        let source = std::iter::once(name_text)
            .chain(std::iter::once(operator))
            .chain(values.iter().map(Arg::text))
            .collect::<String>();
        let word = match values {
            [] => Arg::Known(name_text.to_string()),
            [Arg::Known(value)] => Arg::Known(format!("{name_text}{operator}{value}")),
            _ => Arg::Unknown(source.clone()),
        };
        let source = if values.is_empty() {
            name_text.to_string()
        } else {
            source
        };
        self.exported_word(&word, &source);
        let written = startup::Written {
            expanded: source.contains(['$', '`']),
            pwd: source.contains("PWD"),
        };
        self.startup_words(&[word], written);
    }

    /// Whether `node`, an argument of `export` or `declare`, is a quoted
    /// assignment that turns the option on.
    fn arg_hides(&self, node: Node<'_>) -> bool {
        dotglob::assigns_hiding(&self.arg(node))
    }

    fn assignment(&mut self, node: Node<'_>) {
        self.value_spot(node);
        // `R=ZIPOPT` after `declare -n R` names the variable `R` stands for.
        if let (Some(name), Some(value)) = (
            node.child_by_field_name("name"),
            node.child_by_field_name("value"),
        ) {
            let text = unit::text(&name, self.source);
            let value = self.arg(value);
            self.reference_assigned(text, &value);
        }
        if self.sets_hiding(node) {
            self.split.hide();
        }
        if self.sets_option(node, extended::EXTENDED_GLOB) {
            self.split.extend_glob();
        }
        if self.sets_option(node, extended::AUTO_CD) {
            self.split.turn_autocd_on();
        }
        // Set on a line of its own, or after `export`: the programs after it
        // have it, so it stays for the rest of the line.
        self.node_options(node, false, false);
        // `BASH_ENV=f` on a line of its own, or after `export`, is the
        // file every shell started from here on runs.
        if let Some(file) = self.startup(node) {
            self.split.add_startup(file);
        }
    }

    /// Keep the value `assignment` gives its variable, for the ranges of the
    /// line's findings (see [`crate::located`]).
    fn value_spot(&mut self, assignment: Node<'_>) {
        if self.split.placing.is_some() {
            if let Some(value) = assignment.child_by_field_name("value") {
                let arg = self.arg(value);
                let (_, end) = cut_chain(value, self.source);
                self.spot(value.start_byte()..end, &arg, true);
            }
        }
    }

    /// Note the value `assignment` gives `NODE_OPTIONS`, `PYTHONPATH`,
    /// `ZIPOPT`, `ZIP`, `TF_CLI_ARGS`, `TF_CLI_ARGS_<command>` or
    /// `npm_config_call`, when it is one of those variables'. A `scoped`
    /// one is a command's own, in front of it: it takes the place of the
    /// values before it for that command; one in front of git itself
    /// (`before_git`) that is written from the folder the command runs in is
    /// that folder (see [`unit::from_pwd`]).
    fn node_options(&mut self, assignment: Node<'_>, scoped: bool, before_git: bool) {
        let Some(name) = assignment.child_by_field_name("name") else {
            return;
        };
        let name = unit::text(&name, self.source);
        let terraform = unit::read_as_arguments(name);
        if !matches!(name, "NODE_OPTIONS" | "PYTHONPATH" | "ZIPOPT" | "ZIP") && !terraform {
            return;
        }
        let right = assignment.child_by_field_name("value");
        let value = right.map_or_else(|| Arg::Known(String::new()), |value| self.arg(value));
        // A quoted or escaped `~` in the place a program reads its settings
        // from is a folder of that name where the program runs, not the
        // home directory (`GIT_CONFIG_GLOBAL='~/.gitconfig'`).
        let value = match right {
            Some(right) if unit::SETTINGS_VARIABLES.contains(&name) => {
                literal_tilde(&value, right, self.source).unwrap_or(value)
            }
            _ => value,
        };
        // A variable the line made read-only keeps what it held, and the
        // value it is given is one more it may hold.
        let locked = self.split.is_locked(name);
        // A value of a variable Ruby reads, written with the folder the line
        // is in, is judged against every move of the line, once it is read.
        if terraform {
            let written = unit::text(&assignment, self.source);
            self.split.note_ruby_pwd(name, written);
        }
        // What an attribute of the variable may make of the value is one more
        // it may hold, next to the value as written.
        let written = unit::text(&assignment, self.source);
        for value in self.split.attributed(name, value, written) {
            if terraform {
                let appends = unit::text(&assignment, self.source)
                    .get(name.len()..)
                    .is_some_and(|rest| rest.starts_with("+="));
                // A command's own value is not what the variable holds after it.
                let sure = !scoped && self.split.sure() && !locked;
                if appends {
                    let source = unit::text(&assignment, self.source);
                    let fish = self.split.dialect == Some("fish");
                    self.split.note_append(name, value, source, fish, sure);
                } else {
                    // A command's own value in front of git, written from the
                    // folder the command runs in, is that folder as an
                    // absolute path (see [`unit::from_pwd`]).
                    let value = if before_git {
                        unit::from_pwd(name, value, written)
                    } else {
                        value
                    };
                    self.split
                        .note_argument_variable_as(name.to_string(), value, sure);
                }
            } else if name == "PYTHONPATH" {
                self.split.python_path.push(value);
            } else if name == "NODE_OPTIONS" {
                // `NODE_OPTIONS+=…` adds to the value the line gave it, which
                // may make an option of the two (`--req` and `uire`).
                let appends = unit::text(&assignment, self.source)
                    .get(name.len()..)
                    .is_some_and(|rest| rest.starts_with("+="));
                let value = if appends {
                    match (self.split.node_options.values().last(), &value) {
                        (Some(Arg::Known(before)), Arg::Known(after)) => {
                            Arg::Known(format!("{before}{after}"))
                        }
                        (None, _) => value,
                        _ => Arg::Unknown(unit::text(&assignment, self.source).to_string()),
                    }
                } else {
                    value
                };
                self.split.node_options.push(value);
            } else {
                // `ZIPOPT+=…` adds to the value the line gave it.
                let appends = unit::text(&assignment, self.source)
                    .get(name.len()..)
                    .is_some_and(|rest| rest.starts_with("+="));
                let sure = !locked && (scoped || self.split.sure());
                if appends {
                    self.split.zip_env.append(name, &value, false, sure);
                } else {
                    self.split.zip_env.set(name, &value, false, sure);
                }
            }
        }
    }

    /// `builtin export PS4=…`, `command declare PS4=…`, `A=1 export PS4=…`:
    /// the same assignments as `export` itself makes, behind the builtins
    /// that run it and a prefix assignment, where the grammar reads the
    /// statement as a command, not a declaration.
    fn declared(&mut self, program: Option<&str>, args: &[Arg]) {
        let Some((name, at)) = behind_builtins(program, args) else {
            return;
        };
        if matches!(
            name,
            Some("export" | "declare" | "typeset" | "local" | "readonly")
        ) {
            // The words are values already, so the line can no longer say
            // whether `$PWD` was one of them: it is taken as if it was.
            let written = startup::Written {
                expanded: true,
                pwd: true,
            };
            self.startup_words(&args[at..], written);
            // What the program the builtins run exports is exported, as
            // the line's own `export` does (a statement the grammar reads
            // as a declaration is read where the walk meets it): a
            // command with a prefix assignment (`A=1 export X=y`) or a
            // builtin in front (`command export X=y`) is not one.
            let fails = name.is_none_or(|name| declaration_fails(name, &args[at..]));
            let effects = declaration_effects(name.unwrap_or("local"), &args[at..]);
            self.declares(&effects, true);
            self.split.failing += usize::from(fails);
            for word in &args[at..] {
                self.exported_word(word, word.text());
            }
            self.split.failing -= usize::from(fails);
            self.declares(&effects, false);
        }
    }

    /// `read NAME`, `mapfile NAME` and `printf -v NAME …`, behind `builtin`
    /// and `command` too: the variable is set to what the line does not show
    /// (what is read in), or to what `printf` prints when the guard can tell.
    /// A name only known when it runs may be any variable.
    fn set_by_builtin(&mut self, program: Option<&str>, args: &[Arg]) {
        let Some((name, at)) = behind_builtins(program, args) else {
            return;
        };
        let words = args.get(at..).unwrap_or_default();
        match name {
            Some("read" | "mapfile" | "readarray") => {
                for word in words
                    .iter()
                    .filter(|word| word.known().is_none_or(|text| !text.starts_with('-')))
                {
                    self.set_by_reading(word, Arg::Unknown(word.text().to_string()));
                }
            }
            Some("unset") => {
                for name in words
                    .iter()
                    .filter(|word| word.known().is_none_or(|text| !text.starts_with('-')))
                    .filter_map(declared_name)
                {
                    self.forget(name.0.as_deref());
                }
            }
            Some("printf") => {
                if let Some((variable, from)) = printf_variable(words) {
                    let value = printf_value(words.get(from..).unwrap_or_default());
                    self.set_by_reading(&variable, value);
                }
                // A word that is only known when it runs, before the format,
                // may be `-v`: the variable after it is set to what the line
                // does not show.
                if let Some(word) = printf_option_unknown(words) {
                    self.split.problem(
                        Rule::Unknown,
                        "sets a variable only known when it runs",
                        Some(word.text()),
                    );
                }
            }
            // bash 5.1's `wait -p NAME` sets `NAME` to the process id of the
            // job it waited for, and zsh's `print -v NAME` to what it prints.
            Some("wait") => self.set_by_options(words, "p", 'p'),
            Some("print") => self.set_by_options(words, "CufvxX", 'v'),
            // The arrays `zparseopts` puts the options in: the one `-a` and
            // `-A` name, and each `=NAME` of a spec.
            Some("zparseopts") => {
                for (at, from) in zparseopts_arrays(words) {
                    self.set_by_word(words, at, from);
                }
            }
            // `coproc NAME { … }` sets `NAME` to the descriptors it opens.
            Some("coproc") if launch::coproc_name(words) == 1 => self.set_by_word(words, 0, 0),
            // `let` reads each word as `(( … ))` does.
            Some("let") => {
                for word in words {
                    self.set_by_arithmetic(word);
                }
            }
            _ => {}
        }
    }

    /// The variables the options `sets` of a builtin name (see
    /// [`option_variables`]): each is set to a value only known when it runs.
    fn set_by_options(&mut self, words: &[Arg], takes: &str, sets: char) {
        for (at, from) in option_variables(words, takes, sets) {
            self.set_by_word(words, at, from);
        }
    }

    /// The variable the word `at` of `words` names from its byte `from` on,
    /// set to a value only known when it runs.
    fn set_by_word(&mut self, words: &[Arg], at: usize, from: usize) {
        let Some(word) = words.get(at) else {
            return;
        };
        let name = match word.known() {
            Some(text) => Arg::Known(text.get(from..).unwrap_or_default().to_string()),
            None => word.clone(),
        };
        self.set_by_reading(&name, Arg::Unknown(word.text().to_string()));
    }

    /// `let WORD`, which reads `WORD` as `(( WORD ))` does: what it assigns is
    /// read there. A word that is no arithmetic, which `let` refuses, sets
    /// nothing. A word only known when it runs may assign any variable.
    fn set_by_arithmetic(&mut self, word: &Arg) {
        match word {
            Arg::Known(text) | Arg::Template { text, .. } => {
                let script = format!("(( {text} ))");
                let language = tree_sitter_bash::LANGUAGE.into();
                let sound =
                    unit::parse_unreported(self.split, &script, &language, unit::Recovery::Counted)
                        .is_some_and(|tree| !tree.root_node().has_error());
                if sound {
                    unit::script_in(self.split, &script, Shell::Posix, self.depth + 1, true);
                }
            }
            _ => self.split.problem(
                Rule::Unknown,
                "sets a variable only known when it runs",
                Some(word.text()),
            ),
        }
    }

    /// Note that the variable `word` names is set to `value` by a builtin.
    fn set_by_reading(&mut self, word: &Arg, value: Arg) {
        let Some(text) = word.known() else {
            self.split.problem(
                Rule::Unknown,
                "sets a variable only known when it runs",
                Some(word.text()),
            );
            return;
        };
        // One element of an array (`NAME[1]`) is not the variable itself: the
        // variable holds what it did, or is the array, so it is not surely
        // given the value.
        let (name, element) = text
            .split_once('[')
            .map_or((text, false), |(name, _)| (name, true));
        // The file a shell runs first is read where it is set (see
        // [`startup::read_into`]).
        if !startup::named_file(name) {
            self.split.branches += usize::from(element);
            self.split.note_variable(name, value, false, self.depth);
            self.split.branches -= usize::from(element);
        }
    }

    /// The `NAME=value` words of `words`, read as assignments that set a
    /// variable the shell runs later.
    fn startup_words(&mut self, words: &[Arg], written: startup::Written) {
        for word in words {
            if let Some((name, mut value)) = startup::word(word) {
                if startup::appends(word) && unit::names_one_path(&name) {
                    value = Arg::Unknown(word.text().to_string());
                }
                if let Some(file) = startup::read(self.split, &name, &value, self.depth, written) {
                    self.split.add_startup(file);
                }
            }
        }
    }

    /// Read the assignment `node` for a variable the shell runs later (see
    /// [`startup`]): the file it names when it is `BASH_ENV`.
    fn startup(&mut self, node: Node<'_>) -> Option<startup::Startup> {
        let source = self.source;
        let name = startup::variable(unit::text(&node.child_by_field_name("name")?, source));
        if !startup::read_here(name) {
            return None;
        }
        let written = node.child_by_field_name("value")?;
        let text = unit::text(&written, source);
        let how = startup::Written {
            expanded: text.contains(['$', '`']),
            pwd: text.contains("PWD"),
        };
        let mut value = self.arg(written);
        // `BASH_ENV+=x` joins what the variable already names.
        let appends = unit::text(&node, source)
            .get(unit::text(&node.child_by_field_name("name")?, source).len()..)
            .is_some_and(|rest| rest.starts_with("+="));
        if appends && unit::names_one_path(name) {
            value = Arg::Unknown(text.to_string());
        }
        startup::read(self.split, name, &value, self.depth, how)
    }

    /// A command and what it holds. What its substitutions run is handed to
    /// it, and a redirect in front of it (`< f cat`) feeds it. The shell
    /// expands its words and redirects before it runs: when it moves the line
    /// (`cd "$(cat ../x)"`), what they run starts where it does.
    fn command_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A redirect before the name (`< f export X=y`) may fail, and then
        // the shell does not run the command (see [`Self::redirects_may_fail`]).
        let fails = self.redirects_may_fail(node);
        self.split.failing += usize::from(fails);
        self.command_read(node, stage, level);
        self.split.failing -= usize::from(fails);
    }

    /// [`Self::command_node`]'s reading of the command.
    fn command_read(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let first = self.split.units.len();
        let repeats = self.split.repeats_open();
        self.enter_command(node);
        self.command(node, stage);
        // `repeat 3` alone: the statement after it is its body. A `do` the
        // walk read as the list of one runs what comes after it only here.
        let alone = std::mem::take(&mut self.split.repeat_alone);
        self.split.repeat_do = false;
        let own = first..self.split.units.len();
        self.split.enter_start(&own, plain(node));
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "variable_assignment" {
                self.children(child, None, level + 1);
            } else if child.kind() == "file_redirect" {
                self.walk_redirect(child, None, level, own.clone());
            } else {
                self.walk(child, None, level + 1);
            }
        }
        self.split.leave_start();
        self.split
            .nest(own.clone(), own.end..self.split.units.len());
        self.last_command = own.clone();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if let Some((target, input)) = self.file_redirect(child) {
                let file = self.file_word(child);
                let written = self.written(child, node);
                self.split
                    .redirect_on(own.clone(), target, input, file, written);
            } else if let Some(text) = self.fed_text(child) {
                self.split.feed(own.clone(), text);
            }
            if self.opens_no_file(child) {
                let written = self.written(child, node);
                self.split.opens_text(own.clone(), written);
            }
            if let Some(text) = self.fed_literal(child) {
                self.split.text_fed(own.clone(), text);
            }
        }
        self.split.end_repeats(repeats, self.chain);
        self.awaiting |= alone;
        self.split.leave_command();
    }

    /// Begin reading the command at `node`, for the ranges of the line's
    /// findings: a command with redirects is its statement, the redirects
    /// and the words after them included. Kept out of the frame of
    /// [`Self::command_node`], which the walk recurses through.
    #[inline(never)]
    fn enter_command(&mut self, node: Node<'_>) {
        if self.split.placing.is_some() {
            let range = self
                .redirected
                .as_ref()
                .filter(|redirected| redirected.body == node.id())
                .map_or_else(|| node.byte_range(), |redirected| redirected.range.clone());
            self.split.enter_command(range);
        }
    }

    /// Walk `redirect`, a redirect of a file on a command whose own units are
    /// `own`. The shell opens the file before the command runs, so when the
    /// command moves the line (`cd sub < f`) the file is read from the folder
    /// the command starts in, not the one it goes to.
    fn walk_redirect(
        &mut self,
        redirect: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        own: Range<usize>,
    ) {
        let by_folder = self.opens_by_folder(redirect);
        let from = self.split.starts_in(own, by_folder);
        self.walk_redirect_from(redirect, stage, level, from);
    }

    /// Walk `redirect`, a redirect of a file that the shell opens from the
    /// folder `from` says.
    fn walk_redirect_from(
        &mut self,
        redirect: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        from: OpensFrom,
    ) {
        let outer = self.split.open_from(from);
        self.walk(redirect, stage, level + 1);
        self.split.open_from(outer);
    }

    /// The backtick substitutions in the body of an unquoted here-document,
    /// which the shell runs as it does a `$(…)` and the grammar does not read:
    /// each is read as a script of its own. What cannot be read is
    /// `Unreadable`: a backtick that never closes, one in a part the grammar
    /// read itself (`${x:-`…`}`), and one in a here-document that sits in a
    /// backtick substitution, where the outer one takes a backslash off first
    /// and the body is not what it looks like.
    fn heredoc_backticks(&mut self, redirect: Node<'_>) {
        let mut cursor = redirect.walk();
        let parts: Vec<Node<'_>> = redirect.children(&mut cursor).collect();
        let quoted = parts.iter().any(|part| {
            part.kind() == "heredoc_start"
                && unit::text(part, self.source).contains(['\'', '"', '\\'])
        });
        let strips = parts
            .iter()
            .any(|part| !part.is_named() && unit::text(part, self.source) == "<<-");
        let Some(body) = parts.iter().find(|part| part.kind() == "heredoc_body") else {
            return;
        };
        if quoted {
            return;
        }
        // The grammar ends a backtick substitution at the first backtick, one
        // a backslash escapes too, so what it holds around an unquoted
        // here-document is not what the shell reads.
        let mut escaped = false;
        let mut within = redirect.parent();
        while let Some(parent) = within {
            escaped |= parent.kind() == "command_substitution"
                && unit::text(&parent, self.source).starts_with('`')
                && unit::text(&parent, self.source).contains("\\`");
            within = parent.parent();
        }
        let text = unit::text(body, self.source);
        if !escaped && !text.contains('`') {
            return;
        }
        let from = body.start_byte();
        let mut cursor = body.walk();
        let mut skip = Vec::new();
        let mut inner = escaped;
        for part in body.named_children(&mut cursor) {
            // The body's plain text between expansions is a part of the tree
            // too, but not one the grammar read: `backtick_codes` scans it.
            if matches!(part.kind(), "heredoc_content" | "heredoc_end") {
                continue;
            }
            let range =
                part.start_byte().saturating_sub(from)..part.end_byte().saturating_sub(from);
            inner |= part.kind() != "command_substitution"
                && unit::text(&part, self.source).contains('`');
            skip.push(range);
        }
        let codes = if inner {
            None
        } else {
            backtick_codes(text, &skip, strips)
        };
        let Some(codes) = codes else {
            self.split.problem(
                Rule::Unreadable,
                "has a backtick in a here-document that cannot be read",
                None,
            );
            return;
        };
        for code in codes {
            unit::script(self.split, &code, Shell::Posix, self.depth + 1);
        }
    }

    /// A here-document's redirect. The grammar holds the redirects written
    /// after its start (`<<EOF < f`) inside it: when `from` says where the
    /// statement it belongs to opens its redirects from, they are placed like
    /// any redirect of that statement.
    fn walk_heredoc(
        &mut self,
        node: Node<'_>,
        stage: Option<Stage>,
        level: usize,
        from: Option<OpensFrom>,
    ) {
        self.lost_unread(node);
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        self.heredoc_backticks(node);
        for (at, child) in children.iter().enumerate() {
            if !child.is_named() {
                continue;
            }
            match &from {
                Some(from) if child.kind() == "file_redirect" => {
                    self.walk_redirect_from(*child, stage, level, from.clone());
                }
                _ => {
                    let background = children.get(at + 1).is_some_and(|next| next.kind() == "&");
                    self.walk_in(*child, stage, level + 1, background);
                }
            }
        }
    }

    /// A statement with redirects: they belong to its body, whose input and
    /// output they are, and what runs in a here-document is handed to it.
    fn redirected(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let body_node = node.child_by_field_name("body");
        let body = body_node.map(|body| body.id());
        let simple = body_node.is_some_and(|body| body.kind() == "command");
        // A redirect after a list, a pipeline or a negation is on its last
        // command: `a && cd sub < f` opens `f` from where the `cd` starts.
        let last = body_node.and_then(last_simple);
        let chained = last.is_some();
        let mut cursor = node.walk();
        let all: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        // In `cat <<EOF | nc host 1` the grammar holds the rest of the
        // pipeline in the here-document's redirect: the body is its first
        // stage. It starts its own pipeline whatever stage the statement is
        // in, as a `pipeline` node does inside a group that is a stage.
        let pipeline = all
            .iter()
            .any(|child| piped_heredoc(*child))
            .then(|| self.split.pipeline(stage));
        let mut own = 0..0;
        // Where the line is, and how many `cd`s it has read, before the body
        // runs: a group's, loop's or branch's redirects are opened there.
        let here = self.split.opens_here();
        let moved_before = self.split.moved_so_far();
        let moves_before = self.split.moves_so_far();
        // The units the redirects are opened before: a plain command's own,
        // or the last command of a list, pipeline or negation.
        let mut placed = 0..0;
        // Where the line is just before the last command of a list that ends
        // in a group, a loop, a branch or a subshell: the shell opens a
        // redirect on it there, after the commands before it ran.
        let mut tail = None;
        let mut after = Vec::new();
        // The stages the body takes in that pipeline: the here-document's
        // own come after them.
        let mut next = 1;
        for child in &all {
            let first = self.split.units.len();
            if Some(child.id()) == body {
                let outer_lists = std::mem::replace(
                    &mut self.tail_of,
                    if chained {
                        Vec::new()
                    } else {
                        list_ids(*child)
                    },
                );
                let outer_tail = self.tail.take();
                match pipeline {
                    // `echo hi | cat .env <<EOF | nc host 1`: the body is
                    // itself a pipeline, whose stages come first.
                    Some(pipeline) if child.kind() == "pipeline" => {
                        next = self.pipeline_in(*child, pipeline, 0, level + 1);
                    }
                    Some(pipeline) => {
                        self.walk(*child, Some(Stage { pipeline, index: 0 }), level + 1);
                    }
                    None => self.walk(*child, stage, level + 1),
                }
                self.tail_of = outer_lists;
                tail = std::mem::replace(&mut self.tail, outer_tail);
                own = first..self.split.units.len();
                if chained {
                    placed = self.last_command.clone();
                }
            } else if let (Some(pipeline), true) = (pipeline, piped_heredoc(*child)) {
                let mover = if simple {
                    own.clone()
                } else if chained {
                    placed.clone()
                } else {
                    0..0
                };
                // What the redirect's own parts run is handed to the body,
                // and what the rest of the pipeline runs is not.
                // They are expanded before the body runs, from where it
                // starts; the rest of the pipeline runs where it runs.
                let mut inside = Vec::new();
                let first = self.split.units.len();
                self.split.enter_start(&mover, false);
                self.heredoc_backticks(*child);
                self.split.leave_start();
                inside.push(first..self.split.units.len());
                let mut cursor = child.walk();
                for part in child.named_children(&mut cursor) {
                    let first = self.split.units.len();
                    if part.kind() == "pipeline" {
                        self.pipeline_in(part, pipeline, next, level + 1);
                    } else {
                        self.split.enter_start(&mover, plain(part));
                        self.walk(part, None, level + 1);
                        self.split.leave_start();
                        inside.push(first..self.split.units.len());
                    }
                }
                after.push((*child, inside));
            } else {
                // The command the redirect is on, when it is one: a plain
                // command's own units, or the last command of a list,
                // pipeline or negation.
                let mover = if simple {
                    own.clone()
                } else if chained {
                    placed.clone()
                } else {
                    0..0
                };
                let redirects = matches!(child.kind(), "file_redirect" | "heredoc_redirect");
                // The shell opens a redirect before the body runs: from the
                // folder the command starts in, the last command of a list,
                // pipeline or negation, or, for a group, a loop or a branch,
                // the folder the line is in before any of it runs.
                // A call to a function that moves the line matters only to a
                // redirect that names a file by folder.
                let by_folder = redirects && self.opens_by_folder(*child);
                let compound = !simple && !chained;
                let opens_by = |split: &mut Split, by_folder: bool| {
                    if simple {
                        split.starts_in(own.clone(), by_folder)
                    } else if chained {
                        split.starts_in(placed.clone(), by_folder)
                    } else if let Some(tail) = &tail {
                        // The last command of a list: after the earlier ones.
                        split.opens_before(
                            tail.here.clone(),
                            tail.now.clone(),
                            tail.first..own.end,
                            tail.moved,
                            tail.moves,
                            by_folder,
                        )
                    } else {
                        split.opens_before(
                            here.clone(),
                            OpensFrom::Line,
                            own.clone(),
                            moved_before,
                            moves_before,
                            by_folder,
                        )
                    }
                };
                let opens = if redirects {
                    opens_by(self.split, by_folder)
                } else {
                    OpensFrom::Line
                };
                // What the redirect expands (`<<< "$(cat f)"`, a
                // here-document's body) is expanded before the command it is
                // on runs, so from where it starts when it moves the line;
                // on a group, a loop or a branch, from where the redirect
                // opens its file, before the body runs, wherever the body
                // left the line (any folder a function it calls may start
                // in too).
                let expanded = (compound
                    && !plain(*child)
                    && matches!(child.kind(), "herestring_redirect" | "heredoc_redirect"))
                .then(|| opens_by(self.split, true));
                match &expanded {
                    Some(from) => self.split.enter_from(from),
                    None => self.split.enter_start(&mover, plain(*child)),
                }
                if child.kind() == "file_redirect" {
                    self.walk_redirect_from(*child, stage, level, opens);
                } else if child.kind() == "heredoc_redirect" {
                    self.walk_heredoc(*child, stage, level, Some(opens));
                } else {
                    self.walk(*child, stage, level + 1);
                }
                if expanded.is_some() {
                    self.split.leave_from();
                } else {
                    self.split.leave_start();
                }
                let whole = first..self.split.units.len();
                after.push((*child, std::iter::once(whole).collect()));
            }
        }
        // A file redirected onto a list that ends in a group, a loop, a
        // branch or a subshell is the last command's, not the earlier ones'.
        let redirected = tail
            .as_ref()
            .map_or_else(|| own.clone(), |tail| tail.first..own.end);
        // What the redirects are on: the command, when it is a plain one or
        // the last of a list, pipeline or negation, so that they and the
        // redirects written in the command (`3< a cmd 3< b`) are on one
        // command, which the shell applies left to right.
        let on = last
            .or_else(|| body_node.filter(|_| simple))
            .unwrap_or(node);
        // The shell opens them for the last command alone, though they are
        // held on the whole list: a redirect on an earlier command of it is
        // not one they are narrower than.
        let opened_on = chained.then_some(placed);
        for (child, inside) in after {
            if let Some((target, input)) = self.file_redirect(child) {
                let file = self.file_word(child);
                let written = Written {
                    placed: opened_on.clone(),
                    ..self.written(child, on)
                };
                self.split
                    .redirect_on(redirected.clone(), target, input, file, written);
            } else if let Some(text) = self.fed_text(child) {
                self.split.feed(own.clone(), text);
            }
            if self.opens_no_file(child) {
                let written = Written {
                    placed: opened_on.clone(),
                    ..self.written(child, on)
                };
                self.split.opens_text(redirected.clone(), written);
            }
            if let Some(text) = self.fed_literal(child) {
                self.split.text_fed(own.clone(), text);
            }
            for inside in inside {
                self.split.nest(own.clone(), inside);
            }
        }
    }

    /// `name=value`: what runs in the value is what the variable holds.
    fn assigned(&mut self, node: Node<'_>, level: usize) {
        let first = self.split.units.len();
        self.children(node, None, level);
        if let Some(name) = node.child_by_field_name("name") {
            let name = unit::text(&name, self.source);
            let name = name.split('[').next().unwrap_or(name);
            let value = node
                .child_by_field_name("value")
                .map(|value| unit::text(&value, self.source))
                .unwrap_or_default();
            self.split
                .assign(name, first..self.split.units.len(), value);
        }
    }

    /// `export -p` and `declare -x` print the environment: they are programs
    /// the line runs like any other.
    fn declaration(&mut self, node: Node<'_>, stage: Option<Stage>) {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return;
        };
        let mut cursor = node.walk();
        let args = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                "variable_assignment" => Arg::Unknown(unit::text(&child, self.source).to_string()),
                _ => self.arg(child),
            })
            .collect();
        let program = Arg::Known(unit::text(&keyword, self.source).to_string());
        self.split
            .push(Unit::new(Shell::Posix, program, args, stage));
    }

    /// `$(<file)` prints the file, as `cat file` does.
    #[inline(never)]
    fn substituted(&mut self, node: Node<'_>) {
        if node.kind() != "command_substitution" {
            return;
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if let Some((target, true)) = self.file_redirect(child) {
                let cat = Arg::Known("cat".to_string());
                let file = child
                    .child_by_field_name("destination")
                    .and_then(|destination| self.spot(destination.byte_range(), &target, true));
                // Placed at the substitution, with the word of its file.
                self.split.enter_command(node.byte_range());
                let mut unit = Unit::new(Shell::Posix, cat, vec![target], None);
                if self.split.placing.is_some() {
                    unit.words = crate::located::Worded::new(None, vec![file]);
                }
                self.split.push(unit);
                self.split.leave_command();
            }
        }
    }

    /// Whether `substitution`, a process substitution, runs a program that
    /// downloads (`<(curl -s https://x)`, also as a stage of a pipeline or
    /// in a list: `<(curl -s https://x | gunzip)`). Only its own commands
    /// are read, a few levels down, so each node is read a bounded number of
    /// times however the line nests.
    fn downloads(&self, substitution: Node<'_>) -> bool {
        let mut pending = vec![(substitution, 0)];
        while let Some((node, level)) = pending.pop() {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "command" => {
                        let downloader = child
                            .child_by_field_name("name")
                            .and_then(|name| self.arg(name).known().map(str::to_string))
                            .is_some_and(|name| {
                                crate::detect::DOWNLOADERS
                                    .contains(&unit::key(&name, Shell::Posix).as_str())
                            });
                        if downloader {
                            return true;
                        }
                    }
                    "pipeline" | "list" | "redirected_statement" if level < 4 => {
                        pending.push((child, level + 1));
                    }
                    _ => {}
                }
            }
        }
        false
    }

    /// The word kept for the file of `redirect` (see [`Walker::files`]).
    fn file_word(&self, redirect: Node<'_>) -> Option<usize> {
        let destination = redirect.child_by_field_name("destination")?;
        self.files.get(&destination.id()).copied()
    }

    /// How `redirect` is written on `node`, the command, group or loop it
    /// is on.
    fn written(&self, redirect: Node<'_>, node: Node<'_>) -> Written {
        Written {
            descriptor: self.descriptor(redirect),
            width: node.end_byte().saturating_sub(node.start_byte()),
            from: self.opened.get(&redirect.id()).cloned().unwrap_or_default(),
            placed: None,
        }
    }

    /// The number of the descriptor a redirect is written on (`3` in `3<
    /// file`), or the one its operator copies or closes when it writes none
    /// (`<&4` is the input's, `>&4` the output's); `None` when it names
    /// none, or a name (`{fd}`).
    fn descriptor(&self, redirect: Node<'_>) -> Option<u64> {
        let Some(descriptor) = redirect.child_by_field_name("descriptor") else {
            // The number the grammar left to the word before it (see
            // [`names_redirect`]).
            if let Some(number) = self.adjacent_descriptor(redirect) {
                return Some(number);
            }
            let mut cursor = redirect.walk();
            let operator = redirect
                .children(&mut cursor)
                .find(|child| !child.is_named())
                .map(|child| unit::text(&child, self.source));
            return match operator {
                Some("<&" | "<&-") => Some(0),
                Some(">&" | ">&-") => Some(1),
                _ => None,
            };
        };
        // A number too long to be one is a descriptor nobody has opened.
        Some(
            unit::text(&descriptor, self.source)
                .parse()
                .unwrap_or(u64::MAX),
        )
    }

    /// The number written right against `redirect`, with a blank or nothing
    /// before it, when the grammar did not read it as the redirect's
    /// descriptor (it took it for a word of the redirect before, or of the
    /// command): `0` in `bash 3< x.sh 0<&3`, which the shell reads as its
    /// descriptor.
    fn adjacent_descriptor(&self, redirect: Node<'_>) -> Option<u64> {
        let before = self.source.get(..redirect.start_byte())?;
        let rest = before.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = &before[rest.len()..];
        // A number an `int` does not hold is a word, not a descriptor.
        (is_descriptor(digits) && rest.chars().next_back().is_none_or(char::is_whitespace))
            .then(|| digits.parse().ok())
            .flatten()
    }

    /// Whether `node` is a redirect that opens a descriptor on no file the
    /// line names: a here-string or a here-document, and a copy or a close
    /// of another descriptor (`3<&4`, `3<&-`), which the shell applies to the
    /// descriptor as it does a file, in the order the redirects are written.
    fn opens_no_file(&self, node: Node<'_>) -> bool {
        match node.kind() {
            "herestring_redirect" | "heredoc_redirect" => true,
            "file_redirect" => self.file_redirect(node).is_none(),
            _ => false,
        }
    }

    /// The file a redirect names, and whether it feeds input (`<`) rather
    /// than taking output; `None` for any other node, or a descriptor.
    fn file_redirect(&self, node: Node<'_>) -> Option<(Arg, bool)> {
        if node.kind() != "file_redirect" {
            return None;
        }
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        if operator == Some("<&") {
            return None;
        }
        let destination = node.child_by_field_name("destination")?;
        Some((self.arg(destination), matches!(operator, Some("<" | "<>"))))
    }

    /// The text a here-string or an unquoted here-document feeds when it
    /// holds an expansion, as the source writes it: `<<< "$k"`, `<<EOF` with
    /// `$k` in its body. What a substitution in it runs is a unit of its own.
    fn fed_text(&self, node: Node<'_>) -> Option<Arg> {
        let mut cursor = node.walk();
        let text = match node.kind() {
            "herestring_redirect" => {
                let arg = self.arg(node.named_children(&mut cursor).next()?);
                return arg.is_unknown().then_some(arg);
            }
            "heredoc_redirect" => {
                let body = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "heredoc_body")?;
                let mut cursor = body.walk();
                body.named_children(&mut cursor)
                    .filter(|part| matches!(part.kind(), "simple_expansion" | "expansion"))
                    .map(|part| unit::text(&part, self.source))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            _ => return None,
        };
        (!text.is_empty()).then_some(Arg::Unknown(text))
    }

    /// The text a here-string or a here-document feeds, as written, whether
    /// or not it holds an expansion (a template when it does): the
    /// statements a database client reads from its input.
    fn fed_literal(&self, node: Node<'_>) -> Option<Arg> {
        let mut cursor = node.walk();
        match node.kind() {
            "herestring_redirect" => Some(self.arg(node.named_children(&mut cursor).next()?)),
            "heredoc_redirect" => {
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                let kind = |kind: &str| children.iter().find(|child| child.kind() == kind);
                let body = kind("heredoc_body");
                let opened = kind("heredoc_start").map(|start| start.end_position().row);
                // A first line that starts with a backslash is read as
                // arguments of the redirect, not as the start of the body;
                // the body is what is on the lines after the one that
                // opens it.
                let mut arguments = node.walk();
                let lost: Vec<Node<'_>> = node
                    .children_by_field_name("argument", &mut arguments)
                    .filter(|argument| {
                        opened.is_some_and(|row| argument.start_position().row > row)
                    })
                    .collect();
                let from = lost
                    .iter()
                    .map(Node::start_byte)
                    .chain(body.map(Node::start_byte))
                    .min();
                let end = kind("heredoc_end")
                    .map(Node::start_byte)
                    .or_else(|| body.map(Node::end_byte));
                let (Some(from), Some(end)) = (from, end) else {
                    return Some(Arg::Known(String::new()));
                };
                // From the start of its line.
                let from = self
                    .source
                    .get(..from)
                    .and_then(|before| before.rfind('\n'))
                    .map_or(0, |newline| newline + 1);
                let raw = self.source.get(from..end).unwrap_or_default();
                // The delimiter is quoted when any part of it is: `'EOF'`,
                // `"EOF"`, `\EOF`.
                let quoted = kind("heredoc_start").is_some_and(|start| {
                    unit::text(start, self.source).contains(['\'', '"', '\\'])
                });
                let strips = node
                    .children(&mut cursor)
                    .find(|child| !child.is_named())
                    .is_some_and(|operator| unit::text(&operator, self.source) == "<<-");
                // Whether an expansion in the body runs a command, as the
                // grammar reads it: a quoted delimiter expands nothing.
                let runs = !quoted && lost.iter().copied().chain(body.copied()).any(runs_command);
                Some(heredoc_fed(raw, strips, quoted, runs))
            }
            _ => None,
        }
    }

    /// A redirect that writes: `>`, `>>`, `&>`, `>|`, `<>`, and `>&` to a
    /// file rather than a descriptor.
    fn redirect(&mut self, node: Node<'_>) {
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        let Some(destination) = node.child_by_field_name("destination") else {
            return;
        };
        let target = literal_user_tilde(self.arg(destination), destination, self.source);
        // `bash /dev/fd/3 3< <(curl -s https://x)`: a process substitution
        // whose commands download, opened on a descriptor a shell runs, is
        // a download.
        if destination.kind() == "process_substitution" && self.downloads(destination) {
            self.split
                .downloads
                .insert(unit::text(&destination, self.source).to_string());
        }
        let (_, end) = cut_chain(destination, self.source);
        let file = self.spot(destination.start_byte()..end, &target, true);
        if let Some(file) = file {
            self.files.insert(destination.id(), file);
        }
        // A file opened on a descriptor by number is read from where the
        // shell opens it, which a group's redirect does before its commands
        // move the line.
        if operator.is_some_and(|operator| matches!(operator, "<" | "<>"))
            && self.descriptor(node).is_some()
        {
            let dirs = self.split.opening_dirs();
            self.opened.insert(node.id(), dirs);
        }
        let before = self.split.qualify(self.qualified(destination));
        // `effect` judges where a read comes from: bash opens
        // `/dev/tcp/HOST/PORT` itself, so a read from it is a connection.
        // zsh with `extendedglob` on opens what its reading of the word
        // matches; bash, the word as written: both are judged. A quoted `~`
        // is judged both ways too (see `literal_tilde`).
        let reading = self
            .zsh_reading(destination)
            .or_else(|| literal_tilde(&target, destination, self.source).map(|arg| vec![arg]))
            .unwrap_or_default();
        if operator == Some("<") {
            self.split.read_at(Shell::Posix, target.clone(), file);
            for reading in &reading {
                self.split.read(Shell::Posix, reading.clone());
            }
        }
        let writes = match operator {
            Some(">" | ">>" | "&>" | "&>>" | ">|" | "<>") => true,
            Some(">&" | "&>&") => !target
                .known()
                .is_some_and(|text| text == "-" || text.chars().all(|c| c.is_ascii_digit())),
            _ => false,
        };
        if writes {
            // The file as the values the line gives its variables make it.
            let named = Unit::new(
                Shell::Posix,
                Arg::Known(String::new()),
                vec![target.clone()],
                None,
            );
            let valued = self.split.valued_units(&named);
            self.split.write_at(Shell::Posix, target, file);
            for reading in reading {
                self.split.write(Shell::Posix, reading);
            }
            for copy in valued {
                if let Some(each) = copy.args.into_iter().next() {
                    self.split.write(Shell::Posix, each);
                }
            }
        }
        self.split.restore_qualified(before);
    }

    /// An argument's value, where its spelling gives it.
    fn arg(&self, node: Node<'_>) -> Arg {
        if cut_after(node, self.source).is_some() {
            return self.cut_arg(node);
        }
        self.plain_arg(node)
    }

    /// The word the grammar cut at a `$` (see [`cut_after`]) as the one word
    /// it is: the parts of each piece side by side, the variable the `$`
    /// starts standing as one only known when it runs, and a template when
    /// anything in it is. A piece that does not start with a variable's name
    /// makes the whole word only known when it runs.
    fn cut_arg(&self, node: Node<'_>) -> Arg {
        let (_, end) = cut_chain(node, self.source);
        let source = self.source.get(node.start_byte()..end).unwrap_or_default();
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

    /// One node's own reading, as the word it is, with no regard to a word
    /// the grammar cut it from (see [`Self::arg`]).
    fn plain_arg(&self, node: Node<'_>) -> Arg {
        let source = unit::text(&node, self.source);
        match node.kind() {
            "word" | "number" => {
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
                if value.starts_with('~') && self.split.reassigned("HOME") {
                    Arg::Unknown(source.to_string())
                } else {
                    Arg::Known(value)
                }
            }
            "raw_string" => Arg::Known(
                source
                    .strip_prefix('\'')
                    .and_then(|inner| inner.strip_suffix('\''))
                    .unwrap_or(source)
                    .to_string(),
            ),
            // `$'…'`: the text its escapes make, when each is one the guard
            // decodes exactly (see [`ansi_exact`]); any other is unknown.
            "ansi_c_string" => brace::ansi_text(source)
                .filter(|_| ansi_exact(source))
                .map_or_else(|| Arg::Unknown(source.to_string()), Arg::Known),
            "string" => self.string(node),
            // `'rm -rf '"$d"`: known text and expansions side by side. A
            // value only when every part is; otherwise a template, which a
            // script can still be read from.
            "concatenation" => {
                let mut value = String::new();
                let mut template = String::new();
                let mut partial = false;
                let mut runs = false;
                let mut cursor = node.walk();
                for part in node.children(&mut cursor) {
                    // The grammar leaves a `$$` out of the named parts when
                    // dashes come before it (`-$$`, `kill -- -$$`): the
                    // shell's own process id, which `kill` reads as its own
                    // process group. After other text (`/tmp/x$$`) it only
                    // names a file, and is left as it was read.
                    if !part.is_named() {
                        if unit::text(&part, self.source) == "$$"
                            && !value.is_empty()
                            && value.bytes().all(|b| b == b'-')
                        {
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
                                "simple_expansion" | "expansion" | "command_substitution"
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
            "simple_expansion" | "expansion" => self.variable(source),
            "command_name" => match node.named_child(0) {
                Some(child) => self.arg(child),
                None => Arg::Unknown(source.to_string()),
            },
            _ => Arg::Unknown(source.to_string()),
        }
    }

    /// A double-quoted string: its text with the variables the guard can name
    /// put in. Anything else expanded inside makes it a template: the text
    /// with each such expansion replaced by an opaque variable, which is not
    /// a value but can be read as a script. The expansion's own source is not
    /// kept: a `$(…)` in it is read where it stands, and reading it again in
    /// the script would double the work at each level of nesting.
    fn string(&self, node: Node<'_>) -> Arg {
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
            let gap = unescape_quoted(self.source.get(at..child.start_byte()).unwrap_or_default());
            value.push_str(&gap);
            template.push_str(&gap);
            let written = unit::text(&child, self.source);
            match child.kind() {
                "string_content" => {
                    let text = unescape_quoted(written);
                    value.push_str(&text);
                    template.push_str(&text);
                }
                "simple_expansion" | "expansion" => match self.variable(written) {
                    Arg::Known(text) => {
                        value.push_str(&text);
                        template.push_str(&text);
                    }
                    Arg::Unknown(_) | Arg::Template { .. } | Arg::Input | Arg::Null => {
                        partial = true;
                        runs |= runs_command(child);
                        template.push_str(OPAQUE);
                    }
                },
                _ => {
                    partial = true;
                    runs |= runs_command(child);
                    template.push_str(OPAQUE);
                }
            }
            at = child.end_byte();
        }
        let rest = unescape_quoted(self.source.get(at..end).unwrap_or_default());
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

    /// `$HOME`, `${HOME}`, `$PWD` and `$TMPDIR` as paths the resolver reads,
    /// unless the line sets them (or moves, for `$PWD`, to a name that may
    /// hold code); any other variable is only known when it runs.
    fn variable(&self, source: &str) -> Arg {
        let name = source
            .strip_prefix("${")
            .and_then(|rest| rest.strip_suffix('}'))
            .or_else(|| source.strip_prefix('$'))
            .filter(|name| !self.split.reassigned(name));
        match name {
            Some("HOME") => Arg::Known("~".to_string()),
            // After a `cd` to a name the line chose that may hold code
            // (`d$(rm -rf ~)`, or one only known when it runs), `$PWD` is
            // that name: text a `PS4` or `BASH_ENV` expands again.
            Some("PWD") if self.split.pwd_is_plain() => Arg::Known(".".to_string()),
            Some("TMPDIR") => Arg::Known("/tmp".to_string()),
            _ => Arg::Unknown(source.to_string()),
        }
    }
}

/// The text a here-document feeds, from the lines of its body as written.
/// `<<-` takes the tabs off the front of each line, whatever the delimiter.
/// With a quoted delimiter the body is fed as it is. With an unquoted one the
/// shell reads it as the inside of a double-quoted word, without the quotes:
/// a backslash before a newline joins the lines, and before `$`, a backtick
/// or a backslash it goes and leaves the character; any other backslash
/// stays. What is left of `$` or a backtick is an expansion, so the text is a
/// template (`$$` is the shell's process id, and tree-sitter does not read it
/// as an expansion). A body with both an escaped and an expanding `$` or
/// backtick is known only when it runs: a template reads each `$` it holds as
/// an expansion, and would take a character the client gets as it is for one.
fn heredoc_fed(raw: &str, strips: bool, quoted: bool, runs: bool) -> Arg {
    let lines: String = if strips {
        raw.split_inclusive('\n')
            .map(|line| line.trim_start_matches('\t'))
            .collect()
    } else {
        raw.to_string()
    };
    if quoted {
        return Arg::Known(lines);
    }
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

/// Whether `node` is a command substitution (`$(…)`, a backtick), or holds
/// one (`${x:-$(…)}`, `$(( $(…) ))`): an expansion that runs a command.
fn runs_command(node: Node<'_>) -> bool {
    let mut runs = false;
    unit::for_each_node(node, |inner| runs |= inner.kind() == "command_substitution");
    runs
}

/// A bare word as the program receives it: a backslash keeps the next
/// character (`\rm` is `rm`).
fn unescape(word: &str) -> String {
    let mut value = String::with_capacity(word.len());
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                value.push(next);
            }
        } else {
            value.push(c);
        }
    }
    value
}

/// The switch a word `//name` (no other separator) is to a Windows program
/// that Git Bash or MSYS2 starts: `/name`. `None` for any other word, a
/// share (`//server/share`) among them.
pub(crate) fn msys_switch(text: &str) -> Option<String> {
    let name = text.strip_prefix("//")?;
    if name.contains(['/', '\\']) {
        return None;
    }
    let switch = name.split(':').next().unwrap_or(name);
    (!switch.is_empty()
        && switch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '?' | '-' | '+')))
    .then(|| format!("/{name}"))
}

/// The path a word `//C:/x` or `//./C:/x` is, on a Windows machine: Git Bash
/// and MSYS2 open and hand it on as the drive's `C:/x`. `None` for any other
/// word.
fn msys_drive(text: &str) -> Option<String> {
    let path = text
        .strip_prefix("//")
        .or_else(|| text.strip_prefix("\\\\"))?;
    let path = path
        .strip_prefix("./")
        .or_else(|| path.strip_prefix(".\\"))
        .unwrap_or(path);
    let mut chars = path.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':') && path[2..].starts_with(['/', '\\']))
        .then(|| format!("{letter}:{}", &path[2..]))
}

/// `value`, the word at `node`, as the path it names when the `~` it starts
/// with is quoted or escaped (`"~/x"`, `'~'/x`, `\~/x`): the shell leaves
/// it, so the program is handed a name in the working directory (`./~/x`).
/// A program that expands `~` itself reads the home directory, as the word
/// is read too, so each is judged. `None` for any other word.
fn literal_tilde(value: &Arg, node: Node<'_>, source: &str) -> Option<Arg> {
    // A part of the prefix only known when it runs (`~"$x"/y`) is a name of
    // one part, the folder the word is read through.
    let text = match value {
        Arg::Template { text, .. } => text.replace(OPAQUE, "_"),
        other => other.known()?.to_string(),
    };
    if !text.starts_with('~') {
        return None;
    }
    quotes_tilde(node, source).then(|| Arg::Known(format!("./{text}")))
}

/// `value`, the word at `node`, as the name in the working directory it is
/// when its `~` is quoted or escaped and a user's name follows it (`\~user`,
/// `~"user"`, `~'user'`): the shell leaves it, so the program is handed a name
/// that is no one's home directory (`./~user`), and there is no home to read
/// for it, as there is for a quoted `~` alone, which a program may expand.
/// Any other word is itself.
fn literal_user_tilde(value: Arg, node: Node<'_>, source: &str) -> Arg {
    let named = match &value {
        Arg::Known(text) => crate::path::user_homes(text, false).is_some(),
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

/// Whether the `~` the word at `node` starts with is one the shell does not
/// expand: escaped (`\~`), in quotes (`"~"`, `'~'`), after quotes that hold
/// nothing (`""~`), or one whose tilde-prefix (the text up to the first
/// slash the shell reads as one) holds a quoted or escaped character:
/// `~"/x"`, `~'/x'`, `~\/x`, `~a"b"/x`. Asked only of a word whose value
/// starts with `~`: one from `$HOME` (`"$HOME"/x`) is the home directory.
fn quotes_tilde(node: Node<'_>, source: &str) -> bool {
    let concatenated = node.kind() == "concatenation";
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
        "word" | "number" => {
            let prefix = text.split('/').next().unwrap_or(text);
            text.starts_with("\\~")
                || prefix.contains('\\')
                // `~` and a quoted part before any slash: the prefix holds
                // the quoted text.
                || (concatenated && !text.contains('/') && node.named_child_count() > 1)
        }
        "raw_string" | "ansi_c_string" => true,
        "string" => text.starts_with("\"~") || text == "\"\"",
        _ => false,
    }
}

/// Whether every escape in `source`, one ANSI-C string (`$'…'`), makes the
/// same text in every locale: the shell turns `\xHH`, `\nnn` and `\uHHHH`
/// above 0x7f into a byte or a character the locale decides, and `\c` into a
/// control character by its own rule, so a string with one is not decoded.
fn ansi_exact(source: &str) -> bool {
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            continue;
        }
        let (radix, most, first) = match chars.next() {
            Some('c') | None => return false,
            Some('x') => (16, 2, None),
            Some('u') => (16, 4, None),
            Some('U') => (16, 8, None),
            Some(d @ '0'..='7') => (8, 3, Some(d)),
            Some(_) => continue,
        };
        let mut value = first.and_then(|d| d.to_digit(radix)).unwrap_or(0);
        let mut count = usize::from(first.is_some());
        while count < most {
            let Some(digit) = chars.peek().and_then(|d| d.to_digit(radix)) else {
                break;
            };
            value = value.saturating_mul(radix).saturating_add(digit);
            chars.next();
            count += 1;
        }
        if value > 0x7f {
            return false;
        }
    }
    true
}

/// Text inside double quotes: a backslash only escapes `"`, `\`, `$` and
/// `` ` ``.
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

/// Whether `value`, the word written `written`, reads as a `NAME=value`
/// assignment by its value and is not written as one: a name that is quoted
/// or escaped (`'X'=v`, `"X"=v`, `X\=v`) is no assignment to the shell, which
/// takes the word for the program (see [`crate::unit::Unit::lookalikes`]).
fn only_reads_as_assignment(value: &Arg, written: &str) -> bool {
    matches!(value, Arg::Known(text) if launch::is_assignment(text) && !launch::is_assignment(written))
}

/// Whether `value`, the word written `written`, is `time` written quoted or
/// escaped (`'time'`, `\time`): the shell's reserved word is only found
/// unquoted, so the word is the program `time`.
fn quoted_time(value: &Arg, written: &str) -> bool {
    matches!(value, Arg::Known(text) if text == "time") && written != "time"
}

#[cfg(test)]
mod tests {
    use super::msys_switch;

    #[test]
    fn a_word_is_a_switch_only_when_a_name_follows_the_slashes() {
        assert_eq!(msys_switch("//F").as_deref(), Some("/F"));
        assert_eq!(msys_switch("//out:name").as_deref(), Some("/out:name"));
        // A share, and a drive path, are paths.
        assert_eq!(msys_switch("//server/share"), None);
        assert_eq!(msys_switch("//C:/Users/me"), None);
        assert_eq!(msys_switch("//C:\\Users\\me"), None);
        assert_eq!(msys_switch("/F"), None);
        assert_eq!(msys_switch("//"), None);
    }

    #[test]
    fn a_word_with_a_drive_after_the_slashes_is_the_drive_path() {
        use super::msys_drive;
        assert_eq!(msys_drive("//C:/Users/me").as_deref(), Some("C:/Users/me"));
        assert_eq!(
            msys_drive("//./C:/Users/me").as_deref(),
            Some("C:/Users/me")
        );
        assert_eq!(msys_drive("//./C:"), None);
        assert_eq!(
            msys_drive("\\\\.\\C:\\Users\\me").as_deref(),
            Some("C:\\Users\\me")
        );
        assert_eq!(msys_drive("//?/C:/x"), None);
        assert_eq!(msys_drive("//d:\\x").as_deref(), Some("d:\\x"));
        assert_eq!(msys_drive("//C:"), None);
        assert_eq!(msys_drive("//server/share"), None);
        assert_eq!(msys_drive("//1:/x"), None);
        assert_eq!(msys_drive("/C:/x"), None);
    }
}
