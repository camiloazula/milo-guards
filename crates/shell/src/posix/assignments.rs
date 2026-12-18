//! The variables a line sets before the walk, and where the walk looks them up.
//!
//! They come from assignments, declarations, `printf -v`, `read`, `set` and
//! loops.

use tree_sitter::Node;

use crate::posix::node_kinds;
use crate::programs::zip_env_options::Names;
use crate::shell_startup;
use crate::unit::{self, Arg, Attributes, Split};

/// The variables a walk of the line finds set.
pub(super) struct AssignedNames {
    /// Every variable the line sets anywhere.
    pub(super) names: Vec<String>,
    /// The ones a `for` loop or a `read` sets.
    pub(super) looped: Vec<String>,
    /// Whether a declaration sets a variable by a dynamic name.
    pub(super) unread: bool,
}

/// Returns the variables the line sets, with those a `for` or `read` sets.
///
/// A line sets variables by assignments (also after `export` or `local`),
/// `for` variables, `unset` and `read`. Each variable a `for` loop or a
/// `read` sets holds one item of what the loop walks or the input it reads.
/// One walk of the tree finds both, and hands each node to `also` on the
/// way.
pub(super) fn assigned_names<'t>(
    root: Node<'t>,
    source: &str,
    mut also: impl FnMut(Node<'t>),
) -> AssignedNames {
    let mut names = Vec::new();
    let mut looped = Vec::new();
    let mut unread = false;
    unit::for_each_node(root, |node| {
        also(node);
        match node.kind() {
            // `cdpath[1]=/` sets `cdpath`.
            node_kinds::VARIABLE_ASSIGNMENT => {
                names.extend(node.child_by_field_name("name").map(|name| {
                    let text = unit::text(&name, source);
                    text.split('[').next().unwrap_or(text).to_string()
                }));
            }
            // `: ${CDPATH:=/}` sets it when it is empty.
            node_kinds::EXPANSION => names.extend(default_set(unit::text(&node, source))),
            // `declare -n r=CDPATH` makes `r` a name for another variable,
            // which an assignment to `r` sets.
            node_kinds::DECLARATION_COMMAND => {
                names.extend(named_by_reference(node, source));
                unread |= declared_names(node, source, &mut names);
            }
            node_kinds::UNSET_COMMAND => {
                let mut cursor = node.walk();
                names.extend(
                    node.named_children(&mut cursor)
                        .map(|name| unit::text(&name, source).to_string()),
                );
            }
            _ => {
                names.extend(names_set_by_builtin(node, source));
                let found = loop_variables(node, source);
                names.extend(found.iter().cloned());
                looped.extend(found);
            }
        }
    });
    AssignedNames {
        names,
        looped,
        unread,
    }
}

/// Reads the declaration words the grammar does not take for an assignment.
///
/// The declaration is `export`, `declare` or the like, and the words are
/// read as written:
/// - a plain name before an `=` is one more variable it sets, put into
///   `names`;
/// - a word whose part before its `=` is not a plain name may set any
///   variable, and the result says so. Without an `=`, the part is all of
///   the word. Examples are `export "PATH=./bin"`, `export PA''TH=./bin`,
///   `export {PATH,X}=./bin` and `export "$v=./bin"`.
/// - an option, and a plain name alone (`export PATH`), set nothing.
pub(super) fn declared_names(node: Node<'_>, source: &str, names: &mut Vec<String>) -> bool {
    let plain = |name: &str| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let mut unread = false;
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let text = unit::text(&child, source);
        if child.kind() == node_kinds::VARIABLE_ASSIGNMENT || text.starts_with(['-', '+']) {
            continue;
        }
        match text.split_once('=') {
            Some((name, _)) if plain(name.strip_suffix('+').unwrap_or(name)) => {
                names.push(name.strip_suffix('+').unwrap_or(name).to_string());
            }
            Some(_) => unread = true,
            None => unread |= !plain(text),
        }
    }
    unread
}

/// Returns the variable `${NAME:=…}` or `${NAME=…}` sets, from the expansion's text.
fn default_set(text: &str) -> Option<String> {
    let rest = text.strip_prefix("${")?;
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let (name, after) = rest.split_at(end);
    (!name.is_empty() && (after.starts_with(":=") || after.starts_with('=')))
        .then(|| name.to_string())
}

