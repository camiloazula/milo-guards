//! Cutting a text of SQL into tokens.

use super::lexical::{
    at_line_start, block_comment, bracketed, hole_end, is_word_char, line, mysql_command,
    psql_command, psql_variable_end, quote_of, quoted, semicolon_or, sqlcmd_command,
};
use super::{Backslash, Dialect, Dollar};

/// What a quoted string or identifier holds, for the few places where the
/// text of a string is read as more SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Quote {
    /// The text inside the quotes, a doubled quote made one.
    pub(super) body: String,
    /// Whether it is a `'…'` string, and not an identifier.
    pub(super) string: bool,
    /// Whether a backslash in it escapes, so that `body` is not what it says.
    pub(super) escapes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Token {
    /// A bare word or number, in upper case.
    Word(String),
    /// A quoted string or identifier.
    Quoted(Quote),
    /// A `$$` string, with what is inside it.
    Dollar(String),
    /// An expansion of the shell, in text that came from a double-quoted
    /// word: its value is only known when it runs.
    Hole,
    /// A client command, as written: `\c db`, `.dump`, `\gexec`.
    Meta(String),
    Symbol(char),
}

/// Cut `text` into tokens. `None` when a string, a comment or a `$$` string
/// is never closed: the rest of the text could be anything. `holes` says the
/// text came from a double-quoted shell word, where `$x` and `` `x` `` are
/// the shell's expansions.
pub(super) fn tokenize(
    text: &str,
    dialect: Dialect,
    holes: bool,
    backslash: Backslash,
) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    tokenize_into(text, dialect, holes, backslash, &mut tokens)?;
    Some(tokens)
}

/// [`tokenize`], keeping the tokens before the string, comment or `$$` string
/// that is never closed: `true` when the text was cut whole.
pub(super) fn tokenize_prefix(
    text: &str,
    dialect: Dialect,
    holes: bool,
    backslash: Backslash,
) -> (Vec<Token>, bool) {
    let mut tokens = Vec::new();
    let closed = tokenize_into(text, dialect, holes, backslash, &mut tokens).is_some();
    (tokens, closed)
}

