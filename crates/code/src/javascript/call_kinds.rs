//! What a call to a JavaScript name does, and the modules and globals behind
//! it.
//!
//! The modules and globals tell which call it is.

use crate::file_ops::FileOp;

/// What a call to a qualified name does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JavaScriptCallKind {
    /// A call that acts on a path or two, and does nothing else with them.
    File(FileOp),
    /// The first argument is written, made or truncated.
    Write,
    /// The second argument is written.
    Copy,
    Chmod,
    /// `process.kill(pid, signal)` and `Deno.kill(pid, signal)`.
    Kill,
    /// `fs.openSync(path, flags)`.
    Open,
    /// `fs.readFileSync`, `fs.createReadStream` and `fs.ReadStream`: reads,
    /// mostly.
    ///
    /// The calls are `fs.readFileSync(path, options)`,
    /// `fs.createReadStream(path, options)` and the class `fs.ReadStream` it
    /// makes. They read, unless a `flag` opens the file for writing (`w`
    /// truncates it).
    ReadFile,
    /// `Deno.open(path, options)`.
    DenoOpen,
    /// A write by `Bun.write(path, data)`, whose path may be `Bun.file(path)`.
    BunWrite,
    /// A handle on a file, from `Bun.file(path)`.
    ///
    /// `.text()`, `.stream()` and the rest read it. It is a copy's source when
    /// handed to `Bun.write`.
    BunFile,
    /// Runs a command line.
    Script,
    /// `spawn(command, args, options)` and its kin.
    Spawn,
    /// A run of node on a module, by `child_process.fork(module, args, options)`.
    Fork,
    /// `new Deno.Command(command, { args })`.
    DenoCommand,
    /// `Bun.spawn(argv)`, `Deno.run({ cmd })`.
    Argv,
    /// A `shelljs` call such as `shell.rm('-rf', path)`, read as the shell command of its name.
    Shelljs,
    /// Code or a program the reader cannot follow.
    Unread,
    Eval,
    Require,
}

/// Returns the module `name` names, once Node's spellings are one.
///
/// The spellings are `node:fs`, `fs/promises`, and `fs-extra`, which has `fs`'s
/// calls too.
pub(super) fn module(name: &str) -> String {
    let name = name.strip_prefix("node:").unwrap_or(name);
    match name {
        "fs/promises" => "fs.promises".to_string(),
        "path/posix" => "path".to_string(),
        "bun" => "Bun".to_string(),
        _ => name.to_string(),
    }
}

/// The module a file-system call is from.
#[derive(Clone, Copy)]
enum FsModule {
    /// `fs`, or its `promises`.
    Fs,
    /// `fs-extra`, which has the calls of `fs` and more.
    Extra,
}

/// Returns what the call `name` is, when the reader knows it.
pub(super) fn kind(name: &str) -> Option<JavaScriptCallKind> {
    if let Some(kind) = whole(name) {
        return Some(kind);
    }
    // `fs`, its `promises` and `fs-extra` share the names of their calls,
    // with and without `Sync`.
    let (module, call) = match name.strip_prefix("fs-extra.") {
        Some(call) => (FsModule::Extra, call),
        None => (FsModule::Fs, name.strip_prefix("fs.")?),
    };
    let call = call.strip_prefix("promises.").unwrap_or(call);
    let call = call.strip_suffix("Sync").unwrap_or(call);
    Some(match (module, call) {
        (FsModule::Extra, "remove" | "emptyDir") => JavaScriptCallKind::File(FileOp::Remove),
        (
            FsModule::Extra,
            "outputFile" | "ensureFile" | "ensureDir" | "mkdirs" | "mkdirp" | "outputJson"
            | "writeJson" | "createFile",
        ) => JavaScriptCallKind::Write,
        (FsModule::Extra, "copy") => JavaScriptCallKind::Copy,
        (FsModule::Extra, "move") => JavaScriptCallKind::File(FileOp::Move),
        (_, "rm" | "unlink" | "rmdir") => JavaScriptCallKind::File(FileOp::Remove),
        (
            _,
            "writeFile" | "appendFile" | "createWriteStream" | "WriteStream" | "truncate" | "mkdir"
            | "mkdtemp",
        ) => JavaScriptCallKind::Write,
        (_, "copyFile" | "cp") => JavaScriptCallKind::Copy,
        (_, "rename") => JavaScriptCallKind::File(FileOp::Move),
        (_, "symlink" | "link") => JavaScriptCallKind::File(FileOp::Link),
        (_, "chmod" | "lchmod") => JavaScriptCallKind::Chmod,
        (_, "chown" | "lchown") => JavaScriptCallKind::File(FileOp::Chown),
        (_, "open") => JavaScriptCallKind::Open,
        (_, "readFile" | "createReadStream" | "ReadStream") => JavaScriptCallKind::ReadFile,
        (FsModule::Extra, "readJson" | "readJSON") => JavaScriptCallKind::ReadFile,
        _ => return None,
    })
}

