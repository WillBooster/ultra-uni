//! Types, their members, and variables.

use super::{child, expressions, is_field, join_pieces, parts, pieces, texts};
use crate::{
    formatter::{
        Doc, Formatter,
        layouts::{self, List},
    },
    syntax::Node,
};

/// A list of types that takes at most this many columns has no line breaks, because `Map<` at the
/// end of a line is hard to read.
const UNBROKEN_TYPES: usize = 60;

/// Names of annotations that read as a part of the type after them.
const TYPE_QUALIFIERS: [&str; 6] = [
    "Nullable",
    "NonNull",
    "Nonnull",
    "NotNull",
    "CheckForNull",
    "NullableDecl",
];

/// `node`, if it is one of the declarations that need more than spaces between their parts.
// code-gauge-allow functionNcss -- one arm per kind of node
pub fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "local_variable_declaration" | "field_declaration" | "constant_declaration" => {
            variables(f, node)
        }
        "variable_declarator" | "resource" => declarator(f, node),
        "class_declaration"
        | "interface_declaration"
        | "record_declaration"
        | "enum_declaration"
        | "annotation_type_declaration" => type_declaration(f, node),
        "superclass" | "super_interfaces" | "extends_interfaces" | "permits" | "throws" => {
            heritage(f, node)
        }
        "class_body" | "interface_body" | "annotation_type_body" | "module_body" => body(f, node),
        "enum_body" => enum_body(f, node),
        "enum_body_declarations" => enum_members(f, node),
        "method_declaration"
        | "constructor_declaration"
        | "compact_constructor_declaration"
        | "annotation_type_element_declaration" => method(f, node),
        "enum_constant"
        | "formal_parameter"
        | "record_component"
        | "spread_parameter"
        | "catch_formal_parameter"
        | "package_declaration"
        | "module_declaration" => modified(f, node),
        "modifiers" => modifiers(f, node),
        "formal_parameters" | "inferred_parameters" | "record_header" | "record_pattern_body" => {
            parameters(f, node)
        }
        "type_list" => types(f, node),
        "type_parameters" | "type_arguments" => type_list(f, node),
        "annotation_argument_list" => annotation_arguments(f, node),
        "element_value_pair" => element_value(f, node),
        "provides_module_directive" | "exports_module_directive" | "opens_module_directive" => {
            module_directive(f, node)
        }
        _ => return None,
    })
}

pub fn modifiers<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let above_end = last_above(node).map_or(0, Node::end);
    let mut docs = Vec::new();
    let mut line_ended = false;
    for modifier in node.code_children() {
        if !docs.is_empty() {
            docs.push(if line_ended { f.hard_line() } else { f.space() });
        }
        docs.push(f.node(modifier));
        line_ended = modifier.end() <= above_end || f.has_comment_line_after(modifier);
    }
    f.concat(docs)
}

fn is_annotation(node: Node) -> bool {
    matches!(node.kind(), "annotation" | "marker_annotation")
}

pub fn ends_above(modifiers: Node) -> bool {
    last_above(modifiers).is_some_and(|above| {
        modifiers.code_children().last().map(Node::index) == Some(above.index())
    })
}

fn last_above(modifiers: Node) -> Option<Node> {
    let annotations = || {
        modifiers
            .code_children()
            .take_while(|part| is_annotation(*part))
    };
    match modifiers.parent().map_or("", Node::kind) {
        "field_declaration" | "constant_declaration" => annotations()
            .filter(|part| !is_type_qualifier(*part))
            .last(),
        "local_variable_declaration" if !annotations().any(|it| it.kind() == "annotation") => None,
        "formal_parameter"
        | "spread_parameter"
        | "catch_formal_parameter"
        | "resource"
        | "enhanced_for_statement" => None,
        _ => annotations().last(),
    }
}

fn is_type_qualifier(annotation: Node) -> bool {
    child(annotation, "name").is_some_and(|name| TYPE_QUALIFIERS.contains(&name.text()))
}

/// The parts of `node` with a line break after annotations that are above the others.
fn declaration_parts<'a>(f: &Formatter<'a>, parts: impl Iterator<Item = Node<'a>>) -> Doc {
    let (modifiers, rest) = split_declaration(f, parts);
    f.concat([modifiers, rest])
}

/// The modifiers with what separates them from the other parts, and those.
fn split_declaration<'a>(f: &Formatter<'a>, parts: impl Iterator<Item = Node<'a>>) -> (Doc, Doc) {
    let mut parts = parts.peekable();
    let (modifiers, _) = take_modifiers(f, &mut parts);
    (modifiers, join_pieces(f, parts))
}

