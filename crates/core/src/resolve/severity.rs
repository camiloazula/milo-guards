//! How serious a place is, for choosing among the readings of a pattern.

use crate::{Place, Sensitivity};

/// How serious a place is to touch, for choosing among the readings of a
/// pattern: the agent's own, beyond it, a system folder, the home directory
/// or what holds the workspace, history or a startup file, a caller's own
/// path, a key.
pub(super) fn severity(place: Place) -> u8 {
    match place {
        Place::Inside | Place::Temp { .. } | Place::Null | Place::Session(_) => 0,
        Place::Outside | Place::Unknown | Place::Registry => 1,
        Place::Top(_) => 2,
        Place::Workspace { .. } | Place::Home { .. } => 3,
        Place::Protected(_) => 5,
        Place::Sensitive(_, Sensitivity::Secret) | Place::Disk => 6,
        _ => 4,
    }
}
