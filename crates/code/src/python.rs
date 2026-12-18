//! Inline Python, read with tree-sitter-python.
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
mod encoding;
mod environment;
mod imports;
mod methods;
pub(crate) mod node_kinds;
mod tables;
mod values;
mod walk;

use self::args::PythonArgs;

pub(crate) use self::encoding::declares_other_encoding;

pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    // CPython turns CRLF and a lone CR into a newline before it reads code
    // (`translate_newlines`). tree-sitter-python does not. So a comment that
    // ends at a CR would swallow the code after it.
    let translated = translate_newlines(code);
    let code = translated.as_str();
    let mut reader = PythonReader::new(code, budget, HashMap::new(), HashSet::new(), 0);
    // Code with an error is not read through it, and code whose parse is
    // stopped is not read.
    let Parsed::Tree(tree) = parse(reader.budget, code) else {
        reader.reading.unread(code);
        return reader.reading;
    };
    let root = tree.root_node();
    reader.collect_imports(root);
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
    matches!(parse(budget, &translate_newlines(code)), Parsed::Tree(_))
}

/// Whether `code` may hand a program it starts something to read on its input.
///
/// Such code gives a keyword argument `input` or `stdin` (`subprocess.run([…],
/// input=…)`), or uses a `communicate` or `stdin` member (`p.communicate(…)`,
/// `p.stdin.write(…)`). Code that does not parse may.
pub(super) fn gives_input(code: &str, budget: &Budget) -> bool {
    let code = translate_newlines(code);
    // Code not read, as code that does not parse, may.
    let Parsed::Tree(tree) = parse(budget, &code) else {
        return true;
    };
    let mut found = false;
    parse_budget::for_each_node(budget, tree.root_node(), |node| {
        let name = match node.kind() {
            node_kinds::KEYWORD_ARGUMENT => node.child_by_field_name("name"),
            node_kinds::ATTRIBUTE => node.child_by_field_name("attribute"),
            _ => None,
        };
        found |= name.is_some_and(|name| {
            matches!(
                parse_budget::text(&name, &code),
                "input" | "stdin" | "communicate"
            )
        });
        // `os.popen(command, 'w')` writes to the program's input: a `popen`
        // given more than its command may.
        found |= node.kind() == node_kinds::CALL && popen_given_more(node, &code);
        // `p['stdin']`, a member by a string.
        found |= node.kind() == node_kinds::SUBSCRIPT
            && node.child_by_field_name("subscript").is_some_and(|key| {
                let text = parse_budget::text(&key, &code).trim_matches(['\'', '"']);
                matches!(text, "stdin" | "input")
            });
    });
    // A walk cut short has not read the code: it may.
    found || budget.is_spent()
}

/// Whether `call` is a call of a `popen` (`os.popen`, `popen`) given more
/// than one argument.
fn popen_given_more(call: Node<'_>, code: &str) -> bool {
    let named = call
        .child_by_field_name("function")
        .is_some_and(|function| {
            let text = parse_budget::text(&function, code);
            text == "popen" || text.rsplit('.').next() == Some("popen")
        });
    named
        && call
            .child_by_field_name("arguments")
            .is_some_and(|arguments| arguments.named_child_count() > 1)
}

/// Whether `code` may hand a shell a list of words.
///
/// Such code makes a call whose first argument, or `args=`, is a list or a
/// tuple. The call is also given `shell=` with anything but `False`
/// (`subprocess.run(['del', 'x'], shell=True)`), or arguments that may carry it
/// (`**kw`, `*rest`, positional arguments past the list). Code that does not
/// parse may.
pub(super) fn gives_shell_a_list(code: &str, budget: &Budget) -> bool {
    let code = translate_newlines(code);
    // Code not read, as code that does not parse, may.
    let Parsed::Tree(tree) = parse(budget, &code) else {
        return true;
    };
    let mut found = false;
    parse_budget::for_each_node(budget, tree.root_node(), |node| {
        if node.kind() != node_kinds::CALL {
            return;
        }
        let Some(arguments) = node.child_by_field_name("arguments") else {
            return;
        };
        let mut cursor = arguments.walk();
        let given: Vec<Node<'_>> = arguments.named_children(&mut cursor).collect();
        let keyword = |argument: &Node<'_>, wanted: &str| {
            argument.kind() == node_kinds::KEYWORD_ARGUMENT
                && argument
                    .child_by_field_name("name")
                    .is_some_and(|name| parse_budget::text(&name, &code) == wanted)
        };
        // `shell=` given anything but `False`, or arguments that may carry
        // it: a `**` mapping, a `*` list, or positional arguments past the
        // list (`Popen(args, bufsize, …, shell)`).
        let positional = given
            .iter()
            .filter(|argument| {
                !matches!(
                    argument.kind(),
                    node_kinds::KEYWORD_ARGUMENT | node_kinds::DICTIONARY_SPLAT
                )
            })
            .count();
        let shell = positional > 1
            || given.iter().any(|argument| {
                matches!(
                    argument.kind(),
                    node_kinds::DICTIONARY_SPLAT | node_kinds::LIST_SPLAT
                )
            })
            || given.iter().any(|argument| {
                keyword(argument, "shell")
                    && argument.child_by_field_name("value").is_none_or(|value| {
                        !matches!(parse_budget::text(&value, &code), "False" | "0" | "None")
                    })
            });
        let list = |node: Option<Node<'_>>| {
            node.is_some_and(|node| matches!(node.kind(), node_kinds::LIST | node_kinds::TUPLE))
        };
        let listed = list(given.first().copied())
            || given.iter().any(|argument| {
                keyword(argument, "args") && list(argument.child_by_field_name("value"))
            });
        found |= shell && listed;
    });
    // A walk cut short has not read the code: it may.
    found || budget.is_spent()
}

