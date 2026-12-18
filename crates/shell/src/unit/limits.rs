//! The bounds on what a line may make the guard read.
//!
//! They bound how deep, how long and how often. Past them the line is
//! unreadable, and so risky.

/// How deep shells may start shells before the line is too nested to read.
///
/// An example is `bash -c "sh -c '…'"`.
pub(crate) const MAX_DEPTH: usize = 8;

/// How deep a parse tree is walked before the line is too nested to read.
///
/// Walking deeper would risk overflowing the stack.
pub(crate) const MAX_TREE_DEPTH: usize = 400;

/// How many of the line's levels may be above inline code that is read.
///
/// See [`MAX_TREE_DEPTH`]. The code reader walks its own tree, up to as many
/// levels again, with the line's frames under it.
#[cfg(feature = "inline")]
pub(crate) const MAX_LEVELS_ABOVE_CODE: usize = MAX_TREE_DEPTH / 4;

/// The longest line read: past it, the line is not read at all.
pub(crate) const MAX_LEN: usize = 64 * 1024;

/// The most nested script text read for one line, in bytes.
///
/// It counts the parts of the line read again too (see [`read_again`]). Past
/// it, the line is unreadable. A nested script is read once for each time the
/// line starts it, so this bounds the work whatever the nesting does. It is a
/// few times the longest line, which a plain line never nears.
pub(super) const MAX_NESTED_READ: usize = 4 * MAX_LEN;

/// How much the grammars' lexers may read for a line before the text is unreadable.
///
/// The budget is [`MAX_LEXED_BASE`] bytes, and [`MAX_LEXED`] times the text
/// parsed for the line (its scripts and inline code too). It is counted in
/// the bytes the grammar is handed, [`LEXED_PIECE`] at a time. So what its
/// lexer reads, again or for the first time, is counted to within a piece.
/// That needs no clock, so the answer is the same on every machine.
///
/// A line a person or an agent writes is read once or twice over. A few
/// shapes are read a few hundred times over a short text, all under a
/// megabyte:
/// - cmd's chain of 400 commands;
/// - cmd's brackets 400 deep;
/// - a here-document after a long group.
///
/// The noise that stalls a grammar goes back over the rest of the line at
/// every token. It reads gigabytes at the length limit, and a lexer reads a
/// megabyte in a few milliseconds.
pub(crate) const MAX_LEXED: usize = 32;

/// See [`MAX_LEXED`].
pub(crate) const MAX_LEXED_BASE: usize = 4 * 1024 * 1024;

/// The most bytes the grammar is handed at once.
///
/// It is handed more only to end where a character does. See [`MAX_LEXED`].
pub(crate) const LEXED_PIECE: usize = 256;

/// How often the POSIX and PowerShell grammars may start to recover from an error.
///
/// Past this many starts in a line, the parse is stopped and the line is
/// unreadable. The count is what the grammar's log says (`resume version`,
/// see [`Recovery::Counted`]).
///
/// Each start tries every token the grammar knows as a missing one, with every
/// reduction that token allows. Each start takes up to some tens of
/// microseconds in PowerShell, whose grammar has hundreds of tokens and a dozen
/// levels of expression. So noise that recovers at every token (`${a}` or `1 2
/// ` repeated) took half a second at the length limit. It read no more text,
/// and took no more steps, than a plain line.
///
/// A line with any error is unreadable already; past this many only the
/// findings beside the errors are lost. A line people write recovers a few
/// times, if at all.
pub(super) const MAX_RECOVERIES: usize = 256;

/// How far a line's parses may go without the log that counts recoveries.
///
/// It is counted in the reports of progress the POSIX and PowerShell
/// grammars make, one each 100 steps of the parser (see [`parse`]). The log
/// has an entry for each character and each step. It made the lines that
/// read the same 30 to 70 per cent slower. A line people write takes a few
/// hundred steps, and one of some kilobytes fits.
///
/// Without the log nothing counts recoveries. So these steps are what noise
/// can cost before the log is kept. Each step recovers from an error at most
/// a few times. The noisiest measured, PowerShell's `1 2 ` and `-a `
/// repeated, took about 0.4 ms for each 100 steps. So these take at most
/// some tens of milliseconds. The run also stops at the first report that
/// says the parse is in error.
pub(super) const MAX_QUIET: usize = 32;

