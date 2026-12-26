//! Imports, exports, and TypeScript modules.

use super::{Grouping, List, child, has_comments, has_token, is_field, join_pieces};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

pub fn import_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    f.concat([super::pieces(f, node), f.text(";")])
}

pub fn import_clause<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    f.join(f.text(", "), node.code_children().map(|part| f.node(part)))
}

// code-gauge-allow duplicateLines -- the list has different delimiters and spacing from function parameters
pub fn specifiers<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let specifiers: Vec<Node> = node.code_children().collect();
    // Breaking the line for one name would only make the statement longer.
    if let [only] = specifiers[..]
        && !f.has_dangling_comments(node)
        && !has_comments(f, only)
    {
        return f.concat([f.text("{ "), f.node(only), f.text(" }")]);
    }
    super::list(
        f,
        &List {
            node,
            open: "{",
            close: "}",
            items: &specifiers,
            separator: ",",
            edge: f.line(),
            trailing_separator: true,
            grouping: Grouping::Own,
        },
    )
}

pub fn export_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let decorators = super::classes::decorators(f, node);
    let declaration = child(node, "declaration");
    let children = node.children().filter(|child| {
        !child.is_extra()
            && !matches!(child.kind(), ";" | "decorator")
            && !is_field(*child, "declaration")
    });
    let ends_itself = declaration.is_some()
        || child(node, "value").is_some_and(|value| {
            matches!(
                value.kind(),
                "function_expression" | "generator_function" | "class"
            )
        });
    let mut parts = vec![decorators];
    if let Some(declaration) = declaration {
        // A comment before the declaration describes the whole statement.
        parts.push(f.leading_comments(declaration));
        parts.push(join_pieces(f, children));
        if declaration.start() > node.start() {
            parts.push(f.space());
        }
        parts.push(f.node_without_leading_comments(declaration));
    } else {
        parts.push(join_pieces(f, children));
    }
    if !ends_itself {
        parts.push(f.text(";"));
    }
    f.concat(parts)
}

pub fn ambient_declaration<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    // Flow writes `declare module.exports: T`.
    let ends_itself = !has_token(node, ".");
    f.concat([
        super::pieces(f, node),
        f.text(if ends_itself { "" } else { ";" }),
    ])
}

pub fn module<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let end = if child(node, "body").is_some() {
        ""
    } else {
        ";"
    };
    f.concat([super::pieces(f, node), f.text(end)])
}
