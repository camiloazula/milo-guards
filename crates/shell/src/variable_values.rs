//! What a POSIX line sets its variables to, where bash runs what a value holds.
//!
//! Bash reads a value again in these places:
//! - arithmetic reads a value as an expression and expands a subscript in it
//!   (`a[$(cmd)]`). It does in `$((x))`, `((x))`, `let`, the arithmetic tests
//!   of `[[ … ]]`, an array subscript, and a variable with the integer
//!   attribute.
//! - `${!x}` names a variable by the value, subscript and all;
//! - `${x@P}` expands the value as a prompt, command substitution included.
//!
//! A value the line gives in text is read as the code it holds, where the read
//! is. A dynamic value is `unknown` there. A variable the line never sets is
//! the caller's environment, and is not judged.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

mod held;
mod substitution;

use crate::shell_startup;
use crate::unit::{self, Arg, Split};
use crate::{Rule, Shell};

pub(crate) use held::held;
pub(crate) use substitution::{most_bytes, most_words, substituted};

/// The most distinct values kept for one variable.
///
/// Past it the variable is dynamic.
const MOST_VALUES: usize = 16;

/// The most distinct variables one value may name.
///
/// Past it the variable is dynamic.
const MOST_NAMES: usize = 256;

/// The most variables a read follows through values that name each other.
///
/// An example is `x=y; y='a[$(cmd)]'; echo $((x))`. Past it the read is
/// `unknown`.
const MOST_FOLLOWED: usize = 64;

/// The most distinct values kept for `IFS`.
///
/// Past it the line sets it to a dynamic value.
const MOST_IFS: usize = 4;

/// The reason of a read the guard cannot follow.
const UNKNOWN: &str = "may run code a variable holds that is only known when it runs";

/// The reason of arithmetic that reads a command's output as an expression.
pub(crate) const OUTPUT: &str = "may run code in a command's output that arithmetic reads";

/// The name the values of every positional parameter are also kept under.
///
/// They are kept so because `$@` and `$*` read them all.
pub(crate) const POSITIONAL: &str = "@";

/// How an assignment gives a variable its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AssignOp {
    /// Marks `name=…`, whose value replaces what the variable held.
    Set,
    /// Marks `name+=…`, whose value is added to what the variable held.
    Append,
}

/// One value the line gives a variable.
#[derive(Debug, Clone)]
pub(crate) enum VariableValue {
    /// The text, as the variable holds it.
    Text(String),
    /// A dynamic value, as written, or the start of it.
    ///
    /// The start is kept where the rest is another assignment (`y=…` for
    /// `x=y=0` in `for (( ))`).
    Unknown(String),
}

/// What the shell splits an unquoted expansion at: `IFS`.
///
/// It is a space, a tab and a newline until the line sets it. It is read as
/// the values are, without regard to where in the line it is set. An
/// expansion is read split at the default and at every value the shell
/// itself is given. It is never split at one that only a command is given
/// (`IFS=: cmd`, `IFS=, read x`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Splits {
    /// The texts the line sets `IFS` to, other than the default, each once.
    ///
    /// The characters of one split a value; an empty one splits nothing.
    pub(crate) texts: Vec<String>,
    /// Whether the line sets `IFS` to a dynamic value, or to too many values.
    ///
    /// Too many is more than are kept. An unquoted expansion may then split
    /// anywhere.
    pub(crate) unknown: bool,
}

impl Splits {
    /// Whether the shell splits at `c` when `IFS` is `ifs`.
    ///
    /// `None` is the default. Otherwise it splits at the characters of the
    /// text, and an empty one splits at none.
    pub(crate) fn splits_at(ifs: Option<&str>, c: char) -> bool {
        ifs.map_or_else(|| matches!(c, ' ' | '\t' | '\n'), |set| set.contains(c))
    }

    /// Returns the values of `IFS` an expansion is split at: the default, then
    /// each text.
    pub(crate) fn sets(&self) -> impl Iterator<Item = Option<&str>> {
        std::iter::once(None).chain(self.texts.iter().map(|text| Some(text.as_str())))
    }

    /// Returns the most words `value` splits into, at any of [`Self::sets`].
    pub(crate) fn most_fields(&self, value: &str) -> usize {
        self.sets()
            .map(|ifs| value.split(|c| Self::splits_at(ifs, c)).count())
            .max()
            .unwrap_or(1)
    }
}

