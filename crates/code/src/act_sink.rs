//! Where the Python and JavaScript readers put the acts they find.

use crate::parse_budget::Arg;
use crate::{Act, Collapsed, Reading};

/// A reader that adds acts to a [`Reading`] and keeps collapsed paths.
///
/// It adds the acts it finds to the [`Reading`]. It keeps the paths of the
/// dynamic words in a [`Collapsed`].
pub(crate) trait ActSink {
    /// The reading the acts go to, and the paths kept as unknown.
    fn sink(&mut self) -> (&mut Reading, &mut Collapsed);

    /// Adds `act`, if there is one, to the reading.
    fn act(&mut self, act: Option<Act>) {
        self.sink().0.acts.extend(act);
    }

    /// Keeps the paths of the words a bound made dynamic (see [`Collapsed`]).
    fn keep_collapsed(&mut self, collapsed: Vec<Arg>) {
        let (reading, kept) = self.sink();
        for path in collapsed {
            kept.keep(&mut reading.acts, path);
        }
    }
}
