//! How a text is parsed with its grammar, within the line's budgets.
//!
//! A grammar whose recoveries are counted runs first without its log, then
//! again with it when the quiet run does not read the text whole.

use std::borrow::Cow;
use std::rc::Rc;

use milo_guards_core::reasons::TAKES_TOO_LONG;

use super::driver::without_nul;
use super::limits::{
    Recovery, LEXED_PIECE, MAX_LEXED, MAX_LEXED_BASE, MAX_QUIET, MAX_RECOVERIES, MAX_SCANNED,
    MAX_SCANNED_BASE,
};
use super::split::Split;
use crate::Rule;

/// Parses `text` with `language`.
///
/// The answer is:
/// - `None` and a finding when the parser gives nothing back or reads past
///   its budget. The budget is [`MAX_LEXED`], and for a grammar whose
///   recoveries are counted also [`MAX_RECOVERIES`] and [`MAX_SCANNED`].
/// - the tree and a finding when part of the tree is an error;
/// - the tree alone otherwise.
///
/// A grammar whose recoveries are counted is first run without its log. It
/// runs for as many of the line's steps as [`MAX_QUIET`] leaves. A text it
/// reads whole in them with no error is read as fast as the grammar reads.
/// Such a text started no recovery, since a recovery leaves an error or a
/// missing node in the tree. Any other text is read again from its start
/// with the log kept. So what is counted is what the log of the whole parse
/// says, and the quiet run only adds the steps it was allowed.
pub(crate) fn parse(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
) -> Option<tree_sitter::Tree> {
    parse_reporting(split, text, language, recovery, TreeError::Report)
}

/// Parses as [`parse`] does, but leaves an error in the tree to its caller.
///
/// The caller tells whether the tree is read in full another way (see
/// [`not_read_in_full`]). Every other finding is made as `parse` makes it.
pub(crate) fn parse_unreported(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
) -> Option<tree_sitter::Tree> {
    parse_reporting(split, text, language, recovery, TreeError::LeaveToCaller)
}

/// How the grammar read a line itself, as `testing::grammar` gives it.
#[cfg(feature = "__testing")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Parsed {
    /// The first reading had no error.
    Whole,
    /// The first reading had an error, and a quoted reading had none.
    ///
    /// The reading again put the line's variable paths in double quotes, every
    /// word quoted a command's argument.
    Quoted,
    /// The first reading had an error, and the line stays unreadable.
    Error,
}

/// Notes the finding for a tree with an error in it.
///
/// The line is not read in full.
pub(crate) fn not_read_in_full(split: &mut Split) {
    split.problem(Rule::Unreadable, "cannot be read in full", None);
}

/// Whether a parse reports an error in the tree itself, or leaves it.
///
/// It leaves the error to its caller.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TreeError {
    /// The parse makes the finding (see [`not_read_in_full`]).
    Report,
    /// The caller makes it, when the tree is not read in full another way.
    LeaveToCaller,
}

/// What the line's parse budgets allow, given every byte it has parsed.
struct Budgets {
    /// The bytes the grammar may lex.
    lexed: usize,
    /// The characters its scanner may read.
    scanned: usize,
}

/// What a quiet run of the grammar (see [`parse`]) came to.
enum QuietRun {
    /// It read the text whole, with no error.
    Whole(tree_sitter::Tree),
    /// It spent the budget: the finding is made.
    Over,
    /// The text is to be read again with the log kept.
    Again,
}

fn parse_reporting(
    split: &mut Split,
    text: &str,
    language: &tree_sitter::Language,
    recovery: Recovery,
    errors: TreeError,
) -> Option<tree_sitter::Tree> {
    let text = grammar_text(split, text, language);
    let text = text.as_ref();
    let budgets = budgets_left(split, text.len())?;
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(language).is_err() {
        split.problem(Rule::Unreadable, "cannot be read", None);
        return None;
    }
    if recovery == Recovery::Counted {
        match quiet_parse(split, &mut parser, text, &budgets) {
            QuietRun::Whole(tree) => return Some(tree),
            QuietRun::Over => return None,
            QuietRun::Again => {}
        }
    }
    logged_parse(split, &mut parser, text, &budgets, recovery, errors)
}

/// Returns the text the grammar is handed for `text`.
fn grammar_text<'a>(
    split: &mut Split,
    text: &'a str,
    language: &tree_sitter::Language,
) -> Cow<'a, str> {
    // A grammar's scanner reads a NUL as the end of its input, and stops
    // there inside quotes. A line with one is unreadable already
    // (`controlled`). The grammar is handed another character in its place,
    // so what follows it is still read. A shell fed the line drops a
    // NUL. So one that starts or ends a word, or stands by a space, is a
    // space. One inside a word is a `,`, which keeps the word whole. The
    // walk reads the text as written.
    if text.contains('\0') {
        let stood = without_nul(text);
        Cow::Owned(host_safe_text(split, &stood, language).into_owned())
    } else {
        host_safe_text(split, text, language)
    }
}

