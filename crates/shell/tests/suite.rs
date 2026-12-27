//! The one test binary of this crate's folded tests.
//!
//! Each file of `tests/` named below is a module of it, so the crate is linked
//! once, not once per file. Add a new test file here.
//!
//! A test that must stay a binary of its own is a `[[test]]` of `Cargo.toml`
//! and is not listed here.

mod any_host;
mod archives;
mod brace_arguments;
mod cd;
mod classify_shim;
mod cmd_comments;
mod common;
mod compressors;
mod container_mounts;
mod destroy_resources;
mod destroy_resources_options;
mod devices;
mod drives;
mod drop_data;
mod drop_data_input;
mod effect;
mod explain;
mod fish;
mod git_bash_programs;
mod grammar_quoted;
mod here_documents;
mod hook_installers;
mod host_classes;
mod inline;
mod inline_cwd;
mod inline_files;
mod inline_interpreters;
mod inline_names;
mod inline_programs;
mod inline_read_whole;
mod inline_secrets;
mod launchers;
mod lexer_budget;
mod locate;
mod named_commands;
mod named_secrets;
mod names;
mod other_homes;
mod package_runners;
mod paths_links;
mod posix;
mod posix_wildcards;
mod powershell_arguments;
mod powershell_items;
mod powershell_locations;
mod powershell_redirects;
mod precommand_modifiers;
mod protected;
mod reach;
mod reach_windows;
mod read_secret;
mod redirect_on_cd;
mod redirect_on_group;
mod remote_deletes;
mod resolved_links;
mod ruby_tooling_loaders;
mod script_blocks;
mod sed_scripts;
mod send_secret;
mod shell_variables;
mod spliced_words;
mod startup;
mod stop_processes;
mod stop_processes_windows;
mod system_settings;
mod unseen_runs_reads;
mod variable_values;
mod windows;
mod windows_spellings_in_posix;
mod windows_wildcards;
mod word_parts;
mod working_folder;
mod wrapper_output;
mod write_then_run;
mod writers;
