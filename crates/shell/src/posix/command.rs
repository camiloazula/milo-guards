//! One command of the walk: its program and arguments, the readings, writes
//! and values it adds, and the nodes that stand for a command.

use std::ops::Range;
use std::rc::Rc;

use tree_sitter::Node;

use super::assignments::bare_word;
use super::cuts::{cut_before, cut_chain, names_by_pattern};
use super::lists::{dashes_before_heredoc, plain, Cursor};
use super::words::{
    literal_tilde, literal_user_tilde, only_reads_as_assignment, quoted_time, spelled_arguments,
    Alt,
};
use super::{bare_balance, msys_drive, msys_switch, Walker};
use crate::dotglob;
use crate::extended::{self, Reading};
use crate::launch;
use crate::startup;
use crate::unit::{self, Arg, Stage, Unit};
use crate::{Rule, Shell};

impl Walker<'_> {
    #[expect(
        clippy::too_many_lines,
        reason = "logic over the line limit, to be split into named steps"
    )]
    pub(super) fn command(&mut self, node: Node<'_>, stage: Option<Stage>) {
        let Some(name) = node.child_by_field_name("name") else {
            return;
        };
        // The words its brace lists are spelled out into are counted for it
        // alone: an earlier command cannot use up what it may spell.
        self.split.spelled_words = 0;
        // `rm -rf ${GLOBIGNORE:=x}*git`: set while the words are expanded,
        // before the wildcard is.
        if self.holds_ignore_assignment(node) {
            self.split.hide();
        }
        let mut cursor = node.walk();
        let mut nodes: Vec<Node<'_>> = node
            .children_by_field_name("argument", &mut cursor)
            .collect();
        // A word the grammar cut at a `$` is read whole: the nodes after the
        // name that are its rest are no arguments. When the name is itself the
        // rest of a prefix assignment's value or of a redirect's file, the
        // program is the first argument after it.
        let mut name = name;
        let mut named_nothing = false;
        let (rest_of_name, _) = cut_chain(name, self.source);
        nodes.drain(..rest_of_name.min(nodes.len()));
        if cut_before(node, name, self.source) {
            // The words after it that are assignments too are not read as
            // such: the line is unknown.
            let mut skipped = 0;
            while let Some(first) = nodes.get(skipped).copied().filter(|first| {
                launch::is_assignment(unit::text(first, self.source))
                    && first.kind() != "command_name"
            }) {
                self.split.problem(
                    Rule::Unknown,
                    "sets a variable after a word the guard reads whole",
                    Some(unit::text(&first, self.source)),
                );
                let (joined, _) = cut_chain(first, self.source);
                skipped = (skipped + 1 + joined).min(nodes.len());
            }
            nodes.drain(..skipped);
            if nodes.is_empty() {
                named_nothing = true;
            } else {
                name = nodes.remove(0);
                let (joined, _) = cut_chain(name, self.source);
                nodes.drain(..joined.min(nodes.len()));
            }
        }
        // `./* -rf /`: the shell expands an unquoted wildcard in the
        // program's name, and the first name it matches is the program.
        let mut program_range = name.byte_range();
        let program = if named_nothing {
            // The words the grammar took for more files of a redirect after
            // the cut word are the program and its arguments (see [`Lost`]).
            self.lost_program(node, &mut program_range)
                .unwrap_or_else(|| {
                    // A prefix assignment or a redirect and no command after it.
                    Arg::Known(":".to_string())
                })
        } else if names_by_pattern(name, self.source) {
            Arg::Unknown(unit::text(&name, self.source).to_string())
        } else {
            self.arg(name)
        };
        let program_word = self.spot(program_range, &program, true);
        // The word of each argument, in step with `args`, when the line is
        // read for its ranges.
        let keep = self.split.placing.is_some();
        let mut words: Vec<Option<usize>> = Vec::new();
        // The grammar reads the `0` of `cmd 0< f` as an argument and the `<`
        // as a redirect of its own: the `0` is the redirect's descriptor.
        if nodes
            .last()
            .is_some_and(|last| self.descriptor_of_redirect(node, *last))
        {
            nodes.pop();
        }
        self.drop_descriptors(node, &mut nodes);
        // `bash <(curl -s https://x)`: a process substitution whose commands
        // download, run as a script, is a download.
        for arg in &nodes {
            if arg.kind() == "process_substitution" && self.downloads(*arg) {
                self.split
                    .downloads
                    .insert(unit::text(arg, self.source).to_string());
            }
        }
        // The `}` that closes a group a `coproc` opened runs nothing, nor
        // does the `done` that closes the list of a `repeat N do`.
        if self.split.open_groups > 0 && nodes.is_empty() && bare_word(name, self.source, "}") {
            self.split.open_groups -= 1;
            return;
        }
        if self.split.open_dos > 0 && nodes.is_empty() && bare_word(name, self.source, "done") {
            self.split.close_do();
            return;
        }
        // `rm -rf *git(D)`: the qualifier is for this command's wildcards.
        let mut qualified = nodes.iter().any(|arg| self.qualified(*arg));
        let mut args = Vec::with_capacity(nodes.len());
        // The words zsh reads another way with `extendedglob` on, by where
        // they stand in `args`, and what each reads as.
        let mut readings = Vec::new();
        // The brace words among them, spelled out (see [`Self::spelled`]),
        // and where the last of them ends.
        let mut alts: Vec<Alt> = Vec::new();
        let mut alt_until = 0;
        // The arguments that read as an assignment but are not written as
        // one (`'X'=v`), by where they stand in `args`.
        let mut lookalikes: Vec<usize> = Vec::new();
        let mut nodes = Cursor::new(nodes);
        while let Some(arg) = nodes.next() {
            // `exec {fd}>out`: a `{NAME}` stuck to a redirect is where bash
            // puts the descriptor it opens, not an argument.
            if let Some(name) = self.names_descriptor(arg) {
                self.set_by_reading(
                    &Arg::Known(name),
                    Arg::Unknown(unit::text(&arg, self.source).to_string()),
                );
                continue;
            }
            // `$"text"` is a locale-translated string: its `$` comes apart
            // from the string, and the word is only known when it runs.
            let translated = !arg.is_named()
                && unit::text(&arg, self.source) == "$"
                && nodes
                    .peek()
                    .is_some_and(|next| next.start_byte() == arg.end_byte());
            // `coproc { {rm,-rf,~}; }`: the grammar reads `{ {` as one word
            // and the rest of the brace list its last `{` opens as the next
            // one. The shell reads a `{` for the first and the list for the
            // rest.
            let opening = arg.kind() == "word"
                && launch::opens_group(unit::text(&arg, self.source))
                && nodes.peek().is_some_and(|next| {
                    next.start_byte() == arg.end_byte()
                        && crate::path::brace_list(&format!("{{{}", unit::text(next, self.source)))
                });
            if let (true, Some(string)) = (translated, nodes.peek().copied()) {
                nodes.next();
                let word = self
                    .source
                    .get(arg.start_byte()..string.end_byte())
                    .unwrap_or_default();
                // Its text is a locale's translation, the text itself where
                // there is none: a `~` in it is a plain character there.
                if let Arg::Known(inner) = self.arg(string) {
                    if inner.starts_with('~') {
                        readings.push((args.len(), vec![Arg::Known(format!("./{inner}"))]));
                    }
                }
                let word = Arg::Unknown(word.to_string());
                let at = self.spot(arg.start_byte()..string.end_byte(), &word, true);
                if keep {
                    words.push(at);
                }
                args.push(word);
            } else if let (true, Some(next)) = (opening, nodes.peek().copied()) {
                nodes.next();
                let braces = unit::text(&arg, self.source).matches('{').count();
                let from = args.len();
                args.extend((1..braces).map(|_| Arg::Known("{".to_string())));
                args.push(match self.arg(next) {
                    Arg::Known(text) => Arg::Known(format!("{{{text}")),
                    _ => Arg::Unknown(
                        self.source
                            .get(arg.end_byte().saturating_sub(1)..next.end_byte())
                            .unwrap_or_default()
                            .to_string(),
                    ),
                });
                // Words the shell reads apart from what the grammar read:
                // each is in the two, not one of them as written.
                if self.split.placing.is_some() {
                    for word in args.get(from..).unwrap_or_default().to_vec() {
                        words.push(self.spot(arg.start_byte()..next.end_byte(), &word, false));
                    }
                }
                // A list that starts a word with an escape (`{\-c,x}`) is cut
                // so too, after its `{`: it is the one word the line writes.
                if unit::text(&arg, self.source) == "{" && arg.start_byte() >= alt_until {
                    let (end, joined) =
                        self.word_end(arg.start_byte(), next.end_byte(), nodes.rest());
                    let range = arg.start_byte()..end;
                    // The nodes joined are not read again one at a time,
                    // whether or not the word makes any.
                    alt_until = alt_until.max(end);
                    if let Some(made) = self.spelled_words(range.clone(), false) {
                        let spots = made
                            .iter()
                            .map(|word| self.spot(range.clone(), word, false))
                            .collect();
                        alts.push(Alt {
                            at: from,
                            count: args.len() - from + joined,
                            args: made,
                            spots,
                        });
                    }
                }
            } else {
                // A word the grammar cut at a `$` is read whole: the nodes
                // after it that are its rest are no words of their own.
                let (cut, cut_end) = cut_chain(arg, self.source);
                // The words the shell makes of a brace list in it are one
                // more way to read the command.
                if arg.start_byte() >= alt_until {
                    let (end, alt) = self.spelled(arg, nodes.rest(), args.len());
                    // Where its nodes that were joined end, whether or not it
                    // made words: they are not read again one at a time.
                    alt_until = alt_until.max(end);
                    alts.extend(alt);
                }
                let value = literal_user_tilde(self.arg(arg), arg, self.source);
                let written = unit::text(&arg, self.source);
                if only_reads_as_assignment(&value, written) || quoted_time(&value, written) {
                    lookalikes.push(args.len());
                }
                self.split
                    .note_ruby_pwd_word(&value, unit::text(&arg, self.source));
                if let Some(reading) = self.zsh_reading(arg) {
                    readings.push((args.len(), reading));
                } else if let Some(literal) = literal_tilde(&value, arg, self.source) {
                    readings.push((args.len(), vec![literal]));
                }
                let at = self.spot(arg.start_byte()..cut_end, &value, true);
                if keep {
                    words.push(at);
                }
                args.push(value);
                for _ in 0..cut {
                    nodes.next();
                }
            }
        }
        // `rm 2>/dev/null -rf ~`: the words the grammar took for more files
        // of a redirect after the command are its arguments.
        let before_lost = args.len();
        let mut lost_alts: Vec<Option<Alt>> = Vec::new();
        let lost_ranges: Vec<Range<usize>> = self
            .lost
            .as_ref()
            .filter(|lost| lost.command == node.id())
            .map(|lost| lost.ranges.clone())
            .unwrap_or_default();
        // Two nodes of the command with an escaped blank between them are
        // one word the grammar cut apart, where a quote ends before the
        // blank: the guard reads the pieces as two words, and says so.
        if self.cut_apart(node, &lost_ranges) {
            self.split.read_as_two(Some(program.text()));
        }
        let mut each = 0;
        while let Some(first) = lost_ranges.get(each) {
            // The grammar cuts these words as the others: the nodes that
            // touch, while a `{` is not closed, are one word.
            let start = first.start;
            let mut end = first.end;
            let mut last = each;
            let mut open = bare_balance(self.source.get(start..end).unwrap_or_default());
            while open > 0 {
                let Some(next) = lost_ranges.get(last + 1).filter(|next| next.start == end) else {
                    break;
                };
                open += bare_balance(self.source.get(next.start..next.end).unwrap_or_default());
                end = next.end;
                last += 1;
            }
            let at = args.len() + lost_alts.len();
            let range = start..end;
            let args_of = self.spelled_words(range.clone(), false);
            lost_alts.push(args_of.map(|args| {
                let spots = args
                    .iter()
                    .map(|word| self.spot(range.clone(), word, false))
                    .collect();
                Alt {
                    at,
                    count: last + 1 - each,
                    args,
                    spots,
                }
            }));
            // The other words of it are in the first's.
            for _ in each..last {
                lost_alts.push(Some(Alt {
                    at,
                    count: 1,
                    args: Vec::new(),
                    spots: Vec::new(),
                }));
            }
            each = last + 1;
        }
        if let Some(lost) = self.lost.as_ref().filter(|lost| lost.command == node.id()) {
            for (at, (range, word)) in lost.ranges.iter().zip(&lost.words).enumerate() {
                let written = self.source.get(range.clone()).unwrap_or_default();
                if only_reads_as_assignment(word, written) || quoted_time(word, written) {
                    lookalikes.push(args.len() + at);
                }
            }
            args.extend(lost.words.iter().cloned());
            qualified |= lost.qualified;
            if self.split.placing.is_some() {
                let lost_words: Vec<(Range<usize>, Arg)> = lost
                    .ranges
                    .iter()
                    .cloned()
                    .zip(lost.words.iter().cloned())
                    .collect();
                for (range, word) in lost_words {
                    words.push(self.spot(range, &word, true));
                }
            }
        }
        // The grammar leaves a `-` that is the last word before a
        // here-document out of the tree (`cat a - <<EOF` has the argument
        // `a` only): it is an argument all the same.
        let lost = dashes_before_heredoc(self.source.get(node.end_byte()..).unwrap_or_default());
        args.extend(std::iter::repeat_n(Arg::Known("-".to_string()), lost));
        // A here-document or here-string is the program's input. tree-sitter
        // drops a lone `-` before the redirect (`python3 - <<'PY'`), which
        // names that input, so it is put back when the lines above did not.
        let mut stdin = None;
        if let Some((input, from)) = self.input(node) {
            let gap = self.source.get(node.start_byte()..from).unwrap_or_default();
            if lost == 0
                && gap.split_whitespace().any(|word| word == "-")
                && !args.iter().any(|arg| arg.known() == Some("-"))
            {
                args.push(Arg::Known("-".to_string()));
            }
            stdin = Some(input);
        }
        // `read GLOBIGNORE`, `printf -v GLOBIGNORE`, `printf -vGLOBIGNORE`,
        // `let GLOBIGNORE=1`: set by a command whose value the line does not
        // show or reads as an assignment.
        let names = |at: usize| args.get(at).and_then(Arg::known) == Some(dotglob::GLOBIGNORE);
        let sets = match program.known() {
            Some("read" | "mapfile" | "readarray") => (0..args.len()).any(names),
            Some("printf") => {
                args.iter().any(|arg| {
                    arg.known().and_then(|word| word.strip_prefix("-v"))
                        == Some(dotglob::GLOBIGNORE)
                }) || args
                    .iter()
                    .enumerate()
                    .any(|(at, arg)| arg.known() == Some("-v") && names(at + 1))
            }
            Some("let") => args
                .iter()
                .any(|arg| dotglob::assigns_hiding(arg) || dotglob::arithmetic_hides(arg)),
            _ => false,
        };
        if sets {
            self.split.hide();
        }
        if program
            .known()
            .is_some_and(|name| startup::read_into(name, &args))
        {
            self.split.problem(
                Rule::Unknown,
                "sets a variable the shell runs later to a value only known when it runs",
                Some(program.text()),
            );
        }
        // `BASH_ENV=f bash -c '…'`: the shell it starts runs `f` first.
        let mut cursor = node.walk();
        let assignments: Vec<Node<'_>> = node
            .children(&mut cursor)
            .filter(|child| child.kind() == "variable_assignment")
            .collect();
        let mut startup = Rc::default();
        // In front of a special builtin the assignment outlives it: it stays
        // set, and exported, for the rest of the line (POSIX mode, and an
        // `EXIT` or `RETURN` trap that runs with it still set). It is read
        // as the line-level statement it then is.
        let outlives = program
            .known()
            .is_some_and(|name| startup::SPECIAL.contains(&name));
        for assignment in &assignments {
            if let Some(file) = self.startup(*assignment) {
                if outlives {
                    self.split.add_startup(file);
                } else if !startup::push(&mut startup, file) {
                    self.split.startup_overflow();
                }
            }
        }
        self.declared(program.known(), &args);
        self.set_by_builtin(program.known(), &args);
        self.foreign_export(program.known(), &args);
        // `GLOBIGNORE=x bash -c '…'`: the shell it starts has the option.
        let mut cursor = node.walk();
        let prefixed = node
            .children(&mut cursor)
            .filter(|child| child.kind() == "variable_assignment")
            .any(|assignment| self.sets_hiding(assignment));
        // In front of a call to a function the line defines, it is set while
        // the body runs.
        if prefixed
            && program
                .known()
                .is_some_and(|name| self.split.defines_function(name))
        {
            self.split.hide_functions();
        }
        let outer = self.split.scope_hidden(prefixed);
        // `NODE_OPTIONS=… node -e …`: node reads the value as its options.
        // The same for `PYTHONPATH=… python3 -c …` and `ZIPOPT=… zip`.
        let options = self.split.node_options.len();
        let paths = self.split.python_path.len();
        let zip = self.split.zip_env.clone();
        let terraform = self.split.argument_variables.len();
        let mut cursor = node.walk();
        let assignments: Vec<Node<'_>> = node
            .children(&mut cursor)
            .filter(|child| child.kind() == "variable_assignment")
            .collect();
        // In front of a call to a function the line defines (now or further
        // on), a variable is set while its body runs, which may hold inline
        // code: a variable the line sets, whatever its name.
        if !assignments.is_empty() {
            let words: Vec<&str> = program
                .known()
                .into_iter()
                .chain(args.iter().filter_map(Arg::known))
                .take(32)
                .collect();
            self.split.note_prefixed(&words);
        }
        // Inline code is not read whole by a program given an environment.
        let environed = assignments.len();
        self.split.environment += environed;
        // In front of git itself, a value written `$PWD` is expanded by the
        // shell that starts it; a function of the name may be run instead.
        let before_git = !assignments.is_empty()
            && program.known().is_some_and(|name| {
                (name == "git" || name.starts_with("git-")) && !self.split.defines_function(name)
            });
        for assignment in &assignments {
            self.value_spot(*assignment);
            self.node_options(*assignment, true, before_git);
        }
        // What a script this command runs in this shell (`eval`) sets stays
        // set past the assignments in front of the command.
        let boundary = self.split.variables_mark();
        let before = self.split.qualify(qualified);
        // On Windows, Git Bash and MSYS2 hand a word that is `//` and a
        // name to a Windows program with one `/` off (`cmd //c` is `cmd /c`),
        // read as the switch it is for every program, in the words a brace
        // list makes as in the line as written.
        // A word written with one `/` is kept, for a Windows program to be
        // read both as the option it is to Cygwin and as the path Git Bash
        // hands it (see [`crate::gitbash`]).
        let on_windows = self.split.on_windows();
        let mut slashed: Vec<String> = Vec::new();
        let mut msys = |args: &mut [Arg]| {
            for arg in args.iter() {
                if let Some(text) = arg.known().filter(|text| crate::gitbash::slashed(text)) {
                    slashed.push(text.to_string());
                }
            }
            if on_windows {
                for arg in args {
                    if let Some(switch) = arg.known().and_then(msys_switch) {
                        *arg = Arg::Known(switch);
                    } else if let Some(path) = arg.known().and_then(msys_drive) {
                        *arg = Arg::Known(path);
                    }
                }
            }
        };
        msys(&mut args);
        // The command read with the words the shell makes of its brace lists
        // in place of them, kept apart from the command as written.
        let mut looks = vec![false; args.len()];
        for at in &lookalikes {
            if let Some(look) = looks.get_mut(*at) {
                *look = true;
            }
        }
        let spelled_args = (!alts.is_empty() || lost_alts.iter().any(Option::is_some))
            .then(|| spelled_arguments(&args, &words, &looks, before_lost, &alts, &lost_alts))
            .map(|(mut spelled, spots, looks)| {
                msys(&mut spelled);
                (spelled, spots, looks)
            });
        self.split.slashed.extend(slashed);
        let plain_time = quoted_time(&program, unit::text(&name, self.source));
        let mut unit = Unit::new(Shell::Posix, program, args, stage);
        unit.lookalikes = looks;
        unit.plain_time = plain_time;
        if self.split.placing.is_some() {
            // The arguments the grammar left out of the tree (a `-`) have
            // no word of their own.
            words.resize(unit.args.len(), None);
            unit.words = crate::located::Worded::new(program_word, words);
        }
        unit.stdin = stdin;
        unit.startup = startup;
        let spelled = spelled_args
            .filter(|(spelled, _, _)| *spelled != unit.args)
            .map(|(spelled, mut spots, looks)| {
                let mut other = unit.clone();
                other.args = spelled;
                other.lookalikes = looks;
                if self.split.placing.is_some() {
                    spots.resize(other.args.len(), None);
                    other.words = crate::located::Worded::new(program_word, spots);
                }
                other
            });
        let valued = self.split.valued_units(&unit);
        // Kept out of `add_readings` when there are none: its frame is not
        // added to the deepest walk of a nested line.
        if readings.is_empty() {
            self.add_written(unit);
            self.add_spelled(spelled);
        } else {
            self.add_readings(unit, readings, spelled);
        }
        for copy in valued {
            self.add_valued(copy);
        }
        self.split.environment -= environed;
        self.split.restore_qualified(before);
        self.split.carry_since(&boundary);
        self.split.node_options.truncate(options);
        self.split.python_path.truncate(paths);
        self.split.zip_env = zip;
        self.split.truncate_argument_variables(terraform);
        self.split.restore_carried();
        self.split.unscope_hidden(outer);
        // In front of a special builtin the assignment outlives the command
        // in a POSIX shell, as one more value the variable may hold.
        if outlives {
            self.split.failing += 1;
            for assignment in &assignments {
                self.node_options(*assignment, false, false);
            }
            self.split.failing -= 1;
        }
    }

    /// Add `unit`, and, when zsh reads some of its words another way with
    /// `extendedglob` on (`readings`), the unit with those words as a second
    /// reading, and a third when a word reads as two patterns: a line run by
    /// bash, where `setopt` fails, reads them as written, so each is judged. A `cd` is not read twice, since the
    /// second would start where the first went: its words are only known
    /// when it runs.
    fn add_readings(
        &mut self,
        mut unit: Unit,
        readings: Vec<(usize, Vec<Arg>)>,
        spelled: Option<Unit>,
    ) {
        let moves = std::iter::once(&unit.program)
            .chain(&unit.args)
            .filter_map(Arg::known)
            .any(|word| {
                matches!(
                    unit::key(word, Shell::Posix).as_str(),
                    "cd" | "chdir" | "pushd" | "popd"
                )
            });
        if moves {
            for (at, _) in readings {
                if let Some(arg) = unit.args.get_mut(at) {
                    *arg = Arg::Unknown(arg.text().to_string());
                }
            }
            self.add_written(unit);
            self.add_spelled(spelled);
            return;
        }
        // One unit with the first reading of each word, and one more with the
        // second where a word has two (`x#.git`).
        let mut others = vec![unit.clone()];
        for (at, reading) in readings {
            for (one, arg) in reading.into_iter().enumerate() {
                if one == others.len() {
                    others.push(others[0].clone());
                }
                if let Some(slot) = others.get_mut(one).and_then(|other| other.args.get_mut(at)) {
                    *slot = arg;
                }
            }
        }
        let before = std::mem::replace(&mut self.split.spelled_reading, false);
        launch::add_either(self.split, unit, others, self.depth);
        self.split.spelled_reading = before;
        self.add_spelled(spelled);
    }

    /// Add `unit`, a command as the line writes it: not a reading of the
    /// words a brace list makes, whatever it is added inside.
    fn add_written(&mut self, unit: Unit) {
        let before = std::mem::replace(&mut self.split.spelled_reading, false);
        launch::add(self.split, unit, self.depth);
        self.split.spelled_reading = before;
    }

    /// Add `unit`, a command read with the values of its variables (see
    /// [`Split::valued_units`]): read as a reading with the words of its brace
    /// lists is, and what it would change twice is left out.
    fn add_valued(&mut self, unit: Unit) {
        let spelled = std::mem::replace(&mut self.split.spelled_reading, true);
        let valued = std::mem::replace(&mut self.split.valued_reading, true);
        launch::add(self.split, unit, self.depth);
        self.split.spelled_reading = spelled;
        self.split.valued_reading = valued;
    }

    /// Add `unit`, a command read with the words its brace lists make, if
    /// there is one: a program that changes how the shell reads the rest of
    /// the line is not read so (see [`launch::keeps_its_words`]).
    fn add_spelled(&mut self, unit: Option<Unit>) {
        let Some(unit) = unit else {
            return;
        };
        let before = std::mem::replace(&mut self.split.spelled_reading, true);
        launch::add(self.split, unit, self.depth);
        self.split.spelled_reading = before;
    }

    /// What the word at `node` reads as when zsh reads it with
    /// `extendedglob` on and that differs from the word as written (see
    /// [`extended::reading`]): a plain pattern, two that take its names
    /// between them, or a place only known when it runs. `None` while the
    /// option is off, and for a word with nothing the option changes.
    pub(super) fn zsh_reading(&self, node: Node<'_>) -> Option<Vec<Arg>> {
        if !self.split.extended_glob() {
            return None;
        }
        let mut chars = Vec::new();
        let mut unknown_value = false;
        self.word_chars(node, &mut chars, &mut unknown_value)?;
        let reading = extended::reading(&chars)?;
        let unknown = || vec![Arg::Unknown(unit::text(&node, self.source).to_string())];
        if unknown_value {
            return Some(unknown());
        }
        let known = |text: &String| !(text.starts_with('~') && self.split.reassigned("HOME"));
        Some(match reading {
            Reading::Pattern(text) if known(&text) => vec![Arg::Known(text)],
            Reading::Either(hidden, rest) if known(&hidden) && known(&rest) => {
                vec![Arg::Known(hidden), Arg::Known(rest)]
            }
            _ => unknown(),
        })
    }

    /// A command and what it holds. What its substitutions run is handed to
    /// it, and a redirect in front of it (`< f cat`) feeds it. The shell
    /// expands its words and redirects before it runs: when it moves the line
    /// (`cd "$(cat ../x)"`), what they run starts where it does.
    pub(super) fn command_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A redirect before the name (`< f export X=y`) may fail, and then
        // the shell does not run the command (see [`Self::redirects_may_fail`]).
        let fails = self.redirects_may_fail(node);
        self.split.failing += usize::from(fails);
        self.command_read(node, stage, level);
        self.split.failing -= usize::from(fails);
    }

    /// [`Self::command_node`]'s reading of the command.
    fn command_read(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let first = self.split.units.len();
        let repeats = self.split.repeats_open();
        self.enter_command(node);
        self.command(node, stage);
        // `repeat 3` alone: the statement after it is its body. A `do` the
        // walk read as the list of one runs what comes after it only here.
        let alone = std::mem::take(&mut self.split.repeat_alone);
        self.split.repeat_do = false;
        let own = first..self.split.units.len();
        self.split.enter_start(&own, plain(node));
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "variable_assignment" {
                self.children(child, None, level + 1);
            } else if child.kind() == "file_redirect" {
                self.walk_redirect(child, None, level, own.clone());
            } else {
                self.walk(child, None, level + 1);
            }
        }
        self.split.leave_start();
        self.split
            .nest(own.clone(), own.end..self.split.units.len());
        self.last_command = own.clone();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if let Some((target, input)) = self.file_redirect(child) {
                let file = self.file_word(child);
                let written = self.written(child, node);
                self.split
                    .redirect_on(own.clone(), target, input, file, written);
            } else if let Some(text) = self.fed_text(child) {
                self.split.feed(own.clone(), text);
            }
            if self.opens_no_file(child) {
                let written = self.written(child, node);
                self.split.opens_text(own.clone(), written);
            }
            if let Some(text) = self.fed_literal(child) {
                self.split.text_fed(own.clone(), text);
            }
        }
        self.split.end_repeats(repeats, self.chain);
        self.awaiting |= alone;
        self.split.leave_command();
    }

    /// Begin reading the command at `node`, for the ranges of the line's
    /// findings: a command with redirects is its statement, the redirects
    /// and the words after them included. Kept out of the frame of
    /// [`Self::command_node`], which the walk recurses through.
    #[inline(never)]
    pub(super) fn enter_command(&mut self, node: Node<'_>) {
        if self.split.placing.is_some() {
            let range = self
                .redirected
                .as_ref()
                .filter(|redirected| redirected.body == node.id())
                .map_or_else(|| node.byte_range(), |redirected| redirected.range.clone());
            self.split.enter_command(range);
        }
    }

    /// `name=value`: what runs in the value is what the variable holds.
    pub(super) fn assigned(&mut self, node: Node<'_>, level: usize) {
        let first = self.split.units.len();
        self.children(node, None, level);
        if let Some(name) = node.child_by_field_name("name") {
            let name = unit::text(&name, self.source);
            let name = name.split('[').next().unwrap_or(name);
            let value = node
                .child_by_field_name("value")
                .map(|value| unit::text(&value, self.source))
                .unwrap_or_default();
            self.split
                .assign(name, first..self.split.units.len(), value);
        }
    }

    /// `export -p` and `declare -x` print the environment: they are programs
    /// the line runs like any other.
    pub(super) fn declaration(&mut self, node: Node<'_>, stage: Option<Stage>) {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return;
        };
        let mut cursor = node.walk();
        let args = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                "variable_assignment" => Arg::Unknown(unit::text(&child, self.source).to_string()),
                _ => self.arg(child),
            })
            .collect();
        let program = Arg::Known(unit::text(&keyword, self.source).to_string());
        self.split
            .push(Unit::new(Shell::Posix, program, args, stage));
    }

    /// `$(<file)` prints the file, as `cat file` does.
    #[inline(never)]
    pub(super) fn substituted(&mut self, node: Node<'_>) {
        if node.kind() != "command_substitution" {
            return;
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if let Some((target, true)) = self.file_redirect(child) {
                let cat = Arg::Known("cat".to_string());
                let file = child
                    .child_by_field_name("destination")
                    .and_then(|destination| self.spot(destination.byte_range(), &target, true));
                // Placed at the substitution, with the word of its file.
                self.split.enter_command(node.byte_range());
                let mut unit = Unit::new(Shell::Posix, cat, vec![target], None);
                if self.split.placing.is_some() {
                    unit.words = crate::located::Worded::new(None, vec![file]);
                }
                self.split.push(unit);
                self.split.leave_command();
            }
        }
    }

    /// Whether `substitution`, a process substitution, runs a program that
    /// downloads (`<(curl -s https://x)`, also as a stage of a pipeline or
    /// in a list: `<(curl -s https://x | gunzip)`). Only its own commands
    /// are read, a few levels down, so each node is read a bounded number of
    /// times however the line nests.
    pub(super) fn downloads(&self, substitution: Node<'_>) -> bool {
        let mut pending = vec![(substitution, 0)];
        while let Some((node, level)) = pending.pop() {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    "command" => {
                        let downloader = child
                            .child_by_field_name("name")
                            .and_then(|name| self.arg(name).known().map(str::to_string))
                            .is_some_and(|name| {
                                crate::detect::DOWNLOADERS
                                    .contains(&unit::key(&name, Shell::Posix).as_str())
                            });
                        if downloader {
                            return true;
                        }
                    }
                    "pipeline" | "list" | "redirected_statement" if level < 4 => {
                        pending.push((child, level + 1));
                    }
                    _ => {}
                }
            }
        }
        false
    }
}
