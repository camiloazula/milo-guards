//! The variables the walk of a line knows about, one file to a topic.
//!
//! - `argument_variables`: the values a line gives the variables programs
//!   read, in a list the units share.
//! - `known_names`: the names programs read as arguments, settings, a path or
//!   a command line.
//! - `pwd`: values written from the folder the line is in (`$PWD`, `$(pwd)`).
//! - `ruby`: the variables Ruby, Perl, the JVM and version managers load code
//!   through, and how many of their values a line notes.
//! - `attributes`: the values of `NODE_OPTIONS`, and the attributes `declare`
//!   gives a variable.
//!
//! This file only re-exports, so the rest of the crate names each item here.

mod argument_variables;
mod attributes;
mod known_names;
mod pwd;
mod ruby;

pub(in crate::unit) use argument_variables::{unread, Carried, OVERFLOW_MAIN, OVERFLOW_OTHER};
pub(crate) use argument_variables::{ArgumentVariables, GivenValue, RubyOverflow, VariablesMark};
pub(crate) use attributes::{Attributes, NodeOptions};
pub(crate) use known_names::{
    argument_variable, holds_command_line, literal_settings_tilde, names_one_path, npm_call,
    read_as_arguments, GIT_CONFIG_COUNT, GIT_CONFIG_PARAMETERS, GIT_TEMPLATE_DIR,
    MOST_SETTINGS_VALUES, PSQL_PROGRAMS, SETTINGS_VARIABLES,
};
pub(crate) use pwd::{from_pwd, pwd_prints_the_folder, written_from_pwd};
#[cfg(test)]
pub(crate) use ruby::is_option_loader;
pub(in crate::unit) use ruby::{
    is_ruby_name, ruby_parts, writes_folder, RubyValue, MOST_GRANTED, MOST_JOINED, MOST_LOOKED_AT,
    MOST_OTHER_BYTES, MOST_OTHER_VALUES, MOST_RUBY_BYTES, MOST_RUBY_PARTS, MOST_RUBY_PARTS_IN_ALL,
    MOST_RUBY_PROJECTS, MOST_RUBY_VALUES, SCANNED_PER_VALUE,
};
pub(crate) use ruby::{
    manager_home, manager_reads, manager_sources, matters_to_ruby, names_on, ruby_loader,
    VERSION_MANAGER,
};
