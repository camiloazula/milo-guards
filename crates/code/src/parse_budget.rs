//! What the readers are built from besides the grammars.
//!
//! That is the argument of a call as the code gives it, the limits, and two
//! helpers that walk a tree.

use crate::pre_parse_scan::Scanned;

/// One value the code hands to a call, as far as the reader knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    /// Its value is in the text: `'target'`, `'~/x'`.
    Known(String),
    /// A dynamic value, such as a name nothing sets or a call's result.
    ///
    /// It holds its source text.
    Unknown(String),
    /// A path that starts as the code says and ends in something dynamic.
    ///
    /// It is somewhere in a folder (`'/home/me/.ssh/id_' + name` is a file in
    /// `/home/me/.ssh/`). It is not a value, but the folder is known, and a
    /// caller judges a read of the path by it.
    Below {
        /// The folder, as the code spells it, with its closing `/`.
        folder: String,
        /// The value as written.
        source: String,
    },
}

impl Arg {
    /// The value, when the code gives it whole.
    #[must_use]
    pub fn known(&self) -> Option<&str> {
        match self {
            Self::Known(text) => Some(text),
            Self::Unknown(_) | Self::Below { .. } => None,
        }
    }

    /// The value, or the source text of a dynamic one.
    #[must_use]
    pub fn text(&self) -> &str {
        match self {
            Self::Known(text) | Self::Unknown(text) | Self::Below { source: text, .. } => text,
        }
    }
}

/// How deep code may run code (`exec("…")` inside `exec("…")`) before the
/// reader stops following it.
pub const MAX_DEPTH: usize = 8;

/// How deep a parse tree is walked before the code is too nested to read.
///
/// Walking deeper would risk overflowing the stack. Code whose brackets nest
/// deeper than this is not read at all, and is not parsed. Python's format
/// strings, JavaScript's templates and JSX count as brackets. The parser goes
/// back through its stack by recursion, as deep as what is left open. Within
/// this depth a reading needs less than half a mebibyte of stack. Real code
/// nests 36 deep at most.
pub const MAX_TREE_DEPTH: usize = 400;

/// The longest code the reader reads, 64 KiB.
///
/// Longer code is not read, before it is scanned or parsed. The limit was set
/// by measurement. The grammars read some code in time and memory that grow
/// faster than the code. The scan and the budget below hold every such shape
/// found. So do the bounds on what a reading keeps:
/// - the names it has worked out (`NAMES_KEPT`);
/// - the argument lists of a call (`MAX_LISTED`);
/// - the lists of all the calls (`LISTED_BYTES`);
/// - the bytes of each name it works out (`WALK_NAME_BYTES`).
///
/// At this length every shape measured costs at most a quarter of a second
/// and a quarter of a gibibyte. It also fits a thread of 1 MiB, whatever the
/// scan before a parse makes of it. The shell guard's own limit on a line is
/// the same (64 KiB). So a line holds inline code of any length the reader
/// reads, less the words around it.
pub const MAX_LEN: usize = 64 * 1024;

/// The longest code the budget's counts were measured to: 64 KiB.
///
/// The reader's own tests of the budget read code to it, so the budget stays held
/// at every length it was measured at. The reader's limit may not fall below it.
pub(crate) const MEASURED_LEN: usize = 64 * 1024;

/// The longest code a reading takes, [`MAX_LEN`].
///
/// No feature and no test changes it: the budget's own tests read code to
/// [`MEASURED_LEN`], which the limit may not fall below (checked as the crate
/// builds).
pub(crate) const fn longest() -> usize {
    MAX_LEN
}

/// The budget was measured to [`MEASURED_LEN`], and its tests read code to it.
///
/// A limit below it would leave those tests reading code the reader refuses
/// whole.
const _: () = assert!(MAX_LEN >= MEASURED_LEN);

/// How many progress reports the parses of a [`Budget`] may make in all.
///
/// tree-sitter makes one report each 100 steps of its parser. A budget allows
/// one report for each this many bytes it is made for. It is a count, never a
/// clock, so the answer is the same on every machine.
///
/// This allows some three parses of the densest real code. Each question asked
/// of the same code is answered from one parse (see [`KEPT`]). But the code
/// `exec` and `eval` run inside it is parsed again, and a line may hold many
/// pieces of code. Valid code written to be dense (`x=(a,a,…)`) takes a report
/// for 13 bytes. It is the backstop for a parse that moves on at a cost the
/// counts below do not see. It also bounds a line of many pieces that each meet
/// an error, each stopped where the parser starts to recover from it.
pub(crate) const REPORT_BYTES: usize = 6;

