//! One command of the POSIX walk: from its node to the units it adds.
//!
//! The entry point is [`PosixWalker::command_node`]. It reads a command node, then
//! walks the nodes inside it. [`PosixWalker::command`] reads the program, its
//! arguments and its assignments, and adds the unit they make.
//!
//! The work is split by job:
//!
//! - `parts` reads a command's nodes into [`CommandParts`].
//! - `readings` adds the unit, and the other readings of it: zsh's, the brace
//!   lists', and the one with the values of its variables.
//! - `msys_words` turns the `//c` of Git Bash and MSYS2 into `/c`.
//!
//! This file also reads `export -p` and `declare -x`, `name=value`, `$(<file)`,
//! and a process substitution that downloads.

use std::ops::Range;
use std::rc::Rc;

use tree_sitter::Node;

use super::arguments::{Arguments, LostWords};
use super::command_scope::CommandScope;
use super::lists::plain;
use super::words::quoted_time;
use super::PosixWalker;
use crate::posix::node_kinds;
use crate::shell_startup::{self, Startup};
use crate::unit::{self, Arg, RedirectFlow, Stage, StartRead, Unit, WordSpan};
use crate::Shell;

/// How many words of a command a prefix assignment looks at, from the program
/// on.
///
/// They tell whether the command calls a function the line defines.
const PREFIXED_WORDS: usize = 32;

/// The program of a command as the walk reads it.
struct Called<'t> {
    /// The node that names it.
    name: Node<'t>,
    /// The program.
    program: Arg,
    /// Where its name is in the line.
    range: Range<usize>,
}

/// What a command is made of, once its words are read.
struct CommandParts {
    program: Arg,
    /// The word of the program, when the line is read for its ranges.
    program_word: Option<usize>,
    /// Whether the name of the program reads as a time written with quotes.
    plain_time: bool,
    stage: Option<Stage>,
    arguments: Arguments,
    lost: LostWords,
    /// The text a here-document or here-string feeds the program.
    stdin: Option<Arg>,
    /// The files the assignments in front of it make a shell read at start.
    startup: Rc<Vec<Startup>>,
}

mod msys_words;
mod parts;
mod readings;

use parts::{argument_nodes, variable_assignments};

