//! The map from a joined text back to where its bytes were written.
//!
//! It also holds the edits that made the text.

use std::ops::Range;

/// How a range of a text the guard read lands in the caller's line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fit {
    /// Byte for byte: the line holds the same bytes there.
    Exact,
    /// Its two ends land where they are, but a byte between is not the line's.
    ///
    /// An example is a non-ASCII space written as an ASCII one.
    Ends,
    /// An end fell inside a part that is not the line's byte for byte.
    ///
    /// The range was widened to the whole of that part.
    ///
    /// Such a part is a script decoded, or an escape read.
    Wide,
}

/// A run of a text that lands in one run of the line.
#[derive(Debug, Clone, Copy)]
pub(super) struct Piece {
    /// Where the run is in the text.
    pub(super) from: usize,
    pub(super) to: usize,
    /// Where it lands in the line.
    pub(super) start: usize,
    pub(super) end: usize,
    /// Whether each byte of the run is the same byte of the line.
    ///
    /// The two runs are then as long. Otherwise only the run as a whole lands
    /// there.
    pub(super) exact: bool,
    /// For a run that is not exact, whether it is the line's text spelled
    /// again.
    ///
    /// Spelled again means a character for a character, or a quote put in.
    /// Then a word that ends at it ends where the line's does. It is not so
    /// for a text located as a whole at the part that holds it. There no word
    /// of it ends where it does in the line.
    pub(super) respelled: bool,
}

/// The most bytes an edit may make, and replace, to count as a respelling.
///
/// The most is one character. A respelling spells again what it replaces (see
/// [`Piece::respelled`]).
pub(super) const RESPELLED: usize = 4;

/// Where each byte of a text the guard reads is in the caller's line.
///
/// The pieces are in order, none is empty, and together they cover the text
/// from its start to its end. Bytes the guard took out of the line (a
/// backslash-newline) are the gap between two pieces; bytes it put in (a
/// quote) are a piece that lands on no byte.
#[derive(Debug, Clone)]
pub(crate) struct Map {
    pub(super) pieces: Vec<Piece>,
    /// The part of the line the whole text lands in.
    ///
    /// An empty text has no piece, so it is located here.
    pub(super) all: Range<usize>,
}

/// A change the guard made to a text before its grammar read it.
///
/// The run `old`, in the text before, became `new`, in the text after. Edits
/// are in order and apart.
#[derive(Debug, Clone)]
pub(crate) struct Edit {
    pub(crate) old: Range<usize>,
    pub(crate) new: Range<usize>,
}

/// Returns the edits that made `new` of `old`, checked to hold.
///
/// The `edits` are kept when what they leave is the same bytes in both texts.
/// Otherwise this returns one edit of the whole text, which locates it as a
/// whole. A range is never located by edits that do not hold.
pub(crate) fn verified(old: &str, new: &str, edits: Vec<Edit>) -> Vec<Edit> {
    let (mut at_new, mut at_old) = (0, 0);
    let mut holds = true;
    for edit in edits.iter().chain(std::iter::once(&Edit {
        old: old.len()..old.len(),
        new: new.len()..new.len(),
    })) {
        let kept_new = new.as_bytes().get(at_new..edit.new.start);
        let kept_old = old.as_bytes().get(at_old..edit.old.start);
        if kept_new.is_none() || kept_new != kept_old {
            holds = false;
            break;
        }
        at_new = edit.new.end;
        at_old = edit.old.end;
    }
    if holds {
        edits
    } else {
        vec![Edit {
            old: 0..old.len(),
            new: 0..new.len(),
        }]
    }
}

impl Map {
    /// Returns a text of `len` bytes that is the line's bytes from `at` on.
    pub(crate) fn exact(len: usize, at: usize) -> Self {
        let pieces = if len == 0 {
            Vec::new()
        } else {
            vec![Piece {
                from: 0,
                to: len,
                start: at,
                end: at + len,
                exact: true,
                respelled: false,
            }]
        };
        Self {
            pieces,
            all: at..at + len,
        }
    }

    /// Returns a text of `len` bytes that lands in `range` only as a whole.
    ///
    /// It is a script decoded, joined from several words, or read from a
    /// word with escapes in it.
    pub(crate) fn whole(len: usize, range: Range<usize>) -> Self {
        let pieces = if len == 0 {
            Vec::new()
        } else {
            vec![Piece {
                from: 0,
                to: len,
                start: range.start,
                end: range.end,
                exact: false,
                respelled: false,
            }]
        };
        Self { pieces, all: range }
    }

