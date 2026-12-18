//! The blocks of fish code, spelled as the grammar reads a group.
//!
//! A block is a `begin` that opens one and the `end` that closes it.

use super::{BlockSpelling, Ended, Fail, FishChars, FishFrame, FishWord, FishWords};

/// Ends the word `words` is in at `by`, which is not yet spelled.
///
/// `by` is `None` at the end of the code. A `begin` that opens a block (see the
/// module's docs) is spelled `{`, with the `;` that follows it taken off. An
/// `end` that closes one is spelled `}`. A block of `begin` that is not one of
/// these, while one is open, is [`Fail::Blocks`].
pub(super) fn end_word(
    words: &mut FishWords,
    out: &mut String,
    chars: &mut FishChars<'_>,
    frames: &mut [FishFrame],
    by: Option<char>,
    blocks: BlockSpelling,
) -> Result<Ended, Fail> {
    let Some(word) = words.word.take() else {
        return Ok(Ended::Nothing);
    };
    words.command = false;
    words.modified = false;
    if word.command {
        unsure_keyword(&word, out, chars, by)?;
    }
    if blocks == BlockSpelling::AsWritten || !word.plain || !word.command {
        return Ok(Ended::Nothing);
    }
    let Some(FishFrame::Code { groups, .. }) = frames.last_mut() else {
        return Ok(Ended::Nothing);
    };
    let text = out.get(word.start..).ok_or(Fail::Unsure)?;
    match text {
        "and" | "or" | "not" | "time" | "!" => {
            words.command = true;
            words.modified = true;
        }
        "begin" if !word.modified && opens_block(chars, by) => {
            out.truncate(word.start);
            out.push_str("{ ");
            *groups += 1;
            words.separate();
            // The `;` after it is part of `{ `; a newline is spelled as it is.
            if matches!(by, Some(' ' | '\t')) {
                while chars.next_if(|next| matches!(next, ' ' | '\t')).is_some() {}
                chars.next_if_eq(&';');
            }
            if by != Some('\n') {
                return Ok(Ended::Block);
            }
        }
        "begin" | "if" | "for" | "while" | "switch" | "function" if *groups > 0 => {
            return Err(Fail::Blocks);
        }
        "end" if *groups > 0 => close_block(out, word.start, groups)?,
        _ => {}
    }
    Ok(Ended::Nothing)
}

/// Spells the `end` at `start` in `out` as a closing `}`.
///
/// It closes the last of the `groups` open. An empty block is no group:
/// [`Fail::Blocks`].
fn close_block(out: &mut String, start: usize, groups: &mut usize) -> Result<(), Fail> {
    if out
        .get(..start)
        .is_some_and(|before| before.trim_end().ends_with('{'))
    {
        return Err(Fail::Blocks);
    }
    out.truncate(start);
    out.push('}');
    *groups -= 1;
    Ok(())
}

/// Fails when the command word `word`, ended at `by`, is an unsure keyword.
///
/// An unsure keyword is a `begin` or an `end` the grammar may not read as fish
/// does.
fn unsure_keyword(
    word: &FishWord,
    out: &str,
    chars: &mut FishChars<'_>,
    by: Option<char>,
) -> Result<(), Fail> {
    let text = out.get(word.start..).ok_or(Fail::Unsure)?;
    // fish reads a quoted or escaped `begin` or `end` as the keyword. The
    // grammar reads a command of that name. So a block is not told from
    // what it opens and closes with.
    if !word.plain && is_keyword(text) {
        return Err(Fail::Unsure);
    }
    // So is a `begin` that a comment, or a line continuation, stands
    // after: fish opens the block there, and the grammar reads a command.
    if word.plain && !word.modified && text == "begin" && continues(chars, by) {
        return Err(Fail::Unsure);
    }
    Ok(())
}

/// Whether `text`, a word as it is spelled, is `begin` or `end`.
///
/// It is read once its quotes and escapes are taken away.
fn is_keyword(text: &str) -> bool {
    let bare: String = text
        .chars()
        .filter(|c| !matches!(c, '\'' | '"' | '\\'))
        .collect();
    matches!(bare.as_str(), "begin" | "end")
}

/// Whether a comment or a line continuation follows the `begin`.
///
/// The `begin` ended at `by`. After its blanks comes a comment, or a backslash
/// and a newline. Fish goes on to the block there.
fn continues(chars: &FishChars<'_>, by: Option<char>) -> bool {
    if !matches!(by, Some(' ' | '\t')) {
        return false;
    }
    let mut ahead = chars.clone();
    while ahead.next_if(|next| matches!(next, ' ' | '\t')).is_some() {}
    match ahead.next() {
        Some('#') => true,
        Some('\\') => ahead.peek() == Some(&'\n'),
        _ => false,
    }
}

/// Whether the `begin` that ended at `by` is followed by a `;` or a newline.
///
/// That makes it the start of a block rather than a command's word.
fn opens_block(chars: &FishChars<'_>, by: Option<char>) -> bool {
    match by {
        Some(';' | '\n') => true,
        Some(' ' | '\t') => {
            let mut ahead = chars.clone();
            while ahead.next_if(|next| matches!(next, ' ' | '\t')).is_some() {}
            matches!(ahead.peek(), Some(';' | '\n'))
        }
        _ => false,
    }
}
