//! Counts taken before a line is parsed, to refuse a line a grammar would take
//! too long over.
//!
//! Some shapes make a grammar slow, or nest deeper than the walk reads. These
//! counts find them by reading bytes, without a parse. [`over_pre_parse_limit`]
//! is the entry point.
//!
//! # What is counted
//!
//! - Brackets open at once, against the depth a parse tree is walked
//!   ([`Openers`]).
//! - The here-documents one POSIX line starts ([`MAX_HEREDOCS`]).
//! - The pipes of one POSIX pipeline and of the whole line ([`MAX_PIPES`],
//!   [`MAX_LINE_PIPES`]), and cmd's `&` and `|` ([`MAX_CMD_SEPARATORS`]).
//!
//! # What is skipped as literal text
//!
//! Text the shell surely reads as a literal is not counted. Nothing in it is a
//! command.
//!
//! - In a POSIX shell, a single-quoted string: `'…'` and `$'…'`.
//! - In a POSIX shell, the body of a here-document, when all three hold:
//!   - Its delimiter is quoted (`<<'EOF'`), or is a plain name and the body
//!     holds no `$(`, backquote or backslash.
//!   - The body does not start with a backslash. While its lines start with
//!     one, the bash grammar reads them as code (see
//!     [`Heredoc::literal`](posix_literals::Heredoc::literal)).
//!   - The body ends at a line that is the delimiter and nothing else. The
//!     grammar ends it at a line that starts with the delimiter, after leading
//!     blanks, and reads the rest as code (see
//!     [`Heredoc::body_end`](posix_literals::Heredoc::body_end)).
//! - In cmd, a string quoted on one line.
//!
//! One walk over the text finds these literals. It keeps track of double
//! quotes, escapes, comments and brackets. A command substitution (`$( … )`)
//! is walked as code up to the `)` that closes it, in a double-quoted string or
//! not. A `<<` in arithmetic (`(( … ))`, `$(( … ))`, `$[ … ]`) is a shift, not
//! a here-document.
//!
//! # When the walk stops skipping
//!
//! At anything it cannot follow for sure, the walk counts all the rest of the
//! text:
//!
//! - a backquote in double quotes;
//! - a quote or a here-document that is not closed;
//! - a here-document delimiter with an expansion;
//! - a `case` inside brackets, whose patterns close with a `)` that opened
//!   nothing.
//!
//! A mistake can only count more.

mod cmd_literals;
mod pipelines;
mod posix_literals;

use milo_guards_core::reasons::TOO_DEEP;

use crate::unit::MAX_TREE_DEPTH;
use crate::Shell;
use cmd_literals::cmd;
use pipelines::{Openers, Pipelines};
use posix_literals::{code_lines, posix};

/// The most here-documents a POSIX script may start on one line before it is
/// not read: the bash grammar holds each until the line ends and takes time
/// that grows with the square of how many are waiting (a second, at the
/// length limit), and no real script starts this many on a line. Here-
/// documents on lines of their own that follow a command (`cat <<A` and a
/// line break, repeated) cost no more than the text does, and here-strings
/// (`<<<`) are not here-documents.
const MAX_HEREDOCS: usize = 256;

/// The most `&`, and the most `|`, a cmd line may hold before it is not
/// read: cmd's grammar nests a chain one level for each, so a line past
/// the depth the walk goes is unreadable whatever else it holds, and its
/// grammar takes time that grows with the square of the chain to find that
/// out (seconds, at the length limit).
const MAX_CMD_SEPARATORS: usize = MAX_TREE_DEPTH;

/// The most pipes (`|`, not `||`) one POSIX pipeline may hold outside
/// quotes before the line is not read: the bash grammar takes time and
/// memory that grow with the square of the stages of a pipeline that ends in
/// an error (`a|` repeated to the length limit takes 20 to 30 seconds in a
/// release build, and `\||`, which is the same pipeline, 4 GB), and no real
/// pipeline has this many stages. A pipeline ends at `;`, `&`, `&&`, `||` and
/// a line break that does not follow a `|`, each as an operator (the `;` and
/// `&` of `\;` and `\&` end nothing, and the `|` after a `\|` is a pipe, not
/// the second of a `||`; the `&` after a `\|`, `\<` or `\>` is no redirect, and a
/// line break after an even run of backslashes is a line break, not a joined
/// line), so a line
/// may hold many short ones (a script of 450 `grep x f | wc -l`); a list in
/// brackets (`( … )`, `$( … )`, `{ … }`) is part of the pipeline around it,
/// whose pipes it adds to. A `|` in a double-quoted string or a comment is
/// text (a table in a pull request's body) and is not counted.
const MAX_PIPES: usize = MAX_TREE_DEPTH;

/// The most pipes a POSIX line may hold in all, its scripts (`bash -c '…'`)
/// included, whatever pipelines they make. They are counted as [`MAX_PIPES`]
/// counts them, but for a `|` a backslash escapes (a word to the grammar) and
/// the body of a here-document past the lines the grammar reads as code (text
/// to it, which a table or a log written through `cat <<'EOF'` is full of).
/// Each stage is a command the line has to judge, and the grammar takes about
/// twice as long over a stage as over a command that ends in `;`, so a line
/// of pipelines each under [`MAX_PIPES`] still took just over a quarter of a
/// second at the length limit (`echo ` and `a|` three hundred times and `a;`,
/// repeated: 0.29 s; `a|` twenty times and `a&`, repeated: 0.27 s). With this
/// many, such a line takes under a fifth of a second; no real line has so
/// many (the most of the everyday ones is five, and a script of 450
/// `grep x f | wc -l` has 450).
const MAX_LINE_PIPES: usize = 4096;

