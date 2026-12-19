//! What only the reader's own tests read, behind the internal `__testing`
//! feature.
//!
//! Its tests turn it on, through the crate's dev-dependency on itself. It is
//! not part of the API and not for callers: it is hidden from the docs, outside
//! semver, and may change or go without notice. Nothing here changes what the
//! reader does or answers: it reads counts the reader keeps anyway.

use crate::{Language, Reading, Understanding};

/// The longest code the budget's counts were measured to (64 KiB).
///
/// The reader's `MAX_LEN` may not fall below it.
pub const MEASURED_LEN: usize = crate::parse_budget::MEASURED_LEN;

/// How many bytes a budget's parses may cover per progress report.
///
/// The parses may make one report for each this many bytes the budget is made
/// for. Past that they are stopped and the code is not read.
pub const REPORT_BYTES: usize = crate::parse_budget::REPORT_BYTES;

/// The reports any budget may make beside [`REPORT_BYTES`] for each byte.
pub const REPORT_BASE: usize = crate::parse_budget::REPORT_BASE;

/// How many bytes the lexers may be handed per byte of a budget.
///
/// Past that the parse is stopped.
pub const HANDED_BYTES: usize = crate::parse_budget::HANDED_BYTES;

/// The bytes the lexers may be handed for any budget, beside
/// [`HANDED_BYTES`] for each byte.
pub const HANDED_BASE: usize = crate::parse_budget::HANDED_BASE;

/// What a byte handed with the log on counts for.
pub const LOGGED_WEIGHT: usize = crate::parse_budget::LOGGED_WEIGHT;

/// How many reports one parse may make before it keeps the log.
///
/// A parse is first run without it.
pub const MAX_QUIET: usize = crate::parse_budget::MAX_QUIET;

/// The reports the parses of a budget may make without the log in all.
pub const QUIET_IN_ALL: usize = crate::parse_budget::QUIET_IN_ALL;

/// What each byte the lexers move on to takes back of the counted merges.
///
/// The count is of the drops and merges of versions, in thousandths of one.
pub const TANGLE_RATE: usize = crate::parse_budget::TANGLE_RATE;

/// The merges left over the code moved through, past which a parse stops.
///
/// They are the drops and merges of versions.
pub const TANGLE_BASE: usize = crate::parse_budget::TANGLE_BASE;

/// The stars where Python allows none that code may hold before it is not
/// parsed.
pub const MAX_STARS_AFTER_OPERATORS: usize = crate::pre_parse_scan::MAX_STARS_AFTER_OPERATORS;

/// The `await`s before a `/` JavaScript may hold before it is not read.
pub const MAX_AWAITED_SLASHES: usize = crate::pre_parse_scan::MAX_AWAITED_SLASHES;

/// The non-ASCII spaces code may hold outside strings and comments.
///
/// These are spaces a grammar passes over. Past them the code is not read.
pub const MAX_ODD_SPACES: usize = crate::pre_parse_scan::MAX_ODD_SPACES;

/// Returns what the scan of `code` in `language` finds before its parse.
///
/// Each is counted up to one past its bound. The first is how deep its openers
/// nest, up to one past the reader's `MAX_TREE_DEPTH`. The second is its marks
/// of a costly shape: in Python the stars where Python allows none, in
/// JavaScript the `await`s before a `/`. The last is the spaces other than
/// ASCII ones outside its strings and comments, and, in Python, its backticks
/// there.
#[must_use]
pub fn scan(language: Language, code: &str) -> ScanCounts {
    let scanned = scanned(language, code);
    ScanCounts {
        depth: scanned.depth,
        marks: scanned.marks,
        odd_spaces: scanned.odd,
        backticks: scanned.backticks,
    }
}

/// What [`scan`] counts, each up to one past its bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanCounts {
    /// How deep the openers nest.
    pub depth: usize,
    /// The marks of a costly shape: stars in Python, `await`s before a `/`
    /// in JavaScript.
    pub marks: usize,
    /// The spaces other than ASCII ones outside strings and comments.
    pub odd_spaces: usize,
    /// The backticks outside strings and comments, in Python.
    pub backticks: usize,
}

/// Returns the depth and the marks the scan of `code` counts on its bytes
/// alone.
///
/// The code is in `language`.
///
/// The marks are the stars after an operator in Python, and the `await`s
/// before a `/` in JavaScript. Each is counted up to one past its bound.
#[must_use]
pub fn raw(language: Language, code: &str) -> RawCounts {
    let scanned = scanned(language, code);
    RawCounts {
        depth: scanned.raw_depth,
        marks: scanned.raw_marks,
    }
}

