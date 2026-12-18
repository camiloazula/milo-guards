//! What only the shell guard's own tests read, behind the `__testing` feature.
//!
//! Its tests turn it on (the crate's dev-dependency on itself). So does the
//! repository's `tools/grammar-check`, which is never published. It is not
//! part of the API and not for callers. It is hidden from the docs, and may
//! change or go without notice. Nothing here changes what the guard does or
//! answers. It reads what the guard keeps anyway.

use crate::unit::Parsed;
use crate::{Assessment, JudgedLine, Paths, Purpose, Shell};

/// How many times its parsed text a line's lexers may be handed.
///
/// The parsed text is the bytes the grammars parse for the line.
///
/// It comes on top of [`MAX_LEXED_BASE`]. Past it the line is stopped and
/// unreadable ("takes too long to read").
pub const MAX_LEXED: usize = crate::unit::MAX_LEXED;

/// The bytes the grammars' lexers may be handed for any line.
///
/// A line may be handed this many bytes plus [`MAX_LEXED`] times its text.
pub const MAX_LEXED_BASE: usize = crate::unit::MAX_LEXED_BASE;

/// The most bytes a grammar is handed at once.
///
/// It is handed more only to end where a character does. A parse sees that
/// it is past [`MAX_LEXED`] only after the piece that took it there.
pub const LEXED_PIECE: usize = crate::unit::LEXED_PIECE;

/// What the grammars read for a line, and what the guard answered for it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Lexed {
    /// The bytes the grammars' lexers were handed for the line.
    ///
    /// It counts bytes handed again or for the first time. It is the count
    /// [`MAX_LEXED`] holds a line to. It depends on the line, the shell and the
    /// paths only, so it is the same number on every machine.
    pub handed: usize,
    /// The bytes of text the grammars parsed for the line.
    ///
    /// They are the line, and the scripts and inline code in it.
    pub parsed: usize,
    /// What [`crate::judge`] answers for the line, from the same read.
    pub answer: Assessment,
    /// What the reader of the line's inline code did.
    ///
    /// The reader works within the one budget every reading of it shares. It is
    /// `None` when the line holds no code it read.
    #[cfg(feature = "inline")]
    pub reader: Option<milo_guards_code::testing::Work>,
}

/// How the grammar read a line itself, before any rule.
///
/// The tool in `tools/grammar-check` holds this against how the real shells
/// parse the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Grammar {
    /// The grammar read the line with no error.
    Whole,
    /// The grammar read the line with an error, and a quoted reading had none.
    ///
    /// The guard read the line again with its PowerShell words that are a
    /// variable and a path (`$HOME/notes.txt`) in double quotes, as
    /// PowerShell reads them. That reading had no error, and every word it
    /// quoted is an argument of a command. So the guard reads the line in
    /// full, and does not answer `unreadable` for it.
    Quoted,
    /// The grammar read it with an error.
    ///
    /// So the guard answers `unreadable` ("cannot be read in full").
    Error,
    /// The line was never handed to its grammar.
    ///
    /// It was too long, too tangled, or past a budget. The guard answers
    /// `unreadable` (or `unknown`).
    NotRead,
}

impl Grammar {
    /// Whether the guard read the line in full.
    ///
    /// It did when the grammar read it with no error ([`Grammar::Whole`]), or
    /// with its variable paths quoted ([`Grammar::Quoted`]). A line it does not
    /// read in full is `unreadable`, never safe.
    #[must_use]
    pub const fn read_in_full(self) -> bool {
        matches!(self, Self::Whole | Self::Quoted)
    }
}

/// Reads `line` as [`crate::judge`] does, and says how the grammar read the line itself.
///
/// It shows the first parse of the text at depth 0 in the line's first read,
/// never a script nested in it. It comes after the guard's own preparation of
/// the line: continuations joined, PowerShell's spellings made ASCII.
///
/// The guard reads some lines again, such as one that makes a PowerShell
/// drive, or turns `extendedglob` on before a body. That parses the same
/// text again. What is given is the first read's, the one every later read
/// starts from.
#[must_use]
pub fn grammar(line: &str, shell: Shell, paths: &Paths) -> Grammar {
    match JudgedLine::new(line, shell, paths, Purpose::Judge)
        .split
        .grammar()
    {
        Some(Parsed::Whole) => Grammar::Whole,
        Some(Parsed::Quoted) => Grammar::Quoted,
        Some(Parsed::Error) => Grammar::Error,
        None => Grammar::NotRead,
    }
}

/// Reads `line` as [`crate::judge`] does, and says what its grammars' lexers
/// were handed for it.
///
/// The count is of the line's last read. A line read again, as a PowerShell
/// line that makes a drive is, counts afresh each time.
#[must_use]
pub fn lexed(line: &str, shell: Shell, paths: &Paths) -> Lexed {
    let judged_line = JudgedLine::new(line, shell, paths, Purpose::Judge);
    let (handed, parsed) = judged_line.split.lexed_bytes();
    #[cfg(feature = "inline")]
    let reader = judged_line
        .split
        .inline_reader()
        .map(milo_guards_code::testing::spent);
    Lexed {
        handed,
        parsed,
        answer: judged_line.judged.found.into_iter().collect(),
        #[cfg(feature = "inline")]
        reader,
    }
}

/// What [`crate::locate`] gives a line, and the work it took.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Ranges {
    /// What [`crate::locate`] answers for the line, from the same read.
    pub located: Vec<crate::Located>,
    /// The steps the walk and the ranges took.
    ///
    /// They count the words it kept, the pieces of its maps, and the arguments
    /// it read for where a script comes from, one for each finding. It depends
    /// on the line, the shell and the paths only.
    pub work: usize,
    /// The bytes of text the grammars parsed for the line (see
    /// [`Lexed::parsed`]).
    pub parsed: usize,
}

/// Reads `line` as [`crate::locate`] does, and says the work it took.
#[must_use]
pub fn ranges(line: &str, shell: Shell, paths: &Paths) -> Ranges {
    let judged_line = JudgedLine::new(line, shell, paths, Purpose::Locate);
    let (located, work) = crate::located::counted(line, &judged_line);
    let (_, parsed) = judged_line.split.lexed_bytes();
    Ranges {
        located,
        work,
        parsed,
    }
}