/// The most variables one read of a value follows through values made of
/// others.
///
/// An example is `y=$x; z=$y/id_rsa; cat $z`. Past it, or past
/// [`MOST_FOLLOWED_STEPS`] reads, the variable has more values than are kept.
const MOST_FOLLOWED_DEPTH: usize = 16;

/// The most values of variables one use of a variable reads in all.
///
/// They are read to work out what its values made of other variables come to.
const MOST_FOLLOWED_STEPS: usize = 256;

/// The longest value made of other variables that is kept.
///
/// A longer one is not, and the variable has more values than are kept.
const MOST_MADE_BYTES: usize = 1 << 12;

/// A value made of other variables as written (`$x`, `"$x/id_rsa"`,
/// `${x:-w}`).
///
/// It is kept to be read where a command expands the variable it is the
/// value of. It is read with the values the line gives the variables it
/// names.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ValueTemplate {
    /// The text between the expansions: one more than there are names.
    pieces: Vec<String>,
    /// The variable each expansion names, as [`Self::kept_by_use`] reads a
    /// name (`x`, or `${x:-w}` as written).
    names: Vec<String>,
}

/// What the line sets one variable to, read once when it is set.
#[derive(Debug, Default)]
struct ValueEntry {
    /// The texts it is set to, to tell a value seen before.
    texts: Vec<String>,
    /// The values made of other variables.
    ///
    /// They are also in [`Self::unknown`]. Where a command expands the
    /// variable, each is read with the values of the variables it names.
    made: Vec<ValueTemplate>,
    /// A dynamic value, as written.
    unknown: Option<String>,
    /// Whether a text it was set to is not kept, past [`MOST_VALUES`].
    dropped: bool,
    /// The values that hold code: `$(`, a backtick or `${`.
    codes: Vec<String>,
    /// The values that hold code once a prompt's escapes are decoded.
    prompts: Vec<String>,
    /// The variables its values name, as an expression reads them.
    names: Vec<String>,
    /// The variables named in a subscript of its values (`a[i]`).
    ///
    /// `${!x}` reads those subscripts as an expression.
    indexes: Vec<String>,
}

/// What a read by arithmetic of one variable runs.
///
/// Every variable the value names is read too.
#[derive(Debug, Default)]
struct Followed {
    unknown: Option<String>,
    codes: Vec<String>,
}

/// The values of the variables a line sets.
///
/// They are kept for the whole line and the scripts nested in it
/// (`x=…; eval 'echo $((x))'`).
#[derive(Debug, Default)]
pub(crate) struct Values {
    set: HashMap<String, ValueEntry>,
    /// The variables given the integer attribute (`declare -i n`).
    ///
    /// An assignment to one reads its value as arithmetic.
    integers: HashSet<String>,
    /// The arrays declared associative (`declare -A m`), whose keys are
    /// text, not arithmetic.
    associative: HashSet<String>,
    /// The variables declared a reference to another (`declare -n r`).
    ///
    /// A read of one reads the variable its value names, subscript and all.
    references: HashSet<String>,
    /// Whether the line shifts the positional parameters.
    ///
    /// Then each may hold the value of any other.
    pub(crate) shifted: bool,
    /// What a read by arithmetic of a variable runs, worked out once.
    followed: HashMap<String, Rc<Followed>>,
    /// What the line sets `IFS` to in the shell itself.
    ifs: Splits,
}

impl Values {
    /// Notes that the line sets `name` to `value`.
    pub(crate) fn add(&mut self, name: &str, value: VariableValue) {
        self.followed.clear();
        let entry = self.set.entry(name.to_string()).or_default();
        let text = match value {
            VariableValue::Unknown(written) => {
                entry.unknown.get_or_insert(written);
                return;
            }
            VariableValue::Text(text) => text,
        };
        if entry.texts.contains(&text) {
            return;
        }
        if entry.texts.len() >= MOST_VALUES {
            entry.unknown.get_or_insert(text);
            entry.dropped = true;
            return;
        }
        if holds_code(&text) {
            entry.codes.push(text.clone());
        }
        let prompt = shell_startup::prompt(&text);
        if shell_startup::runs(&prompt.text)
            || prompt.undecoded && prompt.text.contains(['$', '(', '`'])
        {
            entry.prompts.push(prompt.text.into_owned());
        }
        for (list, found) in [
            (&mut entry.names, names(&text)),
            (&mut entry.indexes, index_names(&text)),
        ] {
            for name in found {
                if list.len() >= MOST_NAMES {
                    entry.unknown.get_or_insert(text.clone());
                    break;
                }
                if !list.contains(&name) {
                    list.push(name);
                }
            }
        }
        entry.texts.push(text);
    }

