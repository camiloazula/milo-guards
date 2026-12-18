//! Small helpers over the text of the line the walkers read.
//!
//! They also cover the escapes in its words.

use std::ops::RangeBounds;
use std::slice::SliceIndex;

/// Returns the text of `source` at `range`.
///
/// It is nothing when the range is not on characters of it.
pub(crate) fn slice<R>(source: &str, range: R) -> &str
where
    R: RangeBounds<usize> + SliceIndex<str, Output = str>,
{
    source.get(range).unwrap_or_default()
}

/// Returns `text` as a program receives it when `escape` keeps the next
/// character.
///
/// An example is `\rm`, which is `rm`. A trailing `escape` is dropped.
pub(crate) fn unescape_with(text: &str, escape: char) -> String {
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == escape {
            if let Some(next) = chars.next() {
                value.push(next);
            }
        } else {
            value.push(c);
        }
    }
    value
}