/// The reports any [`Budget`] may make beside [`REPORT_BYTES`] for each byte.
///
/// They are enough for short code that meets an error to make the report with
/// the log that sees it.
pub(crate) const REPORT_BASE: usize = 64;

/// The bytes the lexers may be handed for a [`Budget`]'s parses, per byte.
///
/// It counts for each byte the budget is made for.
///
/// It comes on top of [`HANDED_BASE`]. Bytes are handed 256 at a time
/// ([`PIECE`]), so what a lexer reads again is counted to within a piece. A
/// byte handed while the log is kept counts as [`LOGGED_WEIGHT`] bytes. Past
/// the limit, the text ends where the lexer is, and the parse is stopped. A
/// lexer can go back over the same text. tree-sitter-python's scanner reads
/// the rest of a run of comment lines in a block again at each line of it. So
/// a run of `n` lines is handed some `4·n²` bytes.
pub(crate) const HANDED_BYTES: usize = 64;

/// The bytes the lexers may be handed for any [`Budget`], beside the per-byte
/// share.
///
/// It is on top of [`HANDED_BYTES`] for each byte.
///
/// It is small enough that a lexer that reads the same text again is handed it
/// all in about 0.13 s. With the walk and the rest of a reading, that is 0.2 s.
pub(crate) const HANDED_BASE: usize = 16 * 1024 * 1024;

/// How many bytes each byte handed to a lexer counts for while logging.
///
/// See [`HANDED_BYTES`]. The log writes an entry for each character a lexer
/// moves over, which costs some eight times the move itself.
pub(crate) const LOGGED_WEIGHT: usize = 12;

/// The most bytes a grammar is handed at once.
///
/// It is handed more only to end where a character does.
pub(crate) const PIECE: usize = 256;

/// How many drops and merges of parse versions a [`Budget`]'s parses may make.
///
/// They are the drops and merges of the versions of a parse (its log's
/// `condense`), beside the code they move through. Each counts one. Each byte
/// the lexers move on to takes back this many thousandths of one. Past
/// [`TANGLE_BASE`] the parse is stopped. This bounds the drops and merges of
/// every stretch of the code to this many for each KB, plus the base. Sometimes
/// the grammar reads the code two ways at once and the two never part. Then, at
/// an error or at the end of the code, each way through the versions it merged
/// is built as a tree of its own. That happens in one step of the parser, which
/// no report sees. Its time and memory grow with the square of the code. This
/// is a loose bound, since real code often reads two ways. Examples are an
/// object that may be a pattern, a parenthesis that may be an arrow's
/// parameters, and starred names that may be a target.
pub(crate) const TANGLE_RATE: usize = 256;

/// See [`TANGLE_RATE`]: real code comes to at most 175 (JavaScript; Python
/// at most 31).
pub(crate) const TANGLE_BASE: usize = 384;

/// How many times one parse may choose between two trees before it is stopped.
///
/// The trees are those of two paths a step went back through.
///
/// The log names these choices (`select_…`). [`SELECTED_IN_ALL`] is the limit
/// for a whole [`Budget`]. A reduce that goes back through versions merged
/// before builds a tree for each path through them, and keeps one. The work of
/// each step grows with the paths, so each step costs more than the last. No
/// count of steps sees that. Real code chooses so at most 44 times in a file,
/// and most files never do. This bound stops some Python after a kilobyte or
/// two of other code. That Python calls a function with a starred argument at
/// the start of a statement (`print(*a)`) more than some 500 times.
pub(crate) const MAX_SELECTED: usize = 512;

/// See [`MAX_SELECTED`].
pub(crate) const SELECTED_IN_ALL: usize = 2 * MAX_SELECTED;

/// How many progress reports one parse may make before it keeps the log.
///
/// The log makes a parse some four times slower. So a parse is first run
/// without it, for as many reports as this. It stops at the first report that
/// says it is in error. Code it reads to its end in them is read at the
/// grammar's own speed. Any other code is read again from its start with the
/// log. The log sees an error the moment the parser starts to recover from
/// it. It also sees two ways of reading the code that never part. Without the
/// log these reports are what such code can cost: some milliseconds.
pub(crate) const MAX_QUIET: usize = 32;

/// How many reports the parses of a [`Budget`] may make without the log in
/// all.
///
/// See [`MAX_QUIET`]. Past them each parse keeps the log from its start.
/// Otherwise, code read in many pieces would cost what no count sees once for
/// each piece. Each piece could be short enough to be read to its end without
/// the log, and a line holds a hundred of them.
pub(crate) const QUIET_IN_ALL: usize = 2 * MAX_QUIET;

