//! What the guard knows of the programs a line runs, kept apart from the rules.
//!
//! Both stages read it. The split stage (`posix/`, `powershell/`, `cmd/`,
//! `launch/`, `unit/`) uses it to tell what a program starts, runs or
//! writes. The rules of `detect/` use it to judge what the program does. No
//! file here names `detect`. One file or folder holds one family of
//! programs.

pub(crate) mod archives;
pub(crate) mod builtins;
pub(crate) mod cloud_copies;
pub(crate) mod downloaders;
pub(crate) mod editors;
pub(crate) mod gnu_long_options;
pub(crate) mod item_cmdlets;
pub(crate) mod sed_script;
pub(crate) mod written_files;
pub(crate) mod zip_env_options;
