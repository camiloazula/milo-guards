//! Stopping and disabling services: `systemctl`, `service`, init scripts, the other init
//! systems and `launchctl`.

use super::options::{
    first_word, getopt_operands, getopt_walk, has_long, is_option, may_be_option, short_options,
    FirstOperand,
};
use super::units::{
    disables, holds_sessions, holds_system, is_everyday_target, is_pattern, is_protecting_label,
    is_runlevel_folder, is_stopping_target, linked_name, may_protect, protects, stops, sv_stops,
    unit_name, INIT_FOLDERS, PROTECTORS, SESSION_UNITS, SYSTEM_SLICES,
};
use super::valued::{SYSTEMCTL_LONG, SYSTEMCTL_SHORT};
use super::{literal_start, services};
use crate::detect::processes::{
    is_system_label, is_system_unit, unit_pattern_matches, unit_pattern_stops_system,
};
use crate::detect::{script_operand, Checker};
use crate::launch::{dashed_options, is_shell};
use crate::path::Access;
use crate::unit::{has_flag, operands, Arg, Unit};
use crate::{Rule, Shell};

/// Where a program named without a folder is looked up.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BareName {
    /// On `PATH`, as a program, or a script `.` and `source` read, is.
    OnPath,
    /// In the working folder, as a script a shell is given is.
    InWorkingFolder,
}

