//! Holds [`Arg`], one value the code hands to a call, as the reader knows it.

/// One value the code hands to a call, as far as the reader knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    /// Its value is in the text: `'target'`, `'~/x'`.
    Known(String),
    /// A dynamic value, such as a name nothing sets or a call's result.
    ///
    /// It holds its source text.
    Unknown(String),
    /// A path that starts as the code says and ends in something dynamic.
    ///
    /// It is somewhere in a folder (`'/home/me/.ssh/id_' + name` is a file in
    /// `/home/me/.ssh/`). It is not a value, but the folder is known, and a
    /// caller judges a read of the path by it.
    Below {
        /// The folder, as the code spells it, with its closing `/`.
        folder: String,
        /// The value as written.
        source: String,
    },
}

impl Arg {
    /// Returns the value, when the code gives it whole.
    #[must_use]
    pub fn known(&self) -> Option<&str> {
        match self {
            Self::Known(text) => Some(text),
            Self::Unknown(_) | Self::Below { .. } => None,
        }
    }

    /// Returns the value, or the source text of a dynamic one.
    #[must_use]
    pub fn text(&self) -> &str {
        match self {
            Self::Known(text) | Self::Unknown(text) | Self::Below { source: text, .. } => text,
        }
    }
}
