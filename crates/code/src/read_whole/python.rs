//! Python code read whole.

use std::collections::HashSet;

use tree_sitter::Node;

use crate::parse_budget::{Budget, Parsed};
use crate::{walk, Ancestor};

use super::{has_statement, plain_name, shallow, text, MemberUse, PythonVersion};
use crate::python::node_kinds;

/// The bare-name calls that compute and touch nothing, and `open`.
///
/// The reader judges the path and the mode of `open`.
pub(super) const PYTHON_CALLS: [&str; 40] = [
    "print",
    "len",
    "str",
    "int",
    "float",
    "bool",
    "repr",
    "abs",
    "min",
    "max",
    "sum",
    "round",
    "sorted",
    "reversed",
    "list",
    "tuple",
    "dict",
    "set",
    "frozenset",
    "range",
    "enumerate",
    "zip",
    "any",
    "all",
    "ord",
    "chr",
    "hex",
    "bin",
    "oct",
    "divmod",
    "pow",
    "bytes",
    "bytearray",
    "format",
    "ascii",
    "iter",
    "next",
    "open",
    "complex",
    "slice",
];

/// The modules a Python 3 import may name, and names the code may not set.
///
/// They are the ones the `Modules/Setup.bootstrap` of `CPython` compiles into
/// the interpreter binary (`errno`, `itertools`, `time`), and `sys`, which is
/// the interpreter itself. The import system tries the built-in finder before
/// it looks at the import path. So no file in the folder the code runs in can
/// stand in for one of them, and importing one reads nothing from disk.
///
/// Every other module is looked up in that folder first, and an import of one
/// makes the code not read whole. The list holds `json`, `re`, `math` (a file
/// on many builds), and the modules each of them loads in turn. `builtins` is
/// not on the list. It is `__builtin__` in Python 2, so a planted
/// `./builtins.py` would run there. Code may use none of its members anyway.
pub(super) const PYTHON_MODULES: [&str; 4] = ["errno", "itertools", "sys", "time"];

/// The modules an import may name in Python 2.
///
/// There only `sys` and `errno` are built into the binary. `time` and
/// `itertools` are shared files of `lib-dynload`. The import path reaches
/// them after the folder the code runs in.
pub(super) const PYTHON2_MODULES: [&str; 2] = ["errno", "sys"];

/// Returns the modules an import may name, for Python 2 or Python 3.
pub(super) fn python_modules(version: PythonVersion) -> &'static [&'static str] {
    match version {
        PythonVersion::Two => &PYTHON2_MODULES,
        PythonVersion::Three => &PYTHON_MODULES,
    }
}

/// Whether `module.name` is a member the code may use, as it is `used`.
pub(super) fn python_member(module: &str, name: &str, used: MemberUse) -> bool {
    match module {
        "errno" => used == MemberUse::Read,
        "sys" => used == MemberUse::Read && matches!(name, "stdin" | "argv" | "version"),
        "time" => {
            used == MemberUse::Called
                && matches!(
                    name,
                    "time" | "time_ns" | "monotonic" | "monotonic_ns" | "perf_counter"
                )
        }
        // `itertools` builds lazy iterators: importing it is read whole and
        // using it is not.
        _ => false,
    }
}

