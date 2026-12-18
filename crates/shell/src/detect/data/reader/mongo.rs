//! The `MongoDB` shell script a client is given.
//!
//! This finds the databases it drops and the files it reaches.

use super::commands::has_hole;
use super::lexical::{hole_end, line};
use super::{Program, SqlFindings};
use std::collections::HashMap;

/// Returns what the `MongoDB` shell script in `text` does.
///
/// It may drop a database or a collection, or delete every document of one.
pub(crate) fn mongo(text: &str, holes: bool) -> SqlFindings {
    let Some(tokens) = js_tokens(text, holes) else {
        return SqlFindings::UNREADABLE;
    };
    if tokens.first() == Some(&Js::Hole) {
        return SqlFindings::UNREADABLE;
    }
    read_script(&Script::new(tokens), holes)
}

/// Returns the tokens of a script.
///
/// It is `None` when a comment or a string is never closed.
fn js_tokens(text: &str, holes: bool) -> Option<Vec<Js>> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let next = chars.get(at + 1).copied();
        match c {
            c if c.is_whitespace() => at += 1,
            '/' if next == Some('/') => at = line(&chars, at).1,
            '/' if next == Some('*') => {
                let rest = chars.get(at + 2..)?;
                let end = rest.windows(2).position(|pair| pair == ['*', '/'])?;
                at += 2 + end + 2;
            }
            '`' if holes => {
                let close = chars
                    .get(at + 1..)
                    .and_then(|rest| rest.iter().position(|c| *c == '`'))?;
                at += close + 2;
                tokens.push(Js::Hole);
            }
            '\'' | '"' | '`' => tokens.push(Js::Quoted(string_body(&chars, &mut at)?)),
            '$' | '%' if holes && hole_end(&chars, at).is_some() => {
                at = hole_end(&chars, at).unwrap_or(at + 1);
                tokens.push(Js::Hole);
            }
            c if c.is_alphanumeric() || c == '_' || c == '$' => {
                tokens.push(Js::Name(name_at(&chars, &mut at, holes)));
            }
            c => {
                tokens.push(Js::Symbol(c));
                at += 1;
            }
        }
    }
    Some(tokens)
}

/// Returns what the string that opens at `at` holds.
///
/// `at` is moved past it. It is `None` when the string is never closed.
fn string_body(chars: &[char], at: &mut usize) -> Option<String> {
    let quote = chars.get(*at).copied()?;
    let mut body = String::new();
    *at += 1;
    loop {
        match chars.get(*at)? {
            '\\' => {
                body.extend(chars.get(*at + 1));
                *at += 2;
            }
            c if *c == quote => {
                *at += 1;
                return Some(body);
            }
            c => {
                body.push(*c);
                *at += 1;
            }
        }
    }
}

/// Returns the name that starts at `at`, and `at` moved past it.
///
/// A name with an expansion in it is read with the expansion empty:
/// `dropDatabase$x()` may be `dropDatabase()`.
fn name_at(chars: &[char], at: &mut usize, holes: bool) -> String {
    let mut name = String::new();
    while let Some(&c) = chars.get(*at) {
        if c == '$' && holes {
            if let Some(end) = hole_end(chars, *at) {
                *at = end;
                continue;
            }
        }
        if !(c.is_alphanumeric() || c == '_' || c == '$') {
            break;
        }
        name.push(c);
        *at += 1;
    }
    name
}

/// Returns what the tokens of a script do.
fn read_script(script: &Script, holes: bool) -> SqlFindings {
    let tokens = &script.tokens;
    let mut reading = SqlFindings::default();
    // What each `delete` command's object deletes, worked out once.
    let mut commands: HashMap<usize, bool> = HashMap::new();
    for (at, token) in tokens.iter().enumerate() {
        // An operation of a `bulkWrite`, an object in its list.
        if token == &Js::Symbol('{') && script.in_list(at) {
            reading.destroys |= script.bulk_deletes_all(at);
            continue;
        }
        let Some(call) = MongoCall::at(tokens, at) else {
            continue;
        };
        // What reaches the files and programs of the machine however it is
        // used, called or not:
        // - a process
        // - code run from text
        // - the global object a name is looked up in
        // - the legacy shell's file functions
        if call.named && reaches_machine(call.name) {
            reading.program = true;
            continue;
        }
        call.note(&mut reading, script, &mut commands, holes);
    }
    reading
}