    /// Notes that the shell is given `value` for `IFS`.
    ///
    /// An unquoted expansion is then split at it.
    pub(crate) fn set_ifs(&mut self, value: &VariableValue) {
        let VariableValue::Text(text) = value else {
            self.ifs.unknown = true;
            return;
        };
        let default = text.chars().all(|c| Splits::splits_at(None, c))
            && [' ', '\t', '\n'].iter().all(|c| text.contains(*c));
        if default || self.ifs.texts.contains(text) {
            return;
        }
        if self.ifs.texts.len() >= MOST_IFS {
            self.ifs.unknown = true;
        } else {
            self.ifs.texts.push(text.clone());
        }
    }

    /// Returns what an unquoted expansion is split at, as the line sets `IFS`.
    pub(crate) fn splits(&self) -> Rc<Splits> {
        Rc::new(self.ifs.clone())
    }

    /// Notes that the line sets `name` to `arg`, a word that expands other
    /// variables.
    ///
    /// Examples are `y=$x`, `z="$y/id_rsa"` and `w=${x:-~/.ssh}`. This is kept
    /// besides the [`VariableValue::Unknown`] it is. A command that expands
    /// `name` is read with what the line gives those variables in place of
    /// them. A word that expands anything but a variable (`$(cmd)`, `$1`) is
    /// not kept, as what it comes to is not known.
    /// For an [`AssignOp::Append`] (`name+=…`), it is what each text the line
    /// set `name` to so far, or none, comes to with this added.
    pub(crate) fn add_made(&mut self, name: &str, arg: &Arg, op: AssignOp) {
        let (text, source) = match arg {
            Arg::Unknown(source) => (None, source.as_str()),
            Arg::Template {
                text,
                source,
                runs: false,
            } => (Some(text.as_str()), source.as_ref()),
            _ => return,
        };
        let found = crate::words::expansions::expansions(source);
        let names: Option<Vec<String>> = found.iter().map(|each| each.name.clone()).collect();
        let Some(names) = names.filter(|names| !names.is_empty()) else {
            return;
        };
        let pieces: Vec<String> = match text {
            // A word that is one expansion and nothing else.
            None => match found.as_slice() {
                [only] if only.written.as_deref() == Some(source) => {
                    vec![String::new(), String::new()]
                }
                _ => return,
            },
            Some(text) => text.split(crate::arg::OPAQUE).map(str::to_string).collect(),
        };
        if pieces.len() != names.len() + 1 {
            return;
        }
        let entry = self.set.entry(name.to_string()).or_default();
        let before: Vec<String> = if op == AssignOp::Append {
            entry.texts.clone()
        } else {
            Vec::new()
        };
        for prefix in before.iter().map(String::as_str).chain([""]) {
            let mut pieces = pieces.clone();
            if let Some(first) = pieces.first_mut() {
                first.insert_str(0, prefix);
            }
            let made = ValueTemplate {
                pieces,
                names: names.clone(),
            };
            if entry.made.contains(&made) {
                continue;
            }
            if entry.made.len() >= MOST_VALUES {
                entry.dropped = true;
                return;
            }
            entry.made.push(made);
        }
    }

    /// Returns the value `name+=value` gives `name`.
    ///
    /// The value is the texts the line set it to so far, then `value`.
    ///
    /// Pieces may join into a `$(` none of them holds (`x='$'; x+='(cmd)'`). So
    /// a `$` or a backtick in any piece makes it dynamic, as does a dynamic
    /// text set so far.
    pub(crate) fn appended(&self, name: &str, value: VariableValue) -> VariableValue {
        let VariableValue::Text(added) = value else {
            return value;
        };
        let entry = self.set.get(name);
        let joined: String = entry
            .iter()
            .flat_map(|entry| entry.texts.iter().map(String::as_str))
            .chain([added.as_str()])
            .collect();
        let unknown = entry.is_some_and(|entry| entry.unknown.is_some());
        if unknown || joined.contains(['$', '`']) {
            VariableValue::Unknown(joined)
        } else {
            VariableValue::Text(joined)
        }
    }

