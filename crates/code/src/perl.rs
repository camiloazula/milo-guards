//! Inline Perl, read with ts-parser-perl behind the crate's `perl` feature.
//!
//! The reader finds the calls that delete, write, move and run, with the paths
//! they name.
//!
//! A call is found by its name as written, bare or qualified (`unlink`,
//! `CORE::unlink`, `File::Path::rmtree`), with or without parentheses.
//!
//! A path is one of these:
//! - a literal string: `'…'`, `q()`, `qq()`, or `"…"` that interpolates
//!   nothing or only `$ENV{HOME}`;
//! - `$ENV{HOME}`, the home directory;
//! - a `.` join of those;
//! - `File::Spec->catfile` or `catdir` of those;
//! - `glob('…')`.
//!
//! What the code sets is a dynamic path. A call the reader has no row for is an
//! `Unread` act. The exceptions are a built-in that only works on values and a
//! sub the code declares. Perl has no import that is not a `use`. A `use` of
//! anything beyond a few pragmas and the modules the reader has rows for is
//! `Unread` too.
//!
//! Nothing is understood (see [`crate::read_whole`]): [`read`] finds the acts,
//! and a caller that finds none in Perl says unknown.

use std::collections::HashSet;

use tree_sitter::Node;

use super::{walk, Act, Reading};
use crate::parse_budget::{self, Budget, Parsed, Refusal, MAX_TREE_DEPTH};
use crate::pre_parse_scan;
use crate::ruby_perl_shared::ScriptReader;

mod calls;
pub(crate) mod node_kinds;
mod opens;
mod shape;
mod tables;
mod values;
mod walk;

/// Returns the reading of Perl `code`: the acts it is certain to do.
///
/// Code with an error, and code whose parse is stopped, is not read through: an
/// `Unread` alone.
pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    let mut reading = Reading::default();
    let Parsed::Tree(tree) = parse(budget, code) else {
        reading.unread(code);
        return reading;
    };
    let root = tree.root_node();
    let mut reader = PerlReader {
        src: code,
        budget,
        reading,
        declared: HashSet::new(),
        nesting: 0,
    };
    // A first line `#!…` is read by Perl when it runs the code as a file.
    if shebang_runs_more(code) {
        reader.reading.unread(code);
    }
    reader.prepare(root);
    walk(budget, root, |node, field, above| {
        reader.visit(node, field, above);
        true
    });
    // A walk that ran out is code not read.
    if budget.is_spent()
        && !reader
            .reading
            .acts
            .iter()
            .any(|act| matches!(act, Act::Unread(_)))
    {
        reader.reading.unread(code);
    }
    reader.reading
}

/// Whether a `#!` first line makes Perl run more than the code.
///
/// Perl reads the line when it runs `code` as a file. Perl applies the switches
/// on the line (`-n`, `-p`, `-i`, `-M`, `-I`, `-x` …). A line that has no
/// `perl` in it names a program, and Perl runs that program. Whatever is on the
/// line after its program, any word that starts with a `-`, counts.
pub(super) fn shebang_runs_more(code: &str) -> bool {
    let Some(line) = code.lines().next().and_then(|line| line.strip_prefix("#!")) else {
        return false;
    };
    !line.contains("perl") || line.split_whitespace().any(|word| word.starts_with('-'))
}

/// Whether `code` parses whole, read as [`read`] reads it.
///
/// Code whose parse is stopped (see [`Budget`]) is not said to parse.
pub(super) fn parses(code: &str, budget: &Budget) -> bool {
    matches!(parse(budget, code), Parsed::Tree(_))
}

/// Whether `code` may hand a program it starts something to read on its
/// input.
///
/// It may by an `open` of a pipe to a program (`|-`, a leading `|`, a dynamic
/// mode), by `open2` and by `open3`. Code that does not parse may.
pub(super) fn gives_input(code: &str, budget: &Budget) -> bool {
    let Parsed::Tree(tree) = parse(budget, code) else {
        return true;
    };
    let mut reader = PerlReader::new(code, budget);
    let mut found = false;
    parse_budget::for_each_node(budget, tree.root_node(), |node| {
        let Some(call) = reader.shape(node) else {
            return;
        };
        let base = call.base();
        found |=
            matches!(base, "open2" | "open3") && call.qualifier_is(&["IPC::Open2", "IPC::Open3"]);
        if base == "open" && call.qualified().is_none() {
            found |= reader.open_pipes_to(&call.args);
        }
    });
    found || budget.is_spent()
}

