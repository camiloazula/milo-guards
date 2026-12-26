//! Seeds a target and runs it.
//!
//! This is the one place this tool writes files and starts a process.
//!
//! That process is cargo-fuzz, which builds the target and runs it under
//! `libFuzzer`. Before it, the nightly's `rustc` is asked for its host, the
//! machine the target is built for.
//!
//! A run keeps what `libFuzzer` prints in a log of its own, and prints none of
//! it. When it finds an input that breaks a promise, `libFuzzer` prints the
//! input, as bytes and as text, and the panic, which names it. What it found is
//! a security report (SECURITY.md). So the run says only that it found
//! something, and where it kept it, with the log beside it. The `--private`
//! flag prints the log too, for a run on a machine of your own.
//!
//! What the build prints is shown as it goes: it holds no input.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "this is the tool's one place that writes files and starts a process"
)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// The code the runner ends with.
///
/// It is named here, in the one file of the tool that names a process.
pub use std::process::ExitCode;

use crate::promises::Target;
use crate::seeds;

/// What `libFuzzer` is told for every run.
///
/// No input may take more than five seconds or two gigabytes. Its final counts
/// are printed to the log, so the run can say how far it went.
pub const LIMITS: [&str; 3] = ["-rss_limit_mb=2048", "-timeout=5", "-print_final_stats=1"];

/// What `libFuzzer` is told for a run that keeps going past what it finds.
///
/// One job is forked at a time, which a crash, a hang or a run out of memory
/// does not stop. So a run of its time keeps every input it found.
pub const KEEP_GOING: [&str; 4] = [
    "-fork=1",
    "-ignore_crashes=1",
    "-ignore_timeouts=1",
    "-ignore_ooms=1",
];

/// The most seeds a run starts from.
///
/// `libFuzzer` replays every seed before it makes a new input, and
/// `-max_total_time` counts that time. A plain run whose time is up by then
/// tries no new input, and fails. A shell target runs about 30 to 60 inputs a
/// second, so this many seeds take it one to two minutes. A run of five minutes
/// keeps the rest for new inputs. What earlier runs left in its corpus is
/// replayed in that time too.
pub const MOST_SEEDS: usize = 3_500;

/// Describes how a run goes.
///
/// It says which target, for how long, where its files go, whether it stops at
/// what it finds, and whether the log is printed.
#[derive(Debug, Clone)]
pub struct Options {
    /// The target.
    pub target: Target,
    /// How long it runs, in seconds.
    pub seconds: u64,
    /// Where its seeds, its corpus and what it finds go.
    ///
    /// Each goes in a folder named by the target: `seeds/`, `corpus/` and
    /// `found/`.
    pub out: PathBuf,
    /// Whether it runs its whole time, past what it finds, or stops at the
    /// first.
    ///
    /// The flag [`KEEP_GOING`] runs it past what it finds.
    pub keep_going: bool,
    /// Whether the log is printed when the run finds something.
    pub private: bool,
}

/// What a run came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It ran its time and found nothing.
    Clean(Counts),
    /// It found an input that breaks a promise, a hang or a crash.
    ///
    /// These are the files in `found/`, with the log.
    Found(Counts, Vec<PathBuf>),
}

/// How far a run went, as `libFuzzer`'s last status line and final counts say.
///
/// None of it is an input.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    /// The inputs it ran.
    pub executions: Option<u64>,
    /// The inputs it had run when it had replayed what it started from
    /// (`#N INITED`).
    pub inited: Option<u64>,
    /// The edges of the code it reached (`cov:`).
    pub coverage: Option<u64>,
    /// The features of that coverage it told apart (`ft:`).
    pub features: Option<u64>,
    /// The inputs its corpus kept (`corp:`).
    pub corpus: Option<u64>,
}

/// Returns the repository's root, two folders above this package.
#[must_use]
pub fn root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

/// Returns this package's folder, where cargo-fuzz is run.
fn package() -> PathBuf {
    root().join("tools/fuzz")
}

/// Returns the nightly the targets are built with: the channel of this
/// package's `rust-toolchain.toml`.
pub fn nightly() -> Result<String, String> {
    let file = package().join("rust-toolchain.toml");
    let text =
        fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("channel"))
        .filter_map(|rest| rest.trim_start().strip_prefix('='))
        .map(|value| value.trim().trim_matches('"').to_string())
        .next()
        .ok_or_else(|| format!("{} names no channel", file.display()))
}

/// Writes every seed of `target` into `folder`, emptied first, and returns how many.
///
/// It writes one file for each distinct input, named by its place.
pub fn write_seeds(target: Target, folder: &Path) -> Result<usize, String> {
    write_spread(target, folder, usize::MAX, 0).map(|(written, _)| written)
}