/// How a name is used in a script.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Usage {
    /// It is called: `db.dropDatabase()`.
    Called,
    /// It is a key of an object: `{drop: 1}`.
    Key,
    /// It is neither.
    Plain,
}

/// A name in a script, and how it is used.
struct MongoCall<'a> {
    /// Where the name's token is.
    at: usize,
    name: &'a str,
    /// How it is used.
    usage: Usage,
    /// Where what it is called with starts.
    args: usize,
    /// Whether the name is used as a value, not as a key of an object.
    ///
    /// A key is `{process: 1}`. Values are `const r = require` and
    /// `x ? require : 0`.
    named: bool,
    /// Whether it stands alone, not as a method of something else.
    free: bool,
}

impl<'a> MongoCall<'a> {
    /// Returns the call the token at `at` is the name of.
    ///
    /// - A name is called (`db.dropDatabase()`) or is a key (`{drop: 1}`).
    /// - A string is a key (`{"drop": 1}`) or a name in brackets that is called
    ///   (`db["dropDatabase"]()`).
    fn at(tokens: &'a [Js], at: usize) -> Option<Self> {
        let token = tokens.get(at)?;
        let after = tokens.get(at + 1);
        let (name, usage, args) = match token {
            Js::Name(name) => {
                let usage = match after {
                    Some(Js::Symbol('(')) => Usage::Called,
                    Some(Js::Symbol(':')) => Usage::Key,
                    _ => Usage::Plain,
                };
                (name, usage, at + 2)
            }
            Js::Quoted(name) if after == Some(&Js::Symbol(':')) => (name, Usage::Key, at + 2),
            Js::Quoted(name)
                if after == Some(&Js::Symbol(']'))
                    && at
                        .checked_sub(1)
                        .is_some_and(|before| tokens.get(before) == Some(&Js::Symbol('['))) =>
            {
                let called = tokens.get(at + 2) == Some(&Js::Symbol('('));
                (
                    name,
                    if called { Usage::Called } else { Usage::Plain },
                    at + 3,
                )
            }
            _ => return None,
        };
        let before = at.checked_sub(1).and_then(|before| tokens.get(before));
        Some(Self {
            at,
            name,
            usage,
            args,
            named: !(usage == Usage::Key && matches!(before, Some(Js::Symbol('{' | ',')))),
            free: before != Some(&Js::Symbol('.')),
        })
    }

    /// Notes what the call does.
    ///
    /// It may drop or delete. It may also run a program or code the line does
    /// not show.
    fn note(
        &self,
        reading: &mut SqlFindings,
        script: &Script,
        commands: &mut HashMap<usize, bool>,
        holes: bool,
    ) {
        let called = self.usage == Usage::Called;
        let key = self.usage == Usage::Key;
        let args = self.args;
        match self.name {
            "dropDatabase" | "dropCollection" | "drop" | "dropAllUsers" | "dropAllRoles"
                if called || key =>
            {
                reading.destroys = true;
            }
            "dropAllUsersFromDatabase" | "dropAllRolesFromDatabase" if key => {
                reading.destroys = true;
            }
            "deleteMany" | "remove" if called => {
                reading.destroys |= !script.picks(args);
            }
            // The `delete` command: `{delete: "users", deletes: [{q: {},
            // limit: 0}]}`.
            "delete" if key && script.is_command(self.at) => {
                reading.destroys |= match script.parent.get(self.at).copied().flatten() {
                    Some(open) => *commands
                        .entry(open)
                        .or_insert_with(|| script.deletes_all(open)),
                    None => true,
                };
            }
            _ => self.note_program(reading, script, holes),
        }
    }

