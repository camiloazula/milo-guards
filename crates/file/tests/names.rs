//! A rule's wire name never changes once a caller uses it.
//!
//! That holds whatever the variant is called in code. Core's one test of
//! `RuleName` checks the rest: that `ALL` lists each rule once, names are
//! unique and `snake_case`, and `from_name` reads them back.

use milo_guards_core::check_all_lists_every_variant;
use milo_guards_core::testing::check_rule_names;
use milo_guards_core::RuleName;
use milo_guards_file::Rule;

/// Returns the wire name each rule must have.
///
/// The match has no fallback arm, so a rule added to the enum fails to compile
/// here until it is given its name.
fn expected(rule: Rule) -> &'static str {
    match rule {
        Rule::ReadSecret => "read_secret",
        Rule::WriteOutside => "write_outside",
        Rule::WriteSensitive => "write_sensitive",
        Rule::WriteProtected => "write_protected",
        Rule::NetworkShare => "network_share",
        Rule::Unreadable => "unreadable",
    }
}

#[test]
fn every_rule_has_its_wire_name() {
    for rule in Rule::ALL {
        assert_eq!(rule.name(), expected(rule), "{rule:?}");
        assert_eq!(RuleName::name(rule), rule.name(), "{rule:?}");
    }
}

#[test]
fn the_rules_keep_the_promises_of_rule_name() {
    check_rule_names::<Rule>();
}

#[test]
fn all_lists_every_rule() {
    check_all_lists_every_variant!(Rule; ReadSecret, WriteOutside, WriteSensitive, WriteProtected, NetworkShare, Unreadable);
}