    /// Whether the line sets no variable at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    /// Returns what a word that expands `name` may come to.
    ///
    /// It is the texts the line set it to, as the entry holds them. It is
    /// also the values the line makes of other variables, each with the
    /// values of the variables it names.
    ///
    /// For a `${x<op>word}` (see [`defaulted`]) it is the words the line gives
    /// the expansion, which the operator gives as a value. It is also the
    /// variable's own values, which it gives when the variable has one. A
    /// value that comes round to itself adds nothing past the first time. One
    /// that takes more steps, values or bytes than are read is dropped.
    fn kept_by_use(&self, name: &str) -> Option<KeptValues> {
        let mut steps = MOST_FOLLOWED_STEPS;
        self.reach(name, &mut Vec::new(), &mut steps)
    }

    /// Returns what [`Self::kept_by_use`] gives `name`, below the variables in
    /// `trail` and with `steps` reads left.
    fn reach<'a>(
        &'a self,
        name: &'a str,
        trail: &mut Vec<&'a str>,
        steps: &mut usize,
    ) -> Option<KeptValues> {
        // `${x%p}` and the others that take a pattern off the value, or put
        // a word in place of it: what they make of each value the line gives
        // `x`. One the guard cannot work out is a value it does not keep.
        if let Some(form) = crate::words::parameter_trimming::trimmed(name) {
            let kept = self.own(form.name, trail, steps)?;
            let mut texts: Vec<String> = Vec::with_capacity(kept.texts.len());
            for text in &kept.texts {
                let Some(made) = form.apply(text) else {
                    return Some(KeptValues {
                        texts: kept.texts,
                        dropped: true,
                    });
                };
                if !texts.contains(&made) {
                    texts.push(made);
                }
            }
            return Some(KeptValues {
                texts,
                dropped: kept.dropped,
            });
        }
        let Some(form) = defaulted(name) else {
            return self.own(name, trail, steps);
        };
        let keys = [
            form.word.then_some(name),
            form.variable.then_some(form.name),
        ];
        let mut texts: Vec<String> = Vec::new();
        let mut dropped = false;
        let mut found = false;
        for key in keys.into_iter().flatten() {
            let Some(kept) = self.own(key, trail, steps) else {
                continue;
            };
            found = true;
            dropped |= kept.dropped;
            for text in kept.texts {
                if !texts.contains(&text) {
                    texts.push(text);
                }
            }
        }
        found.then_some(KeptValues { texts, dropped })
    }

    /// Returns the texts the line sets `key` to, and the values made of other
    /// variables.
    ///
    /// Those values are read with the other variables' values.
    fn own<'a>(
        &'a self,
        key: &'a str,
        trail: &mut Vec<&'a str>,
        steps: &mut usize,
    ) -> Option<KeptValues> {
        let entry = self.set.get(key)?;
        let mut texts = entry.texts.clone();
        let mut dropped = entry.dropped;
        if entry.made.is_empty() || trail.contains(&key) {
            return Some(KeptValues { texts, dropped });
        }
        if trail.len() >= MOST_FOLLOWED_DEPTH || *steps == 0 {
            return Some(KeptValues {
                texts,
                dropped: true,
            });
        }
        trail.push(key);
        for made in &entry.made {
            *steps = steps.saturating_sub(1);
            dropped |= self.fill(made, trail, steps, &mut texts);
        }
        trail.pop();
        Some(KeptValues { texts, dropped })
    }

    /// Adds to `texts` each text `made` comes to with its variables' values.
    ///
    /// Those are the variables `made` names. Nothing is added when one of them
    /// has no value the line gives. It returns `true` when `made` comes to more
    /// than are kept.
    fn fill<'a>(
        &'a self,
        made: &'a ValueTemplate,
        trail: &mut Vec<&'a str>,
        steps: &mut usize,
        texts: &mut Vec<String>,
    ) -> bool {
        let mut dropped = false;
        let mut values: Vec<Vec<String>> = Vec::new();
        for name in &made.names {
            *steps = steps.saturating_sub(1);
            if *steps == 0 {
                return true;
            }
            let Some(each) = self.reach(name, trail, steps) else {
                return dropped;
            };
            dropped |= each.dropped;
            if each.texts.is_empty() {
                return dropped;
            }
            values.push(each.texts);
        }
        // Every combination of the values, as an odometer.
        let mut chosen = vec![0_usize; values.len()];
        loop {
            *steps = steps.saturating_sub(1);
            if *steps == 0 {
                return true;
            }
            let mut text = made.pieces.first().cloned().unwrap_or_default();
            for ((choice, each), piece) in
                chosen.iter().zip(&values).zip(made.pieces.iter().skip(1))
            {
                text.push_str(each.get(*choice).map_or("", String::as_str));
                text.push_str(piece);
            }
            if text.len() > MOST_MADE_BYTES || texts.len() >= MOST_VALUES {
                return true;
            }
            if !texts.contains(&text) {
                texts.push(text);
            }
            let mut place = 0;
            loop {
                let Some(digit) = chosen.get_mut(place) else {
                    return dropped;
                };
                *digit += 1;
                if values.get(place).is_some_and(|each| *digit < each.len()) {
                    break;
                }
                *digit = 0;
                place += 1;
            }
        }
    }

    /// Notes that the line gives `name` the integer attribute.
    pub(crate) fn integer(&mut self, name: &str) {
        self.integers.insert(name.to_string());
    }

    /// Whether the line gives `name` the integer attribute anywhere.
    pub(crate) fn is_integer(&self, name: &str) -> bool {
        self.integers.contains(name)
    }

    /// Notes that the line declares `name` an associative array.
    pub(crate) fn associative(&mut self, name: &str) {
        self.associative.insert(name.to_string());
    }

    /// Whether the line declares `name` an associative array anywhere.
    pub(crate) fn is_associative(&self, name: &str) -> bool {
        self.associative.contains(name)
    }

    /// Notes that the line declares `name` a reference to another variable.
    pub(crate) fn reference(&mut self, name: &str) {
        self.references.insert(name.to_string());
    }

    /// Whether the line declares `name` a reference anywhere.
    pub(crate) fn is_reference(&self, name: &str) -> bool {
        self.references.contains(name)
    }

    /// Settles the positional parameters, after the whole line is read.
    ///
    /// A shift moves every positional parameter's value to another, so each is
    /// dynamic.
    pub(crate) fn settle(&mut self) {
        if !self.shifted {
            return;
        }
        let positional: Vec<String> = self
            .set
            .keys()
            .filter(|name| {
                name.as_str() == POSITIONAL || name.bytes().all(|byte| byte.is_ascii_digit())
            })
            .cloned()
            .collect();
        for name in positional {
            self.add(&name, VariableValue::Unknown("shift".to_string()));
        }
    }

    /// Returns the variables the values of `name` name, as `${!name}` reads them.
    ///
    /// A value `a[i]` names `a` and `i`. It gives nothing for a variable the
    /// line does not set.
    pub(crate) fn named_by(&self, name: &str) -> Vec<String> {
        self.set
            .get(name)
            .map_or_else(Vec::new, |entry| entry.names.clone())
    }

    /// Returns what a read by arithmetic of `name` runs, following the variables its
    /// values name.
    fn follow(&mut self, name: &str) -> Rc<Followed> {
        if let Some(found) = self.followed.get(name) {
            return Rc::clone(found);
        }
        let mut followed = Followed::default();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut next = vec![name];
        while let Some(at) = next.pop() {
            if !seen.insert(at) {
                continue;
            }
            if seen.len() > MOST_FOLLOWED {
                followed.unknown.get_or_insert_with(|| name.to_string());
                break;
            }
            let Some(entry) = self.set.get(at) else {
                continue;
            };
            if let Some(unknown) = &entry.unknown {
                followed.unknown.get_or_insert_with(|| unknown.clone());
            }
            for code in &entry.codes {
                if !followed.codes.contains(code) {
                    followed.codes.push(code.clone());
                }
            }
            next.extend(entry.names.iter().map(String::as_str));
        }
        let followed = Rc::new(followed);
        self.followed.insert(name.to_string(), Rc::clone(&followed));
        followed
    }
}

