//! Namespaces, types, their members, and variables.

use super::{calls, expressions, join_pieces, pieces, texts};
use crate::{
    formatter::{
        Doc, Formatter,
        layouts::{self, List, ValueLayout},
        nodes::{empty_list, has_comments, is_field, part, parts, starts_with_comment_line},
    },
    syntax::Node,
};

/// A list of types that takes at most this many columns has no line breaks, because `Map<` at the
/// end of a line is hard to read.
const UNBROKEN_TYPES: usize = 60;

/// How many columns the accessors with a statement each take at most to stay on one line each.
const SHORT_ACCESSOR: usize = 60;

/// `node`, if it is one of the declarations that need more than spaces between their parts.
pub fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "compilation_unit" => compilation_unit(f, node),
        "file_scoped_namespace_declaration" => file_scoped_namespace(f, node),
        "variable_declaration" => variables(f, node),
        "variable_declarator" => declarator(f, node),
        "declaration_list" | "extension_body" => members(f, node),
        "enum_member_declaration_list" => enum_members(f, node),
        "enum_member_declaration" => enum_member(f, node),
        "accessor_list" => accessors(f, node),
        "accessor_declaration" => accessor(f, node),
        "arrow_expression_clause" => arrow(f, node),
        "base_list" => base_list(f, node),
        "type_parameter_constraints_clause" => constraints(f, node),
        "parameter_list" => parameters(f, node, ["(", ")"]),
        "bracketed_parameter_list" => parameters(f, node, ["[", "]"]),
        "attribute_argument_list" => parameters(f, node, ["(", ")"]),
        "union_case_list" => parameters(f, node, ["(", ")"]),
        "type_parameter_list" | "type_argument_list" => type_list(f, node),
        "attribute_list" => attributes(f, node),
        "parameter" => parameter(f, node),
        kind if is_declaration(kind) => declaration(f, node),
        _ => return None,
    })
}

fn is_declaration(kind: &str) -> bool {
    kind.ends_with("_declaration") || kind == "local_function_statement"
}

fn compilation_unit<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let nodes: Vec<Node> = parts(node).collect();
    lines_of_members(f, &nodes).unwrap_or_else(|| f.dangling_comments(node))
}

fn file_scoped_namespace<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut nodes = parts(node);
    let header: Vec<Node> = nodes.by_ref().take(3).collect();
    let header = join_pieces(f, header);
    let members = lines_of_members(f, &nodes.collect::<Vec<_>>());
    let members = members.map(|members| f.concat([f.hard_line(), f.hard_line(), members]));
    f.concat([header, members.unwrap_or(f.empty())])
}

fn lines_of_members<'a>(f: &Formatter<'a>, nodes: &[Node<'a>]) -> Option<Doc> {
    layouts::lines(f, nodes, |previous, next| {
        previous.kind() != next.kind() && (is_header(previous) || is_header(next))
            || is_definition(previous)
            || is_definition(next)
    })
}

fn is_header(node: Node) -> bool {
    matches!(
        node.kind(),
        "extern_alias_directive" | "using_directive" | "global_attribute"
    )
}

/// Whether `node` has a body, which blank lines separate from its neighbors.
pub fn is_definition(node: Node) -> bool {
    match node.kind() {
        "global_statement" => node.code_children().next().is_some_and(is_definition),
        "file_scoped_namespace_declaration" => true,
        "property_declaration" | "indexer_declaration" | "event_declaration" => node
            .code_children()
            .find(|part| part.kind() == "accessor_list")
            .is_some_and(|list| !is_simple_list(list)),
        kind if is_declaration(kind) => node.code_children().any(|part| is_body(part.kind())),
        _ => false,
    }
}

fn is_body(kind: &str) -> bool {
    matches!(
        kind,
        "block"
            | "declaration_list"
            | "enum_member_declaration_list"
            | "extension_body"
            | "arrow_expression_clause"
    )
}

/// `node`, whose braces have lines of their own, after what is before it.
pub fn braces<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_empty = parts(node).nth(2).is_none() && !f.has_dangling_comments(node);
    let line = if is_empty && !f.has_leading_comments(node) {
        f.space()
    } else {
        f.hard_line()
    };
    let content = f.node_without_leading_comments(node);
    f.concat([f.comments_beside(node), line, content])
}

