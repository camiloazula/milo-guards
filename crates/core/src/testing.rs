//! What a guard's tests share.
//!
//! It holds sample directories, and a table check that names every row that
//! came out wrong at once.
//!
//! Available with the `__testing` feature, as a dev-dependency:
//!
//! ```toml
//! [dev-dependencies]
//! milo-guards-core = { workspace = true, features = ["__testing"] }
//! ```

use std::collections::HashSet;

use crate::{Assessment, Flavour, Paths, Place, Resolver, RuleName, Spelling};

/// The counted work one resolver may spend walking paths through drive
/// mounts and links.
pub const MOST_WORK: usize = crate::resolve::MOST_WORK;

/// The most links a path is followed through.
///
/// It is what Windows follows, the most of any system.
pub const MOST_HOPS: usize = crate::resolve::MOST_HOPS;

/// The longest link target read, in bytes.
pub const MOST_TARGET: usize = crate::resolve::MOST_TARGET;

/// The most links held.
pub const MOST_LINKS: usize = crate::resolve::MOST_LINKS;

/// The most parts of the links' names and targets held.
pub const MOST_PARTS: usize = crate::resolve::MOST_PARTS;

/// The bytes of a part that count as one part more.
pub const PART_BYTES: usize = crate::resolve::PART_BYTES;

/// The counted work the build of the tree of links may spend.
pub const MOST_BUILD: usize = crate::resolve::MOST_BUILD;

/// The most parts of one pattern read as `.` and `..` too.
pub const MOST_CLIMBING: usize = crate::resolve::MOST_CLIMBING;

/// The most rounds the places of links named below links are worked out in.
pub const MOST_ROUNDS: usize = crate::resolve::MOST_ROUNDS;

/// The work of placing one path through the named links and drive mounts.
///
/// It is given as counts that are the same on every machine, for a test that
/// holds it to a bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkWork {
    /// The counted work `place` spent of the resolver's budget.
    ///
    /// It counts each part a walk read, and each name a pattern was matched
    /// against.
    pub work: usize,
    /// How many places `place` read the path as, the most serious of which
    /// it answers.
    pub readings: usize,
    /// Whether the resolver read the tree of links kept with them.
    ///
    /// Otherwise it built one for the call.
    pub kept: bool,
}

/// Returns the work of placing `path`, spelled for `flavour`, on `paths`.
#[must_use]
pub fn link_work(paths: &Paths, path: &str, flavour: Flavour) -> LinkWork {
    Resolver::link_work(paths, Spelling::Plain(path), flavour)
}

/// Returns the work each of `spellings` spends, and the words each picks.
///
/// They are asked in turn of one resolver, as `Resolver::picks_secret`: which
/// secret a pattern picks.
#[must_use]
pub fn picks_work_of_each(
    paths: &Paths,
    spellings: &[&str],
    flavour: Flavour,
) -> (Vec<usize>, Vec<Option<std::borrow::Cow<'static, str>>>) {
    Resolver::picks_work_of_each(paths, spellings, flavour)
}

/// Returns the work each of `spellings` spends, and the place of each.
///
/// They are placed in turn by one resolver, as in one judged call. The budget
/// is shared, so past it a path is dynamic.
#[must_use]
pub fn work_of_each(
    paths: &Paths,
    spellings: &[&str],
    flavour: Flavour,
) -> (Vec<usize>, Vec<Place>) {
    Resolver::work_of_each(paths, spellings, flavour)
}

/// Returns the counted work and the place of `path` on a fresh resolver for
/// `paths`.
///
/// The path is spelled for `flavour`.
///
/// The work counts each part a walk through a drive mount read, and each
/// name a pattern was matched against. It is the same on every machine, for
/// a test that holds it to a bound.
#[must_use]
pub fn mount_work(paths: &Paths, path: &str, flavour: Flavour) -> MountWork {
    Resolver::mount_work(paths, Spelling::Plain(path), flavour)
}

/// The work of placing one path through the drive mounts, and its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountWork {
    /// The counted work `place` spent of a fresh resolver's budget.
    pub work: usize,
    /// The place `place` answered.
    pub place: Place,
}

/// Returns a POSIX machine: the workspace in the home directory.
#[must_use]
pub fn posix() -> Paths {
    Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"])
}

/// Returns a macOS machine: home under `/Users`.
#[must_use]
pub fn macos() -> Paths {
    Paths::new("/Users/me/dev/repo", "/Users/me", ["/Users/me/dev/repo"])
}

/// Returns a Windows machine.
#[must_use]
pub fn windows() -> Paths {
    Paths::new(
        r"C:\Users\me\dev\repo",
        r"C:\Users\me",
        [r"C:\Users\me\dev\repo"],
    )
}

/// Checks that a guard's `RuleName` keeps its promises.
///
/// Every rule is listed once in `ALL`. Every wire name is unique and
/// `snake_case`. `from_name` gives each rule back by its name, and nothing
/// for any other.
///
/// The names themselves are pinned by each guard's own test, which names
/// each one.
///
/// # Panics
///
/// When a promise is broken, naming the rule.
pub fn check_rule_names<R: RuleName>() {
    let mut names = HashSet::new();
    let mut rules = HashSet::new();
    assert!(!R::ALL.is_empty(), "ALL lists no rule");
    for rule in R::ALL {
        let name = rule.name();
        assert!(rules.insert(*rule), "{rule:?} is listed twice in ALL");
        assert!(names.insert(name), "{name} is the name of two rules");
        assert!(
            !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "{name} is not snake_case"
        );
        assert_eq!(R::from_name(name), Some(*rule), "{name}");
    }
    assert_eq!(R::from_name(""), None);
    assert_eq!(R::from_name("no_such_rule"), None);
    assert_eq!(R::from_name("DELETE"), None);
}

