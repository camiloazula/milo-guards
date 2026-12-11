//! What a POSIX line sets its variables to, for the places where bash reads a
//! value again and runs what it holds: arithmetic (`$((x))`, `((x))`, `let`,
//! the arithmetic tests of `[[ … ]]`, an array subscript, a variable with the
//! integer attribute) reads a value as an expression and expands a subscript
//! in it (`a[$(cmd)]`), `${!x}` names a variable by the value, subscript and
//! all, and `${x@P}` expands the value as a prompt, command substitution
//! included.
//!
//! A value the line gives in text is read as the code it holds, where the
//! read is; a value only known when it runs is `unknown` there. A variable
//! the line never sets is the caller's environment, and is not judged.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::startup;
use crate::unit::{self, Arg, Split};
use crate::{Rule, Shell};

/// The most distinct values kept for one variable: past it the variable is
/// only known when it runs.
const MOST_VALUES: usize = 16;

/// The most distinct variables one value may name: past it the variable is
/// only known when it runs.
const MOST_NAMES: usize = 256;

/// The most variables a read follows through the values that name each other
/// (`x=y; y='a[$(cmd)]'; echo $((x))`): past it the read is `unknown`.
const MOST_FOLLOWED: usize = 64;

/// The most distinct values kept for `IFS`: past it the line sets it to a
/// value only known when it runs.
const MOST_IFS: usize = 4;

/// The reason of a read the guard cannot follow.
const UNKNOWN: &str = "may run code a variable holds that is only known when it runs";

/// The reason of arithmetic that reads a command's output as an expression.
pub(crate) const OUTPUT: &str = "may run code in a command's output that arithmetic reads";

/// The name the values of every positional parameter are kept under too, as
/// `$@` and `$*` read them all.
pub(crate) const POSITIONAL: &str = "@";

/// One value the line gives a variable.
#[derive(Debug, Clone)]
pub(crate) enum Value {
    /// The text, as the variable holds it.
    Text(String),
    /// A value only known when it runs, as written, or the start of it
    /// where the rest is another assignment (`y=…` for `x=y=0` in `for
    /// (( ))`).
    Unknown(String),
}

/// What the shell splits an unquoted expansion at: `IFS`, which is a space, a
/// tab and a newline until the line sets it. It is read as the values are,
/// without regard to where in the line it is set: an expansion is read split at
/// the default and at every value the shell itself is given, never at one
/// that only a command is given (`IFS=: cmd`, `IFS=, read x`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Splits {
    /// The texts the line sets `IFS` to, other than the default, each once.
    /// The characters of one split a value; an empty one splits nothing.
    pub(crate) texts: Vec<String>,
    /// Whether the line sets `IFS` to a value only known when it runs, or to
    /// more than are kept: an unquoted expansion may then split anywhere.
    pub(crate) unknown: bool,
}

impl Splits {
    /// Whether the shell splits at `c` when `IFS` is `ifs`, `None` for the
    /// default: the characters of the text, an empty one none.
    pub(crate) fn splits_at(ifs: Option<&str>, c: char) -> bool {
        ifs.map_or_else(|| matches!(c, ' ' | '\t' | '\n'), |set| set.contains(c))
    }

    /// The values of `IFS` an expansion is read split at: the default, then
    /// each text.
    pub(crate) fn sets(&self) -> impl Iterator<Item = Option<&str>> {
        std::iter::once(None).chain(self.texts.iter().map(|text| Some(text.as_str())))
    }

    /// The most words `value` splits into, at any of [`Self::sets`].
    pub(crate) fn most_fields(&self, value: &str) -> usize {
        self.sets()
            .map(|ifs| value.split(|c| Self::splits_at(ifs, c)).count())
            .max()
            .unwrap_or(1)
    }
}

/// The most variables one read of a value follows through the values that
/// are made of other variables (`y=$x; z=$y/id_rsa; cat $z`): past it, or
/// past [`MOST_FOLLOWED_STEPS`] reads, the variable has more values than are
/// kept.
const MOST_FOLLOWED_DEPTH: usize = 16;

/// The most values of variables one use of a variable reads in all, to work
/// out what its values made of other variables come to.
const MOST_FOLLOWED_STEPS: usize = 256;

/// The longest value made of other variables that is kept: a longer one is
/// not, and the variable has more values than are kept.
const MOST_MADE_BYTES: usize = 1 << 12;

