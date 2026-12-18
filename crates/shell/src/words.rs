//! Helpers that read one word, or the text of the line, as a shell does.
//!
//! None of them walks a line or judges a command. The walks of `posix/`,
//! `powershell/` and `cmd/` call them, and so does the rest of the crate.
//!
//! - [`brace_expansion`]: the words a POSIX shell makes of `{a,b}` and `{1..3}`.
//! - [`dotglob`]: the shell options that let a wildcard match a leading dot.
//! - [`expansions`]: the expansions in a word as written, and the word as it was
//!   written.
//! - [`extended_glob`]: zsh's `extendedglob`, and how a word reads under it.
//! - [`fish_words`]: fish's words, spelled as the POSIX grammar reads them.
//! - [`host_char_classes`]: the characters a grammar reads by the host's C library.
//! - [`parameter_trimming`]: what `${x%p}`, `${x#p}` and `${x/p/w}` make of a value.
//! - [`source_text`]: small helpers over the text of the line.

pub(crate) mod brace_expansion;
pub(crate) mod dotglob;
pub(crate) mod expansions;
pub(crate) mod extended_glob;
pub(crate) mod fish_words;
pub(crate) mod host_char_classes;
pub(crate) mod parameter_trimming;
pub(crate) mod source_text;

/// One character of a word, with whether the shell reads it bare.
///
/// A bare character is neither quoted nor escaped, so the shell may read it
/// as syntax: a `{` that opens a brace list, or a `*` that is a wildcard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct QuotedChar {
    /// The character itself.
    pub(crate) character: char,
    /// Whether it is neither quoted nor escaped.
    pub(crate) bare: bool,
}

impl QuotedChar {
    /// Returns `character` as a bare character: neither quoted nor escaped.
    pub(crate) const fn bare(character: char) -> Self {
        Self {
            character,
            bare: true,
        }
    }

    /// Returns `character` as a quoted or escaped character, which is only text.
    pub(crate) const fn quoted(character: char) -> Self {
        Self {
            character,
            bare: false,
        }
    }
}