/// Returns the variables a nameref declaration makes another name for.
///
/// Such declarations are `declare -n r=CDPATH`, `typeset -n` and `local -n`.
/// The variable is the name it is given. When that is dynamic, it is also
/// `CDPATH`, which moves a `cd`.
fn named_by_reference(node: Node<'_>, source: &str) -> Vec<String> {
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
    let nameref = children.iter().any(|child| {
        let text = unit::text(child, source);
        child.kind() != node_kinds::VARIABLE_ASSIGNMENT
            && text.starts_with('-')
            && !text.starts_with("--")
            && text.contains('n')
    });
    if !nameref {
        return Vec::new();
    }
    let mut names = vec!["CDPATH".to_string()];
    for child in children
        .iter()
        .filter(|child| child.kind() == node_kinds::VARIABLE_ASSIGNMENT)
    {
        if let Some(value) = child.child_by_field_name("value") {
            let text = unit::text(&value, source).trim_matches(['"', '\'']);
            names.push(text.split('[').next().unwrap_or(text).to_string());
        }
    }
    names
}

/// Whether `program`, a builtin that declares variables, may not set what it is given.
///
/// Then a value the line gives a variable with it is not surely what the
/// variable holds after. It may fail so:
/// - `local` outside a function fails. In a function, the line is not sure
///   of the body anyway.
/// - a builtin given an option it does not know fails.
///
/// Only the options that come before the names are read. The options of bash's
/// builtins that only set an attribute are known. The options `-f`, `-F` and
/// `-p` are not: they name or print functions and variables instead of setting
/// them. A dynamic word that is no assignment may be an option.
pub(super) fn declaration_fails<'w>(
    program: &str,
    words: impl IntoIterator<Item = &'w Arg>,
) -> bool {
    // The letters of the options, `-` and `+` (`+x` takes an attribute off).
    let (minus, plus) = match program {
        "local" => return true,
        "export" => ("n", ""),
        "declare" | "typeset" => ("aAgilrtux", "iltux"),
        "readonly" => ("aA", ""),
        _ => return true,
    };
    for word in words {
        match word.known() {
            Some("--") => return false,
            Some("-" | "+") => return true,
            Some(option) if option.starts_with(['-', '+']) => {
                let (sign, letters) = option.split_at(1);
                let known = if sign == "-" { minus } else { plus };
                if !letters.chars().all(|letter| known.contains(letter)) {
                    return true;
                }
            }
            // A name or an assignment: the options are over.
            Some(_) => return false,
            None if word.text().contains('=') => return false,
            None => return true,
        }
    }
    false
}

/// What a declaration does to the variables it names besides setting them.
#[derive(Default)]
pub(super) struct Declared {
    /// The variables it names.
    ///
    /// A name is `None` when it is dynamic, and then it may be any variable.
    pub(super) names: Vec<Option<String>>,
    /// Whether an assignment to one later fails.
    ///
    /// That is so for `readonly` and `declare -r`. It is so for `local` too,
    /// which outside a function names no variable of the line.
    pub(super) locks: bool,
    /// What an assignment to one may give besides what it is given.
    ///
    /// These are the attributes of `declare` that change a value (`-l`, `-u`,
    /// `-i`, `-A`, `-n`).
    pub(super) attributes: Option<Attributes>,
    /// Says whether `export -n` or `declare +x` stop handing the variables to
    /// programs.
    pub(super) unexports: bool,
    /// What each `declare -n NAME=TARGET` makes `NAME` stand for.
    ///
    /// It is `None` for a dynamic target.
    pub(super) references: Vec<Option<String>>,
}

/// Returns the variable a word of a declaration names, as the shell reads it.
///
/// The name is before an `=` or `+=`, without a subscript. It is `None` for a
/// word that names no variable. It is `Some(None)` for a dynamic name, which
/// may be any.
pub(super) fn declared_name(word: &Arg) -> Option<VariableName> {
    let text = word.text();
    let name = text.split('=').next().unwrap_or(text);
    if word.known().is_none() && name.contains(['$', '`', '"', '\\', '\'']) {
        return Some(VariableName(None));
    }
    match plain_name(name) {
        Some(name) => Some(VariableName(Some(name))),
        None => word.known().is_none().then_some(VariableName(None)),
    }
}