/// Returns the calls known by their whole name.
#[allow(clippy::too_many_lines, reason = "a table of call names, one arm each")]
pub(super) fn whole(name: &str) -> Option<JavaScriptCallKind> {
    Some(match name {
        "rimraf" | "rimraf.sync" | "rimraf.rimraf" | "rimraf.rimrafSync" | "Deno.remove"
        | "Deno.removeSync" => JavaScriptCallKind::File(FileOp::Remove),
        "Deno.writeTextFile"
        | "Deno.writeTextFileSync"
        | "Deno.writeFile"
        | "Deno.writeFileSync"
        | "Deno.truncate"
        | "Deno.truncateSync"
        | "Deno.mkdir"
        | "Deno.mkdirSync"
        | "Deno.create"
        | "Deno.createSync" => JavaScriptCallKind::Write,
        "Deno.copyFile" | "Deno.copyFileSync" => JavaScriptCallKind::Copy,
        "Deno.rename" | "Deno.renameSync" => JavaScriptCallKind::File(FileOp::Move),
        "Deno.symlink" | "Deno.symlinkSync" | "Deno.link" | "Deno.linkSync" => JavaScriptCallKind::File(FileOp::Link),
        "Deno.chmod" | "Deno.chmodSync" => JavaScriptCallKind::Chmod,
        "Deno.chown" | "Deno.chownSync" => JavaScriptCallKind::File(FileOp::Chown),
        "Deno.chdir" | "process.chdir" => JavaScriptCallKind::File(FileOp::Chdir),
        "process.kill" | "Deno.kill" => JavaScriptCallKind::Kill,
        "Deno.open" | "Deno.openSync" => JavaScriptCallKind::DenoOpen,
        "Deno.readTextFile" | "Deno.readTextFileSync" | "Deno.readFile" | "Deno.readFileSync" => {
            JavaScriptCallKind::ReadFile
        }
        "Deno.run" | "Bun.spawn" | "Bun.spawnSync" => JavaScriptCallKind::Argv,
        "Deno.Command" => JavaScriptCallKind::DenoCommand,
        "Bun.write" => JavaScriptCallKind::BunWrite,
        "Bun.file" => JavaScriptCallKind::BunFile,
        "Bun.$"
        | "zx.$"
        | "child_process.exec"
        | "child_process.execSync"
        | "shelljs.exec"
        | "execa.execaCommand"
        | "execa.execaCommandSync"
        // The older names of the two, and `$` (also `$.sync`, its alias
        // `$.s`, and as a tagged template, which is a call with the template
        // as its argument).
        | "execa.command"
        | "execa.commandSync"
        | "execa.$"
        | "execa.$.sync"
        | "execa.$.s" => JavaScriptCallKind::Script,
        "child_process.spawn"
        | "child_process.spawnSync"
        | "child_process.execFile"
        | "child_process.execFileSync"
        | "cross-spawn"
        | "cross-spawn.default"
        | "cross-spawn.spawn"
        | "cross-spawn.sync"
        | "execa"
        | "execa.execa"
        | "execa.execaSync"
        | "execa.sync" => JavaScriptCallKind::Spawn,
        "child_process.fork" => JavaScriptCallKind::Fork,
        "shelljs.rm" | "shelljs.mv" | "shelljs.cp" | "shelljs.ln" | "shelljs.chmod"
        | "shelljs.mkdir" | "shelljs.touch" => JavaScriptCallKind::Shelljs,
        "eval" => JavaScriptCallKind::Eval,
        "Function"
        | "vm.runInThisContext"
        | "vm.runInNewContext"
        | "vm.runInContext"
        | "vm.Script"
        | "vm.compileFunction"
        | "process.binding"
        | "process.dlopen"
        | "process.mainModule"
        | "process.execve"
        | "Bun.$.cwd"
        | "zx.$.cwd"
        | "zx.cd"
        | "require.main"
        | "worker_threads.Worker"
        // Read code from the input (`repl`), or run what a string or a worker
        // is told to (`inspector`, `cluster`).
        | "repl.start"
        | "repl.REPLServer"
        | "inspector.Session"
        | "inspector.promises.Session"
        | "inspector/promises.Session"
        | "cluster.fork"
        | "cluster.setupPrimary"
        | "cluster.setupMaster"
        | "cluster.settings"
        | "Deno.dlopen"
        | "Deno.core" => JavaScriptCallKind::Unread,
        // The system's store of secrets, which is no file the reader names.
        name if name.starts_with("keytar.") => JavaScriptCallKind::Unread,
        "require" | "process.getBuiltinModule" | "import.meta.require" => JavaScriptCallKind::Require,
        // The members of `child_process` the reader does not read start a
        // program or a process (`ChildProcess`, `_forkChild`).
        name if name.starts_with("child_process.") => JavaScriptCallKind::Unread,
        // So are the members of `module` that load or run code (`_compile`,
        // `register`, `runMain`, `_load`, `require`, `createRequire`): only
        // its plain data is not.
        name if name.strip_prefix("module.").is_some_and(|member| {
            let member = member.split('.').next().unwrap_or_default();
            !MODULE_DATA.contains(&member)
        }) =>
        {
            JavaScriptCallKind::Unread
        }
        _ => return None,
    })
}

