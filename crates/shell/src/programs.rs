//! What the guard knows of the programs a line runs, kept apart from the rules.
//!
//! Both stages read it. The split stage (`posix/`, `powershell/`, `cmd/`,
//! `launch/`, `unit/`) uses it to tell what a program starts, runs or
//! writes. The rules of `detect/` use it to judge what the program does. It
//! is a leaf: no file here names a walk, `detect` or `effect`. The code map's
//! table of layers tells what it may name, and a test in `tools/repo-check`
//! holds it to that.
//!
//! One file or folder holds one family of programs:
//!
//! - [`archives`]: how `tar` and `zip` read their arguments, and the commands
//!   they run through a shell.
//! - [`builtins`]: the shell builtins that start no program.
//! - [`cloud_copies`]: how `rclone`, `gsutil` and `gcloud` name a place.
//! - [`downloaders`]: `curl`, `wget`, `aria2c` and the other download tools.
//! - [`editors`]: how `ex`, `vim` and their kin read their command line.
//! - [`gnu_long_options`]: GNU long options, and the starts of them GNU takes.
//! - [`item_cmdlets`]: which arguments of a PowerShell cmdlet name its items.
//! - [`option_effects`]: whether a program's options make it read or change.
//! - [`sed_script`]: what a `sed` script runs, writes and reads.
//! - [`written_files`]: the files a program names as the ones it writes.
//! - [`zip_env_options`]: the options `zip` reads from `ZIPOPT` and `ZIP`.

pub(crate) mod archives;
pub(crate) mod builtins;
pub(crate) mod cloud_copies;
pub(crate) mod downloaders;
pub(crate) mod editors;
pub(crate) mod gnu_long_options;
pub(crate) mod item_cmdlets;
pub(crate) mod option_effects;
pub(crate) mod sed_script;
pub(crate) mod written_files;
pub(crate) mod zip_env_options;
