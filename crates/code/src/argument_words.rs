//! The lists of words a call's arguments make, and the bounds on them.

use crate::constants::MAX_CHOICES;
use crate::parse_budget;
use crate::parse_budget::{Arg, Budget};
use crate::source::shorten;

#[cfg(test)]
mod tests;

/// The argument lists a call that starts a program may run with.
///
/// A word of the list may be any of several strings, such as a name a loop
/// sets to each of them. There is one list for each choice of one string for
/// each word, so each is judged. The lists are bounded to [`MAX_CHOICES`]
/// lists. They are also bounded to [`MAX_LISTED`] arguments and
/// [`MAX_LISTED_BYTES`] bytes in all of them. The bytes count the lists as
/// they would end, with every word of the call in each. Past the bounds, each
/// word that is left is one word only known when it runs. So a call of
/// thousands of words with a name of two strings among them is one list. It
/// is not hundreds of lists that each hold the thousands. A word with no
/// choice is one only known when it runs too. So is a word that would take the
/// lists past the bytes they may hold.
///
/// A word with one choice is put at the end of each list as it is. So a list of
/// many words is built in time that grows with its words, not with their
/// square. Only a word with several choices copies the lists, and that can
/// happen only a few times before the bounds are reached.
///
/// The bytes of the lists are spent from `budget` (see
/// [`parse_budget::LISTED_BYTES`]). What is left of it bounds the lists a call
/// may fork into. Past it, a call is one list. Then each word of several
/// choices, and each word longer than [`LONG_WORD`], is one only known when it
/// runs. The reading goes on, and every act after the call is read, never
/// stopped for this count: each later call costs its own words.
///
/// A bound may make a word one only known when it runs. Each path that word
/// held (a string, or the folder a path is under) is put in `collapsed`. The
/// reader keeps it as a path handed to a call it does not know (see
/// [`Collapsed`]), so a key among the strings of a name is still judged.
pub(crate) fn argument_lists(
    words: Vec<Vec<Arg>>,
    budget: &Budget,
    collapsed: &mut Vec<Arg>,
) -> Vec<Vec<Arg>> {
    let lists = argument_lists_counted(words, budget.listed_left(), collapsed).lists;
    budget.list(
        lists
            .iter()
            .flatten()
            .fold(0_usize, |sum, word| sum.saturating_add(charged(word))),
    );
    lists
}

/// What a word of a list spends from the budget of the lists: its bytes, or
/// [`parse_budget::LISTED_WORD`], the more.
pub(crate) fn charged(word: &Arg) -> usize {
    word.text().len().max(parse_budget::LISTED_WORD)
}

/// The longest word a list holds as it is once the budget of the lists is
/// spent. A longer one is a word only known when the code runs. So a name of a
/// few KB put in each of thousands of calls is not copied into each.
pub(crate) const LONG_WORD: usize = 256;

/// The most arguments all the lists of one call may hold together.
///
/// They are counted as the lists would end: the count of lists times the
/// words of the call. It never counts what the code writes, so it holds on
/// every machine.
pub(crate) const MAX_LISTED: usize = 32 * 1024;

/// The most bytes of the arguments all the lists of one call may hold
/// together.
pub(crate) const MAX_LISTED_BYTES: usize = 256 * 1024;

/// The lists [`argument_lists_counted`] builds, and the work it did.
pub(crate) struct Listed {
    /// One list of arguments for each choice of strings.
    pub(crate) lists: Vec<Vec<Arg>>,
    /// How many arguments it put in a list, copied or for the first time.
    pub(crate) put: usize,
    /// The bytes the lists hold.
    held: usize,
}

/// [`argument_lists`] with `left` bytes of the lists' budget to spend.
///
/// It also counts the work it did. Some words it turns into words only known
/// when the code runs. Their paths are put in `collapsed`.
pub(crate) fn argument_lists_counted(
    words: Vec<Vec<Arg>>,
    left: usize,
    collapsed: &mut Vec<Arg>,
) -> Listed {
    let count = words.len();
    // Each word at its longest, as the budget counts it: what each list
    // would spend at most.
    let longest: usize = words
        .iter()
        .map(|choices| choices.iter().map(charged).max().unwrap_or_default())
        .fold(0_usize, usize::saturating_add);
    let mut listed = Listed {
        lists: vec![Vec::new()],
        put: 0,
        held: 0,
    };
    for choices in words {
        let forks = choices.len() > 1 && {
            let next = listed.lists.len().saturating_mul(choices.len());
            next <= MAX_CHOICES
                && next.saturating_mul(count) <= MAX_LISTED
                && next.saturating_mul(longest) <= MAX_LISTED_BYTES.min(left)
        };
        if forks {
            listed.fork(&choices);
        } else if choices.len() == 1 {
            if let Some(only) = choices.into_iter().next() {
                listed.push_one(only, left, collapsed);
            }
        } else {
            let shown = choices.first().map_or("an argument", Arg::text);
            let unknown = Arg::Unknown(shorten(shown));
            collapsed.extend(choices);
            listed.push_one(unknown, left, collapsed);
        }
    }
    listed
}

impl Listed {
    /// Put `only` at the end of every list.
    ///
    /// Some words are made words only known when the code runs, with their
    /// path put in `collapsed`. One is a word that would take the lists past
    /// the bytes they may hold. Another is a long word once the lists'
    /// budget is spent (`left` is 0).
    fn push_one(&mut self, mut only: Arg, left: usize, collapsed: &mut Vec<Arg>) {
        let lists = self.lists.len();
        if self
            .held
            .saturating_add(lists.saturating_mul(charged(&only)))
            > MAX_LISTED_BYTES
            || (left == 0 && only.text().len() > LONG_WORD)
        {
            let unknown = Arg::Unknown(shorten(only.text()));
            collapsed.push(std::mem::replace(&mut only, unknown));
        }
        self.held = self
            .held
            .saturating_add(lists.saturating_mul(charged(&only)));
        for list in &mut self.lists {
            list.push(only.clone());
        }
        self.put = self.put.saturating_add(lists);
    }

    /// Fork each list into one for each of `choices`, in turn.
    fn fork(&mut self, choices: &[Arg]) {
        let before = self.lists.len();
        self.lists = self
            .lists
            .iter()
            .flat_map(|list| {
                choices.iter().map(move |choice| {
                    let mut next = list.clone();
                    next.push(choice.clone());
                    next
                })
            })
            .collect();
        // Each list was copied once for each choice, and each choice put at
        // the end of each of the lists it came from.
        let copies = choices.len();
        let added: usize = choices.iter().map(charged).sum();
        self.held = self
            .held
            .saturating_mul(copies)
            .saturating_add(before.saturating_mul(added));
        self.put = self
            .put
            .saturating_add(self.lists.iter().map(Vec::len).sum::<usize>());
    }
}