impl PosixWalker<'_> {
    /// Reads the command at `node` into the units it runs, and adds them.
    pub(super) fn command(&mut self, node: Node<'_>, stage: Option<Stage>) {
        let Some(name) = node.child_by_field_name("name") else {
            return;
        };
        // The words its brace lists are spelled out into are counted for it
        // alone: an earlier command cannot use up what it may spell.
        self.split.start_command_words();
        // `rm -rf ${GLOBIGNORE:=x}*git`: set while the words are expanded,
        // before the wildcard is.
        if self.holds_ignore_assignment(node) {
            self.split.turn_dotglob_on();
        }
        let assignments = variable_assignments(node);
        let mut nodes = argument_nodes(node);
        let called = self.called_program(node, name, &mut nodes);
        let program_word = self.spot(called.range.clone(), &called.program, WordSpan::Whole);
        self.drop_redirect_words(node, &mut nodes);
        if self.ends_group(called.name, &nodes) {
            return;
        }
        let mut arguments = self.read_arguments(nodes);
        let lost = self.add_lost_words(node, &called.program, &mut arguments);
        let stdin = self.heredoc_input(node, &mut arguments.args);
        self.note_environment_writes(&called.program, &arguments.args);
        // In front of a special builtin the assignment outlives it. It stays
        // set, and exported, for the rest of the line. This happens in POSIX
        // mode, and for an `EXIT` or `RETURN` trap that runs with it still set.
        // It is read as the line-level statement it then is.
        let outlives = called
            .program
            .known()
            .is_some_and(|name| shell_startup::SPECIAL.contains(&name));
        let startup = self.startup_files(&assignments, outlives);
        let program = called.program.known();
        self.declared(program, &arguments.args);
        self.set_by_builtin(program, &arguments.args);
        self.foreign_export(program, &arguments.args);
        let prefixed = self.prefix_turns_dotglob_on(&assignments, program);
        let mut scope = CommandScope::open(self.split, prefixed, assignments.len());
        self.enter_assignments(&assignments, &called.program, &arguments.args);
        scope.enter_words(self.split, arguments.qualified);
        let plain_time = quoted_time(&called.program, unit::text(&called.name, self.source));
        self.add_command(CommandParts {
            program: called.program,
            program_word,
            plain_time,
            stage,
            arguments,
            lost,
            stdin,
            startup,
        });
        scope.close(self.split);
        if outlives {
            self.add_outliving_values(&assignments);
        }
    }

    /// Whether the `assignments` in front of `program` set an option that hides
    /// files.
    ///
    /// An example is `GLOBIGNORE=x bash -c '…'`: the shell it starts has the
    /// option. In front of a call to a function the line defines, it is set
    /// while the body runs.
    fn prefix_turns_dotglob_on(&mut self, assignments: &[Node<'_>], program: Option<&str>) -> bool {
        let prefixed = assignments
            .iter()
            .any(|assignment| self.assignment_turns_dotglob_on(*assignment));
        if prefixed && program.is_some_and(|name| self.split.defines_function(name)) {
            self.split.turn_dotglob_on_in_functions();
        }
        prefixed
    }

    /// Reads a command node, and walks what it holds.
    ///
    /// What its substitutions run is handed to the command. A redirect in front
    /// of it (`< f cat`) feeds it. The shell expands words and redirects before
    /// the command runs. So when the command moves the line
    /// (`cd "$(cat ../x)"`), what they run starts where the command starts.
    pub(super) fn command_node(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        // A redirect before the name (`< f export X=y`) may fail, and then
        // the shell does not run the command (see [`Self::redirects_may_fail`]).
        let fails = self.redirects_may_fail(node);
        self.with_failing(usize::from(fails), |walker| {
            walker.command_read(node, stage, level);
        });
    }

    /// Reads a command for [`Self::command_node`]: adds the units, walks the
    /// children and notes the redirects.
    fn command_read(&mut self, node: Node<'_>, stage: Option<Stage>, level: usize) {
        let first = self.split.next_unit();
        let repeats = self.split.repeats_open();
        self.enter_command(node);
        self.command(node, stage);
        // `repeat 3` alone: the statement after it is its body. A `do` the
        // walk read as the list of one runs what comes after it only here.
        let alone = self.split.take_bare_count();
        self.split.expect_no_do();
        let own = first..self.split.next_unit();
        self.with_start(&own, StartRead::plain_if(plain(node)), |walker| {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() == node_kinds::VARIABLE_ASSIGNMENT {
                    walker.children(child, None, level + 1);
                } else if child.kind() == node_kinds::FILE_REDIRECT {
                    walker.walk_redirect(child, None, level, own.clone());
                } else {
                    walker.walk(child, None, level + 1);
                }
            }
        });
        self.split
            .nest(own.clone(), own.end..self.split.next_unit());
        self.last_command = own.clone();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if let Some((target, flow)) = self.file_redirect(child) {
                let file = self.file_word(child);
                let written = self.written(child, node);
                self.split
                    .redirect_on(own.clone(), target, flow, file, written);
            } else if let Some(text) = self.fed_text(child) {
                self.split.feed(own.clone(), text);
            }
            self.note_input_copy(child);
            if self.opens_no_file(child) {
                let written = self.written(child, node);
                self.split.opens_text(own.clone(), written);
            }
            if let Some(text) = self.fed_literal(child) {
                self.split.note_text_fed(own.clone(), text);
            }
        }
        self.split.end_repeats(repeats, self.chain);
        self.awaiting |= alone;
        self.split.leave_located_command();
    }

    /// Begins reading the command at `node`, for the ranges of the line's
    /// findings.
    ///
    /// A command with redirects is its whole statement, the redirects and the
    /// words after them included. This is kept out of the frame of
    /// [`Self::command_node`], which the walk recurses through.
    #[inline(never)]
    pub(super) fn enter_command(&mut self, node: Node<'_>) {
        if self.split.is_locating() {
            let range = self
                .redirected
                .as_ref()
                .filter(|redirected| redirected.body == node.id())
                .map_or_else(|| node.byte_range(), |redirected| redirected.range.clone());
            self.split.enter_located_command(range);
        }
    }

    /// Reads `name=value`: what runs in the value is what the variable holds.
    pub(super) fn assigned(&mut self, node: Node<'_>, level: usize) {
        let first = self.split.next_unit();
        self.children(node, None, level);
        if let Some(name) = node.child_by_field_name("name") {
            let name = unit::text(&name, self.source);
            let name = name.split('[').next().unwrap_or(name);
            let value = node
                .child_by_field_name("value")
                .map(|value| unit::text(&value, self.source))
                .unwrap_or_default();
            self.split
                .assign_from(name, first..self.split.next_unit(), value);
        }
    }

    /// Reads an `export` or `declare` statement as a program the line runs.
    ///
    /// `export -p` and `declare -x` print the environment, as any program may.
    pub(super) fn declaration(&mut self, node: Node<'_>, stage: Option<Stage>) {
        let Some(keyword) = node.child(0).filter(|keyword| !keyword.is_named()) else {
            return;
        };
        let mut cursor = node.walk();
        let args = node
            .named_children(&mut cursor)
            .map(|child| match child.kind() {
                node_kinds::VARIABLE_ASSIGNMENT => {
                    Arg::Unknown(unit::text(&child, self.source).to_string())
                }
                _ => self.arg(child),
            })
            .collect();
        let program = Arg::Known(unit::text(&keyword, self.source).to_string());
        self.split
            .push(Unit::new(Shell::Posix, program, args, stage));
    }

    /// Reads `$(<file)` as `cat file`: both print the file.
    #[inline(never)]
    pub(super) fn substituted(&mut self, node: Node<'_>) {
        if node.kind() != node_kinds::COMMAND_SUBSTITUTION {
            return;
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if let Some((target, RedirectFlow::Input)) = self.file_redirect(child) {
                let cat = Arg::Known("cat".to_string());
                let file = child
                    .child_by_field_name("destination")
                    .and_then(|destination| {
                        self.spot(destination.byte_range(), &target, WordSpan::Whole)
                    });
                // Placed at the substitution, with the word of its file.
                self.split.enter_located_command(node.byte_range());
                let mut unit = Unit::new(Shell::Posix, cat, vec![target], None);
                if self.split.is_locating() {
                    unit.words = crate::located::Worded::new(None, vec![file]);
                }
                self.split.push(unit);
                self.split.leave_located_command();
            }
        }
    }

    /// Whether `substitution`, a process substitution, runs a program that
    /// downloads.
    ///
    /// Examples: `<(curl -s https://x)`, and the same as a stage of a pipeline
    /// or in a list: `<(curl -s https://x | gunzip)`. Only its own commands are
    /// read, a few levels down. So each node is read a bounded number of times,
    /// however the line nests.
    pub(super) fn downloads(&self, substitution: Node<'_>) -> bool {
        let mut pending = vec![(substitution, 0)];
        while let Some((node, level)) = pending.pop() {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                match child.kind() {
                    node_kinds::COMMAND => {
                        let downloader = child
                            .child_by_field_name("name")
                            .and_then(|name| self.arg(name).known().map(str::to_string))
                            .is_some_and(|name| {
                                crate::programs::downloaders::DOWNLOADERS
                                    .contains(&unit::key(&name, Shell::Posix).as_str())
                            });
                        if downloader {
                            return true;
                        }
                    }
                    node_kinds::PIPELINE | node_kinds::LIST | node_kinds::REDIRECTED_STATEMENT
                        if level < 4 =>
                    {
                        pending.push((child, level + 1));
                    }
                    _ => {}
                }
            }
        }
        false
    }
}
