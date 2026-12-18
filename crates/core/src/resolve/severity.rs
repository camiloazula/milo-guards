//! How serious a place is to touch, for choosing among the readings of a
//! pattern.

use crate::{Place, Sensitivity};

/// How serious a place is to touch, from the least to the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Severity {
    /// The agent's own: the workspace's inside, a temporary file, a null
    /// device, a session's.
    Own,
    /// Beyond the agent's own, or not known.
    Beyond,
    /// A system folder.
    System,
    /// The home directory, or what holds the workspace.
    HomeOrWorkspace,
    /// A sensitive place that is no key: history or a startup file.
    Sensitive,
    /// A path the caller protects.
    Protected,
    /// A key, or the disk itself.
    Secret,
}

impl Severity {
    /// Returns how serious `place` is to touch.
    pub(super) fn of(place: &Place) -> Self {
        match place {
            Place::Inside | Place::Temp { .. } | Place::Null | Place::Session(_) => Self::Own,
            Place::Outside | Place::Unknown | Place::Registry => Self::Beyond,
            Place::Top(_) => Self::System,
            Place::Workspace { .. } | Place::Home { .. } => Self::HomeOrWorkspace,
            Place::Protected(_) => Self::Protected,
            Place::Sensitive(_, Sensitivity::Secret) | Place::Disk => Self::Secret,
            Place::Sensitive(_, Sensitivity::Startup | Sensitivity::History) => Self::Sensitive,
        }
    }
}
