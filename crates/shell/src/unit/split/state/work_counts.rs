//! How much work the walk has done for the line.
//!
//! The line's limits are counted against it.

use crate::unit::Split;

/// The most readings of a line's commands with the values of their variables.
///
/// The values are those the line gives them (see [`Split::valued_units`]). Past
/// it the line is `unknown`.
pub(in crate::unit::split) const MOST_VALUED: usize = 256;

/// The most words those readings read again between them: past it the line is
/// `unknown`.
pub(in crate::unit::split) const MOST_VALUED_WORK: usize = 1 << 15;

/// The most bytes those readings copy between them.
///
/// They copy the text of each word and each value in it. Past it the line is
/// `unknown`. The words are counted as well ([`MOST_VALUED_WORK`]). But a long
/// value used many times is copied in full each time.
pub(in crate::unit::split) const MOST_VALUED_BYTES: usize = 1 << 18;

/// How much work the walk has done for the line.
///
/// The line's limits are counted against it.
#[derive(Debug, Default)]
pub(crate) struct Work {
    /// The length of the line.
    ///
    /// The work the reader of its inline code may do is made for it.
    pub(in crate::unit) line_len: usize,
    /// The work the reader of the line's inline code may do.
    ///
    /// Every reading of it shares this, which is made at the first.
    #[cfg(feature = "inline")]
    pub(in crate::unit) reader: Option<milo_guards_code::Budget>,
    /// The bytes of text the grammars have parsed for the line.
    ///
    /// It holds the bytes their lexers were handed for it too. See
    /// [`MAX_LEXED`].
    pub(in crate::unit) parsed_bytes: usize,
    pub(in crate::unit) lexed_bytes: usize,
    /// The characters the lexers of the counting grammars moved over for the
    /// line.
    ///
    /// Those are the grammars whose recoveries are counted. It also holds the
    /// recoveries from an error those grammars started. See [`MAX_SCANNED`] and
    /// [`MAX_RECOVERIES`].
    pub(in crate::unit) scanned_chars: usize,
    pub(in crate::unit) recoveries: usize,
    /// The progress reports the counting grammars made without their log.
    ///
    /// Those are the grammars whose recoveries are counted. See [`MAX_QUIET`].
    pub(in crate::unit) quiet_reports: usize,
    /// How many times the line has forked into two readings, each judged
    /// (see [`crate::launch::Launch::Either`]).
    pub(in crate::unit) forks: usize,
    /// The pipes the line's scripts hold in all, counted before they are
    /// parsed.
    ///
    /// See `MAX_LINE_PIPES` in `pre_parse_limits.rs`.
    pub(in crate::unit) pipes: usize,
    /// How much nested script text, and line read again, has been read.
    ///
    /// It is counted in bytes, and one for each script. The line read again
    /// is counted too (see [`read_again`]). A line that makes the same
    /// script be read again and again must come back unreadable, not take
    /// forever.
    pub(in crate::unit) nested_bytes: usize,
    /// How many bytes of command variables have been read as scripts.
    ///
    /// These are the values of the variables a program reads as the command it
    /// runs (`npm_config_call`). There is one count for each (see
    /// [`read_from_variable`]).
    pub(in crate::unit) variable_bytes: usize,
    /// The bytes of words the line's brace lists and sequences made so far.
    ///
    /// They are spelled out of the lists and sequences in the line's commands
    /// (see [`crate::words::brace_expansion`]).
    pub(in crate::unit) spelled_bytes: usize,
    /// How many words they were.
    ///
    /// A line may spell out about as many as words of its own length would be.
    pub(in crate::unit) spelled_words: usize,
    /// How many words the lists read as each element alone have made.
    ///
    /// It counts how many bytes of them too, in the whole line.
    pub(in crate::unit) alone_words: usize,
    /// How many commands fish has been given in all, nested ones too.
    ///
    /// They are given by the units of the line that give it more than one.
    /// Each is read alone and with the rest.
    pub(in crate::unit) fish_codes: usize,
    /// How much work `find -exec` has been read to do, in all.
    ///
    /// It is counted in bytes built, each `{}` replaced by the place it
    /// stands for. It is checked against `MAX_EXEC_WORK` in `find.rs`. The
    /// levels multiply, so a line must not make this grow without bound.
    pub(in crate::unit) find_work: usize,
    /// How many values an append may still look through.
    ///
    /// See [`SCANNED_PER_VALUE`]. Each value noted adds that many.
    pub(in crate::unit) scan_credit: usize,
    /// How many readings with the values of variables the line has added.
    pub(in crate::unit) valued_readings: usize,
    /// How many words those readings read again.
    ///
    /// It also counts the ones the guard stopped short of making.
    pub(in crate::unit) valued_words: usize,
    /// How many bytes those readings copy.
    pub(in crate::unit) valued_bytes: usize,
    /// How many arguments default parameter values have given the line's
    /// cmdlets.
    ///
    /// That number is bounded (see [`crate::powershell::Defaults`]).
    pub(in crate::unit) defaults_given: usize,
}

