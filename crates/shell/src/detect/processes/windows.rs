//! Judges the commands that stop Windows processes.
//!
//! They are `taskkill`, `tskill`, `Stop-Process`, `wmic`, and a `Get-Process` listing that feeds a
//! stop.

use super::ProcessNames;
use crate::detect::regex;
use crate::detect::Checker;
use crate::powershell::{Param, Params};
use crate::unit::{Arg, Between, Unit};
use crate::{Rule, Shell};
use std::rc::Rc;

/// A `Get-Process` that starts a pipeline, and what each later stage does.
///
/// It holds its arguments, and what each later stage does to the processes.
/// The first of those stages is at `between[0]`.
pub(crate) struct Pipeline {
    pub(super) args: Vec<Arg>,
    between: Vec<Between>,
}

/// Lists the own parameters of `Stop-Process`.
const STOP_PROCESS: [Param; 7] = [
    Param::value("name", &["processname"]),
    Param::value("id", &[]),
    Param::value("inputobject", &[]),
    Param::switch("passthru", &[]),
    Param::switch("force", &[]),
    Param::switch("whatif", &["wi"]),
    Param::switch("confirm", &["cf"]),
];

/// Lists the own parameters of `Get-Process`.
const GET_PROCESS: [Param; 7] = [
    Param::value("name", &["processname"]),
    Param::value("id", &["pid"]),
    Param::value("inputobject", &[]),
    Param::value("computername", &["cn"]),
    Param::switch("module", &[]),
    Param::switch("fileversioninfo", &[]),
    Param::switch("includeusername", &[]),
];

