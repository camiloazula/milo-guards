//! The .NET calls a line makes, and the rules each is judged by.
//!
//! The calls include `[IO.File]::ReadAllText`, `WebClient` methods, and archive
//! and secret calls.

use tree_sitter::Node;

use super::blocks;
use super::{variable_name, variables, PowerShellWalker};
use crate::finding_message::Message;
use crate::powershell::node_kinds;
use crate::programs::zip_env_options::Names;
use crate::shell_startup;
use crate::unit::{self, Arg, Certainty, Stage, Unit};
use crate::{Rule, Shell};

/// The .NET methods that read a file they are given by name.
///
/// These are `[IO.File]`'s reads and opens.
const READS_FILE: [&str; 11] = [
    "readalltext",
    "readalllines",
    "readallbytes",
    "readlines",
    "openread",
    "opentext",
    "readalltextasync",
    "readalllinesasync",
    "readallbytesasync",
    "readlinesasync",
    "openreadasync",
];

/// The .NET methods that make a request of an address they are given.
///
/// These are `Net.WebClient`'s downloads and opens, and `HttpClient`'s gets and
/// deletes. The address can carry a secret (`https://x/?k=$k`).
const REQUESTS: [&str; 22] = [
    "downloadstring",
    "downloadstringasync",
    "downloadstringtaskasync",
    "downloaddata",
    "downloaddataasync",
    "downloaddatataskasync",
    "downloadfile",
    "downloadfileasync",
    "downloadfiletaskasync",
    "openread",
    "openreadasync",
    "openreadtaskasync",
    "openwrite",
    "openwriteasync",
    "openwritetaskasync",
    "getasync",
    "getstringasync",
    "getbytearrayasync",
    "getstreamasync",
    "getfromjsonasync",
    "deleteasync",
    "deletefromjsonasync",
];

/// The methods that write what they are given to a stream.
///
/// On a network stream (see [`PowerShellWalker::is_stream`]), they send it.
const WRITES: [&str; 5] = [
    "write",
    "writeasync",
    "writebyte",
    "writeline",
    "writelineasync",
];

/// The .NET methods that upload a file they are given by name:
/// `Net.WebClient`'s `UploadFile`.
const UPLOADS_FILE: [&str; 3] = ["uploadfile", "uploadfileasync", "uploadfiletaskasync"];

/// The .NET methods that send data they are given.
///
/// These are `Net.WebClient`'s uploads, `HttpClient`'s posts, and a socket's or
/// a mail client's sends.
const UPLOADS_DATA: [&str; 15] = [
    "uploaddata",
    "uploaddataasync",
    "uploaddatataskasync",
    "uploadstring",
    "uploadstringasync",
    "uploadstringtaskasync",
    "uploadvalues",
    "uploadvaluesasync",
    "uploadvaluestaskasync",
    "postasync",
    "putasync",
    "patchasync",
    "sendasync",
    "send",
    "sendmailasync",
];

/// Returns the id in `[System.Diagnostics.Process]::GetProcessById(1234)`.
///
/// The text must be exactly that call, or the same with the namespace left out.
/// The id must be written out in digits.
pub(super) fn process_by_id(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let id = [
        "[system.diagnostics.process]::getprocessbyid(",
        "[diagnostics.process]::getprocessbyid(",
        "[process]::getprocessbyid(",
    ]
    .iter()
    .find_map(|call| lower.strip_prefix(call))?
    .strip_suffix(')')?;
    (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then(|| id.to_string())
}

/// Returns the arguments of a method call, each unwrapped.
///
/// Each is unwrapped from the chain of one-child nodes the grammar wraps it in.
/// The `children` are the call's parts.
fn argument_nodes<'a>(children: &[Node<'a>]) -> Vec<Node<'a>> {
    let Some(list) = children
        .iter()
        .find(|child| child.kind() == node_kinds::ARGUMENT_LIST)
        .and_then(|list| list.named_child(0))
    else {
        return Vec::new();
    };
    let mut cursor = list.walk();
    list.named_children(&mut cursor)
        .map(|mut argument| {
            while argument.kind().ends_with("argument_expression")
                && argument.named_child_count() == 1
            {
                match argument.named_child(0) {
                    Some(inner) => argument = inner,
                    None => break,
                }
            }
            argument
        })
        .collect()
}

