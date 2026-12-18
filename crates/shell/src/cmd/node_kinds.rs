//! The node kinds of the tree-sitter-batch grammar the cmd walk reads, by name.

/// Declare the kinds as constants and keep them in lists.
///
/// The lists serve the test that each is a kind of the grammar.
macro_rules! kinds {
    (named: { $($name:ident = $text:literal,)* } anonymous: { $($atoken:ident = $atext:literal,)* }) => {
        $(pub(crate) const $name: &str = $text;)*
        $(pub(crate) const $atoken: &str = $atext;)*

        /// The named kinds.
        #[cfg(test)]
        const NAMED: &[&str] = &[$($text),*];
        /// The kinds of the tokens that are no named node.
        #[cfg(test)]
        const ANONYMOUS: &[&str] = &[$($atext),*];
    };
}

kinds! {
    named: {
        ARGUMENT_LIST = "argument_list",
        ARGUMENT_VALUE = "argument_value",
        ARITHMETIC_ASSIGNMENT = "arithmetic_assignment",
        ASSIGNMENT_VALUE = "assignment_value",
        CALL_STMT = "call_stmt",
        CMD = "cmd",
        COMMAND_NAME = "command_name",
        COMMAND_OPTION = "command_option",
        COMMAND_SEP = "command_sep",
        COMMENT = "comment",
        COND_EXEC = "cond_exec",
        EXIT_STMT = "exit_stmt",
        FD_REDIRECT = "fd_redirect",
        FOR_STMT = "for_stmt",
        GOTO_STMT = "goto_stmt",
        IF_STMT = "if_stmt",
        LABEL = "label",
        PARENTHESIZED = "parenthesized",
        PIPE_STMT = "pipe_stmt",
        PROMPT_ASSIGNMENT = "prompt_assignment",
        QUOTED_ASSIGNMENT_VALUE = "quoted_assignment_value",
        REDIRECT_OP = "redirect_op",
        REDIRECT_STMT = "redirect_stmt",
        REDIRECT_TARGET = "redirect_target",
        REDIRECTION = "redirection",
        SET_KEYWORD = "set_keyword",
        STRING = "string",
        VARIABLE_ASSIGNMENT = "variable_assignment",
        VARIABLE_NAME = "variable_name",
        VARIABLE_REFERENCE = "variable_reference",
    }
    anonymous: {
        DOUBLE_PIPE = "||",
    }
}

#[cfg(test)]
mod tests {
    use super::{ANONYMOUS, NAMED};

    /// The `named` argument of `id_for_node_kind` for a named kind.
    const NAMED_KIND: bool = true;

    /// The `named` argument of `id_for_node_kind` for an anonymous kind.
    const ANONYMOUS_KIND: bool = false;

    #[test]
    fn each_kind_named_is_a_kind_of_the_grammar() {
        let language: tree_sitter::Language = tree_sitter_batch::LANGUAGE.into();
        for kind in NAMED {
            assert_ne!(
                language.id_for_node_kind(kind, NAMED_KIND),
                0,
                "{kind} is not a named kind"
            );
        }
        for kind in ANONYMOUS {
            assert_ne!(
                language.id_for_node_kind(kind, ANONYMOUS_KIND),
                0,
                "{kind} is not a token kind"
            );
        }
    }
}