/// How many of its parses' trees a [`Budget`] keeps, to give again.
///
/// It keeps the last ones, for the same code. A caller asks each question of a
/// piece of code in turn (`read`, then `understand`), and each would parse it
/// again.
const KEPT: usize = 4;

/// The units of its own work the reader may spend per byte of a [`Budget`].
///
/// The work is for the readings within the budget, for each byte it is made
/// for, beside [`WALK_BASE`]. The work is walking the tree and naming what it
/// finds. A unit is one node a walk visits, or one name worked out. Past it the
/// reading stops where it is and the code is not read. It is a backstop. The
/// names worked out are kept, and code found too deep to read is worked out no
/// further. So a chain of thousands of calls (`x()()()…`) takes some ten units
/// for each byte, though a name is worked out again from each call. Such a
/// chain cost 1.6 s at the length limit, and 0.7 s with arguments, with the
/// names not kept. Real code takes at most six. The bytes of the names worked
/// out count too (see [`WALK_NAME_BYTES`]).
pub(crate) const WALK_BYTES: usize = 16;

/// The bytes of a worked-out name that count as one unit of the reader's work.
///
/// See [`WALK_BYTES`]. A name is as long as the value the code sets a name to,
/// which may be most of the code. Each link of a member chain on it is that
/// name copied once more. So a name costs units for its bytes, not only the one
/// for working it out. A name given again from those kept is a copy the kept
/// bytes already bound. A count, never a clock. At 64 KiB it lets about 40 MB
/// of names be worked out, some 0.1 s.
pub(crate) const WALK_NAME_BYTES: usize = 256;

/// See [`WALK_BYTES`].
pub(crate) const WALK_BASE: usize = 64 * 1024;

/// The bytes of argument lists a [`Budget`]'s readings may build, per byte.
///
/// The lists are for the calls that start a program. It counts for each byte
/// the budget is made for.
///
/// It comes on top of [`LISTED_BASE`]. It counts the lists of each call as
/// they end, with every word of the call in each. Each word counts its bytes
/// or [`LISTED_WORD`], whichever is more. A call is bounded alone
/// (`MAX_LISTED`, `MAX_LISTED_BYTES`). But many calls may each hold names of
/// two long strings among their words. Each such call builds the most, and the
/// shell guard judges every list. At the length limit, 4,900 lists of 15 KB
/// were 76 MB and 0.33 s. The same with names of two short strings among sixty
/// words took 0.3 s.
///
/// What is left of it bounds the lists a call forks into. Once it is spent, a
/// call is one list. Then each word of several choices is a dynamic word. So is
/// each word longer than `LONG_WORD`. The reading is never stopped for it.
/// Every act after such a call is read as it was, a later `rm -rf ~` too. So no
/// act is lost: only the lists of the later calls are fewer. Real code writes
/// few words, and short ones. A call of a few hundred bytes, a hundred times in
/// a file of 16 KiB, takes a few tens of KB.
pub(crate) const LISTED_BYTES: usize = 16;

/// The bytes a word of a list counts at least.
///
/// See [`LISTED_BYTES`]. What a list costs to build and to judge is in its
/// words as much as in their bytes.
pub(crate) const LISTED_WORD: usize = 8;

/// See [`LISTED_BYTES`]: what any code may build whatever its length.
///
/// It is as much as one call may hold in its lists, so a call alone is built
/// whole. That is `MAX_LISTED_BYTES`, plus as much again for [`LISTED_WORD`] on
/// the words shorter than it, which `MAX_LISTED` bounds. A call may spend more
/// than this. Its lists are bounded by what is left, and by `MAX_LISTED_BYTES`.
/// A word it replaces by a dynamic one spends the bytes of its shortened text:
/// 60 characters and an ellipsis, up to 243 bytes. The names' expansions
/// (`MAX_EXPANDED`) bound how many such words there are.
pub(crate) const LISTED_BASE: usize = 256 * 1024;

/// The bytes the worked-out dotted names may take while a reader keeps them.
///
/// The reader keeps them for the next time they are asked. Each name also
/// counts [`NAME_ENTRY`] bytes for its entry. It is 32 MiB, far above what the
/// names of real code take. That is four times what the longest member chain
/// the walk reads (400 levels, a hundred bytes at each) takes to keep the name
/// of each of its links. A name is the one the code binds a name to, which may
/// be as long as the code (`x = aaaa…`). It is given back to each read of the
/// name. Kept for each of thousands of reads, it would take the square of the
/// code's length (546 MB at the length limit). Past it a name is worked out
/// again where it is asked, which the work counted by [`WALK_BYTES`] bounds.
pub(crate) const NAMES_KEPT: usize = 32 * 1024 * 1024;