/// Whether Python `code` is read whole.
///
/// Any Python code read whole counts as importing a module (see the end of
/// the body).
pub(super) fn python(code: &str, version: PythonVersion, budget: &Budget) -> bool {
    let Parsed::Tree(tree) = crate::python::parse(budget, code) else {
        return false;
    };
    let root = tree.root_node();
    if !has_statement(root, node_kinds::COMMENT) {
        return false;
    }
    // The names the code sets, none of which may be a name the reader gives a
    // meaning to. And the modules it imports: a member of a module is only
    // read once the code has named the module.
    let mut assigned = HashSet::new();
    let mut imported = HashSet::new();
    let mut clean = true;
    walk(budget, root, |node, _, _| {
        if node.kind() == node_kinds::IMPORT_STATEMENT {
            let mut cursor = node.walk();
            for name in node.named_children(&mut cursor) {
                imported.insert(text(name, code).to_string());
            }
        }
        let left = match node.kind() {
            node_kinds::ASSIGNMENT | node_kinds::AUGMENTED_ASSIGNMENT => {
                node.child_by_field_name("left")
            }
            _ => None,
        };
        if let Some(left) = left {
            walk(budget, left, |name, _, _| {
                if name.kind() == node_kinds::IDENTIFIER {
                    let name = text(name, code);
                    clean &= plain_name(name)
                        && !name.starts_with('_')
                        && !PYTHON_CALLS.contains(&name)
                        && !PYTHON_MODULES.contains(&name)
                        // The reader takes calls of these modules
                        // (`json.loads`) as touching nothing, so a name the
                        // code sets may not shadow one.
                        && !matches!(name, "json" | "math" | "re");
                    assigned.insert(name.to_string());
                }
                true
            });
        }
        clean
    });
    if !clean {
        return false;
    }
    let known = KnownNames {
        code,
        assigned: &assigned,
        imported: &imported,
        version,
    };
    let mut whole = true;
    walk(budget, root, |node, field, above| {
        whole = shallow(above) && python_node(node, field, above, &known);
        whole
    });
    // Python loads modules from the folder it runs in without an import
    // statement: an uncaught exception imports `traceback`, the `idna` codec
    // imports `stringprep` and `unicodedata`. So any Python code read whole
    // counts as importing.
    whole
}

/// What Python code names, for [`python_node`].
pub(super) struct KnownNames<'a> {
    /// The code.
    code: &'a str,
    /// The names the code sets.
    assigned: &'a HashSet<String>,
    /// The modules the code imports.
    imported: &'a HashSet<String>,
    /// The Python the code is for.
    version: PythonVersion,
}