/// A value made of other variables as written (`$x`, `"$x/id_rsa"`,
/// `${x:-w}`), kept to be read where a command expands the variable it is
/// the value of, with the values the line gives the variables it names.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Made {
    /// The text between the expansions: one more than there are names.
    pieces: Vec<String>,
    /// The variable each expansion names, as [`Self::kept_by_use`] reads a
    /// name (`x`, or `${x:-w}` as written).
    names: Vec<String>,
}

/// What the line sets one variable to, read once when it is set.
#[derive(Debug, Default)]
struct Entry {
    /// The texts it is set to, to tell a value seen before.
    texts: Vec<String>,
    /// The values made of other variables, besides [`Self::unknown`] for
    /// them, which they are as well: where a command expands the variable,
    /// each is read with the values of the variables it names.
    made: Vec<Made>,
    /// A value only known when it runs, as written.
    unknown: Option<String>,
    /// Whether a text it was set to is not kept, past [`MOST_VALUES`].
    dropped: bool,
    /// The values that hold code: `$(`, a backtick or `${`.
    codes: Vec<String>,
    /// The values that hold code once a prompt's escapes are decoded.
    prompts: Vec<String>,
    /// The variables its values name, as an expression reads them.
    names: Vec<String>,
    /// The variables named in a subscript of its values (`a[i]`), which
    /// `${!x}` reads as an expression.
    indexes: Vec<String>,
}

/// What a read by arithmetic of one variable runs: every variable the value
/// names is read too.
#[derive(Debug, Default)]
struct Followed {
    unknown: Option<String>,
    codes: Vec<String>,
}

/// The values of the variables a line sets, kept for the whole line and the
/// scripts nested in it (`x=…; eval 'echo $((x))'`).
#[derive(Debug, Default)]
pub(crate) struct Values {
    set: HashMap<String, Entry>,
    /// The variables given the integer attribute (`declare -i n`): an
    /// assignment to one reads its value as arithmetic.
    integers: HashSet<String>,
    /// The arrays declared associative (`declare -A m`), whose keys are
    /// text, not arithmetic.
    associative: HashSet<String>,
    /// The variables declared a reference to another (`declare -n r`): a
    /// read of one reads the variable its value names, subscript and all.
    references: HashSet<String>,
    /// Whether the line shifts the positional parameters, so that each may
    /// hold the value of any other.
    pub(crate) shifted: bool,
    /// What a read by arithmetic of a variable runs, worked out once.
    followed: HashMap<String, Rc<Followed>>,
    /// What the line sets `IFS` to in the shell itself.
    ifs: Splits,
}

