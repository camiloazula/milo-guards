//! How a cmdlet's parameters are read.
//!
//! This covers the switches and the parameters that take a value. It also
//! covers the tables that bind each cmdlet's names and positions, and the
//! arguments they bind.

use tree_sitter::Node;

use super::blocks;
use super::words::attach_colon;
use super::PowerShellWalker;
use crate::powershell::node_kinds;
use crate::unit::{self, Arg};

/// Switch parameters (they take no value) that the rules meet.
const SWITCHES: [&str; 17] = [
    "recurse",
    "force",
    "whatif",
    "confirm",
    "verbose",
    "debug",
    "passthru",
    "nonewline",
    "append",
    "noclobber",
    "wait",
    "container",
    "nonewwindow",
    "asjob",
    "usebasicparsing",
    "noprofile",
    "nologo",
];

/// Parameters that take a value, which a prefix also names.
pub(super) const VALUES: [&str; 46] = [
    "path",
    "literalpath",
    "destination",
    "destinationpath",
    "filepath",
    "argumentlist",
    "verb",
    "value",
    "filter",
    "include",
    "exclude",
    "encoding",
    "name",
    "id",
    "command",
    "scriptblock",
    "executionpolicy",
    "scope",
    "computername",
    "credential",
    "uri",
    "outfile",
    "workingdirectory",
    "itemtype",
    "stream",
    "width",
    // The common parameters and their aliases: a value is never an operand.
    "erroraction",
    "ea",
    "warningaction",
    "wa",
    "informationaction",
    "infa",
    "errorvariable",
    "ev",
    "warningvariable",
    "wv",
    "informationvariable",
    "iv",
    "outvariable",
    "ov",
    "outbuffer",
    "ob",
    "pipelinevariable",
    "pv",
    "progressaction",
    "proga",
];

/// The value parameters of a listing (`Get-ChildItem`, `Get-Item`) alone.
const LISTING_VALUES: [&str; 2] = ["attributes", "depth"];

/// The value parameters of the `-ItemProperty` cmdlets alone.
const PROPERTY_VALUES: [&str; 3] = ["type", "propertytype", "newname"];

/// A cmdlet's arguments read as PowerShell reads them.
#[derive(Debug, Default)]
pub(crate) struct Params<'a> {
    /// Each parameter given (lower case, without `-`), with its value.
    pub(crate) named: Vec<(String, Option<&'a Arg>)>,
    /// The arguments no parameter takes.
    ///
    /// A `--` ends the parameters: it is not one of them, and every argument
    /// after it is one.
    pub(crate) positional: Vec<&'a Arg>,
    /// Whether a `--` ended the parameters.
    pub(crate) ended: bool,
    /// Whether [`Params::cmdlet`] was given a name that is no parameter of the
    /// cmdlet.
    ///
    /// Such a name takes no value. The argument after it may be that
    /// parameter's value, or the next positional.
    pub(crate) unbound: bool,
}

/// What a parameter that takes a value takes as it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ParamValues {
    /// The next argument, unless that is a parameter, as a cmdlet binds.
    NotParameters,
    /// The next argument whatever it is, as `Start-Process` binds.
    NextArgument,
}

impl<'a> Params<'a> {
    pub(crate) fn read(args: &'a [Arg]) -> Self {
        Self::read_with(args, &[], &[])
    }

    /// Reads `Get-ChildItem`'s arguments.
    ///
    /// Its switch aliases are read as switches, though a prefix of a value
    /// parameter would swallow the folder for them:
    ///
    /// - `-s`, the alias of `-Recurse`, reads as a prefix of `-Scope`;
    /// - `-ar`, the alias of `-ReadOnly`, reads as a prefix of
    ///   `-ArgumentList`;
    /// - `-Name` and its prefixes are `Get-ChildItem`'s switch, not the
    ///   item's `-Name`;
    /// - `-File` is its switch. For `Tee-Object`, `Out-File` or
    ///   `Start-Process` its prefixes are the value parameters `-FilePath`
    ///   and `-Filter`.
    ///
    /// The parameters `-Attributes` and `-Depth` take a value.
    pub(crate) fn read_listing(args: &'a [Arg]) -> Self {
        Self::read_with(
            args,
            &["s", "ar", "n", "na", "nam", "name", "file"],
            &LISTING_VALUES,
        )
    }