/// The values a variable may hold, as [`Values::kept_by_use`] keeps them.
struct KeptValues {
    /// The texts kept.
    texts: Vec<String>,
    /// Whether a value took more steps, values or bytes than are read.
    ///
    /// Such a value is dropped, and the texts are not all of them.
    dropped: bool,
}

/// A `${name<op>word}`, as [`defaulted`] reads it.
pub(crate) struct Defaulted<'a> {
    /// The variable it names.
    pub(crate) name: &'a str,
    /// Whether the word is a value it may come to.
    ///
    /// That holds for `${x:-w}`, `${x-w}`, `${x:=w}`, `${x=w}`, `${x:+w}` and
    /// `${x+w}`. It does not hold for `${x:?w}`, which stops the shell with `w`
    /// as its message.
    pub(crate) word: bool,
    /// Whether the variable's own value is a value it may come to.
    ///
    /// That holds for all but `${x:+w}` and `${x+w}`, which give the word or
    /// nothing.
    pub(crate) variable: bool,
}

/// Returns what `text`, one whole `${…}`, is if it gives a word for a variable.
///
/// It must name a variable, and give a word where the variable has no value
/// (or has one). The forms are `${x:-w}`, `${x-w}`, `${x:=w}`, `${x=w}`,
/// `${x:+w}`, `${x+w}`, `${x:?w}` and `${x?w}`. The answer is `None` for any
/// other.
pub(crate) fn defaulted(text: &str) -> Option<Defaulted<'_>> {
    let inner = text.strip_prefix("${")?.strip_suffix('}')?;
    let end = inner
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(inner.len());
    let (name, rest) = inner.split_at(end);
    if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        return None;
    }
    let operator = rest.strip_prefix(':').unwrap_or(rest);
    let operator = operator.chars().next()?;
    if !matches!(operator, '-' | '=' | '+' | '?') {
        return None;
    }
    Some(Defaulted {
        name,
        word: operator != '?',
        variable: operator != '+',
    })
}