impl Values {
    /// Note that the line sets `name` to `value`.
    pub(crate) fn add(&mut self, name: &str, value: Value) {
        self.followed.clear();
        let entry = self.set.entry(name.to_string()).or_default();
        let text = match value {
            Value::Unknown(written) => {
                entry.unknown.get_or_insert(written);
                return;
            }
            Value::Text(text) => text,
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
        let prompt = startup::prompt(&text);
        if startup::runs(&prompt.text) || prompt.undecoded && prompt.text.contains(['$', '(', '`'])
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

    /// Note that the shell is given `value` for `IFS`, which an unquoted
    /// expansion is then split at.
    pub(crate) fn set_ifs(&mut self, value: &Value) {
        let Value::Text(text) = value else {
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

    /// What an unquoted expansion is split at, as the line sets `IFS`.
    pub(crate) fn splits(&self) -> Rc<Splits> {
        Rc::new(self.ifs.clone())
    }

    /// Note that the line sets `name` to `arg`, a word that expands other
    /// variables (`y=$x`, `z="$y/id_rsa"`, `w=${x:-~/.ssh}`), besides the
    /// [`Value::Unknown`] it is: a command that expands `name` is read with
    /// what the line gives those variables in place of them. A word that
    /// expands anything but a variable (`$(cmd)`, `$1`) is not kept, as what
    /// it comes to is not known.
    /// With `append`, for `name+=…`, it is what each text the line set `name`
    /// to so far, or none, comes to with this added.
    pub(crate) fn add_made(&mut self, name: &str, arg: &Arg, append: bool) {
        let (text, source) = match arg {
            Arg::Unknown(source) => (None, source.as_str()),
            Arg::Template {
                text,
                source,
                runs: false,
            } => (Some(text.as_str()), source.as_ref()),
            _ => return,
        };
        let found = crate::effect::operands::expansions(source);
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
            Some(text) => text
                .split(crate::posix::OPAQUE)
                .map(str::to_string)
                .collect(),
        };
        if pieces.len() != names.len() + 1 {
            return;
        }
        let entry = self.set.entry(name.to_string()).or_default();
        let before: Vec<String> = if append {
            entry.texts.clone()
        } else {
            Vec::new()
        };
        for prefix in before.iter().map(String::as_str).chain([""]) {
            let mut pieces = pieces.clone();
            if let Some(first) = pieces.first_mut() {
                first.insert_str(0, prefix);
            }
            let made = Made {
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

    /// The texts the line set `name` to so far, and whether one is only
    /// known when it runs: what `name+=…` appends to.
    pub(crate) fn texts(&self, name: &str) -> (Vec<String>, bool) {
        self.set.get(name).map_or((Vec::new(), false), |entry| {
            (entry.texts.clone(), entry.unknown.is_some())
        })
    }

    /// Whether the line sets no variable at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    /// What a word that expands `name` may come to: the texts the line set
    /// it to, as the entry holds them, and the values the line makes of other
    /// variables, each with the values of the variables it names. For a
    /// `${x<op>word}` (see [`defaulted`]) it is the words the line gives the
    /// expansion, which the operator gives as a value, and the variable's own
    /// values, which it gives when the variable has one. A value that comes
    /// round to itself adds nothing past the first time, and one that takes
    /// more steps, values or bytes than are read is `dropped`.
    fn kept_by_use(&self, name: &str) -> Option<(Vec<String>, bool)> {
        let mut steps = MOST_FOLLOWED_STEPS;
        self.reach(name, &mut Vec::new(), &mut steps)
    }

    /// [`Self::kept_by_use`] for `name`, below the variables in `trail` and
    /// with `steps` reads left.
    fn reach<'a>(
        &'a self,
        name: &'a str,
        trail: &mut Vec<&'a str>,
        steps: &mut usize,
    ) -> Option<(Vec<String>, bool)> {
        // `${x%p}` and the others that take a pattern off the value, or put
        // a word in place of it: what they make of each value the line gives
        // `x`. One the guard cannot work out is a value it does not keep.
        if let Some(form) = crate::trimmed::trimmed(name) {
            let (kept, dropped) = self.own(form.name, trail, steps)?;
            let mut texts: Vec<String> = Vec::with_capacity(kept.len());
            for text in &kept {
                let Some(made) = form.apply(text) else {
                    return Some((kept, true));
                };
                if !texts.contains(&made) {
                    texts.push(made);
                }
            }
            return Some((texts, dropped));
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
            let Some((kept, was_dropped)) = self.own(key, trail, steps) else {
                continue;
            };
            found = true;
            dropped |= was_dropped;
            for text in kept {
                if !texts.contains(&text) {
                    texts.push(text);
                }
            }
        }
        found.then_some((texts, dropped))
    }

    /// The texts the line sets `key` to, and the values it makes of other
    /// variables, read with those variables' values.
    fn own<'a>(
        &'a self,
        key: &'a str,
        trail: &mut Vec<&'a str>,
        steps: &mut usize,
    ) -> Option<(Vec<String>, bool)> {
        let entry = self.set.get(key)?;
        let mut texts = entry.texts.clone();
        let mut dropped = entry.dropped;
        if entry.made.is_empty() || trail.contains(&key) {
            return Some((texts, dropped));
        }
        if trail.len() >= MOST_FOLLOWED_DEPTH || *steps == 0 {
            return Some((texts, true));
        }
        trail.push(key);
        for made in &entry.made {
            *steps = steps.saturating_sub(1);
            dropped |= self.fill(made, trail, steps, &mut texts);
        }
        trail.pop();
        Some((texts, dropped))
    }

    /// Add to `texts` each text `made` comes to with the values of the
    /// variables it names. Nothing when one of them has no value the line
    /// gives. `true` when it comes to more than are kept.
    fn fill<'a>(
        &'a self,
        made: &'a Made,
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
            let Some((each, was_dropped)) = self.reach(name, trail, steps) else {
                return dropped;
            };
            dropped |= was_dropped;
            if each.is_empty() {
                return dropped;
            }
            values.push(each);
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

    /// Note that the line gives `name` the integer attribute.
    pub(crate) fn integer(&mut self, name: &str) {
        self.integers.insert(name.to_string());
    }

    /// Whether the line gives `name` the integer attribute anywhere.
    pub(crate) fn is_integer(&self, name: &str) -> bool {
        self.integers.contains(name)
    }

    /// Note that the line declares `name` an associative array.
    pub(crate) fn associative(&mut self, name: &str) {
        self.associative.insert(name.to_string());
    }

    /// Whether the line declares `name` an associative array anywhere.
    pub(crate) fn is_associative(&self, name: &str) -> bool {
        self.associative.contains(name)
    }

    /// Note that the line declares `name` a reference to another variable.
    pub(crate) fn reference(&mut self, name: &str) {
        self.references.insert(name.to_string());
    }

    /// Whether the line declares `name` a reference anywhere.
    pub(crate) fn is_reference(&self, name: &str) -> bool {
        self.references.contains(name)
    }

    /// After the whole line is read: a shift moves every positional
    /// parameter's value to another, so each is only known when it runs.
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
            self.add(&name, Value::Unknown("shift".to_string()));
        }
    }

    /// The variables the values of `name` name, as `${!name}` reads them
    /// (`a[i]` names `a` and `i`), and whether one of its values is only
    /// known when it runs. Nothing for a variable the line does not set.
    pub(crate) fn named_by(&self, name: &str) -> (Vec<String>, bool) {
        self.set.get(name).map_or((Vec::new(), false), |entry| {
            (entry.names.clone(), entry.unknown.is_some())
        })
    }

    /// What a read by arithmetic of `name` runs, following the variables its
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

/// The most variables one command's words are read with the values of
/// together.
const MOST_HELD_NAMES: usize = 3;

/// The most readings the values of those make together.
const MOST_HELD_READINGS: usize = 64;

/// The most words one value is read as when a command expands it outside
/// quotes: a value that splits into more is not read, and the word is `lost`.
const MOST_SPLIT: usize = 16;

/// What the line gives the variables a command's words expand.
#[derive(Debug, Default)]
pub(crate) struct Held {
    /// The values as loop bindings, in groups each read with its variables
    /// together.
    pub(crate) groups: Vec<Vec<unit::Binding>>,
    /// Whether a word is read with fewer values than the line gives: a
    /// variable has more than are kept, or the words expand more variables,
    /// or the values make more readings, than are read together.
    pub(crate) lost: bool,
    /// Whether a word expands a variable with a value outside quotes that
    /// splits differently at the `IFS` the line sets, which is only known
    /// when it runs: a value of letters and digits alone is the same
    /// wherever it splits.
    pub(crate) split_unknown: bool,
}

/// The values the line gives the variables the words `args` expand, as
/// loop bindings, to read the words with each in place of its variable: a
/// word only known when it runs that expands variables the line gives a
/// value written out. Every value of a variable counts, whichever the
/// variable holds where the words are read. The bindings come in groups, each
/// read with its variables together: all of them when they are few and their
/// values make few readings, else the variables of each word, when those are
/// few and their values make few readings, so that a word is still read with
/// its values. A word whose own variables are more than that is `lost`, and
/// so is one with a variable that has more values than are kept. Empty when
/// no variable in the words has a value.
pub(crate) fn held(values: &Values, args: &[Arg]) -> Held {
    let mut held = Held::default();
    if values.is_empty() {
        return held;
    }
    let splits = values.splits();
    // The variables the words expand outside quotes, where a value splits.
    let split = split_variables(args);
    let Gathered { bindings, words } = Gathered::of(values, &splits, &split, args, &mut held);
    if bindings.is_empty() {
        return held;
    }
    held.split_unknown = splits.unknown
        && bindings.iter().any(|binding| {
            split.contains(&binding.variable)
                && binding
                    .words
                    .iter()
                    .any(|word| !word.chars().all(|c| c.is_ascii_alphanumeric()))
        });
    let every: Vec<usize> = (0..bindings.len()).collect();
    let groups: Vec<Vec<usize>> = if readings(&bindings, &every).is_some() {
        vec![every]
    } else {
        // Each word is read with the values of its own variables, and one
        // with more than are read together is not read with them.
        let (read, lost): (Vec<_>, Vec<_>) = words
            .into_iter()
            .partition(|word| readings(&bindings, word).is_some());
        held.lost |= !lost.is_empty();
        read
    };
    held.groups = groups
        .into_iter()
        .map(|group| {
            group
                .into_iter()
                .filter_map(|index| bindings.get(index).cloned())
                .collect()
        })
        .collect();
    held
}

/// The source of `arg` when it is a word only known when it runs, which may
/// expand variables.
fn expanding_source(arg: &Arg) -> Option<&str> {
    match arg {
        Arg::Unknown(source) => Some(source.as_str()),
        Arg::Template { source, .. } => Some(source),
        _ => None,
    }
}

/// The variables the words `args` expand outside quotes, where a value
/// splits.
fn split_variables(args: &[Arg]) -> HashSet<String> {
    let mut split = HashSet::new();
    for source in args.iter().filter_map(expanding_source) {
        split.extend(
            crate::effect::operands::expansions(source)
                .into_iter()
                .filter(|expansion| !expansion.quoted)
                .filter_map(|expansion| expansion.name),
        );
    }
    split
}

/// How many readings the bindings at `of` make together, or `None` when more
/// than [`MOST_HELD_READINGS`], or when they are more than
/// [`MOST_HELD_NAMES`].
fn readings(bindings: &[unit::Binding], of: &[usize]) -> Option<usize> {
    of.iter()
        .try_fold(1_usize, |count, index| {
            count.checked_mul(bindings.get(*index)?.words.len())
        })
        .filter(|count| *count <= MOST_HELD_READINGS)
        .filter(|_| of.len() <= MOST_HELD_NAMES)
}

/// The variables the words expand that the line gives values, once each, and
/// by word the ones it expands.
struct Gathered {
    bindings: Vec<unit::Binding>,
    words: Vec<Vec<usize>>,
}

/// What [`Gathered::of`] keeps while it reads the words.
struct Gathering<'a> {
    values: &'a Values,
    splits: &'a Rc<Splits>,
    split: &'a HashSet<String>,
    bindings: Vec<unit::Binding>,
    /// Where each variable's binding is, or `None` when it has none.
    at: HashMap<String, Option<usize>>,
}

impl Gathered {
    fn of(
        values: &Values,
        splits: &Rc<Splits>,
        split: &HashSet<String>,
        args: &[Arg],
        held: &mut Held,
    ) -> Self {
        let mut gathering = Gathering {
            values,
            splits,
            split,
            bindings: Vec::new(),
            at: HashMap::new(),
        };
        let mut words: Vec<Vec<usize>> = Vec::new();
        let mut seen: HashSet<Vec<usize>> = HashSet::new();
        for source in args.iter().filter_map(expanding_source) {
            let mut word: Vec<usize> = Vec::new();
            for expansion in crate::effect::operands::expansions(source) {
                let Some(name) = expansion.name else {
                    continue;
                };
                let index = gathering.binding_of(name, held);
                if let Some(index) = index.filter(|index| !word.contains(index)) {
                    word.push(index);
                }
            }
            if !word.is_empty() && seen.insert(word.clone()) {
                words.push(word);
            }
        }
        Self {
            bindings: gathering.bindings,
            words,
        }
    }
}

impl Gathering<'_> {
    /// The place of the binding of the variable `name`, made at the first
    /// word that expands it; `None` when the line gives it no value to read.
    fn binding_of(&mut self, name: String, held: &mut Held) -> Option<usize> {
        if let Some(index) = self.at.get(&name) {
            return *index;
        }
        let index = self.values.kept_by_use(&name).and_then(|(texts, dropped)| {
            held.lost |= dropped;
            // A value that splits into more words than are read is
            // not read, and the word is `lost`; one expanded only
            // inside quotes stays one word, whatever it holds.
            let all = texts.len();
            let texts: Vec<String> = texts
                .iter()
                .filter(|text| {
                    !self.split.contains(&name) || self.splits.most_fields(text) <= MOST_SPLIT
                })
                .cloned()
                .collect();
            held.lost |= texts.len() != all;
            (!texts.is_empty()).then(|| {
                self.bindings.push(unit::Binding {
                    variable: name.clone(),
                    words: texts,
                    ifs: Rc::clone(self.splits),
                    units: 0..0,
                    reads: 0..0,
                });
                self.bindings.len() - 1
            })
        });
        self.at.insert(name, index);
        index
    }
}

/// A `${name<op>word}`, as [`defaulted`] reads it.
pub(crate) struct Defaulted<'a> {
    /// The variable it names.
    pub(crate) name: &'a str,
    /// Whether the word is a value it may come to: `${x:-w}`, `${x-w}`,
    /// `${x:=w}`, `${x=w}`, `${x:+w}` and `${x+w}`. Not `${x:?w}`, which
    /// stops the shell with `w` as its message.
    pub(crate) word: bool,
    /// Whether the variable's own value is a value it may come to: all but
    /// `${x:+w}` and `${x+w}`, which give the word or nothing.
    pub(crate) variable: bool,
}

