//! Joining a line's backslash-newlines before it is parsed, and the scan
//! that tells where quotes, substitutions and here-document words stand
//! while it joins.

use std::ops::Range;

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
pub(super) fn qualifier(
    word: impl FnOnce() -> (Option<char>, bool),
    rest: &[char],
) -> Option<usize> {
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
#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
pub(super) fn join_continuations(text: &str, keep: bool) -> Joined {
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
pub(super) struct Joined {
    pub(super) text: String,
    /// Where a `(D)` glob qualifier was taken out.
    pub(super) marks: Vec<usize>,
    /// Whether a here-document has a line only near its delimiter.
    pub(super) near: bool,
    /// Whether quotes or a substitution never close.
    pub(super) open: bool,
    /// What was taken out, in order: where in `text` (the bytes before it),
    /// and which characters of the line it was given.
    pub(super) cuts: Vec<(usize, Range<usize>)>,
}

impl Joined {
    /// The cuts as edits of `line`, the text it was made of, in bytes.
    pub(super) fn edits(&self, line: &str) -> Vec<crate::located::Edit> {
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
pub(super) fn backtick_codes(
    body: &str,
    skip: &[Range<usize>],
    strips: bool,
) -> Option<Vec<String>> {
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