/// Whether `text`, a value, holds code a read of it may run.
///
/// That code is `$(`, a backtick, or a `${…}`, which may set or expand another
/// value as code.
pub(crate) fn holds_code(text: &str) -> bool {
    text.contains("$(") || text.contains("${") || text.contains('`')
}

/// Returns the variables `text`, an arithmetic expression, names.
///
/// A name counts when it does not start a number (`0x1f`, `16#ff`) and is not
/// assigned to (`x=1`, but `x==1` and `x+=1` read it). It is read loosely. A
/// name in a quote or a substitution counts too, which only follows more
/// values.
pub(crate) fn names(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found: Vec<String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        if !(bytes[at].is_ascii_alphanumeric() || matches!(bytes[at], b'_' | b'#' | b'@')) {
            at += 1;
            continue;
        }
        while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
            at += 1;
        }
        let word = &text[start..at];
        // A number in any base (`16#ff`, `0x1f`) is a number, all of it.
        if bytes[start].is_ascii_digit() || matches!(bytes[start], b'#' | b'@') {
            while at < bytes.len()
                && (bytes[at].is_ascii_alphanumeric() || matches!(bytes[at], b'_' | b'#' | b'@'))
            {
                at += 1;
            }
            at = at.max(start + 1);
            continue;
        }
        let rest = text[at..].trim_start();
        let assigned = rest.starts_with('=') && !rest.starts_with("==");
        if !assigned && seen.insert(word) {
            found.push(word.to_string());
        }
    }
    found
}

/// Returns the variables named inside the brackets of `text` (`a[i+1]` names `i`).
fn index_names(text: &str) -> Vec<String> {
    let mut depth = 0_usize;
    let mut inside = String::new();
    for c in text.chars() {
        match c {
            '[' => {
                depth += 1;
                inside.push(' ');
            }
            ']' => {
                depth = depth.saturating_sub(1);
                inside.push(' ');
            }
            _ if depth > 0 => inside.push(c),
            _ => {}
        }
    }
    names(&inside)
}

/// Reads `text`, a value bash expands again, as a script where the read runs.
///
/// The script is its `$(…)`, backticks and `${…}`.
fn run(split: &mut Split, text: &str, depth: usize) {
    if let Some(quoted) = shell_startup::quote(text) {
        unit::script(split, &quoted, Shell::Posix, depth + 1);
    } else {
        split.problem(
            Rule::Unreadable,
            "may run code a variable holds that the guard cannot read to its end",
            Some(text),
        );
    }
}

/// Notes that arithmetic reads the variables `names` at `site`.
///
/// Each value is an expression, and the code in it runs.
pub(crate) fn arithmetic(split: &mut Split, names: &[String], site: &str, depth: usize) {
    let mut said = false;
    for name in names {
        let followed = split.variable_values_mut().follow(name);
        if followed.unknown.is_some() && !said {
            said = true;
            split.problem(Rule::Unknown, UNKNOWN, Some(site));
        }
        for code in &followed.codes {
            run(split, code, depth);
        }
    }
}