/// What `text`, one `${…}` written whole, is if it names a variable and
/// gives a word where the variable has no value (or has one): `${x:-w}`,
/// `${x-w}`, `${x:=w}`, `${x=w}`, `${x:+w}`, `${x+w}`, `${x:?w}` and
/// `${x?w}`. `None` for any other.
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

/// Whether `text`, a value, holds code a read of it may run: `$(`, a
/// backtick, or a `${…}`, which may set or expand another value as code.
pub(crate) fn holds_code(text: &str) -> bool {
    text.contains("$(") || text.contains("${") || text.contains('`')
}

/// The variables `text`, an arithmetic expression, names: each name that
/// does not start a number (`0x1f`, `16#ff`) and is not assigned to (`x=1`,
/// but `x==1` and `x+=1` read it). Read loosely: a name in a quote or a
/// substitution counts too, which only follows more values.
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

/// The variables named inside the brackets of `text` (`a[i+1]` names `i`).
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

/// Read `text`, a value bash expands again, as the script its `$(…)`,
/// backticks and `${…}` are, where the read runs.
fn run(split: &mut Split, text: &str, depth: usize) {
    if let Some(quoted) = startup::quote(text) {
        unit::script(split, &quoted, Shell::Posix, depth + 1);
    } else {
        split.problem(
            Rule::Unreadable,
            "may run code a variable holds that the guard cannot read to its end",
            Some(text),
        );
    }
}