fn members<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_brace = |part: &Node| matches!(part.kind(), "{" | "}");
    let nodes: Vec<Node> = parts(node).filter(|part| !is_brace(part)).collect();
    block(f, node, lines_of_members(f, &nodes))
}

/// `lines` between braces, which are `{ }` without any.
pub fn block<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Option<Doc>) -> Doc {
    if lines.is_none() && !f.has_dangling_comments(node) {
        return f.text("{ }");
    }
    layouts::block(f, node, f.text("{"), lines, f.text("}"))
}

/// A declaration of any kind: attributes, a head on one line, and what can follow it.
// code-gauge-allow functionNcss -- one arm per kind of part
fn declaration<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let all: Vec<Node> = parts(node).collect();
    let attributes = all
        .iter()
        .take_while(|part| part.kind() == "attribute_list")
        .count();
    let is_head = |part: &Node| {
        !is_body(part.kind())
            && !matches!(
                part.kind(),
                "accessor_list"
                    | "base_list"
                    | "type_parameter_constraints_clause"
                    | "constructor_initializer"
                    | "="
                    | ";"
            )
    };
    let end = all[attributes..]
        .iter()
        .position(|part| !is_head(part))
        .map_or(all.len(), |position| attributes + position);
    let mut docs = Vec::new();
    for attribute in &all[..attributes] {
        docs.extend([f.node(*attribute), f.hard_line()]);
    }
    let id = f.group_id();
    let is_modifier = |part: &&Node| part.kind() == "modifier";
    let modifiers = all[attributes..end].iter().take_while(is_modifier).count();
    let (modifiers, named) = all[attributes..end].split_at(modifiers);
    let modifiers = modifiers
        .iter()
        .flat_map(|modifier| [f.node(*modifier), f.space()]);
    // The grammar has no node for this keyword.
    let keyword = if node.kind() == "record_declaration" {
        f.text("record ")
    } else {
        f.empty()
    };
    let head = f.concat([
        f.concat(modifiers.collect::<Vec<_>>()),
        keyword,
        join_pieces(f, named.iter().copied()),
    ]);
    docs.push(f.group_with_id(id, head));
    let constraints: Vec<Doc> = all[end..]
        .iter()
        .filter(|part| part.kind() == "type_parameter_constraints_clause")
        .map(|part| f.concat([f.line(), f.node(*part)]))
        .collect();
    let mut constraints = Some(constraints);
    let mut rest = all[end..].iter().copied();
    while let Some(next) = rest.next() {
        match next.kind() {
            ";" => docs.push(f.text(";")),
            "=" => {
                let Some(value) = rest.next() else { break };
                let left = f.text(" =");
                docs.push(f.group(expressions::assign(f, left, value)));
            }
            "type_parameter_constraints_clause" => {
                let Some(clauses) = constraints.take() else {
                    continue;
                };
                let has_many = clauses.len() > 1;
                let clauses = f.indent(f.concat(clauses));
                docs.push(if has_many {
                    f.broken_group(clauses)
                } else {
                    f.group(clauses)
                });
            }
            "constructor_initializer" => {
                let below = f.indent(f.hard_line());
                let content = f.node(next);
                docs.push(f.if_group_breaks(id, f.space(), below));
                docs.push(f.if_group_breaks(id, content, f.indent(content)));
            }
            "accessor_list" if is_simple(f, next) => docs.extend([f.space(), f.node(next)]),
            "arrow_expression_clause" => docs.extend([f.space(), f.node(next)]),
            "base_list" => docs.push(f.node(next)),
            kind if is_body(kind) || kind == "accessor_list" => docs.push(braces(f, next)),
            _ => docs.extend([f.space(), part(f, next)]),
        }
    }
    // The grammar has no node for a semicolon after a body.
    if node.text().ends_with(';') && all.last().is_some_and(|last| is_body(last.kind())) {
        docs.push(f.text(";"));
    }
    f.concat(docs)
}

/// ` : A, B`
fn base_list<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    for part in parts(node).skip(1) {
        docs.push(match part.kind() {
            "," => f.concat([f.text(","), f.line()]),
            _ => f.node(part),
        });
    }
    let types = f.indent(f.concat([f.line(), f.concat(docs)]));
    f.group(f.concat([f.text(" :"), types]))
}