impl Checker<'_> {
    /// Judges `taskkill /IM name`, `/FI "IMAGENAME eq name"` and `/FI "USERNAME eq me"`.
    pub(crate) fn judge_taskkill(&mut self, args: &[Arg]) {
        let mut iter = args.iter();
        let mut named = false;
        let mut filters = Vec::new();
        while let Some(arg) = iter.next() {
            let Some(text) = arg.known() else { continue };
            match text.to_ascii_lowercase().as_str() {
                "/im" | "-im" => {
                    if let Some(name) = iter.next() {
                        named = true;
                        self.judge_stop_named(name, ProcessNames::Wildcard);
                    }
                }
                // Stopping by id: the processes are named, and the id is
                // judged (see `judge_stop_id`).
                "/pid" | "-pid" => {
                    named = true;
                    if let Some(id) = iter.next() {
                        self.judge_stop_id(id);
                    }
                }
                "/fi" | "-fi" => filters.extend(iter.next()),
                _ => {}
            }
        }
        // A filter on the image name names the process; any other filter
        // narrows what it names.
        let named = named
            || filters.iter().any(|filter| {
                let mut words = filter.known().unwrap_or_default().split_whitespace();
                let field = words.next().map(str::to_ascii_lowercase);
                let operator = words.next().map(str::to_ascii_lowercase);
                matches!(
                    (field.as_deref(), operator.as_deref()),
                    (Some("imagename" | "pid"), Some("eq"))
                )
            });
        for filter in filters {
            self.judge_taskkill_filter(filter, named);
        }
    }

    /// Judges one `/FI` filter of `taskkill`.
    ///
    /// `named` says the line names the processes, which the filter then only
    /// narrows.
    fn judge_taskkill_filter(&mut self, filter: &Arg, named: bool) {
        let Some(text) = filter.known() else {
            if !named {
                self.add_finding(
                    Rule::StopUnknown,
                    "stops processes picked by a filter only known when it runs",
                    Some(filter),
                );
            }
            return;
        };
        let words: Vec<&str> = text.split_whitespace().collect();
        let field = words.first().map(|word| word.to_ascii_lowercase());
        let operator = words.get(1).map(|word| word.to_ascii_lowercase());
        let value = words
            .get(2..)
            .map(|rest| rest.join(" "))
            .unwrap_or_default();
        match (field.as_deref(), operator.as_deref()) {
            (Some("imagename"), Some("eq")) => {
                self.judge_stop_named(&Arg::Known(value), ProcessNames::Wildcard);
            }
            // `PID eq 1234` names one process, judged as `/PID 1234` is.
            (Some("pid"), Some("eq")) => self.judge_stop_id(&Arg::Known(value)),
            (Some("imagename"), Some(_)) => {
                self.add_finding(
                    Rule::StopSystem,
                    "stops every process but the ones it names",
                    Some(filter),
                );
            }
            (Some("username"), Some(_)) if !named => {
                self.add_finding(
                    Rule::StopSystem,
                    "stops every process of a user",
                    Some(filter),
                );
            }
            // The programs that hang: what `taskkill` is everyday for.
            (Some("status"), Some("eq")) if value.eq_ignore_ascii_case("not responding") => {}
            // Without a name or an id, whatever the filter picks is
            // stopped; with one, a filter only narrows what is named.
            _ if !named => {
                self.add_finding(
                    Rule::StopSystem,
                    "stops every process a filter picks",
                    Some(filter),
                );
            }
            _ => {}
        }
    }

    /// Judges `tskill name` and `tskill 1234 /a`.
    ///
    /// This Terminal Services program ends a process by its name or its id. It
    /// is judged as `taskkill /IM` and `taskkill /PID` are. Its options (`/a`,
    /// `/v`, `/server:name`, `/id:n`) start with a slash and name no process.
    pub(crate) fn judge_tskill(&mut self, args: &[Arg], shell: Shell) {
        for arg in args {
            match arg.known() {
                Some(text) if text.starts_with('/') => {}
                // In PowerShell a word that holds a variable is not the text
                // written, whatever the walker could read of it.
                Some(text) if expands(text, shell) => {
                    self.judge_stop_id(&Arg::Unknown(text.to_string()));
                }
                // A number is an id and any other word a name.
                Some(text) if !text.is_empty() && !text.bytes().all(|b| b.is_ascii_digit()) => {
                    self.judge_stop_named(arg, ProcessNames::Wildcard);
                }
                _ => self.judge_stop_id(arg),
            }
        }
    }

    /// Judges `Stop-Process -Name name`, and the processes a listing hands it.
    ///
    /// The listing is a `Get-Process`, and `Stop-Process` stops what it hands
    /// on. When the listing names none, that is every process.
    pub(crate) fn judge_stop_process(&mut self, unit: &Unit) {
        let params = Params::cmdlet(&unit.args, &STOP_PROCESS);
        let names = params.values(&["name"]);
        if !names.is_empty() {
            // `-Name a,b` gives the second name as a positional argument.
            let rest = params
                .positional
                .iter()
                .filter(|arg| arg.known().is_none_or(|text| text.parse::<u64>().is_err()));
            for name in names.into_iter().chain(rest.copied()) {
                self.judge_stop_named(name, ProcessNames::Wildcard);
            }
            return;
        }
        if params.has(&["id", "inputobject"]) || !params.positional.is_empty() {
            self.judge_stop_picked(unit, &params);
            return;
        }
        let Some(stage) = unit.stage.filter(|stage| stage.index > 0) else {
            return;
        };
        if !self.judge_if_get_process_starts(stage) {
            self.add_finding(
                Rule::StopUnknown,
                "stops processes only known when it runs",
                None,
            );
        }
    }

    /// Judges `Stop-Process` given processes by id or by object.
    ///
    /// See [`Self::judge_stop_process`].
    fn judge_stop_picked(&mut self, unit: &Unit, params: &Params<'_>) {
        // Picked by id or by object: judged by what they hold, which is a
        // listing written in the argument, or `$_` in a block that is a stage
        // after one. After a `Get-Process`, some values built on `$_` are
        // another process, which is dynamic. They are the ones that are not the
        // item or one of the process's own members (`$_.Parent`, `($_.Parent)`,
        // `$_ + 1`). After anything else, `$_` is not a process.
        let listed = unit.stage.is_some_and(|stage| {
            stage.index > 0 && self.process_pipeline(stage.pipeline).is_some()
        });
        if unit.unread_item && listed {
            self.add_finding(
                Rule::StopUnknown,
                "stops processes only known when it runs",
                None,
            );
        }
        for listing in &unit.listings {
            self.judge_get_process_listing(&listing.args, &listing.between);
        }
        // What is left is a process picked by an id, and it is judged as
        // `taskkill /PID` is. An id written out is a process the agent
        // picked, and any other value may be any process.
        let values: Vec<&Arg> = params
            .values(&["id", "inputobject"])
            .into_iter()
            .chain(params.positional.iter().copied())
            .collect();
        for value in &values {
            if **value != Arg::Input && !is_listed(unit, value) {
                self.judge_stop_id(value);
            }
        }
        if values.iter().any(|arg| **arg == Arg::Input) {
            let judged = unit
                .stage
                .filter(|stage| stage.index > 0)
                .is_some_and(|stage| self.judge_if_get_process_starts(stage));
            // The item of a block that does not follow a `Get-Process`
            // is not a process the guard can name.
            if !judged {
                self.add_finding(
                    Rule::StopUnknown,
                    "stops processes only known when it runs",
                    None,
                );
            }
        }
    }

    /// Judges `wmic process` given a command that stops processes.
    ///
    /// Examples are `wmic process where name="node.exe" call terminate` and `wmic process where
    /// processid=1234 delete`.
    ///
    /// They stop the processes the `where` clause picks, judged as `taskkill`
    /// judges a name and an id. A clause that is not one of those two
    /// comparisons (a `like`, a second condition), or no clause, picks dynamic
    /// processes. No clause is every process.
    pub(crate) fn judge_wmic_process(&mut self, args: &[Arg], shell: Shell) {
        let word = |arg: &Arg| arg.text().to_ascii_lowercase();
        if !args
            .iter()
            .any(|arg| matches!(word(arg).as_str(), "terminate" | "delete"))
        {
            return;
        }
        let Some(at) = args.iter().position(|arg| word(arg) == "where") else {
            self.add_finding(Rule::StopSystem, "stops every process", None);
            return;
        };
        let clause: Vec<&Arg> = args[at + 1..]
            .iter()
            .take_while(|arg| !matches!(word(arg).as_str(), "call" | "delete"))
            .collect();
        let unread = |this: &mut Self| {
            this.add_finding(
                Rule::StopUnknown,
                "stops processes picked by a filter only known when it runs",
                clause.first().copied(),
            );
        };
        // A bareword of PowerShell that holds a variable (`name=$n`) is
        // handed over as the text written, but is another text when it runs.
        if clause
            .iter()
            .any(|arg| arg.known().is_none_or(|text| expands(text, shell)))
        {
            unread(self);
            return;
        }
        let text: String = clause.iter().filter_map(|arg| arg.known()).collect();
        let text = text.replace(['"', '\''], "");
        match text.split_once('=') {
            Some((field, value))
                if !value.is_empty()
                    && !value.contains(['=', '%', '*', '?', ' '])
                    && field.eq_ignore_ascii_case("name") =>
            {
                self.judge_stop_named(&Arg::Known(value.to_string()), ProcessNames::Wildcard);
            }
            Some((field, value))
                if !value.is_empty() && field.eq_ignore_ascii_case("processid") =>
            {
                self.judge_stop_id(&Arg::Known(value.to_string()));
            }
            _ => unread(self),
        }
    }

    /// Judges `Invoke-CimMethod` and `Invoke-WmiMethod` calls that stop or start processes.
    ///
    /// `Invoke-CimMethod -MethodName Terminate` and `Invoke-WmiMethod -Name
    /// Terminate` stop the processes their instances are. Those come from a
    /// listing the guard does not follow. `Create` of the class
    /// `Win32_Process` (or `CIM_Process`) starts the command line it is given,
    /// as `wmic process call create` does.
    pub(crate) fn judge_wmi_method(&mut self, args: &[Arg]) {
        let named = |name: &str| {
            args.iter().any(|arg| {
                arg.known()
                    .is_some_and(|text| text.eq_ignore_ascii_case(name))
            })
        };
        if (named("win32_process") || named("cim_process")) && named("create") {
            self.add_finding(Rule::Unknown, "starts a program through WMI", None);
        }
        if let Some(method) = args.iter().find(|arg| {
            arg.known()
                .is_some_and(|text| text.eq_ignore_ascii_case("terminate"))
        }) {
            self.add_finding(
                Rule::StopUnknown,
                "stops processes through a WMI method, picked only when it runs",
                Some(method),
            );
        }
    }

    /// Judges one process id a stop is given (`Stop-Process -Id`, `taskkill /PID`).
    ///
    /// An id written out in digits is a process the agent picked. The
    /// exceptions are ids `kill` already refuses to take lightly:
    /// - 0 is the caller's own process group, where PowerShell runs on Linux
    ///   and macOS, as `kill 0`;
    /// - 1 is the first process of the system.
    ///
    /// `$PID` is the shell that runs the line. Any other value is dynamic and
    /// may be any process, those included. That covers a variable, a
    /// substitution, a file's text, another cmdlet's listing, and a word that
    /// is not a number.
    fn judge_stop_id(&mut self, id: &Arg) {
        let read = match id {
            Arg::Known(text) => {
                let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
                match text.parse::<u64>() {
                    Ok(0) if digits => {
                        self.add_finding(
                            Rule::StopSystem,
                            "stops every process in its own group",
                            Some(id),
                        );
                        return;
                    }
                    Ok(1) if digits => {
                        self.add_finding(
                            Rule::StopSystem,
                            "stops the system's first process",
                            Some(id),
                        );
                        return;
                    }
                    Ok(_) => digits,
                    Err(_) => false,
                }
            }
            Arg::Unknown(text) => matches!(text.to_ascii_lowercase().as_str(), "$pid" | "${pid}"),
            Arg::Template { .. } | Arg::Input | Arg::Null => false,
        };
        if !read {
            self.add_finding(
                Rule::StopUnknown,
                "stops processes only known when it runs",
                Some(id),
            );
        }
    }

    /// Judges the `Get-Process` that starts the pipeline a stage is in, if one does.
    ///
    /// What stands between it and the stage is judged with it. It returns
    /// whether the pipeline starts with a `Get-Process`.
    fn judge_if_get_process_starts(&mut self, stage: crate::unit::Stage) -> bool {
        let Some(pipeline) = self.process_pipeline(stage.pipeline) else {
            return false;
        };
        let before = stage.index.saturating_sub(1).min(pipeline.between.len());
        self.judge_get_process_listing(&pipeline.args, &pipeline.between[..before]);
        true
    }

    /// Returns the `Get-Process` that starts a pipeline, when one does.
    ///
    /// It comes with what each later stage does to what it lists. It is worked
    /// out once for the whole pipeline, so a long one is read in linear time.
    fn process_pipeline(&mut self, id: usize) -> Option<Rc<Pipeline>> {
        if let Some(known) = self.pipeline_index.kept_get_process(id) {
            return known.clone();
        }
        let at = |index: usize| {
            self.pipeline_index
                .first_unit_at((id, index))
                .and_then(|first| self.split.unit(first))
        };
        let stages = self.pipeline_index.length(id);
        let pipeline = at(0)
            .filter(|first| first.key().as_deref() == Some("get-process"))
            .map(|first| {
                Rc::new(Pipeline {
                    args: first.args.clone(),
                    between: (1..stages)
                        .map(|index| at(index).map_or(Between::Other, between))
                        .collect(),
                })
            });
        self.pipeline_index.keep_get_process(id, pipeline.clone());
        pipeline
    }

    /// Judges what `Get-Process` lists, as a `Stop-Process` after it stops it.
    ///
    /// The stages between the two may narrow what is listed.
    fn judge_get_process_listing(&mut self, listing: &[Arg], between: &[Between]) {
        // A stage that may pass on processes the listing did not.
        if between.iter().any(|stage| matches!(stage, Between::Other)) {
            self.add_finding(
                Rule::StopUnknown,
                "stops processes only known when it runs",
                None,
            );
            return;
        }
        let params = Params::cmdlet(listing, &GET_PROCESS);
        let by_id = params.has(&["id", "inputobject"]);
        let mut names = params.values(&["name"]);
        // After `-Id`, the words of a list (`-Id 1234, 5678`) are ids.
        if !by_id {
            names.extend(params.positional.iter().copied());
        }
        // Named by the listing: what follows can only narrow it.
        if !names.is_empty() {
            for name in names {
                self.judge_stop_named(name, ProcessNames::Wildcard);
            }
            return;
        }
        // Picked by id or by object: the values are judged as `Stop-Process`
        // judges them.
        if by_id {
            for value in params
                .values(&["id", "inputobject"])
                .into_iter()
                .chain(params.positional.iter().copied())
            {
                self.judge_stop_id(value);
            }
            return;
        }
        if between.is_empty() {
            self.add_finding(Rule::StopSystem, "stops every process", None);
            return;
        }
        // Every process, narrowed: by a name that a filter spells out, or by
        // one the guard cannot read.
        let mut read = false;
        for stage in between {
            if let Between::Where(args) = stage {
                if let Some((name, kind)) = filter_name(args) {
                    read = true;
                    self.judge_stop_named(name, kind);
                }
            }
        }
        if !read {
            self.add_finding(
                Rule::StopUnknown,
                "stops processes picked by a filter only known when it runs",
                None,
            );
        }
    }
}

