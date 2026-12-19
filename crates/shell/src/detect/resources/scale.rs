//! Scaling a workload down to nothing, which destroys it.
//!
//! The rules find a replica count of zero, or a dynamic one.

use super::args::{is_one_of, words, written};
use super::Say;
use super::Say::{Destroys, Safe, Unread};
use crate::programs::cloud_copies::gcloud_track;
use crate::unit::Arg;

/// What a count of replicas, instances or nodes is given.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Replicas {
    Zero,
    Other,
    Unread,
}

impl Replicas {
    /// Returns the riskier of two counts: a zero, then a dynamic one.
    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Zero, _) | (_, Self::Zero) => Self::Zero,
            (Self::Unread, _) | (_, Self::Unread) => Self::Unread,
            _ => Self::Other,
        }
    }
}

/// Returns the last count the line gives the option `name`.
///
/// Examples are `--replicas 0`, `--replicas=0`, and for a short one `-N0`
/// too. It is read before `--`, from the arguments that are not another
/// option's value. So in `--cache-dir --replicas=0` it is a directory.
pub(super) fn count_of(args: &[Arg], name: &str, values: &[&str]) -> Replicas {
    let short = name.len() == 2 && !name.starts_with("--");
    let mut found = Replicas::Other;
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        let text = written(arg);
        if arg.known() == Some("--") {
            break;
        }
        let joined = text
            .strip_prefix(name)
            .and_then(|rest| match rest.strip_prefix('=') {
                Some(value) => Some(value),
                None if short && !rest.is_empty() => Some(rest),
                None => None,
            });
        if text == name {
            found = count(args.get(at));
            at += 1;
        } else if let Some(value) = joined {
            found = match arg {
                Arg::Known(_) => count(Some(&Arg::Known(value.to_string()))),
                _ => Replicas::Unread,
            };
        } else if arg.known().is_some_and(|known| values.contains(&known)) {
            at += 1;
        }
    }
    found
}

fn count(value: Option<&Arg>) -> Replicas {
    match value {
        Some(arg) => match arg.known() {
            Some(text) => number(text.trim()),
            None => Replicas::Unread,
        },
        None => Replicas::Other,
    }
}

/// Returns what a count written out says.
///
/// kubectl reads it as Go's `strconv.ParseInt` with base 0 does: a sign,
/// then `0x`, `0o` or `0b`, or a leading `0` for octal, with `_` between
/// digits. So `0x0`, `0b0`, `0o0`, `0_0` and `00` are all zero. A plain
/// decimal is read as it is. Any other value is one the guard does not
/// read, which is not a count it can call safe.
fn number(text: &str) -> Replicas {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return if digits.bytes().all(|byte| byte == b'0') {
            Replicas::Zero
        } else {
            Replicas::Other
        };
    }
    if zero_in_base_zero(digits) {
        Replicas::Zero
    } else {
        Replicas::Unread
    }
}

/// Returns whether `digits` (no sign) is a zero that `ParseInt(…, 0, …)` takes.
///
/// Such a zero is a prefix, then only zeros and underscores. Each underscore comes
/// after a digit or the prefix, and none is last (Go's `underscoreOK`).
fn zero_in_base_zero(digits: &str) -> bool {
    let bytes = digits.as_bytes();
    let (body, mut after_digit) = match bytes {
        // Go reads a prefix only when a digit may follow it: `0x` is `0`
        // then a stray `x`.
        [b'0', prefix, rest @ ..]
            if !rest.is_empty() && matches!(prefix.to_ascii_lowercase(), b'b' | b'o' | b'x') =>
        {
            (rest, true)
        }
        [b'0', ..] => (bytes, false),
        _ => return false,
    };
    let mut underscore_last = false;
    for &byte in body {
        match byte {
            b'0' => {
                after_digit = true;
                underscore_last = false;
            }
            b'_' if after_digit && !underscore_last => underscore_last = true,
            _ => return false,
        }
    }
    after_digit && !underscore_last
}

const SCALES_TO_NOTHING: &str = "scales a workload down to nothing";

const SCALES_UNREAD: &str = "scales to a count only known when it runs";