fn take_modifiers<'a>(
    f: &Formatter<'a>,
    parts: &mut std::iter::Peekable<impl Iterator<Item = Node<'a>>>,
) -> (Doc, bool) {
    let Some(modifiers) = parts.next_if(|part| part.kind() == "modifiers") else {
        return (f.empty(), false);
    };
    let last = modifiers.code_children().last();
    let ends_line = ends_above(modifiers)
        || f.has_comment_line_after(modifiers)
        || last.is_some_and(|last| f.has_comment_line_after(last));
    let separator = if ends_line { f.hard_line() } else { f.space() };
    (f.concat([f.node(modifiers), separator]), !ends_line)
}

/// A declaration with modifiers and no other layout.
pub fn modified<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if !matches!(node.kind(), "package_declaration" | "module_declaration") {
        return if node.kind() == "enum_constant" {
            declaration_parts(f, parts(node))
        } else {
            parameter(f, node)
        };
    }
    let annotations = parts(node).filter(|part| is_annotation(*part));
    let annotations = annotations.map(|part| f.concat([f.node(part), f.hard_line()]));
    let annotations = f.concat(annotations.collect::<Vec<_>>());
    let rest = join_pieces(f, parts(node).filter(|part| !is_annotation(*part)));
    f.concat([annotations, rest])
}

/// A parameter whose annotations have a line each if they do not fit beside the type. Those after a
/// keyword belong to the type, so only the ones with arguments can end a line.
fn parameter<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = parts(node).peekable();
    let mut modifiers = Vec::new();
    // The components of records have their annotations without a node around them.
    while let Some(part) = parts.next_if(|part| {
        is_annotation(*part) || part.kind() == "modifiers" && !super::has_comments(f, *part)
    }) {
        if is_annotation(part) {
            modifiers.push(part);
        } else {
            modifiers.extend(part.code_children());
        }
    }
    let keyword = modifiers.iter().position(|part| !is_annotation(*part));
    let (above, beside) = modifiers.split_at(keyword.unwrap_or(modifiers.len()));
    let separated = |modifier: Node<'a>, breaks: bool| {
        let separator = if f.has_comment_line_after(modifier) {
            f.hard_line()
        } else if breaks {
            f.line()
        } else {
            f.space()
        };
        f.concat([f.node(modifier), separator])
    };
    let mut docs: Vec<Doc> = beside
        .iter()
        .map(|part| separated(*part, part.kind() == "annotation"))
        .collect();
    docs.push(declaration_parts(f, parts));
    let declaration = f.group(f.concat(docs));
    let mut docs: Vec<Doc> = above.iter().map(|part| separated(*part, true)).collect();
    docs.push(declaration);
    f.group(f.concat(docs))
}

/// `provides A with B, C;`
fn module_directive<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_keyword = |part: &Node| matches!(part.kind(), "with" | "to");
    let head = join_pieces(f, parts(node).take_while(|part| !is_keyword(part)));
    let mut rest = parts(node).skip_while(|part| !is_keyword(part));
    let Some(keyword) = rest.next() else {
        return head;
    };
    let names = rest.filter(|part| part.is_named()).map(|part| f.node(part));
    let names = f.join(f.concat([f.text(","), f.line()]), names);
    let names = f.concat([f.text(keyword.text()), f.space(), f.indent(names)]);
    f.group(f.concat([head, f.indent(f.concat([f.line(), names])), f.text(";")]))
}

pub fn variables<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_declarator = |part: &Node| part.kind() == "variable_declarator";
    let head = declaration_parts(f, parts(node).take_while(|part| !is_declarator(part)));
    let declarators = node.code_children().filter(is_declarator);
    let mut declarators = declarators.map(|part| f.node(part));
    let first = declarators.next().unwrap_or(f.empty());
    let rest = declarators.map(|part| f.concat([f.text(","), f.line(), part]));
    let rest = f.indent(f.concat(rest));
    let variables = f.group(f.concat([first, rest]));
    let declaration = layouts::continue_line(f, head, f.line(), variables);
    f.concat([declaration, f.text(";")])
}

/// `name = value`, with a type before it in the header of a `try`.
pub fn declarator<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some(value) = child(node, "value") else {
        return pieces(f, node);
    };
    let before = parts(node).take_while(|part| !is_field(*part, "value"));
    let left = declaration_parts(f, before);
    f.group(expressions::assign(f, left, value))
}