/// The members of `module` that are plain data.
pub(super) const MODULE_DATA: [&str; 6] =
    ["exports", "paths", "filename", "id", "children", "loaded"];

/// The objects a computed name looked up on cannot be followed.
pub(super) const ROOTS: [&str; 11] = [
    "module",
    "fs",
    "fs.promises",
    "child_process",
    "process",
    "Deno",
    "Bun",
    "globalThis",
    "global",
    "vm",
    "os",
];

/// The builtin classes whose members, and whose `prototype`'s, the reader
/// models.
///
/// An assignment to one changes the calls it follows for every value.
pub(super) const BUILTIN_CLASSES: [&str; 24] = [
    "String",
    "Array",
    "Object",
    "Number",
    "Boolean",
    "Symbol",
    "BigInt",
    "Function",
    "Date",
    "RegExp",
    "Map",
    "Set",
    "WeakMap",
    "WeakSet",
    "Promise",
    "JSON",
    "Math",
    "Reflect",
    "Buffer",
    "URL",
    "Error",
    "Uint8Array",
    "Intl",
    "TextDecoder",
];

/// The names of the global object, once the reader has put them back.
///
/// They are `globalThis`, `global` and `window`. A member of it is the name
/// alone (`globalThis.require` is `require`).
pub(super) const GLOBAL: &str = "globalThis";

/// `this`, which is the global object in `node -e`.
///
/// It is taken for it where a member of it is named. It is not one of
/// [`ROOTS`], so a `this[key]` of a class is not a lookup the reader cannot
/// follow.
pub(super) const THIS: &str = "this";

/// Returns what a name stands for in code that has bound nothing.
///
/// A global name stands for itself, and the global object for itself under its
/// other names.
pub(super) fn fresh(name: &str) -> String {
    if matches!(name, "global" | "window") {
        GLOBAL.to_string()
    } else {
        name.to_string()
    }
}

/// The names the global object holds itself under.
pub(super) const GLOBALS: [&str; 3] = ["globalThis", "global", "window"];

/// Returns `object.property` as one name.
///
/// A member of the global object is the name alone. The global object's own
/// names are the global object again (`global.global.require`). A `default` is
/// the object it is the default of, since the default export of a module is the
/// module (`import * as ns from 'fs'; ns.default.rmSync`).
pub(super) fn member(object: &str, property: &str) -> String {
    if object == GLOBAL || object == THIS {
        if GLOBALS.contains(&property) {
            return GLOBAL.to_string();
        }
        return property.to_string();
    }
    if property == "default" {
        return object.to_string();
    }
    format!("{object}.{property}")
}

/// The methods that only the file system, `child_process` and their kin have.
///
/// A call to one that the reader could not tell is such a call is a delete, a
/// write or a command it cannot follow.
pub(super) const DISTINCT: [&str; 29] = [
    "rmSync",
    "rmdirSync",
    "unlinkSync",
    "writeFileSync",
    "appendFileSync",
    "truncateSync",
    "mkdirSync",
    "mkdtempSync",
    "copyFileSync",
    "cpSync",
    "renameSync",
    "symlinkSync",
    "linkSync",
    "chmodSync",
    "lchmodSync",
    "chownSync",
    "lchownSync",
    "openSync",
    "createWriteStream",
    "WriteStream",
    "execSync",
    "execFileSync",
    "spawnSync",
    "execaCommandSync",
    "rimrafSync",
    "removeSync",
    "outputFileSync",
    "emptyDirSync",
    "writeJsonSync",
];

/// Whether `property` of `module` is a member the reader reads as the call it
/// is.
///
/// `module` is itself a function that starts a program (`cross-spawn`,
/// `execa`, `$` of execa). Any other member of such a function hands the
/// program on to a call the reader does not see. Those are `call`, `apply`,
/// `bind`, or a name it does not know.
pub(super) fn readable_member(module: &str, property: &str) -> bool {
    let members: &[&str] = match module {
        "cross-spawn" | "cross-spawn.default" => &["spawn", "sync", "default"],
        "execa" => &[
            "execa",
            "execaSync",
            "execaCommand",
            "execaCommandSync",
            "command",
            "commandSync",
            "sync",
            "$",
            "default",
        ],
        "execa.$" => &["sync", "s"],
        _ => return true,
    };
    members.contains(&property)
}