/// Commands that set how many of a thing run.
///
/// Each has the CLI, the words of the command and the options that set the
/// count. A count of zero takes the service down as a delete would.
const SCALES: &[(&str, &[&str], &[&str])] = &[
    ("aws", &["ecs", "update-service"], &["--desired-count"]),
    (
        "aws",
        &["autoscaling", "set-desired-capacity"],
        &["--desired-capacity"],
    ),
    (
        "aws",
        &["autoscaling", "update-auto-scaling-group"],
        &["--desired-capacity", "--max-size"],
    ),
    ("az", &["vmss", "scale"], &["--new-capacity"]),
    ("az", &["aks", "scale"], &["--node-count", "-c"]),
    ("az", &["aks", "nodepool", "scale"], &["--node-count", "-c"]),
    (
        "gcloud",
        &["compute", "instance-groups", "managed", "resize"],
        &["--size"],
    ),
    (
        "gcloud",
        &["container", "clusters", "resize"],
        &["--num-nodes"],
    ),
    (
        "eksctl",
        &["scale", "nodegroup"],
        &["--nodes", "-N", "--nodes-max", "-M"],
    ),
];

/// Returns a count of zero, or a dynamic one, given to a [`SCALES`] command.
///
/// A release track of gcloud in front of a command changes nothing here.
pub(super) fn scaled<'a>(key: &str, args: &'a [Arg], values: &[&str]) -> Say<'a> {
    let words = words(args, values);
    let skip = gcloud_track(key, words.first().and_then(|word| word.known()));
    let words = words.get(skip..).unwrap_or_default();
    let mut found = Replicas::Other;
    for (cli, path, options) in SCALES {
        let named = *cli == key
            && words.len() >= path.len()
            && path
                .iter()
                .zip(words)
                .all(|(name, word)| word.known() == Some(*name));
        if named {
            for option in *options {
                found = found.or(count_of(args, option, values));
            }
        }
    }
    // The thing scaled is named by an option of each command's own
    // (`--service`, `-n`). Or it is an operand among option values the line
    // does not tell apart. So no target is shown.
    said_of(found, None)
}

/// Judges `fly scale count 0` and `fly scale count web=0 worker=2`.
///
/// The operand is the count of machines, for the app or for a process group.
pub(super) fn fly_scale<'a>(args: &'a [Arg], values: &[&str]) -> Say<'a> {
    let values: Vec<&str> = values.iter().chain(FLY_SCALE_VALUES).copied().collect();
    let words = words(args, &values);
    let scale = is_one_of(words.first().copied(), &["scale"])
        && is_one_of(words.get(1).copied(), &["count"]);
    if !scale {
        return Safe;
    }
    let mut found = Replicas::Other;
    for word in words.get(2..).unwrap_or_default() {
        let Some(text) = word.known() else {
            found = found.or(Replicas::Unread);
            continue;
        };
        // A process group's count, or the app's; the values of its own
        // options (`--max-per-region 0`) are not operands.
        let value = text.split_once('=').map_or(text, |(_, value)| value);
        if text.contains('=') || value.starts_with(|c: char| c.is_ascii_digit()) {
            found = found.or(number(value));
        }
    }
    said_of(found, None)
}

/// The options of `fly scale count` that take a value.
const FLY_SCALE_VALUES: &[&str] = &[
    "--max-per-region",
    "-r",
    "--region",
    "-g",
    "--process-group",
    "--from-snapshot",
    "--vm-size",
    "--vm-cpus",
    "--vm-cpu-kind",
    "--vm-memory",
    "--vm-gpus",
    "--vm-gpu-kind",
    "--wait-timeout",
];

/// Judges `heroku ps:scale web=0`, and also `scale` and `dyno:scale`.
///
/// Each operand is a count for a process type, `type=COUNT[:SIZE]`. It may
/// also be a change of it, `type+N` and `type-N`. A decrease may leave none,
/// which only shows when it runs.
pub(super) fn heroku_scale<'a>(args: &'a [Arg], values: &[&str]) -> Say<'a> {
    let words = words(args, values);
    if !is_one_of(words.first().copied(), &["ps:scale", "scale", "dyno:scale"]) {
        return Safe;
    }
    let mut found = Replicas::Other;
    for word in words.get(1..).unwrap_or_default() {
        let Some(text) = word.known() else {
            found = found.or(Replicas::Unread);
            continue;
        };
        if let Some((_, value)) = text.split_once('=') {
            let count = value.split(':').next().unwrap_or(value);
            found = found.or(number(count));
        } else if text.contains('-') {
            found = found.or(Replicas::Unread);
        }
    }
    said_of(found, None)
}

/// Returns what a count a scale command is given says.
fn said_of(found: Replicas, target: Option<&Arg>) -> Say<'_> {
    match found {
        Replicas::Zero => Destroys(SCALES_TO_NOTHING, target),
        Replicas::Unread => Unread(Some(SCALES_UNREAD)),
        Replicas::Other => Safe,
    }
}