pub fn type_declaration<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_heritage = |part: &Node| {
        matches!(
            part.kind(),
            "superclass" | "super_interfaces" | "extends_interfaces" | "permits"
        )
    };
    let (modifiers, head) = split_declaration(
        f,
        parts(node).filter(|part| !is_heritage(part) && !is_field(*part, "body")),
    );
    let head_id = f.group_id();
    let head = f.group_with_id(head_id, head);
    let heritage: Vec<Doc> = node
        .code_children()
        .filter(is_heritage)
        .map(|part| f.node(part))
        .collect();
    // The parenthesis after the components of a record is a good place for the rest.
    let has_components = child(node, "parameters")
        .is_some_and(|parameters| parameters.code_children().next().is_some());
    let separator = if has_components { f.space() } else { f.line() };
    let heritage = heritage.into_iter().map(|part| f.concat([separator, part]));
    let heritage = f.concat(heritage.collect::<Vec<_>>());
    let id = f.group_id();
    let header = f.group_with_id(id, f.indent(heritage));
    let Some(body) = child(node, "body") else {
        return pieces(f, node);
    };
    // A blank line separates a header on several lines from the members, which have the same
    // indentation.
    let gap = f.if_group_breaks(id, f.soft_line(), f.empty());
    let gap = f.if_group_breaks(head_id, f.soft_line(), gap);
    let body = f.concat([f.leading_comments(body), body_after(f, body, gap)]);
    f.concat([modifiers, head, header, f.space(), body])
}

pub fn heritage<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let keyword = node.first_child().map_or("", Node::text);
    f.group(f.concat([f.text(keyword), f.space(), f.indent(types(f, node))]))
}

/// `A, B` after a keyword.
pub fn types<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let types = node.code_children().map(|part| f.node(part));
    f.join(f.concat([f.text(","), f.line()]), types)
}

pub fn body<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    body_after(f, node, f.empty())
}

fn body_after<'a>(f: &Formatter<'a>, node: Node<'a>, gap: Doc) -> Doc {
    if node.kind() == "enum_body" {
        return enum_body_after(f, node, gap);
    }
    let lines = members(
        f,
        parts(node).filter(|part| !matches!(part.kind(), "{" | "}")),
    );
    let lines = lines.map(|lines| f.concat([gap, lines]));
    layouts::block(f, node, f.text("{"), lines, f.text("}"))
}

fn members<'a>(f: &Formatter<'a>, nodes: impl Iterator<Item = Node<'a>>) -> Option<Doc> {
    layouts::lines(f, &nodes.collect::<Vec<_>>(), |previous, next| {
        is_definition(previous) || is_definition(next)
    })
}

/// Whether `node` has a body, which blank lines separate from its neighbors.
pub fn is_definition(node: Node) -> bool {
    match node.kind() {
        "method_declaration" => child(node, "body").is_some(),
        "class_declaration"
        | "interface_declaration"
        | "record_declaration"
        | "enum_declaration"
        | "annotation_type_declaration"
        | "constructor_declaration"
        | "compact_constructor_declaration"
        | "static_initializer" => true,
        "block" => node
            .parent()
            .is_some_and(|parent| parent.kind() == "class_body"),
        _ => false,
    }
}

pub fn enum_body<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    enum_body_after(f, node, f.empty())
}

fn enum_body_after<'a>(f: &Formatter<'a>, node: Node<'a>, gap: Doc) -> Doc {
    let is_constant = |part: &Node| part.kind() == "enum_constant";
    let constants: Vec<Node> = node.code_children().filter(is_constant).collect();
    let mut docs = vec![gap];
    let mut index = 0;
    while let Some(&constant) = constants.get(index) {
        if index > 0 {
            docs.extend([f.text(","), f.hard_line()]);
            if f.blank_lines_before(constant) > 0 {
                docs.push(f.hard_line());
            }
        }
        let (doc, count) =
            layouts::as_written(f, &constants[index..]).unwrap_or_else(|| (f.node(constant), 1));
        docs.push(doc);
        index += count;
    }
    let has_constants = docs.len() > 1;
    let rest = node
        .code_children()
        .find(|part| part.kind() == "enum_body_declarations")
        .filter(|rest| rest.code_children().next().is_some());
    if let Some(rest) = rest {
        docs.extend([f.text(";"), f.hard_line(), f.hard_line(), f.node(rest)]);
    } else if has_constants {
        docs.push(f.text(","));
    }
    let lines = (docs.len() > 1).then(|| f.concat(docs));
    layouts::block(f, node, f.text("{"), lines, f.text("}"))
}

