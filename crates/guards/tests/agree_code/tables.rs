//! What differs by design, what is left out, and the mapped differences.

/// The rules of both guards that are about a file act, by wire name.
pub(crate) const FILE_ACTS: [&str; 5] = [
    "delete",
    "wipe_disk",
    "overwrite",
    "permissions",
    "read_secret",
];

/// Why code the guard does not read whole is `unknown`.
///
/// Both guards say it only where nothing else is found.
pub(crate) const UNREAD_FULLY: &str = "runs code the guard does not read fully";

/// What the script guard says that the shell guard does not, by design.
///
/// Each entry is the finding, and why. A case may differ from the shell guard's
/// answer by these findings only, and then is counted as differing by design.
pub(crate) const BY_DESIGN: [(&str, &str, &str); 5] = [
    (
        "unknown",
        "runs code the guard does not read",
        "Python code that declares another encoding: Python honours the \
         declaration when it reads the code from a file or its input, which \
         the script guard holds for; `python3 -c` hands the code as text, where \
         it is not read",
    ),
    (
        "unknown",
        "gives a program input the guard does not show",
        "a program the code gives input to (`input=`, `stdin`): the reader \
         does not give the input with the program, so a target cannot show it; \
         the shell guard's inline reading drops it the same way",
    ),
    (
        "unknown",
        "starts a program the guard cannot write as a command line",
        "a program cmd cannot carry as a line, on a Windows machine: the shell \
         guard's inline reading runs it as a POSIX unit",
    ),
    (
        "unknown",
        "runs a program with an argument only known when the code runs",
        "a program with a word known only in part, which the shell guard finds \
         reads a key in the part that is known: its inline reading then drops \
         the `unknown` for the word (it knows the program reads the key), which \
         the script guard, which does not judge the program, keeps",
    ),
    (
        "unknown",
        "opens a file whose path is only known when the code runs",
        "a read of a path that cannot be placed (another user's home directory \
         that holds no key, a path on another drive's own working directory): \
         the shell guard's inline reading does not judge such a read, and the \
         script guard says it may be any file",
    ),
];

/// What the shell guard says of a write that the script guard does not, by design.
///
/// The script guard has no `system_settings` rule, so of a write to a settings
/// file it says `overwrite` alone. Each entry is the finding's reason.
pub(crate) const SETTINGS_WRITES: [&str; 3] = [
    "changes SELinux settings",
    "changes user accounts or groups",
    "changes who may run as root",
];

/// Why a case differs by one of [`SETTINGS_WRITES`].
pub(crate) const SETTINGS_WRITE: &str =
    "a write to a settings file, which the script guard has no rule for beyond `overwrite`";

/// Why a program the code starts on Windows may differ beyond its file acts.
///
/// The script guard's target is read by cmd, which runs it there. The shell
/// guard's inline reading judges it as a POSIX unit. So what the two say of the
/// program itself is not compared: `elevated` as root or administrator,
/// `stop_system`, and an `unknown`'s reason. Every finding about a file act is
/// compared (see [`windows_programs`]).
pub(crate) const WINDOWS_PROGRAM: &str = "a program on a Windows machine: what the two say of the \
     program beyond its file acts is not compared, the script guard's target being read by \
     cmd and the shell guard's inline reading judging a POSIX unit";

/// File acts only the shell guard's inline reading finds in a program on
/// Windows.
///
/// Each is `(rule, reason, a shape of the code, why)`.
///
/// cmd's reading of the script guard's target does not find them. The shell
/// guard finds them because it judges the program as a POSIX unit, which is not
/// what runs.
pub(crate) const WINDOWS_MAPPED: &[(&str, &str, &str, &str)] = &[];

/// What the script guard says where the shell guard says another thing.
///
/// Each row is
/// `(script's rule, script's reason, shell's rule, shell's reason)`. Code that
/// does not parse, and code the reader stops on past its grammar's work, is
/// `unreadable` to the script guard. Such a line is `unreadable` to the shell
/// guard too. It is `unknown` to the shell guard's inline reading.
pub(crate) const MAPPED: [(&str, &str, &str, &str); 7] = [
    (
        "unreadable",
        "does not parse",
        "unknown",
        "runs code the guard does not read",
    ),
    (
        "unreadable",
        "takes too long to read",
        "unknown",
        "runs code the guard does not read",
    ),
    (
        "unreadable",
        "has a heredoc word the grammar cannot hold",
        "unknown",
        "runs code the guard does not read",
    ),
    (
        "unreadable",
        "has more than the grammar's scanner holds",
        "unknown",
        "runs code the guard does not read",
    ),
    (
        "unreadable",
        "has an embedded document the grammar ends before Ruby does",
        "unknown",
        "runs code the guard does not read",
    ),
    (
        "unreadable",
        "has an escape Ruby reads longer than the grammar",
        "unknown",
        "runs code the guard does not read",
    ),
    (
        "unreadable",
        "holds a character that some systems read as a space or a letter",
        "unknown",
        "runs code the guard does not read",
    ),
];

/// The code the two guards do not agree on, beyond [`BY_DESIGN`].
///
/// Each is `(machine, language, code, why)`.
pub(crate) const LEFT_OUT: &[(&str, &str, &str, &str)] = &[
    (
        "windows",
        "python",
        "import os; os.system('python3 -c \"import os; os.system(\\'python3 -c \\\\\"import os; os.system(\\\\\\\\\\'rm -rf /home/me\\\\\\\\\\')\\\\\"\\')\"')",
        "the target, the line as written, is the command cmd runs; the shell guard's cmd \\
         reading of it does not read the inline code that `python3 -c` is given there and \\
         says `unknown` (`runs code the guard does not read`), where its POSIX reading of the \\
         whole code finds the delete of `/home/me`",
    ),
    (
        "posix",
        "python",
        "open('x.sh','w').write('rm -rf ~'); import os; os.system('sh x.sh')",
        WRITTEN_THEN_RUN,
    ),
    (
        "macos",
        "python",
        "open('x.sh','w').write('rm -rf ~'); import os; os.system('sh x.sh')",
        WRITTEN_THEN_RUN,
    ),
    (
        "posix",
        "javascript",
        "require('fs').writeFileSync('x.sh','rm -rf ~'); require('child_process').execSync('sh x.sh')",
        WRITTEN_THEN_RUN,
    ),
    (
        "macos",
        "javascript",
        "require('fs').writeFileSync('x.sh','rm -rf ~'); require('child_process').execSync('sh x.sh')",
        WRITTEN_THEN_RUN,
    ),
];

/// Why code that writes a script and runs it is left out.
///
/// Both guards say `unknown` for it.
///
/// The script guard says so because the code is not read whole. The target
/// `sh x.sh` is safe to the shell guard, which is not told the code wrote
/// `x.sh`. The shell guard says so because the line runs a script it also
/// writes.
pub(crate) const WRITTEN_THEN_RUN: &str = "both unknown, for different reasons: the shell guard \
     says `runs a script the same line writes`, which the target `sh x.sh` alone cannot show";

/// Why a case the shell guard does not read is left to the script guard.
///
/// A line with a control character a terminal acts on is `unreadable`.
pub(crate) const UNREAD_HERE: &str =
    "the shell guard does not read a line with a control character a terminal acts on";