    /// Notes a program or code the call runs, if it does.
    fn note_program(&self, reading: &mut SqlFindings, script: &Script, holes: bool) {
        let called = self.usage == Usage::Called;
        let (named, args) = (self.named, self.args);
        match self.name {
            // `load("drop.js")` runs the script of a file, which the line
            // does not show, and so may `load` named as a value.
            "load" if called || (named && self.free) => reading.unseen = true,
            // A module may write files or run programs from what the script
            // builds, which is not read (`child_process`, `fs`, `vm`). Only the
            // few that cannot are read past. A dynamic module may be any. A
            // `require` or `import` named but not called may load any module.
            "require" | "import" if named => match script.literals(args) {
                Some(names) if called && names.iter().all(|name| is_harmless_module(name)) => {}
                _ => reading.program = true,
            },
            // The legacy shell's functions that run a program with the
            // words they are given: `runProgram('sh', '-c', 'ls')`. A free
            // call: `x.run(…)` is a method of something else.
            "runProgram"
            | "runNonMongoProgram"
            | "runMongoProgram"
            | "_runMongoProgram"
            | "startMongoProgram"
            | "startMongoProgramNoConnect"
            | "_startMongoProgram"
                if named =>
            {
                self.note_run(reading, script, holes);
            }
            "run" if named && self.free => self.note_run(reading, script, holes),
            _ => {}
        }
    }

    /// Notes the program the call runs, or that it runs one that is not shown.
    fn note_run(&self, reading: &mut SqlFindings, script: &Script, holes: bool) {
        if self.usage == Usage::Called {
            run_words(reading, script.literals(self.args), holes);
        } else {
            reading.program = true;
        }
    }
}

/// Returns whether the module `name` is one of Node's that cannot do harm.
///
/// Such a module cannot write a file or run a program. The name may have
/// `node:` before it or not.
fn is_harmless_module(name: &str) -> bool {
    matches!(
        name.strip_prefix("node:").unwrap_or(name),
        "assert"
            | "buffer"
            | "crypto"
            | "events"
            | "path"
            | "punycode"
            | "querystring"
            | "string_decoder"
            | "url"
            | "util"
    )
}

/// Returns whether a script that names `name` may reach the machine unfollowed.
///
/// The name counts whether it is called or not. It may reach the files and
/// programs of the machine in a way the reader does not follow:
/// - Node's `process` (`process.binding`, `process.dlopen`);
/// - code run from text (`eval`, `Function`, a `constructor`);
/// - the global object (`globalThis`, `global`);
/// - the legacy shell's file functions (`removeFile`, `copyFile`,
///   `writeFile`, `mkdir`, `cd`, `resetDbpath`, `copyDbpath`).
fn reaches_machine(name: &str) -> bool {
    matches!(
        name,
        "process"
            | "eval"
            | "Function"
            | "constructor"
            | "globalThis"
            | "global"
            | "removeFile"
            | "copyFile"
            | "writeFile"
            | "appendFile"
            | "mkdir"
            | "cd"
            | "resetDbpath"
            | "copyDbpath"
    )
}

/// Notes the program a call runs with `words`.
///
/// `words` are its arguments when each is a string. None, or one not written
/// out, is a program the line does not show. A word with a shell expansion in
/// it (`holes`), or a template literal's `${…}`, is dynamic.
fn run_words(reading: &mut SqlFindings, words: Option<Vec<String>>, holes: bool) {
    match words {
        Some(words)
            if !words.is_empty()
                && words
                    .iter()
                    .all(|word| !has_hole(word, holes) && !word.contains("${")) =>
        {
            reading.run(Program::Words(words));
        }
        _ => reading.program = true,
    }
}

/// A token of a `MongoDB` shell script.
#[derive(PartialEq)]
pub(super) enum Js {
    Name(String),
    /// A string, with what it holds.
    Quoted(String),
    Hole,
    Symbol(char),
}

/// The tokens of a `MongoDB` shell script, with its brackets matched.
///
/// It holds where each bracket closes and which bracket holds each token.
/// They are found in one pass, so each question about the script is answered
/// without reading it again.
pub(super) struct Script {
    pub(super) tokens: Vec<Js>,
    /// For each token, the index just past it or past its closing bracket.
    ///
    /// For a `{`, `[` or `(` it is the index just past the bracket that closes
    /// it, or the end. For any other token it is the index after it.
    pub(super) close: Vec<usize>,
    /// The bracket each token is directly inside.
    parent: Vec<Option<usize>>,
}

