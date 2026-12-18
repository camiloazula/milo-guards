//! The one gate in front of `understand`: whether code is read whole.
//!
//! A caller may take code as harmless when it is read whole and the readers
//! find no act in it.
//!
//! The readers find the calls that delete, write, move and run, and the paths
//! they name. What they find is kept whatever the code looks like. Finding no
//! act says the code is harmless only when it is a few plain statements the
//! reader reads in full. Those statements are an allow-list of what the grammar
//! may hold, not a list of what is known to be dangerous. Code that holds
//! anything else is not understood, because the reader has no row for what it
//! does. Such code holds a function, a class, a loop, an import off the list,
//! a call off the list, or a name nothing bound.
//!
//! The subset, for Python and for JavaScript alike:
//!
//! - it parses, and holds at least one statement;
//! - its statements are expression statements, assignments to a plain name
//!   and `if`/`else`, so the code runs straight through;
//! - its calls are on a short list that only computes: `print`, `len`,
//!   `str`, `time.time`, `console.log`, `Math.max`, the methods of a string
//!   or a list. In Python `open` is allowed too; the reader judges it by its
//!   path and mode;
//! - its imports are modules built into the interpreter binary, which no
//!   file in the folder the code runs in can stand in for. In Python 3 they
//!   are `sys`, `errno`, `itertools` and `time`. In Python 2 they are `sys`
//!   and `errno` alone. In JavaScript it has no import, `require` or `eval`;
//! - it names nothing that is not a name it set, a call on the list or a
//!   module on the list that it imported, and sets none of those.
//!   JavaScript's modules on the list are always there;
//! - it reaches into nothing: no attribute that starts with an underscore, and
//!   in JavaScript no member other than `length` and the methods on the list.
//!
//! Ruby is held to more. Perl is held to a smaller subset, read from the text
//! in `perl` and not from the grammar's tree. Perl's lexer reads a `/`, a `<`
//! or a `{` by what comes before it, which no grammar reproduces.

use tree_sitter::Node;

#[cfg(feature = "perl")]
mod perl;

use super::{Ancestor, Language};
#[cfg(feature = "perl")]
use crate::parse_budget::Parsed;
use crate::parse_budget::{Budget, MAX_TREE_DEPTH};

mod javascript;
mod python;
#[cfg(feature = "ruby")]
mod ruby;

use self::javascript::javascript;
use self::python::python;
#[cfg(feature = "ruby")]
use self::ruby::ruby;

/// The Python that code is for: Python 2 has fewer modules built in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PythonVersion {
    /// Python 2.
    Two,
    /// Python 3.
    Three,
}

/// How code uses a member of a module or object that it names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum MemberUse {
    /// The member is called: `time.time()`.
    Called,
    /// The member is only read: `sys.argv`.
    Read,
}

/// Says whether code is read whole, and whether it may load a module.
///
/// It is what `understand` answers before it checks the budget:
/// [`ReadWhole::NotWholetWhole`] becomes `NotUnderstood`, and the two others become
/// `Understood`, with `imports` set for [`ReadWhole::WholeWithImports`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ReadWhole {
    /// Something in the code is outside the subset above, or its parse stopped.
    NotWhole,
    /// The code is read whole and loads no module.
    Whole,
    /// The code is read whole and may load a module.
    ///
    /// A module is looked for in the folder the code runs in first.
    WholeWithImports,
}

/// Whether `code` is read whole: nothing in it is outside the subset above.
///
/// All Python code that is read whole may load a module, with or without an
/// `import` (see [`python`]). The code is parsed within `budget`: code whose
/// parse is stopped is not read whole.
pub(super) fn reads_whole(language: Language, code: &str, budget: &Budget) -> ReadWhole {
    if has_odd_character(code) {
        return ReadWhole::NotWhole;
    }
    let whole = match language {
        Language::Python => return python_whole(python(code, PythonVersion::Three, budget)),
        Language::JavaScript => javascript(code, budget),
        #[cfg(feature = "ruby")]
        Language::Ruby => ruby(code, budget),
        #[cfg(not(feature = "ruby"))]
        Language::Ruby => false,
        #[cfg(feature = "perl")]
        Language::Perl => perl(code, budget),
        #[cfg(not(feature = "perl"))]
        Language::Perl => false,
    };
    if whole {
        ReadWhole::Whole
    } else {
        ReadWhole::NotWhole
    }
}

/// Says whether Python 2 code is read whole; Python 2 has fewer modules built in.
pub(super) fn reads_whole_python2(code: &str, budget: &Budget) -> ReadWhole {
    if has_odd_character(code) {
        return ReadWhole::NotWhole;
    }
    python_whole(python(code, PythonVersion::Two, budget))
}

/// Returns the answer for Python code that [`python`] reads whole or not.
///
/// Python code read whole always counts as importing a module.
fn python_whole(whole: bool) -> ReadWhole {
    if whole {
        ReadWhole::WholeWithImports
    } else {
        ReadWhole::NotWhole
    }
}

/// Whether a node with `above` over it is within [`MAX_TREE_DEPTH`].
///
/// The readers stop walking past it (`deep`). So the acts of code nested
/// deeper are not all found, and such code is never read whole.
fn shallow(above: &[Ancestor<'_>]) -> bool {
    above.len() <= MAX_TREE_DEPTH
}

/// Whether `code` holds a control character or a line separator read two ways.
///
/// Such a character is a control character other than a newline or a tab. A
/// line separator the grammars and the interpreters read differently counts
/// too.
fn has_odd_character(code: &str) -> bool {
    code.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\t')) || matches!(c, '\u{2028}' | '\u{2029}')
    })
}

/// Whether a name is plain ASCII letters, digits, `_` and `$`.
///
/// Python reads a name in its NFKC form (a full-width `＿＿class＿＿` is
/// `__class__`). JavaScript reads an escape in one (`\u0063onsole` is
/// `console`). So a name written any other way is not the name the checks
/// above see.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$'))
}

fn text<'a>(node: Node<'_>, code: &'a str) -> &'a str {
    code.get(node.byte_range()).unwrap_or_default()
}

/// Whether the tree holds a statement that is not a comment.
///
/// A comment is a node of the kind `comment` in its grammar.
fn has_statement(root: Node<'_>, comment: &str) -> bool {
    let mut cursor = root.walk();
    let found = root
        .named_children(&mut cursor)
        .any(|child| child.kind() != comment);
    found
}

/// Whether `code` is Perl code that is read whole.
///
/// It must parse with no error, in the `perl` subset.
///
/// The text must be in the subset of `perl`. That subset is written over the
/// text and not over the tree. Perl's lexer reads a `/`, a `<` or a `{` by what
/// came before it, and no grammar does.
#[cfg(feature = "perl")]
fn perl(code: &str, budget: &Budget) -> bool {
    matches!(crate::perl::parse(budget, code), Parsed::Tree(_)) && perl::accepts(code)
}