    /// Returns the arguments of `Get-Item`, read as a listing without its switch
    /// aliases.
    ///
    /// It lists with the value parameters of a listing, but has none of its
    /// switch aliases.
    pub(crate) fn read_item_listing(args: &'a [Arg]) -> Self {
        Self::read_with(args, &[], &LISTING_VALUES)
    }

    /// Returns the arguments of an `-ItemProperty` cmdlet.
    ///
    /// Its `-Type`, `-PropertyType` and `-NewName` take a value. The `-Type` is
    /// an alias of `-PropertyType`, and `-NewName` is `Rename-ItemProperty`'s.
    pub(crate) fn read_property(args: &'a [Arg]) -> Self {
        Self::read_with(args, &[], &PROPERTY_VALUES)
    }

    /// Reads `args`, with some parameters read as their cmdlet reads them.
    ///
    /// The parameters named in `switches` (lower case, exactly) are read as
    /// switches, though a prefix of a value parameter. Those in `own` are
    /// read as taking a value. A cmdlet's own value parameters are not added
    /// to the shared list. There one would swallow the path of every other
    /// cmdlet (`Remove-Item -Depth ~ -Recurse`).
    fn read_with(args: &'a [Arg], switches: &[&str], own: &[&str]) -> Self {
        let mut params = Self::default();
        let mut iter = args.iter().peekable();
        while let Some(arg) = iter.next() {
            if params.end(arg, &mut iter) {
                continue;
            }
            let Some(name) = parameter(arg) else {
                params.positional.push(arg);
                continue;
            };
            let colon = name.ends_with(':');
            let name = name.trim_end_matches(':').to_ascii_lowercase();
            // `-LP` and `-PSPath` (and what abbreviates the second) are
            // aliases of `-LiteralPath`: the item cmdlets read them so.
            let name = if name == "lp" || (name.len() > 1 && "pspath".starts_with(&name)) {
                "literalpath".to_string()
            } else {
                name
            };
            // A value is taken only by a parameter that names a value one
            // and no switch. An unknown or ambiguous one (`-rf` to a native
            // `rm`, `-f`) leaves the next argument where a rule sees it.
            // The common parameters take one too (`-ErrorAction 0`), or its
            // value would be read as the path. `-Args` is left out, as it is
            // a cmdlet's own.
            let fulls = || {
                VALUES
                    .iter()
                    .chain(own.iter())
                    .chain(blocks::SHARED_VALUES.iter().filter(|full| **full != "args"))
            };
            let takes_value = colon
                || (!switches.contains(&name.as_str())
                    && (fulls().any(|full| *full == name)
                        || (fulls().any(|full| full.starts_with(&name))
                            && !SWITCHES.iter().any(|full| full.starts_with(&name)))));
            let value = if takes_value
                && iter
                    .peek()
                    .is_some_and(|next| parameter(next).is_none() || colon)
            {
                iter.next()
            } else {
                None
            };
            params.named.push((name, value));
        }
        params
    }

    /// Whether `arg` is the `--` that ends the parameters.
    ///
    /// If so, it and every argument after it are taken, the rest as
    /// positionals.
    pub(super) fn end(
        &mut self,
        arg: &'a Arg,
        rest: &mut std::iter::Peekable<std::slice::Iter<'a, Arg>>,
    ) -> bool {
        if arg.known() != Some("--") {
            return false;
        }
        self.ended = true;
        self.positional.extend(rest);
        true
    }

    /// Whether a parameter was given with no value that may be a value
    /// parameter.
    ///
    /// A bare `-n` may be `-Name`. It is read as a switch, since it also
    /// starts `-NoNewline`. So it leaves its value among the positionals.
    pub(crate) fn unclear(&self) -> bool {
        let names = |fulls: &[&str], name: &str| fulls.iter().any(|full| full.starts_with(name));
        self.named.iter().any(|(name, value)| {
            let switch = names(&SWITCHES, name) && !names(&VALUES, name);
            value.is_none() && !name.is_empty() && !switch
        })
    }

    /// Returns one cmdlet's arguments, read by its own parameters.
    ///
    /// Each name given is resolved to the parameter it names: its name or
    /// alias, or a prefix of one. Only a parameter that takes a value takes
    /// the next argument. A name that fits several is read as the first of
    /// them in `own`, then the common parameters. So a cmdlet's own
    /// parameters win. Then what the cmdlet might take as a value is not
    /// left for a rule to see as something else. A name that fits none
    /// takes no value.
    pub(crate) fn cmdlet(args: &'a [Arg], own: &[Param]) -> Self {
        Self::bind(args, own, ParamValues::NotParameters)
    }

