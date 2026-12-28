//! Classes and interfaces.

use super::{child, has_token, is_field, optional};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

pub fn class<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let start = if has_token(node, "abstract") {
        f.text("abstract class")
    } else {
        f.text("class")
    };
    let exports = f.text(if has_token(node, "export") {
        "export "
    } else {
        ""
    });
    let default = f.text(if has_token(node, "default") {
        "default "
    } else {
        ""
    });
    let comments = match child(node, "name") {
        Some(name) if is_decorated(node) => f.leading_comments(name),
        _ => f.empty(),
    };
    let head = f.concat([comments, exports, default, start]);
    let heritage = node
        .code_children()
        .find(|child| child.kind() == "class_heritage");
    f.concat([decorators(f, node), declaration(f, node, head, heritage)])
}

pub fn interface<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let heritage = node
        .code_children()
        .find(|child| child.kind() == "extends_type_clause");
    declaration(f, node, f.text("interface"), heritage)
}

/// The brace goes below a heritage that breaks, which separates it from the members.
fn declaration<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    keyword: Doc,
    heritage: Option<Node<'a>>,
) -> Doc {
    let mut parts = vec![keyword];
    if let Some(name) = child(node, "name") {
        let name = if is_decorated(node) {
            f.node_without_leading_comments(name)
        } else {
            f.node(name)
        };
        parts.extend([f.space(), name]);
    }
    parts.push(optional(f, child(node, "type_parameters")));
    let body = optional(f, child(node, "body"));
    let Some(heritage) = heritage else {
        parts.extend([f.space(), body]);
        return f.concat(parts);
    };
    let hugs = if f.oxfmt() {
        extends_one_name(heritage)
    } else {
        extends_one_generic(heritage)
    };
    if hugs && !f.has_comment_line_before(heritage) {
        // The brackets of its arguments give lines to break.
        parts.extend([f.space(), f.node(heritage), f.space(), body]);
        return f.concat(parts);
    }
    let keeps_brace = f.oxfmt()
        && (heritage.kind() == "extends_type_clause"
            || child(node, "body").is_some_and(|body| body.code_children().next().is_none()));
    let id = f.group_id();
    parts.push(f.indent(f.concat([f.line(), f.node(heritage)])));
    f.concat([
        f.group_with_id(id, f.concat(parts)),
        if keeps_brace {
            f.space()
        } else {
            f.if_group_breaks(id, f.hard_line(), f.space())
        },
        body,
    ])
}

/// Whether `heritage` is one type that is not a member of another one without arguments.
fn extends_one_name(heritage: Node) -> bool {
    let mut bases = Vec::new();
    let mut has_arguments = false;
    let mut waiting = vec![heritage];
    while let Some(clause) = waiting.pop() {
        for part in clause.code_children() {
            if part.kind().ends_with("_clause") {
                waiting.push(part);
            } else if part.kind() == "type_arguments" {
                has_arguments = true;
            } else {
                bases.push(part);
            }
        }
    }
    matches!(bases[..], [only] if heritage.kind() == "extends_type_clause"
        || has_arguments
        || !matches!(only.kind(), "member_expression" | "nested_type_identifier"))
}

/// Whether `heritage` is one type with arguments, such as `extends Base<A>`.
fn extends_one_generic(heritage: Node) -> bool {
    let mut current = heritage;
    loop {
        let mut children = current.code_children();
        let (Some(first), second, None) = (children.next(), children.next(), children.next())
        else {
            return false;
        };
        match second {
            Some(second) => return second.kind() == "type_arguments",
            None if first.kind() == "generic_type" => return true,
            None if first.kind().ends_with("_clause") => current = first,
            None => return false,
        }
    }
}

pub fn heritage<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if node.kind() == "class_heritage" && !has_token(node, "extends") {
        return f.join(f.line(), node.code_children().map(|clause| f.node(clause)));
    }
    let keyword = node.first_child().map_or("", Node::text);
    let mut types = Vec::new();
    for part in node.code_children() {
        if part.kind() == "type_arguments" && is_field(part, "type_arguments") {
            let base = types.pop().unwrap_or(f.empty());
            types.push(f.concat([base, f.node(part)]));
        } else {
            types.push(f.node(part));
        }
    }
    let types = match types[..] {
        [only] => only,
        _ if f.oxfmt() && node.kind() == "extends_type_clause" => {
            let types = f.join(f.concat([f.text(","), f.line()]), types);
            return f.group(f.concat([f.text(keyword), f.indent(f.concat([f.line(), types]))]));
        }
        _ => {
            let separator = f.concat([f.text(","), f.line()]);
            f.align(2, f.group(f.join(separator, types)))
        }
    };
    f.concat([f.text(keyword), f.space(), types])
}

pub fn body<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let members: Vec<Node> = node.code_children().collect();
    if members.is_empty() {
        return super::empty_list(f, node, "{", "}");
    }
    let mut parts = Vec::new();
    for member in members {
        parts.push(f.hard_line());
        if parts.len() > 1 && f.blank_lines_before(member) > 0 {
            parts.push(f.hard_line());
        }
        parts.push(f.node(member));
        if matches!(
            member.kind(),
            "field_definition" | "method_signature" | "index_signature"
        ) {
            parts.push(f.text(";"));
        }
    }
    f.concat([
        f.text("{"),
        f.indent(f.concat(parts)),
        f.hard_line(),
        f.text("}"),
    ])
}

pub fn field<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    f.concat([decorators(f, node), super::assignments::field(f, node)])
}

pub fn is_decorated(node: Node) -> bool {
    node.children().any(|child| is_field(child, "decorator"))
}

/// Each decorator on its own line. The `oxfmt` profile leaves those of a member on its line.
pub fn decorators<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_beside_name = f.oxfmt()
        && matches!(node.kind(), "field_definition" | "method_definition")
        && node
            .children()
            .find(|child| !child.is_extra() && !is_field(*child, "decorator"))
            .is_some_and(|name| !node.source()[node.start()..name.start()].contains('\n'));
    let separator = if is_beside_name {
        f.space()
    } else {
        f.hard_line()
    };
    let decorators = node
        .code_children()
        .filter(|child| is_field(*child, "decorator"))
        .map(|decorator| f.concat([f.node(decorator), separator]));
    f.concat(decorators.collect::<Vec<_>>())
}