/// Writes at most `most` seeds of `target` into `folder`, emptied first.
///
/// It takes them from the distinct inputs, as [`spread`] does in `turn`. It
/// returns how many it wrote, and how many distinct inputs there are.
fn write_spread(
    target: Target,
    folder: &Path,
    most: usize,
    turn: usize,
) -> Result<(usize, usize), String> {
    let all = seeds::read(&root())?;
    if folder.exists() {
        fs::remove_dir_all(folder)
            .map_err(|e| format!("cannot empty {}: {e}", folder.display()))?;
    }
    fs::create_dir_all(folder).map_err(|e| format!("cannot make {}: {e}", folder.display()))?;
    let mut seen = std::collections::BTreeSet::new();
    let distinct: Vec<Vec<u8>> = all
        .iter()
        .filter(|seed| seed.target == target)
        .map(seeds::Seed::bytes)
        .filter(|bytes| seen.insert(bytes.clone()))
        .collect();
    let taken = spread(&distinct, most, turn);
    for (place, bytes) in (1..).zip(&taken) {
        let file = folder.join(format!("{place:06}"));
        fs::write(&file, bytes).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    }
    Ok((taken.len(), distinct.len()))
}

/// Returns at most `most` of `items`, spread evenly over all of them.
///
/// It returns all of them, in order, when there are no more than `most`.
/// Otherwise it returns exactly `most`. The case files come one after another,
/// so each long stretch of cases gives its share. Each `turn` takes the items
/// one further on, so a few turns in a row take every item.
fn spread<T>(items: &[T], most: usize, turn: usize) -> Vec<&T> {
    let length = items.len();
    let count = length.min(most);
    (0..count)
        .filter_map(|place| {
            let shift = turn % length.div_ceil(count);
            items.get((place * length / count + shift) % length)
        })
        .collect()
}

/// Returns the turn of a run: the whole weeks since the Unix epoch.
///
/// So each weekly run takes the next turn. A clock set before the epoch gives
/// the first.
fn week() -> usize {
    const SECONDS: u64 = 7 * 24 * 60 * 60;
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| usize::try_from(since.as_secs() / SECONDS).ok())
        .unwrap_or_default()
}

/// Returns whether a clean run tried no new input.
///
/// `libFuzzer` replays what it starts from, then says `INITED`. A plain run
/// whose time was up by then runs no more. A run that keeps going forks its
/// jobs and is not judged, nor is a log with no `INITED`.
fn tried_nothing_new(keep_going: bool, counts: &Counts) -> bool {
    !keep_going
        && counts
            .inited
            .zip(counts.executions)
            .is_some_and(|(inited, executions)| executions <= inited)
}

/// Returns `program` with the nightly, run in this package.
///
/// It holds nothing of the cargo that runs this tool.
///
/// The nightly is named, never picked by where it runs from or by what started
/// it.
fn with_nightly(program: &str, nightly: &str) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(package())
        .env("RUSTUP_TOOLCHAIN", nightly)
        .env_remove("CARGO")
        .env_remove("RUSTC")
        .env_remove("RUSTDOC");
    command
}

/// Returns `cargo fuzz` with the nightly, as [`with_nightly`] runs it.
fn cargo_fuzz(nightly: &str) -> Command {
    let mut command = with_nightly("cargo", nightly);
    command.arg("fuzz");
    command
}

/// Returns the host of the nightly's `rustc`, as `rustc -vV` names it.
///
/// Each target is built for it. Without `--target`, cargo-fuzz builds for the
/// machine it was itself built for. A prebuilt musl release would so build for
/// musl, which `AddressSanitizer` cannot use.
fn host(nightly: &str) -> Result<String, String> {
    let output = with_nightly("rustc", nightly)
        .arg("-vV")
        .output()
        .map_err(|e| format!("cannot start rustc with {nightly}: {e}"))?;
    if !output.status.success() {
        let errors = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "rustc -vV failed with {nightly}: {}",
            errors.trim()
        ));
    }
    host_line(&String::from_utf8_lossy(&output.stdout))
        .map(str::to_string)
        .ok_or_else(|| format!("rustc -vV with {nightly} names no host"))
}

/// Returns the triple on the `host:` line of what `rustc -vV` prints.
fn host_line(version: &str) -> Option<&str> {
    version
        .lines()
        .find_map(|line| line.strip_prefix("host:"))
        .map(str::trim)
        .filter(|triple| !triple.is_empty())
}