    /// Reads `Start-Process`'s arguments (see [`START_PROCESS`]).
    ///
    /// They are read as [`Params::cmdlet`] reads them, but a parameter that
    /// takes a value takes the next argument whatever it is. A quoted string
    /// that starts with a dash (`-ArgumentList '-c x'`) is its value. A
    /// parameter there is an error that stops the command.
    pub(crate) fn start_process(args: &'a [Arg]) -> Self {
        Self::bind(args, &START_PROCESS, ParamValues::NextArgument)
    }

    fn bind(args: &'a [Arg], own: &[Param], values: ParamValues) -> Self {
        let strict = values == ParamValues::NextArgument;
        let mut params = Self::default();
        let mut iter = args.iter().peekable();
        while let Some(arg) = iter.next() {
            if params.end(arg, &mut iter) {
                continue;
            }
            let Some(name) = parameter(arg) else {
                params.positional.push(arg);
                continue;
            };
            let colon = name.ends_with(':');
            let typed = name.trim_end_matches(':').to_ascii_lowercase();
            let found = Param::resolve(&typed, own);
            params.unbound |= found.is_none();
            let takes_value = colon || found.is_some_and(|param| param.value);
            let value = if takes_value
                && iter
                    .peek()
                    .is_some_and(|next| parameter(next).is_none() || colon || strict)
            {
                iter.next()
            } else {
                None
            };
            let name = found.map_or(typed, |param| param.name.to_string());
            params.named.push((name, value));
        }
        params
    }

    /// Whether any of the parameters `fulls` was given.
    ///
    /// It must be given by a name that [`Params::cmdlet`] resolved to it.
    pub(crate) fn has(&self, fulls: &[&str]) -> bool {
        self.named
            .iter()
            .any(|(name, _)| fulls.contains(&name.as_str()))
    }

    /// Returns the values of the parameters that abbreviate one of `fulls`.
    pub(crate) fn values(&self, fulls: &[&str]) -> Vec<&'a Arg> {
        self.named
            .iter()
            .filter(|(name, _)| fulls.iter().any(|full| full.starts_with(name.as_str())))
            .filter_map(|(_, value)| *value)
            .collect()
    }
}

/// A cmdlet's parameter, for [`Params::cmdlet`].
pub(crate) struct Param {
    /// Its name, in lower case.
    pub(crate) name: &'static str,
    /// The other names it answers to.
    pub(crate) aliases: &'static [&'static str],
    /// Whether it takes a value, or is a switch.
    pub(crate) value: bool,
}

impl Param {
    pub(crate) const fn value(name: &'static str, aliases: &'static [&'static str]) -> Self {
        Self {
            name,
            aliases,
            value: true,
        }
    }

    pub(crate) const fn switch(name: &'static str, aliases: &'static [&'static str]) -> Self {
        Self {
            name,
            aliases,
            value: false,
        }
    }

    /// Whether `typed` is a prefix of the parameter's name or an alias.
    pub(super) fn starts_with(&self, typed: &str) -> bool {
        self.name.starts_with(typed) || self.aliases.iter().any(|alias| alias.starts_with(typed))
    }

    /// Returns the parameter `typed` names.
    ///
    /// An exact name or alias comes first, then a prefix of one. The first that
    /// fits wins.
    pub(super) fn resolve<'p>(typed: &str, own: &'p [Param]) -> Option<&'p Param> {
        if typed.is_empty() {
            return None;
        }
        let all = || own.iter().chain(COMMON.iter());
        all()
            .find(|param| param.name == typed || param.aliases.contains(&typed))
            .or_else(|| all().find(|param| param.starts_with(typed)))
    }
}

