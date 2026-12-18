//! The names of automatic variables, of cmdlets that set variables, and of
//! stores.
//!
//! The stores are those the cmdlets write to.

/// The variables PowerShell sets itself, or that hold the session's state.
///
/// What the line assigns to them may not be what they hold when used.
pub(super) const AUTOMATIC: [&str; 44] = [
    "_",
    "$",
    "?",
    "^",
    "args",
    "consolefilename",
    "enabledexperimentalfeatures",
    "error",
    "event",
    "eventargs",
    "eventsubscriber",
    "executioncontext",
    "false",
    "foreach",
    "home",
    "host",
    "input",
    "iscoreclr",
    "islinux",
    "ismacos",
    "iswindows",
    "lastexitcode",
    "matches",
    "myinvocation",
    "nestedpromptlevel",
    "null",
    "pid",
    "profile",
    "psboundparameters",
    "pscmdlet",
    "pscommandpath",
    "psculture",
    "psdebugcontext",
    "psdefaultparametervalues",
    "pshome",
    "psitem",
    "psscriptroot",
    "pssenderinfo",
    "psuiculture",
    "psversiontable",
    "pwd",
    "sender",
    "shellid",
    "this",
];

/// The commands that may set a variable the walk cannot see.
///
/// They set a variable by its name, or run text as code that may set one,
/// or give a command another name (`Set-Alias x Set-Variable`). On a line
/// with one, no variable is read.
pub(super) const SETTERS: [&str; 20] = [
    "set-variable",
    "set",
    "sv",
    "new-variable",
    "nv",
    "clear-variable",
    "clv",
    "remove-variable",
    "rv",
    "get-variable",
    "gv",
    "invoke-expression",
    "set-alias",
    "new-alias",
    "import-alias",
    "remove-alias",
    "new-psdrive",
    // `Tee-Object -Variable sb`, `tee -var sb`.
    "tee-object",
    // `-BindingVariable sb`.
    "import-localizeddata",
    // Changes a list it is given in place.
    "update-list",
];

/// The cmdlets that change an item or its content, on any drive.
///
/// On the `Variable:` drive they set a variable (`Set-Item Variable:sb $x`,
/// `Rename-Item Variable:x sb`). One whose path is not written out, or is piped
/// to it, may name that drive.
pub(super) const ITEM_SETTERS: [&str; 7] = [
    "set-item",
    "new-item",
    "rename-item",
    "copy-item",
    "move-item",
    "set-content",
    "add-content",
];

/// The members that may set a variable the walk cannot see.
///
/// - Members that set a variable by its name or reach the variables of a
///   scope: `$ExecutionContext.SessionState.PSVariable.Set('sb', $x)`,
///   `(Get-PSCallStack)[0].GetFrameVariables()` and
///   `$Host.Runspace.SessionStateProxy.SetVariable('sb', $x)`.
/// - Members that set the value of what holds one:
///   `(Get-Variable sb).set_Value($x)`, and by reflection `SetValue`.
///
/// On a line that names one, no variable is read. The same holds for a line
/// that sets a member named `Value`.
pub(super) const VARIABLE_MEMBERS: [&str; 5] = [
    "psvariable",
    "getframevariables",
    "setvariable",
    "set_value",
    "setvalue",
];

/// The members that lead to the session's state from wherever they are reached.
///
/// They are `$ExecutionContext.InvokeCommand`, `$PSCmdlet.SessionState` and
/// `$Host.Runspace.SessionStateProxy`. The state is its hooks, variables and
/// commands.
pub(super) const SESSION_MEMBERS: [&str; 3] =
    ["invokecommand", "sessionstate", "sessionstateproxy"];

/// The common parameters that store a command's output or errors in a variable.
///
/// They name the variable (`-OutVariable sb`). Their aliases are listed too.
pub(super) const STORES: [&str; 5] = [
    "outvariable",
    "errorvariable",
    "warningvariable",
    "informationvariable",
    "pipelinevariable",
];
pub(super) const STORE_ALIASES: [&str; 5] = ["ov", "ev", "wv", "iv", "pv"];

/// How deep a value is read for text and blocks.
///
/// An example is a table in a table in a list. A deeper one is dynamic.
pub(super) const MAX_DEPTH: usize = 16;

/// How many entries a written-out table may have for a splat of it to bind.
///
/// See [`table`]. A splat that binds parameters holds a handful. A line that
/// splats a big table many times must not bind each entry each time.
pub(super) const MAX_SPLATTED: usize = 16;
