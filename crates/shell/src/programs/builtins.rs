//! The shell builtins that start no program.

/// Builtins that start no program: they print, test, move or set a variable.
///
/// So a `BASH_ENV` file is not run for them. One set in front of a special
/// builtin stays set for the rest of the line (see `shell_startup::SPECIAL`).
pub(crate) const STARTS_NOTHING: [&str; 21] = [
    "echo", "printf", "true", "false", ":", "cd", "export", "unset", "set", "pwd", "test", "[",
    "read", "declare", "typeset", "local", "readonly", "shift", "exit", "return", "wait",
];
