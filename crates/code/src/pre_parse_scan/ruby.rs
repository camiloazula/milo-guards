//! The scan of Ruby code before its parse (see [`ruby`]), behind the
//! crate's `ruby` feature.

use super::Scanned;

mod heredoc;
mod lexer;
mod names;
mod raw;
mod state;
#[cfg(test)]
mod tests;

use self::lexer::RubyLexer;
pub(crate) use self::raw::ruby_raw;
pub(crate) use self::raw::ruby_refusal;
#[cfg(feature = "__testing")]
pub(crate) use self::raw::RubyRaw;

/// The most Ruby literals open at once before the code is not read.
///
/// Each is open in another's `#{…}` field. Literals are strings, symbols, regular expressions, command strings and `%`
/// literals. tree-sitter-ruby's scanner keeps them in a state of 1 KB, five
/// bytes each. Past some 200 of them it keeps none, and reads what follows as
/// code. Real code opens three or four.
pub(crate) const MAX_RUBY_LITERALS: usize = 64;

/// How deep a Ruby `%` literal may nest its delimiter before the code goes unread.
///
/// An example is `%q(((…)))`. tree-sitter-ruby's scanner keeps the count in a
/// byte, which comes back to nothing past 255.
pub(crate) const MAX_RUBY_NESTING: usize = 200;

/// The longest word a Ruby heredoc may end at before the code is not read.
///
/// An example is `<<~WORD`. tree-sitter-ruby's scanner keeps the word's length
/// in a byte. A longer word than it holds makes it fail an assertion, which
/// aborts the process. Real code ends heredocs at a word of a few letters.
pub(crate) const MAX_HEREDOC_WORD: usize = 64;

/// The most Ruby heredocs open at once before the code is not read.
///
/// A heredoc is open when it has started and not ended. Their words share the
/// scanner's 1 KB of state with the literals.
pub(crate) const MAX_HEREDOCS: usize = 8;

/// The Ruby keywords after which code reads an operand.
///
/// After one, a `/` starts a regular expression and `<<WORD` a heredoc. A line's
/// `if`, `while`, … then opens a block rather than ending a statement.
const RUBY_OPERAND_KEYWORDS: [&[u8]; 24] = [
    b"alias", b"undef", b"and", b"begin", b"case", b"class", b"def", b"do", b"else", b"elsif",
    b"ensure", b"for", b"if", b"in", b"module", b"not", b"or", b"rescue", b"return", b"then",
    b"unless", b"until", b"when", b"while",
];

/// The Ruby keywords that open a block an `end` closes, wherever they stand.
const RUBY_BLOCKS: [&[u8]; 6] = [b"begin", b"case", b"class", b"def", b"module", b"do"];

/// The Ruby keywords that open a block an `end` closes, at an expression's start.
///
/// After a statement, one ends it (`x if y`). `while`, `until` and `for` take a
/// `do` of their own.
const RUBY_HEADED: [&[u8]; 5] = [b"if", b"unless", b"while", b"until", b"for"];

/// The most `#{` Ruby code may hold, anywhere in its text.
///
/// A literal opens inside another only in a `#{…}` of it. So tree-sitter-ruby's
/// scanner keeps at most one more literal than this at once, however the
/// context reads. Each takes five bytes of the 1,024 its state is serialized in.
pub(crate) const MAX_RUBY_INTERPOLATIONS: usize = 150;