/// A variable's name, or `None` for any variable (see [`declared_name`]).
pub(super) struct VariableName(pub(super) Option<String>);

/// Returns `name` as a variable's name, with its `+` and subscript taken off.
pub(super) fn plain_name(name: &str) -> Option<String> {
    let name = name.strip_suffix('+').unwrap_or(name);
    let name = name.split('[').next().unwrap_or(name);
    let mut chars = name.chars();
    let first = chars.next()?;
    ((first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_'))
    .then(|| name.to_string())
}

/// Returns what the declaration `program` given `words` does to the variables it names.
///
/// The `program` is one of [`DECLARERS`]. See [`Declared`] for what it does.
pub(super) fn effects_of_declaration(program: &str, words: &[Arg]) -> Declared {
    let DeclarationOptions {
        flags,
        unflags,
        unsure,
        at,
    } = declaration_options(words);
    // `-f`, `-F` and `-p` name functions or print.
    if flags.contains(['f', 'F', 'p']) && program != "readonly" {
        return Declared::default();
    }
    let attribute = matches!(program, "declare" | "typeset" | "local");
    let named = words.get(at..).unwrap_or_default();
    let mut names: Vec<Option<String>> = named
        .iter()
        .filter_map(declared_name)
        .map(|name| name.0)
        .collect();
    // With no name after it, the dynamic word may be one.
    if unsure && names.is_empty() {
        names.push(None);
    }
    let attributes = Attributes {
        lower: flags.contains('l'),
        upper: flags.contains('u'),
        other: flags.contains(['i', 'A', 'n', 'c']),
        reference: flags.contains('n'),
    };
    Declared {
        names,
        locks: matches!(program, "readonly" | "local") || (attribute && flags.contains('r')),
        attributes: (attribute && (attributes.lower || attributes.upper || attributes.other))
            .then_some(attributes),
        unexports: (program == "export" && flags.contains('n'))
            || (attribute && unflags.contains('x')),
        references: if attribute && flags.contains('n') {
            named
                .iter()
                .filter_map(|word| word.text().split_once('='))
                .map(|(_, target)| plain_name(target.trim_matches(['"', '\''])))
                .collect()
        } else {
            Vec::new()
        },
    }
}

/// The options of a declaration, read by [`declaration_options`].
struct DeclarationOptions {
    /// The letters of its `-` options.
    flags: String,
    /// The letters of its `+` options.
    unflags: String,
    /// Whether a dynamic word before the names may be an option or a name.
    unsure: bool,
    /// Where the names start among its words.
    at: usize,
}

/// Reads the options of a declaration given `words`, up to its names.
fn declaration_options(words: &[Arg]) -> DeclarationOptions {
    let mut flags = String::new();
    let mut unflags = String::new();
    let mut unsure = false;
    let mut at = 0;
    while let Some(word) = words.get(at) {
        match word.known() {
            Some("--") => {
                at += 1;
                break;
            }
            Some(option) if option.len() > 1 && option.starts_with(['-', '+']) => {
                if let Some(letters) = option
                    .strip_prefix('-')
                    .filter(|rest| !rest.starts_with('-'))
                {
                    flags.push_str(letters);
                } else if let Some(letters) = option.strip_prefix('+') {
                    unflags.push_str(letters);
                }
                at += 1;
            }
            Some(_) => break,
            // A dynamic word before the names may be an option.
            None if word.text().contains('=') || plain_name(word.text()).is_some() => break,
            None => {
                flags.push_str("rluA");
                unsure = true;
                at += 1;
            }
        }
    }
    DeclarationOptions {
        flags,
        unflags,
        unsure,
        at,
    }
}

/// Returns the builtin `program` is once `builtin` and `command` in front of it are off.
///
/// With it comes where its own words start in `args`. The builtin `builtin`
/// takes a `--` before the name, as `command` takes its options. The answer
/// is `None` for `command -v` and `-V`, which only say what a name is.
pub(super) fn behind_builtins<'a>(
    program: Option<&'a str>,
    args: &'a [Arg],
) -> Option<(Option<&'a str>, usize)> {
    let mut at = 0;
    let mut name = program;
    while matches!(name, Some("builtin" | "command")) {
        if name == Some("command") {
            while let Some(flags) = args
                .get(at)
                .and_then(Arg::known)
                .filter(|word| word.starts_with('-'))
            {
                if flags.contains(['v', 'V']) {
                    return None;
                }
                at += 1;
            }
        }
        if name == Some("builtin") && args.get(at).and_then(Arg::known) == Some("--") {
            at += 1;
        }
        name = args.get(at).and_then(Arg::known);
        at += 1;
    }
    Some((name, at.min(args.len())))
}

/// Returns the variable `printf` sets, and where its format starts in `words`.
///
/// `words` are the words after `printf`, read as bash reads them:
/// - only the words before the format are options, and `--` ends them;
/// - `-v NAME` or `-vNAME` is the one that sets a variable, and the last of
///   them is the one;
/// - any other word before the format that starts with `-` is an invalid
///   option. Then `printf` sets nothing, as with no `-v` or no format, so
///   `None`.
/// - the first word that is not an option, or that is dynamic, is the format.
pub(super) fn printf_variable(words: &[Arg]) -> Option<(Arg, usize)> {
    let mut variable = None;
    let mut at = 0;
    while let Some(text) = words.get(at).and_then(Arg::known) {
        if text == "--" {
            at += 1;
            break;
        }
        if !text.starts_with('-') || text == "-" {
            break;
        }
        match text.strip_prefix("-v") {
            Some("") => {
                variable = Some(words.get(at + 1)?.clone());
                at += 2;
            }
            Some(name) => {
                variable = Some(Arg::Known(name.to_string()));
                at += 1;
            }
            None => return None,
        }
    }
    // With no format, `printf` only says how it is used.
    variable
        .filter(|_| at < words.len())
        .map(|variable| (variable, at))
}

/// Returns an unknown `printf` option word that may be `-v` and so set a variable.
///
/// The word is before the format and dynamic. As `-v` it makes `printf` set the
/// variable the word after it names (`printf "$o" NAME %s x`, with `o=-v`).
/// Given the words after `printf`, this is the first such word of its options.
/// It counts when a name and a format follow it. The name must also be dynamic,
/// or one a program reads ([`reads_variable`]). The words before it are read as
/// [`printf_variable`] reads them.
pub(super) fn printf_option_unknown(words: &[Arg]) -> Option<&Arg> {
    let mut at = 0;
    loop {
        let word = words.get(at)?;
        let Some(text) = word.known() else {
            let name = words.get(at + 1)?;
            words.get(at + 2)?;
            return name.known().is_none_or(reads_variable).then_some(word);
        };
        if text == "--" || text == "-" || !text.starts_with('-') {
            return None;
        }
        match text.strip_prefix("-v") {
            Some("") => at += 2,
            Some(_) => at += 1,
            None => return None,
        }
    }
}

/// Whether the guard keeps the value of the variable `name` for the programs after it.
///
/// An element of an array is the variable. These are kept:
/// - the file a shell runs first;
/// - a function a bash imports;
/// - `NODE_OPTIONS` and `PYTHONPATH`;
/// - the options of `zip`;
/// - the variables a program reads as arguments or as a command.
fn reads_variable(name: &str) -> bool {
    let name = name.split('[').next().unwrap_or(name);
    shell_startup::named_file(name)
        || shell_startup::function_variable(name, Names::Exact)
        || matches!(name, "NODE_OPTIONS" | "PYTHONPATH" | "ZIPOPT" | "ZIP")
        || unit::read_as_arguments(name)
}

/// Returns what `printf` puts in the variable of `-v NAME`.
///
/// It is given the words after the options (see [`printf_variable`]). The value
/// is what the format prints for them, when every word is known and the format
/// is plain text, `%s` and `%%`. Otherwise it is dynamic.
pub(super) fn printf_value(words: &[Arg]) -> Arg {
    let mut texts = Vec::new();
    for word in words {
        match word.known() {
            Some(text) => texts.push(text),
            None => return Arg::Unknown(word.text().to_string()),
        }
    }
    let Some((format, given)) = texts.split_first() else {
        return Arg::Unknown(String::new());
    };
    printf_text(format, given).map_or_else(|| Arg::Unknown(format.to_string()), Arg::Known)
}

/// Returns the text `printf FORMAT WORDS…` prints, for a plain `format`.
///
/// The format holds no escape and no conversion but `%s` and `%%`. It is used
/// again for the words it did not use, with an empty string for a word it
/// lacks. So it prints the format as many times as it takes for the words. A
/// format and words that make more than the longest line (`unit::MAX_LEN`) are
/// not printed here. They give `None`, a dynamic value, before any of it is
/// built.
fn printf_text(format: &str, words: &[&str]) -> Option<String> {
    if format.contains('\\') {
        return None;
    }
    let mut parts: Vec<FormatPart> = Vec::new();
    let mut text = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => text.push('%'),
            Some('s') => parts.push(FormatPart {
                text: std::mem::take(&mut text),
                word_follows: true,
            }),
            _ => return None,
        }
    }
    parts.push(FormatPart {
        text,
        word_follows: false,
    });
    let slots = parts.iter().filter(|part| part.word_follows).count();
    let passes = if slots == 0 {
        1
    } else {
        words.len().div_ceil(slots).max(1)
    };
    if passes.saturating_mul(format.len()) > unit::MAX_LEN {
        return None;
    }
    let mut out = String::new();
    let mut next = 0;
    for _ in 0..passes {
        for part in &parts {
            out.push_str(&part.text);
            if part.word_follows {
                out.push_str(words.get(next).copied().unwrap_or_default());
                next += 1;
            }
        }
    }
    Some(out)
}