#[expect(
    clippy::too_many_lines,
    reason = "logic over the line limit, to be split into named steps"
)]
fn tokenize_into(
    text: &str,
    dialect: Dialect,
    holes: bool,
    backslash: Backslash,
    tokens: &mut Vec<Token>,
) -> Option<()> {
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    // How many `/*! … */` comments are open: their text runs.
    let mut running = 0usize;
    while let Some(&c) = chars.get(at) {
        let next = chars.get(at + 1).copied();
        let starts_statement = matches!(
            tokens.last(),
            None | Some(Token::Symbol(';') | Token::Meta(_))
        );
        match c {
            c if c.is_whitespace() => at += 1,
            '-' if next == Some('-')
                && (!dialect.dash_needs_space()
                    || chars
                        .get(at + 2)
                        .is_none_or(|c| c.is_whitespace() || c.is_control())) =>
            {
                at = line(&chars, at).1;
            }
            '#' if dialect.hash_comments() => at = line(&chars, at).1,
            // With nothing pending, the shell skips a line that starts with
            // `#`, so a quote in it opens nothing.
            '#' if dialect.hash_lines()
                && starts_statement
                && (at == 0 || chars.get(at - 1) == Some(&'\n')) =>
            {
                at = line(&chars, at).1;
            }
            '/' if next == Some('/') && dialect == Dialect::Cql => at = line(&chars, at).1,
            '/' if next == Some('*') => {
                let marker = match (dialect, chars.get(at + 2), chars.get(at + 3)) {
                    (Dialect::MySql, Some('!'), _) => 3,
                    (Dialect::MySql, Some('M'), Some('!')) => 4,
                    _ => 0,
                };
                if marker > 0 {
                    running += 1;
                    at += marker;
                    while chars.get(at).is_some_and(char::is_ascii_digit) {
                        at += 1;
                    }
                } else {
                    at = block_comment(&chars, at, dialect.nesting())?;
                }
            }
            '*' if next == Some('/') && running > 0 => {
                running -= 1;
                at += 2;
            }
            '`' if holes => {
                let rest = chars.get(at + 1..)?;
                at += 1 + rest.iter().position(|c| *c == '`')? + 1;
                tokens.push(Token::Hole);
            }
            '\'' | '"' => {
                let escaped = dialect.escape_strings()
                    && c == '\''
                    && chars
                        .get(..at)
                        .and_then(|before| before.last())
                        .is_some_and(|before| matches!(before, 'e' | 'E'))
                    && at
                        .checked_sub(2)
                        .and_then(|i| chars.get(i))
                        .is_none_or(|c| !is_word_char(*c));
                let escapes = match backslash {
                    Backslash::Dialect => escaped || dialect.backslash_escapes(),
                    Backslash::Never => false,
                    Backslash::SingleQuotes => c == '\'',
                };
                let end = quoted(&chars, at, escapes)?;
                tokens.push(Token::Quoted(quote_of(&chars, at, end, escapes)));
                at = end;
            }
            '`' if dialect.backticks() => {
                let end = quoted(&chars, at, false)?;
                tokens.push(Token::Quoted(quote_of(&chars, at, end, false)));
                at = end;
            }
            '[' if dialect.brackets() => {
                let end = bracketed(&chars, at)?;
                tokens.push(Token::Quoted(quote_of(&chars, at, end, false)));
                at = end;
            }
            '%' if holes => {
                if let Some(end) = hole_end(&chars, at) {
                    at = end;
                    tokens.push(Token::Hole);
                } else {
                    tokens.push(Token::Symbol('%'));
                    at += 1;
                }
            }
            // A variable the client fills in, where a statement starts: `psql`'s
            // `:name`, `:'name'` and `:"name"`, and `sqlcmd`'s `$(name)`. What it
            // holds is not on the line.
            ':' if dialect == Dialect::Postgres
                && starts_statement
                && next.is_some_and(|c| is_word_char(c) || matches!(c, '\'' | '"')) =>
            {
                at = psql_variable_end(&chars, at);
                tokens.push(Token::Hole);
            }
            '$' if dialect == Dialect::SqlServer && starts_statement && next == Some('(') => {
                at = hole_end(&chars, at).unwrap_or(chars.len());
                tokens.push(Token::Hole);
            }
            '$' => {
                if holes {
                    if let Some(end) = hole_end(&chars, at) {
                        at = end;
                        tokens.push(Token::Hole);
                        continue;
                    }
                }
                // `$tag$ … $tag$`, or `$$ … $$` where only that is a string.
                let mut tag_end = at + 1;
                while chars.get(tag_end).is_some_and(|c| is_word_char(*c)) {
                    tag_end += 1;
                }
                let named = chars.get(at + 1).is_none_or(|c| !c.is_ascii_digit());
                let wanted = match dialect.dollar() {
                    Dollar::None => false,
                    Dollar::Plain => tag_end == at + 1,
                    Dollar::Tagged => true,
                };
                if wanted && chars.get(tag_end) == Some(&'$') && named {
                    let tag: Vec<char> = chars.get(at..=tag_end).unwrap_or_default().to_vec();
                    let body = chars.get(tag_end + 1..)?;
                    let end = body
                        .windows(tag.len())
                        .position(|window| window == tag.as_slice())?;
                    tokens.push(Token::Dollar(body.get(..end)?.iter().collect()));
                    at = tag_end + 1 + end + tag.len();
                } else {
                    at += 1;
                    tokens.push(Token::Symbol('$'));
                }
            }
            '\\' if dialect == Dialect::Postgres => {
                if next == Some('\\') {
                    at += 2;
                } else if next == Some('!') {
                    // `\!` hands the whole rest of its line to the shell.
                    let (meta, end) = line(&chars, at);
                    tokens.push(Token::Meta(meta));
                    at = end;
                } else {
                    let (meta, end) = psql_command(&chars, at);
                    tokens.push(Token::Meta(meta));
                    at = end;
                }
            }
            // `\g` and `\G` end a statement, as `;` does.
            '\\' if matches!(dialect, Dialect::MySql | Dialect::ClickHouse)
                && matches!(next, Some('g' | 'G')) =>
            {
                tokens.push(Token::Symbol(';'));
                at += 2;
            }
            // `\!` runs a program, `\.` the statements of a file.
            '\\' if dialect == Dialect::MySql && matches!(next, Some('!' | '.')) => {
                let (meta, end) = line(&chars, at);
                tokens.push(Token::Meta(meta));
                at = end;
            }
            // `\P` is `pager` and `\T` is `tee`, named so for the reader.
            '\\' if dialect == Dialect::MySql && matches!(next, Some('P' | 'T')) => {
                let (text, end) = line(&chars, at);
                let rest = text.get(2..).unwrap_or_default();
                let name = if next == Some('P') { "pager" } else { "tee" };
                tokens.push(Token::Meta(format!("{name}{rest}")));
                at = semicolon_or(&chars, at, end);
            }
            // `mysql`'s `system`, `pager` and `tee` where a statement starts.
            c if dialect == Dialect::MySql
                && starts_statement
                && is_word_char(c)
                && mysql_command(&chars, at) =>
            {
                let (meta, end) = line(&chars, at);
                tokens.push(Token::Meta(meta));
                at = semicolon_or(&chars, at, end);
            }
            // `sqlcmd`'s commands at the start of a line: `!!` (and `:!!`)
            // runs the rest of the line in the system's shell, `:out`,
            // `:error` and `:perftrace` send what follows to a file.
            '!' | ':' if dialect == Dialect::SqlServer && at_line_start(&chars, at) => {
                let (text, end) = line(&chars, at);
                if let Some(meta) = sqlcmd_command(&text) {
                    tokens.push(Token::Meta(meta));
                    at = end;
                } else {
                    tokens.push(Token::Symbol(c));
                    at += 1;
                }
            }
            '.' if dialect.dot_commands()
                && starts_statement
                && next.is_some_and(char::is_alphabetic) =>
            {
                let (meta, end) = line(&chars, at);
                tokens.push(Token::Meta(meta));
                at = end;
            }
            c if is_word_char(c) => {
                // A `$` is part of a word, but not one that starts a shell
                // expansion: `DROP$x` is `DROP` and the expansion, which may
                // be empty.
                let mut end = at;
                while chars.get(end).is_some_and(|c| {
                    is_word_char(*c) || (*c == '$' && !(holes && hole_end(&chars, end).is_some()))
                }) {
                    end += 1;
                }
                let word: String = chars.get(at..end).unwrap_or_default().iter().collect();
                tokens.push(Token::Word(word.to_uppercase()));
                at = end;
            }
            c => {
                tokens.push(Token::Symbol(c));
                at += 1;
            }
        }
    }
    (running == 0).then_some(())
}

pub(super) fn is_word(token: Option<&Token>, word: &str) -> bool {
    matches!(token, Some(Token::Word(w)) if w == word)
}
