//! The long lines that both a test of the answer and a test of the time build.
//!
//! The time tests are in `tests/timing/`. Both are made here so that both read
//! the same line. The answer is checked in every build, and the time only in
//! the optimized build of `just timing`.

use milo_guards_shell::{Paths, Rule, Shell};

use super::{filled, posix, windows};

mod calls_and_names;
mod folders_and_patterns;
mod homes_finds_and_cmd;
mod lists_and_redirects;
mod wrappers;

pub use self::calls_and_names::{
    chain, collapsed_keys, doubled_names, long_program_calls, long_ruby_code, names,
    two_way_calls_then,
};
pub use self::folders_and_patterns::{
    after, distinct_folders, latex_rows, loader_trap_runs, long_pattern_copy, names_set_many_times,
    operator_run, operator_run_is_code, rspec_pattern_shapes, Shape, ESCAPED_REDIRECTS,
    FIND_EXPRESSIONS, LATEX_ROWS, OPERATOR_HOLDERS, OPERATOR_RUNS,
};
pub use self::homes_finds_and_cmd::{
    cmd_commands_read_again, cmd_nested_before_two_ways, finds_in_finds_of_heavy_arguments,
    homes_from_the_working_folder, HomeShape, CMD_CHAINS, CMD_JOINED_LINES, CMD_TWO_WAYS,
    HOME_FROM_PWD, MANY_FOLDERS, VBS_MARKERS,
};
pub use self::lists_and_redirects::{
    clients_after_a_big_group, exec_options_then_redirects, input_redirects_over_many_units,
    listing_chain, long_hidden_listings, long_item_cmdlet_lines, many_definitions_that_may_not_run,
    many_functions_that_move_the_line, nested_do_strings,
    one_function_defined_and_called_many_times, redirects_and_substitutions, repeated,
    too_much_said, RedirectsAndSubstitutions,
};
pub use self::wrappers::{
    dash_c_chain, deep_traps, dotglob_loops, long_alias, long_code, many_chdirs, nested_outputs,
    numbered, open_bracket_shapes, open_brackets, variable_chain, wide_traps, wrapper_shapes,
    CHDIR_SHAPES, EXTENDED_GLOB, OUTPUT_SHAPES, PACKAGE_RUNNERS, VARIABLE_COPIES,
};
