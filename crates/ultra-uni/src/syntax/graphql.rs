use apollo_parser::{Lexer, Parser, SyntaxKind, cst::CstNode};

use super::{SyntaxTree, TreeBuilder};

pub fn parse(source: &str) -> SyntaxTree<'_> {
    let mut builder = TreeBuilder::new(source);
    if crate::worker::enabled() {
        // Apollo builds its whole CST before the syntax builder can check
        // memory. A run of invalid tokens can cost over 250 bytes per token.
        let tokens = Lexer::new(source).count();
        if !crate::worker::has_room(tokens.saturating_mul(320).saturating_add(source.len())) {
            builder.cancelled = true;
            return builder.finish();
        }
    }
    let parsed = Parser::new(source).parse();
    for error in parsed.errors() {
        let start = error.index();
        builder.error(
            start..start + error.data().len(),
            error.message().to_owned(),
            false,
        );
    }
    let document = parsed.document();
    copy_document(&mut builder, document.syntax(), source.len());
    builder.finish()
}

fn copy_document(builder: &mut TreeBuilder, document: &apollo_parser::SyntaxNode, len: usize) {
    builder.open("document", 0);
    let mut stack = vec![(document.children_with_tokens(), len)];
    while let Some((children, end)) = stack.last_mut() {
        let Some(child) = children.next() else {
            builder.close(*end);
            stack.pop();
            continue;
        };
        let range = child.text_range();
        let range = usize::from(range.start())..usize::from(range.end());
        let kind = child.kind();
        if let Some(atom) = atom(kind) {
            builder.leaf(atom, range);
        } else if let Some(node) = child.as_node() {
            builder.open(label(kind), range.start);
            stack.push((node.children_with_tokens(), range.end));
        } else {
            match kind {
                SyntaxKind::WHITESPACE => {}
                SyntaxKind::COMMENT => builder.comment(range),
                SyntaxKind::ERROR => builder.leaf("ERROR", range),
                _ => builder.token(range),
            }
        }
    }
}

// A value or name is one lexical unit, even when the CST also wraps its token.
fn atom(kind: SyntaxKind) -> Option<&'static str> {
    use SyntaxKind::*;
    Some(match kind {
        NAME | IDENT => "name",
        STRING_VALUE | STRING => "string",
        INT_VALUE | INT => "integer",
        FLOAT_VALUE | FLOAT => "float",
        BOOLEAN_VALUE => "boolean",
        NULL_VALUE => "null",
        DIRECTIVE_LOCATION => "directive_location",
        _ => return None,
    })
}

// code-gauge-allow functionNcss -- one label per executable grammar node
fn label(kind: SyntaxKind) -> &'static str {
    use SyntaxKind::*;
    match kind {
        OPERATION_DEFINITION => "operation_definition",
        FRAGMENT_DEFINITION => "fragment_definition",
        OPERATION_TYPE => "operation_type",
        DIRECTIVE => "directive",
        DIRECTIVES => "directives",
        SELECTION_SET => "selection_set",
        FIELD => "field",
        FRAGMENT_SPREAD => "fragment_spread",
        INLINE_FRAGMENT => "inline_fragment",
        ALIAS => "alias",
        ARGUMENTS => "arguments",
        ARGUMENT => "argument",
        FRAGMENT_NAME => "fragment_name",
        TYPE_CONDITION => "type_condition",
        VARIABLE => "variable",
        ENUM_VALUE => "enum_value",
        LIST_VALUE => "list_value",
        OBJECT_VALUE => "object_value",
        OBJECT_FIELD => "object_field",
        VARIABLE_DEFINITIONS => "variable_definitions",
        VARIABLE_DEFINITION => "variable_definition",
        DEFAULT_VALUE => "default_value",
        NAMED_TYPE => "named_type",
        LIST_TYPE => "list_type",
        NON_NULL_TYPE => "non_null_type",
        _ => schema_label(kind),
    }
}

// code-gauge-allow functionNcss -- one label per type-system grammar node
fn schema_label(kind: SyntaxKind) -> &'static str {
    use SyntaxKind::*;
    match kind {
        SCHEMA_DEFINITION => "schema_definition",
        DIRECTIVE_DEFINITION => "directive_definition",
        SCHEMA_EXTENSION => "schema_extension",
        ROOT_OPERATION_TYPE_DEFINITION => "root_operation_type_definition",
        DESCRIPTION => "description",
        SCALAR_TYPE_DEFINITION => "scalar_type_definition",
        OBJECT_TYPE_DEFINITION => "object_type_definition",
        INTERFACE_TYPE_DEFINITION => "interface_type_definition",
        UNION_TYPE_DEFINITION => "union_type_definition",
        ENUM_TYPE_DEFINITION => "enum_type_definition",
        INPUT_OBJECT_TYPE_DEFINITION => "input_object_type_definition",
        SCALAR_TYPE_EXTENSION => "scalar_type_extension",
        OBJECT_TYPE_EXTENSION => "object_type_extension",
        INTERFACE_TYPE_EXTENSION => "interface_type_extension",
        UNION_TYPE_EXTENSION => "union_type_extension",
        ENUM_TYPE_EXTENSION => "enum_type_extension",
        INPUT_OBJECT_TYPE_EXTENSION => "input_object_type_extension",
        IMPLEMENTS_INTERFACES => "implements_interfaces",
        FIELDS_DEFINITION => "fields_definition",
        FIELD_DEFINITION => "field_definition",
        ARGUMENTS_DEFINITION => "arguments_definition",
        UNION_MEMBER_TYPES => "union_member_types",
        ENUM_VALUES_DEFINITION => "enum_values_definition",
        ENUM_VALUE_DEFINITION => "enum_value_definition",
        INPUT_FIELDS_DEFINITION => "input_fields_definition",
        INPUT_VALUE_DEFINITION => "input_value_definition",
        DIRECTIVE_LOCATIONS => "directive_locations",
        _ => "part",
    }
}