/// How many characters a counted grammar's lexer may move over for a line.
///
/// This holds for the grammars whose recoveries are counted. Past it, the
/// parse is stopped and the line is unreadable. The budget is
/// [`MAX_SCANNED_BASE`], and [`MAX_SCANNED`] times the text parsed for the
/// line. The count is what the grammar's log says: one entry for each
/// character the lexer moves over, again or for the first time.
///
/// The log that counts recoveries makes each character dearer to read. So
/// these grammars are held to less than what [`MAX_LEXED`] allows. Their
/// real shapes move over a few times the text at most (a double-quoted `${`
/// 400 deep, 160 KiB). Noise that goes back over the rest of the line at
/// every token moves over gigabytes.
pub(super) const MAX_SCANNED: usize = 4;

/// See [`MAX_SCANNED`].
pub(super) const MAX_SCANNED_BASE: usize = 512 * 1024;

/// Whether the grammar a text is parsed with has its error recoveries counted.
///
/// See [`MAX_RECOVERIES`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recovery {
    /// cmd's grammar: it has few tokens and recovers in microseconds.
    ///
    /// What makes it slow is its lexer going back over the line, which
    /// [`MAX_LEXED`] stops. The log that counts would make every character it
    /// reads several times dearer. Its real shapes read hundreds of times
    /// their text (a chain of 400 commands). So the log is not kept.
    Cheap,
    /// The POSIX and PowerShell grammars, which count their work.
    ///
    /// The parse keeps the grammar's log, and counts the recoveries it starts
    /// and the characters its lexer moves over. It stops past
    /// [`MAX_RECOVERIES`] or [`MAX_SCANNED`].
    Counted,
}

/// The most folders a redirect is placed from for the moving calls it covers.
///
/// The calls are to functions that move the line. Each folder is a place
/// the redirect is judged from. A line that calls more than this many under
/// one redirect, each from another folder, is unknown. It is not read from
/// them all.
pub(super) const MAX_CALL_STARTS: usize = 32;

/// The most other folders the line is kept as maybe being in.
///
/// See [`Locations::elsewhere`]. Each is a folder a run of a file the line
/// wrote is judged from. Past this many the line may be anywhere, so such a
/// run is unknown.
pub(super) const MAX_ELSEWHERE: usize = 8;

/// The longest spelling of the line's folder that is followed, in bytes.
///
/// The spelling is the `cd`s joined (`a/b/../c`). The constant
/// [`MAX_DIR_PARTS`] bounds it in separators. Every path the rules read after a
/// `cd` is read from that folder, so its length is paid once for each. A line
/// that went one folder down at every `cd` would pay for all its `cd`s again at
/// every path.
///
/// A spelling past either limit is folded as a `cd` folds it. Each `..` after a
/// name is taken off with the name (`a/../a/..` is `.`). So going down and back
/// up costs nothing. The folder is dynamic when the spelling is past either
/// limit still. The same holds when a `cd` may have followed a link physically
/// (`cd -P`, `cd link/../etc`).
///
/// 1,024 bytes is the longest path macOS opens (`PATH_MAX`), and no real
/// folder is 128 deep.
pub(super) const MAX_DIR_LEN: usize = 1024;

/// See [`MAX_DIR_LEN`].
pub(super) const MAX_DIR_PARTS: usize = 128;

/// The most moving or redirected functions a line may define.
///
/// These are functions that move the line or whose definition is
/// redirected. A name defined again counts again, kept or replaced. Past
/// this many the line is unknown. Below it, each call is placed from where
/// its function was defined. A line that defines more is not one a person
/// wrote to be read call by call. The limit also bounds what a call has to
/// look through.
pub(super) const MAX_MOVING_FUNCTIONS: usize = 256;

/// The most words the uses of aliases on one line take from the aliases'
/// commands.
///
/// Each use takes the words of the command it runs. The limit is as many as
/// the longest line holds. Past it, a use is not expanded and the line is
/// unreadable. So a long alias used many times is not read again for each
/// use.
pub(crate) const MAX_ALIAS_WORDS: usize = MAX_LEN / 2;

/// The most bodies kept apart for one function or alias name.
///
/// See `Definitions::body`. A name defined again runs the last definition.
/// It runs one of those before it when a later one may not have run. Each
/// body a call may run is followed for the secrets it reads and sends. The
/// bodies before these are kept together, as one range that holds them
/// all. So the work a line can make stays bounded however often it defines
/// one name.
pub(super) const MAX_BODIES: usize = 4;
