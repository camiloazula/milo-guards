//! Cutting a text of SQL into tokens.

use super::lexical::{
    at_line_start, block_comment, bracketed, hole_end, is_word_char, line, mysql_command,
    psql_command, psql_variable_end, quote_of, quoted, semicolon_or, sqlcmd_command,
    QuotedBackslash,
};
use super::{Backslash, Dialect, Dollar};

/// What a quoted string or identifier holds.
///
/// It is kept for the few places where the text of a string is taken as more
/// SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SqlQuoted {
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
    Quoted(SqlQuoted),
    /// A `$$` string, with what is inside it.
    Dollar(String),
    /// An expansion of the shell, in text that came from a double-quoted word.
    ///
    /// Its value is dynamic.
    Hole,
    /// A client command, as written: `\c db`, `.dump`, `\gexec`.
    Meta(String),
    Symbol(char),
}

/// Cuts `text` into tokens.
///
/// `None` when a string, a comment or a `$$` string is never closed: the
/// rest of the text could be anything. The flag `holes` says the text came
/// from a double-quoted shell word, where `$x` and `` `x` `` are the shell's
/// expansions.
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

/// The tokens of a text up to a part that is never closed.
pub(super) struct PrefixTokens {
    /// The tokens before the part that is never closed, or all of them.
    pub(super) tokens: Vec<Token>,
    /// Whether the text was cut whole, with no part left open.
    pub(super) closed: bool,
}

/// Runs [`tokenize`], keeping the tokens before a part that is never closed.
///
/// That part is a string, a comment or a `$$` string.
pub(super) fn tokenize_prefix(
    text: &str,
    dialect: Dialect,
    holes: bool,
    backslash: Backslash,
) -> PrefixTokens {
    let mut tokens = Vec::new();
    let closed = tokenize_into(text, dialect, holes, backslash, &mut tokens).is_some();
    PrefixTokens { tokens, closed }
}

/// Runs [`tokenize`], putting the tokens into `tokens`.
fn tokenize_into(
    text: &str,
    dialect: Dialect,
    holes: bool,
    backslash: Backslash,
    tokens: &mut Vec<Token>,
) -> Option<()> {
    Tokenizer {
        chars: text.chars().collect(),
        at: 0,
        running: 0,
        dialect,
        holes,
        backslash,
        tokens,
    }
    .run()
}

/// The state of cutting a text into tokens.
struct Tokenizer<'a> {
    chars: Vec<char>,
    /// Where the next token starts.
    at: usize,
    /// How many `/*! … */` comments are open: their text runs.
    running: usize,
    dialect: Dialect,
    holes: bool,
    backslash: Backslash,
    tokens: &'a mut Vec<Token>,
}