/// The parameters of `Set-Alias` and `New-Alias`.
///
/// Their name and value are also taken by position, in that order.
pub(super) const SET_ALIAS: [Param; 9] = [
    Param::value("name", &[]),
    Param::value("value", &[]),
    Param::value("description", &[]),
    Param::value("option", &[]),
    Param::value("scope", &[]),
    Param::switch("passthru", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Set-Item`.
///
/// Its path and value are also taken by position, in that order.
pub(super) const SET_ITEM: [Param; 11] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("value", &[]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::value("credential", &[]),
    Param::switch("force", &[]),
    Param::switch("passthru", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Set-Content` and `Add-Content`.
///
/// Their path and value are also taken by position, in that order. The prefixes
/// `-Fil` and `-Fi` are `-Filter`: neither has a `-FilePath`.
pub(crate) const SET_CONTENT: [Param; 15] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("value", &[]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::value("credential", &[]),
    Param::value("encoding", &[]),
    Param::value("stream", &[]),
    Param::switch("passthru", &[]),
    Param::switch("force", &[]),
    Param::switch("nonewline", &[]),
    Param::switch("asbytestream", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Clear-Content`, whose path is also taken by position.
pub(crate) const CLEAR_CONTENT: [Param; 10] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::value("credential", &[]),
    Param::value("stream", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Out-File`.
///
/// Its file and encoding are also taken by position, in that order.
pub(crate) const OUT_FILE: [Param; 11] = [
    Param::value("filepath", &["path"]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("encoding", &[]),
    Param::value("width", &[]),
    Param::value("inputobject", &[]),
    Param::switch("append", &[]),
    Param::switch("force", &[]),
    Param::switch("noclobber", &["nooverwrite"]),
    Param::switch("nonewline", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Export-Csv`.
///
/// Its file and delimiter are also taken by position, in that order.
pub(crate) const EXPORT_CSV: [Param; 16] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("inputobject", &[]),
    Param::value("encoding", &[]),
    Param::value("delimiter", &[]),
    Param::value("quotefields", &["qf"]),
    Param::value("usequotes", &["uq"]),
    Param::switch("force", &[]),
    Param::switch("noclobber", &["nooverwrite"]),
    Param::switch("append", &[]),
    Param::switch("useculture", &[]),
    Param::switch("includetypeinformation", &["iti"]),
    Param::switch("notypeinformation", &["nti"]),
    Param::switch("noheader", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Export-Clixml`, whose file is also taken by position.
pub(crate) const EXPORT_CLIXML: [Param; 9] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("inputobject", &[]),
    Param::value("depth", &[]),
    Param::value("encoding", &[]),
    Param::switch("force", &[]),
    Param::switch("noclobber", &["nooverwrite"]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Tee-Object`, whose file is also taken by position.
pub(crate) const TEE_OBJECT: [Param; 6] = [
    Param::value("filepath", &["path"]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("encoding", &[]),
    Param::value("variable", &[]),
    Param::value("inputobject", &[]),
    Param::switch("append", &[]),
];

/// The parameters of `New-Item`, whose path is also taken by position.
///
/// The `-Target` parameter is `-Value`, what a link points at.
pub(crate) const NEW_ITEM: [Param; 8] = [
    Param::value("path", &[]),
    Param::value("name", &[]),
    Param::value("itemtype", &["type"]),
    Param::value("value", &["target"]),
    Param::value("credential", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `ForEach-Object`.
///
/// Its process blocks, or member name and its arguments, are also taken by
/// position. The `-Args` alias is `-ArgumentList`.
pub(crate) const FOREACH_OBJECT: [Param; 14] = [
    Param::value("membername", &[]),
    Param::value("argumentlist", &["args"]),
    Param::value("process", &[]),
    Param::value("begin", &[]),
    Param::value("end", &[]),
    Param::value("remainingscripts", &[]),
    Param::value("inputobject", &[]),
    Param::value("parallel", &[]),
    Param::value("throttlelimit", &[]),
    Param::value("timeoutseconds", &[]),
    Param::switch("asjob", &[]),
    Param::switch("usenewrunspace", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `Set-Acl`.
///
/// Its path and ACL are also taken by position, in that order.
pub(crate) const SET_ACL: [Param; 14] = [
    Param::value("path", &[]),
    Param::value("literalpath", &["lp", "pspath"]),
    Param::value("inputobject", &[]),
    Param::value("aclobject", &[]),
    Param::value("securitydescriptor", &["sddl"]),
    Param::value("centralaccesspolicy", &[]),
    Param::value("filter", &[]),
    Param::value("include", &[]),
    Param::value("exclude", &[]),
    Param::switch("clearcentralaccesspolicy", &[]),
    Param::switch("passthru", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
    Param::switch("usetransaction", &["usetx"]),
];

/// Returns the two parameters a cmdlet takes first and second by position.
///
/// An example is `Set-Alias NAME VALUE`. Each is given as the names that
/// bind it (`-Path` or `-LiteralPath`). They are bound as PowerShell binds
/// them. Each named one takes its value. The arguments no parameter takes
/// fill the ones left, in order.
pub(super) fn by_position<'a>(
    params: &Params<'a>,
    first: &[&str],
    second: &[&str],
) -> (Option<&'a Arg>, Option<&'a Arg>) {
    let mut free = params.positional.iter().copied();
    let mut take = |fulls: &[&str]| {
        if params.has(fulls) {
            params
                .named
                .iter()
                .find(|(name, _)| fulls.contains(&name.as_str()))
                .and_then(|(_, value)| *value)
        } else {
            free.next()
        }
    };
    let first = take(first);
    (first, take(second))
}

/// A command's arguments as [`PowerShellWalker::bound_args`] reads them.
#[derive(Debug, Default)]
pub(super) struct Bound {
    /// Each argument, with a list as one dynamic argument.
    pub(super) args: Vec<Arg>,
    /// For each argument, the items of the list it is, when it is one.
    pub(super) lists: Vec<Option<Vec<Arg>>>,
    /// Where a bare `--` ended the parameters, when one did.
    pub(super) end: Option<usize>,
}

impl Bound {
    /// Returns the arguments read by a cmdlet's parameters `own`, those after `--`
    /// taken by position.
    pub(super) fn params(&self, own: &[Param]) -> Params<'_> {
        let end = self.end.unwrap_or(self.args.len());
        let (named, after) = self.args.split_at(end);
        let mut params = Params::cmdlet(named, own);
        params.positional.extend(after);
        params
    }

    /// Returns the items of `arg`, one of the arguments.
    ///
    /// They are those of the list it is, or itself.
    pub(super) fn items<'a>(&'a self, arg: &'a Arg) -> Vec<&'a Arg> {
        self.args
            .iter()
            .position(|other| std::ptr::eq(other, arg))
            .and_then(|at| self.lists.get(at))
            .and_then(Option::as_ref)
            .map_or_else(|| vec![arg], |items| items.iter().collect())
    }
}

/// The parameters of `Start-Process`.
///
/// Every one that takes a value takes it. So none is left where the program is
/// read from (`-WindowStyle Hidden cmd`).
pub(crate) const START_PROCESS: [Param; 17] = [
    Param::value("filepath", &["pspath", "path"]),
    Param::value("argumentlist", &["args"]),
    Param::value("credential", &["runas"]),
    Param::value("workingdirectory", &[]),
    Param::value("verb", &[]),
    Param::value("windowstyle", &[]),
    Param::value("redirectstandardoutput", &["rso"]),
    Param::value("redirectstandarderror", &["rse"]),
    Param::value("redirectstandardinput", &["rsi"]),
    Param::value("environment", &[]),
    Param::switch("loaduserprofile", &["lup"]),
    Param::switch("nonewwindow", &["nnw"]),
    Param::switch("passthru", &[]),
    Param::switch("wait", &[]),
    Param::switch("usenewenvironment", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters of `New-PSDrive`.
///
/// The `-Name`, `-PSProvider` and `-Root` parameters are also taken by
/// position, in that order.
pub(super) const NEW_PSDRIVE: [Param; 9] = [
    Param::value("name", &[]),
    Param::value("psprovider", &[]),
    Param::value("root", &[]),
    Param::value("description", &[]),
    Param::value("scope", &[]),
    Param::value("credential", &[]),
    Param::switch("persist", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// The parameters every cmdlet takes.
pub(super) const COMMON: [Param; 12] = [
    Param::switch("verbose", &["vb"]),
    Param::switch("debug", &["db"]),
    Param::value("erroraction", &["ea"]),
    Param::value("warningaction", &["wa"]),
    Param::value("informationaction", &["infa", "ia"]),
    Param::value("progressaction", &["proga"]),
    Param::value("errorvariable", &["ev"]),
    Param::value("warningvariable", &["wv"]),
    Param::value("informationvariable", &["iv"]),
    Param::value("outvariable", &["ov"]),
    Param::value("outbuffer", &["ob"]),
    Param::value("pipelinevariable", &["pv"]),
];

/// Returns a parameter's name with its `-`, when `arg` is one.
///
/// A word with white space in it is a string, never a parameter (`'-c "x"'`).
pub(super) fn parameter(arg: &Arg) -> Option<&str> {
    let text = arg.known()?;
    let name = text.strip_prefix('-')?;
    (name.starts_with(|c: char| c.is_ascii_alphabetic()) && !name.contains(char::is_whitespace))
        .then_some(name)
}

impl PowerShellWalker<'_> {
    /// Returns the arguments of a command as `Set-Alias`, `New-Alias` and `Set-Item`
    /// bind them.
    ///
    /// A list (`-Option ReadOnly,AllScope`, `'a','b'`) is one argument, which
    /// holds its items. A bare `--` ends the parameters, so every argument
    /// after it is taken by position.
    pub(super) fn bound_args(&self, command: Node<'_>) -> Bound {
        let mut bound = Bound::default();
        let Some(elements) = command.child_by_field_name("command_elements") else {
            return bound;
        };
        // Whether a `,` came last, so the next argument is one more item of
        // the list before it; and whether that one is a parameter's name.
        let mut comma = false;
        let mut after_parameter = false;
        let mut cursor = elements.walk();
        for element in elements.children(&mut cursor) {
            let source = unit::text(&element, self.source);
            match element.kind() {
                node_kinds::COMMA => {
                    comma = true;
                    continue;
                }
                node_kinds::COMMAND_ARGUMENT_SEP => {
                    if source.contains(':') {
                        attach_colon(&mut bound.args);
                    }
                    continue;
                }
                node_kinds::REDIRECTION | node_kinds::COMMENT => continue,
                _ if !element.is_named() => continue,
                node_kinds::COMMAND_PARAMETER if source == "--" && bound.end.is_none() => {
                    bound.end = Some(bound.args.len());
                    comma = false;
                    after_parameter = false;
                    continue;
                }
                _ => {}
            }
            let items = self.element_items(element);
            let parameter = element.kind() == node_kinds::COMMAND_PARAMETER;
            bound.add(items, source, comma && !after_parameter && !parameter);
            comma = false;
            after_parameter = parameter;
        }
        bound
    }

    /// Returns the items of `element`.
    ///
    /// They are each of a list of two or more, or the element alone.
    fn element_items(&self, element: Node<'_>) -> Vec<Arg> {
        if element.kind() == node_kinds::ARRAY_LITERAL_EXPRESSION && element.named_child_count() > 1
        {
            let mut items = element.walk();
            element
                .named_children(&mut items)
                .map(|item| self.expr(item))
                .collect()
        } else {
            vec![self.expr(element)]
        }
    }
}

impl Bound {
    /// Adds the argument written `source`, of `items`.
    ///
    /// It `joins` the list before it when a `,` came between them.
    fn add(&mut self, items: Vec<Arg>, source: &str, joins: bool) {
        match (joins, self.args.last_mut(), self.lists.last_mut()) {
            (true, Some(last), Some(list)) => {
                let mut joined = list.take().unwrap_or_else(|| vec![last.clone()]);
                joined.extend(items);
                *last = Arg::Unknown(format!("{},{source}", last.text()));
                *list = Some(joined);
            }
            _ => {
                if items.len() > 1 {
                    self.args.push(Arg::Unknown(source.to_string()));
                    self.lists.push(Some(items));
                } else {
                    self.args.extend(items);
                    self.lists.push(None);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::VALUES;

    /// The parameters `judge` reads a value for, as they were when `Reach`
    /// landed.
    ///
    /// A name added to the shared list swallows the argument after it. That
    /// argument can be the target of a delete (`Remove-Item -Depth ~ -Recurse`).
    /// So a cmdlet's own value parameters belong to its reader
    /// (`Get-ChildItem -Depth` is in `effect`). This list changes only with a
    /// row for each name in `tests/cases/windows.cases`.
    const PINNED: [&str; 46] = [
        "path",
        "literalpath",
        "destination",
        "destinationpath",
        "filepath",
        "argumentlist",
        "verb",
        "value",
        "filter",
        "include",
        "exclude",
        "encoding",
        "name",
        "id",
        "command",
        "scriptblock",
        "executionpolicy",
        "scope",
        "computername",
        "credential",
        "uri",
        "outfile",
        "workingdirectory",
        "itemtype",
        "stream",
        "width",
        // The common parameters and their aliases: a value is never an operand.
        "erroraction",
        "ea",
        "warningaction",
        "wa",
        "informationaction",
        "infa",
        "errorvariable",
        "ev",
        "warningvariable",
        "wv",
        "informationvariable",
        "iv",
        "outvariable",
        "ov",
        "outbuffer",
        "ob",
        "pipelinevariable",
        "pv",
        "progressaction",
        "proga",
    ];

    #[test]
    fn the_shared_value_parameters_are_the_pinned_list() {
        assert_eq!(VALUES, PINNED);
    }
}
