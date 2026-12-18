//! What a guard answers: safe, or risky with every reason.

use std::fmt::Debug;
use std::hash::Hash;

/// A guard's rule, seen by its wire name.
///
/// It is what generic code needs of any guard's rule: the test kit, or a caller
/// that handles several guards alike.
///
/// A guard has one enum of rules, named `Rule` in its own crate, and
/// implements this trait for it. The guard owns the meaning of its rules;
/// what to do about each is the caller's policy and never a guard's.
///
/// A guard's enum also has an inherent `name`, so a caller that holds the
/// enum needs no import of this trait. The enum is exhaustive on purpose. A
/// new rule must break each caller's `match` at compile time, so the caller
/// decides what to do with it. See the guard's design page.
///
/// The trait is called `RuleName`, not `Rule`, so that it never clashes with
/// a guard's enum when both are in scope. They both are at the root of the
/// front-door crate.
pub trait RuleName: Copy + Eq + Hash + Debug + 'static {
    /// Every rule of the guard, in the order its design page lists them.
    const ALL: &'static [Self];

    /// Returns the rule's stable name on the wire (`delete`, `wipe_disk`).
    ///
    /// It never changes once a caller uses it, whatever the variant is called
    /// in code.
    fn name(self) -> &'static str;

    /// Returns the rule with this wire name, or `None` when no rule has it.
    ///
    /// It is for a caller that reads rule names from its own policy config.
    ///
    /// ```
    /// use milo_guards_core::RuleName;
    ///
    /// #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    /// enum Rule {
    ///     Delete,
    ///     WipeDisk,
    /// }
    ///
    /// impl RuleName for Rule {
    ///     const ALL: &'static [Self] = &[Self::Delete, Self::WipeDisk];
    ///
    ///     fn name(self) -> &'static str {
    ///         match self {
    ///             Self::Delete => "delete",
    ///             Self::WipeDisk => "wipe_disk",
    ///         }
    ///     }
    /// }
    ///
    /// assert_eq!(Rule::from_name("wipe_disk"), Some(Rule::WipeDisk));
    /// assert_eq!(Rule::from_name("Delete"), None);
    /// ```
    #[must_use]
    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|rule| rule.name() == name)
    }
}

/// What a guard concluded about what an agent is about to do.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[must_use = "an assessment says whether it is safe to proceed: read it"]
pub enum Assessment<R> {
    /// No rule found anything: it can be done without asking.
    Safe,
    /// At least one rule found something; every finding, in the order the
    /// input reads.
    ///
    /// As a guard builds it, the list is never empty: a guard answers
    /// [`Safe`](Assessment::Safe) when it found nothing. A caller that builds
    /// one by hand (in a test, say) with an empty list gets an assessment
    /// that is neither safe nor explained, so do not.
    Risky(Vec<Finding<R>>),
}

impl<R> Assessment<R> {
    /// Whether it can be done without asking.
    #[must_use]
    pub fn is_safe(&self) -> bool {
        matches!(self, Self::Safe)
    }

    /// Returns what made it risky; empty when it is safe.
    #[must_use]
    pub fn findings(&self) -> &[Finding<R>] {
        match self {
            Self::Safe => &[],
            Self::Risky(findings) => findings,
        }
    }
}

/// An assessment of findings: safe when there are none, otherwise risky.
///
/// It is [`Safe`](Assessment::Safe) when there are none. Otherwise it is
/// [`Risky`](Assessment::Risky) with every one, in order, none dropped or
/// merged. Collecting never builds a `Risky` with an empty list.
///
/// ```
/// use milo_guards_core::{Assessment, Finding};
///
/// let none: Assessment<&str> = Vec::new().into_iter().collect();
/// assert!(none.is_safe());
///
/// let one = Finding {
///     rule: "delete",
///     reason: "deletes your home directory".to_string(),
///     target: None,
///     instead: None,
/// };
/// let risky: Assessment<&str> = [one].into_iter().collect();
/// assert_eq!(risky.findings().len(), 1);
/// ```
impl<R> FromIterator<Finding<R>> for Assessment<R> {
    fn from_iter<I: IntoIterator<Item = Finding<R>>>(findings: I) -> Self {
        let findings: Vec<Finding<R>> = findings.into_iter().collect();
        if findings.is_empty() {
            Self::Safe
        } else {
            Self::Risky(findings)
        }
    }
}

/// One reason something is risky.
///
/// A plain struct, not `#[non_exhaustive]`: each guard builds one in its own
/// crate, and a caller may build one by hand.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Finding<R> {
    /// The rule that found it.
    pub rule: R,
    /// What it would do, in a few words a permission prompt can show.
    ///
    /// An example is `deletes your home directory`.
    pub reason: String,
    /// The part of the input it is about, as written, where there is one:
    /// `~`.
    pub target: Option<String>,
    /// What to do instead, where there is a real way out.
    ///
    /// It is in the same voice as `reason`.
    ///
    /// An example is "stash the changes first (`git stash`)" beside `throws
    /// away uncommitted changes`. It is `None` where there is no safe general
    /// advice, as for a line that runs as root.
    pub instead: Option<String>,
}