/// One part of a `printf` format: its text, and whether a word follows it.
struct FormatPart {
    /// The text up to the next `%s`, or to the end.
    text: String,
    /// Whether a `%s` ends it, which a word takes the place of.
    word_follows: bool,
}

/// Whether `node` is a `[[ … ]]` numeric comparison with an operand that
/// assigns.
///
/// The comparisons are `-eq`, `-ne`, `-lt`, `-le`, `-gt` and `-ge`. Bash
/// reads their operands as arithmetic. So `[[ x=1 -eq 1 ]]` and
/// `[[ a[x=1] -eq 1 ]]` set `x`, as `(( x=1 ))` does. An operand that is an
/// arithmetic expansion is read where it stands.
pub(super) fn assigns_in_test(node: Node<'_>, source: &str) -> bool {
    node.kind() == node_kinds::BINARY_EXPRESSION
        && node
            .child_by_field_name("operator")
            .is_some_and(|operator| {
                matches!(
                    unit::text(&operator, source),
                    "-eq" | "-ne" | "-lt" | "-le" | "-gt" | "-ge"
                )
            })
        && ["left", "right"].into_iter().any(|side| {
            node.child_by_field_name(side).is_some_and(|operand| {
                let text = unit::text(&operand, source);
                operand.kind() != node_kinds::ARITHMETIC_EXPANSION
                    && (text.contains('=') || text.contains("++") || text.contains("--"))
            })
        })
}

