//! Inline JavaScript (Node, Bun, Deno): the calls that delete, write, move
//! and run, with the paths they name, found with tree-sitter-javascript.

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use super::{Act, Constants, Reading};
use crate::scan;
use crate::unit::{self, Budget, Parsed, Refusal, MAX_TREE_DEPTH};

mod args;
mod calls;
mod constants;
mod environment;
mod imports;
mod kinds;
mod methods;
mod tables;
mod values;
mod walk;

pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    let ended = end_hashbang(code);
    let code = ended.as_str();
    let mut reader = Reader::new(code, budget, HashMap::new(), HashSet::new(), 0);
    // Code with an error is not read through it, and code whose parse is
    // stopped is not read.
    let Parsed::Tree(tree) = parse(reader.budget, code) else {
        reader.reading.unread(code);
        return reader.reading;
    };
    let root = tree.root_node();
    reader.collect_aliases(root);
    reader.walk_all(root);
    // Code inside it whose parse was stopped is not read, wherever the
    // reader met it.
    if reader.budget.spent().stopped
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

/// Whether `code` parses whole, read as [`read`] reads it.
///
/// Code whose parse is stopped (see [`Budget`]) is not said to parse.
pub(super) fn parses(code: &str, budget: &Budget) -> bool {
    matches!(parse(budget, &end_hashbang(code)), Parsed::Tree(_))
}

/// Whether `code` may hand a program it starts something to read on its
/// input: an option `input`, `stdin` or `stdio` (`execSync(…, { input })`),
/// or a `stdin` member (`child.stdin.write(…)`). Code that does not parse
/// may.
pub(super) fn gives_input(code: &str, budget: &Budget) -> bool {
    let code = end_hashbang(code);
    // Code not read, as code that does not parse, may.
    let Parsed::Tree(tree) = parse(budget, &code) else {
        return true;
    };
    let mut found = false;
    unit::for_each_node(budget, tree.root_node(), |node| {
        let name = match node.kind() {
            "pair" | "pair_pattern" => node.child_by_field_name("key"),
            "member_expression" => node.child_by_field_name("property"),
            "subscript_expression" => node.child_by_field_name("index"),
            "shorthand_property_identifier" | "shorthand_property_identifier_pattern" => Some(node),
            _ => None,
        };
        found |= name.is_some_and(|name| {
            let text = unit::text(&name, &code).trim_matches(['\'', '"', '`']);
            matches!(text, "input" | "stdin" | "stdio")
        });
    });
    // A walk cut short has not read the code: it may.
    found || budget.is_spent()
}

/// Whether `code` may hand a shell a list of words: a call given an array
/// of words and options that are not an object written out without a
/// spread (a name, a call, `{ ...o }`), which may hold `shell: true`, or any
/// call with a spread among its arguments. An object written out is read for `shell`
/// where the call is read. Code that does not parse may.
pub(super) fn gives_shell_a_list(code: &str, budget: &Budget) -> bool {
    let code = end_hashbang(code);
    // Code not read, as code that does not parse, may.
    let Parsed::Tree(tree) = parse(budget, &code) else {
        return true;
    };
    let mut found = false;
    unit::for_each_node(budget, tree.root_node(), |node| {
        if node.kind() != "call_expression" {
            return;
        }
        let Some(arguments) = node.child_by_field_name("arguments") else {
            return;
        };
        let mut cursor = arguments.walk();
        let given: Vec<Node<'_>> = arguments.named_children(&mut cursor).collect();
        if given
            .iter()
            .any(|argument| argument.kind() == "spread_element")
        {
            found = true;
            return;
        }
        let Some(array) = given.iter().position(|argument| argument.kind() == "array") else {
            return;
        };
        found |= given[array + 1..]
            .iter()
            .any(|argument| match argument.kind() {
                "object" => {
                    let mut cursor = argument.walk();
                    let spread = argument
                        .named_children(&mut cursor)
                        .any(|member| member.kind() == "spread_element");
                    spread
                }
                "arrow_function" | "function_expression" | "function" => false,
                _ => true,
            });
    });
    // A walk cut short has not read the code: it may.
    found || budget.is_spent()
}

