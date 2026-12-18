//! The rule about a shell or an interpreter that runs what it reads.
//!
//! It reads from its input, and a download piped into it counts.

use milo_guards_core::reasons::UNREAD;

use super::Checker;
use crate::finding_message::Message;
use crate::unit::{InputReader, Unit};
use crate::Rule;

impl Checker<'_> {
    /// Judges a shell or an interpreter reading what to run from its input.
    ///
    /// A download piped into it is a downloaded script.
    pub(super) fn judge_runs_its_input(&mut self, unit: &Unit, reads: InputReader) {
        let downloaded = unit.stage.is_some_and(|stage| {
            self.downloaders
                .get(&stage.pipeline)
                .is_some_and(|&first| first < stage.index)
        });
        match (reads, downloaded) {
            (InputReader::Shell | InputReader::Interpreter, true) => {
                self.add_finding(Rule::RunDownloaded, Message::run_downloaded(), None);
            }
            (InputReader::Shell, false) => {
                self.add_finding(Rule::RunInput, "runs commands read from its input", None);
            }
            (InputReader::Interpreter, false) => {
                self.add_finding(Rule::Unknown, UNREAD, None);
            }
            (InputReader::Nothing, _) => {}
        }
    }
}