impl Work {
    /// Returns the bytes the lexers were handed and the grammars parsed, in its last
    /// read.
    ///
    /// These are what [`MAX_LEXED`](crate::unit::MAX_LEXED) holds a line to.
    /// Only the shell guard's tests read it (the `__testing` feature). The
    /// guard keeps these counts whatever the feature, and this changes nothing
    /// it does.
    #[cfg(feature = "__testing")]
    pub(in crate::unit) fn lexed(&self) -> (usize, usize) {
        (self.lexed_bytes, self.parsed_bytes)
    }

    /// Counts one more fork of the line into two readings.
    ///
    /// It returns `false` once `most` forks have been made, and then the line
    /// is not read any further.
    pub(in crate::unit) fn fork(&mut self, most: usize) -> bool {
        self.forks += 1;
        self.forks <= most
    }

    /// Counts `count` more commands given to a fish.
    ///
    /// It returns `false` once `most` have been, and then the line is not read
    /// any further.
    pub(in crate::unit) fn count_fish_codes(&mut self, count: usize, most: usize) -> bool {
        self.fish_codes = self.fish_codes.saturating_add(count);
        self.fish_codes <= most
    }

    /// Returns the length of the line, which the limits on spelled-out words are
    /// made for.
    pub(in crate::unit) fn line_len(&self) -> usize {
        self.line_len
    }

    /// Returns the work the reader of the line's inline code may do.
    ///
    /// It is made at the first reading, for the line's length or `code_len`,
    /// whichever is longer.
    #[cfg(feature = "inline")]
    pub(in crate::unit) fn inline_budget(&mut self, code_len: usize) -> &milo_guards_code::Budget {
        let len = self.line_len.max(code_len);
        self.reader
            .get_or_insert_with(|| milo_guards_code::Budget::new(len))
    }

    /// Returns the work the reader of the line's inline code may do, once made.
    #[cfg(all(feature = "inline", feature = "__testing"))]
    pub(in crate::unit) fn inline_reader(&self) -> Option<&milo_guards_code::Budget> {
        self.reader.as_ref()
    }

    /// Returns the bytes of words the brace lists of the line have made so far.
    pub(in crate::unit) fn spelled_bytes(&self) -> usize {
        self.spelled_bytes
    }

    /// Counts the words the brace lists of the command being read have made so
    /// far.
    pub(in crate::unit) fn spelled_words(&self) -> usize {
        self.spelled_words
    }

    /// Counts the words the lists read as each element alone have made in the
    /// line.
    pub(in crate::unit) fn alone_words(&self) -> usize {
        self.alone_words
    }

    /// Starts counting the words a new command's brace lists spell out.
    ///
    /// An earlier command cannot use up what it may spell.
    pub(in crate::unit) fn start_command_words(&mut self) {
        self.spelled_words = 0;
    }

    /// Counts `bytes` and `words` more that brace lists were spelled out into.
    pub(in crate::unit) fn count_spelled(&mut self, bytes: usize, words: usize) {
        self.spelled_bytes += bytes;
        self.spelled_words += words;
    }

    /// Counts `words` more, of `bytes`, that lists read as each element alone
    /// made.
    pub(in crate::unit) fn count_alone(&mut self, words: usize, bytes: usize) {
        self.alone_words += words;
        self.spelled_bytes += bytes;
    }