/// Adds the `len` bytes about to be parsed to the line's count.
///
/// It tells what the budgets allow. Once one is spent it gives `None`, with the
/// finding made.
fn budgets_left(split: &mut Split, len: usize) -> Option<Budgets> {
    // The budgets are the line's, shared by every script and piece of code
    // in it, so a line that starts many cannot spend them many times over.
    split.work.parsed_bytes = split.work.parsed_bytes.saturating_add(len);
    let budgets = Budgets {
        lexed: MAX_LEXED
            .saturating_mul(split.work.parsed_bytes)
            .saturating_add(MAX_LEXED_BASE),
        scanned: MAX_SCANNED
            .saturating_mul(split.work.parsed_bytes)
            .saturating_add(MAX_SCANNED_BASE),
    };
    // A budget an earlier parse of the line spent is checked only as the
    // grammar reads. A grammar starts its first recovery from an error in
    // full before it reads again. So each later script with an error would
    // pay for one recovery, with no limit but the length of the line. So a
    // parse starts only while every budget is left.
    if split.work.lexed_bytes > budgets.lexed
        || split.work.scanned_chars > budgets.scanned
        || split.work.recoveries > MAX_RECOVERIES
    {
        split.problem(Rule::Unreadable, TAKES_TOO_LONG, None);
        return None;
    }
    Some(budgets)
}

/// Runs the grammar on `text` without its log, for as many steps as
/// [`MAX_QUIET`] leaves.
fn quiet_parse(
    split: &mut Split,
    parser: &mut tree_sitter::Parser,
    text: &str,
    budgets: &Budgets,
) -> QuietRun {
    let quiet = MAX_QUIET.saturating_sub(split.work.quiet_reports);
    if quiet == 0 {
        return QuietRun::Again;
    }
    let budget = budgets.lexed.saturating_sub(split.work.lexed_bytes);
    let run = parse_once(parser, text, budget, Log::Quiet(quiet));
    split.work.quiet_reports = split.work.quiet_reports.saturating_add(run.steps);
    split.work.lexed_bytes = split.work.lexed_bytes.saturating_add(run.lexed);
    match run.tree {
        Some(tree) if !tree.root_node().has_error() => return QuietRun::Whole(tree),
        _ if run.over => {
            split.problem(Rule::Unreadable, TAKES_TOO_LONG, None);
            return QuietRun::Over;
        }
        _ => {}
    }
    // Read again from the start, not from where the quiet run stopped.
    parser.reset();
    QuietRun::Again
}

/// Runs the grammar on `text` with the log `recovery` asks for.
///
/// It counts what the grammar spent.
fn logged_parse(
    split: &mut Split,
    parser: &mut tree_sitter::Parser,
    text: &str,
    budgets: &Budgets,
    recovery: Recovery,
    errors: TreeError,
) -> Option<tree_sitter::Tree> {
    let logged = match recovery {
        Recovery::Counted => Log::Counted {
            scan: budgets.scanned.saturating_sub(split.work.scanned_chars),
            recoveries: MAX_RECOVERIES.saturating_sub(split.work.recoveries),
        },
        Recovery::Cheap => Log::Off,
    };
    let budget = budgets.lexed.saturating_sub(split.work.lexed_bytes);
    let run = parse_once(parser, text, budget, logged);
    split.work.lexed_bytes = split.work.lexed_bytes.saturating_add(run.lexed);
    split.work.scanned_chars = split.work.scanned_chars.saturating_add(run.scanned);
    split.work.recoveries = split.work.recoveries.saturating_add(run.recoveries);
    if run.over {
        split.problem(Rule::Unreadable, TAKES_TOO_LONG, None);
        return None;
    }
    if let Some(tree) = run.tree {
        if errors == TreeError::Report && tree.root_node().has_error() {
            not_read_in_full(split);
        }
        Some(tree)
    } else {
        split.problem(Rule::Unreadable, "cannot be read", None);
        None
    }
}

/// Returns the text a grammar is handed for `text`, safe from the host's C library.
///
/// It holds no character the host's C library may class one way on one system
/// and another way on the next.
fn host_safe_text<'a>(
    split: &mut Split,
    text: &'a str,
    language: &tree_sitter::Language,
) -> Cow<'a, str> {
    // A grammar's scanner asks the host's C library whether a character past
    // ASCII is a space or a letter, and the libraries disagree. So the
    // grammar is handed none of them (see [`crate::words::host_char_classes`]). Each
    // is written as ASCII or as a letter of the same length. A text that
    // holds one where a scanner asks is `unknown`. So is one that holds an
    // ASCII control some library classes as a space (U+001C to U+001F). The
    // walk reads the text as written.
    let posix = *language == tree_sitter_bash::LANGUAGE.into();
    if text.is_ascii() && !(posix && crate::words::host_char_classes::holds_control_blank(text)) {
        Cow::Borrowed(text)
    } else if posix {
        match crate::words::host_char_classes::posix_varies(text) {
            crate::words::host_char_classes::Varies::No => {
                crate::words::host_char_classes::posix_stand_in(text)
            }
            crate::words::host_char_classes::Varies::Unknown => {
                split.problem(Rule::Unknown, crate::words::host_char_classes::VARIES, None);
                crate::words::host_char_classes::posix_stand_in(text)
            }
            // A text the grammar would read as another is never safe. But
            // what the line does beside the here-document is still found, so
            // it is read all the same. A blank is read as a space where it may
            // end the delimiter, so the lines after the document are code.
            crate::words::host_char_classes::Varies::Unreadable => {
                split.problem(Rule::Unreadable, "cannot be read in full", None);
                crate::words::host_char_classes::posix_stand_in_spaced(text)
            }
        }
    } else if *language == tree_sitter_powershell::LANGUAGE.into() {
        crate::words::host_char_classes::powershell_stand_in(text)
    } else {
        Cow::Borrowed(text)
    }
}

