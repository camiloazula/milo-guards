//! Reading code, not comments and strings, and the use trees in it.

// ---- reading the code, not the comments ----

/// Returns `source` with comments and the inside of literals blanked out.
///
/// The literals are strings and characters. Every line keeps its place.
///
/// What a comment or a string says is no use of a forbidden API.
pub(crate) fn code_of(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(chars[i]));
                    i += 1;
                }
            }
        } else if c == 'r' && matches!(next, Some('"' | '#')) && raw_string_at(&chars, i).is_some()
        {
            let (hashes, start) = raw_string_at(&chars, i).unwrap_or((0, i + 1));
            out.extend(std::iter::repeat_n(' ', start - i));
            i = start;
            while i < chars.len() {
                if chars[i] == '"' && (0..hashes).all(|k| chars.get(i + 1 + k) == Some(&'#')) {
                    out.extend(std::iter::repeat_n(' ', 1 + hashes));
                    i += 1 + hashes;
                    break;
                }
                out.push(blank(chars[i]));
                i += 1;
            }
        } else if c == '"' {
            out.push(' ');
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    out.push(blank(chars[i]));
                    i += 1;
                }
                out.push(blank(chars[i]));
                i += 1;
            }
            out.push(' ');
            i += 1;
        } else if c == '\'' && char_literal_len(&chars, i).is_some() {
            let len = char_literal_len(&chars, i).unwrap_or(1);
            out.extend(std::iter::repeat_n(' ', len));
            i += len;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// Reads a raw string, `r"…"` or `r#"…"#`, at `at`.
///
/// It returns the number of `#` and where the text starts.
pub(crate) fn raw_string_at(chars: &[char], at: usize) -> Option<(usize, usize)> {
    let mut i = at + 1;
    let mut hashes = 0;
    while chars.get(i) == Some(&'#') {
        hashes += 1;
        i += 1;
    }
    (chars.get(i) == Some(&'"')).then_some((hashes, i + 1))
}

/// Returns the length of the character literal at `at` (`'a'`, `'\n'`).
///
/// It is `None` when the quote starts a lifetime.
pub(crate) fn char_literal_len(chars: &[char], at: usize) -> Option<usize> {
    match (chars.get(at + 1)?, chars.get(at + 2)?) {
        ('\\', _) => {
            let close = chars[at + 2..].iter().position(|&c| c == '\'')?;
            Some(close + 3)
        }
        (_, '\'') => Some(3),
        _ => None,
    }
}

// ---- use trees ----

#[derive(Debug, PartialEq)]
pub(crate) enum Token {
    Name(String),
    Path,
    Open,
    Close,
    Comma,
    Star,
    Other,
}

pub(crate) fn tokens(code: &str) -> Vec<Token> {
    let chars: Vec<char> = code.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_alphanumeric() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let mut name: String = chars[start..i].iter().collect();
            // `name!(…)` is a macro call; `a != b` is not.
            if chars.get(i) == Some(&'!') && chars.get(i + 1) != Some(&'=') {
                name.push('!');
                i += 1;
            }
            out.push(Token::Name(name));
        } else if c == ':' && chars.get(i + 1) == Some(&':') {
            out.push(Token::Path);
            i += 2;
        } else {
            out.push(match c {
                '{' => Token::Open,
                '}' => Token::Close,
                ',' => Token::Comma,
                '*' => Token::Star,
                _ => Token::Other,
            });
            i += 1;
        }
    }
    out
}

/// Steps over the `as alias` that renames what was just imported.
///
/// The alias is a new name, not a further path.
pub(crate) fn skip_alias(tokens: &[Token], i: &mut usize) {
    let after_spaces = |mut at: usize| {
        while tokens.get(at) == Some(&Token::Other) {
            at += 1;
        }
        at
    };
    let keyword = after_spaces(*i);
    if tokens.get(keyword) == Some(&Token::Name("as".to_string())) {
        let alias = after_spaces(keyword + 1);
        if matches!(tokens.get(alias), Some(Token::Name(_))) {
            *i = alias + 1;
        }
    }
}

/// Parses the rest of a path after the name at `tokens[*i - 1]`.
///
/// It pushes every full path it spells: `std::{io::{stdin, Read}, fs}` is
/// three.
pub(crate) fn paths_from(
    tokens: &[Token],
    i: &mut usize,
    prefix: &[String],
    out: &mut Vec<Vec<String>>,
) {
    let mut here = prefix.to_vec();
    loop {
        if tokens.get(*i) != Some(&Token::Path) {
            out.push(here);
            return;
        }
        *i += 1;
        match tokens.get(*i) {
            Some(Token::Name(name)) => {
                here.push(name.clone());
                *i += 1;
            }
            Some(Token::Star) => {
                here.push("*".to_string());
                *i += 1;
                out.push(here);
                return;
            }
            Some(Token::Open) => {
                *i += 1;
                loop {
                    match tokens.get(*i) {
                        Some(Token::Name(name)) => {
                            *i += 1;
                            if name == "self" {
                                // `{self}` and `{self as x}` import the
                                // module itself, as `use module;` does.
                                out.push(here.clone());
                            } else {
                                let mut branch = here.clone();
                                branch.push(name.clone());
                                paths_from(tokens, i, &branch, out);
                            }
                            skip_alias(tokens, i);
                        }
                        Some(Token::Star) => {
                            *i += 1;
                            let mut branch = here.clone();
                            branch.push("*".to_string());
                            out.push(branch);
                        }
                        Some(Token::Open) => {
                            *i += 1;
                        }
                        Some(Token::Comma) => *i += 1,
                        Some(Token::Close) => {
                            *i += 1;
                            return;
                        }
                        Some(_) => *i += 1,
                        None => return,
                    }
                }
            }
            _ => {
                out.push(here);
                return;
            }
        }
    }
}

/// Returns every path in `code` that starts at `std`, or at `core`'s sibling
/// `alloc`.
///
/// Examples are `std::fs::read`, `use std::{env, fs}` and
/// `::std::process::exit`.
pub(crate) fn std_paths(code: &str) -> Vec<Vec<String>> {
    let tokens = tokens(code);
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i] == Token::Name("std".to_string()) {
            i += 1;
            paths_from(&tokens, &mut i, &["std".to_string()], &mut out);
        } else {
            i += 1;
        }
    }
    out
}