/// Whether the grammar of `shell` would take too long over `text`, and why,
/// found by counting bytes without parsing, outside the literals the module
/// comment names:
///
/// - more brackets opened, with none closed in between, than a parse tree
///   is walked deep: the line is unreadable whatever the grammar makes of
///   it, and the grammars take seconds to find that out at the length limit
///   (see [`Openers`]);
/// - in cmd, more `&`, or more `|`, than [`MAX_CMD_SEPARATORS`] (`&&` and
///   `||` count once);
/// - in a POSIX shell, more here-documents started on one line (a `\` before
///   the line break continues it) than [`MAX_HEREDOCS`], and more pipes in
///   one pipeline, outside double quotes, than [`MAX_PIPES`], or more in
///   all than [`MAX_LINE_PIPES`]: `piped` is how many the line's scripts
///   read before this one held, and has this one's added.
pub(crate) fn over_pre_parse_limit(
    text: &str,
    shell: Shell,
    piped: &mut usize,
) -> Option<&'static str> {
    let mut pipelines = Pipelines {
        command: true,
        total: *piped,
        ..Pipelines::default()
    };
    let found = count(text, shell, &mut pipelines);
    *piped = pipelines.total;
    found
}

/// [`over_pre_parse_limit`] with the pipes of `pipelines` counted into it.
fn count(text: &str, shell: Shell, pipelines: &mut Pipelines) -> Option<&'static str> {
    let counted = match shell {
        Shell::Posix => posix(text.as_bytes()),
        Shell::Cmd => cmd(text.as_bytes()),
        Shell::PowerShell => Counted::raw(text.as_bytes()),
    };
    let bytes = counted.bytes.as_slice();
    let mut openers = Openers::default();
    let mut heredocs = 0_usize;
    let (mut ands, mut pipes) = (0_usize, 0_usize);
    // How many `<` in a row end just before `at`, and whether the `&` or `|`
    // just before it was the second of a pair.
    let (mut run, mut paired) = (0_usize, false);
    // A line break after the text settles a run of `<` at its end.
    for (at, byte) in bytes
        .iter()
        .copied()
        .chain(std::iter::once(b'\n'))
        .enumerate()
    {
        if shell == Shell::Posix
            && counted.code(at)
            && pipelines.too_many(bytes, at, !counted.body(at))
        {
            return Some("chains too many commands to read");
        }
        if byte == b'<' {
            run += 1;
            continue;
        }
        // `<<EOF` starts a here-document, `<<<` a here-string; more than
        // three in a row is noise, which counts.
        if shell == Shell::Posix && (run == 2 || run >= 4) {
            heredocs += 1;
            if heredocs > MAX_HEREDOCS {
                return Some("starts too many here-documents to read");
            }
        }
        run = 0;
        if openers.too_deep(bytes, at, shell) {
            return Some(TOO_DEEP);
        }
        match byte {
            b'\n' if at == 0 || bytes[at - 1] != b'\\' => heredocs = 0,
            b'&' | b'|' if shell == Shell::Cmd => {
                // The second of two the same is part of `&&` or `||`.
                let second = !paired && at >= 1 && bytes[at - 1] == byte;
                paired = second;
                if !second {
                    let count = if byte == b'&' { &mut ands } else { &mut pipes };
                    *count += 1;
                    if *count > MAX_CMD_SEPARATORS {
                        return Some("chains too many commands to read");
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// A text as the counts read it.
struct Counted {
    /// The bytes counted: the text, with each literal skipped left as one
    /// `x` (so the words beside it stay apart), and each here-document body
    /// skipped left out.
    bytes: Vec<u8>,
    /// What each byte is.
    kinds: Vec<Kind>,
}

/// What a byte of a POSIX script is, to the count of pipes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Code,
    /// In the body of a here-document that is counted as code (see
    /// [`Heredoc::literal`]) past the lines the grammar reads as code, which
    /// it reads as the body: counted as code for a pipeline, but its pipes
    /// are no work for the grammar, so they are not counted for the line.
    Body,
    /// In a double-quoted string, where a `|` is text.
    Text,
    /// In a comment.
    Comment,
}

impl Counted {
    fn raw(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.to_vec(),
            kinds: vec![Kind::Code; bytes.len()],
        }
    }

    fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
            kinds: Vec::with_capacity(capacity),
        }
    }

    fn push(&mut self, byte: u8, kind: Kind) {
        self.bytes.push(byte);
        self.kinds.push(kind);
    }

    fn extend(&mut self, bytes: &[u8], kind: Kind) {
        self.bytes.extend_from_slice(bytes);
        self.kinds.resize(self.bytes.len(), kind);
    }

    /// Whether the byte at `at` is code.
    fn code(&self, at: usize) -> bool {
        matches!(self.kinds.get(at), Some(Kind::Code | Kind::Body))
    }

    /// Whether the byte at `at` is the text of a here-document body counted
    /// as code (see [`Kind::Body`]).
    fn body(&self, at: usize) -> bool {
        self.kinds.get(at) == Some(&Kind::Body)
    }

    /// The body of a here-document counted as code, as the grammar reads it:
    /// the lines it reads as code are code, and the rest is [`Kind::Body`].
    fn heredoc_body(&mut self, body: &[u8]) {
        let code = code_lines(body);
        self.extend(&body[..code], Kind::Code);
        self.extend(&body[code..], Kind::Body);
    }

    /// Everything from `at` on counted, and the walk over: what comes next
    /// cannot be followed for sure.
    fn rest(mut self, bytes: &[u8], at: usize) -> Self {
        self.extend(bytes.get(at..).unwrap_or_default(), Kind::Code);
        self
    }
}

#[cfg(test)]
mod tests;
