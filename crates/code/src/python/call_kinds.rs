//! What a call to a qualified name does, and the modules and names behind it.
//!
//! The modules and names tell which call it is.

use crate::file_ops::FileOp;

/// What a call to a qualified name does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PythonCallKind {
    /// A call that acts on a path or two, and does nothing else with them.
    File(FileOp),
    /// The destination (second argument) is written.
    Copy,
    /// The first argument is written, made or truncated.
    Write,
    Chmod,
    /// `shutil.copymode` and `shutil.copystat`: set the second argument's
    /// permissions.
    ///
    /// Called as `(src, dst)`, they set the permission bits of `dst`, as
    /// `chmod` does.
    CopyMode,
    /// `fileinput.input(files, inplace)` and `fileinput.FileInput(…)`: with
    /// `inplace` on, each file is rewritten, as `sed -i` does.
    FileInput,
    /// `os.kill(pid, sig)` and `os.killpg(pgid, sig)`.
    Kill,
    /// A change to a dynamic directory, by `os.fchdir(fd)`.
    Fchdir,
    /// `open(path, mode)` and the calls that open a file the same way.
    Open,
    /// `os.open(path, flags)`.
    OsOpen,
    /// `shutil.make_archive(base_name, format, root_dir, base_dir)`.
    ///
    /// The archive is written. What it packs (`root_dir` and `base_dir` joined)
    /// is read, all the way down.
    Archive,
    /// `linecache.getline(filename, …)`, `getlines(filename)`: the first
    /// argument is a file read.
    ReadFile,
    /// A read of `netrc.netrc(file)`: the file, or `~/.netrc` when none is given.
    NetRc,
    /// Runs a command line.
    Script,
    /// Runs a program from an argument list or a command line.
    Subprocess,
    /// Runs a program from its arguments.
    Exec,
    /// Starts a program or loads code the reader cannot follow.
    Unread,
    /// `eval` and `exec`.
    Eval,
    /// A library call that runs the code it is given as a string
    /// (`timeit.timeit`, `cProfile.run`).
    ///
    /// A literal is read as Python. A callable is walked where it is written.
    /// Anything else is dynamic code.
    Code,
    /// `__import__` and `importlib.import_module`.
    Import,
    Getattr,
}

/// The modules whose names a dotted name can be started again from.
///
/// A module that imported another holds it as an attribute (`shutil.os`).
/// `posix` and `nt` are what `os` is. `builtins` holds the builtins.
pub(super) const MODULES: [&str; 21] = [
    "sys",
    "os",
    "shutil",
    "subprocess",
    "pathlib",
    "builtins",
    "pty",
    "sqlite3",
    "tarfile",
    "zipfile",
    "codecs",
    "gzip",
    "bz2",
    "lzma",
    "asyncio",
    "importlib",
    "runpy",
    "ctypes",
    "io",
    "posix",
    "nt",
];

/// Returns the module a name stands for when a module holds it.
///
/// These are `os`, and `_os` as `tempfile` and others import it.
pub(super) fn module_named(name: &str) -> Option<&'static str> {
    let bare = name.strip_prefix('_').unwrap_or(name);
    MODULES.iter().find(|module| **module == bare).copied()
}

/// Returns `name` with the module that really holds the call first.
///
/// So `shutil.os.remove` is `os.remove`, `posix.remove` is `os.remove`, and
/// `builtins.exec` is `exec`.
pub(super) fn rebase(name: &str) -> String {
    let parts: Vec<&str> = name.split('.').collect();
    let start = parts
        .iter()
        .rposition(|part| module_named(part).is_some())
        .unwrap_or(0);
    let mut parts = parts[start..].to_vec();
    if let Some(module) = parts.first().and_then(|part| module_named(part)) {
        parts[0] = module;
    }
    let rest = parts.join(".");
    if let Some(call) = rest
        .strip_prefix("posix.")
        .or_else(|| rest.strip_prefix("nt."))
    {
        format!("os.{call}")
    } else if let Some(call) = rest.strip_prefix("builtins.") {
        call.to_string()
    } else {
        rest
    }
}

/// Returns `object.attribute` with the module that really holds the call first.
///
/// It is for an `object` that already has that form (`rebase` of it). The
/// answer is the same as `rebase` of the two together, without splitting the
/// whole name again.
pub(super) fn extend(object: &str, attribute: &str) -> String {
    if let Some(module) = module_named(attribute) {
        return module.to_string();
    }
    match object {
        "posix" | "nt" => format!("os.{attribute}"),
        "builtins" => attribute.to_string(),
        _ => format!("{object}.{attribute}"),
    }
}