/// Parses `code` as Python, within what is left of `budget`.
///
/// Some code is not read: code whose brackets nest deeper than
/// [`MAX_TREE_DEPTH`], or with more than [`pre_parse_scan::MAX_ODD_SPACES`]
/// spaces of [`pre_parse_scan::odd_space`] outside its strings and comments.
/// Some code is not parsed: code with a backtick outside them, or more than
/// [`pre_parse_scan::MAX_STARS_AFTER_OPERATORS`] stars where Python allows none
/// (see [`pre_parse_scan::python`]). Python refuses such code, and it is code
/// that does not parse.
pub(super) fn parse(budget: &Budget, code: &str) -> Parsed {
    parse_budget::parse(budget, &tree_sitter_python::LANGUAGE.into(), code, |code| {
        let scanned = pre_parse_scan::python(code);
        // What Python itself refuses is code that does not parse, before
        // anything else past a bound.
        let refusal =
            if scanned.backticks > 0 || scanned.marks > pre_parse_scan::MAX_STARS_AFTER_OPERATORS {
                Some(Refusal::Error)
            } else if scanned.depth > MAX_TREE_DEPTH
                || scanned.raw_depth > pre_parse_scan::MAX_RAW_DEPTH
                || scanned.raw_marks > pre_parse_scan::MAX_RAW_STARS
                || scanned.odd > pre_parse_scan::MAX_ODD_SPACES
            {
                Some(Refusal::Stopped)
            } else {
                None
            };
        (scanned, refusal)
    })
}

/// Returns `code` with CRLF and a lone CR made newlines, as Python reads them.
pub(crate) fn translate_newlines(code: &str) -> String {
    code.replace("\r\n", "\n").replace('\r', "\n")
}

struct PythonReader<'s> {
    src: &'s str,
    /// The work the parses of this code's reading call may do.
    ///
    /// The readers of the code inside it share it.
    budget: &'s Budget,
    /// The grammar's id of the field `right`, the value of an assignment.
    right: u16,
    /// What the names the code binds stand for, and the names worked out.
    cache: NameCache,
    /// The modules `import` and `__import__` bound, by their real names.
    ///
    /// A module reaches the modules it imported. So one handed on as a value
    /// can be used under a name the reader does not follow.
    modules: HashSet<String>,
    reading: Reading,
    /// The paths of the words a bound made dynamic.
    ///
    /// They are kept as paths handed to a call the reader does not know.
    collapsed: Collapsed,
    /// How many pieces of literal code (`exec("…")`) this code is inside.
    nesting: usize,
    /// Whether literal `exec` or `eval` code binds or uses a name the reader
    /// follows.
    ///
    /// That covers code given to them in this code, or in code inside it.
    shared: bool,
    /// The strings each name is set to in the code, as the reader knows
    /// them.
    constants: Constants,
    /// What the names the code sets to an archive or a config parser stand
    /// for.
    ///
    /// The values are `TAR`, `ZIP`, `CONFIG`, or more than one. A method call
    /// on one of them reads a file.
    objects: HashMap<String, u8>,
    /// Every name the code binds itself.
    ///
    /// Such a name is set, looped over, a parameter, a function, a class or an
    /// `as`. A call on one is a method of a value, not a function of a module.
    bound: HashSet<String>,
    /// The names the code defines as something to call.
    ///
    /// These are functions, classes, and names set to a `lambda`. Their own
    /// calls are read where written.
    callables: HashSet<String>,
    /// The names of the functions the code defines.
    ///
    /// A method call on a value of its own may be one (`obj.run()` with a `def
    /// run`).
    methods: HashSet<String>,
}

impl ActSink for PythonReader<'_> {
    fn sink(&mut self) -> (&mut Reading, &mut Collapsed) {
        (&mut self.reading, &mut self.collapsed)
    }
}

impl PathArgs<PythonArgs<'_>> for PythonReader<'_> {
    fn path_target(&mut self, args: &PythonArgs<'_>, at: usize, names: &[&str]) -> Option<Arg> {
        self.target(args, at, names)
    }
}

impl<'s> PythonReader<'s> {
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
            right: tree_sitter::Language::from(tree_sitter_python::LANGUAGE)
                .field_id_for_name("right")
                .map_or(0, u16::from),
            cache: NameCache::new(aliases),
            modules,
            reading: Reading::default(),
            collapsed: Collapsed::default(),
            nesting,
            shared: false,
            constants: Constants::default(),
            objects: HashMap::new(),
            bound: HashSet::new(),
            callables: HashSet::new(),
            methods: HashSet::new(),
        }
    }
}
