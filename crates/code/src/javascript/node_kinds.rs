//! The node kinds of the tree-sitter-javascript grammar the reader compares.
//!
//! The JavaScript reader compares a node's kind with them, by name.

crate::node_kinds::kinds! {
    named: {
        ARGUMENTS = "arguments",
        ARRAY = "array",
        ARRAY_PATTERN = "array_pattern",
        ARROW_FUNCTION = "arrow_function",
        ASSIGNMENT_EXPRESSION = "assignment_expression",
        ASSIGNMENT_PATTERN = "assignment_pattern",
        AUGMENTED_ASSIGNMENT_EXPRESSION = "augmented_assignment_expression",
        AWAIT_EXPRESSION = "await_expression",
        BINARY_EXPRESSION = "binary_expression",
        CALL_EXPRESSION = "call_expression",
        CATCH_CLAUSE = "catch_clause",
        CLASS = "class",
        CLASS_DECLARATION = "class_declaration",
        COMMENT = "comment",
        COMPUTED_PROPERTY_NAME = "computed_property_name",
        ELSE_CLAUSE = "else_clause",
        ESCAPE_SEQUENCE = "escape_sequence",
        EXPORT_STATEMENT = "export_statement",
        EXPRESSION_STATEMENT = "expression_statement",
        FALSE = "false",
        FORMAL_PARAMETERS = "formal_parameters",
        FOR_IN_STATEMENT = "for_in_statement",
        FUNCTION_DECLARATION = "function_declaration",
        FUNCTION_EXPRESSION = "function_expression",
        GENERATOR_FUNCTION = "generator_function",
        GENERATOR_FUNCTION_DECLARATION = "generator_function_declaration",
        IDENTIFIER = "identifier",
        IF_STATEMENT = "if_statement",
        IMPORT = "import",
        IMPORT_CLAUSE = "import_clause",
        IMPORT_SPECIFIER = "import_specifier",
        IMPORT_STATEMENT = "import_statement",
        LEXICAL_DECLARATION = "lexical_declaration",
        MEMBER_EXPRESSION = "member_expression",
        META_PROPERTY = "meta_property",
        METHOD_DEFINITION = "method_definition",
        NAMED_IMPORTS = "named_imports",
        NAMESPACE_IMPORT = "namespace_import",
        NEW_EXPRESSION = "new_expression",
        NULL = "null",
        NUMBER = "number",
        OBJECT = "object",
        OBJECT_ASSIGNMENT_PATTERN = "object_assignment_pattern",
        OBJECT_PATTERN = "object_pattern",
        OPTIONAL_CHAIN = "optional_chain",
        PAIR = "pair",
        PAIR_PATTERN = "pair_pattern",
        PARENTHESIZED_EXPRESSION = "parenthesized_expression",
        PROGRAM = "program",
        PROPERTY_IDENTIFIER = "property_identifier",
        REGEX = "regex",
        REGEX_FLAGS = "regex_flags",
        REGEX_PATTERN = "regex_pattern",
        REST_PATTERN = "rest_pattern",
        SEQUENCE_EXPRESSION = "sequence_expression",
        SHORTHAND_PROPERTY_IDENTIFIER = "shorthand_property_identifier",
        SHORTHAND_PROPERTY_IDENTIFIER_PATTERN = "shorthand_property_identifier_pattern",
        SPREAD_ELEMENT = "spread_element",
        STATEMENT_BLOCK = "statement_block",
        STRING = "string",
        STRING_FRAGMENT = "string_fragment",
        SUBSCRIPT_EXPRESSION = "subscript_expression",
        SUPER = "super",
        TEMPLATE_STRING = "template_string",
        TEMPLATE_SUBSTITUTION = "template_substitution",
        TERNARY_EXPRESSION = "ternary_expression",
        THIS = "this",
        TRUE = "true",
        UNARY_EXPRESSION = "unary_expression",
        UNDEFINED = "undefined",
        UPDATE_EXPRESSION = "update_expression",
        VARIABLE_DECLARATION = "variable_declaration",
        VARIABLE_DECLARATOR = "variable_declarator",
        WITH_STATEMENT = "with_statement",
    }
    anonymous: {
        FUNCTION = "function",
    }
}

#[cfg(test)]
mod tests {
    use super::{ANONYMOUS, NAMED};

    #[test]
    fn each_kind_named_is_a_kind_of_the_grammar() {
        crate::node_kinds::assert_kinds_of(
            &tree_sitter_javascript::LANGUAGE.into(),
            NAMED,
            ANONYMOUS,
        );
    }
}