impl Checker<'_> {
    /// Judges what `systemctl` changes about the services the system runs.
    ///
    /// - `disable` and `mask` change which services the system runs.
    /// - `stop` of a unit that protects the machine turns that protection off.
    /// - `isolate`, `set-default` to a target that is not an everyday one,
    ///   and `preset-all` change many units at once.
    /// - `edit`, `revert` and `preset` of a protecting unit change how it
    ///   runs.
    ///
    /// Stopping any other unit is everyday work (`stop docker`), and `--user`
    /// units are the user's own.
    #[allow(
        clippy::too_many_lines,
        reason = "a table of systemctl commands, one arm each"
    )]
    pub(super) fn judge_systemctl(&mut self, args: &[Arg]) {
        let walk = getopt_walk(args, SYSTEMCTL_SHORT, &SYSTEMCTL_LONG);
        let mut user = false;
        for name in &walk.longs {
            if is_option(name, "user", 2) {
                user = true;
            } else if is_option(name, "system", 2) || is_option(name, "global", 1) {
                user = false;
            }
        }
        // A dynamic argument may be `--system`, after `--user`.
        if user && !walk.unknown {
            return;
        }
        let words = walk.operands;
        let units = words.get(1..).unwrap_or_default();
        match first_word(&words) {
            FirstOperand::Missing => {}
            FirstOperand::Unknown => self.add_finding(
                Rule::SystemSettings,
                "changes a system service only known when it runs",
                None,
            ),
            FirstOperand::Is(sub) => match sub.as_str() {
                "disable" | "mask" => self.add_finding(
                    Rule::SystemSettings,
                    if sub == "mask" {
                        "masks a system service"
                    } else {
                        "disables a system service"
                    },
                    words.get(1).copied(),
                ),
                // `kill` sends SIGTERM unless told otherwise, which ends a
                // daemon as `stop` does.
                "stop" | "kill" => {
                    let verb = if sub == "kill" { "kills" } else { "stops" };
                    for unit in units {
                        self.judge_stop_service(verb, unit);
                    }
                }
                // `isolate` starts the target and stops every unit the target
                // does not want. A target that shuts the computer down or
                // leaves a rescue shell stops the system, as `systemctl
                // poweroff` and `rescue` do. Without a target it is an error.
                "isolate" => {
                    let Some(target) = words.get(1).copied() else {
                        return;
                    };
                    let target = Some(target);
                    if target.and_then(Arg::known).is_some_and(is_stopping_target) {
                        self.add_finding(
                            Rule::StopSystem,
                            "shuts the computer down or restarts it",
                            target,
                        );
                    }
                    self.add_finding(
                        Rule::SystemSettings,
                        "changes which services the system runs",
                        target,
                    );
                }
                "set-default" => {
                    if let Some(target) = words.get(1) {
                        if !target.known().is_some_and(is_everyday_target) {
                            self.add_finding(
                                Rule::SystemSettings,
                                "changes what the system starts at boot",
                                Some(target),
                            );
                        }
                    }
                }
                "preset-all" => self.add_finding(
                    Rule::SystemSettings,
                    "changes which services the system runs",
                    None,
                ),
                "edit" | "revert" | "preset" => {
                    for unit in units {
                        let protecting = unit.known().is_none_or(may_protect);
                        if protecting {
                            self.add_finding(
                                Rule::SystemSettings,
                                "changes a service that protects the system",
                                Some(unit),
                            );
                        }
                    }
                }
                _ => {}
            },
        }
    }

    /// Judges one service a stop names.
    ///
    /// Some stops end what a unit serves: a unit that runs a process the system
    /// needs (`systemd-logind`), and a unit the sessions or systemd run in
    /// (`user.slice`, `session-3.scope`). Some turn a protection off: stopping
    /// a unit that protects the machine, a slice that holds every system
    /// service (`system.slice`), or a dynamic one.
    ///
    /// A pattern (`firewall*`, `*.slice`, `/etc/service/*`) is tested against
    /// the names of them all. `systemctl` matches it against the loaded
    /// units, and the shell expands it against the files. Any other is
    /// everyday work (`docker*`).
    pub(super) fn judge_stop_service(&mut self, verb: &str, unit: &Arg) {
        match unit.known() {
            Some(name) if is_pattern(name) => {
                if unit_pattern_matches(name, &PROTECTORS)
                    || unit_pattern_matches(name, &SYSTEM_SLICES)
                {
                    self.add_finding(
                        Rule::SystemSettings,
                        format!("{verb} services that may protect the system"),
                        Some(unit),
                    );
                } else if unit_pattern_stops_system(name)
                    || unit_pattern_matches(name, &SESSION_UNITS)
                {
                    self.add_finding(
                        Rule::StopSystem,
                        format!("{verb} services the system may need"),
                        Some(unit),
                    );
                }
            }
            Some(name) if holds_system(name) => self.add_finding(
                Rule::SystemSettings,
                format!("{verb} every system service"),
                Some(unit),
            ),
            Some(name) if holds_sessions(name) => self.add_finding(
                Rule::StopSystem,
                format!("{verb} what the system or a session runs in"),
                Some(unit),
            ),
            Some(name) if is_system_unit(unit_name(name)) => self.add_finding(
                Rule::StopSystem,
                format!("{verb} a process the system needs"),
                Some(unit),
            ),
            Some(name) if !protects(name) => {}
            _ => self.add_finding(
                Rule::SystemSettings,
                format!("{verb} a service that protects the system"),
                Some(unit),
            ),
        }
    }

    /// Judges one service an init system takes out of what starts at boot.
    ///
    /// It is what `systemctl disable` does.
    pub(super) fn judge_disable_service(&mut self, unit: Option<&Arg>) {
        self.add_finding(Rule::SystemSettings, "disables a system service", unit);
    }

    /// Judges `service name action`, and `invoke-rc.d name action` the same way.
    ///
    /// It is `systemctl stop` when the action stops the service ([`stops`]).
    /// `invoke-rc.d` is Debian's way for package scripts.
    ///
    /// A dynamic action may be `stop`. A dynamic name may protect the machine.
    /// `shorts` are the options that take a value (`-j jail`, `-jjail`).
    ///
    /// A dynamic word before the name may be an option, and the word after it
    /// its value. So the name and the action may be the words after either
    /// (`service $opt sshd onedisable`).
    pub(super) fn judge_service(&mut self, args: &[Arg], shorts: &str) {
        let words = getopt_operands(args, shorts, &[]);
        let unknown_option = |arg: &Arg| arg.known().is_none() && may_be_option(arg);
        let mut at = 0;
        while let (Some(name), Some(action)) = (words.get(at), words.get(at + 1)) {
            self.judge_service_action(name, action);
            let shifts = unknown_option(name)
                || at
                    .checked_sub(1)
                    .is_some_and(|before| unknown_option(words[before]));
            if !shifts {
                break;
            }
            at += 1;
        }
    }

    /// Judges the `action` of `service`, `invoke-rc.d` or an init script on the
    /// service `name`.
    ///
    /// - A stop ([`stops`]) is `systemctl stop`.
    /// - A disable ([`disables`]) is `systemctl disable`.
    /// - A dynamic action may be either.
    fn judge_service_action(&mut self, name: &Arg, action: &Arg) {
        match action.known() {
            None => {
                let before = self.found.len();
                self.judge_stop_service("stops", name);
                // A stop of a service that protects the machine already
                // says what a disable of it would.
                if !self.found[before..]
                    .iter()
                    .any(|finding| finding.rule == Rule::SystemSettings)
                {
                    self.add_finding(Rule::SystemSettings, services::UNKNOWN_VERB, Some(name));
                }
            }
            Some(action) if stops(action) => self.judge_stop_service("stops", name),
            Some(action) if disables(action) => self.judge_disable_service(Some(name)),
            Some(_) => {}
        }
    }

    /// Returns the service a folder of runit or s6 names (`/etc/service/sshd`).
    ///
    /// It is the word as written, unless it names the folder from inside it
    /// (`.`, `..`, `sshd/.`). Then it is the last part of the folder that lands
    /// in from where the line is. A folder whose place is dynamic is a dynamic
    /// service.
    pub(super) fn service_folder(&self, unit: &Unit, folder: &Arg) -> Arg {
        let Some(text) = folder.known() else {
            return folder.clone();
        };
        let trimmed = text.trim_end_matches('/');
        let last = trimmed.rsplit('/').next().unwrap_or(trimmed);
        if !matches!(last, "." | "..") {
            return folder.clone();
        }
        self.resolver
            .file_key(unit.dir.as_deref(), folder, unit.shell)
            .and_then(|key| {
                let path = key.split_once('|').map_or("", |(_, path)| path);
                let name = path.rsplit('/').next().unwrap_or(path);
                (!name.is_empty()).then(|| Arg::Known(name.to_string()))
            })
            .unwrap_or_else(|| Arg::Unknown(text.to_string()))
    }

    /// Judges a script a shell runs or the line sources, as a program.
    ///
    /// Examples are `sh /etc/init.d/ufw stop` and `bash -x …`. The script is read
    /// as the program it runs. So is a script the line sources
    /// (`. /etc/init.d/ufw stop`, `source …`). The operands after the script are
    /// its own.
    pub(super) fn judge_init_script_run(&mut self, unit: &Unit, key: &str) {
        let args = unit.args.as_slice();
        let sourced = unit.shell == Shell::Posix && matches!(key, "source" | ".");
        if !sourced && !is_shell(key) {
            return;
        }
        // (A program a `-c` string starts is no word of the line.)
        let Some(std::borrow::Cow::Borrowed(script)) = script_operand(key, args, unit.shell) else {
            return;
        };
        let Some(at) = args.iter().position(|arg| std::ptr::eq(arg, script)) else {
            return;
        };
        // `-c` runs its operand as a line of its own, and no script. That line
        // is taken as one. Bash's `-rcfile` is an option of its own, not a
        // cluster of flags.
        let dashed = dashed_options(key, &args[..at]);
        let command = args[..at].iter().enumerate().any(|(at, arg)| {
            !dashed.contains(&at) && has_flag(std::slice::from_ref(arg), Some('c'), None)
        });
        if !command {
            // A shell reads a script named without a folder from the
            // working folder; `.` and `source` look it up on `PATH` first.
            let bare = if sourced {
                BareName::OnPath
            } else {
                BareName::InWorkingFolder
            };
            self.judge_init_script(unit, script, &args[at + 1..], bare);
        }
    }

    /// Judges a program run from an init script folder as the service of its name.
    ///
    /// Examples are `/etc/init.d/ufw stop` and `/etc/rc.d/pf stop`. Its first
    /// operand is the action, as in `service ufw stop`. One run from a runlevel
    /// folder is the service its link names (`/etc/rc2.d/K01ufw stop`). The
    /// program is placed where it lands, so `cd /etc/init.d && ./ufw stop` is
    /// the same.
    ///
    /// `bare` says where a name without a folder is looked up.
    pub(super) fn judge_init_script(
        &mut self,
        unit: &Unit,
        program: &Arg,
        args: &[Arg],
        bare: BareName,
    ) {
        let Some(text) = program.known() else {
            return;
        };
        // A program named without a folder is looked up on `PATH`, never
        // here.
        if bare == BareName::OnPath && !text.contains('/') {
            return;
        }
        let Some(key) = self
            .resolver
            .file_key(unit.dir.as_deref(), program, unit.shell)
        else {
            return;
        };
        let Some((folder, name)) = key
            .strip_prefix("/|")
            .and_then(|path| path.rsplit_once('/'))
        else {
            return;
        };
        let name = if INIT_FOLDERS
            .iter()
            .any(|init| init.eq_ignore_ascii_case(folder))
        {
            name
        } else if is_runlevel_folder(folder) {
            linked_name(name)
        } else {
            return;
        };
        let words = operands(args, &[]);
        let Some(action) = words.first() else {
            return;
        };
        self.judge_service_action(&Arg::Known(name.to_string()), action);
    }

    /// Judges `rc-service name command`, `OpenRC`'s `service`.
    ///
    /// `-e` and `-r` take a service name. `-U` (`--user`) runs the user's own
    /// services, as `systemctl --user` does.
    pub(super) fn judge_rc_service(&mut self, args: &[Arg]) {
        if has_flag(args, Some('U'), Some("user")) {
            return;
        }
        let words = operands(args, &["-e", "--exists", "-r", "--resolve"]);
        let (Some(name), Some(action)) = (words.first(), words.get(1)) else {
            return;
        };
        if action.known().is_none_or(stops) {
            self.judge_stop_service("stops", name);
        }
    }

    /// Judges `rc-update del name [runlevel]`, which takes a service out of a runlevel.
    pub(super) fn judge_rc_update(&mut self, args: &[Arg]) {
        let words = operands(args, &[]);
        match first_word(&words) {
            FirstOperand::Missing => {}
            FirstOperand::Unknown => self.judge_disable_service(words.get(1).copied()),
            FirstOperand::Is(verb) => {
                if matches!(verb.as_str(), "del" | "delete") {
                    self.judge_disable_service(words.get(1).copied());
                }
            }
        }
    }

    /// Judges `update-rc.d name disable|remove`, which stops a service starting at boot.
    ///
    /// So does the legacy `update-rc.d name stop NN runlevel... .` for a
    /// runlevel the system runs in ([`services::legacy_stops`]).
    pub(super) fn judge_update_rc(&mut self, args: &[Arg]) {
        let words = operands(args, &[]);
        let Some(action) = words.get(1) else { return };
        let disables = match action.known().map(str::to_ascii_lowercase) {
            None => true,
            Some(action) => match action.as_str() {
                "disable" | "remove" => true,
                "start" | "stop" => services::legacy_stops(&words[1..]),
                _ => false,
            },
        };
        if disables {
            self.judge_disable_service(words.first().copied());
        }
    }

    /// Judges `chkconfig name off` and `chkconfig --del name` (`-d` on SUSE).
    ///
    /// Both take a service out of what starts at boot. `--level` takes the
    /// runlevels.
    pub(super) fn judge_chkconfig(&mut self, args: &[Arg]) {
        let words = operands(args, &["--level"]);
        if has_long(args, "del", 3) || has_flag(args, Some('d'), None) {
            self.judge_disable_service(words.first().copied());
            return;
        }
        let Some(state) = words.get(1) else { return };
        if state
            .known()
            .is_none_or(|state| state.eq_ignore_ascii_case("off"))
        {
            self.judge_disable_service(words.first().copied());
        }
    }

    /// Judges runit's `sv command service...`.
    ///
    /// A command that takes the service down ([`sv_stops`]) is a stop of each
    /// one. Each is named as its folder is ([`Checker::service_folder`]). `-w`
    /// takes a number of seconds.
    pub(super) fn judge_sv(&mut self, unit: &Unit) {
        let words = operands(&unit.args, &["-w"]);
        let Some(command) = words.first() else { return };
        if command.known().is_none_or(sv_stops) {
            for service in &words[1..] {
                let service = self.service_folder(unit, service);
                self.judge_stop_service("stops", &service);
            }
        }
    }

    /// Judges the `launchctl` commands that take a service away from the system.
    ///
    /// They are `bootout`, `unload`, `remove` and `disable`.
    ///
    /// The one thing taken as the user's own is a plist inside the workspace,
    /// which the workspace installed.
    pub(super) fn judge_launchctl(&mut self, unit: &Unit) {
        let words = operands(&unit.args, &["-S", "-D"]);
        let sub = match first_word(&words) {
            FirstOperand::Missing => return,
            FirstOperand::Is(sub) => sub,
            FirstOperand::Unknown => {
                self.add_finding(
                    Rule::SystemSettings,
                    "changes a system service only known when it runs",
                    None,
                );
                return;
            }
        };
        let rest = &words[1..];
        // `kill signal target` and `stop label` end the process of a service.
        // The target is the last operand.
        //
        // - A service the system needs is `stop_system`.
        // - One that protects the machine is `system_settings`.
        // - A dynamic one is `stop_unknown`.
        if matches!(sub.as_str(), "kill" | "stop") {
            self.judge_launchctl_stops(rest);
            return;
        }
        if self.judge_if_launchctl_defaults(&sub, rest) {
            return;
        }
        let Some(paths) = self.launchctl_paths(unit, &sub, rest) else {
            return;
        };
        let own = !paths.is_empty()
            && paths.iter().all(|path| {
                self.landing_of(unit.shell, unit.scope(), path, Access::Item)
                    .harmless()
            });
        if !(own || sub == "unload" && paths.is_empty()) {
            self.add_finding(
                Rule::SystemSettings,
                "removes a service the system runs",
                paths.first().copied(),
            );
        }
    }

    /// Returns the plists or labels `launchctl` `sub` takes away.
    ///
    /// They are given when they decide whether it is safe. It is `None` when
    /// `sub` was already judged.
    fn launchctl_paths<'w, 'a>(
        &mut self,
        unit: &Unit,
        sub: &str,
        rest: &'w [&'a Arg],
    ) -> Option<&'w [&'a Arg]> {
        let paths: &[&Arg] = match sub {
            // `-D domain` unloads every plist in that search path.
            "unload" => {
                if short_options(&unit.args, "SD")
                    .iter()
                    .any(|(letter, _)| *letter == 'D')
                {
                    self.add_finding(
                        Rule::SystemSettings,
                        "removes a service the system runs",
                        None,
                    );
                    return None;
                }
                rest
            }
            // The first operand is the domain: `system`, `gui/501`. A dynamic
            // one is a user's when its known start says so (`gui/$UID`).
            "bootout" => {
                if launchctl_domain_is_system(rest) {
                    &[]
                } else {
                    &rest[1..]
                }
            }
            "remove" | "disable" => {
                self.add_finding(
                    Rule::SystemSettings,
                    "removes a service the system runs",
                    None,
                );
                return None;
            }
            _ => return None,
        };
        Some(paths)
    }

    /// Judges a `launchctl` command `sub` if it sets launchd's start settings.
    ///
    /// Those settings are what launchd starts every service or process with. It
    /// returns whether `sub` is such a command.
    fn judge_if_launchctl_defaults(&mut self, sub: &str, rest: &[&Arg]) -> bool {
        // `config system|user KEY VALUE` sets what launchd starts every
        // service with, for good.
        if sub == "config" {
            if !rest.is_empty() {
                self.add_finding(
                    Rule::SystemSettings,
                    "changes how the system starts services",
                    None,
                );
            }
            return true;
        }
        // `setenv NAME VALUE` and `unsetenv NAME` change what launchd gives
        // every process it starts for the user, from then on.
        if matches!(sub, "setenv" | "unsetenv") {
            if !rest.is_empty() {
                self.add_finding(
                    Rule::SystemSettings,
                    "changes environment variables of the user's later sessions",
                    None,
                );
            }
            return true;
        }
        false
    }

    /// Judges `kill signal target` and `stop label`, which end the process of a service.
    fn judge_launchctl_stops(&mut self, rest: &[&Arg]) {
        match rest.last().map(|target| (target, target.known())) {
            Some((target, Some(label))) if is_system_label(label) => self.add_finding(
                Rule::StopSystem,
                "stops a process the system needs",
                Some(target),
            ),
            // A daemon that protects the machine: stopping it is a
            // bootout of it.
            Some((target, Some(label))) if is_protecting_label(label) => self.add_finding(
                Rule::SystemSettings,
                "stops a service that protects the system",
                Some(target),
            ),
            Some((target, None)) => self.add_finding(
                Rule::StopUnknown,
                "stops a service only known when it runs",
                Some(target),
            ),
            _ => {}
        }
    }
}

/// Returns whether the domain a `bootout` names is the system's.
///
/// The domain is the first operand: `system`, not `gui/501`.
///
/// A dynamic one is a user's when its known start says so (`gui/$UID`).
fn launchctl_domain_is_system(rest: &[&Arg]) -> bool {
    rest.first().is_none_or(|domain| {
        domain.known().map_or_else(
            || {
                let start = literal_start(domain);
                !(start.starts_with("gui/") || start.starts_with("user/"))
            },
            |text| text.starts_with("system"),
        )
    })
}