/// Seeds `options.target`, builds it and runs it for its time.
///
/// A plain run whose time is up before it tries a new input is an error.
pub fn run(options: &Options) -> Result<Outcome, String> {
    let name = options.target.name();
    let seeds = options.out.join("seeds").join(name);
    let corpus = options.out.join("corpus").join(name);
    let found = options.out.join("found").join(name);
    let turn = week();
    let (count, all) = write_spread(options.target, &seeds, MOST_SEEDS, turn)?;
    if count < all {
        println!("{name}: {count} of {all} seeds from the case files, turn {turn}");
    } else {
        println!("{name}: {count} seeds from the case files");
    }
    for folder in [&corpus, &found] {
        fs::create_dir_all(folder).map_err(|e| format!("cannot make {}: {e}", folder.display()))?;
    }
    // What an earlier run found is not this run's.
    for file in kept(&found)? {
        fs::remove_file(&file).map_err(|e| format!("cannot remove {}: {e}", file.display()))?;
    }
    let nightly = nightly()?;
    let host = host(&nightly)?;
    let built = cargo_fuzz(&nightly)
        .args(["build", "--fuzz-dir", ".", "--target", &host, name])
        .status()
        .map_err(|e| format!("cannot start cargo fuzz with {nightly}: {e}"))?;
    if !built.success() {
        return Err(format!("cargo fuzz could not build {name} with {nightly}"));
    }
    let log = found.join("log.txt");
    let output = File::create(&log).map_err(|e| format!("cannot write {}: {e}", log.display()))?;
    let errors = output
        .try_clone()
        .map_err(|e| format!("cannot write {}: {e}", log.display()))?;
    let mut prefix = found.clone().into_os_string();
    prefix.push("/");
    let mut artifacts = std::ffi::OsString::from("-artifact_prefix=");
    artifacts.push(prefix);
    println!(
        "{name}: running for {} s, what libFuzzer prints kept in {}",
        options.seconds,
        log.display()
    );
    let status = cargo_fuzz(&nightly)
        .args(["run", "--fuzz-dir", ".", "--target", &host, name])
        .arg(&corpus)
        .arg(&seeds)
        .arg("--")
        .arg(format!("-max_total_time={}", options.seconds))
        .args(LIMITS)
        .args(if options.keep_going {
            &KEEP_GOING[..]
        } else {
            &[]
        })
        .arg(artifacts)
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(errors)
        .status()
        .map_err(|e| format!("cannot start cargo fuzz with {nightly}: {e}"))?;
    let text = fs::read(&log).map_err(|e| format!("cannot read {}: {e}", log.display()))?;
    let text = String::from_utf8_lossy(&text);
    let inputs = kept(&found)?;
    if status.success() && inputs.is_empty() {
        let counts = counts(&text);
        if tried_nothing_new(options.keep_going, &counts) {
            return Err(format!(
                "{name}: the time was up before a new input: give it more than {} s",
                options.seconds
            ));
        }
        return Ok(Outcome::Clean(counts));
    }
    if options.private {
        println!("{text}");
    }
    Ok(Outcome::Found(counts(&text), inputs))
}

