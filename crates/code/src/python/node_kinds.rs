//! The node kinds of the tree-sitter-python grammar the reader compares.
//!
//! The Python reader compares a node's kind with them, by name.

crate::node_kinds::kinds! {
    named: {
        ALIASED_IMPORT = "aliased_import",
        ARGUMENT_LIST = "argument_list",
        ASSIGNMENT = "assignment",
        AS_PATTERN = "as_pattern",
        AS_PATTERN_TARGET = "as_pattern_target",
        ATTRIBUTE = "attribute",
        AUGMENTED_ASSIGNMENT = "augmented_assignment",
        BINARY_OPERATOR = "binary_operator",
        BLOCK = "block",
        BOOLEAN_OPERATOR = "boolean_operator",
        CALL = "call",
        CASE_PATTERN = "case_pattern",
        CLASS_DEFINITION = "class_definition",
        COMMENT = "comment",
        COMPARISON_OPERATOR = "comparison_operator",
        CONCATENATED_STRING = "concatenated_string",
        CONDITIONAL_EXPRESSION = "conditional_expression",
        DECORATOR = "decorator",
        DEFAULT_PARAMETER = "default_parameter",
        DELETE_STATEMENT = "delete_statement",
        DICTIONARY = "dictionary",
        DICTIONARY_SPLAT = "dictionary_splat",
        DICTIONARY_SPLAT_PATTERN = "dictionary_splat_pattern",
        DOTTED_NAME = "dotted_name",
        ELIF_CLAUSE = "elif_clause",
        ELSE_CLAUSE = "else_clause",
        ESCAPE_INTERPOLATION = "escape_interpolation",
        ESCAPE_SEQUENCE = "escape_sequence",
        EXEC_STATEMENT = "exec_statement",
        EXPRESSION_LIST = "expression_list",
        EXPRESSION_STATEMENT = "expression_statement",
        FALSE = "false",
        FLOAT = "float",
        FORMAT_EXPRESSION = "format_expression",
        FORMAT_SPECIFIER = "format_specifier",
        FOR_IN_CLAUSE = "for_in_clause",
        FOR_STATEMENT = "for_statement",
        FUNCTION_DEFINITION = "function_definition",
        GLOBAL_STATEMENT = "global_statement",
        IDENTIFIER = "identifier",
        IF_STATEMENT = "if_statement",
        IMPORT_FROM_STATEMENT = "import_from_statement",
        IMPORT_STATEMENT = "import_statement",
        INTEGER = "integer",
        INTERPOLATION = "interpolation",
        KEYWORD_ARGUMENT = "keyword_argument",
        LAMBDA = "lambda",
        LAMBDA_PARAMETERS = "lambda_parameters",
        LIST = "list",
        LIST_PATTERN = "list_pattern",
        LIST_SPLAT = "list_splat",
        LIST_SPLAT_PATTERN = "list_splat_pattern",
        MODULE = "module",
        NAMED_EXPRESSION = "named_expression",
        NONE = "none",
        NONLOCAL_STATEMENT = "nonlocal_statement",
        NOT_OPERATOR = "not_operator",
        PAIR = "pair",
        PARAMETERS = "parameters",
        PARENTHESIZED_EXPRESSION = "parenthesized_expression",
        PATTERN_LIST = "pattern_list",
        RELATIVE_IMPORT = "relative_import",
        SET = "set",
        SLICE = "slice",
        STRING = "string",
        STRING_CONTENT = "string_content",
        STRING_END = "string_end",
        STRING_START = "string_start",
        SUBSCRIPT = "subscript",
        TRUE = "true",
        TUPLE = "tuple",
        TUPLE_PATTERN = "tuple_pattern",
        TYPED_DEFAULT_PARAMETER = "typed_default_parameter",
        TYPED_PARAMETER = "typed_parameter",
        TYPE_CONVERSION = "type_conversion",
        UNARY_OPERATOR = "unary_operator",
        WILDCARD_IMPORT = "wildcard_import",
    }
    anonymous: {
        EQUALS = "=",
    }
}

#[cfg(test)]
mod tests {
    use super::{ANONYMOUS, NAMED};

    #[test]
    fn each_kind_named_is_a_kind_of_the_grammar() {
        crate::node_kinds::assert_kinds_of(&tree_sitter_python::LANGUAGE.into(), NAMED, ANONYMOUS);
    }
}