/// Whether `node` of Python code is in the subset that is read whole.
///
/// The table holds one arm for each kind of node.
#[allow(clippy::too_many_lines, reason = "a table of node kinds, one arm each")]
pub(super) fn python_node(
    node: Node<'_>,
    field: Option<&str>,
    above: &[Ancestor<'_>],
    known: &KnownNames<'_>,
) -> bool {
    let code = known.code;
    // A token (`(`, `,`, an operator) is the business of the node it is in.
    if !node.is_named() {
        return true;
    }
    let modules = python_modules(known.version);
    let parent = above.last().map(|ancestor| ancestor.node.kind());
    match node.kind() {
        node_kinds::MODULE
        | node_kinds::COMMENT
        | node_kinds::EXPRESSION_STATEMENT
        | node_kinds::IF_STATEMENT
        | node_kinds::ELIF_CLAUSE
        | node_kinds::ELSE_CLAUSE
        | node_kinds::INTEGER
        | node_kinds::FLOAT
        | node_kinds::TRUE
        | node_kinds::FALSE
        | node_kinds::NONE
        | node_kinds::STRING
        | node_kinds::STRING_START
        | node_kinds::STRING_CONTENT
        | node_kinds::STRING_END
        | node_kinds::ESCAPE_SEQUENCE
        | node_kinds::ESCAPE_INTERPOLATION
        | node_kinds::INTERPOLATION
        | node_kinds::TYPE_CONVERSION
        | node_kinds::FORMAT_SPECIFIER
        | node_kinds::FORMAT_EXPRESSION
        | node_kinds::CONCATENATED_STRING
        | node_kinds::LIST
        | node_kinds::TUPLE
        | node_kinds::DICTIONARY
        | node_kinds::SET
        | node_kinds::PAIR
        | node_kinds::BINARY_OPERATOR
        | node_kinds::UNARY_OPERATOR
        | node_kinds::BOOLEAN_OPERATOR
        | node_kinds::COMPARISON_OPERATOR
        | node_kinds::NOT_OPERATOR
        | node_kinds::PARENTHESIZED_EXPRESSION
        | node_kinds::SUBSCRIPT
        | node_kinds::SLICE
        | node_kinds::CONDITIONAL_EXPRESSION
        | node_kinds::ARGUMENT_LIST
        | node_kinds::KEYWORD_ARGUMENT
        | node_kinds::EXPRESSION_LIST
        | node_kinds::PATTERN_LIST
        | node_kinds::TUPLE_PATTERN
        | node_kinds::LIST_PATTERN => true,
        // A block holds a statement: the grammar lets `if 1:` end the code.
        node_kinds::BLOCK => {
            let mut cursor = node.walk();
            let filled = node
                .named_children(&mut cursor)
                .any(|child| child.kind() != node_kinds::COMMENT);
            filled
        }
        node_kinds::ASSIGNMENT => {
            node.child_by_field_name("type").is_none()
                && node.child_by_field_name("right").is_some()
                && node.child_by_field_name("left").is_some_and(|left| {
                    matches!(
                        left.kind(),
                        node_kinds::IDENTIFIER
                            | node_kinds::PATTERN_LIST
                            | node_kinds::TUPLE_PATTERN
                            | node_kinds::LIST_PATTERN
                    )
                })
        }
        node_kinds::AUGMENTED_ASSIGNMENT => node
            .child_by_field_name("left")
            .is_some_and(|left| left.kind() == node_kinds::IDENTIFIER),
        node_kinds::IMPORT_STATEMENT => {
            let mut cursor = node.walk();
            let all = node.named_children(&mut cursor).all(|name| {
                name.kind() == node_kinds::DOTTED_NAME && modules.contains(&text(name, code))
            });
            all
        }
        node_kinds::DOTTED_NAME => parent == Some(node_kinds::IMPORT_STATEMENT),
        node_kinds::IDENTIFIER => python_identifier(node, field, parent, known),
        node_kinds::ATTRIBUTE => python_attribute(node, field, parent, known),
        node_kinds::CALL => node
            .child_by_field_name("function")
            .is_some_and(|function| {
                matches!(
                    function.kind(),
                    node_kinds::IDENTIFIER | node_kinds::ATTRIBUTE
                )
            }),
        _ => false,
    }
}

/// Whether a name is one the reading allows.
///
/// Such a name is a known call, an imported module, or a name the code
/// assigned.
fn python_identifier(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    known: &KnownNames<'_>,
) -> bool {
    let name = text(node, known.code);
    plain_name(name)
        && match (parent, field) {
            (Some(node_kinds::DOTTED_NAME), _) => true,
            (Some(node_kinds::CALL), Some("function")) => {
                PYTHON_CALLS.contains(&name) && !known.assigned.contains(name)
            }
            // A module is a name once the code imports it.
            (Some(node_kinds::ATTRIBUTE), Some("object")) => {
                known.imported.contains(name) || known.assigned.contains(name)
            }
            (Some(node_kinds::ATTRIBUTE), Some("attribute")) => !name.starts_with('_'),
            (Some(node_kinds::KEYWORD_ARGUMENT), Some("name")) => true,
            _ => known.assigned.contains(name),
        }
}

/// Whether an attribute is a member the reading allows.
fn python_attribute(
    node: Node<'_>,
    field: Option<&str>,
    parent: Option<&str>,
    known: &KnownNames<'_>,
) -> bool {
    let code = known.code;
    let (Some(object), Some(attribute)) = (
        node.child_by_field_name("object"),
        node.child_by_field_name("attribute"),
    ) else {
        return false;
    };
    let name = text(attribute, code);
    let used = if parent == Some(node_kinds::CALL) && field == Some("function") {
        MemberUse::Called
    } else {
        MemberUse::Read
    };
    if name.starts_with('_') {
        return false;
    }
    if object.kind() == node_kinds::IDENTIFIER
        && python_modules(known.version).contains(&text(object, code))
    {
        return python_member(text(object, code), name, used);
    }
    true
}
