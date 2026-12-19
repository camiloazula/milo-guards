//! Whether a redirect may fail or lose a descriptor.
//!
//! It also tells what the walk drops for it.

use std::ops::Range;

use tree_sitter::Node;

use super::grammar_cuts::{is_descriptor, lost_in};
use super::PosixWalker;
use crate::posix::node_kinds;
use crate::unit::{Arg, FileNaming};
use crate::{unit, Rule};

impl PosixWalker<'_> {
    /// Whether a redirect of the statement `node` may fail, so the shell skips its body.
    ///
    /// Only three kinds are relied on not to fail:
    /// - a close (`>&-`, `3<&-`);
    /// - a here-document or a here-string;
    /// - a file redirect to `/dev/null`.
    ///
    /// Any other file may not exist, or not be one the line may open. A copy of
    /// a descriptor (`>&2`, `3>&1`) may be of one that is closed. The line does
    /// not tell which it closed or opened. A dynamic word may be anything.
    pub(super) fn redirects_may_fail(&self, node: Node<'_>) -> bool {
        let mut cursor = node.walk();
        let mut fails = false;
        // A command holds the redirects written before its name, and any the
        // grammar puts among its words, as children of its own.
        let mut redirects: Vec<Node<'_>> = node
            .children_by_field_name("redirect", &mut cursor)
            .collect();
        if node.kind() == node_kinds::COMMAND {
            redirects.extend(node.named_children(&mut cursor).filter(|child| {
                matches!(
                    child.kind(),
                    node_kinds::FILE_REDIRECT
                        | node_kinds::HEREDOC_REDIRECT
                        | node_kinds::HERESTRING_REDIRECT
                )
            }));
        }
        for redirect in redirects {
            fails |= self.redirect_may_fail(redirect);
            // The grammar holds the redirects that follow a here-document's
            // in it (`cat <<EOF > out`).
            let mut inner = redirect.walk();
            for held in redirect.children_by_field_name("redirect", &mut inner) {
                fails |= self.redirect_may_fail(held);
            }
        }
        fails
    }

    /// Whether the redirect `redirect` may fail (see
    /// [`Self::redirects_may_fail`]).
    pub(super) fn redirect_may_fail(&self, redirect: Node<'_>) -> bool {
        // A descriptor the shell may not have to give (above 9, or a
        // `{name}` it picks) may fail to open.
        let numbered = redirect
            .child_by_field_name("descriptor")
            .is_none_or(|descriptor| {
                unit::text(&descriptor, self.source)
                    .parse::<u32>()
                    .is_ok_and(|number| number <= 9)
            });
        if !numbered {
            return true;
        }
        if redirect.kind() != node_kinds::FILE_REDIRECT {
            return false;
        }
        let mut cursor = redirect.walk();
        let operator = redirect
            .children(&mut cursor)
            .find(|child| !child.is_named())
            .map(|child| unit::text(&child, self.source));
        // The close has no destination of its own.
        if matches!(operator, Some(">&-" | "<&-")) {
            return false;
        }
        let Some(destination) = redirect.child_by_field_name("destination") else {
            return true;
        };
        match operator {
            Some(">&" | "<&") => unit::text(&destination, self.source) != "-",
            Some(">" | ">>" | ">|" | "<" | "&>" | "&>>") => {
                self.arg(destination).known() != Some("/dev/null")
            }
            _ => true,
        }
    }

    /// Returns the lone `-` words the grammar dropped before `redirect`.
    ///
    /// Most redirects have none (see [`dropped_dashes`]). The answer is `None`
    /// when other text stands before it.
    pub(super) fn dashes(&self, redirect: Node<'_>) -> Option<&[Range<usize>]> {
        match self.gaps.get(&redirect.id()) {
            Some(gap) => gap.as_deref(),
            None => Some(&[]),
        }
    }

    /// Whether `redirect` cannot be read, because of a number or text before it.
    ///
    /// Either of these makes it so:
    /// - a number the shell takes for a word (`99999999999>x`, more than an
    ///   `int` holds);
    /// - text before it that is in no node of the tree and is no lone `-`
    ///   (see [`dropped_dashes`]).
    ///
    /// The grammar reads such a number as the descriptor, though the shell
    /// reads it as a word of the command. Neither is put back as a word, and
    /// the line is unreadable.
    pub(super) fn unreadable_number(&self, redirect: Node<'_>) -> bool {
        redirect
            .child_by_field_name("descriptor")
            .is_some_and(|number| !is_descriptor(unit::text(&number, self.source)))
            || self.dashes(redirect).is_none()
    }

    /// Notes a redirect, or words after its file, that cannot be read.
    ///
    /// The redirect is one [`PosixWalker::unreadable_number`] refuses. The words
    /// are those after the file of `redirect` that are no command's arguments
    /// (see [`Lost`]). The shell refuses such a line (`{ ls; } > out rm -rf ~`),
    /// or reads it in a way the grammar does not show. So they cannot be read.
    pub(super) fn lost_unread(&mut self, redirect: Node<'_>) {
        if self.unreadable_number(redirect) {
            self.split.problem(
                Rule::Unreadable,
                "has a redirect the grammar reads differently from the shell",
                Some(unit::text(&redirect, self.source)),
            );
            return;
        }
        if (!lost_in(redirect, self.source).is_empty()
            || !self.dashes(redirect).unwrap_or_default().is_empty())
            && !self
                .lost
                .as_ref()
                .is_some_and(|lost| lost.redirects.contains(&redirect.id()))
        {
            self.split.problem(
                Rule::Unreadable,
                "has words after a redirect that cannot be read",
                Some(unit::text(&redirect, self.source)),
            );
        }
    }

    /// Whether `node` is an `if` that surely runs its one body.
    ///
    /// It does when all of these hold:
    /// - its condition is the command `true` or `:` alone;
    /// - no `elif` or `else` follows;
    /// - no function of that name is defined to stand in for it;
    /// - no alias, `enable` or `disable` may have changed what the name stands
    ///   for.
    pub(super) fn always_taken(&self, node: Node<'_>) -> bool {
        if node.kind() != node_kinds::IF_STATEMENT {
            return false;
        }
        let mut cursor = node.walk();
        let other = node.named_children(&mut cursor).any(|child| {
            matches!(
                child.kind(),
                node_kinds::ELIF_CLAUSE | node_kinds::ELSE_CLAUSE
            )
        });
        let mut conditions = node
            .children_by_field_name("condition", &mut cursor)
            .filter(Node::is_named);
        let (Some(condition), None) = (conditions.next(), conditions.next()) else {
            return false;
        };
        let name = unit::text(&condition, self.source).trim();
        !other
            && condition.kind() == node_kinds::COMMAND
            && matches!(name, "true" | ":")
            && !self.split.defines_function(name)
            && !self.split.renames_builtins()
    }
}

