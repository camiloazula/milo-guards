//! Whether a statement deletes, changes or drops data.
//!
//! It decides whether a `DELETE` or `UPDATE` has a `WHERE` that picks some
//! rows. It also decides whether a `DROP` takes away data.

use super::tokenize::{is_word, Token};
use super::Dialect;

/// Words that show a `DELETE` or `UPDATE` after them is part of a statement.
///
/// Such a verb is not a statement of its own. Examples are `DO UPDATE SET`,
/// `FOR UPDATE`, `AFTER UPDATE` and `GRANT UPDATE`. A `THEN` is one only in a
/// `MERGE`. An `ON` is one only when what follows the verb is a referential
/// action (see [`REFERENTIAL`]). So `SET NOCOUNT ON DELETE FROM t` is a
/// statement.
pub(super) const NOT_A_VERB_AFTER: [&str; 10] = [
    "DO", "KEY", "FOR", "OR", "AFTER", "BEFORE", "OF", "GRANT", "REVOKE", "DENY",
];

/// The words after `ON DELETE` or `ON UPDATE` that make it a rule.
///
/// With them it is a rule, not a statement.
///
/// The rule is of a foreign key, a column or a rewrite rule. Examples are
/// `ON DELETE CASCADE`, `ON DELETE SET NULL`, `ON DELETE NO ACTION`, `ON
/// UPDATE RESTRICT`, `ON UPDATE CURRENT_TIMESTAMP` and `CREATE RULE r AS ON
/// DELETE TO t`.
const REFERENTIAL: [&str; 9] = [
    "CASCADE",
    "SET",
    "RESTRICT",
    "NO",
    "TO",
    "CURRENT_TIMESTAMP",
    "NOW",
    "LOCALTIME",
    "LOCALTIMESTAMP",
];

/// Words that end the part of a statement that can hold its `WHERE`.
///
/// Each starts the next statement of a batch with no `;` between.
pub(super) const STARTS_A_STATEMENT: [&str; 11] = [
    "DELETE", "UPDATE", "INSERT", "DROP", "TRUNCATE", "ALTER", "CREATE", "SELECT", "EXEC",
    "EXECUTE", "PRINT",
];

/// Words after `DROP` that take away something other than data.
///
/// Examples are `ALTER COLUMN c DROP NOT NULL`, `DROP DEFAULT` and
/// `DROP CONSTRAINT`. They are reserved words, so no column has the name.
const DROPS_NO_DATA: [&str; 3] = ["NOT", "DEFAULT", "CONSTRAINT"];

/// The words after `DROP` that keep data only when a column is altered.
///
/// The forms are `ALTER [COLUMN] c DROP IDENTITY` and `DROP EXPRESSION`. They are
/// not reserved, so `ALTER TABLE t DROP identity` drops a column of that name.
const DROPS_NO_DATA_OF_A_COLUMN: [&str; 2] = ["IDENTITY", "EXPRESSION"];

/// Returns whether each `DELETE` or `UPDATE` of `tokens` has a `WHERE` that picks rows.
///
/// The answers are at the verb's index. A `WHERE` that picks all of them
/// (`WHERE 1`, `WHERE TRUE`, `WHERE 1 = 1`) does not count. A verb's `WHERE`
/// is the first one at its own depth of parentheses. It comes before a `)`
/// that closes it or a word that starts the next statement. All of them are
/// found in one pass, so a statement of many verbs is read in linear time.
pub(super) fn wheres(tokens: &[Token]) -> Vec<bool> {
    let mut found = vec![false; tokens.len()];
    // The verbs still looking for their `WHERE`, with the depth each is at;
    // a `)` ends the deeper ones, so the depths never fall up the stack.
    let mut pending: Vec<(usize, usize)> = Vec::new();
    let mut depth = 0usize;
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Symbol('(') => depth += 1,
            Token::Symbol(')') => {
                while pending.last().is_some_and(|(_, held)| *held >= depth) {
                    pending.pop();
                }
                depth = depth.saturating_sub(1);
            }
            Token::Word(word) => {
                let here = pending
                    .iter()
                    .rev()
                    .take_while(|(_, held)| *held == depth)
                    .count();
                if here > 0 && word == "WHERE" {
                    let picks = !picks_all(tokens.get(at + 1..).unwrap_or_default());
                    for (verb, _) in pending.split_off(pending.len() - here) {
                        if let Some(found) = found.get_mut(verb) {
                            *found = picks;
                        }
                    }
                } else if STARTS_A_STATEMENT.contains(&word.as_str()) {
                    pending.truncate(pending.len() - here);
                }
                if matches!(word.as_str(), "DELETE" | "UPDATE") {
                    pending.push((at, depth));
                }
            }
            _ => {}
        }
    }
    found
}

