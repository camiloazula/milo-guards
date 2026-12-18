//! What only the reader's own tests read, behind the internal `__testing`
//! feature: its tests turn it on (the crate's dev-dependency on itself). It
//! is not part of the API and not for callers: it is hidden from the docs,
//! outside semver, and may change or go without notice. Nothing here
//! changes what the reader does or answers: it reads counts the reader
//! keeps anyway.

use crate::{Language, Reading, Understanding};

/// The longest code the budget's counts were measured to (64 KiB), which
/// the reader's `MAX_LEN` may not fall below.
pub const MEASURED_LEN: usize = crate::parse_budget::MEASURED_LEN;

/// One report of progress the parses of a budget may make for each this
/// many bytes it is made for, before they are stopped and the code is not
/// read.
pub const REPORT_BYTES: usize = crate::parse_budget::REPORT_BYTES;

/// The reports any budget may make beside [`REPORT_BYTES`] for each byte.
pub const REPORT_BASE: usize = crate::parse_budget::REPORT_BASE;

/// How many bytes the lexers may be handed for a budget, for each byte it
/// is made for, before the parse is stopped.
pub const HANDED_BYTES: usize = crate::parse_budget::HANDED_BYTES;

/// The bytes the lexers may be handed for any budget, beside
/// [`HANDED_BYTES`] for each byte.
pub const HANDED_BASE: usize = crate::parse_budget::HANDED_BASE;

/// What a byte handed with the log on counts for.
pub const LOGGED_WEIGHT: usize = crate::parse_budget::LOGGED_WEIGHT;

/// How many reports one parse may make before it keeps the log: a parse is
/// first run without it.
pub const MAX_QUIET: usize = crate::parse_budget::MAX_QUIET;

/// The reports the parses of a budget may make without the log in all.
pub const QUIET_IN_ALL: usize = crate::parse_budget::QUIET_IN_ALL;

/// What each byte the lexers move on to takes back of the drops and merges
/// of versions counted, in thousandths of one.
pub const TANGLE_RATE: usize = crate::parse_budget::TANGLE_RATE;

/// The drops and merges of versions left over the code moved through past
/// which a parse is stopped.
pub const TANGLE_BASE: usize = crate::parse_budget::TANGLE_BASE;

/// The stars where Python allows none that code may hold before it is not
/// parsed.
pub const MAX_STARS_AFTER_OPERATORS: usize = crate::pre_parse_scan::MAX_STARS_AFTER_OPERATORS;

/// The `await`s before a `/` JavaScript may hold before it is not read.
pub const MAX_AWAITED_SLASHES: usize = crate::pre_parse_scan::MAX_AWAITED_SLASHES;

/// The spaces a grammar passes over, other than ASCII ones, that code may
/// hold outside its strings and comments before it is not read.
pub const MAX_ODD_SPACES: usize = crate::pre_parse_scan::MAX_ODD_SPACES;

/// What the scan of `code` in `language` before its parse finds, each counted
/// up to one past its bound. That is how deep its openers nest, up to one past
/// the reader's `MAX_TREE_DEPTH`. It is also its marks of a costly shape: in
/// Python the stars where Python allows none, in JavaScript the `await`s before
/// a `/`. And it is the spaces other than ASCII ones outside its strings and
/// comments, and, in Python, its backticks there.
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

/// The depth and the marks the scan of `code` in `language` counts on its
/// bytes alone.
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

/// The stars after an operator Python may hold, counted on its bytes alone,
/// before it is not read.
pub const MAX_RAW_STARS: usize = crate::pre_parse_scan::MAX_RAW_STARS;

/// The brackets that may be left open, counted so that no misreading of the
/// text lowers the count, before the code is not read.
pub const MAX_RAW_DEPTH: usize = crate::pre_parse_scan::MAX_RAW_DEPTH;

/// The text of `code` the grammar of `language` is handed.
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

/// The bytes of argument lists a budget allows for the calls that start a
/// program, for each byte, beside [`LISTED_BASE`].
pub const LISTED_BYTES: usize = crate::parse_budget::LISTED_BYTES;

/// The bytes a word of a list counts at least.
pub const LISTED_WORD: usize = crate::parse_budget::LISTED_WORD;

/// See [`LISTED_BYTES`].
pub const LISTED_BASE: usize = crate::parse_budget::LISTED_BASE;

/// The bytes the names a reader has worked out may take together while it
/// keeps them.
pub const NAMES_KEPT: usize = crate::parse_budget::NAMES_KEPT;

/// The most bytes a grammar is handed at once.
///
/// It is handed more only to end where a character does. A parse sees that it
/// is past [`HANDED_BYTES`] only after the piece that took it there.
pub const PIECE: usize = crate::parse_budget::PIECE;