/// What [`raw`] counts on the bytes alone, each up to one past its bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawCounts {
    /// How deep the brackets left open nest.
    pub depth: usize,
    /// The stars after an operator in Python, the `await`s before a `/` in
    /// JavaScript.
    pub marks: usize,
}

/// The stars after an operator Python may hold before it is not read.
///
/// They are counted on its bytes alone.
pub const MAX_RAW_STARS: usize = crate::pre_parse_scan::MAX_RAW_STARS;

/// The brackets that may be left open before the code is not read.
///
/// They are counted so that no misreading of the text lowers the count.
pub const MAX_RAW_DEPTH: usize = crate::pre_parse_scan::MAX_RAW_DEPTH;

/// Returns the text of `code` the grammar of `language` is handed.
///
/// Python has its line ends as the interpreter reads them. JavaScript has a
/// hashbang line ended where the language ends it. Ruby is as it is.
#[must_use]
pub fn handed(language: Language, code: &str) -> String {
    match language {
        Language::Python => crate::python::translate_newlines(code),
        Language::JavaScript => crate::javascript::end_hashbang(code),
        Language::Ruby | Language::Perl => code.to_string(),
    }
}

fn scanned(language: Language, code: &str) -> crate::pre_parse_scan::Scanned {
    match language {
        Language::Python => crate::pre_parse_scan::python(code),
        Language::JavaScript => crate::pre_parse_scan::javascript(code),
        #[cfg(feature = "ruby")]
        Language::Ruby => crate::pre_parse_scan::ruby(code),
        #[cfg(not(feature = "ruby"))]
        Language::Ruby => crate::pre_parse_scan::Scanned::default(),
        #[cfg(feature = "perl")]
        Language::Perl => crate::pre_parse_scan::perl(code),
        #[cfg(not(feature = "perl"))]
        Language::Perl => crate::pre_parse_scan::Scanned::default(),
    }
}

/// How many times one parse may choose between the trees of two ways.
pub const MAX_SELECTED: usize = crate::parse_budget::MAX_SELECTED;

/// How many times the parses of a budget may in all.
pub const SELECTED_IN_ALL: usize = crate::parse_budget::SELECTED_IN_ALL;

/// The units of the reader's own work a budget allows, for each byte,
/// beside [`WALK_BASE`].
pub const WALK_BYTES: usize = crate::parse_budget::WALK_BYTES;

/// See [`WALK_BYTES`].
pub const WALK_BASE: usize = crate::parse_budget::WALK_BASE;

/// The bytes of argument lists a budget allows per byte, beside
/// [`LISTED_BASE`].
///
/// The lists are for the calls that start a program.
pub const LISTED_BYTES: usize = crate::parse_budget::LISTED_BYTES;

/// The bytes a word of a list counts at least.
pub const LISTED_WORD: usize = crate::parse_budget::LISTED_WORD;

/// See [`LISTED_BYTES`].
pub const LISTED_BASE: usize = crate::parse_budget::LISTED_BASE;

/// The bytes a reader's worked-out names may take together while it keeps them.
pub const NAMES_KEPT: usize = crate::parse_budget::NAMES_KEPT;

/// The most bytes a grammar is handed at once.
///
/// It is handed more only to end where a character does. A parse sees that it
/// is past [`HANDED_BYTES`] only after the piece that took it there.
pub const PIECE: usize = crate::parse_budget::PIECE;

/// What the readings within one budget did.
///
/// It depends on the code only, so it is the same on every machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Work {
    /// The progress reports tree-sitter made for every parse within the budget.
    ///
    /// It makes one each 100 steps of its parser.
    pub reports: usize,
    /// The reports the parses made without the log, before each was read
    /// again with it.
    pub quiet: usize,
    /// The most the drops and merges of versions left came to.
    ///
    /// They are left over the code moved through.
    pub tangled: usize,
    /// The choices between the trees of two ways, in all.
    pub selected: usize,
    /// The units of the reader's own work.
    pub walked: usize,
    /// The bytes of argument lists built for the calls that start a program.
    pub listed: usize,
    /// The most bytes of names a reader held at once, at most [`NAMES_KEPT`].
    ///
    /// Each name counts with an entry.
    pub names: usize,
    /// The bytes the lexers were handed, again or for the first time.
    ///
    /// Each byte handed with the log on counted [`LOGGED_WEIGHT`] times.
    pub handed: usize,
    /// The parses that met an error and were stopped there.
    pub errors: usize,
    /// The deepest nesting and the costly-shape marks the pre-parse scans
    /// found.
    ///
    /// The scans read the code before its parses, and find its openers nested
    /// and their marks of a costly shape (see [`scan`]).
    pub depth: usize,
    pub marks: usize,
    /// Whether a parse went past a limit and was stopped.
    pub stopped: bool,
}