/// Returns the files a run left in `found`, but its log, sorted.
fn kept(found: &Path) -> Result<Vec<PathBuf>, String> {
    let entries =
        fs::read_dir(found).map_err(|e| format!("cannot list {}: {e}", found.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.file_name().is_some_and(|name| name != "log.txt"))
        .collect();
    files.sort();
    Ok(files)
}

/// Returns the counts in what `libFuzzer` printed.
///
/// These are its last status line (`#N ... cov: C ft: F corp: K/...`), the one
/// that says `INITED`, and its final count of the inputs it ran.
#[must_use]
pub fn counts(log: &str) -> Counts {
    let field = |line: &str, key: &str| {
        let mut words = line.split_whitespace();
        words.find(|word| *word == key)?;
        words.next()?.split('/').next()?.parse::<u64>().ok()
    };
    let mut counts = Counts::default();
    for line in log.lines() {
        // `#N` alone, or `#N:` in a run that forks its jobs.
        if let Some(rest) = line.strip_prefix('#') {
            if let Some(runs) = rest
                .split_whitespace()
                .next()
                .and_then(|n| n.trim_end_matches(':').parse().ok())
            {
                counts.executions = Some(runs);
                if rest.split_whitespace().nth(1) == Some("INITED") {
                    counts.inited = Some(runs);
                }
                counts.coverage = field(line, "cov:").or(counts.coverage);
                counts.features = field(line, "ft:").or(counts.features);
                counts.corpus = field(line, "corp:").or(counts.corpus);
            }
        }
        if let Some(units) = line
            .strip_prefix("stat::number_of_executed_units:")
            .and_then(|n| n.trim().parse().ok())
        {
            counts.executions = Some(units);
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_counts_are_read_from_the_last_status_and_the_final_stats() {
        let log = "INFO: Seed: 1\n#2\tINITED cov: 10 ft: 20 corp: 5/1Kb exec/s: 0 rss: 40Mb\n\
                   #4096\tpulse  cov: 12 ft: 25 corp: 6/2Kb lim: 40 exec/s: 2048 rss: 41Mb\n\
                   #9000\tDONE   cov: 15 ft: 31 corp: 9/3Kb lim: 40 exec/s: 3000 rss: 42Mb\n\
                   Done 9000 runs in 3 second(s)\nstat::number_of_executed_units: 9001\n";
        assert_eq!(
            counts(log),
            Counts {
                executions: Some(9001),
                inited: Some(2),
                coverage: Some(15),
                features: Some(31),
                corpus: Some(9),
            }
        );
        assert_eq!(counts("nothing"), Counts::default());
        let forked = "#120: cov: 30 ft: 40 corp: 12 exec/s: 5 oom/timeout/crash: 0/0/1 time: 9s\n";
        assert_eq!(
            counts(forked),
            Counts {
                executions: Some(120),
                inited: None,
                coverage: Some(30),
                features: Some(40),
                corpus: Some(12),
            }
        );
    }

    #[test]
    fn a_plain_run_that_stops_at_its_seeds_tried_nothing_new() {
        let at = |inited, executions| Counts {
            executions,
            inited,
            ..Counts::default()
        };
        assert!(tried_nothing_new(false, &at(Some(10), Some(10))));
        assert!(tried_nothing_new(false, &at(Some(10), Some(9))));
        assert!(!tried_nothing_new(false, &at(Some(10), Some(11))));
        assert!(!tried_nothing_new(false, &at(None, Some(10))));
        assert!(!tried_nothing_new(true, &at(Some(10), Some(10))));
    }

    #[test]
    fn the_host_is_read_from_its_line_of_the_version() {
        let version = "rustc 1.99.1\nbinary: rustc\nhost: aarch64-apple-darwin\nrelease: 1.99.1\n";
        assert_eq!(host_line(version), Some("aarch64-apple-darwin"));
        assert_eq!(host_line("rustc 1.99.1\nrelease: 1.99.1\n"), None);
        assert_eq!(host_line("host: \n"), None);
    }

    #[test]
    fn a_spread_takes_all_up_to_the_most_and_no_more() {
        let items = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        let all: Vec<&i32> = items.iter().collect();
        assert_eq!(spread(&items, 11, 7), all);
        assert_eq!(spread(&items, 10, 7), all);
        assert_eq!(spread(&items, 9, 0).len(), 9);
        assert_eq!(spread(&items, 4, 0), [&0, &2, &5, &7]);
        assert_eq!(spread(&items, 4, 2), [&2, &4, &7, &9]);
        assert_eq!(spread(&items, 4, 3), spread(&items, 4, 0));
        assert!(spread::<i32>(&[], 4, 7).is_empty());
    }

    #[test]
    fn a_spread_is_distinct_and_reaches_near_the_end() {
        for length in [MOST_SEEDS + 1, 29_602] {
            let items: Vec<usize> = (0..length).collect();
            let taken = spread(&items, MOST_SEEDS, 0);
            assert_eq!(taken.len(), MOST_SEEDS);
            assert_eq!(taken.first(), Some(&&0));
            assert!(taken.iter().zip(taken.iter().skip(1)).all(|(a, b)| a < b));
            let near_the_end = length - length.div_ceil(MOST_SEEDS);
            assert!(taken.last().is_some_and(|&&last| last >= near_the_end));
        }
    }

    #[test]
    fn every_turn_is_distinct_and_the_turns_together_take_all() {
        for length in [6_702, 29_602] {
            let items: Vec<usize> = (0..length).collect();
            let mut in_all = std::collections::BTreeSet::<usize>::new();
            for turn in 0..length.div_ceil(MOST_SEEDS) {
                let taken = spread(&items, MOST_SEEDS, turn);
                let distinct: std::collections::BTreeSet<&usize> = taken.into_iter().collect();
                assert_eq!(distinct.len(), MOST_SEEDS);
                in_all.extend(distinct.into_iter().copied());
            }
            assert_eq!(in_all.len(), length);
        }
    }

    #[test]
    fn the_nightly_is_named_by_its_date() -> Result<(), String> {
        let nightly = nightly()?;
        let date = nightly.strip_prefix("nightly-").unwrap_or_default();
        assert_eq!(date.len(), 10, "{nightly}");
        Ok(())
    }
}