/// The most bytes the heredocs a Ruby text may start take in the scanner's state.
///
/// They are counted anywhere in the text, each as the scanner writes it: four
/// bytes and its word. Every `<<` and a word or a quoted word after it counts,
/// whether Ruby reads a heredoc there or not.
///
/// The scanner writes its state into 1,024 bytes when the parser asks for it
/// (`serialize` in `src/scanner.c`). It writes these, in order:
/// - a count of literals, and five bytes for each;
/// - a count of heredocs, and four bytes and the word for each.
///
/// It gives up, and writes nothing, in two cases. The state is then lost, which
/// is no harm but a wrong reading of code with an error.
/// - The literals alone take 1,023 bytes or more (205 of them).
/// - Before it writes a heredoc, `size + 2 + word >= 1024`.
///
/// In the second case it still writes `4 + word` bytes. When `size + word` is
/// 1,021, those bytes go past the buffer, and the parser's check of what it was
/// given (`length <= 1024`) fails.
///
/// With `L` literals and heredocs of `H` bytes in all, the state is
/// `2 + 5L + H` bytes. It is written whole, and within 1,021 bytes, whatever
/// the order, when `2 + 5L + H <= 1,021` ([`MAX_RUBY_STATE`]). The first
/// heredoc is written at `size = 1 + 5L`, with
/// `size + 4 + word <= 2 + 5L + H <= 1,021`. So `size + 2 + word < 1,024`
/// always, and no byte is written past 1,021.
///
/// `H` is counted in the raw text, whatever its context. So it is never less
/// than the heredocs the scanner holds. The literals the scanner holds, `L`,
/// are at most the bytes that start one in the text: `"`, `'`, a backtick,
/// `/` and `%`. The scan checks that count against [`MAX_RUBY_STATE`]
/// whenever the text starts a heredoc.
///
/// That count, and not the nesting of `#{…}` (see
/// [`MAX_RUBY_INTERPOLATIONS`]), bounds the literals. Where the parser has met
/// an error, it takes every token for valid. The scanner then reads no
/// literal's content, and starts a literal at every such byte. Those literals
/// are never closed. Without a heredoc, `L` needs no bound. The state is then
/// written whole (up to 204 literals) or not at all.
pub(crate) const MAX_RUBY_HEREDOC_BYTES: usize = 256;

/// The bytes of the scanner's state a text may take.
///
/// The limit is 1,024 less the three bytes that the check and the writes of a
/// heredoc need past it, as [`MAX_RUBY_HEREDOC_BYTES`] has it.
pub(crate) const MAX_RUBY_STATE: usize = 1021;

/// Returns what a scan of Ruby `code` finds.
///
/// Its depth counts these, each as one level:
/// - the brackets of code left open;
/// - the blocks `begin`, `do`, `def`, `class`, `module` and `case` open to
///   their `end`;
/// - the blocks `if`, `unless`, `while`, `until` and `for` open to their
///   `end` where they start an expression, not where they end a statement;
/// - each literal, `#{…}` field and heredoc body.
///
/// Strings, symbols, regular expressions, command strings, `%` literals,
/// heredocs, character literals (`?(`) and comments are read as
/// tree-sitter-ruby reads them. So is a heredoc's end.
///
/// Its marks are the limits of the grammar's scanner that the code goes past.
/// Past them the grammar reads other code than Ruby does, or aborts:
/// - more than [`MAX_RUBY_LITERALS`] literals open at once;
/// - a `%` literal that nests its delimiter past [`MAX_RUBY_NESTING`];
/// - a heredoc word past [`MAX_HEREDOC_WORD`], or not in ASCII, which the
///   scanner cuts to bytes and never finds again;
/// - more than [`MAX_HEREDOCS`] heredocs open at once.
///
/// The scan cannot always tell what the text is:
/// - a `/`, `%`, `?`, `:` or `<<` after a name and a space with no space after
///   it, which may divide or start a literal;
/// - a heredoc started in another's body;
/// - a line that starts with a heredoc's word and goes on.
///
/// There it only counts more. To the end of the line, every opener counts and
/// no closer closes. That goes on to the end of the code when the rest of that
/// line may start a literal, or a heredoc's body is to come. There, each `#{`
/// counts as a literal, and each bracket and `<` as a nesting of a `%`
/// literal's delimiter.
pub(crate) fn ruby(code: &str) -> Scanned {
    // What the raw text alone shows past the grammar's scanner, whatever the
    // context, refuses the code before the scan reads any context.
    if ruby_raw(code.as_bytes()).is_some() {
        return Scanned {
            marks: 1,
            ..Scanned::default()
        };
    }
    RubyLexer::new(code).run()
}