    /// Returns the part of this text `len` bytes long, starting `at` bytes in.
    ///
    /// It is located as this text locates it.
    pub(crate) fn slice(&self, at: usize, len: usize) -> Self {
        let end = at + len;
        let (all, _) = self.locate(at, end);
        let mut pieces = Vec::new();
        for piece in self.overlapping(at..end) {
            let from = piece.from.max(at);
            let to = piece.to.min(end);
            if from >= to {
                continue;
            }
            pieces.push(if piece.exact {
                Piece {
                    from: from - at,
                    to: to - at,
                    start: piece.start + (from - piece.from),
                    end: piece.start + (to - piece.from),
                    ..*piece
                }
            } else {
                Piece {
                    from: from - at,
                    to: to - at,
                    // Part of a run spelled again is no spelling of it.
                    respelled: piece.respelled && from == piece.from && to == piece.to,
                    ..*piece
                }
            });
        }
        Self { pieces, all }
    }

    /// Returns the text `edits` make of this one, `len` bytes long.
    ///
    /// What is left as it was is located as it was. What an edit made is
    /// located where the part it replaced is, as a whole.
    pub(crate) fn edited(&self, edits: &[Edit], len: usize) -> Self {
        let mut pieces = Vec::new();
        // Where the text after and the text before are, between the edits.
        let (mut new, mut old) = (0, 0);
        for edit in edits {
            // Edits out of order, or that do not line up with the text, are
            // not the guard's: the text is located as a whole.
            if edit.new.start < new
                || edit.old.start < old
                || edit.new.start - new != edit.old.start - old
                || edit.new.end < edit.new.start
                || edit.old.end < edit.old.start
            {
                return Self::whole(len, self.all.clone());
            }
            self.kept(&mut pieces, new..edit.new.start, old);
            if edit.new.end > edit.new.start {
                let (range, fit) = self.locate(edit.old.start, edit.old.end);
                pieces.push(Piece {
                    from: edit.new.start,
                    to: edit.new.end,
                    start: range.start,
                    end: range.end,
                    exact: false,
                    respelled: fit != Fit::Wide
                        && edit.new.len() <= RESPELLED
                        && edit.old.len() <= RESPELLED,
                });
            }
            new = edit.new.end;
            old = edit.old.end;
        }
        if len < new {
            return Self::whole(len, self.all.clone());
        }
        self.kept(&mut pieces, new..len, old);
        Self {
            pieces,
            all: self.all.clone(),
        }
    }

    /// Adds to `pieces` the run `new` of an edited text.
    ///
    /// The run is kept as it was in this text, from `old` on.
    pub(super) fn kept(&self, pieces: &mut Vec<Piece>, new: Range<usize>, old: usize) {
        if new.is_empty() {
            return;
        }
        let shift = |at: usize| at + new.start - old;
        let end = old + new.len();
        for piece in self.overlapping(old..end) {
            let from = piece.from.max(old);
            let to = piece.to.min(end);
            if from >= to {
                continue;
            }
            pieces.push(if piece.exact {
                Piece {
                    from: shift(from),
                    to: shift(to),
                    start: piece.start + (from - piece.from),
                    end: piece.start + (to - piece.from),
                    ..*piece
                }
            } else {
                Piece {
                    from: shift(from),
                    to: shift(to),
                    respelled: piece.respelled && from == piece.from && to == piece.to,
                    ..*piece
                }
            });
        }
    }

    /// Returns the pieces that overlap `range` of the text, found by halving.
    ///
    /// The pieces are in order and apart. So a slice or an edit costs the
    /// pieces it keeps, not every piece of the text.
    pub(super) fn overlapping(&self, range: Range<usize>) -> &[Piece] {
        let first = self.pieces.partition_point(|piece| piece.to <= range.start);
        let last = self.pieces.partition_point(|piece| piece.from < range.end);
        self.pieces.get(first..last.max(first)).unwrap_or_default()
    }

