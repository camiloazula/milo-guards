//! Wrappers that run another program or script.
//!
//! They are `env`, `xargs`, `rsync -e`, `tmux`, `cmd /c`, `powershell
//! -Command`, `Start-Process`, cmd's `start` and the package runners (`npx`,
//! `uvx`, `bunx`, ...).

use super::commands::{is_assignment_word, is_stdin};
use super::interpreters::{reads_input, BUN_VALUES, DENO_VALUES};
use super::npm::{call_script, npm_word, npx_start, prefix_folder, NPM_VALUES};
use super::option_readers::{after_options, after_options_by, join, WrapperWord};
use super::packages::{self, MISE_VALUES, PIXI_EXEC_VALUES};
use crate::launch::{Launch, MAX_FORKS};

mod env;
mod gems;
mod getopts;
mod locate;
mod projects;
mod runner_values;
mod runners;
mod spawners;
mod windows;

use env::npm_call_readings;
pub(in crate::launch) use env::{
    env, env_sets, env_unset, node_options, python_path, rsh, tf_cli_args_values, zip_env,
};
pub(crate) use gems::CasedValue;
use gems::{
    bundle_command, bundle_console, bundle_word, gem_file, gemfile_folder, rake_values,
    requires_bundler, variable_values, RVM_COMMANDS,
};
pub(in crate::launch) use gems::{bundle_note, bundle_opens, gem_opens, rvm_shell};
pub(crate) use gems::{gem_config_files, gem_local_files, rbenv_definition};
use getopts::ENV_OPTIONS;
pub(super) use getopts::{
    folder_option, getopt, in_folder, Getopt, GetoptWord, OptionPlaces, ShortValue, Takes,
    ValuedOption,
};
pub(crate) use locate::uv_script;
use locate::{list_values, located, npm_explore, programs, uv_run};
pub(in crate::launch) use projects::{project_folders, running, running_package};
pub(crate) use projects::{ruby_moved, MOST_MOVES};
use runner_values::{
    RunnerOptions, BUN_X_VALUES, DENO_X_VALUES, GEM_EXEC_VALUES, PIPX_VALUES, PNPM_COMMANDS,
    PNPM_RECURSIVE, PNPM_VALUES, UV_VALUES, YARN_VALUES,
};
pub(crate) use runner_values::{DELETERS, RUNNERS};
pub(crate) use runners::rvm_in;
pub(super) use runners::{listed_subcommand, runner, runner_in};
use runners::{locate, pnpm_word};
pub(in crate::launch) use spawners::{arg_file, tmux, xargs};
pub(crate) use windows::powershell_file;
pub(in crate::launch) use windows::{cmd, powershell, standard_input, start, start_process};