/// Whether a type literal (`[IO.Compression.ZipFile]`) names the type `full`.
///
/// The name `full` is the full name, in lower case. The name written must be
/// all of it, or its end after a dot (`[ZipFile]` under `using namespace`).
/// So neither `[Evil.MyZipFile]` nor `[Evil.ZipFile]` is `ZipFile`.
fn names_type(literal: Node<'_>, source: &str, full: &str) -> bool {
    let written = unit::text(&literal, source)
        .trim_matches(['[', ']'])
        .trim()
        .to_ascii_lowercase();
    !written.is_empty()
        && full
            .strip_suffix(written.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// Returns what a .NET method does to files or the system, by its lower-case name.
///
/// The `object` is the lower-case text it is called on, empty when it is not
/// known. Some methods count only on a type that touches the file system,
/// registry or network (see [`file_like`]). This is also what
/// `ForEach-Object` calls when it is given the method's name.
pub(super) fn dotnet_rule(method: &str, object: &str) -> Option<(Rule, &'static str)> {
    let file_like = file_like(object);
    Some(match method {
        "invoke" | "invokereturnasis" | "invokewithcontext" | "begininvoke" | "invokeasync" => {
            (Rule::Unknown, "invokes code the guard does not read")
        }
        "delete" | "moveto" | "deletesubkey" | "deletesubkeytree" | "deletevalue" => {
            (Rule::Delete, "calls .NET to delete or move files")
        }
        "move" if file_like => (Rule::Delete, "calls .NET to delete or move files"),
        "writealltext" | "writeallbytes" | "writealllines" | "appendalltext" | "appendalllines"
        | "createtext" | "appendtext" | "appendallbytes" | "downloadfile" => {
            (Rule::Overwrite, "calls .NET to write files")
        }
        "copy" | "open" | "openwrite" | "create" | "createnew" | "opentext" | "replace"
            if file_like =>
        {
            (Rule::Overwrite, "calls .NET to write or open files")
        }
        "setaccesscontrol" if file_like => (Rule::Permissions, "calls .NET to change permissions"),
        "setenvironmentvariable" => (
            Rule::SystemSettings,
            "calls .NET to change environment variables",
        ),
        "start" if object.contains("process") => (Rule::Unknown, "calls .NET to start a program"),
        _ => return None,
    })
}

/// Whether a type touches the file system, registry or network.
///
/// Only then is a generic method (`Copy`, `Open`, `Replace`) a file write, not
/// a string or list method.
fn file_like(object: &str) -> bool {
    [
        "file",
        "directory",
        "io.",
        "path",
        "registrykey",
        "webclient",
        "stream",
    ]
    .iter()
    .any(|kind| object.contains(kind))
}

/// Whether the .NET method `method`, called on the type `type_name`, makes a
/// request.
///
/// The `type_name` is empty when it is no type.
fn requests(method: &str, type_name: &str) -> bool {
    REQUESTS.contains(&method)
        || (matches!(method, "create" | "createhttp" | "createdefault")
            && type_name.ends_with("webrequest"))
}

/// The units a .NET call stands for, as [`PowerShellWalker::secret_call`] reads it.
struct CallUnits {
    /// The variables the call's arguments name.
    names: Vec<String>,
    /// Where the call sits in a pipeline.
    stage: Option<Stage>,
}

impl CallUnits {
    /// Returns a PowerShell unit that runs `program` with `args`.
    fn unit(&self, program: &str, args: Vec<Arg>) -> Unit {
        let mut unit = Unit::new(
            Shell::PowerShell,
            Arg::Known(program.to_string()),
            args,
            self.stage,
        );
        unit.names = Some(self.names.clone());
        unit
    }
}

impl PowerShellWalker<'_> {
    /// Whether `node` opens a network stream.
    ///
    /// It does when it calls `GetStream()` somewhere (`$tcp.GetStream()`,
    /// `[Net.Security.SslStream]::new( $tcp.GetStream())`). An assignment
    /// nested in it does not count, as it is read on its own.
    pub(super) fn opens_stream(&self, node: Node<'_>) -> bool {
        let mut found = false;
        unit::for_each_node_until(node, |inner| {
            if found
                || (inner.id() != node.id() && inner.kind() == node_kinds::ASSIGNMENT_EXPRESSION)
            {
                return false;
            }
            if inner.kind() == node_kinds::MEMBER_NAME {
                found = unit::text(&inner, self.source).eq_ignore_ascii_case("getstream");
            }
            !found
        });
        found
    }

    /// Whether the object of a method call is a network stream.
    ///
    /// The object is a stream opened in it, or a variable set from one.
    fn is_stream(&self, object: Node<'_>) -> bool {
        if object.kind() == node_kinds::VARIABLE {
            return variable_name(unit::text(&object, self.source))
                .is_some_and(|name| self.streams.contains(&name));
        }
        self.opens_stream(object)
    }

    /// Returns the arguments a method call is given, as the guard reads each.
    ///
    /// The `children` are the call's parts.
    fn call_arguments(&self, children: &[Node<'_>]) -> Vec<Arg> {
        argument_nodes(children)
            .into_iter()
            .map(|argument| self.expr(argument))
            .collect()
    }

    /// Judges a .NET call that reads a secret or sends what it is given.
    ///
    /// It is judged as the cmdlet that does the same:
    ///
    /// - A read of a file is a `Get-Content` of it. Examples are
    ///   `[IO.File]::ReadAllText('.env')`, a reader or stream opened on it,
    ///   and `[IO.StreamReader]::new('.env')`.
    /// - A read of the environment
    ///   (`[Environment]::GetEnvironmentVariables()`) is a
    ///   `Get-ChildItem env:`.
    /// - An upload is an `Invoke-RestMethod` that posts each argument: a
    ///   file for `UploadFile` and a body for the others. Examples are
    ///   `$wc.UploadFile(url, f)`, `$wc.UploadString(url, $b)`,
    ///   `$client.PostAsync(url, $content)` and a `Write` on a network
    ///   stream.
    /// - A request is an `Invoke-WebRequest` of its arguments, whose address
    ///   can carry a secret. Examples are `$wc.DownloadString(url)`,
    ///   `$client.GetAsync(url)` and `[Net.WebRequest]::Create(url)`.
    ///
    /// Whether it sends is returned. What its object and arguments run is
    /// then handed to it.
    fn secret_call(&mut self, method: &str, children: &[Node<'_>], stage: Option<Stage>) -> bool {
        let units = CallUnits {
            names: children
                .iter()
                .find(|child| child.kind() == node_kinds::ARGUMENT_LIST)
                .map(|list| variables(*list, self.source))
                .unwrap_or_default(),
            stage,
        };
        let type_name = self.static_type(children);
        let opens_file = method == "new"
            && ["streamreader", "filestream", "fileinfo"]
                .iter()
                .any(|kind| type_name.ends_with(kind));
        let mut arguments = self.call_arguments(children);
        if READS_FILE.contains(&method) || opens_file {
            if let Some(path) = arguments.first() {
                self.split
                    .push(units.unit("Get-Content", vec![path.clone()]));
            }
            // `$wc.OpenRead(url)` is also a request.
            if !method.starts_with("openread") || type_name.ends_with("file") {
                return false;
            }
        }
        let requests = !arguments.is_empty() && requests(method, &type_name);
        let parameter = self.upload_parameter(method, children);
        match method {
            // One variable is what `Get-ChildItem env:NAME` lists. A dynamic
            // name may be any of them.
            "getenvironmentvariables" | "getenvironmentvariable" => {
                let name = arguments
                    .first()
                    .and_then(Arg::known)
                    .filter(|_| method == "getenvironmentvariable");
                let drive = format!("env:{}", name.unwrap_or_default());
                self.split
                    .push(units.unit("Get-ChildItem", vec![Arg::Known(drive)]));
                false
            }
            _ if requests => {
                self.split
                    .push(units.unit("Invoke-WebRequest", std::mem::take(&mut arguments)));
                true
            }
            _ => {
                let Some(parameter) = parameter else {
                    return false;
                };
                let known = |text: &str| Arg::Known(text.to_string());
                let mut args = vec![known("-Method"), known("Post")];
                for argument in arguments {
                    args.push(known(parameter));
                    args.push(argument);
                }
                self.split.push(units.unit("Invoke-RestMethod", args));
                true
            }
        }
    }

    /// Returns the type a static method is called on, as `children` writes it
    /// first.
    ///
    /// For example, `[IO.File]` is `io.file`. It is empty when it is no type.
    fn static_type(&self, children: &[Node<'_>]) -> String {
        children
            .first()
            .filter(|object| object.kind() == node_kinds::TYPE_LITERAL)
            .map(|object| {
                unit::text(object, self.source)
                    .trim_matches(['[', ']'])
                    .to_ascii_lowercase()
            })
            .unwrap_or_default()
    }

    /// Returns the `Invoke-RestMethod` parameter that the arguments of `method` are
    /// sent as.
    ///
    /// It is given when the method uploads: a file or a body.
    fn upload_parameter(&self, method: &str, children: &[Node<'_>]) -> Option<&'static str> {
        if UPLOADS_FILE.contains(&method) {
            Some("-InFile")
        } else if UPLOADS_DATA.contains(&method)
            || (WRITES.contains(&method) && children.first().is_some_and(|o| self.is_stream(*o)))
        {
            Some("-Body")
        } else {
            None
        }
    }

    /// Judges a .NET call that unpacks an archive.
    ///
    /// - One that unpacks into a folder is judged as `Expand-Archive` into
    ///   that folder. Examples are
    ///   `[IO.Compression.ZipFile]::ExtractToDirectory('x.zip', $HOME)`,
    ///   `[Formats.Tar.TarFile]::ExtractToDirectory(…)` and
    ///   `$zip.ExtractToDirectory(dir)`.
    /// - One that unpacks an entry into a file is judged as `Out-File` of
    ///   that file. Examples are `$entry.ExtractToFile(path)` and
    ///   `[IO.Compression.ZipFileExtensions]::ExtractToFile($e, path)`.
    ///
    /// The target is the second argument of a static call (`::`), which takes
    /// the archive or the entry first. It is the first argument of a call on
    /// the object (`.`). The operator, not the object, tells them apart,
    /// because a type may be held in a variable (`$t::ExtractToDirectory(…)`)
    /// or in parentheses. When the operator cannot be read, both of the first
    /// two arguments are judged.
    fn unpack_call(
        &mut self,
        node: Node<'_>,
        method: &str,
        children: &[Node<'_>],
        stage: Option<Stage>,
    ) {
        let (program, parameter) = match method {
            "extracttodirectory" | "extracttodirectoryasync" => {
                ("Expand-Archive", "-DestinationPath")
            }
            "extracttofile" | "extracttofileasync" => ("Out-File", "-FilePath"),
            _ => return,
        };
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| matches!(child.kind(), node_kinds::DOUBLE_COLON | node_kinds::DOT))
            .map(|child| child.kind());
        let arguments = self.call_arguments(children);
        let targets: Vec<Arg> = match operator {
            Some("::") => arguments.into_iter().skip(1).take(1).collect(),
            Some(_) => arguments.into_iter().take(1).collect(),
            None => arguments.into_iter().take(2).collect(),
        };
        let names = children
            .iter()
            .find(|child| child.kind() == node_kinds::ARGUMENT_LIST)
            .map(|list| variables(*list, self.source))
            .unwrap_or_default();
        for target in targets {
            let mut unit = Unit::new(
                Shell::PowerShell,
                Arg::Known(program.to_string()),
                vec![Arg::Known(parameter.to_string()), target],
                stage,
            );
            unit.names = Some(names.clone());
            self.split.push(unit);
        }
    }

    /// Judges a .NET call that writes an archive as `Compress-Archive`.
    ///
    /// - `CreateFromDirectory` reads the folder its first argument names and
    ///   writes its second. Examples are
    ///   `[IO.Compression.ZipFile]::CreateFromDirectory('src', 'x.zip')` and
    ///   `[Formats.Tar.TarFile]::CreateFromDirectory(…)`.
    /// - `ZipFile.Open` writes its first argument, unless its mode is written
    ///   out as `Read` (`'Read'`, `0`,
    ///   `[IO.Compression.ZipArchiveMode]::Read`). An example is
    ///   `[IO.Compression.ZipFile]::Open('x.zip', 'Create')`, on that type or a
    ///   dynamic one. It also reads the archive in every mode, as `Get-Content`
    ///   of it.
    ///
    /// The answer is whether the call is an `Open` of `ZipFile` written out,
    /// judged so. Such a call is then no other open of a file.
    fn archive_call(
        &mut self,
        node: Node<'_>,
        method: &str,
        children: &[Node<'_>],
        stage: Option<Stage>,
    ) -> bool {
        let Some(call) = self.archive_parts(node, method, children) else {
            return false;
        };
        let names = children
            .iter()
            .find(|child| child.kind() == node_kinds::ARGUMENT_LIST)
            .map(|list| variables(*list, self.source))
            .unwrap_or_default();
        let push = |walker: &mut Self, program: &str, args: Vec<Arg>| {
            let mut unit = Unit::new(
                Shell::PowerShell,
                Arg::Known(program.to_string()),
                args,
                stage,
            );
            unit.names = Some(names.clone());
            walker.split.push(unit);
        };
        if let Some(archive) = call.read {
            let archive = self.expr(archive);
            push(self, "Get-Content", vec![archive]);
        }
        for target in &call.targets {
            let mut args = Vec::new();
            if let Some(folder) = call.source {
                args.push(Arg::Known("-Path".to_string()));
                args.push(self.expr(folder));
            }
            args.push(Arg::Known("-DestinationPath".to_string()));
            args.push(self.expr(*target));
            push(self, "Compress-Archive", args);
        }
        call.judged
    }

    /// Returns the parts of a .NET call that writes an archive.
    ///
    /// See [`Self::archive_call`]. The answer is `None` when it is no such
    /// call.
    fn archive_parts<'n>(
        &self,
        node: Node<'n>,
        method: &str,
        children: &[Node<'n>],
    ) -> Option<ArchiveCall<'n>> {
        let mut cursor = node.walk();
        let operator = node
            .children(&mut cursor)
            .find(|child| matches!(child.kind(), node_kinds::DOUBLE_COLON | node_kinds::DOT))
            .map(|child| child.kind());
        let arguments = argument_nodes(children);
        let mut call = ArchiveCall {
            judged: false,
            source: None,
            read: None,
            targets: Vec::new(),
        };
        call.targets = match method {
            "createfromdirectory" | "createfromdirectoryasync" => match operator {
                Some(_) => {
                    call.source = arguments.first().copied();
                    arguments.into_iter().skip(1).take(1).collect()
                }
                None => arguments.into_iter().take(2).collect(),
            },
            "open" | "openasync" if operator == Some("::") && !arguments.is_empty() => {
                let object = blocks::unwrap(*children.first()?);
                let literal = object.kind() == node_kinds::TYPE_LITERAL;
                if literal && !names_type(object, self.source, "system.io.compression.zipfile") {
                    return None;
                }
                call.judged = literal;
                call.read = arguments.first().copied();
                if arguments.get(1).is_some_and(|mode| self.reads_only(*mode)) {
                    Vec::new()
                } else {
                    arguments.into_iter().take(1).collect()
                }
            }
            _ => return None,
        };
        Some(call)
    }

    /// Whether the mode given to `ZipFile.Open` is written out as `Read`.
    ///
    /// The mode is `mode`. It reads so as the text `'Read'` in any case, `0`,
    /// or `[IO.Compression.ZipArchiveMode]::Read`.
    fn reads_only(&self, mode: Node<'_>) -> bool {
        let mode = blocks::unwrap(mode);
        if mode.kind() == node_kinds::MEMBER_ACCESS {
            let mut cursor = mode.walk();
            let parts: Vec<Node<'_>> = mode.named_children(&mut cursor).collect();
            return match parts.as_slice() {
                [object, member] => {
                    object.kind() == node_kinds::TYPE_LITERAL
                        && names_type(*object, self.source, "system.io.compression.ziparchivemode")
                        && member.kind() == node_kinds::MEMBER_NAME
                        && unit::text(member, self.source).eq_ignore_ascii_case("read")
                }
                _ => false,
            };
        }
        self.expr(mode)
            .known()
            .is_some_and(|text| text.trim().eq_ignore_ascii_case("read") || text.trim() == "0")
    }

    /// Reads a .NET method call that changes files or the system.
    ///
    /// Examples are `[IO.Directory]::Delete(…)` and `(Get-Item ~).Delete()`.
    /// Its arguments are expressions the guard does not resolve, so the call is
    /// risky wherever it points. A call that reads a secret or sends is judged
    /// as the cmdlet that does the same (see [`Self::secret_call`]). The answer
    /// is whether it sends.
    pub(super) fn dotnet(&mut self, node: Node<'_>, stage: Option<Stage>) -> bool {
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        let Some(member) = children
            .iter()
            .find(|child| child.kind() == node_kinds::MEMBER_NAME)
        else {
            return false;
        };
        // A dynamic name (`.$m(…)`, `."Invoke$x"(…)`, `.($m)(…)`) may be any
        // method, `InvokeScript` and `Delete` among them. So the call is risky
        // wherever it points.
        let Some(method) = blocks::called(*member, self.source) else {
            self.split.problem(
                Rule::Unknown,
                "calls a method only known when it runs",
                Some(unit::text(&node, self.source)),
            );
            return false;
        };
        let sends = self.secret_call(&method, &children, stage);
        self.unpack_call(node, &method, &children, stage);
        let archived = self.archive_call(node, &method, &children, stage);
        self.unread_members(node, &method, &children);
        let object = children
            .first()
            .map(|object| unit::text(object, self.source).to_ascii_lowercase())
            .unwrap_or_default();
        blocks::hook_call(self.split, &method, &children, node, self.source);
        if self.location_call(&method, &object, node, &children) {
            return sends;
        }
        // A method that stops a process, called on it (`.Kill()`). The
        // array's `.ForEach('Kill')` is a line the grammar does not read.
        if blocks::stops_process(&method) {
            self.stop_call(node, &children);
            return sends;
        }
        // Code built from text, or run from it: the guard reads the text
        // when it is written out, and the call is risky wherever it points.
        if matches!(
            method.as_str(),
            "newscriptblock" | "invokescript" | "expandstring"
        ) || (method == "create"
            && (object.contains("scriptblock") || self.unknown_type(node, &children)))
        {
            self.built_code_call(node, &children);
            return sends;
        }
        if method == "setenvironmentvariable" {
            self.set_environment_call(node, &children);
        }
        if let Some((rule, reason)) = dotnet_rule(&method, &object).filter(|_| !archived) {
            self.split
                .problem(rule, reason, Some(unit::text(&node, self.source)));
        }
        sends
    }

    /// Reports the dynamic thing a call reaches.
    ///
    /// The thing is a member of the session, a hook named as text, or a block
    /// `.Where` or `.ForEach` is given.
    fn unread_members(&mut self, node: Node<'_>, method: &str, children: &[Node<'_>]) {
        // A member of the session reached by a way the guard cannot name
        // (`$ExecutionContext.InvokeCommand.psobject.…`) may be a hook or a
        // method that runs code.
        if children
            .first()
            .is_some_and(|object| self.variables.reaches_session(*object, self.source))
        {
            self.split.problem(
                Rule::Unknown,
                "calls a member of the session only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        // `$x.GetType().GetProperty('CommandNotFoundAction').SetValue($x, $b)`:
        // a hook named as text, on any object.
        if children
            .first()
            .is_some_and(|object| self.names_hook(*object))
            && !blocks::any_argument(children, blocks::written)
        {
            self.split.problem(
                Rule::Unknown,
                "sets a hook that runs a script block only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
        // `.Where($b)` and `.ForEach($b)` run a block on each item.
        if matches!(method, "where" | "foreach")
            && blocks::first_argument(children)
                .is_some_and(|first| !self.variables.inert(first, self.source))
        {
            self.split.problem(
                Rule::Unknown,
                "runs a script block only known when it runs",
                Some(unit::text(&node, self.source)),
            );
        }
    }

    /// Whether the type of `$t::Create(…)` is dynamic, and so may be
    /// `[scriptblock]`.
    fn unknown_type(&self, node: Node<'_>, children: &[Node<'_>]) -> bool {
        let mut cursor = node.walk();
        node.children(&mut cursor)
            .any(|child| child.kind() == node_kinds::DOUBLE_COLON)
            && children
                .first()
                .is_some_and(|object| blocks::unwrap(*object).kind() != node_kinds::TYPE_LITERAL)
    }

    /// Reads a call that builds code from text or runs it.
    ///
    /// Its text is read when it is written out.
    fn built_code_call(&mut self, node: Node<'_>, children: &[Node<'_>]) {
        self.split.problem(
            Rule::Unknown,
            "builds or runs code the guard does not read",
            Some(unit::text(&node, self.source)),
        );
        // Code built from a download runs what it downloads.
        if children
            .iter()
            .find(|child| child.kind() == node_kinds::ARGUMENT_LIST)
            .is_some_and(|list| self.downloads(*list))
        {
            self.split.problem(
                Rule::RunDownloaded,
                Message::run_downloaded(),
                Some(unit::text(&node, self.source)),
            );
        }
        if let Some(Arg::Known(code)) = blocks::first_string(children).map(|n| self.string(n)) {
            unit::script(self.split, &code, Shell::PowerShell, self.depth + 1);
        }
    }

    /// Reads `[Environment]::SetEnvironmentVariable('TF_CLI_ARGS', …)` and the
    /// like.
    ///
    /// The name is one terraform reads as arguments, or a dynamic one. It is
    /// set to a value the guard does not read.
    fn set_environment_call(&mut self, node: Node<'_>, children: &[Node<'_>]) {
        let named = blocks::first_string(children).map(|name| self.string(name));
        if let Some(Arg::Known(name)) = &named {
            let value = Arg::Unknown(unit::text(&node, self.source).to_string());
            if name.eq_ignore_ascii_case("NODE_OPTIONS") {
                self.split.add_node_option(value.clone());
            }
            shell_startup::environment(self.split, Some(name), value.clone(), self.depth);
            let sure = self.split.surely_runs_here();
            self.split
                .set_zip_variable(name, &value, Names::Folded, Certainty::of(sure));
        } else {
            // A dynamic name may be `BASH_ENV`.
            shell_startup::environment(
                self.split,
                None,
                Arg::Unknown(unit::text(&node, self.source).to_string()),
                self.depth,
            );
        }
        let name = match named {
            Some(Arg::Known(name)) => unit::argument_variable(&name),
            _ => Some("TF_CLI_ARGS".to_string()),
        };
        if let Some(name) = name {
            self.split.note_argument_variable(
                name,
                Arg::Unknown(unit::text(&node, self.source).to_string()),
            );
        }
    }
}

/// A .NET call that writes an archive, by [`PowerShellWalker::archive_parts`].
struct ArchiveCall<'n> {
    /// Whether it is an `Open` of `ZipFile` written out.
    ///
    /// An example is `[IO.Compression.ZipFile]::Open(…)`, which is no other
    /// open of a file. A dynamic type may be it, or another.
    judged: bool,
    /// The folder it reads, if the line shows which argument it is.
    source: Option<Node<'n>>,
    /// The archive `Open` reads, in every mode.
    read: Option<Node<'n>>,
    /// The archives it writes.
    targets: Vec<Node<'n>>,
}