impl Script {
    /// Returns the text of the arguments of the call whose `(` is just before `args`.
    ///
    /// It is given when each argument is a string. It is `None` when any is
    /// anything else.
    fn literals(&self, args: usize) -> Option<Vec<String>> {
        let open = args.checked_sub(1)?;
        let end = self.close.get(open)?.checked_sub(1)?;
        let mut found = Vec::new();
        let mut at = args;
        while at < end {
            match self.tokens.get(at)? {
                Js::Quoted(text) => found.push(text.clone()),
                _ => return None,
            }
            at += 1;
            match self.tokens.get(at) {
                Some(Js::Symbol(',')) => at += 1,
                Some(Js::Symbol(')')) if at == end => {}
                _ => return None,
            }
        }
        Some(found)
    }

    pub(super) fn new(tokens: Vec<Js>) -> Self {
        let mut close: Vec<usize> = (1..=tokens.len()).collect();
        let mut parent = vec![None; tokens.len()];
        let mut open: Vec<usize> = Vec::new();
        for (at, token) in tokens.iter().enumerate() {
            if let Some(slot) = parent.get_mut(at) {
                *slot = open.last().copied();
            }
            match token {
                Js::Symbol('{' | '[' | '(') => open.push(at),
                Js::Symbol('}' | ']' | ')') => {
                    if let Some(start) = open.pop() {
                        if let Some(slot) = close.get_mut(start) {
                            *slot = at + 1;
                        }
                    }
                }
                _ => {}
            }
        }
        // A bracket never closed runs to the end.
        for start in open {
            if let Some(slot) = close.get_mut(start) {
                *slot = tokens.len();
            }
        }
        Self {
            tokens,
            close,
            parent,
        }
    }

    /// Returns the index just past the token at `at`, or past its bracket.
    ///
    /// Past a bracket means past all it holds.
    fn past(&self, at: usize) -> usize {
        self.close
            .get(at)
            .copied()
            .unwrap_or(self.tokens.len())
            .max(at + 1)
    }

    /// Returns whether the filter that starts at `at` picks documents.
    ///
    /// It does when it is an object written out with a field in it (`{a: 1}`,
    /// `{"a.b": 1}`, `{$or: […]}`).
    ///
    /// These pick every document there may be:
    ///
    /// - no filter (`)`)
    /// - an empty one (`{}`)
    /// - one with a spread from a value (`{...f}`, `{a: 1, ...f}`, where `f`
    ///   may hold any field)
    /// - a dynamic one (`f`, `$F`)
    pub(super) fn picks(&self, at: usize) -> bool {
        self.tokens.get(at) == Some(&Js::Symbol('{'))
            && matches!(self.tokens.get(at + 1), Some(Js::Name(_) | Js::Quoted(_)))
            && self.tokens.get(at + 2) == Some(&Js::Symbol(':'))
            && !self.spreads(at)
    }