fn constraints<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_colon = |part: &Node| part.kind() == ":";
    let head = join_pieces(f, parts(node).take_while(|part| !is_colon(part)));
    let values = parts(node).skip_while(|part| !is_colon(part)).skip(1);
    f.concat([head, f.text(" : "), join_pieces(f, values)])
}

/// `=> value`
fn arrow<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    match parts(node).nth(1) {
        Some(value) if calls::is_chain(value) && !starts_with_comment_line(f, value) => {
            // The calls are easier to see below the head than beside it.
            layouts::assign(f, f.text("=>"), f.node(value), ValueLayout::Below)
        }
        Some(value) => f.group(expressions::assign(f, f.text("=>"), value)),
        None => pieces(f, node),
    }
}

fn is_simple_list(list: Node) -> bool {
    list.code_children().all(|accessor| {
        accessor
            .code_children()
            .all(|part| !is_body(part.kind()) && part.kind() != "attribute_list")
    })
}

/// Whether the accessors have no bodies, as in `{ get; set; }`.
fn is_simple<'a>(f: &Formatter<'a>, list: Node<'a>) -> bool {
    is_simple_list(list)
        && !has_comments(f, list)
        && list
            .code_children()
            .all(|accessor| !has_comments(f, accessor))
}

fn accessors<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if is_simple(f, node) {
        let accessors = node.code_children().map(|part| f.node(part));
        let accessors = f.join(f.space(), accessors);
        return f.concat([f.text("{ "), accessors, f.text(" }")]);
    }
    let nodes: Vec<Node> = node.code_children().collect();
    block(f, node, layouts::lines(f, &nodes, |_, _| false))
}

fn accessor<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let head = parts(node).take_while(|part| !is_body(part.kind()) && part.kind() != ";");
    let head = join_pieces(f, head);
    let body = node.code_children().find(|part| is_body(part.kind()));
    let body = match body {
        None => f.text(";"),
        Some(body) if body.kind() == "arrow_expression_clause" => {
            f.concat([f.space(), f.node(body), f.text(";")])
        }
        Some(body) => {
            let mut siblings = node.parent().into_iter().flat_map(Node::code_children);
            if siblings.all(|accessor| has_short_body(f, accessor)) {
                let statement = body.code_children().map(|statement| f.node(statement));
                let statement = f.concat(statement.collect::<Vec<_>>());
                f.concat([f.text(" { "), statement, f.text(" }")])
            } else {
                braces(f, body)
            }
        }
    };
    f.concat([head, body])
}

/// Whether the body of an accessor is one short statement or not a block.
fn has_short_body<'a>(f: &Formatter<'a>, accessor: Node<'a>) -> bool {
    let Some(body) = accessor.code_children().find(|part| part.kind() == "block") else {
        return true;
    };
    let mut statements = body.code_children();
    let (Some(only), None) = (statements.next(), statements.next()) else {
        return false;
    };
    matches!(
        only.kind(),
        "return_statement" | "expression_statement" | "throw_statement"
    ) && !has_comments(f, body)
        && !has_comments(f, only)
        && f.is_within(f.node(only), SHORT_ACCESSOR)
}

fn enum_members<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    for part in parts(node).filter(|part| !matches!(part.kind(), "{" | "}")) {
        if part.kind() == "," {
            docs.push(f.text(","));
            continue;
        }
        if !docs.is_empty() {
            docs.push(f.hard_line());
            if f.blank_lines_before(part) > 0 {
                docs.push(f.hard_line());
            }
        }
        docs.push(f.node(part));
    }
    let has_comma = parts(node)
        .filter(|part| part.kind() != "}")
        .last()
        .is_some_and(|part| part.kind() == ",");
    if !docs.is_empty() && !has_comma && f.adds_commas() {
        docs.push(f.text(","));
    }
    let lines = (!docs.is_empty()).then(|| f.concat(docs));
    if lines.is_some() && f.has_dangling_comments(node) {
        return expressions::closed_by_comments(f, node, lines);
    }
    block(f, node, lines)
}