impl From<crate::parse_budget::Spent> for Work {
    fn from(spent: crate::parse_budget::Spent) -> Self {
        Self {
            reports: spent.reports,
            quiet: spent.quiet,
            tangled: spent.tangled,
            selected: spent.selected,
            walked: spent.walked,
            listed: spent.listed,
            names: spent.names,
            handed: spent.handed,
            errors: spent.errors,
            depth: spent.depth,
            marks: spent.marks,
            stopped: spent.stopped,
        }
    }
}

/// Reads `code` as [`crate::read`] does, and say what its parses did.
#[must_use]
pub fn read(language: Language, code: &str) -> (Reading, Work) {
    let (reading, spent) = crate::read_counted(language, code);
    (reading, spent.into())
}

/// Asks of `code` what [`crate::understand`] does, and say what its parse
/// did.
#[must_use]
pub fn understand(language: Language, code: &str) -> (Understanding, Work) {
    let (understood, spent) = crate::understand_counted(language, code);
    (understood, spent.into())
}

/// Asks of `code` what [`crate::parses`] does, and say what its parse did.
#[must_use]
pub fn parses(language: Language, code: &str) -> (bool, Work) {
    let (answer, spent) = crate::parses_counted(language, code);
    (answer, spent.into())
}

/// Asks of `code` what [`crate::gives_input`] does, and say what its parse
/// did.
#[must_use]
pub fn gives_input(language: Language, code: &str) -> (bool, Work) {
    let (answer, spent) = crate::gives_input_counted(language, code);
    (answer, spent.into())
}

/// Asks of `code` what [`crate::gives_shell_a_list`] does, and say what its
/// parse did.
#[must_use]
pub fn gives_shell_a_list(language: Language, code: &str) -> (bool, Work) {
    let (answer, spent) = crate::gives_shell_a_list_counted(language, code);
    (answer, spent.into())
}

/// Whether the reader stops on `code`, and what its parse did.
///
/// It stops when its parse (as [`crate::parses`] makes it) spends the budget
/// made for it.
#[must_use]
pub fn stops(language: Language, code: &str) -> (bool, Work) {
    let budget = crate::Budget::new(code.len());
    let _ = budget.parses(language, code);
    (budget.is_spent(), budget.spent().into())
}

/// Returns what the readings within `budget` have done so far.
#[must_use]
pub fn spent(budget: &crate::Budget) -> Work {
    budget.spent().into()
}

/// Returns the first thing Perl's raw text shows past what the scanner holds.
///
/// It is what the raw text of Perl `code` shows past what ts-parser-perl's
/// scanner holds, read with no context (see the scan's `PerlRaw`). It is the name
/// of the first, if any.
#[cfg(feature = "perl")]
#[must_use]
pub fn perl_raw(code: &str) -> Option<&'static str> {
    crate::pre_parse_scan::perl_raw(code.as_bytes()).map(|raw| match raw {
        crate::pre_parse_scan::PerlRaw::Quotes => "quotes",
        crate::pre_parse_scan::PerlRaw::Heredocs => "heredocs",
        crate::pre_parse_scan::PerlRaw::HeredocWord => "heredoc word",
    })
}

/// Returns the first thing Ruby's raw text shows past what the scanner holds.
///
/// It is what the raw text of Ruby `code` shows past what tree-sitter-ruby's
/// scanner holds, read with no context (see the scan's `RubyRaw`). It is the name
/// of the first, if any.
#[cfg(feature = "ruby")]
#[must_use]
pub fn ruby_raw(code: &str) -> Option<&'static str> {
    crate::pre_parse_scan::ruby_raw(code.as_bytes()).map(|raw| match raw {
        crate::pre_parse_scan::RubyRaw::HeredocWord => "heredoc word",
        crate::pre_parse_scan::RubyRaw::Interpolations => "interpolations",
        crate::pre_parse_scan::RubyRaw::Heredocs => "heredocs",
        crate::pre_parse_scan::RubyRaw::Doc => "embedded document",
        crate::pre_parse_scan::RubyRaw::Escape => "escape",
        crate::pre_parse_scan::RubyRaw::Nesting => "nesting",
    })
}
