//! Inline JavaScript (Node, Bun, Deno), read with tree-sitter-javascript.
//!
//! The reader finds the calls that delete, write, move and run, with the paths
//! they name.

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::act_sink::ActSink;
use crate::arg::Arg;
use crate::file_ops::PathArgs;
use crate::parse_budget::{self, Budget, Parsed, Refusal, MAX_TREE_DEPTH};
use crate::pre_parse_scan;
use crate::resolved_names::NameCache;

use super::{Act, Collapsed, Constants, Reading};

mod args;
mod call_kinds;
mod calls;
mod constants;
mod environment;
mod imports;
mod methods;
pub(crate) mod node_kinds;
mod tables;
mod values;
mod walk;

use self::args::JavaScriptArgs;

pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    let ended = end_hashbang(code);
    let code = ended.as_str();
    let mut reader = JavaScriptReader::new(code, budget, HashMap::new(), HashSet::new(), 0);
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

/// Whether `code` may hand a program it starts something to read on its input.
///
/// Such code gives an option `input`, `stdin` or `stdio` (`execSync(…, { input
/// })`), or uses a `stdin` member (`child.stdin.write(…)`). Code that does not
/// parse may.
pub(super) fn gives_input(code: &str, budget: &Budget) -> bool {
    let code = end_hashbang(code);
    // Code not read, as code that does not parse, may.
    let Parsed::Tree(tree) = parse(budget, &code) else {
        return true;
    };
    let mut found = false;
    parse_budget::for_each_node(budget, tree.root_node(), |node| {
        let name = match node.kind() {
            node_kinds::PAIR | node_kinds::PAIR_PATTERN => node.child_by_field_name("key"),
            node_kinds::MEMBER_EXPRESSION => node.child_by_field_name("property"),
            node_kinds::SUBSCRIPT_EXPRESSION => node.child_by_field_name("index"),
            node_kinds::SHORTHAND_PROPERTY_IDENTIFIER
            | node_kinds::SHORTHAND_PROPERTY_IDENTIFIER_PATTERN => Some(node),
            _ => None,
        };
        found |= name.is_some_and(|name| {
            let text = parse_budget::text(&name, &code).trim_matches(['\'', '"', '`']);
            matches!(text, "input" | "stdin" | "stdio")
        });
    });
    // A walk cut short has not read the code: it may.
    found || budget.is_spent()
}

/// Whether `code` may hand a shell a list of words.
///
/// One such call is given an array of words, and options that may hold
/// `shell: true`. The options may hold it when they are not an object written
/// out without a spread (a name, a call, `{ ...o }`). Any call with a spread
/// among its arguments is another. An object written out is read for `shell`
/// where the call is read. Code that does not parse may.
pub(super) fn gives_shell_a_list(code: &str, budget: &Budget) -> bool {
    let code = end_hashbang(code);
    // Code not read, as code that does not parse, may.
    let Parsed::Tree(tree) = parse(budget, &code) else {
        return true;
    };
    let mut found = false;
    parse_budget::for_each_node(budget, tree.root_node(), |node| {
        if node.kind() != node_kinds::CALL_EXPRESSION {
            return;
        }
        let Some(arguments) = node.child_by_field_name("arguments") else {
            return;
        };
        let mut cursor = arguments.walk();
        let given: Vec<Node<'_>> = arguments.named_children(&mut cursor).collect();
        if given
            .iter()
            .any(|argument| argument.kind() == node_kinds::SPREAD_ELEMENT)
        {
            found = true;
            return;
        }
        let Some(array) = given
            .iter()
            .position(|argument| argument.kind() == node_kinds::ARRAY)
        else {
            return;
        };
        found |= given[array + 1..]
            .iter()
            .any(|argument| match argument.kind() {
                node_kinds::OBJECT => {
                    let mut cursor = argument.walk();
                    let spread = argument
                        .named_children(&mut cursor)
                        .any(|member| member.kind() == node_kinds::SPREAD_ELEMENT);
                    spread
                }
                node_kinds::ARROW_FUNCTION
                | node_kinds::FUNCTION_EXPRESSION
                | node_kinds::FUNCTION => false,
                _ => true,
            });
    });
    // A walk cut short has not read the code: it may.
    found || budget.is_spent()
}