/// Returns whether the condition that starts `tokens` is one that is true for every row.
fn picks_all(tokens: &[Token]) -> bool {
    // No condition that picks all rows has more than three parts, so a
    // fourth is enough to say it is not one.
    let condition: Vec<&str> = tokens
        .iter()
        .take_while(|token| {
            !matches!(token, Token::Symbol(';'))
                && !matches!(token, Token::Word(word) if matches!(
                    word.as_str(),
                    "ORDER" | "LIMIT" | "RETURNING" | "OUTPUT"
                ) || STARTS_A_STATEMENT.contains(&word.as_str()))
        })
        .filter_map(|token| match token {
            Token::Word(word) => Some(word.as_str()),
            Token::Symbol('=') => Some("="),
            Token::Symbol('(' | ')') => None,
            _ => Some("?"),
        })
        .take(4)
        .collect();
    matches!(
        condition.as_slice(),
        ["1" | "TRUE"] | ["1", "=", "1"] | ["TRUE", "=", "TRUE"]
    )
}

/// Returns whether the statement is a `MERGE`, possibly after a `WITH`.
pub(super) fn is_merge(tokens: &[Token]) -> bool {
    match tokens.first() {
        Some(Token::Word(first)) if first == "MERGE" => true,
        Some(Token::Word(first)) if first == "WITH" => {
            let mut depth = 0usize;
            tokens.iter().any(|token| match token {
                Token::Symbol('(') => {
                    depth += 1;
                    false
                }
                Token::Symbol(')') => {
                    depth = depth.saturating_sub(1);
                    false
                }
                Token::Word(word) => depth == 0 && word == "MERGE",
                _ => false,
            })
        }
        _ => false,
    }
}

/// Returns whether the `THEN` before a verb ends a `WHEN [NOT] MATCHED …` clause.
///
/// `when` is where the last `WHEN` before it is. Only there is `THEN DELETE`
/// or `THEN UPDATE` part of a `MERGE`, which picks its rows with its `ON`.
pub(super) fn in_matched_clause(tokens: &[Token], when: Option<usize>) -> bool {
    let Some(when) = when else {
        return false;
    };
    is_word(tokens.get(when + 1), "MATCHED")
        || (is_word(tokens.get(when + 1), "NOT") && is_word(tokens.get(when + 2), "MATCHED"))
}

/// Returns whether the `DROP` at `at` takes away something other than data:
///
/// - `DROP NOT NULL`, `DROP DEFAULT`, `DROP CONSTRAINT`
/// - `ALTER [COLUMN] c DROP IDENTITY` and `DROP EXPRESSION`
/// - `ON COMMIT DROP`, which ends a temporary table
/// - `ClickHouse`'s `SYSTEM DROP … CACHE`
pub(super) fn drops_no_data(tokens: &[Token], at: usize, dialect: Dialect) -> bool {
    let on_commit =
        at >= 2 && is_word(tokens.get(at - 2), "ON") && is_word(tokens.get(at - 1), "COMMIT");
    let system = dialect == Dialect::ClickHouse && at == 1 && is_word(tokens.first(), "SYSTEM");
    on_commit
        || system
        || matches!(tokens.get(at + 1), Some(Token::Word(word)) if DROPS_NO_DATA.contains(&word.as_str()))
        || (matches!(tokens.get(at + 1), Some(Token::Word(word)) if DROPS_NO_DATA_OF_A_COLUMN.contains(&word.as_str()))
            && alters_a_column(tokens, at))
}

/// Returns whether what is before the `DROP` at `at` is `ALTER [COLUMN] name`.
///
/// The statement then changes one column and does not drop it.
fn alters_a_column(tokens: &[Token], at: usize) -> bool {
    let name = |token: Option<&Token>| match token {
        Some(Token::Word(_)) => true,
        Some(Token::Quoted(quote)) => !quote.string,
        _ => false,
    };
    let before = |back: usize| at.checked_sub(back).and_then(|i| tokens.get(i));
    name(before(1))
        && (is_word(before(2), "ALTER")
            || (is_word(before(2), "COLUMN") && is_word(before(3), "ALTER")))
}

/// Returns whether the `DELETE` or `UPDATE` at `at` is part of another statement.
///
/// It is then not a statement of its own. Examples are a foreign key's
/// `ON DELETE CASCADE` and a temporary table's `ON COMMIT DELETE ROWS`.
pub(super) fn is_clause(tokens: &[Token], at: usize) -> bool {
    let before = at.checked_sub(1).and_then(|i| tokens.get(i));
    let after = tokens.get(at + 1);
    let rule = is_word(before, "ON")
        && matches!(after, Some(Token::Word(word)) if REFERENTIAL.contains(&word.as_str()));
    let on_commit = is_word(before, "COMMIT")
        && at >= 2
        && is_word(tokens.get(at - 2), "ON")
        && is_word(after, "ROWS");
    rule || on_commit
}