/// Returns where in a builtin's `words` the variables its `sets` options name are.
///
/// Each is the word and the byte of it the name starts at. The options are
/// the words before the first that is not one, and `--` ends them. Each is a
/// run of letters. The letters in `takes` take an argument: the rest of the
/// word, or else the next word. Examples are `wait -p NAME`,
/// `wait -fp NAME` and `wait -pNAME`.
pub(super) fn option_variables(words: &[Arg], takes: &str, sets: char) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(flags) = words
        .get(at)
        .and_then(Arg::known)
        .and_then(|word| word.strip_prefix('-'))
        .filter(|flags| !matches!(*flags, "" | "-"))
    {
        let mut next = at + 1;
        if let Some((offset, flag)) = flags.char_indices().find(|(_, flag)| takes.contains(*flag)) {
            let from = offset + flag.len_utf8();
            let attached = from < flags.len();
            if flag == sets {
                found.push(if attached {
                    (at, 1 + from)
                } else {
                    (at + 1, 0)
                });
            }
            if !attached {
                next = at + 2;
            }
        }
        at = next;
    }
    found
}

/// Returns where in `words`, the arguments of `zparseopts`, the arrays it sets are.
///
/// They are:
/// - the word after `-a` and `-A`;
/// - the part after the last `=` of each word that has one (a spec:
///   `a=NAME`, `-flag:=NAME`);
/// - any dynamic word, which may be one.
pub(super) fn zparseopts_arrays(words: &[Arg]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for (at, word) in words.iter().enumerate() {
        match word.known() {
            None => found.push((at, 0)),
            Some("-a" | "-A") => found.push((at + 1, 0)),
            Some(text) => {
                if let Some((before, _)) = text.rsplit_once('=') {
                    found.push((at, before.len() + 1));
                }
            }
        }
    }
    found
}