    /// Returns the tokens written at the own level of the object from `open`.
    ///
    /// `open` is its `{`. The bracket that closes it is among them. A bracket in
    /// it stands for all it holds.
    fn own(&self, open: usize) -> impl Iterator<Item = usize> + '_ {
        let end = self.past(open);
        std::iter::successors(Some(open + 1), move |at| Some(self.past(*at)))
            .take_while(move |at| *at < end)
    }

    /// Returns whether the object from `open` spreads a value at its own level.
    ///
    /// An example is `{a: 1, ...o}`. A spread may set any key, or replace one
    /// written before it.
    fn spreads(&self, open: usize) -> bool {
        let dot = Some(&Js::Symbol('.'));
        self.own(open).any(|at| {
            self.tokens.get(at) == dot
                && self.tokens.get(at + 1) == dot
                && self.tokens.get(at + 2) == dot
        })
    }

    /// Returns where the value of the last key `name` of the object from `open` starts.
    ///
    /// The key is written at the object's own level. JavaScript takes the last of
    /// keys of the same name. A spread is not looked into.
    fn key_of(&self, open: usize, name: &str) -> Option<usize> {
        self.own(open)
            .filter(|at| {
                matches!(self.tokens.get(*at), Some(Js::Name(key) | Js::Quoted(key)) if key == name)
                    && self.tokens.get(at + 1) == Some(&Js::Symbol(':'))
            })
            .last()
            .map(|at| at + 2)
    }

    /// Returns where the value of the key `name` of the object from `open` starts.
    ///
    /// It is given when the line shows it. It is `None` when the object has no
    /// such key, or spreads a value that may set it.
    fn value_of(&self, open: usize, name: &str) -> Option<usize> {
        if self.spreads(open) {
            return None;
        }
        self.key_of(open, name)
    }

    /// Returns whether the `{` at `open` is an item of a list (`[{…}, {…}]`).
    ///
    /// The operations of a `bulkWrite` are in such a list.
    fn in_list(&self, open: usize) -> bool {
        self.parent
            .get(open)
            .copied()
            .flatten()
            .is_some_and(|list| self.tokens.get(list) == Some(&Js::Symbol('[')))
    }

    /// Returns the name of the call whose `(` is at `open`.
    ///
    /// It is given if a name comes right before the `(`.
    fn call_name(&self, open: usize) -> Option<&str> {
        if self.tokens.get(open) != Some(&Js::Symbol('(')) {
            return None;
        }
        match self.tokens.get(open.checked_sub(1)?)? {
            Js::Name(name) => Some(name),
            _ => None,
        }
    }

    /// Returns whether a `bulkWrite` operation, the object from `open`, may delete everything.
    ///
    /// It may with a `deleteMany` whose filter picks none
    /// (`{deleteMany: {filter: {}}}`). In the client's `bulkWrite` of mongosh
    /// 2.3, it is `{name: "deleteMany", filter: {}}`. An operation with a spread
    /// that may make it one is taken as one.
    fn bulk_deletes_all(&self, open: usize) -> bool {
        let named = self.key_of(open, "name");
        let operation = self.key_of(open, "deleteMany");
        if self.spreads(open) {
            return named.is_some() || operation.is_some();
        }
        if let Some(operation) = operation {
            let filter = match self.tokens.get(operation) {
                Some(Js::Symbol('{')) => self.value_of(operation, "filter"),
                _ => None,
            };
            if !filter.is_some_and(|filter| self.picks(filter)) {
                return true;
            }
        }
        named.is_some_and(
            |name| matches!(self.tokens.get(name), Some(Js::Quoted(name)) if name == "deleteMany"),
        ) && !self
            .value_of(open, "filter")
            .is_some_and(|filter| self.picks(filter))
    }

    /// Returns whether the key `delete` at `at` names the `delete` command, not a field.
    ///
    /// It does when its object is what `runCommand` or `adminCommand` is
    /// given. It also does in an object no other call is given, when it is
    /// the first key, as a command's name is, and its value can be a
    /// collection's name.
    fn is_command(&self, at: usize) -> bool {
        let Some(open) = self.parent.get(at).copied().flatten() else {
            return false;
        };
        if self.tokens.get(open) != Some(&Js::Symbol('{')) {
            return false;
        }
        let call = self
            .parent
            .get(open)
            .copied()
            .flatten()
            .and_then(|outer| self.call_name(outer));
        if let Some(call) = call {
            return matches!(call, "runCommand" | "adminCommand");
        }
        let literal = |name: &str| {
            matches!(name, "true" | "false" | "null" | "undefined")
                || name.starts_with(|c: char| c.is_ascii_digit())
        };
        at == open + 1
            && match self.tokens.get(at + 2) {
                Some(Js::Quoted(_) | Js::Hole) => true,
                Some(Js::Name(name)) => !literal(name),
                _ => false,
            }
    }

    /// Returns whether the `delete` command, the object from `open`, may delete everything.
    ///
    /// It does when one of its `deletes` has a filter that picks none
    /// ([`Script::picks`]) and no `limit` of 1. It also does when the deletes are
    /// not written out.
    fn deletes_all(&self, open: usize) -> bool {
        let Some(list) = self.value_of(open, "deletes") else {
            return true;
        };
        if self.tokens.get(list) != Some(&Js::Symbol('[')) {
            return true;
        }
        let end = self.past(list).saturating_sub(1);
        let mut each = list + 1;
        while each < end {
            match self.tokens.get(each) {
                Some(Js::Symbol(',')) => each += 1,
                Some(Js::Symbol('{')) => {
                    let one = self.value_of(each, "limit").is_some_and(
                        |limit| matches!(self.tokens.get(limit), Some(Js::Name(n)) if n == "1"),
                    );
                    let filter = self.value_of(each, "q");
                    if !one && !filter.is_some_and(|filter| self.picks(filter)) {
                        return true;
                    }
                    each = self.past(each);
                }
                // A dynamic delete.
                _ => return true,
            }
        }
        false
    }
}