/// The members of an enum after its constants and the semicolon.
pub fn enum_members<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let comments = f
        .has_dangling_comments(node)
        .then(|| f.dangling_comments(node));
    let lines = comments.into_iter().chain(members(f, parts(node).skip(1)));
    f.join(f.hard_line(), lines.collect::<Vec<_>>())
}

pub fn method<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = vec![method_header(f, node)];
    if let Some(throws) = node.code_children().find(|part| part.kind() == "throws") {
        let clause = f.concat([f.line(), f.node(throws)]);
        docs.push(f.group(signature_continuation(f, clause)));
    }
    docs.push(match child(node, "body") {
        Some(body) => f.concat([f.space(), f.node(body)]),
        None => f.text(";"),
    });
    f.concat(docs)
}

fn method_header<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let header = || {
        parts(node)
            .filter(|part| !matches!(part.kind(), "throws" | ";") && !is_field(*part, "body"))
    };
    let Some(name) = child(node, "name") else {
        return declaration_parts(f, header());
    };
    let mut prefix = header()
        .take_while(|part| part.start() < name.start())
        .peekable();
    let (modifiers, has_keyword) = take_modifiers(f, &mut prefix);
    let type_parameters = prefix.next_if(|part| part.kind() == "type_parameters");
    let has_type = prefix.peek().is_some();
    let result = join_pieces(f, prefix);
    let rest = join_pieces(f, header().filter(|part| part.start() > name.start()));
    let name = f.node(name);
    let saves_space =
        |first: Doc| has_keyword || !f.is_within(first, 2 * f.rules.indent().width() - 1);
    let (first, next) = match (type_parameters.map(|part| f.node(part)), has_type) {
        (Some(parameters), true) if saves_space(parameters) => {
            (parameters, f.group(f.concat([result, f.line(), name])))
        }
        (Some(parameters), true) => (f.concat([parameters, f.space(), result]), name),
        (Some(parameters), false) => (parameters, name),
        (None, true) => (result, name),
        (None, false) => return f.concat([modifiers, name, rest]),
    };
    let signature = if saves_space(first) {
        wrap_signature(f, first, next, rest)
    } else {
        f.concat([first, f.space(), next, rest])
    };
    f.concat([modifiers, signature])
}

fn wrap_signature(f: &Formatter, first: Doc, next: Doc, rest: Doc) -> Doc {
    let id = f.group_id();
    let continuation = signature_continuation(f, f.concat([f.line(), next]));
    let header = f.group_with_id(id, f.concat([first, continuation]));
    let rest = f.if_group_breaks(id, signature_continuation(f, rest), rest);
    f.concat([header, rest])
}

fn signature_continuation(f: &Formatter, content: Doc) -> Doc {
    f.indent(f.indent(content))
}

pub fn parameters<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let items: Vec<Doc> = node.code_children().map(|part| f.node(part)).collect();
    if items.is_empty() {
        return super::empty_list(f, node, "(", ")");
    }
    layouts::list(
        f,
        List {
            open: "(",
            close: ")",
            items,
            trailing_comma: false,
            is_broken: false,
        },
    )
}

/// `<A, B>`
pub fn type_list<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let items: Vec<Doc> = node.code_children().map(|part| f.node(part)).collect();
    if node.kind() == "type_arguments" {
        let types = f.join(f.text(", "), items.iter().copied());
        if f.is_within(types, UNBROKEN_TYPES) {
            return f.concat([f.text("<"), types, f.text(">")]);
        }
    }
    layouts::list(
        f,
        List {
            open: "<",
            close: ">",
            items,
            trailing_comma: false,
            is_broken: false,
        },
    )
}

pub fn annotation_arguments<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut values = node.code_children();
    if let (Some(only), None) = (values.next(), values.next()) {
        let value = child(only, "value")
            .filter(|_| only.kind() == "element_value_pair")
            .unwrap_or(only);
        let hugs = is_annotation(value)
            || value.kind() == "element_value_array_initializer"
            || texts::is_text_block(value);
        if hugs && !super::has_comments(f, only) {
            return f.concat([f.text("("), f.node(only), f.text(")")]);
        }
    }
    parameters(f, node)
}

/// `key = value` in an annotation.
pub fn element_value<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (Some(key), Some(value)) = (child(node, "key"), child(node, "value")) else {
        return pieces(f, node);
    };
    let left = f.concat([f.node(key), f.text(" =")]);
    f.group(expressions::assign(f, left, value))
}