    /// Counts the line as having spelled out all `most` bytes it may.
    pub(in crate::unit) fn use_up_spelled(&mut self, most: usize) {
        self.spelled_bytes = most;
    }

    /// Counts `bytes` more of work `find -exec` is read to do.
    ///
    /// It returns `false` once past `most`, and then the line is not read any
    /// further.
    pub(in crate::unit) fn count_find_work(&mut self, bytes: usize, most: usize) -> bool {
        self.find_work = self.find_work.saturating_add(bytes);
        self.find_work <= most
    }

    /// Returns how many arguments default parameter values have given the cmdlets
    /// of the line.
    pub(in crate::unit) fn defaults_given(&self) -> usize {
        self.defaults_given
    }

    /// Counts `count` more arguments default parameter values gave; `false`
    /// once past `most`.
    pub(in crate::unit) fn count_defaults_given(&mut self, count: usize, most: usize) -> bool {
        self.defaults_given += count;
        self.defaults_given <= most
    }
}

/// What the rest of the crate may read and change of the group `work`.
impl Split {
    /// Returns how many words the lists read as each element alone have made.
    pub(crate) fn alone_words(&self) -> usize {
        self.work.alone_words()
    }

    /// Counts `words` more, of `bytes`, that lists read as each element alone made.
    pub(crate) fn count_alone(&mut self, words: usize, bytes: usize) {
        self.work.count_alone(words, bytes);
    }

    /// Counts `count` more arguments default parameter values gave; `false` once past `most`.
    pub(crate) fn count_defaults_given(&mut self, count: usize, most: usize) -> bool {
        self.work.count_defaults_given(count, most)
    }

    /// Counts `bytes` more of `find -exec` work; `false` once past `most`.
    pub(crate) fn count_find_work(&mut self, bytes: usize, most: usize) -> bool {
        self.work.count_find_work(bytes, most)
    }

    /// Counts `count` more commands given to a fish; `false` once past `most`.
    pub(crate) fn count_fish_codes(&mut self, count: usize, most: usize) -> bool {
        self.work.count_fish_codes(count, most)
    }

    /// Counts one more fork of the line into two readings; `false` once past `most`.
    pub(crate) fn count_fork(&mut self, most: usize) -> bool {
        self.work.fork(most)
    }

    /// Counts `bytes` and `words` more that brace lists were spelled out into.
    pub(crate) fn count_spelled(&mut self, bytes: usize, words: usize) {
        self.work.count_spelled(bytes, words);
    }

    /// Returns how many arguments default parameter values have given the cmdlets of the line.
    pub(crate) fn defaults_given(&self) -> usize {
        self.work.defaults_given()
    }

    /// Returns the work the reader of the line's inline code may do.
    #[cfg(feature = "inline")]
    pub(crate) fn inline_budget(&mut self, code_len: usize) -> &milo_guards_code::Budget {
        self.work.inline_budget(code_len)
    }

    /// Returns the work the reader of the line's inline code may do, once made.
    #[cfg(all(feature = "inline", feature = "__testing"))]
    pub(crate) fn inline_reader(&self) -> Option<&milo_guards_code::Budget> {
        self.work.inline_reader()
    }

    /// Returns the bytes the lexers were handed and the bytes the grammars parsed, last read.
    #[cfg(feature = "__testing")]
    pub(crate) fn lexed_bytes(&self) -> (usize, usize) {
        self.work.lexed()
    }

    /// Returns the length of the line, which the limits on spelled-out words are made for.
    pub(crate) fn line_len(&self) -> usize {
        self.work.line_len()
    }

    /// Returns the bytes the line's brace lists have been spelled out into so far.
    pub(crate) fn spelled_bytes(&self) -> usize {
        self.work.spelled_bytes()
    }

    /// Returns how many words the command's brace lists have been spelled out into so far.
    pub(crate) fn spelled_words(&self) -> usize {
        self.work.spelled_words()
    }

    /// Starts counting the words a new command's brace lists spell out.
    pub(crate) fn start_command_words(&mut self) {
        self.work.start_command_words();
    }

    /// Counts the line as having spelled out all `most` bytes it may.
    pub(crate) fn use_up_spelled(&mut self, most: usize) {
        self.work.use_up_spelled(most);
    }
}