/// Returns whether a PowerShell word is text with a variable or an escape in it.
///
/// Examples are `name=$n`, `name=$env:P` and a backtick. Such a bareword is
/// read by the walker as written, and its value is dynamic. cmd and POSIX
/// shells read a `$` as it is written.
fn expands(text: &str, shell: Shell) -> bool {
    shell == Shell::PowerShell && text.contains(['$', '`'])
}

/// Returns whether an argument of a `Stop-Process` holds a `Get-Process` listing.
///
/// The listing rules judge such a listing.
fn is_listed(unit: &Unit, arg: &Arg) -> bool {
    unit.args
        .iter()
        .position(|candidate| std::ptr::eq(candidate, arg))
        .is_some_and(|at| unit.listed(at))
}

/// Returns what a stage between a listing and a stop does to the processes.
fn between(unit: &Unit) -> Between {
    match unit.key().as_deref() {
        Some("where-object") => Between::Where(unit.args.clone()),
        Some("select-object" | "select") => Between::select(&unit.args),
        Some("sort-object" | "sort") => Between::Narrows,
        _ => Between::Other,
    }
}

/// Returns the name a `Where-Object` stage picks processes by, and how it reads it.
///
/// It returns one only when the stage is a comparison of `Name` or `ProcessName`
/// with `-eq`, `-like` or `-match`. Examples are `Where-Object Name -eq
/// node` and `-Property ProcessName -Like -Value 'node*'`. The splitter
/// reads a block of the same into this form. A name `-match` is given is a
/// pattern searched for in each name, as `pkill` reads it. So `-match
/// 'node'` is taken as `-like '*node*'`.
fn filter_name(args: &[Arg]) -> Option<(&Arg, ProcessNames)> {
    let mut property = None;
    let mut value = None;
    let mut positional = Vec::new();
    let mut compares = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(name) = arg
            .known()
            .and_then(|text| text.strip_prefix('-'))
            .filter(|name| name.starts_with(|c: char| c.is_ascii_alphabetic()))
        else {
            positional.push(arg);
            continue;
        };
        let name = name.trim_end_matches(':').to_ascii_lowercase();
        let abbreviates = |full: &str| name.len() >= 3 && full.starts_with(name.as_str());
        match name.as_str() {
            "eq" | "ieq" | "ceq" | "like" | "ilike" | "clike" => {
                if compares
                    .replace(ProcessNames::Wildcard)
                    .is_some_and(|kind| kind != ProcessNames::Wildcard)
                {
                    return None;
                }
            }
            // The riskier reading of the case: `-cmatch` too is searched as
            // if it ignored it.
            "match" | "imatch" | "cmatch" => {
                let regex = ProcessNames::Regex {
                    exact: false,
                    ignore_case: true,
                    full: false,
                    dotnet: true,
                };
                if compares.replace(regex).is_some_and(|kind| kind != regex) {
                    return None;
                }
            }
            _ if abbreviates("property") => property = iter.next(),
            _ if abbreviates("value") => value = iter.next(),
            _ if abbreviates("filterscript") => {}
            _ => return None,
        }
    }
    let mut positional = positional.into_iter();
    let property = property.or_else(|| positional.next())?;
    let value = value.or_else(|| positional.next())?;
    let property = property.known()?.to_ascii_lowercase();
    let kind = compares?;
    // A `-match` pattern is a .NET expression, read here only in the POSIX
    // subset. One that uses more is not read (a lookaround, an option, `\x6f`,
    // `\p{L}`, `\k<n>`), and the filter is any other.
    let dotnet =
        matches!(kind, ProcessNames::Regex { .. }) && value.known().is_some_and(regex::dotnet_only);
    (positional.next().is_none()
        && !dotnet
        && matches!(property.as_str(), "name" | "processname")
        && value.known().is_some())
    .then_some((value, kind))
}