fn enum_member<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_attribute = |part: &Node| part.kind() == "attribute_list";
    let attributes = parts(node)
        .filter(is_attribute)
        .map(|part| f.concat([f.node(part), f.hard_line()]));
    let attributes = f.concat(attributes.collect::<Vec<_>>());
    let rest: Vec<Node> = parts(node).filter(|part| !is_attribute(part)).collect();
    let content = match rest[..] {
        [name, _, value] => {
            let left = f.concat([part(f, name), f.text(" =")]);
            f.group(expressions::assign(f, left, value))
        }
        _ => join_pieces(f, rest),
    };
    f.concat([attributes, content])
}

fn variables<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_declarator = |part: &Node| part.kind() == "variable_declarator";
    let head = join_pieces(f, parts(node).take_while(|part| !is_declarator(part)));
    let declarators = node.code_children().filter(is_declarator);
    let mut declarators = declarators.map(|part| f.node(part));
    let first = declarators.next().unwrap_or(f.empty());
    let rest = declarators.map(|part| f.concat([f.text(","), f.line(), part]));
    let rest = f.indent(f.concat(rest.collect::<Vec<_>>()));
    f.concat([head, f.space(), f.group(f.concat([first, rest]))])
}

/// `name = value`
fn declarator<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let value = parts(node).skip_while(|part| part.kind() != "=").nth(1);
    let Some(value) = value else {
        return pieces(f, node);
    };
    let before = parts(node).take_while(|part| part.kind() != "=");
    let left = f.concat([join_pieces(f, before), f.text(" =")]);
    f.group(expressions::assign(f, left, value))
}

fn parameters<'a>(f: &Formatter<'a>, node: Node<'a>, brackets: [&'static str; 2]) -> Doc {
    let [open, close] = brackets;
    let mut items = Vec::new();
    // The parts of `params int[] values` are children of the list.
    let mut item = Vec::new();
    for part in parts(node).skip(1) {
        if matches!(part.kind(), "," | ")" | "]") && !is_field(part, "type") {
            if !item.is_empty() {
                items.push(join_pieces(f, std::mem::take(&mut item)));
            }
        } else {
            item.push(part);
        }
    }
    if items.is_empty() {
        return empty_list(f, node, open, close);
    }
    layouts::list(
        f,
        List {
            open,
            close,
            edge: f.soft_line(),
            items,
            trailing_comma: false,
            is_broken: texts::separates(&node.code_children().collect::<Vec<_>>()),
        },
    )
}

/// A parameter whose attributes have a line each if they do not fit beside the type.
fn parameter<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (attributes, rest): (Vec<Node>, Vec<Node>) =
        parts(node).partition(|part| part.kind() == "attribute_list");
    let has_text = attributes.iter().any(|part| texts::has_multiline(*part));
    let attributes = attributes
        .into_iter()
        .map(|part| f.concat([f.node(part), f.line()]));
    let attributes = f.concat(attributes.collect::<Vec<_>>());
    let content = f.concat([attributes, join_pieces(f, rest)]);
    if has_text {
        f.broken_group(content)
    } else {
        f.group(content)
    }
}

/// `<A, B>`
fn type_list<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let items: Vec<Doc> = node.code_children().map(|part| f.node(part)).collect();
    if items.is_empty() {
        return f.text(node.text());
    }
    let types = f.join(f.text(", "), items.iter().copied());
    if f.is_within(types, UNBROKEN_TYPES) {
        return f.concat([f.text("<"), types, f.text(">")]);
    }
    layouts::list(
        f,
        List {
            open: "<",
            close: ">",
            edge: f.soft_line(),
            items,
            trailing_comma: false,
            is_broken: false,
        },
    )
}

/// `[A, B(1)]`
fn attributes<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_target = |part: &Node| part.kind() == "attribute_target_specifier";
    let target = node.code_children().find(is_target);
    let target = target.map_or(f.empty(), |part| f.concat([f.node(part), f.space()]));
    let attributes = node.code_children().filter(|part| !is_target(part));
    let attributes: Vec<Node> = attributes.collect();
    let docs = attributes.iter().map(|part| f.node(*part));
    let docs = f.join(f.concat([f.text(","), f.line()]), docs);
    let content = f.concat([target, docs]);
    if attributes.len() == 1 && !has_comments(f, attributes[0]) {
        return f.concat([f.text("["), content, f.text("]")]);
    }
    f.group(layouts::bracketed(f, f.text("["), content, f.text("]")))
}
