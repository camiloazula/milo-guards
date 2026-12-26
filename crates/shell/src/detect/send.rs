//! The rule about secrets leaving the machine.
//!
//! A secret leaves when it is sent to another machine: a key, a credential,
//! an `.env` file or the environment. It is sent by an upload, a copy to a
//! remote destination, or a pipeline that ends in a program that sends its
//! input.
//!
//! A secret is one of these:
//! - a file the path model calls sensitive (`~/.ssh`, `~/.aws`);
//! - an `.env` or `.envrc` file or a shell's history, anywhere;
//! - the whole environment;
//! - the GPG secret keys `gpg` exports;
//! - a file the line wrote from one of them.
//!
//! Reading one on this machine is nothing; only sending it is.

use std::borrow::Cow;
use std::collections::HashMap;

use self::secrets::Lookup;
use super::Checker;
use crate::located::Owned;
use crate::unit::{Arg, Stage, Unit};
use crate::Rule;

mod archives;
mod cloud_uploads;
mod copied_secrets;
mod copies;
mod descriptors;
mod echo;
mod secrets;
mod tables;
mod trace;
mod uploads;
mod web;

use copied_secrets::LineCopies;
use tables::NETWORK;
use trace::is_parameter;
pub(super) use uploads::native_web;
use uploads::uploads;
use web::takes_input;
pub(super) use web::wget_commands;

const ENVIRONMENT: &str = "your environment variables";
const DOTENV: &str = "an .env file";
const ENVRC: &str = "an .envrc file";
const HISTORY: &str = "your shell history";
const GPG: &str = "your GPG keys";
const HOME: &str = "your home directory";
/// A folder that holds the workspace, which may hold an `.env` file.
const WORKSPACE: &str = "your workspace";

/// The ends of an `.env` file's name that make it a template.
///
/// A template is committed with the code, such as `.env.example`.
const TEMPLATES: [&str; 4] = ["example", "sample", "template", "dist"];

/// The most times the line is followed again for files it wrote from a secret.
///
/// These files are written through what a command prints (see
/// [`Checker::trace_secrets`]). `k=$(cat a); echo "$k" > b` needs the line followed
/// again once `a` is known to hold a secret. A copy, a link, an archive and a
/// redirect of a file's contents are followed apart, to any depth, in each
/// pass. A line that still writes a new one after this many passes is
/// unreadable.
const MAX_PASSES: usize = 4;

/// The most names curl's own `{a,b}` lists expand one `curl -T` value into.
///
/// Past this, the value is taken as written.
const MAX_CURL_GLOB: usize = 256;

/// What a send of a dynamic path is called, on its way through a link.
const LOST: &str = "a path only known when it runs";

/// A secret found, as a reason says it and as the line wrote it.
#[derive(Debug, Clone)]
struct Hit {
    words: Cow<'static, str>,
    target: String,
    /// The argument of the line that names it, told by where it is in memory.
    ///
    /// It is told while the argument is there to be told (see
    /// [`Checker::add_finding_read_from`]). None when no argument of the line names it, or
    /// the one that does is a copy made to judge it.
    from: Option<Owned>,
}