impl PosixWalker<'_> {
    /// Whether `last` is a descriptor number written right against a redirect.
    ///
    /// The `last` word is the last argument of `command`, and the redirect
    /// comes after the command. An example is `0` in `exec 0<.env`. The number
    /// is the redirect's descriptor, which the grammar reads apart.
    pub(super) fn descriptor_of_redirect(&self, command: Node<'_>, last: Node<'_>) -> bool {
        if last.kind() != node_kinds::NUMBER
            || last.end_byte() != command.end_byte()
            || !is_descriptor(unit::text(&last, self.source))
        {
            return false;
        }
        let Some(statement) = command
            .parent()
            .filter(|parent| parent.kind() == node_kinds::REDIRECTED_STATEMENT)
        else {
            return false;
        };
        let mut cursor = statement.walk();
        let found = statement
            .children_by_field_name("redirect", &mut cursor)
            .next()
            .is_some_and(|redirect| {
                redirect.kind() == node_kinds::FILE_REDIRECT
                    && redirect.start_byte() == last.end_byte()
                    && redirect.child_by_field_name("descriptor").is_none()
            });
        found
    }

    /// Takes the descriptor numbers the grammar left as arguments off `nodes`.
    ///
    /// The `nodes` are the arguments of `command`. The numbers are written
    /// right against a redirect of the command, as `0` in `bash 0<<< "cmd"`
    /// and `bash 0<<< "cmd" -s`. Each is that redirect's descriptor, not an
    /// argument.
    pub(super) fn drop_descriptors(&self, command: Node<'_>, nodes: &mut Vec<Node<'_>>) {
        if !nodes.iter().any(|arg| arg.kind() == node_kinds::NUMBER) {
            return;
        }
        let mut cursor = command.walk();
        let mut starts: Vec<usize> = command
            .children_by_field_name("redirect", &mut cursor)
            .filter(|redirect| {
                matches!(
                    redirect.kind(),
                    node_kinds::FILE_REDIRECT
                        | node_kinds::HERESTRING_REDIRECT
                        | node_kinds::HEREDOC_REDIRECT
                ) && redirect.child_by_field_name("descriptor").is_none()
            })
            .map(|redirect| redirect.start_byte())
            .collect();
        starts.sort_unstable();
        nodes.retain(|arg| {
            arg.kind() != node_kinds::NUMBER
                || !is_descriptor(unit::text(arg, self.source))
                || starts.binary_search(&arg.end_byte()).is_err()
        });
    }

    /// Returns how `redirect` names its file, as [`Self::opens_by_folder`] gives.
    pub(super) fn file_naming(&self, redirect: Node<'_>) -> FileNaming {
        if self.opens_by_folder(redirect) {
            FileNaming::ByFolder
        } else {
            FileNaming::Fixed
        }
    }

    /// Whether `redirect` opens a file that a relative name picks by folder.
    ///
    /// The folder is the one the shell is in.
    pub(super) fn opens_by_folder(&self, redirect: Node<'_>) -> bool {
        let mut cursor = redirect.walk();
        let nodes: Vec<Node<'_>> = if redirect.kind() == node_kinds::HEREDOC_REDIRECT {
            redirect.named_children(&mut cursor).collect()
        } else {
            vec![redirect]
        };
        nodes.into_iter().any(|node| {
            let mut cursor = node.walk();
            let operator = node
                .children(&mut cursor)
                .find(|child| !child.is_named())
                .map(|child| unit::text(&child, self.source));
            let Some((Arg::Known(target), _)) = self.file_redirect(node) else {
                return false;
            };
            // `2>&1` and `>&-` name a descriptor, not a file.
            let descriptor = target == "-" || target.chars().all(|c| c.is_ascii_digit());
            !target.starts_with(['/', '~'])
                && match operator {
                    Some("<" | ">" | ">>" | "&>" | "&>>" | ">|" | "<>") => true,
                    Some(">&" | "&>&") => !descriptor,
                    _ => false,
                }
        })
    }
}
