//! Inline Ruby, read with tree-sitter-ruby.
//!
//! The reader finds the calls that delete, write, move and run, with the paths
//! they name.
//!
//! A call is found by its receiver and its name (`File.delete`,
//! `FileUtils.rm_rf`, `system`). Its receiver is a constant as written:
//! `FileUtils::Verbose` is `FileUtils`, and `Kernel` and `self` are none. A
//! path is a literal string, `Dir.home`, `ENV["HOME"]`, `File.join`,
//! `File.expand_path`, `Pathname`, and `+` and `#{…}` made only of those. A
//! name the code sets is a dynamic path. What the reader has no row for is an
//! `Unread` act, or an `Opaque` one where it is given a path.

use std::collections::HashSet;

use tree_sitter::Node;

use super::{walk, Act, Parts, Reading};
use crate::parse_budget::{self, Budget, Parsed, Refusal, MAX_TREE_DEPTH};
use crate::pre_parse_scan;
use crate::ruby_perl_shared::ScriptReader;

mod calls;
mod known;
pub(crate) mod node_kinds;
mod opens;
mod processes;
mod strings;
mod tables;
mod values;
mod walk;

use self::strings::arguments;
use self::strings::key_name;
use self::tables::OPEN3;
use self::tables::RUNS;

pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    let mut reading = Reading::default();
    // Code that declares an encoding other than UTF-8 is read by Ruby as
    // other text than the reader sees.
    if declares_other_encoding(code) {
        reading.unread(code);
        return reading;
    }
    // Code with an error is not read through it, and code whose parse is
    // stopped is not read.
    let Parsed::Tree(tree) = parse(budget, code) else {
        reading.unread(code);
        return reading;
    };
    let root = tree.root_node();
    let mut reader = RubyReader {
        src: code,
        budget,
        reading,
        fetched: HashSet::new(),
        fileutils: false,
        nesting: 0,
    };
    // A first line `#!…` is read by Ruby when it runs the code as a file.
    if shebang_runs_more(code) {
        reader.reading.unread(code);
    }
    reader.prepare(root);
    walk(budget, root, |node, _, _| {
        reader.visit(node);
        true
    });
    reader.past_end(root);
    // Code inside it whose parse was stopped is not read, wherever the
    // reader met it, and so is code whose walk ran out.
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

/// Whether a `#!` first line makes Ruby run more than the code.
///
/// Ruby reads the line when it runs `code` as a file. Ruby applies the switches
/// on the line: `-r` and `-I` load files, `-C` changes the folder, and `-x`
/// skips lines. A line that has no `ruby` in it names a program, and Ruby runs
/// that program. Whatever is on the line after its program, any word that
/// starts with a `-`, counts.
pub(super) fn shebang_runs_more(code: &str) -> bool {
    let Some(line) = code.lines().next().and_then(|line| line.strip_prefix("#!")) else {
        return false;
    };
    !line.contains("ruby") || line.split_whitespace().any(|word| word.starts_with('-'))
}

/// Whether `code` parses whole, read as [`read`] reads it.
///
/// Code whose parse is stopped (see [`Budget`]) is not said to parse.
pub(super) fn parses(code: &str, budget: &Budget) -> bool {
    matches!(parse(budget, code), Parsed::Tree(_))
}

/// Whether `code` may hand a program it starts something to read on its input.
///
/// Such code gives an option `in` or `stdin_data` (`Open3.capture2('sh',
/// stdin_data: …)`), or calls a `popen` of `Open3`, which hands back the
/// program's input. A call of `IO.popen` given more than its command
/// (`IO.popen('sh', 'w')`) counts too. Code that does not parse may.
pub(super) fn gives_input(code: &str, budget: &Budget) -> bool {
    // Code not read, as code that does not parse, may.
    let Parsed::Tree(tree) = parse(budget, code) else {
        return true;
    };
    let mut found = false;
    parse_budget::for_each_node(budget, tree.root_node(), |node| match node.kind() {
        node_kinds::PAIR => {
            found |= node
                .child_by_field_name("key")
                .is_some_and(|key| matches!(key_name(key, code), "in" | "stdin_data" | "stdin"));
        }
        node_kinds::CALL => {
            let name = node
                .child_by_field_name("method")
                .map_or("", |method| parse_budget::text(&method, code));
            let given = node
                .child_by_field_name("arguments")
                .map_or(0, |arguments| arguments.named_child_count());
            found |= matches!(
                name,
                "popen2" | "popen2e" | "popen3" | "pipeline_w" | "pipeline_rw" | "stdin"
            ) || (name == "popen" && given > 1);
        }
        _ => {}
    });
    // A walk cut short has not read the code: it may.
    found || budget.is_spent()
}