    /// Returns where the line goes on after `to` of the text.
    ///
    /// This is for a text the guard took bytes out of at `to`.
    ///
    /// It is the start of the piece that starts at `to`, when a gap is before
    /// it.
    pub(super) fn past_cut(&self, to: usize) -> Option<usize> {
        let at = self.pieces.partition_point(|piece| piece.from < to);
        let before = at
            .checked_sub(1)
            .and_then(|before| self.pieces.get(before))?;
        // The text goes on at the next piece, or, at its end, where the
        // line it is located in ends.
        let next = match self.pieces.get(at) {
            Some(next) if next.from == to => next.start,
            Some(_) => return None,
            None if before.to == to => self.all.end,
            None => return None,
        };
        (next > before.end).then_some(next)
    }

    /// Locates as [`Self::locate`] does, and adds the steps it takes to `work`.
    ///
    /// It takes one step, and one more for each piece between the two ends,
    /// which it looks over.
    pub(crate) fn locate_counted(
        &self,
        (from, to): (usize, usize),
        work: &mut usize,
    ) -> (Range<usize>, Fit) {
        let (low, high) = (from.min(to), to.max(from));
        let first = self.pieces.partition_point(|piece| piece.to <= low);
        let last = self.pieces.partition_point(|piece| piece.to < high);
        *work += 1 + last.saturating_sub(first);
        self.locate(from, to)
    }

    /// Returns where `from..to` of the text is in the line, and how it fits there.
    pub(crate) fn locate(&self, from: usize, to: usize) -> (Range<usize>, Fit) {
        let (from, to) = (from.min(to), to.max(from));
        let (Some(first), Some(last)) = (self.pieces.first(), self.pieces.last()) else {
            return (self.all.clone(), Fit::Wide);
        };
        let mut fit = Fit::Exact;
        // The piece the start is in: the first that ends after it.
        let at = self.pieces.partition_point(|piece| piece.to <= from);
        let start = match self.pieces.get(at) {
            None => last.end,
            Some(piece) if piece.exact => piece.start + (from - piece.from),
            Some(piece) => {
                if from > piece.from || !piece.respelled {
                    fit = Fit::Wide;
                }
                piece.start
            }
        };
        // The piece the end is in: the first that reaches it.
        let till = self.pieces.partition_point(|piece| piece.to < to);
        let end = if to == 0 || to <= first.from {
            first.start
        } else {
            match self.pieces.get(till) {
                None => last.end,
                Some(piece) if piece.exact => piece.start + (to - piece.from),
                Some(piece) => {
                    if to < piece.to || !piece.respelled {
                        fit = Fit::Wide;
                    }
                    piece.end
                }
            }
        };
        if fit == Fit::Exact {
            // Byte for byte only when every piece between is, and each
            // goes on where the one before ended. Its ends land where they
            // are only when every piece between is the line's, spelled again
            // or not.
            let pieces = self
                .pieces
                .get(at.min(self.pieces.len() - 1)..=till.min(self.pieces.len() - 1))
                .unwrap_or_default();
            if pieces.iter().any(|piece| !piece.exact && !piece.respelled) {
                fit = Fit::Wide;
            } else if !(pieces.iter().all(|piece| piece.exact)
                && pieces.windows(2).all(|pair| pair[0].end == pair[1].start))
            {
                fit = Fit::Ends;
            }
        }
        (start.min(end)..end.max(start), fit)
    }
}

/// Returns the edits that made `new` of `old`, character for character.
///
/// Each character of one is the character of the other at the same index.
/// Examples are PowerShell's spaces, quotes and dashes written in ASCII,
/// and a number's letters in lower case. There is one edit for each run of
/// characters that differ. Texts of different counts of characters are one
/// edit of the whole.
pub(crate) fn diffed(old: &str, new: &str) -> Vec<Edit> {
    let mut edits: Vec<Edit> = Vec::new();
    let mut olds = old.char_indices();
    let mut news = new.char_indices();
    loop {
        match (olds.next(), news.next()) {
            (Some((at_old, a)), Some((at_new, b))) => {
                if a == b {
                    continue;
                }
                let old_end = at_old + a.len_utf8();
                let new_end = at_new + b.len_utf8();
                match edits.last_mut() {
                    Some(last) if last.old.end == at_old && last.new.end == at_new => {
                        last.old.end = old_end;
                        last.new.end = new_end;
                    }
                    _ => edits.push(Edit {
                        old: at_old..old_end,
                        new: at_new..new_end,
                    }),
                }
            }
            (None, None) => return edits,
            _ => {
                return vec![Edit {
                    old: 0..old.len(),
                    new: 0..new.len(),
                }]
            }
        }
    }
}