/// Returns the variables set by a builtin that is not an assignment.
///
/// These are `printf -v NAME`, the array of `mapfile` and `readarray`, and the
/// variable of `getopts`. Any word that is not an option may be one.
pub(super) fn names_set_by_builtin(node: Node<'_>, source: &str) -> Vec<String> {
    if node.kind() != node_kinds::COMMAND {
        return Vec::new();
    }
    let Some(name) = node.child_by_field_name("name") else {
        return Vec::new();
    };
    let program = unit::text(&name, source);
    let mut cursor = node.walk();
    let args: Vec<&str> = node
        .children_by_field_name("argument", &mut cursor)
        .map(|arg| unit::text(&arg, source).trim_matches(['"', '\'']))
        .collect();
    // A dynamic name may be `CDPATH`.
    let bare = |text: &str| {
        if text.contains(['$', '`']) {
            "CDPATH".to_string()
        } else {
            text.split('[').next().unwrap_or(text).to_string()
        }
    };
    match program {
        "printf" => {
            let mut names = Vec::new();
            for (at, arg) in args.iter().enumerate() {
                if *arg == "-v" {
                    names.extend(args.get(at + 1).map(|name| bare(name)));
                } else if let Some(name) = arg.strip_prefix("-v") {
                    names.push(bare(name));
                }
            }
            names
        }
        "mapfile" | "readarray" | "getopts" => args
            .iter()
            .filter(|arg| !arg.starts_with('-'))
            .map(|arg| bare(arg))
            .collect(),
        _ => Vec::new(),
    }
}