#[allow(clippy::too_many_lines, reason = "a table of call names, one arm each")]
pub(super) fn kind(name: &str) -> Option<PythonCallKind> {
    Some(match name {
        "os.remove"
        | "os.unlink"
        | "os.rmdir"
        | "os.removedirs"
        | "shutil.rmtree"
        | "send2trash.send2trash"
        | "distutils.dir_util.remove_tree" => PythonCallKind::File(FileOp::Remove),
        "shutil.copy"
        | "shutil.copy2"
        | "shutil.copyfile"
        | "shutil.copytree"
        | "shutil.unpack_archive"
        | "distutils.dir_util.copy_tree"
        | "distutils.file_util.copy_file"
        | "urllib.request.urlretrieve"
        | "wget.download" => PythonCallKind::Copy,
        "shutil.move"
        | "os.rename"
        | "os.replace"
        | "os.renames"
        | "distutils.file_util.move_file" => PythonCallKind::File(FileOp::Move),
        "os.symlink" | "os.link" => PythonCallKind::File(FileOp::Link),
        "os.truncate"
        | "os.mkdir"
        | "os.makedirs"
        | "os.mkfifo"
        | "sqlite3.connect" => PythonCallKind::Write,
        "shutil.make_archive" => PythonCallKind::Archive,
        "linecache.getline" | "linecache.getlines" => PythonCallKind::ReadFile,
        "netrc.netrc" => PythonCallKind::NetRc,
        "os.chmod" | "os.lchmod" => PythonCallKind::Chmod,
        "shutil.copymode" | "shutil.copystat" => PythonCallKind::CopyMode,
        "fileinput.input" | "fileinput.FileInput" => PythonCallKind::FileInput,
        "os.kill" | "os.killpg" => PythonCallKind::Kill,
        "os.chown" | "os.lchown" | "shutil.chown" => PythonCallKind::File(FileOp::Chown),
        "os.chdir" | "contextlib.chdir" => PythonCallKind::File(FileOp::Chdir),
        "os.fchdir" => PythonCallKind::Fchdir,
        "open" | "builtins.open" | "io.open" | "io.FileIO" | "codecs.open" | "gzip.open"
        | "bz2.open" | "lzma.open" | "tarfile.open" | "zipfile.ZipFile" => PythonCallKind::Open,
        "os.open" => PythonCallKind::OsOpen,
        "os.system"
        | "os.popen"
        | "subprocess.getoutput"
        | "subprocess.getstatusoutput"
        | "asyncio.create_subprocess_shell"
        // `asyncio.subprocess` is read as `subprocess` (the last module in a
        // name holds the call), which is where these two really are.
        | "subprocess.create_subprocess_shell"
        | "commands.getoutput"
        | "commands.getstatusoutput"
        | "pexpect.run"
        | "pexpect.spawn" => PythonCallKind::Script,
        "subprocess.run"
        | "subprocess.call"
        | "subprocess.check_call"
        | "subprocess.check_output"
        | "subprocess.Popen" => PythonCallKind::Subprocess,
        "asyncio.create_subprocess_exec" | "subprocess.create_subprocess_exec" => PythonCallKind::Exec,
        "pty.spawn"
        | "sys.modules"
        // Read commands, and run what they say, from the input.
        | "breakpoint"
        | "sys.breakpointhook"
        | "compile"
        | "globals"
        | "locals"
        | "vars"
        | "importlib.reload"
        | "__builtins__"
        | "code.interact"
        | "code.InteractiveInterpreter"
        | "code.InteractiveConsole"
        | "cProfile.Profile"
        | "profile.Profile"
        | "pickle.loads"
        | "pickle.load"
        | "pickle.Unpickler"
        | "marshal.loads"
        | "marshal.load"
        | "pkgutil.resolve_name"
        | "importlib.util.module_from_spec"
        | "imp.load_source"
        | "imp.load_module"
        | "imp.load_compiled"
        | "imp.load_dynamic" => PythonCallKind::Unread,
        "timeit.timeit" | "timeit.repeat" | "timeit.Timer" | "cProfile.run" | "cProfile.runctx"
        | "profile.run" | "profile.runctx" => PythonCallKind::Code,
        "eval" | "exec" => PythonCallKind::Eval,
        "__import__" | "importlib.import_module" | "importlib.__import__" => PythonCallKind::Import,
        "getattr" => PythonCallKind::Getattr,
        name if name.starts_with("os.exec")
            || name.starts_with("os.spawn")
            || name.starts_with("os.posix_spawn")
            || name.starts_with("runpy.")
            // Every `pdb` call starts the debugger (`run`, `runeval`,
            // `runcall`, `main`, `Pdb`), which reads commands, and runs what
            // they say, from the input.
            || name.starts_with("pdb.")
            || name.starts_with("ctypes.")
            // The system's store of secrets, which is no file the reader
            // names: what a call asks it for is a read of a key.
            || name.starts_with("keyring.")
            || name.starts_with("keyrings.") =>
        {
            PythonCallKind::Unread
        }
        _ => return None,
    })
}

/// The `pathlib` classes, which `Path(…)` is read as when `Path` is not
/// imported.
pub(super) const PATHS: [&str; 4] = ["Path", "PurePath", "PosixPath", "PurePosixPath"];