/// Reads `${!name}`, which reads the variable that the value of `name` names.
///
/// Its subscript is read as arithmetic.
pub(crate) fn indirect(split: &mut Split, name: &str, site: &str, depth: usize) {
    let Some(entry) = split.variable_values().set.get(name) else {
        return;
    };
    let unknown = entry.unknown.is_some();
    let codes = entry.codes.clone();
    let indexes = entry.indexes.clone();
    if unknown {
        split.problem(Rule::Unknown, UNKNOWN, Some(site));
    }
    for code in &codes {
        run(split, code, depth);
    }
    arithmetic(split, &indexes, site, depth);
}

/// Notes a read of a reference, `r` after `declare -n r=value`.
///
/// The variable the value names is read, and its subscript is read as
/// arithmetic.
pub(crate) fn referenced(split: &mut Split, value: &VariableValue, depth: usize) {
    match value {
        VariableValue::Text(text) => {
            if holds_code(text) {
                run(split, text, depth);
            }
            arithmetic(split, &index_names(text), text, depth);
        }
        VariableValue::Unknown(written) => split.problem(Rule::Unknown, UNKNOWN, Some(written)),
    }
}

/// Reads `${name@P}`, which expands the value of `name` as a prompt.
///
/// Its escapes are decoded, then its expansions and command substitutions.
pub(crate) fn prompt(split: &mut Split, name: &str, site: &str, depth: usize) {
    let Some(entry) = split.variable_values().set.get(name) else {
        return;
    };
    let unknown = entry.unknown.is_some();
    let prompts = entry.prompts.clone();
    if unknown {
        split.problem(Rule::Unknown, UNKNOWN, Some(site));
    }
    for code in &prompts {
        run(split, code, depth);
    }
}

/// Reads `text`, an expression the line writes out where arithmetic reads it.
///
/// An example is the value of a variable with the integer attribute. The code
/// in it runs, and the variables it names are read.
pub(crate) fn expression(split: &mut Split, text: &str, depth: usize) {
    if holds_code(text) {
        run(split, text, depth);
    }
    arithmetic(split, &names(text), text, depth);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_read_as_an_expression_reads_them() {
        assert_eq!(names("x + y1*2"), ["x", "y1"]);
        assert_eq!(names("0x1f + 16#ff + 2#101"), Vec::<String>::new());
        assert_eq!(names("x = y"), ["y"]);
        assert_eq!(names("x == y"), ["x", "y"]);
        assert_eq!(names("x += 1"), ["x"]);
        assert_eq!(names("a[i]"), ["a", "i"]);
        assert_eq!(names("x x"), ["x"]);
    }

    #[test]
    fn a_subscript_names_its_variables() {
        assert_eq!(index_names("a[i+1]"), ["i"]);
        assert_eq!(index_names("a"), Vec::<String>::new());
        assert_eq!(index_names("a[b[j]]"), ["b", "j"]);
    }

    #[test]
    fn a_value_is_followed_through_the_names_it_holds() {
        let mut values = Values::default();
        values.add("x", VariableValue::Text("y".to_string()));
        values.add("y", VariableValue::Text("a[$(cmd)]".to_string()));
        values.add("z", VariableValue::Text("3".to_string()));
        values.add("w", VariableValue::Unknown("$1".to_string()));
        assert_eq!(values.follow("x").codes, ["a[$(cmd)]"]);
        assert!(values.follow("z").codes.is_empty());
        assert!(values.follow("z").unknown.is_none());
        assert!(values.follow("w").unknown.is_some());
        assert!(values.follow("unset").unknown.is_none());
    }

    #[test]
    fn a_cycle_of_names_ends() {
        let mut values = Values::default();
        values.add("x", VariableValue::Text("y".to_string()));
        values.add("y", VariableValue::Text("x".to_string()));
        assert!(values.follow("x").codes.is_empty());
    }

    #[test]
    fn too_many_values_are_only_known_when_they_run() {
        let mut values = Values::default();
        for at in 0..=MOST_VALUES {
            values.add("x", VariableValue::Text(at.to_string()));
        }
        assert!(values.follow("x").unknown.is_some());
    }
}