/// Returns the variable of a `for` statement, or the names a `read` is given.
fn loop_variables(node: Node<'_>, source: &str) -> Vec<String> {
    match node.kind() {
        node_kinds::FOR_STATEMENT => node
            .child_by_field_name("variable")
            .map(|name| unit::text(&name, source).to_string())
            .into_iter()
            .collect(),
        node_kinds::COMMAND
            if node
                .child_by_field_name("name")
                .is_some_and(|name| unit::text(&name, source) == "read") =>
        {
            let mut cursor = node.walk();
            node.children_by_field_name("argument", &mut cursor)
                .map(|arg| unit::text(&arg, source).to_string())
                .filter(|arg| !arg.starts_with('-'))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Notes the variables the line sets or unsets, for `effect`.
///
/// - Assignments, also in front of a command, and after `export` or
///   `local`, quoted or not.
/// - `unset`.
/// - The variable of a `for` loop, which is kept apart.
pub(super) fn environment(split: &mut Split, root: Node<'_>, source: &str) {
    unit::for_each_node(root, |node| match node.kind() {
        node_kinds::VARIABLE_ASSIGNMENT => {
            if let Some(name) = node.child_by_field_name("name") {
                split.note_set_for_effect(unit::text(&name, source));
            }
        }
        // `export "PATH=."`: a quoted assignment is a string, not an
        // assignment node.
        node_kinds::DECLARATION_COMMAND => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() != node_kinds::VARIABLE_ASSIGNMENT {
                    let text = unit::text(&child, source).trim_matches(['"', '\'']);
                    if let Some((name, _)) = text.split_once('=') {
                        split.note_set_for_effect(name);
                    }
                }
            }
        }
        node_kinds::UNSET_COMMAND => {
            let mut cursor = node.walk();
            for name in node.named_children(&mut cursor) {
                let name = unit::text(&name, source);
                if !name.starts_with('-') {
                    split.note_set_for_effect(name);
                }
            }
        }
        node_kinds::FOR_STATEMENT => {
            if let Some(name) = node.child_by_field_name("variable") {
                split.keep_loop_for_effect(unit::text(&name, source));
            }
        }
        _ => {}
    });
}

/// Whether `body` may set `name`, or define a function, which runs later.
///
/// These may:
/// - an assignment, or `unset`;
/// - a loop of the same name;
/// - an arithmetic assignment or increment;
/// - `${name:=…}`;
/// - a declaration that mentions it.
pub(super) fn reassigns(body: Node<'_>, name: &str, source: &str) -> bool {
    let mut found = false;
    let set = format!("${{{name}");
    unit::for_each_node(body, |node| {
        let text = unit::text(&node, source);
        found |= match node.kind() {
            node_kinds::FUNCTION_DEFINITION => true,
            node_kinds::VARIABLE_ASSIGNMENT => node
                .child_by_field_name("name")
                .is_some_and(|assigned| unit::text(&assigned, source) == name),
            node_kinds::UNSET_COMMAND => text.split_whitespace().any(|word| word == name),
            node_kinds::FOR_STATEMENT => node
                .child_by_field_name("variable")
                .is_some_and(|inner| unit::text(&inner, source) == name),
            node_kinds::BINARY_EXPRESSION => {
                node.child_by_field_name("left")
                    .is_some_and(|left| unit::text(&left, source) == name)
                    && node.children(&mut node.walk()).any(|part| {
                        !part.is_named() && {
                            let operator = unit::text(&part, source);
                            operator.ends_with('=')
                                && !matches!(operator, "==" | "!=" | "<=" | ">=")
                        }
                    })
            }
            node_kinds::POSTFIX_EXPRESSION | node_kinds::UNARY_EXPRESSION => {
                text.contains(name) && (text.contains("++") || text.contains("--"))
            }
            node_kinds::EXPANSION => text
                .strip_prefix(set.as_str())
                .is_some_and(|rest| rest.starts_with(":=") || rest.starts_with('=')),
            node_kinds::DECLARATION_COMMAND => text.contains(name),
            _ => false,
        };
    });
    found
}

/// The nodes a chain of `&&`, `||` and `|` is made of, around its commands.
///
/// Zsh's short `repeat N cmd` repeats the chain `cmd` starts.
pub(super) const CHAINS: [&str; 4] = [
    node_kinds::LIST,
    node_kinds::PIPELINE,
    node_kinds::NEGATED_COMMAND,
    node_kinds::REDIRECTED_STATEMENT,
];

/// The kinds of node that are a statement of their own.
///
/// The right side of an `&&` after one runs when it succeeded, whatever a
/// `cd` before it did (see `Split::note_statement`).
pub(super) const STATEMENTS: [&str; 18] = [
    node_kinds::COMMAND,
    node_kinds::REDIRECTED_STATEMENT,
    node_kinds::VARIABLE_ASSIGNMENT,
    node_kinds::VARIABLE_ASSIGNMENTS,
    node_kinds::DECLARATION_COMMAND,
    node_kinds::UNSET_COMMAND,
    node_kinds::TEST_COMMAND,
    node_kinds::NEGATED_COMMAND,
    node_kinds::LIST,
    node_kinds::PIPELINE,
    node_kinds::SUBSHELL,
    node_kinds::COMPOUND_STATEMENT,
    node_kinds::IF_STATEMENT,
    node_kinds::CASE_STATEMENT,
    node_kinds::WHILE_STATEMENT,
    node_kinds::FOR_STATEMENT,
    node_kinds::C_STYLE_FOR_STATEMENT,
    node_kinds::FUNCTION_DEFINITION,
];

/// Whether `name`, a command's name, is the bare reserved `word`.
///
/// The word is `}`, which closes a group, or `done`, which closes a loop's
/// list. The grammar reads it as a command when it did not see the group or
/// the list open (`coproc { ls; }`, `repeat 3 do ls; done`). A quoted `'}'`
/// is a program's name.
pub(super) fn bare_word(name: Node<'_>, source: &str, word: &str) -> bool {
    name.named_child_count() == 1
        && name.named_child(0).is_some_and(|child| {
            child.kind() == node_kinds::WORD && unit::text(&child, source) == word
        })
}
