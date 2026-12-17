//! The options and variables of Ruby's tooling that load code the line does not
//! show.
//!
//! The tests cover:
//! - rake's `NAME=VALUE` words and `-g`;
//! - the variables that name an irb or pry file, a plugin folder or a JVM's
//!   agents;
//! - the libraries and files rspec and rubocop are given;
//! - the version managers' ways to run a command: `rvm-exec`, `rvm-shell`,
//!   `rvm in DIR do`, `chruby-exec`;
//! - a gem, a plugin or a Ruby's definition given by its path;
//! - the editors that the commands that open a file run;
//! - a variable given in a loop, a trap or a function that a command before it
//!   reads.
//!
//! The lines and their answers are in `tests/cases/ruby_tooling_loaders.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("ruby_tooling_loaders");
}