/// Where the line reads secrets, and where what it reads goes.
///
/// It is kept by unit, as an index in the split.
#[derive(Debug, Default)]
pub(super) struct Flow {
    /// Whether the line has a unit that can send anything.
    ///
    /// When none can, nothing is followed and nothing is sent.
    active: bool,
    /// Whether the line wrote files from a secret further than [`MAX_PASSES`] follow.
    ///
    /// What it sends is then not known.
    unfollowed: bool,
    /// Whether a copy, move, link or archive names too many paths to follow.
    ///
    /// See [`copied_by`]. What it writes may then be any file in the place it
    /// writes to. So what the line sends is not known.
    unlisted: bool,
    /// A secret the unit itself reads.
    ///
    /// It is read from an argument that names one, the environment, a variable
    /// that holds one, or a file redirected onto it.
    own: Vec<Option<Hit>>,
    /// A secret read for the unit.
    ///
    /// It is read in a substitution, a here-document or a variable among its
    /// arguments.
    fed: Vec<Option<Hit>>,
    /// A secret redirected onto its input (`nc host 1 < ~/.ssh/id`).
    stdin: Vec<Option<Hit>>,
    /// Units whose output a redirect sends to the network
    /// (`> /dev/tcp/host/1`).
    to_network: Vec<bool>,
    /// Where each unit stands in a pipeline.
    ///
    /// It is its own stage, or the stage of the command whose script,
    /// substitution or `-exec` it runs for.
    stage_of: Vec<Option<Stage>>,
    /// For each pipeline, the first stage that reads a secret.
    ///
    /// A secret read in a pipeline that runs in a stage of another counts for
    /// that stage.
    stage: HashMap<usize, (usize, Hit)>,
    /// The stage of an outer pipeline that a pipeline runs in.
    parent: HashMap<usize, Stage>,
    /// The files the line writes from a secret, by their key.
    ///
    /// The key is [`crate::path::ShellResolver::file_key`]. Each file is that
    /// secret for the rest of the line.
    written: HashMap<String, Hit>,
    /// The first unit that sources a secret file (`source .env`), and what it holds.
    ///
    /// Every variable a later unit reads may be one it set.
    sourced: Option<(usize, Hit)>,
    /// Each unit that calls a function or an alias the line defines, by index.
    ///
    /// It holds what the call is given, and whether a body it may run sends.
    calls: HashMap<usize, SendingCall>,
}

/// A file the line copies, links, packs or redirects into another.
#[derive(Debug)]
struct Copy {
    /// The unit that copies it.
    at: usize,
    from: Arg,
    from_key: Option<String>,
    /// The key of the file it lands in, and that file as written.
    to: String,
    target: String,
    /// Whether a whole folder is copied: then the home folder counts as
    /// a secret.
    whole: bool,
    /// Whether the workspace, which may hold an `.env` file, counts too.
    ///
    /// It does for a whole folder copied with no exclude that leaves every secret
    /// out.
    workspace: bool,
}

/// A call of a function or an alias the line defines.
#[derive(Debug, Default)]
struct SendingCall {
    /// A secret the call names in its own words (`f .env`).
    ///
    /// A body that sends may send it (`f() { curl -T "$1" …; }`).
    given: Option<Hit>,
    /// Whether a body the call may run sends anything.
    ///
    /// It may send itself or by a call of its own. Then what the call is given,
    /// piped or redirected may leave.
    sends: bool,
}

impl Flow {
    fn own(&self, at: usize) -> Option<&Hit> {
        self.own.get(at).and_then(Option::as_ref)
    }

    fn fed(&self, at: usize) -> Option<&Hit> {
        self.fed.get(at).and_then(Option::as_ref)
    }

    fn stdin(&self, at: usize) -> Option<&Hit> {
        self.stdin.get(at).and_then(Option::as_ref)
    }

    fn stage_of(&self, at: usize) -> Option<Stage> {
        self.stage_of.get(at).copied().flatten()
    }

    /// Returns the secret that an earlier stage of the pipeline `stage` is in reads.
    ///
    /// It is also looked for in the pipeline that one runs in, and so on
    /// outwards. This is what a unit at `stage` is handed.
    fn piped(&self, mut stage: Stage) -> Option<&Hit> {
        loop {
            let read = self
                .stage
                .get(&stage.pipeline)
                .filter(|(first, _)| *first < stage.index);
            if let Some((_, hit)) = read {
                return Some(hit);
            }
            stage = *self.parent.get(&stage.pipeline)?;
        }
    }
}

