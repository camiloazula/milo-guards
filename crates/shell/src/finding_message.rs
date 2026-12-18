//! What a finding says: its reason, and what to do instead.
//!
//! The advice is given where there is a real way out. A rule states both in one
//! place, so the advice sits beside the reason it answers.

#[cfg(feature = "inline")]
use milo_guards_core::reasons::{DOWNLOAD_FIRST, RUNS_DOWNLOADED};

use crate::{Finding, Rule};
/// What a finding says.
///
/// It says the reason, in a few words a permission prompt can show. Where
/// there is a real way out, it also tells what to do instead, in the same
/// voice: one short sentence, no trailing period. A plain `&str` or `String`
/// is a reason with no advice; [`Message::instead`] adds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Message {
    pub(crate) reason: String,
    pub(crate) instead: Option<String>,
}

impl Message {
    /// Returns a message that gives `reason`, with `instead` as what to do
    /// instead.
    pub(crate) fn instead(reason: impl Into<String>, instead: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            instead: Some(instead.into()),
        }
    }

    /// Returns what a downloaded script run straight away says, with its way out.
    ///
    /// Examples are `curl … | sh`, `bash <(curl …)` and `iwr … | iex`. Every
    /// `RunDownloaded` finding of a shell line says it, so it is said here.
    pub(crate) fn run_downloaded() -> Self {
        Self::instead(
            "runs a downloaded script",
            "download the script to a file and read it first",
        )
    }

    /// Returns what inline code that runs code it downloads says, with its way out.
    #[cfg(feature = "inline")]
    pub(crate) fn downloaded_code() -> Self {
        Self::instead(RUNS_DOWNLOADED, DOWNLOAD_FIRST)
    }

    /// Returns the finding of `rule` that says this, about `target`.
    pub(crate) fn finding(self, rule: Rule, target: Option<String>) -> Finding {
        Finding {
            rule,
            reason: self.reason,
            target,
            instead: self.instead,
        }
    }
}

impl From<&str> for Message {
    fn from(reason: &str) -> Self {
        Self {
            reason: reason.to_string(),
            instead: None,
        }
    }
}

impl From<String> for Message {
    fn from(reason: String) -> Self {
        Self {
            reason,
            instead: None,
        }
    }
}