/// What an entry of the names a reader keeps takes beside the name.
pub(crate) const NAME_ENTRY: usize = 48;

/// What the readings within a [`Budget`] have done so far, against what
/// they may do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Spent {
    /// The reports of its progress the parser made.
    pub(crate) reports: usize,
    /// The reports the parses made without the log.
    pub(crate) quiet: usize,
    /// The drops and merges of versions left, and the most they came to.
    ///
    /// The first is over the code moved through (see [`TANGLE_RATE`]), in
    /// thousandths. The second is in whole drops.
    pub(crate) level: usize,
    pub(crate) tangled: usize,
    /// The choices between the trees of two ways (see [`MAX_SELECTED`]).
    pub(crate) selected: usize,
    /// The bytes the lexers were handed, each handed with the log on
    /// counted [`LOGGED_WEIGHT`] times.
    pub(crate) handed: usize,
    /// The units of the reader's own work.
    pub(crate) walked: usize,
    /// The bytes of argument lists built for the calls that start a program
    /// (see [`LISTED_BYTES`]).
    ///
    /// This is what was spent. It may be more than the budget allows, by the
    /// lists of one call, and of one call for each reading a shell line shares
    /// the budget with.
    pub(crate) listed: usize,
    /// The most bytes of names (with their entries) a reader held at once
    /// (see `NAMES_KEPT`).
    pub(crate) names: usize,
    /// The parses that met an error, and were stopped there.
    pub(crate) errors: usize,
    /// The deepest nesting and the costly-shape marks a pre-parse scan found.
    ///
    /// The scan reads the code before its parse, and finds its openers nested
    /// and its marks of a costly shape (see `pre_parse_scan::Scanned`).
    pub(crate) depth: usize,
    pub(crate) marks: usize,
    /// Whether a reading went past a limit and was stopped.
    ///
    /// Every reading after it within the same budget is stopped before it
    /// starts.
    pub(crate) stopped: bool,
}

/// The work the reader may do for code, or for a line that holds code.
///
/// There is one budget for every reading a caller makes of it. So reading the
/// same code again, or the code inside it, draws from the same work and does
/// not multiply it.
///
/// [`crate::read`] and the reader's other functions make one for the code they
/// are given. A caller may ask several questions of a piece of code (`read`,
/// then `understand`), or read several pieces of one line, or the code inside
/// code. Such a caller makes one budget for the whole ([`Budget::new`] with its
/// length). It then asks each question through it ([`Budget::read`] and the
/// others). The budget keeps the last few trees its parses built. So a question
/// asked again of the same code is answered from its tree, with no parse. The
/// functions parse it again each time. The work is counted as the grammars go
/// and never by a clock, so the answer is the same on every machine. Past it, a
/// reading is stopped and the code is not read, and so is every reading after
/// it within the same budget. Code not read gives [`crate::Act::Unread`], is
/// not understood and not taken to parse, and may give input and hand a shell a
/// list.
///
/// A budget is [`Send`], and not [`Sync`]: one thread asks its questions at
/// a time. Its [`Debug`] shows what it has spent, never the code it keeps.
pub struct Budget {
    reports: usize,
    handed: usize,
    walk: usize,
    listed: usize,
    spent: std::cell::Cell<Spent>,
    kept: std::cell::RefCell<Vec<Kept>>,
}

impl std::fmt::Debug for Budget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Budget")
            .field("spent", &self.spent.get())
            .field("kept", &self.kept.borrow().len())
            .finish_non_exhaustive()
    }
}

/// What a [`Budget`] keeps of a parse (see [`KEPT`]).
///
/// That is the tree, or that the parse met an error.
struct Kept {
    language: tree_sitter::Language,
    code: Box<str>,
    tree: Option<tree_sitter::Tree>,
}

impl Budget {
    /// The work the reader may do for code, or a line, of `len` bytes.
    ///
    /// The length is that of the code, or of the line that holds the code asked
    /// about. A length past [`MAX_LEN`], the longest code the reader reads, is
    /// taken as [`MAX_LEN`]. So `Budget::new(usize::MAX)` is the most any
    /// budget allows.
    #[must_use]
    pub fn new(len: usize) -> Self {
        let len = len.min(longest());
        Self {
            reports: len / REPORT_BYTES + REPORT_BASE,
            handed: len * HANDED_BYTES + HANDED_BASE,
            walk: len * WALK_BYTES + WALK_BASE,
            listed: len * LISTED_BYTES + LISTED_BASE,
            spent: std::cell::Cell::default(),
            kept: std::cell::RefCell::default(),
        }
    }