impl Checker<'_> {
    /// Follows every secret the line reads, to the units that read or are handed one.
    ///
    /// A file the line writes from a secret holds it too. What it copies,
    /// links or packs from one is found from the copies the line makes, to
    /// any depth. The line is followed again with the files it wrote from what
    /// a command printed, until no new one is written. Past [`MAX_PASSES`]
    /// the flow is marked unfollowed.
    pub(super) fn trace_secrets(&self) -> Flow {
        if !self.can_send() {
            return Flow::default();
        }
        let LineCopies { copies, unlisted } = self.all_copies();
        let mut written = self.writes_with_copied_secrets(&copies, HashMap::new());
        let mut flow = self.trace_secrets_once(written.clone());
        for pass in 1..=MAX_PASSES {
            let before = written.len();
            for (key, hit) in self.secret_writes(&flow) {
                written.entry(key).or_insert(hit);
            }
            written = self.writes_with_copied_secrets(&copies, written);
            if written.len() == before {
                break;
            }
            if pass == MAX_PASSES {
                flow.unfollowed = true;
                break;
            }
            flow = self.trace_secrets_once(written.clone());
        }
        flow.unlisted = unlisted;
        flow
    }

    /// Notes that the line sends the secret `hit` off the machine.
    fn add_secret_sent(&mut self, hit: &Hit) {
        let reason = if hit.words == WORKSPACE {
            "sends your workspace off the machine, and it may hold an .env file".to_string()
        } else {
            format!("sends {} off the machine", hit.words)
        };
        self.add_finding_read_from(
            Rule::SendSecret,
            reason,
            &Arg::Known(hit.target.clone()),
            hit.from,
        );
    }

    /// Notes, once for the line, where the flow of secrets gave up.
    ///
    /// The flow gives up when the line writes a secret into files too many
    /// times, or names too many paths. The finding is the line's, whichever
    /// unit adds it first.
    fn add_flow_given_up(&mut self) {
        if self.secret_flow.unfollowed {
            self.secret_flow.unfollowed = false;
            self.add_line_finding(
                Rule::Unreadable,
                "writes a secret into files too many times to follow",
            );
        }
        if self.secret_flow.unlisted {
            self.secret_flow.unlisted = false;
            self.add_line_finding(Rule::Unreadable, "names too many paths to read");
        }
    }

    /// Judges a file named by a value that may be empty, as a secret sent.
    fn judge_emptied_names_sent(&mut self, unit: &Unit, key: &str) {
        if let Some(emptied) = Self::unit_with_empty_values_dropped(unit) {
            for file in uploads(&emptied, key) {
                if let Some(hit) = self.secret_named_by(
                    &emptied,
                    &file.arg,
                    Lookup {
                        home: false,
                        glob: file.word,
                    },
                ) {
                    self.add_secret_sent(&self.name_hit_as_written(unit, hit));
                }
            }
        }
    }

    /// Judges a secret sent away.
    ///
    /// The ways it is sent are:
    ///
    /// - an upload that names a file
    /// - a copy to another machine
    /// - a program that sends what it is piped or redirected
    /// - a sender handed one by a substitution
    pub(super) fn judge_secrets_sent(&mut self, at: usize, unit: &Unit, key: &str) {
        if !self.secret_flow.active {
            return;
        }
        self.add_flow_given_up();
        // A call of a function or an alias sends what it is given when its body
        // sends. A use of an alias with words of its own is followed by the
        // command it runs: the alias's last command with the words after its
        // own, judged as such.
        self.judge_sending_call(at);
        // A file named under a dynamic folder is sent by its name (`curl -T
        // "$PWD/.env"`).
        let named = self.unit_with_unknown_folders_named(unit);
        let unit: &Unit = &named;
        // A `for` over words written out sends each word instead of its
        // variable (`for f in ~/.ssh/id_rsa x; do curl -T "$f" …; done`). The
        // read rule reads it the same way.
        let enclosing: Vec<_> = self
            .split
            .loop_bindings()
            .iter()
            .filter(|binding| binding.units.contains(&at))
            .collect();
        let copies = crate::variable_values::substituted(unit, &enclosing).unwrap_or_default();
        self.judge_emptied_names_sent(unit, key);
        self.judge_uploads_sent(unit, key, &copies);
        if key == "sftp" {
            self.judge_sftp_batch(at, unit);
        }
        for unit in std::iter::once(unit).chain(&copies) {
            self.judge_remote_copy(unit, key);
        }
        let network = NETWORK.contains(&key);
        let to_network = self
            .secret_flow
            .to_network
            .get(at)
            .copied()
            .unwrap_or(false);
        self.judge_input_sent(at, unit, key, to_network);
        // `ls ~/.ssh/* | xargs -I{} curl -T {} url`: the names the stage
        // before lists are the files it is handed.
        if network
            && unit.args.contains(&Arg::Input)
            && unit.wrappers.iter().any(|wrapper| wrapper == "xargs")
        {
            let listed = self.pipeline_places(unit, &Arg::Input).places;
            let dotfiles = self.lists_dotfiles(unit);
            let hit = listed
                .iter()
                .find_map(|arg| self.listed_secret(unit, arg, Lookup::FILE, dotfiles));
            if let Some(hit) = hit {
                self.add_secret_sent(&hit);
            }
        }
        // `find . -exec curl -T {} url \;`: the file passed on is each one
        // `find` finds, a folder it passes on whole listed as for `xargs`.
        // The copiers judge it by where they copy to (see `Self::judge_remote_copy`).
        if network && !matches!(key, "scp" | "sftp" | "rsync" | "rclone") {
            let hit = unit
                .args
                .iter()
                .find_map(|arg| self.workspace_found_by_find(unit, arg));
            if let Some(hit) = hit {
                self.add_secret_sent(&hit);
            }
        }
        if network {
            if let Some(hit) = self.secret_flow.fed(at).cloned() {
                self.add_secret_sent(&hit);
            }
        }
    }

    /// Judges each file `unit` uploads, as a secret sent when it is one.
    ///
    /// That holds in `unit` and in each of its `copies`, with a loop's words
    /// put in. A dynamic file may be any secret.
    fn judge_uploads_sent(&mut self, unit: &Unit, key: &str, copies: &[Unit]) {
        for (index, unit) in std::iter::once(unit).chain(copies).enumerate() {
            for file in uploads(unit, key) {
                if let Some(hit) = self.secret_named_by(
                    unit,
                    &file.arg,
                    Lookup {
                        home: false,
                        glob: file.word,
                    },
                ) {
                    self.add_secret_sent(&hit);
                } else if matches!(key, "curl" | "wget")
                && file.arg.known().is_none()
                // The words a loop's variable takes are read in the
                // copies, and the words a function is called with in its
                // call.
                && (index > 0 || copies.is_empty())
                && !(unit.standing.repeated && is_parameter(file.arg.text()))
                {
                    // A dynamic file, or one the value of an `--expand-…`
                    // option names where it runs, to send: any of them may be a
                    // secret.
                    self.add_finding(
                        Rule::Unknown,
                        "sends a file only known when it runs",
                        Some(&file.arg),
                    );
                }
            }
        }
    }

    /// Judges what `unit` is given on its input, as sent when it sends its input.
    fn judge_input_sent(&mut self, at: usize, unit: &Unit, key: &str, to_network: bool) {
        let network = NETWORK.contains(&key);
        let sink =
            takes_input(unit, key) || to_network || (network && unit.args.contains(&Arg::Input));
        if sink {
            let piped = self
                .secret_flow
                .stage_of(at)
                .and_then(|stage| self.secret_flow.piped(stage));
            let own = if to_network {
                self.secret_flow.own(at).or(self.secret_flow.fed(at))
            } else {
                None
            };
            let hit = piped.or(self.secret_flow.stdin(at)).or(own).cloned();
            if let Some(hit) = hit {
                self.add_secret_sent(&hit);
            }
        }
    }

    /// Judges a call of a function or an alias whose body sends (see [`Self::trace_calls`]).
    ///
    /// A secret may leave when the call:
    /// - names it in its words (`f .env`, which the body reads as `$1`);
    /// - is handed it by a substitution or a variable;
    /// - has it piped in (`cat .env | f`);
    /// - has it redirected onto its input (`f < .env`).
    fn judge_sending_call(&mut self, at: usize) {
        let Some(call) = self.secret_flow.calls.get(&at).filter(|call| call.sends) else {
            return;
        };
        let hit = call
            .given
            .as_ref()
            .or_else(|| self.secret_flow.fed(at))
            .or_else(|| {
                self.secret_flow
                    .stage_of(at)
                    .and_then(|stage| self.secret_flow.piped(stage))
            })
            .or_else(|| self.secret_flow.stdin(at))
            .cloned();
        if let Some(hit) = hit {
            self.add_secret_sent(&hit);
        }
    }
}