/// Whether `code` may hand a shell a list of words.
///
/// Such code calls what starts a program (`system`, `exec`, `open2`, `open3`, a
/// list `open` of a pipe). It counts when given more than one word, an array,
/// or a program in a block (`system { $p } @args`). On Windows Perl joins such
/// words into a line a shell may read. Code that does not parse may.
pub(super) fn gives_shell_a_list(code: &str, budget: &Budget) -> bool {
    let Parsed::Tree(tree) = parse(budget, code) else {
        return true;
    };
    let reader = PerlReader::new(code, budget);
    let mut found = false;
    parse_budget::for_each_node(budget, tree.root_node(), |node| {
        let Some(call) = reader.shape(node) else {
            return;
        };
        let base = call.base();
        let words: &[Node<'_>] = match base {
            "system" | "exec" if call.qualified().is_none() => &call.args,
            "open2" if call.qualifier_is(&["IPC::Open2"]) => call.args.get(2..).unwrap_or_default(),
            "open3" if call.qualifier_is(&["IPC::Open3"]) => call.args.get(3..).unwrap_or_default(),
            "open" if call.qualified().is_none() && call.args.len() > 3 => &call.args[2..],
            _ => return,
        };
        found |= call.indirect.is_some()
            || words.len() > 1
            || words.iter().any(|word| word.kind() == node_kinds::ARRAY);
    });
    found || budget.is_spent()
}

/// Parses `code` as Perl, within what is left of `budget`.
///
/// Some code is not read:
/// - code whose openers nest deeper than [`MAX_TREE_DEPTH`];
/// - code that goes past what the grammar's scanner holds;
/// - code that holds a character the scanner reads by the host's C library
///   (see [`pre_parse_scan::perl`]).
///
/// Such code is code with an error. The grammar closes some constructs the code
/// leaves open at its end, where Perl raises. It closes them with a token of
/// its own that holds no text (`print (` and `foo(1,` get a `)` that is not
/// there), or with an `unterminated_quote`. And a `pod` that starts a line in
/// the middle of an expression (`my $x` and then `=foo();`) is read by the
/// grammar as a document. Perl reads an assignment there. A document is read
/// only after a statement that ends (see [`PerlReader::visit`]).
pub(super) fn parse(budget: &Budget, code: &str) -> Parsed {
    let parsed = parse_budget::parse(budget, &ts_parser_perl::LANGUAGE.into(), code, |code| {
        let scanned = pre_parse_scan::perl(code);
        let refused = scanned.depth > MAX_TREE_DEPTH
            || scanned.raw_depth > MAX_TREE_DEPTH
            || scanned.marks > 0
            || scanned.classed > 0;
        (scanned, refused.then_some(Refusal::Stopped))
    });
    let Parsed::Tree(tree) = parsed else {
        return parsed;
    };
    let mut closed = true;
    parse_budget::for_each_node(budget, tree.root_node(), |node| {
        if node.kind() == node_kinds::UNTERMINATED_QUOTE
            || (node.child_count() == 0
                && !node.is_named()
                && node.start_byte() == node.end_byte()
                && node.kind() != "\0")
        {
            closed = false;
        }
    });
    if budget.is_spent() {
        return Parsed::Stopped;
    }
    if closed {
        Parsed::Tree(tree)
    } else {
        budget.met_error();
        Parsed::Error
    }
}

struct PerlReader<'s, 'b> {
    src: &'s str,
    budget: &'b Budget,
    reading: Reading,
    /// The names of the subs the code declares.
    ///
    /// A call of one is read where the sub is, and is no call the reader does
    /// not know.
    declared: HashSet<String>,
    /// How deep the evaluation of a string is (see [`PerlReader::parts`]).
    nesting: usize,
}

impl<'s, 'b> PerlReader<'s, 'b> {
    fn new(src: &'s str, budget: &'b Budget) -> Self {
        Self {
            src,
            budget,
            reading: Reading::default(),
            declared: HashSet::new(),
            nesting: 0,
        }
    }

    fn unread(&mut self, node: Node<'_>) {
        // One act says as much as a run of them.
        if matches!(self.reading.acts.last(), Some(Act::Unread(_))) {
            return;
        }
        let text = self.text(node).to_string();
        self.reading.unread(&text);
    }
}