/// Whether `code` may hand a shell a list of words.
///
/// Such code calls what starts a program (`system`, `exec`, `spawn`,
/// `IO.popen`, `Open3`). It counts when given more than one word, an array, or
/// words spread from a name. On Windows Ruby joins such words into a line a
/// shell may read (a batch file's). Code that does not parse may.
pub(super) fn gives_shell_a_list(code: &str, budget: &Budget) -> bool {
    // Code not read, as code that does not parse, may.
    let Parsed::Tree(tree) = parse(budget, code) else {
        return true;
    };
    let mut found = false;
    parse_budget::for_each_node(budget, tree.root_node(), |node| {
        if node.kind() != node_kinds::CALL {
            return;
        }
        let name = node
            .child_by_field_name("method")
            .map_or("", |method| parse_budget::text(&method, code));
        if !RUNS.contains(&name) && !OPEN3.contains(&name) && name != "popen" {
            return;
        }
        let words: Vec<Node<'_>> = arguments(node)
            .into_iter()
            .filter(|argument| !matches!(argument.kind(), node_kinds::PAIR | node_kinds::HASH))
            .collect();
        found |= words.len() > 1
            || words
                .iter()
                .any(|word| matches!(word.kind(), node_kinds::ARRAY | node_kinds::SPLAT_ARGUMENT));
    });
    // A walk cut short has not read the code: it may.
    found || budget.is_spent()
}

/// Parses `code` as Ruby, within what is left of `budget`.
///
/// Some code is not read: code whose openers nest deeper than
/// [`MAX_TREE_DEPTH`], as the text is read or on its bytes alone. Code that
/// goes past what the grammar's scanner holds is not read either. Nor is code
/// that holds a character the scanner reads by the host's C library (see
/// [`pre_parse_scan::ruby`]).
pub(super) fn parse(budget: &Budget, code: &str) -> Parsed {
    parse_budget::parse(budget, &tree_sitter_ruby::LANGUAGE.into(), code, |code| {
        let scanned = pre_parse_scan::ruby(code);
        let refused = scanned.depth > MAX_TREE_DEPTH
            || scanned.raw_depth > MAX_TREE_DEPTH
            || scanned.marks > 0
            || scanned.classed > 0;
        (scanned, refused.then_some(Refusal::Stopped))
    })
}

/// Whether Ruby reads `code` as other text than the reader does.
///
/// It does when a magic comment declares an encoding other than UTF-8
/// (`# encoding: shift_jis`) and the code is not all ASCII. The comment is in
/// the first line, or the second after a `#!` line. Ruby reads no source in
/// an encoding that is not ASCII-compatible. So ASCII code reads the same in
/// any.
pub(super) fn declares_other_encoding(code: &str) -> bool {
    if code.is_ascii() {
        return false;
    }
    let mut lines = code.lines();
    let first = lines.next().unwrap_or_default();
    let candidates = if first.starts_with("#!") {
        [lines.next(), None]
    } else {
        [Some(first), None]
    };
    candidates.into_iter().flatten().any(|line| {
        let Some(comment) = line.trim_start().strip_prefix('#') else {
            return false;
        };
        let lower = comment.to_ascii_lowercase();
        lower.match_indices("coding").any(|(at, word)| {
            let Some(rest) = lower[at + word.len()..].strip_prefix([':', '=']) else {
                return false;
            };
            let name: String = rest
                .trim_start()
                .chars()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .collect();
            !matches!(name.replace('_', "-").as_str(), "utf-8" | "utf8")
        })
    })
}

/// What the receiver of a call is.
enum Receiver {
    /// None: a call of `Kernel` (also `self.x`, `Kernel.x`).
    Kernel,
    /// A constant, as written (`File`, `Net::HTTP`, `FileUtils`).
    Named(String),
    /// A `Pathname` of a path: `Pathname.new(p)`, `Pathname(p)`.
    Path(Parts),
    /// Any other value.
    Value,
}

struct RubyReader<'s, 'b> {
    src: &'s str,
    budget: &'b Budget,
    reading: Reading,
    /// The names the code sets to what it fetches from the network.
    fetched: HashSet<String>,
    /// Whether the code includes `FileUtils`, whose calls it then makes by
    /// their names alone.
    fileutils: bool,
    /// How deep the evaluation of a string is (see [`RubyReader::parts`]).
    nesting: usize,
}

impl RubyReader<'_, '_> {
    fn unread(&mut self, node: Node<'_>) {
        let text = self.text(node).to_string();
        self.reading.unread(&text);
    }
}
