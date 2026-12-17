//! The walk over a cmd script that finds its literal text: a string quoted on
//! one line.

use super::{Counted, Kind};

/// What a cmd script's counts read: a string closed on its line is a
/// literal; `^` escapes the byte after it, a `"` too.
pub(super) fn cmd(bytes: &[u8]) -> Counted {
    let mut counted = Counted::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'^' => {
                counted.extend(bytes.get(at..at + 2).unwrap_or(&bytes[at..]), Kind::Code);
                at += 2;
            }
            b'"' => {
                let close = bytes[at + 1..]
                    .iter()
                    .position(|byte| matches!(byte, b'"' | b'\n'))
                    .map(|end| at + 1 + end)
                    .filter(|end| bytes[*end] == b'"');
                if let Some(end) = close {
                    counted.push(b'x', Kind::Code);
                    at = end + 1;
                } else {
                    counted.push(byte, Kind::Code);
                    at += 1;
                }
            }
            _ => {
                counted.push(byte, Kind::Code);
                at += 1;
            }
        }
    }
    counted
}