/// What the readings within one budget did. It depends on the code only, so it is
/// the same on every machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Work {
    /// The reports of its progress tree-sitter made (one each 100 steps of
    /// its parser), for every parse within the budget.
    pub reports: usize,
    /// The reports the parses made without the log, before each was read
    /// again with it.
    pub quiet: usize,
    /// The most the drops and merges of versions left over the code moved
    /// through came to.
    pub tangled: usize,
    /// The choices between the trees of two ways, in all.
    pub selected: usize,
    /// The units of the reader's own work.
    pub walked: usize,
    /// The bytes of argument lists built for the calls that start a program.
    pub listed: usize,
    /// The most bytes of names a reader held at once (with an entry for
    /// each), at most [`NAMES_KEPT`].
    pub names: usize,
    /// The bytes the lexers were handed, again or for the first time, each
    /// handed with the log on counted [`LOGGED_WEIGHT`] times.
    pub handed: usize,
    /// The parses that met an error and were stopped there.
    pub errors: usize,
    /// The most the scans of the code before its parses found its openers
    /// nested, and their marks of a costly shape (see [`scan`]).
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

/// Read `code` as [`crate::read`] does, and say what its parses did.
#[must_use]
pub fn read(language: Language, code: &str) -> (Reading, Work) {
    let (reading, spent) = crate::read_counted(language, code);
    (reading, spent.into())
}

/// Ask of `code` what [`crate::understand`] does, and say what its parse
/// did.
#[must_use]
pub fn understand(language: Language, code: &str) -> (Understanding, Work) {
    let (understood, spent) = crate::understand_counted(language, code);
    (understood, spent.into())
}

/// Ask of `code` what [`crate::parses`] does, and say what its parse did.
#[must_use]
pub fn parses(language: Language, code: &str) -> (bool, Work) {
    let (answer, spent) = crate::parses_counted(language, code);
    (answer, spent.into())
}

/// Ask of `code` what [`crate::gives_input`] does, and say what its parse
/// did.
#[must_use]
pub fn gives_input(language: Language, code: &str) -> (bool, Work) {
    let (answer, spent) = crate::gives_input_counted(language, code);
    (answer, spent.into())
}

/// Ask of `code` what [`crate::gives_shell_a_list`] does, and say what its
/// parse did.
#[must_use]
pub fn gives_shell_a_list(language: Language, code: &str) -> (bool, Work) {
    let (answer, spent) = crate::gives_shell_a_list_counted(language, code);
    (answer, spent.into())
}

/// Whether the reader stops on `code`: its parse (as [`crate::parses`]
/// makes it) spends the budget made for it, and what it did.
#[must_use]
pub fn stops(language: Language, code: &str) -> (bool, Work) {
    let budget = crate::Budget::new(code.len());
    let _ = budget.parses(language, code);
    (budget.is_spent(), budget.spent().into())
}

/// What the readings within `budget` have done so far.
#[must_use]
pub fn spent(budget: &crate::Budget) -> Work {
    budget.spent().into()
}

/// What the raw text of Perl `code` shows past what ts-parser-perl's scanner
/// holds, read with no context (see the scan's `Raw`): the name of the
/// first, if any.
#[cfg(feature = "perl")]
#[must_use]
pub fn perl_raw(code: &str) -> Option<&'static str> {
    crate::pre_parse_scan::perl_raw(code.as_bytes()).map(|raw| match raw {
        crate::pre_parse_scan::PerlRaw::Quotes => "quotes",
        crate::pre_parse_scan::PerlRaw::Heredocs => "heredocs",
        crate::pre_parse_scan::PerlRaw::HeredocWord => "heredoc word",
    })
}

/// What the raw text of Ruby `code` shows past what tree-sitter-ruby's
/// scanner holds, read with no context (see the scan's `Raw`): the name of
/// the first, if any.
#[cfg(feature = "ruby")]
#[must_use]
pub fn ruby_raw(code: &str) -> Option<&'static str> {
    crate::pre_parse_scan::ruby_raw(code.as_bytes()).map(|raw| match raw {
        crate::pre_parse_scan::Raw::HeredocWord => "heredoc word",
        crate::pre_parse_scan::Raw::Interpolations => "interpolations",
        crate::pre_parse_scan::Raw::Heredocs => "heredocs",
        crate::pre_parse_scan::Raw::Doc => "embedded document",
        crate::pre_parse_scan::Raw::Escape => "escape",
        crate::pre_parse_scan::Raw::Nesting => "nesting",
    })
}