    /// Whether a reading within it was stopped.
    ///
    /// Every reading after it is stopped before it starts.
    #[must_use]
    pub fn is_spent(&self) -> bool {
        self.spent.get().stopped
    }

    /// What the readings have done so far.
    pub(crate) fn spent(&self) -> Spent {
        self.spent.get()
    }

    /// Notes a parse that met an error without being run (see
    /// `pre_parse_scan::python`).
    pub(crate) fn met_error(&self) {
        let mut spent = self.spent.get();
        spent.errors = spent.errors.saturating_add(1);
        self.spent.set(spent);
    }

    /// Stops the readings within it.
    ///
    /// The code is not read, and no reading after it starts.
    pub(crate) fn stop(&self) {
        let mut spent = self.spent.get();
        spent.stopped = true;
        self.spent.set(spent);
    }

    /// Notes the bytes of names a reader holds.
    pub(crate) fn names_held(&self, bytes: usize) {
        let mut spent = self.spent.get();
        spent.names = spent.names.max(bytes);
        self.spent.set(spent);
    }

    /// Notes what a scan of code before its parse found.
    fn scanned(&self, scanned: Scanned) {
        let mut spent = self.spent.get();
        spent.depth = spent.depth.max(scanned.depth);
        spent.marks = spent.marks.max(scanned.marks);
        self.spent.set(spent);
    }

    /// Spends `units` of the reader's own work.
    ///
    /// It is `false`, and the budget spent, when that is more than it may do.
    ///
    /// A parse stopped within the budget stops every later parse. It does not
    /// stop the walk of what was parsed. So the acts beside a piece of code
    /// that is not read are still found.
    pub(crate) fn walk(&self, units: usize) -> bool {
        let mut spent = self.spent.get();
        spent.walked = spent.walked.saturating_add(units);
        let within = spent.walked <= self.walk;
        spent.stopped |= !within;
        self.spent.set(spent);
        within
    }

    /// Spends the units a worked-out name of `bytes` costs.
    ///
    /// See [`WALK_NAME_BYTES`]. It is `false`, and the budget spent, when that
    /// is more than it may do.
    pub(crate) fn walk_name(&self, bytes: usize) -> bool {
        bytes < WALK_NAME_BYTES || self.walk(bytes / WALK_NAME_BYTES)
    }

    /// Spends `bytes` of argument lists built for a call that starts a program.
    ///
    /// Never stops the reading: what is left (see [`Self::listed_left`]) bounds
    /// the lists the calls after it fork into.
    pub(crate) fn list(&self, bytes: usize) {
        let mut spent = self.spent.get();
        spent.listed = spent.listed.saturating_add(bytes);
        self.spent.set(spent);
    }

    /// The bytes of argument lists the calls after this one may still build
    /// (see [`LISTED_BYTES`]).
    pub(crate) fn listed_left(&self) -> usize {
        self.listed.saturating_sub(self.spent.get().listed)
    }
}

/// What one parse gave.
pub(crate) enum Parsed {
    /// The tree, with no error in it.
    Tree(tree_sitter::Tree),
    /// The grammar met an error in the code.
    ///
    /// The parse was stopped where the parser started to recover from it, or
    /// its tree holds one. The code is not read through the error, and does not
    /// parse.
    Error,
    /// The parse went past its [`Budget`], or an earlier one of the same
    /// budget did.
    ///
    /// The code is not read. It is not taken for code that does not parse,
    /// which raises before it runs anything.
    Stopped,
    /// The grammar gave nothing back.
    Failed,
}

/// Why a scan of code before its parse refuses it (see `pre_parse_scan`).
pub(crate) enum Refusal {
    /// The language refuses it: it is code with an error.
    Error,
    /// The parse would cost more than any count of it sees: it is not read.
    Stopped,
}