/// How one run of a grammar over a text is watched (see [`parse`]).
#[derive(Clone, Copy)]
enum Log {
    /// No log, and no steps counted: cmd's grammar.
    Off,
    /// No log, for at most this many of the grammar's progress reports.
    ///
    /// See [`MAX_QUIET`]. The run stops at an error.
    Quiet(usize),
    /// The log kept, and the run stopped past these counts.
    ///
    /// The counts are of the characters its lexer moves over and of the
    /// recoveries it starts.
    Counted { scan: usize, recoveries: usize },
}

/// What one run of a grammar over a text read and found.
struct GrammarRun {
    tree: Option<tree_sitter::Tree>,
    /// Whether it read past a budget.
    ///
    /// The budget is of the bytes it was handed or of what the log counted. The
    /// steps of a quiet run are not one, since they only end it.
    over: bool,
    lexed: usize,
    scanned: usize,
    recoveries: usize,
    /// The reports of its progress a quiet run took.
    steps: usize,
}

/// Runs `parser` over `text` once, handed at most `budget` bytes and watched
/// as `log` sets.
fn parse_once(parser: &mut tree_sitter::Parser, text: &str, budget: usize, log: Log) -> GrammarRun {
    use std::cell::Cell;
    let (scan_budget, recovery_budget) = match log {
        Log::Counted { scan, recoveries } => (scan, recoveries),
        Log::Off | Log::Quiet(_) => (usize::MAX, usize::MAX),
    };
    // What the grammar's log has said so far: the characters its lexer moved
    // over, and the recoveries from an error it started.
    let logged = Rc::new([Cell::new(0_usize), Cell::new(0_usize)]);
    if let Log::Counted { .. } = log {
        count_log(parser, Rc::clone(&logged));
    }
    // The bytes handed to the grammar so far.
    let lexed = Cell::new(0_usize);
    let over = || {
        lexed.get() > budget || logged[0].get() > scan_budget || logged[1].get() > recovery_budget
    };
    let mut read = |at: usize, _: tree_sitter::Point| -> &[u8] {
        // Past a budget the text ends here. So a lexer that reads on to the
        // end of the line at every token stops at once. It does not wait for
        // the next look the parser takes at its progress.
        if over() {
            lexed.set(lexed.get().saturating_add(1));
            return &[];
        }
        let piece = piece_at(text, at);
        lexed.set(lexed.get().saturating_add(piece.len().max(1)));
        piece
    };
    // The reports a quiet run took, and whether it may take another.
    let steps = Cell::new(0_usize);
    let mut progress = |state: &tree_sitter::ParseState| {
        let quiet_over = match log {
            Log::Quiet(allowed) => {
                steps.set(steps.get().saturating_add(1));
                state.has_error() || steps.get() > allowed
            }
            Log::Off | Log::Counted { .. } => false,
        };
        if quiet_over || over() {
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    };
    let options = tree_sitter::ParseOptions::new().progress_callback(&mut progress);
    let tree = parser.parse_with_options(&mut read, None, Some(options));
    if let Log::Counted { .. } = log {
        parser.set_logger(None);
    }
    GrammarRun {
        tree,
        over: over(),
        lexed: lexed.get(),
        scanned: logged[0].get(),
        recoveries: logged[1].get(),
        steps: steps.get(),
    }
}

/// Sets the grammar's logger to count its work into `logged`.
///
/// It counts the characters its lexer moves over, and the recoveries from an
/// error it starts.
fn count_log(parser: &mut tree_sitter::Parser, logged: Rc<[std::cell::Cell<usize>; 2]>) {
    parser.set_logger(Some(Box::new(move |kind, message: &str| {
        let at = match kind {
            tree_sitter::LogType::Lex => 0,
            tree_sitter::LogType::Parse if message.starts_with("resume version") => 1,
            tree_sitter::LogType::Parse => return,
        };
        logged[at].set(logged[at].get().saturating_add(1));
    })));
}

/// Returns the piece of `text` the grammar is handed from `at`.
///
/// It is a piece at a time, ending where a character does: the lexer asks
/// again past each piece, and whenever it goes back before one.
fn piece_at(text: &str, at: usize) -> &[u8] {
    let bytes = text.as_bytes();
    let end = (at.saturating_add(LEXED_PIECE)..=bytes.len())
        .find(|end| text.is_char_boundary(*end))
        .unwrap_or(bytes.len());
    bytes.get(at..end).unwrap_or_default()
}
