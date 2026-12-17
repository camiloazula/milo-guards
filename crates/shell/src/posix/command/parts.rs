//! Reading a command's nodes into the parts of its unit.
//!
//! The parts are its program, its arguments, its input, and the assignments in
//! front of it. Each step here takes off or adds words, or notes what the
//! assignments set.

use std::rc::Rc;

use tree_sitter::Node;

use super::{Called, PREFIXED_WORDS};
use crate::launch;
use crate::posix::assignments::bare_word;
use crate::posix::exports::Assigned;
use crate::posix::grammar_cuts::{cut_before, cut_chain, names_by_pattern};
use crate::posix::lists::dashes_before_heredoc;
use crate::posix::node_kinds;
use crate::posix::Walker;
use crate::shell_startup::{self, Startup};
use crate::unit::{self, Arg};
use crate::words::dotglob;
use crate::words::source_text;
use crate::Rule;

/// The nodes of `command` that are its arguments.
pub(super) fn argument_nodes(command: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = command.walk();
    command
        .children_by_field_name("argument", &mut cursor)
        .collect()
}

/// The assignments in front of `command`.
pub(super) fn variable_assignments(command: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = command.walk();
    command
        .children(&mut cursor)
        .filter(|child| child.kind() == node_kinds::VARIABLE_ASSIGNMENT)
        .collect()
}

/// Whether `program` with `args` sets `GLOBIGNORE` through a command, not
/// through an assignment the walk reads.
///
/// Examples: `read GLOBIGNORE`, `printf -v GLOBIGNORE`, `printf -vGLOBIGNORE`,
/// `let GLOBIGNORE=1`.
fn sets_globignore(program: &Arg, args: &[Arg]) -> bool {
    let names = |at: usize| args.get(at).and_then(Arg::known) == Some(dotglob::GLOBIGNORE);
    match program.known() {
        Some("read" | "mapfile" | "readarray") => (0..args.len()).any(names),
        Some("printf") => {
            args.iter().any(|arg| {
                arg.known().and_then(|word| word.strip_prefix("-v")) == Some(dotglob::GLOBIGNORE)
            }) || args
                .iter()
                .enumerate()
                .any(|(at, arg)| arg.known() == Some("-v") && names(at + 1))
        }
        Some("let") => args
            .iter()
            .any(|arg| dotglob::assigns_hiding(arg) || dotglob::arithmetic_hides(arg)),
        _ => false,
    }
}