/// Parses `code` with `language`, within what is left of `budget`.
///
/// The tree is what the budget kept for the same code, if any. Otherwise the
/// parse runs first without the log. Unless that reads the code to its end or
/// meets an error, it runs again from the start with the log (see
/// [`MAX_QUIET`]).
///
/// Code longer than [`MAX_LEN`] is not read, and nor is code `pre_parse_scan`
/// refuses: it is not parsed, and is code with an error or code not read,
/// as it says.
pub(crate) fn parse(
    budget: &Budget,
    language: &tree_sitter::Language,
    code: &str,
    scan: impl Fn(&str) -> (Scanned, Option<Refusal>),
) -> Parsed {
    if budget.spent.get().stopped {
        return Parsed::Stopped;
    }
    let kept = budget
        .kept
        .borrow()
        .iter()
        .find(|kept| kept.language == *language && *kept.code == *code)
        .map(|kept| kept.tree.clone());
    if let Some(tree) = kept {
        return tree.map_or(Parsed::Error, Parsed::Tree);
    }
    if code.len() > longest() {
        budget.stop();
        return Parsed::Stopped;
    }
    let (scanned, refusal) = scan(code);
    budget.scanned(scanned);
    let parsed = match refusal {
        Some(Refusal::Error) => {
            budget.met_error();
            Parsed::Error
        }
        Some(Refusal::Stopped) => {
            budget.stop();
            return Parsed::Stopped;
        }
        None => parse_anew(budget, language, code),
    };
    let tree = match &parsed {
        Parsed::Tree(tree) => Some(tree.clone()),
        Parsed::Error => None,
        Parsed::Stopped | Parsed::Failed => return parsed,
    };
    let mut kept = budget.kept.borrow_mut();
    if kept.len() >= KEPT {
        kept.remove(0);
    }
    kept.push(Kept {
        language: language.clone(),
        code: code.into(),
        tree,
    });
    drop(kept);
    parsed
}

/// Parses `code` with `language` (see [`parse`]), keeping nothing.
fn parse_anew(budget: &Budget, language: &tree_sitter::Language, code: &str) -> Parsed {
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(language).is_err() {
        return Parsed::Failed;
    }
    // Short code may make as few reports without the log as it may make in
    // all. So it costs no more than it would with the log. The budget's
    // reports without the log may then be spent.
    let quiet = MAX_QUIET
        .min(code.len() / REPORT_BYTES)
        .min(QUIET_IN_ALL.saturating_sub(budget.spent.get().quiet));
    if quiet > 0 {
        // Without a tree, the run was cut short, or the grammar gave
        // nothing back: either is read again.
        match parse_once(&mut parser, budget, code, Some(quiet)) {
            Parsed::Failed => {}
            done => return done,
        }
        // Read again from the start, not from where the quiet run stopped.
        parser.reset();
    }
    parse_once(&mut parser, budget, code, None)
}

/// What the log of one parse has said so far.
#[derive(Default)]
struct Logged {
    /// Whether the parser started error recovery, and whether a version read
    /// all the code.
    erred: bool,
    accepted: bool,
    /// The drops and merges left over the code moved through, in thousandths.
    ///
    /// See [`TANGLE_RATE`]. It also holds the most they came to, and how far
    /// into the code the lexers were when they were last counted.
    level: usize,
    most_level: usize,
    counted_at: usize,
    /// How far the lexers have read: the text handed so far.
    read_to: std::rc::Rc<std::cell::Cell<usize>>,
    /// The choices between the trees of two ways (see [`MAX_SELECTED`]).
    selected: usize,
}

impl Logged {
    /// Reads one entry of the log of the parser (not of the lexer).
    fn parse_entry(&mut self, message: &str) {
        if message.starts_with("resume version") {
            // tree-sitter writes this when the best version of the parse has
            // met an error. A version alone may meet one where the grammar
            // reads the code two ways, and is then dropped. The parse is about
            // to recover, and every recovery starts here. Once a version has
            // read the code to its end, another that recovers there loses.
            self.erred |= !self.accepted;
        } else if message == "accept" {
            self.accepted = true;
        } else if message == "condense" {
            let at = self.read_to.get();
            let moved = at.saturating_sub(self.counted_at);
            self.counted_at = self.counted_at.max(at);
            self.level = self
                .level
                .saturating_sub(moved.saturating_mul(TANGLE_RATE))
                .saturating_add(1024);
            self.most_level = self.most_level.max(self.level);
        } else if message.starts_with("select_") {
            self.selected = self.selected.saturating_add(1);
        }
    }
}