impl Tokenizer<'_> {
    /// Cuts the whole text; `None` when a string or a comment is never closed.
    fn run(mut self) -> Option<()> {
        while let Some(&c) = self.chars.get(self.at) {
            self.step(c)?;
        }
        (self.running == 0).then_some(())
    }

    /// Returns the character after the one at `at`.
    fn following(&self) -> Option<char> {
        self.chars.get(self.at + 1).copied()
    }

    /// Returns whether a statement starts here.
    ///
    /// It does with nothing before it, or after a `;` or a client command.
    fn starts_statement(&self) -> bool {
        matches!(
            self.tokens.last(),
            None | Some(Token::Symbol(';') | Token::Meta(_))
        )
    }

    /// Skips the rest of the line the character at `at` is on.
    fn skip_line(&mut self) {
        self.at = line(&self.chars, self.at).1;
    }

    /// Takes the line the character at `at` starts as a client command.
    fn meta_line(&mut self) {
        let (meta, end) = line(&self.chars, self.at);
        self.tokens.push(Token::Meta(meta));
        self.at = end;
    }

    /// Reads a pair of backticks around a variable the shell fills in.
    fn backtick_hole(&mut self) -> Option<()> {
        let rest = self.chars.get(self.at + 1..)?;
        self.at += 1 + rest.iter().position(|c| *c == '`')? + 1;
        self.tokens.push(Token::Hole);
        Some(())
    }

    /// Reads a `%name%` that cmd fills in, or a lone `%`.
    fn percent_hole(&mut self) {
        if let Some(end) = hole_end(&self.chars, self.at) {
            self.at = end;
            self.tokens.push(Token::Hole);
        } else {
            self.tokens.push(Token::Symbol('%'));
            self.at += 1;
        }
    }

    /// Reads the `\P` (`pager`) or `\T` (`tee`) command of `mysql`, under its
    /// long name.
    fn pager_or_tee(&mut self, pager: bool) {
        let (text, end) = line(&self.chars, self.at);
        let rest = text.get(2..).unwrap_or_default();
        let name = if pager { "pager" } else { "tee" };
        self.tokens.push(Token::Meta(format!("{name}{rest}")));
        self.at = semicolon_or(&self.chars, self.at, end);
    }

    /// Reads a command of `mysql` that takes the rest of the line.
    ///
    /// The commands are `system`, `pager` and `tee`.
    fn mysql_command_line(&mut self) {
        let (meta, end) = line(&self.chars, self.at);
        self.tokens.push(Token::Meta(meta));
        self.at = semicolon_or(&self.chars, self.at, end);
    }

    /// Reads a command of `sqlcmd` at the start of a line.
    ///
    /// When the line is no command, it reads the symbol `c`.
    fn sqlcmd_line(&mut self, c: char) {
        let (text, end) = line(&self.chars, self.at);
        if let Some(meta) = sqlcmd_command(&text) {
            self.tokens.push(Token::Meta(meta));
            self.at = end;
        } else {
            self.tokens.push(Token::Symbol(c));
            self.at += 1;
        }
    }

    /// Reads the token that starts at `c`, the character at `at`.
    fn step(&mut self, c: char) -> Option<()> {
        let next = self.following();
        let starts_statement = self.starts_statement();
        if self.comment_step(c, next, starts_statement)? || self.quote_step(c)? {
            return Some(());
        }
        if self.client_step(c, next, starts_statement) {
            return Some(());
        }
        match c {
            '$' => self.dollar()?,
            c if is_word_char(c) => self.word(),
            c => {
                self.tokens.push(Token::Symbol(c));
                self.at += 1;
            }
        }
        Some(())
    }

    /// Skips white space or a comment that starts at `c`.
    ///
    /// Whether `c` started one, or `None` when a block comment does not end.
    fn comment_step(
        &mut self,
        c: char,
        next: Option<char>,
        starts_statement: bool,
    ) -> Option<bool> {
        let dialect = self.dialect;
        let at = self.at;
        match c {
            c if c.is_whitespace() => self.at += 1,
            '-' if next == Some('-')
                && (!dialect.dash_needs_space()
                    || self
                        .chars
                        .get(at + 2)
                        .is_none_or(|c| c.is_whitespace() || c.is_control())) =>
            {
                self.skip_line();
            }
            '#' if dialect.hash_comments() => self.skip_line(),
            // With nothing pending, the shell skips a line that starts with
            // `#`, so a quote in it opens nothing.
            '#' if dialect.hash_lines()
                && starts_statement
                && (at == 0 || self.chars.get(at - 1) == Some(&'\n')) =>
            {
                self.skip_line();
            }
            '/' if next == Some('/') && dialect == Dialect::Cql => self.skip_line(),
            '/' if next == Some('*') => self.block_comment()?,
            '*' if next == Some('/') && self.running > 0 => {
                self.running -= 1;
                self.at += 2;
            }
            _ => return Some(false),
        }
        Some(true)
    }

    /// Reads a quoted string, name or hole that starts at `c`.
    ///
    /// Whether `c` started one, or `None` when it does not end.
    fn quote_step(&mut self, c: char) -> Option<bool> {
        let dialect = self.dialect;
        let at = self.at;
        match c {
            '`' if self.holes => self.backtick_hole()?,
            '\'' | '"' => self.string(c)?,
            '`' if dialect.backticks() => {
                let end = quoted(&self.chars, at, QuotedBackslash::Literal)?;
                self.tokens.push(Token::Quoted(quote_of(
                    &self.chars,
                    at,
                    end,
                    QuotedBackslash::Literal,
                )));
                self.at = end;
            }
            '[' if dialect.brackets() => {
                let end = bracketed(&self.chars, at)?;
                self.tokens.push(Token::Quoted(quote_of(
                    &self.chars,
                    at,
                    end,
                    QuotedBackslash::Literal,
                )));
                self.at = end;
            }
            '%' if self.holes => self.percent_hole(),
            _ => return Some(false),
        }
        Some(true)
    }

    /// Reads a command of a database client that starts at `c`.
    ///
    /// Whether it did.
    fn client_step(&mut self, c: char, next: Option<char>, starts_statement: bool) -> bool {
        let dialect = self.dialect;
        let at = self.at;
        match c {
            // A variable the client fills in, where a statement starts: `psql`'s
            // `:name`, `:'name'` and `:"name"`, and `sqlcmd`'s `$(name)`. What it
            // holds is not on the line.
            ':' if dialect == Dialect::Postgres
                && starts_statement
                && next.is_some_and(|c| is_word_char(c) || matches!(c, '\'' | '"')) =>
            {
                self.at = psql_variable_end(&self.chars, at);
                self.tokens.push(Token::Hole);
            }
            '$' if dialect == Dialect::SqlServer && starts_statement && next == Some('(') => {
                self.at = hole_end(&self.chars, at).unwrap_or(self.chars.len());
                self.tokens.push(Token::Hole);
            }
            '\\' if dialect == Dialect::Postgres => self.psql_backslash(next),
            // `\g` and `\G` end a statement, as `;` does.
            '\\' if matches!(dialect, Dialect::MySql | Dialect::ClickHouse)
                && matches!(next, Some('g' | 'G')) =>
            {
                self.tokens.push(Token::Symbol(';'));
                self.at += 2;
            }
            // `\!` runs a program, `\.` the statements of a file.
            '\\' if dialect == Dialect::MySql && matches!(next, Some('!' | '.')) => {
                self.meta_line();
            }
            // `\P` is `pager` and `\T` is `tee`, named so for the reader.
            '\\' if dialect == Dialect::MySql && matches!(next, Some('P' | 'T')) => {
                self.pager_or_tee(next == Some('P'));
            }
            // `mysql`'s `system`, `pager` and `tee` where a statement starts.
            c if dialect == Dialect::MySql
                && starts_statement
                && is_word_char(c)
                && mysql_command(&self.chars, at) =>
            {
                self.mysql_command_line();
            }
            // `sqlcmd`'s commands at the start of a line:
            // - `!!` (and `:!!`) runs the rest of the line in the system's
            //   shell
            // - `:out`, `:error` and `:perftrace` send what follows to a file
            '!' | ':' if dialect == Dialect::SqlServer && at_line_start(&self.chars, at) => {
                self.sqlcmd_line(c);
            }
            '.' if dialect.dot_commands()
                && starts_statement
                && next.is_some_and(char::is_alphabetic) =>
            {
                self.meta_line();
            }
            _ => return false,
        }
        true
    }

    /// Reads a block comment.
    ///
    /// A `/*!` or `/*M!` one is `MySQL`'s: the text in it runs, so only its
    /// opening is skipped.
    fn block_comment(&mut self) -> Option<()> {
        let at = self.at;
        let marker = match (self.dialect, self.chars.get(at + 2), self.chars.get(at + 3)) {
            (Dialect::MySql, Some('!'), _) => 3,
            (Dialect::MySql, Some('M'), Some('!')) => 4,
            _ => 0,
        };
        if marker > 0 {
            self.running += 1;
            self.at += marker;
            while self.chars.get(self.at).is_some_and(char::is_ascii_digit) {
                self.at += 1;
            }
        } else {
            self.at = block_comment(&self.chars, at, self.dialect.nesting())?;
        }
        Some(())
    }

    /// Reads a quoted string or identifier opened by the quote `c`.
    fn string(&mut self, c: char) -> Option<()> {
        let at = self.at;
        let escaped = self.dialect.escape_strings()
            && c == '\''
            && self
                .chars
                .get(..at)
                .and_then(|before| before.last())
                .is_some_and(|before| matches!(before, 'e' | 'E'))
            && at
                .checked_sub(2)
                .and_then(|i| self.chars.get(i))
                .is_none_or(|c| !is_word_char(*c));
        let escapes = match self.backslash {
            Backslash::Dialect => escaped || self.dialect.backslash_escapes(),
            Backslash::Never => false,
            Backslash::SingleQuotes => c == '\'',
        };
        let backslash = if escapes {
            QuotedBackslash::Escapes
        } else {
            QuotedBackslash::Literal
        };
        let end = quoted(&self.chars, at, backslash)?;
        self.tokens
            .push(Token::Quoted(quote_of(&self.chars, at, end, backslash)));
        self.at = end;
        Some(())
    }

    /// Reads a `$`.
    ///
    /// It may be a shell expansion in text that came from a double-quoted word.
    /// It may also be a `$tag$ … $tag$` string, or a plain `$`.
    fn dollar(&mut self) -> Option<()> {
        let at = self.at;
        if self.holes {
            if let Some(end) = hole_end(&self.chars, at) {
                self.at = end;
                self.tokens.push(Token::Hole);
                return Some(());
            }
        }
        // `$tag$ … $tag$`, or `$$ … $$` where only that is a string.
        let mut tag_end = at + 1;
        while self.chars.get(tag_end).is_some_and(|c| is_word_char(*c)) {
            tag_end += 1;
        }
        let named = self.chars.get(at + 1).is_none_or(|c| !c.is_ascii_digit());
        let wanted = match self.dialect.dollar() {
            Dollar::None => false,
            Dollar::Plain => tag_end == at + 1,
            Dollar::Tagged => true,
        };
        if wanted && self.chars.get(tag_end) == Some(&'$') && named {
            let tag: Vec<char> = self.chars.get(at..=tag_end).unwrap_or_default().to_vec();
            let body = self.chars.get(tag_end + 1..)?;
            let end = body
                .windows(tag.len())
                .position(|window| window == tag.as_slice())?;
            self.tokens
                .push(Token::Dollar(body.get(..end)?.iter().collect()));
            self.at = tag_end + 1 + end + tag.len();
        } else {
            self.at += 1;
            self.tokens.push(Token::Symbol('$'));
        }
        Some(())
    }

    /// Reads a backslash in `psql`.
    ///
    /// A `\\` is skipped, and `\!` hands the rest of its line to the shell.
    /// Anything else is a client command.
    fn psql_backslash(&mut self, next: Option<char>) {
        if next == Some('\\') {
            self.at += 2;
        } else if next == Some('!') {
            self.meta_line();
        } else {
            let (meta, end) = psql_command(&self.chars, self.at);
            self.tokens.push(Token::Meta(meta));
            self.at = end;
        }
    }

    /// Reads a bare word or number, in upper case.
    fn word(&mut self) {
        // A `$` is part of a word, but not one that starts a shell
        // expansion: `DROP$x` is `DROP` and the expansion, which may
        // be empty.
        let mut end = self.at;
        while self.chars.get(end).is_some_and(|c| {
            is_word_char(*c) || (*c == '$' && !(self.holes && hole_end(&self.chars, end).is_some()))
        }) {
            end += 1;
        }
        let word: String = self
            .chars
            .get(self.at..end)
            .unwrap_or_default()
            .iter()
            .collect();
        self.tokens.push(Token::Word(word.to_uppercase()));
        self.at = end;
    }
}

pub(super) fn is_word(token: Option<&Token>, word: &str) -> bool {
    matches!(token, Some(Token::Word(w)) if w == word)
}