/// Parses `code` as JavaScript, within what is left of `budget`.
///
/// Some code is not read: code whose brackets and templates nest deeper than
/// [`MAX_TREE_DEPTH`], as the text is read or on its bytes alone. Code with
/// more than [`pre_parse_scan::MAX_AWAITED_SLASHES`] `await`s before a `/` is
/// not read either (see [`pre_parse_scan::javascript`]). Nor is code with more
/// than [`pre_parse_scan::MAX_ODD_SPACES`] spaces of
/// [`pre_parse_scan::odd_space`] outside its strings and comments.
pub(super) fn parse(budget: &Budget, code: &str) -> Parsed {
    parse_budget::parse(
        budget,
        &tree_sitter_javascript::LANGUAGE.into(),
        code,
        |code| {
            let scanned = pre_parse_scan::javascript(code);
            let refused = scanned.depth > MAX_TREE_DEPTH
                || scanned.raw_depth > pre_parse_scan::MAX_RAW_DEPTH
                || scanned.marks > pre_parse_scan::MAX_AWAITED_SLASHES
                || scanned.odd > pre_parse_scan::MAX_ODD_SPACES
                || scanned.classed > 0;
            (scanned, refused.then_some(Refusal::Stopped))
        },
    )
}

/// Returns `code` with its hashbang line (`#!…`) ended as JavaScript ends it.
///
/// JavaScript ends it at any line terminator: `\r`, U+2028 and U+2029 as well
/// as `\n`. tree-sitter-javascript ends it at `\n` only. So the code after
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

struct JavaScriptReader<'s> {
    src: &'s str,
    /// The work the parses of this code's reading call may do.
    ///
    /// The readers of the code inside it share it.
    budget: &'s Budget,
    /// The grammar's id of the field `right`, the value of an assignment.
    right: u16,
    /// What the names the code binds stand for, and the names worked out.
    cache: NameCache,
    /// The modules `require` and `import` named.
    ///
    /// A module is an object that holds the calls the reader looks for. Handed
    /// on as a value, it may come back under a name the reader does not follow.
    modules: HashSet<String>,
    reading: Reading,
    /// The paths of the words a bound made dynamic.
    ///
    /// They are kept as paths handed to a call the reader does not know.
    collapsed: Collapsed,
    /// How many pieces of literal code (`eval("…")`) this code is inside.
    nesting: usize,
    /// Whether literal `eval` code here binds or uses a name the reader
    /// follows.
    ///
    /// That covers code given to `eval` in this code, or in code inside it.
    shared: bool,
    /// The strings each name is set to in the code, as the reader knows
    /// them.
    constants: Constants,
    /// Every name the code binds itself.
    ///
    /// Such a name is set, looped over, a parameter, a function, a class or a
    /// `catch`. A call on one is a method of a value, not a function of a
    /// module.
    bound: HashSet<String>,
    /// The names the code defines as something to call.
    ///
    /// These are functions, classes, and names set to an arrow function. Their
    /// own calls are read where written.
    callables: HashSet<String>,
    /// The names of the methods and functions the code defines.
    ///
    /// A method call on a value of its own may be one (`obj.run()` with a
    /// `run() {}`).
    methods: HashSet<String>,
}

impl ActSink for JavaScriptReader<'_> {
    fn sink(&mut self) -> (&mut Reading, &mut Collapsed) {
        (&mut self.reading, &mut self.collapsed)
    }
}

impl PathArgs<JavaScriptArgs<'_>> for JavaScriptReader<'_> {
    fn path_target(
        &mut self,
        args: &JavaScriptArgs<'_>,
        at: usize,
        _names: &[&str],
    ) -> Option<Arg> {
        self.target(args, at)
    }
}

impl<'s> JavaScriptReader<'s> {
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
            cache: NameCache::new(aliases),
            modules,
            reading: Reading::default(),
            collapsed: Collapsed::default(),
            nesting,
            shared: false,
            constants: Constants::default(),
            bound: HashSet::new(),
            callables: HashSet::new(),
            methods: HashSet::new(),
        }
    }
}
