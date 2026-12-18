//! The node kinds of the tree-sitter-ruby grammar the reader compares.
//!
//! The Ruby reader compares a node's kind with them, by name.

crate::node_kinds::kinds! {
    named: {
        ALIAS = "alias",
        ARGUMENT_LIST = "argument_list",
        ARRAY = "array",
        ASSIGNMENT = "assignment",
        BINARY = "binary",
        BLOCK_ARGUMENT = "block_argument",
        CALL = "call",
        CHAINED_STRING = "chained_string",
        COMMENT = "comment",
        CONDITIONAL = "conditional",
        CONSTANT = "constant",
        ELEMENT_REFERENCE = "element_reference",
        ELSE = "else",
        ELSIF = "elsif",
        EMPTY_STATEMENT = "empty_statement",
        ESCAPE_SEQUENCE = "escape_sequence",
        FALSE = "false",
        FLOAT = "float",
        GLOBAL_VARIABLE = "global_variable",
        HASH = "hash",
        HASH_KEY_SYMBOL = "hash_key_symbol",
        HASH_SPLAT_ARGUMENT = "hash_splat_argument",
        IDENTIFIER = "identifier",
        IF = "if",
        IF_MODIFIER = "if_modifier",
        INTEGER = "integer",
        INTERPOLATION = "interpolation",
        LEFT_ASSIGNMENT_LIST = "left_assignment_list",
        NIL = "nil",
        OPERATOR_ASSIGNMENT = "operator_assignment",
        PAIR = "pair",
        PARENTHESIZED_STATEMENTS = "parenthesized_statements",
        PROGRAM = "program",
        RIGHT_ASSIGNMENT_LIST = "right_assignment_list",
        SCOPE_RESOLUTION = "scope_resolution",
        SELF = "self",
        SIMPLE_SYMBOL = "simple_symbol",
        SPLAT_ARGUMENT = "splat_argument",
        STRING = "string",
        STRING_ARRAY = "string_array",
        STRING_CONTENT = "string_content",
        SUBSHELL = "subshell",
        THEN = "then",
        TRUE = "true",
        UNARY = "unary",
        UNDEF = "undef",
        UNINTERPRETED = "uninterpreted",
        UNLESS = "unless",
        UNLESS_MODIFIER = "unless_modifier",
    }
    anonymous: {
    }
}

#[cfg(test)]
mod tests {
    use super::{ANONYMOUS, NAMED};

    #[test]
    fn each_kind_named_is_a_kind_of_the_grammar() {
        crate::node_kinds::assert_kinds_of(&tree_sitter_ruby::LANGUAGE.into(), NAMED, ANONYMOUS);
    }
}
