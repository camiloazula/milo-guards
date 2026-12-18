//! The node kinds of the ts-parser-perl grammar the reader compares.
//!
//! The Perl reader compares a node's kind with them, by name.

crate::node_kinds::kinds! {
    named: {
        AMBIGUOUS_FUNCTION_CALL_EXPRESSION = "ambiguous_function_call_expression",
        ANONYMOUS_ARRAY_EXPRESSION = "anonymous_array_expression",
        ANONYMOUS_HASH_EXPRESSION = "anonymous_hash_expression",
        ANONYMOUS_SUBROUTINE_EXPRESSION = "anonymous_subroutine_expression",
        ARRAY = "array",
        ARRAY_ELEMENT_EXPRESSION = "array_element_expression",
        ASSIGNMENT_EXPRESSION = "assignment_expression",
        ASYNC_BLOCK_EXPRESSION = "async_block_expression",
        AUTOQUOTED_BAREWORD = "autoquoted_bareword",
        AWAIT_EXPRESSION = "await_expression",
        BAREWORD = "bareword",
        BINARY_EXPRESSION = "binary_expression",
        BLOCK = "block",
        CLASS_STATEMENT = "class_statement",
        CODEREF_CALL_EXPRESSION = "coderef_call_expression",
        COMMAND_HEREDOC_TOKEN = "command_heredoc_token",
        COMMAND_STRING = "command_string",
        COMMENT = "comment",
        CONTAINER_VARIABLE = "container_variable",
        ESCAPED_DELIMITER = "escaped_delimiter",
        ESCAPE_SEQUENCE = "escape_sequence",
        EVAL_EXPRESSION = "eval_expression",
        FILEGLOB_EXPRESSION = "fileglob_expression",
        FILEHANDLE = "filehandle",
        FILENAME = "filename",
        FORMAT_STATEMENT = "format_statement",
        FUNC0OP_CALL_EXPRESSION = "func0op_call_expression",
        FUNC1OP_CALL_EXPRESSION = "func1op_call_expression",
        FUNCTION = "function",
        FUNCTION_CALL_EXPRESSION = "function_call_expression",
        GLOB = "glob",
        GLOB_DEREF_EXPRESSION = "glob_deref_expression",
        GLOB_SLOT_EXPRESSION = "glob_slot_expression",
        GOTO_EXPRESSION = "goto_expression",
        HASH = "hash",
        HASH_ELEMENT_EXPRESSION = "hash_element_expression",
        INDIRECT_OBJECT = "indirect_object",
        INTERPOLATED_STRING_LITERAL = "interpolated_string_literal",
        KEYVAL_EXPRESSION = "keyval_expression",
        LIST_EXPRESSION = "list_expression",
        LOCALIZATION_EXPRESSION = "localization_expression",
        MATCH_REGEXP = "match_regexp",
        METHOD_CALL_EXPRESSION = "method_call_expression",
        METHOD_DECLARATION_STATEMENT = "method_declaration_statement",
        NUMBER = "number",
        PACKAGE = "package",
        PARENTHESIZED_EXPRESSION = "parenthesized_expression",
        POD = "pod",
        POSTINC_EXPRESSION = "postinc_expression",
        PREINC_EXPRESSION = "preinc_expression",
        QUOTED_REGEXP = "quoted_regexp",
        QUOTED_WORD_LIST = "quoted_word_list",
        READLINE_EXPRESSION = "readline_expression",
        REFGEN_EXPRESSION = "refgen_expression",
        REQUIRE_EXPRESSION = "require_expression",
        ROLE_STATEMENT = "role_statement",
        SCALAR = "scalar",
        SLICE_CONTAINER_VARIABLE = "slice_container_variable",
        SLICE_EXPRESSION = "slice_expression",
        SORT_EXPRESSION = "sort_expression",
        SOURCE_FILE = "source_file",
        STRING_LITERAL = "string_literal",
        STUB_EXPRESSION = "stub_expression",
        SUBROUTINE_DECLARATION_STATEMENT = "subroutine_declaration_statement",
        SUBSTITUTION_REGEXP = "substitution_regexp",
        UNDEF_EXPRESSION = "undef_expression",
        UNTERMINATED_QUOTE = "unterminated_quote",
        USE_STATEMENT = "use_statement",
        VARIABLE_DECLARATION = "variable_declaration",
        VARNAME = "varname",
    }
    anonymous: {
    }
}

#[cfg(test)]
mod tests {
    use super::{ANONYMOUS, NAMED};

    #[test]
    fn each_kind_named_is_a_kind_of_the_grammar() {
        crate::node_kinds::assert_kinds_of(&ts_parser_perl::LANGUAGE.into(), NAMED, ANONYMOUS);
    }
}
