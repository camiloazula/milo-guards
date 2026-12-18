//! The node kinds the readers compare with, declared by name.
//!
//! Each language keeps its own list in its `node_kinds.rs`, since the
//! grammars name their nodes differently. A kind used by two languages is
//! declared in each. A test beside each list checks every kind against its
//! grammar, so a kind the grammar renames fails a test instead of matching
//! nothing.

/// Declare the kinds as constants, and list them for the grammar test.
///
/// The test checks that each is a kind of the grammar.
macro_rules! kinds {
    (named: { $($name:ident = $text:literal,)* } anonymous: { $($token:ident = $token_text:literal,)* }) => {
        $(pub(crate) const $name: &str = $text;)*
        $(pub(crate) const $token: &str = $token_text;)*

        /// The named kinds.
        #[cfg(test)]
        const NAMED: &[&str] = &[$($text),*];
        /// The kinds of the tokens that are no named node.
        #[cfg(test)]
        const ANONYMOUS: &[&str] = &[$($token_text),*];
    };
}

pub(crate) use kinds;

/// Checks that each kind is one of `language`'s.
///
/// Each of `named` must be a named kind, and each of `anonymous` a kind of one
/// of its tokens.
#[cfg(test)]
pub(crate) fn assert_kinds_of(
    language: &tree_sitter::Language,
    named: &[&str],
    anonymous: &[&str],
) {
    // The flag tree-sitter takes for a named kind, and for a token's.
    const NAMED: bool = true;
    const TOKEN: bool = false;
    let missing_named: Vec<&&str> = named
        .iter()
        .filter(|kind| language.id_for_node_kind(kind, NAMED) == 0)
        .collect();
    let missing_tokens: Vec<&&str> = anonymous
        .iter()
        .filter(|kind| language.id_for_node_kind(kind, TOKEN) == 0)
        .collect();
    assert!(
        missing_named.is_empty(),
        "not named kinds: {missing_named:?}"
    );
    assert!(
        missing_tokens.is_empty(),
        "not token kinds: {missing_tokens:?}"
    );
}