impl Walker<'_> {
    /// The program of the command at `node`, and where its name is.
    ///
    /// `name` is the command's first word. `nodes` are its arguments. The words
    /// the grammar cut at a `$` are taken off them.
    pub(super) fn called_program<'t>(
        &mut self,
        node: Node<'_>,
        name: Node<'t>,
        nodes: &mut Vec<Node<'t>>,
    ) -> Called<'t> {
        // A word the grammar cut at a `$` is read whole: the nodes after the
        // name that are its rest are no arguments. When the name is itself the
        // rest of a prefix assignment's value or of a redirect's file, the
        // program is the first argument after it.
        let mut name = name;
        let mut named_nothing = false;
        nodes.drain(..cut_chain(name, self.source).joined.min(nodes.len()));
        if cut_before(node, name, self.source) {
            self.skip_assignments_after_cut(nodes);
            if nodes.is_empty() {
                named_nothing = true;
            } else {
                name = nodes.remove(0);
                let joined = cut_chain(name, self.source).joined;
                nodes.drain(..joined.min(nodes.len()));
            }
        }
        // `./* -rf /`: the shell expands an unquoted wildcard in the
        // program's name, and the first name it matches is the program.
        let mut range = name.byte_range();
        let program = if named_nothing {
            // The words the grammar took for more files of a redirect after
            // the cut word are the program and its arguments (see [`Lost`]).
            self.lost_program(node, &mut range).unwrap_or_else(|| {
                // A prefix assignment or a redirect and no command after it.
                Arg::Known(":".to_string())
            })
        } else if names_by_pattern(name, self.source) {
            Arg::Unknown(unit::text(&name, self.source).to_string())
        } else {
            self.arg(name)
        };
        Called {
            name,
            program,
            range,
        }
    }

    /// Take off `nodes` the assignments that follow a word the grammar cut.
    ///
    /// The walk does not read them as assignments, so it notes the line as
    /// unknown.
    fn skip_assignments_after_cut(&mut self, nodes: &mut Vec<Node<'_>>) {
        let mut skipped = 0;
        while let Some(first) = nodes.get(skipped).copied().filter(|first| {
            launch::is_assignment(unit::text(first, self.source))
                && first.kind() != node_kinds::COMMAND_NAME
        }) {
            self.split.problem(
                Rule::Unknown,
                "sets a variable after a word the guard reads whole",
                Some(unit::text(&first, self.source)),
            );
            let joined = cut_chain(first, self.source).joined;
            skipped = (skipped + 1 + joined).min(nodes.len());
        }
        nodes.drain(..skipped);
    }

    /// Take off `nodes` the words that are redirects, not arguments. Note the
    /// downloads among the words left.
    pub(super) fn drop_redirect_words(&mut self, node: Node<'_>, nodes: &mut Vec<Node<'_>>) {
        // The grammar reads the `0` of `cmd 0< f` as an argument and the `<`
        // as a redirect of its own: the `0` is the redirect's descriptor.
        if nodes
            .last()
            .is_some_and(|last| self.descriptor_of_redirect(node, *last))
        {
            nodes.pop();
        }
        self.drop_descriptors(node, nodes);
        // `bash <(curl -s https://x)`: a process substitution whose commands
        // download, run as a script, is a download.
        for arg in nodes.iter() {
            if arg.kind() == node_kinds::PROCESS_SUBSTITUTION && self.downloads(*arg) {
                self.split
                    .output
                    .downloads
                    .insert(unit::text(arg, self.source).to_string());
            }
        }
    }

    /// Whether the command named `name`, with `nodes` for arguments, ends a
    /// group and runs nothing.
    ///
    /// There are two such ends. One is the `}` that closes a group a `coproc`
    /// opened. The other is the `done` that closes the list of a `repeat N do`.
    pub(super) fn ends_group(&mut self, name: Node<'_>, nodes: &[Node<'_>]) -> bool {
        if self.split.zsh_repeat.open_groups > 0
            && nodes.is_empty()
            && bare_word(name, self.source, "}")
        {
            self.split.zsh_repeat.open_groups -= 1;
            return true;
        }
        if self.split.zsh_repeat.open_dos > 0
            && nodes.is_empty()
            && bare_word(name, self.source, "done")
        {
            self.split.zsh_repeat.close_do();
            return true;
        }
        false
    }

    /// The text a here-document or here-string feeds the command at `node`.
    ///
    /// It also adds to `args` the `-` words the grammar leaves out of the tree
    /// before a here-document.
    pub(super) fn heredoc_input(&self, node: Node<'_>, args: &mut Vec<Arg>) -> Option<Arg> {
        // The grammar leaves a `-` that is the last word before a
        // here-document out of the tree. So `cat a - <<EOF` has the argument
        // `a` only. It is an argument all the same.
        let lost = dashes_before_heredoc(source_text::slice(self.source, node.end_byte()..));
        args.extend(std::iter::repeat_n(Arg::Known("-".to_string()), lost));
        // A here-document or here-string is the program's input. tree-sitter
        // drops a lone `-` before the redirect (`python3 - <<'PY'`), which
        // names that input. So it is put back when the lines above did not.
        let (input, from) = self.input(node)?;
        let gap = source_text::slice(self.source, node.start_byte()..from);
        if lost == 0
            && gap.split_whitespace().any(|word| word == "-")
            && !args.iter().any(|arg| arg.known() == Some("-"))
        {
            args.push(Arg::Known("-".to_string()));
        }
        Some(input)
    }

    /// Note what `program` with `args` writes to the environment of the
    /// shells the line starts later.
    pub(super) fn note_environment_writes(&mut self, program: &Arg, args: &[Arg]) {
        if sets_globignore(program, args) {
            self.split.options.hide();
        }
        if program
            .known()
            .is_some_and(|name| shell_startup::read_into(name, args))
        {
            self.split.problem(
                Rule::Unknown,
                "sets a variable the shell runs later to a value only known when it runs",
                Some(program.text()),
            );
        }
    }

    /// The files a shell started by the command runs first:
    /// `BASH_ENV=f bash -c '…'` and the like.
    ///
    /// When the command is a special builtin (`outlives`), the assignment stays
    /// set. Then the files are the whole line's, not the command's.
    pub(super) fn startup_files(
        &mut self,
        assignments: &[Node<'_>],
        outlives: bool,
    ) -> Rc<Vec<Startup>> {
        let mut files = Rc::default();
        for assignment in assignments {
            if let Some(file) = self.startup(*assignment) {
                if outlives {
                    self.split.add_startup(file);
                } else if !shell_startup::push(&mut files, file) {
                    self.split.startup_overflow();
                }
            }
        }
        files
    }

    /// Note what the `assignments` in front of `program` set for the command.
    /// `args` are the command's arguments.
    pub(super) fn enter_assignments(
        &mut self,
        assignments: &[Node<'_>],
        program: &Arg,
        args: &[Arg],
    ) {
        if assignments.is_empty() {
            return;
        }
        // `NODE_OPTIONS=… node -e …`: node reads the value as its options.
        // The same for `PYTHONPATH=… python3 -c …` and `ZIPOPT=… zip`.
        //
        // In front of a call to a function the line defines, now or further
        // on, a variable is set while its body runs. The body may hold
        // inline code. So it is a variable the line sets, whatever its name.
        let words: Vec<&str> = program
            .known()
            .into_iter()
            .chain(args.iter().filter_map(Arg::known))
            .take(PREFIXED_WORDS)
            .collect();
        self.split.note_prefixed(&words);
        // In front of git itself, a value written `$PWD` is expanded by the
        // shell that starts it; a function of the name may be run instead.
        let before_git = program.known().is_some_and(|name| {
            (name == "git" || name.starts_with("git-"))
                && !self.split.definitions.defines_function(name)
        });
        let assigned = if before_git {
            Assigned::InFrontOfGit
        } else {
            Assigned::InFront
        };
        for assignment in assignments {
            self.value_spot(*assignment);
            self.node_options(*assignment, assigned);
        }
    }

    /// Add the values of `assignments` that outlive a special builtin in a
    /// POSIX shell.
    ///
    /// Each is one more value the variable may hold for the rest of the line.
    pub(super) fn add_outliving_values(&mut self, assignments: &[Node<'_>]) {
        self.with_failing(1, |walker| {
            for assignment in assignments {
                walker.node_options(*assignment, Assigned::Alone);
            }
        });
    }
}
