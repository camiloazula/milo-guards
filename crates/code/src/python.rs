//! Inline Python: the calls that delete, write, move and run, with the
//! paths they name, found with tree-sitter-python.

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use super::{Act, Constants, Reading};
use crate::scan;
use crate::unit::{self, Budget, Parsed, Refusal, MAX_TREE_DEPTH};

mod args;
mod calls;
mod constants;
mod encoding;
mod environment;
mod imports;
mod kinds;
mod methods;
mod tables;
mod values;
mod walk;

pub(crate) use self::encoding::declares_other_encoding;

pub(super) fn read(code: &str, budget: &Budget) -> Reading {
    // CPython turns CRLF and a lone CR into a newline before it reads code
    // (`translate_newlines`); tree-sitter-python does not, so a comment that
    // ends at a CR would swallow the code after it.
    let translated = translate_newlines(code);
    let code = translated.as_str();
    let mut reader = Reader::new(code, budget, HashMap::new(), HashSet::new(), 0);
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

/// Whether `code` may hand a program it starts something to read on its
/// input: a keyword argument `input` or `stdin` (`subprocess.run([…],
/// input=…)`), or a `communicate` or `stdin` member (`p.communicate(…)`,
/// `p.stdin.write(…)`). Code that does not parse may.
pub(super) fn gives_input(code: &str, budget: &Budget) -> bool {
    let code = translate_newlines(code);
    // Code not read, as code that does not parse, may.
    let Parsed::Tree(tree) = parse(budget, &code) else {
        return true;
    };
    let mut found = false;
    unit::for_each_node(budget, tree.root_node(), |node| {
        let name = match node.kind() {
            "keyword_argument" => node.child_by_field_name("name"),
            "attribute" => node.child_by_field_name("attribute"),
            _ => None,
        };
        found |= name.is_some_and(|name| {
            matches!(unit::text(&name, &code), "input" | "stdin" | "communicate")
        });
        // `os.popen(command, 'w')` writes to the program's input: a `popen`
        // given more than its command may.
        found |= node.kind() == "call" && popen_given_more(node, &code);
        // `p['stdin']`, a member by a string.
        found |= node.kind() == "subscript"
            && node.child_by_field_name("subscript").is_some_and(|key| {
                let text = unit::text(&key, &code).trim_matches(['\'', '"']);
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
            let text = unit::text(&function, code);
            text == "popen" || text.rsplit('.').next() == Some("popen")
        });
    named
        && call
            .child_by_field_name("arguments")
            .is_some_and(|arguments| arguments.named_child_count() > 1)
}

/// Whether `code` may hand a shell a list of words: a call whose first
/// argument, or `args=`, is a list or a tuple, and that is given `shell=`
/// with anything but `False` (`subprocess.run(['del', 'x'], shell=True)`) or
/// arguments that may carry it (`**kw`, `*rest`, positional arguments past
/// the list). Code that does not parse may.
pub(super) fn gives_shell_a_list(code: &str, budget: &Budget) -> bool {
    let code = translate_newlines(code);
    // Code not read, as code that does not parse, may.
    let Parsed::Tree(tree) = parse(budget, &code) else {
        return true;
    };
    let mut found = false;
    unit::for_each_node(budget, tree.root_node(), |node| {
        if node.kind() != "call" {
            return;
        }
        let Some(arguments) = node.child_by_field_name("arguments") else {
            return;
        };
        let mut cursor = arguments.walk();
        let given: Vec<Node<'_>> = arguments.named_children(&mut cursor).collect();
        let keyword = |argument: &Node<'_>, wanted: &str| {
            argument.kind() == "keyword_argument"
                && argument
                    .child_by_field_name("name")
                    .is_some_and(|name| unit::text(&name, &code) == wanted)
        };
        // `shell=` given anything but `False`, or arguments that may carry
        // it: a `**` mapping, a `*` list, or positional arguments past the
        // list (`Popen(args, bufsize, …, shell)`).
        let positional = given
            .iter()
            .filter(|argument| !matches!(argument.kind(), "keyword_argument" | "dictionary_splat"))
            .count();
        let shell = positional > 1
            || given
                .iter()
                .any(|argument| matches!(argument.kind(), "dictionary_splat" | "list_splat"))
            || given.iter().any(|argument| {
                keyword(argument, "shell")
                    && argument.child_by_field_name("value").is_none_or(|value| {
                        !matches!(unit::text(&value, &code), "False" | "0" | "None")
                    })
            });
        let list = |node: Option<Node<'_>>| {
            node.is_some_and(|node| matches!(node.kind(), "list" | "tuple"))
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

/// Parse `code` as Python, within what is left of `budget`. Code whose
/// brackets nest deeper than [`MAX_TREE_DEPTH`], or with more than
/// [`scan::MAX_ODD_SPACES`] spaces of [`scan::odd_space`] outside its
/// strings and comments, is not read; and code with a backtick outside them,
/// or more than [`scan::MAX_STARS_AFTER_OPERATORS`] stars where Python allows
/// none (see [`scan::python`]), is not parsed: Python refuses it, and it is
/// code that does not parse.
pub(super) fn parse(budget: &Budget, code: &str) -> Parsed {
    unit::parse(budget, &tree_sitter_python::LANGUAGE.into(), code, |code| {
        let scanned = scan::python(code);
        // What Python itself refuses is code that does not parse, before
        // anything else past a bound.
        let refusal = if scanned.backticks > 0 || scanned.marks > scan::MAX_STARS_AFTER_OPERATORS {
            Some(Refusal::Error)
        } else if scanned.depth > MAX_TREE_DEPTH
            || scanned.raw_depth > scan::MAX_RAW_DEPTH
            || scanned.raw_marks > scan::MAX_RAW_STARS
            || scanned.odd > scan::MAX_ODD_SPACES
        {
            Some(Refusal::Stopped)
        } else {
            None
        };
        (scanned, refusal)
    })
}

/// `code` with CRLF and a lone CR read as a newline, as Python itself does.
pub(crate) fn translate_newlines(code: &str) -> String {
    code.replace("\r\n", "\n").replace('\r', "\n")
}

struct Reader<'s> {
    src: &'s str,
    /// The work the parses of the call that reads this code may do, shared
    /// with the readers of the code inside it.
    budget: &'s Budget,
    /// The grammar's id of the field `right`, the value of an assignment.
    right: u16,
    /// What each name `import` binds stands for: `rm` from `from os import
    /// remove as rm` is `os.remove`.
    aliases: HashMap<String, String>,
    /// The modules `import` and `__import__` bound, by their real names: a
    /// module reaches the modules it imported, so one handed on as a value
    /// can be used under a name the reader does not follow.
    modules: HashSet<String>,
    /// The dotted name of each node, found once: a chain of attributes is
    /// asked for from each node in it, and would be built again each time.
    /// Only filled once the names `import` bound are all known.
    names: HashMap<usize, Option<String>>,
    /// The bytes the names in `names` take (see [`unit::NAMES_KEPT`]).
    kept: usize,
    walking: bool,
    reading: Reading,
    /// The paths of the words a bound made ones only known when the code
    /// runs, kept as paths handed to a call it does not know.
    collapsed: super::Collapsed,
    /// How many pieces of literal code (`exec("…")`) this code is inside.
    nesting: usize,
    /// Whether literal code given to `exec` or `eval` in this code, or in
    /// code inside it, binds or uses a name the reader follows.
    shared: bool,
    /// The strings each name is set to in the code, as the reader knows
    /// them.
    constants: Constants,
    /// Whether a name is put back as its constant. Only where a file is
    /// read: a path the reader cannot name is no more than unknown, and a
    /// delete or a write to it is judged as such.
    constants_on: bool,
    /// What the names the code sets to an archive or a config parser stand
    /// for (`TAR`, `ZIP`, `CONFIG`, or more than one): a method call on one
    /// of them reads a file.
    objects: HashMap<String, u8>,
    /// Every name the code binds itself (set, looped over, a parameter, a
    /// function, a class, `as`): a call on one is a method of a value, not a
    /// function of a module.
    bound: HashSet<String>,
    /// The names the code defines as something to call: a function, a class,
    /// or a name set to a `lambda`. Their own calls are read where written.
    callables: HashSet<String>,
    /// The names of the functions the code defines, which a method call on a
    /// value of its own may be (`obj.run()` with a `def run`).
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
            right: tree_sitter::Language::from(tree_sitter_python::LANGUAGE)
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
            objects: HashMap::new(),
            bound: HashSet::new(),
            callables: HashSet::new(),
            methods: HashSet::new(),
        }
    }
}