/// Runs `parser` over `code` once, within what is left of `budget`.
///
/// The run is without the log for at most `quiet` reports, stopping at an
/// error, or with it. It gives:
///
/// - [`Parsed::Stopped`] when it went past the budget, which is then spent;
/// - [`Parsed::Error`] when it met an error, which spends nothing more;
/// - [`Parsed::Failed`] when the run gave no tree, a run without the log cut
///   short included.
fn parse_once(
    parser: &mut tree_sitter::Parser,
    budget: &Budget,
    code: &str,
    quiet: Option<usize>,
) -> Parsed {
    use std::cell::Cell;
    use std::rc::Rc;
    let spent = budget.spent.get();
    let read_to = Rc::new(Cell::new(0_usize));
    let logged = new_log(spent.level, &read_to);
    if quiet.is_none() {
        attach_log(parser, &logged);
    }
    let run = Run {
        budget,
        code,
        quiet,
        logged,
        read_to,
        selected_before: spent.selected,
        handed: Cell::new(spent.handed),
        reports: Cell::new(spent.reports),
        steps: Cell::new(0),
        past: Cell::new(false),
        in_error: Cell::new(false),
    };
    let mut read = |at: usize, _: tree_sitter::Point| run.piece(at);
    let mut progress = |state: &tree_sitter::ParseState| run.progress(state);
    let options = tree_sitter::ParseOptions::new().progress_callback(&mut progress);
    let tree = parser.parse_with_options(&mut read, None, Some(options));
    if quiet.is_none() {
        parser.set_logger(None);
    }
    // A text cut short by the bytes handed may still give a tree, of less
    // than the code.
    let stopped = run.past.get() || run.over_handed() || run.over_logged();
    let ended = Ended {
        reports: run.reports.get(),
        handed: run.handed.get(),
        quiet_steps: quiet.map(|_| run.steps.get()),
        in_error: run.in_error.get(),
        stopped,
    };
    let log = run.logged.borrow();
    let parsed = settle(budget, spent, &log, ended, tree);
    drop(log);
    parsed
}

/// What one run of [`parse_once`] counts as the parser reads the code.
struct Run<'a> {
    /// The budget the run is within.
    budget: &'a Budget,
    /// The code parsed.
    code: &'a str,
    /// The most reports of a run without the log; `None` for a run with it.
    quiet: Option<usize>,
    /// The record the parser's log fills in.
    logged: std::rc::Rc<std::cell::RefCell<Logged>>,
    /// How far into the code the parser was handed text.
    read_to: std::rc::Rc<std::cell::Cell<usize>>,
    /// The selections of the parses before this one.
    selected_before: usize,
    /// The bytes handed to the parser, weighted, with the parses before.
    handed: std::cell::Cell<usize>,
    /// The progress reports, with the parses before.
    reports: std::cell::Cell<usize>,
    /// The progress reports of this run alone.
    steps: std::cell::Cell<usize>,
    /// Whether the run went past the budget.
    past: std::cell::Cell<bool>,
    /// Whether the run stopped at an error.
    in_error: std::cell::Cell<bool>,
}

impl<'a> Run<'a> {
    /// Whether the bytes handed went past the budget.
    fn over_handed(&self) -> bool {
        self.handed.get() > self.budget.handed
    }

    /// Whether the log went past what the budget allows a tangle.
    fn over_logged(&self) -> bool {
        let log = self.logged.borrow();
        log.level > TANGLE_BASE * 1024
            || log.selected > MAX_SELECTED
            || self.selected_before.saturating_add(log.selected) > SELECTED_IN_ALL
    }

    /// The piece of the code the parser asks for at `at`, counted.
    fn piece(&self, at: usize) -> &'a [u8] {
        // Past the budget the text ends here, so a lexer that reads on
        // stops at once, not at the next report.
        if self.over_handed() {
            self.handed.set(self.handed.get().saturating_add(1));
            return &[];
        }
        let code = self.code;
        let bytes = code.as_bytes();
        let stop = (at.saturating_add(PIECE)..=bytes.len())
            .find(|stop| code.is_char_boundary(*stop))
            .unwrap_or(bytes.len());
        let piece = bytes.get(at..stop).unwrap_or_default();
        self.read_to.set(self.read_to.get().max(stop));
        let weight = if self.quiet.is_none() {
            LOGGED_WEIGHT
        } else {
            1
        };
        self.handed.set(
            self.handed
                .get()
                .saturating_add(piece.len().max(1).saturating_mul(weight)),
        );
        piece
    }

    /// Whether the parse goes on past a progress report.
    fn progress(&self, state: &tree_sitter::ParseState) -> std::ops::ControlFlow<()> {
        use std::ops::ControlFlow;
        self.reports.set(self.reports.get().saturating_add(1));
        self.steps.set(self.steps.get().saturating_add(1));
        if self.reports.get() > self.budget.reports || self.over_handed() || self.over_logged() {
            self.past.set(true);
            return ControlFlow::Break(());
        }
        // The flag is on once a recovery left every version in error, which
        // the log sees earlier, as the recovery starts.
        if state.has_error() || self.logged.borrow().erred {
            self.in_error.set(true);
            return ControlFlow::Break(());
        }
        // A run without the log stops past its reports.
        if self.quiet.is_some_and(|quiet| self.steps.get() > quiet) {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }
}