/// Checks that a rule type's `ALL` lists every variant, each once.
///
/// Name every variant. The `match` inside has no fallback arm. So a variant
/// left out of the list fails to compile, and a variant left out of `ALL`
/// fails the test. The variants must be fieldless.
///
/// ```
/// use milo_guards_core::{check_all_lists_every_variant, RuleName};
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
/// check_all_lists_every_variant!(Rule; Delete, WipeDisk);
/// ```
///
/// # Panics
///
/// When `ALL` lacks a variant or lists one twice.
#[macro_export]
macro_rules! check_all_lists_every_variant {
    ($rule:ident; $($variant:ident),+ $(,)?) => {{
        let named = [$($rule::$variant),+];
        for variant in named {
            // No fallback arm: a variant not named above fails to compile.
            match variant {
                $($rule::$variant => {})+
            }
            assert!(
                <$rule as $crate::RuleName>::ALL.contains(&variant),
                "{variant:?} is missing from ALL"
            );
        }
        assert_eq!(
            <$rule as $crate::RuleName>::ALL.len(),
            named.len(),
            "ALL and the named variants differ in length"
        );
    }};
}

/// Returns the rules `input` breaks under `judge`, in order.
pub fn rules<R: RuleName>(input: &str, judge: impl Fn(&str) -> Assessment<R>) -> Vec<R> {
    judge(input)
        .findings()
        .iter()
        .map(|finding| finding.rule)
        .collect()
}

/// Checks the `safe` and `risky` inputs under `judge`.
///
/// Every `safe` input is safe, and every `risky` input breaks its rule. The
/// rows that do not are named together.
///
/// # Panics
///
/// When any row is wrong, listing all of them.
pub fn check<R: RuleName>(
    safe: &[&str],
    risky: &[(&str, R)],
    judge: impl Fn(&str) -> Assessment<R>,
) {
    let mut wrong = Vec::new();
    for input in safe {
        let assessment = judge(input);
        if !assessment.is_safe() {
            wrong.push(format!(
                "expected safe: {input}\n    got {:?}",
                assessment.findings()
            ));
        }
    }
    for (input, rule) in risky {
        let assessment = judge(input);
        if !assessment.findings().iter().any(|f| f.rule == *rule) {
            wrong.push(format!(
                "expected {rule:?}: {input}\n    got {:?}",
                assessment.findings()
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} rows wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Finding;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    enum Toy {
        Bad,
        Worse,
    }

    impl RuleName for Toy {
        const ALL: &'static [Self] = &[Self::Bad, Self::Worse];

        fn name(self) -> &'static str {
            match self {
                Self::Bad => "bad",
                Self::Worse => "worse",
            }
        }
    }

    /// A toy whose list names a rule twice.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct Twice;

    impl RuleName for Twice {
        const ALL: &'static [Self] = &[Self, Self];

        fn name(self) -> &'static str {
            "twice"
        }
    }

    #[test]
    fn a_guard_that_keeps_the_promises_passes_the_names_check() {
        check_rule_names::<Toy>();
        assert_eq!(Toy::from_name("worse"), Some(Toy::Worse));
        assert_eq!(Toy::from_name("good"), None);
    }

    #[test]
    fn a_list_with_every_variant_passes_the_variants_check() {
        crate::check_all_lists_every_variant!(Toy; Bad, Worse);
    }

    #[test]
    #[should_panic(expected = "is missing from ALL")]
    fn a_variant_missing_from_all_fails_the_variants_check() {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        enum Short {
            One,
            Two,
        }
        impl RuleName for Short {
            const ALL: &'static [Self] = &[Self::One];
            fn name(self) -> &'static str {
                "short"
            }
        }
        crate::check_all_lists_every_variant!(Short; One, Two);
    }

    #[test]
    #[should_panic(expected = "is listed twice in ALL")]
    fn a_rule_listed_twice_fails_the_names_check() {
        check_rule_names::<Twice>();
    }

    /// Returns a guard that calls `bad` and `worse` risky, and nothing else.
    fn judge(input: &str) -> Assessment<Toy> {
        [("bad", Toy::Bad), ("worse", Toy::Worse)]
            .into_iter()
            .filter(|(word, _)| input.contains(word))
            .map(|(word, rule)| Finding {
                rule,
                reason: format!("says {word}"),
                target: None,
                instead: None,
            })
            .collect()
    }

    #[test]
    fn a_table_that_holds_passes() {
        check(
            &["fine", ""],
            &[("bad", Toy::Bad), ("bad worse", Toy::Worse)],
            judge,
        );
        assert_eq!(rules("worse bad", judge), [Toy::Bad, Toy::Worse]);
        assert!(rules("fine", judge).is_empty());
    }

    #[test]
    #[should_panic(expected = "3 rows wrong")]
    fn every_wrong_row_is_named_at_once() {
        check(&["bad"], &[("fine", Toy::Bad), ("bad", Toy::Worse)], judge);
    }

    #[test]
    fn rule_names_are_the_wire_names() {
        assert_eq!(Toy::Bad.name(), "bad");
        assert_eq!(Toy::Worse.name(), "worse");
    }

    #[test]
    fn the_sample_machines_are_absolute() {
        assert!(posix().cwd.starts_with("/home"));
        assert!(macos().cwd.starts_with("/Users"));
        assert!(windows().home.to_string_lossy().starts_with("C:"));
    }
}