/// Parse `code` as JavaScript, within what is left of `budget`. Code whose
/// brackets and templates nest deeper than [`MAX_TREE_DEPTH`] (as the text is
/// read, or on its bytes alone),
/// with more than [`scan::MAX_AWAITED_SLASHES`] `await`s before a `/` (see
/// [`scan::javascript`]), or with more than [`scan::MAX_ODD_SPACES`] spaces
/// of [`scan::odd_space`] outside its strings and comments, is not read.
pub(super) fn parse(budget: &Budget, code: &str) -> Parsed {
    unit::parse(
        budget,
        &tree_sitter_javascript::LANGUAGE.into(),
        code,
        |code| {
            let scanned = scan::javascript(code);
            let refused = scanned.depth > MAX_TREE_DEPTH
                || scanned.raw_depth > scan::MAX_RAW_DEPTH
                || scanned.marks > scan::MAX_AWAITED_SLASHES
                || scanned.odd > scan::MAX_ODD_SPACES
                || scanned.classed > 0;
            (scanned, refused.then_some(Refusal::Stopped))
        },
    )
}

/// `code` with the line a hashbang (`#!…`) starts ended as JavaScript ends
/// it: at any line terminator, which is `\r`, U+2028 and U+2029 as well as
/// `\n`. tree-sitter-javascript ends it at `\n` only, so the code after
/// another terminator would be read as part of the comment, and not read.
pub(crate) fn end_hashbang(code: &str) -> String {
    if code.starts_with("#!") {
        if let Some((at, terminator)) = code
            .char_indices()
            .find(|(_, c)| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
        {
            if terminator != '\n' {
                let mut ended = String::with_capacity(code.len());
                ended.push_str(&code[..at]);
                ended.push('\n');
                ended.push_str(&code[at + terminator.len_utf8()..]);
                return ended;
            }
        }
    }
    code.to_string()
}

struct Reader<'s> {
    src: &'s str,
    /// The work the parses of the call that reads this code may do, shared
    /// with the readers of the code inside it.
    budget: &'s Budget,
    /// The grammar's id of the field `right`, the value of an assignment.
    right: u16,
    /// What each name a `require`, an `import` or a destructuring binds
    /// stands for: `rm` from `const { rm } = require('fs/promises')` is
    /// `fs.promises.rm`.
    aliases: HashMap<String, String>,
    /// The modules `require` and `import` named: an object that holds the
    /// calls the reader looks for, which handed on as a value may come back
    /// under a name it does not follow.
    modules: HashSet<String>,
    /// The dotted name of each node, found once: a chain of members is asked
    /// for from each node in it, and would be built again each time. Only
    /// filled once the names `require` and `import` bound are all known.
    names: HashMap<usize, Option<String>>,
    /// The bytes the names in `names` take (see [`unit::NAMES_KEPT`]).
    kept: usize,
    walking: bool,
    reading: Reading,
    /// The paths of the words a bound made ones only known when the code
    /// runs, kept as paths handed to a call it does not know.
    collapsed: super::Collapsed,
    /// How many pieces of literal code (`eval("…")`) this code is inside.
    nesting: usize,
    /// Whether literal code given to `eval` in this code, or in code inside
    /// it, binds or uses a name the reader follows.
    shared: bool,
    /// The strings each name is set to in the code, as the reader knows
    /// them.
    constants: Constants,
    /// Whether a name is put back as its constant. Only where a file is
    /// read: a path the reader cannot name is no more than unknown, and a
    /// delete or a write to it is judged as such.
    constants_on: bool,
    /// Every name the code binds itself (set, looped over, a parameter, a
    /// function, a class, a `catch`): a call on one is a method of a value,
    /// not a function of a module.
    bound: HashSet<String>,
    /// The names the code defines as something to call: a function, a class,
    /// or a name set to an arrow function. Their own calls are read where
    /// written.
    callables: HashSet<String>,
    /// The names of the methods and functions the code defines, which a
    /// method call on a value of its own may be (`obj.run()` with a `run() {}`).
    methods: HashSet<String>,
}

impl<'s> Reader<'s> {
    fn new(
        src: &'s str,
        budget: &'s Budget,
        aliases: HashMap<String, String>,
        modules: HashSet<String>,
        nesting: usize,
    ) -> Self {
        Self {
            src,
            budget,
            right: tree_sitter::Language::from(tree_sitter_javascript::LANGUAGE)
                .field_id_for_name("right")
                .map_or(0, u16::from),
            aliases,
            modules,
            names: HashMap::new(),
            kept: 0,
            walking: false,
            reading: Reading::default(),
            collapsed: super::Collapsed::default(),
            nesting,
            shared: false,
            constants: Constants::default(),
            constants_on: false,
            bound: HashSet::new(),
            callables: HashSet::new(),
            methods: HashSet::new(),
        }
    }
}