/// Returns a new parse log for [`parse_once`], starting at `level`.
///
/// The log is the shared record the parser's logger fills in, once
/// [`attach_log`] hands it to the parser.
fn new_log(
    level: usize,
    read_to: &std::rc::Rc<std::cell::Cell<usize>>,
) -> std::rc::Rc<std::cell::RefCell<Logged>> {
    use std::cell::RefCell;
    use std::rc::Rc;
    Rc::new(RefCell::new(Logged {
        erred: false,
        accepted: false,
        level,
        most_level: level,
        counted_at: 0,
        read_to: Rc::clone(read_to),
        selected: 0,
    }))
}

/// Sets the parser's logger to fill in `logged`.
fn attach_log(parser: &mut tree_sitter::Parser, logged: &std::rc::Rc<std::cell::RefCell<Logged>>) {
    let logged = std::rc::Rc::clone(logged);
    parser.set_logger(Some(Box::new(move |kind, message: &str| {
        if kind == tree_sitter::LogType::Parse {
            logged.borrow_mut().parse_entry(message);
        }
    })));
}

/// What one parse of [`parse_once`] counted, once the parser returned.
struct Ended {
    reports: usize,
    handed: usize,
    /// The steps of a run without the log, none for a run with it.
    quiet_steps: Option<usize>,
    in_error: bool,
    stopped: bool,
}

/// Adds what a parse spent to the budget and say what it gave.
fn settle(
    budget: &Budget,
    mut spent: Spent,
    log: &Logged,
    ended: Ended,
    tree: Option<tree_sitter::Tree>,
) -> Parsed {
    spent.level = log.level;
    spent.tangled = spent.tangled.max(log.most_level.div_ceil(1024));
    spent.selected = spent.selected.saturating_add(log.selected);
    spent.reports = ended.reports;
    spent.handed = ended.handed;
    if let Some(steps) = ended.quiet_steps {
        spent.quiet = spent.quiet.saturating_add(steps);
    }
    spent.stopped = ended.stopped;
    let mut in_error = ended.in_error;
    let tree = match tree {
        _ if spent.stopped => None,
        Some(tree) if tree.root_node().has_error() => {
            in_error = true;
            None
        }
        tree => tree,
    };
    if in_error && !spent.stopped {
        spent.errors = spent.errors.saturating_add(1);
    }
    budget.spent.set(spent);
    match tree {
        _ if spent.stopped => Parsed::Stopped,
        _ if in_error => Parsed::Error,
        Some(tree) => Parsed::Tree(tree),
        None => Parsed::Failed,
    }
}

/// Where each chain of assignments among `found` ends.
///
/// The ends are keyed by the id of each assignment of the kind `kind`.
///
/// In a chain, `a = b = 'x'` sets `a` to `'x'` too. The end is the value after
/// the last assignment of the chain, or that assignment when it has no value.
/// It is found once for each chain, from its end. So a chain of thousands
/// (`x = a = a = …`) is not walked again from each assignment in it. That
/// took seconds at the length limit. `found` is in the order the tree is
/// walked, each node before the ones inside it.
pub(crate) fn chain_ends<'t>(
    found: &[tree_sitter::Node<'t>],
    kind: &str,
) -> std::collections::HashMap<usize, tree_sitter::Node<'t>> {
    let mut ends = std::collections::HashMap::new();
    for node in found.iter().rev().filter(|node| node.kind() == kind) {
        let end = match node.child_by_field_name("right") {
            Some(right) if right.kind() == kind => chain_end(right, kind, &ends),
            Some(right) => right,
            None => *node,
        };
        ends.insert(node.id(), end);
    }
    ends
}

/// The end of the chain of `kind` assignments that starts at `value`.
///
/// See [`chain_ends`]. It is `value` itself when that is no assignment.
pub(crate) fn chain_end<'t>(
    value: tree_sitter::Node<'t>,
    kind: &str,
    ends: &std::collections::HashMap<usize, tree_sitter::Node<'t>>,
) -> tree_sitter::Node<'t> {
    let mut value = value;
    while value.kind() == kind {
        if let Some(end) = ends.get(&value.id()) {
            return *end;
        }
        let Some(next) = value.child_by_field_name("right") else {
            break;
        };
        value = next;
    }
    value
}

/// Visits every node under `root`, within what is left of `budget`.
///
/// It does not recurse, so a deep tree cannot overflow the stack.
pub(crate) fn for_each_node<'tree>(
    budget: &Budget,
    root: tree_sitter::Node<'tree>,
    mut visit: impl FnMut(tree_sitter::Node<'tree>),
) {
    let mut cursor = root.walk();
    loop {
        // Each node visited is a unit of the reader's own work.
        if !budget.walk(1) {
            return;
        }
        visit(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

/// The source text of `node`.
pub(crate) fn text<'s>(node: &tree_sitter::Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or_default()
}