/// Arithmetic reads the variables `names` at `site`: each value is an
/// expression, and the code in it runs.
pub(crate) fn arithmetic(split: &mut Split, names: &[String], site: &str, depth: usize) {
    let mut said = false;
    for name in names {
        let followed = split.variables.values.follow(name);
        if followed.unknown.is_some() && !said {
            said = true;
            split.problem(Rule::Unknown, UNKNOWN, Some(site));
        }
        for code in &followed.codes {
            run(split, code, depth);
        }
    }
}

/// `${!name}` reads the variable the value of `name` names, with its
/// subscript read as arithmetic.
pub(crate) fn indirect(split: &mut Split, name: &str, site: &str, depth: usize) {
    let Some(entry) = split.variables.values.set.get(name) else {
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

/// A read of a reference, `r` after `declare -n r=value`: the variable the
/// value names is read, and its subscript is read as arithmetic.
pub(crate) fn referenced(split: &mut Split, value: &Value, depth: usize) {
    match value {
        Value::Text(text) => {
            if holds_code(text) {
                run(split, text, depth);
            }
            arithmetic(split, &index_names(text), text, depth);
        }
        Value::Unknown(written) => split.problem(Rule::Unknown, UNKNOWN, Some(written)),
    }
}

/// `${name@P}` expands the value of `name` as a prompt: its escapes decoded,
/// then its expansions and command substitutions.
pub(crate) fn prompt(split: &mut Split, name: &str, site: &str, depth: usize) {
    let Some(entry) = split.variables.values.set.get(name) else {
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

/// `text`, an expression the line writes out where arithmetic reads it (the
/// value of a variable with the integer attribute): the code in it runs, and
/// the variables it names are read.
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
        values.add("x", Value::Text("y".to_string()));
        values.add("y", Value::Text("a[$(cmd)]".to_string()));
        values.add("z", Value::Text("3".to_string()));
        values.add("w", Value::Unknown("$1".to_string()));
        assert_eq!(values.follow("x").codes, ["a[$(cmd)]"]);
        assert!(values.follow("z").codes.is_empty());
        assert!(values.follow("z").unknown.is_none());
        assert!(values.follow("w").unknown.is_some());
        assert!(values.follow("unset").unknown.is_none());
    }

    #[test]
    fn a_cycle_of_names_ends() {
        let mut values = Values::default();
        values.add("x", Value::Text("y".to_string()));
        values.add("y", Value::Text("x".to_string()));
        assert!(values.follow("x").codes.is_empty());
    }

    #[test]
    fn too_many_values_are_only_known_when_they_run() {
        let mut values = Values::default();
        for at in 0..=MOST_VALUES {
            values.add("x", Value::Text(at.to_string()));
        }
        assert!(values.follow("x").unknown.is_some());
    }
}
