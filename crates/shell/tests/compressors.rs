//! Compressors: a compressor run on a file deletes it and writes the file it
//! makes.
//!
//! For example, `gzip x` writes `x.gz` and deletes `x`. The delete is judged as
//! `rm` judges its operands, and the file it makes as any write. The options
//! `-c` and `-k` keep the file. The tools `zstd`, `lz4`, `lzop` and `brotli`
//! keep it unless told not to. The same lines inside the workspace stay safe.
//!
//! The lines and their answers are in `tests/cases/compressors.cases`. The time
//! of many files and options is in `tests/timing/`.

use crate::common;

use common::posix;
use milo_guards_shell::{judge, Shell};

#[test]
fn every_case_holds() {
    common::cases::check("compressors");
}

/// Checks that a file written into a dynamic folder keeps the folder in the
/// prompt.
///
/// The prompt shows more than the file's own name.
#[test]
fn a_folder_only_known_when_it_runs_stays_in_the_target() {
    let assessment = judge(
        "zstd --output-dir-flat \"$D\" src/a",
        Shell::Posix,
        &posix(),
    );
    assert_eq!(
        assessment.findings()[0].target.as_deref(),
        Some("\"$D\"/a.zst")
    );
}
