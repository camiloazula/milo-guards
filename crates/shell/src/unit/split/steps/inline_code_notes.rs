//! What the walk notes of the inline code a line runs.
//!
//! That is code it cannot read, imports, the files it reads and the working
//! directory it sets.

use std::rc::Rc;

use milo_guards_core::reasons::UNREAD_FULLY;

use crate::unit::split::{Importing, InlineCodeRuns, Split};
use crate::unit::Arg;
use crate::{inline_code, Finding, Rule, Shell};

impl Split {
    /// Notes that code is given to an interpreter and not read whole.
    ///
    /// The guard does not read that code whole. The line is `unknown` unless it
    /// has a finding of its own.
    pub(crate) fn unread_code(&mut self, code: &str) {
        if self.output.unread.is_empty() {
            self.place_unread();
            self.output.unread.push(Self::unread_finding(code));
        }
    }

    /// Returns what inline code the guard does not read whole comes to.
    pub(crate) fn unread_finding(code: &str) -> Finding {
        Finding {
            rule: Rule::Unknown,
            reason: UNREAD_FULLY.to_string(),
            target: Some(inline_code::shorten(code)),
            instead: None,
        }
    }

    /// Notes inline Python read whole that imports a module.
    ///
    /// The code runs from the folder the line has moved to (see
    /// [`Output::importing`]).
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code notes an import")
    )]
    pub(crate) fn imports(&mut self, code: &str) {
        let place = self.placing.placed_here();
        self.output.importing.push(Importing {
            dir: self.locations.dir.clone(),
            runs: InlineCodeRuns {
                repeated: self.depth.repeats > 0,
                late: self.depth.bodies > 0,
            },
            finding: Self::unread_finding(code),
            place,
            shell: Shell::Posix,
            windows_only: false,
            folder: true,
        });
    }

    /// Notes inline code read whole that imports nothing, in a body that runs
    /// later.
    ///
    /// Such a body is a loop, a function or a trap. Whether the code is read
    /// whole is decided once the line is read, by what the line sets (see
    /// [`InlineCodeRuns::late`]).
    #[cfg_attr(
        not(feature = "inline"),
        allow(dead_code, reason = "only the reader of inline code notes it")
    )]
    pub(crate) fn reads_later(&mut self, code: &str) {
        if self.depth.bodies == 0 {
            return;
        }
        let place = self.placing.placed_here();
        self.output.importing.push(Importing {
            dir: self.locations.dir.clone(),
            runs: InlineCodeRuns {
                repeated: self.depth.repeats > 0,
                late: true,
            },
            finding: Self::unread_finding(code),
            place,
            shell: Shell::Posix,
            windows_only: false,
            folder: false,
        });
    }

    /// Notes a project a runner sets up from its file in `folder`.
    ///
    /// The runner runs the project's code.
    ///
    /// The `folder` is from where the line is. The line is `unknown` when that
    /// folder is not the workspace's. That is judged with the directories, as
    /// an import is (see [`Output::importing`]).
    pub(crate) fn project_file(
        &mut self,
        folder: &Arg,
        program: &str,
        shell: Shell,
        windows_only: bool,
    ) {
        let dir = self.moved_to(self.locations.dir.as_deref(), folder, shell);
        let place = self.placing.placed_here();
        self.output.importing.push(Importing {
            dir: Some(Rc::new(dir)),
            runs: InlineCodeRuns {
                repeated: false,
                late: false,
            },
            finding: Finding {
                rule: Rule::Unknown,
                reason: "runs code from a project file outside the workspace".to_string(),
                target: Some(format!("{program} {}", folder.text())),
                instead: None,
            },
            place,
            shell,
            windows_only,
            folder: true,
        });
    }

    /// Settles the values of Ruby tools' variables that hold the line's folder.
    ///
    /// This runs after the whole line is read. Such a value is dynamic if the
    /// line moves its folder anywhere. That may be before it or after it, in a
    /// loop, a function, a wrapper or a script it runs.
    pub(crate) fn settle_ruby_pwd(&mut self) {
        if self.cds.all > 0 || self.program_env.elsewhere_starts > 0 {
            if let Some(value) = self.program_env.ruby_pwd.take() {
                self.problem(
                    Rule::Unknown,
                    "sets a variable Ruby reads to a value with the working directory in it, and the line moves its folder",
                    Some(&value),
                );
            }
        }
    }
}
