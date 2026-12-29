use super::{
    Doc, Formatter, Indent, LanguageFormatter, Normalized, Preserved, Profile, directives, layouts,
};
use crate::syntax::{Node, SyntaxTree};

pub struct Graphql(pub Profile);

impl LanguageFormatter for Graphql {
    fn profile(&self) -> Profile {
        self.0
    }

    // A series of 4096 operations nested 32 levels deep takes 153 MiB with full layout.
    fn wasm_node_limit(&self) -> usize {
        300_000
    }

    fn indent(&self) -> Indent {
        Indent::Spaces(2)
    }

    fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        if node.kind() == "document" {
            let definitions: Vec<_> = node.code_children().collect();
            return layouts::lines(f, &definitions, |_, _| true)
                .unwrap_or_else(|| f.dangling_comments(node));
        }
        if node.first_child().is_none() {
            return f.literal(node.text());
        }
        if self.has_lines(node) {
            return block(f, node);
        }
        if f.has_dangling_comments(node)
            && node.kind() != "list_value"
            && node.kind() != "object_value"
        {
            return f.verbatim(node.range());
        }
        match node.kind() {
            "arguments" | "variable_definitions" | "arguments_definition" => {
                list(f, node, ["(", ")"])
            }
            "list_value" => list(f, node, ["[", "]"]),
            "object_value" => list(f, node, ["{", "}"]),
            "directives" => f.join(
                f.line(),
                node.code_children().map(|directive| f.node(directive)),
            ),
            "schema_definition" | "schema_extension" => schema(f, node),
            "union_member_types" | "implements_interfaces" | "directive_locations" => {
                alternatives(f, node)
            }
            _ => sequence(f, parts(node)),
        }
    }

    fn has_lines(&self, node: Node) -> bool {
        matches!(
            node.kind(),
            "document"
                | "selection_set"
                | "fields_definition"
                | "enum_values_definition"
                | "input_fields_definition"
        )
    }

    fn normalize<'a>(&self, node: Node<'a>) -> Normalized<'a> {
        if node.kind() == "," {
            Normalized::Skip
        } else {
            Normalized::Keep
        }
    }

    fn moves_comments(&self) -> bool {
        true
    }

    fn changed_coverage(&self, before: &SyntaxTree, after: &SyntaxTree) -> Vec<Preserved> {
        if !before.source.contains("-disable-") {
            return Vec::new();
        }
        directives::changed_coverage(self, before, after, |comment| {
            let text = comment.text().strip_prefix('#')?.trim_start();
            let next = crate::layout::is_about_next_line(text);
            (next || crate::layout::is_about_same_line(text)).then_some(next)
        })
    }

    fn is_sound(&self, tree: &SyntaxTree, _is_output: bool) -> bool {
        tree.is_formattable()
    }
}

fn block<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let children: Vec<_> = node.code_children().collect();
    let lines = layouts::lines(f, &children, |_, next| described(next));
    layouts::block(f, node, f.text("{"), lines, f.text("}"))
}

fn described(node: Node) -> bool {
    node.first_child()
        .is_some_and(|child| child.kind() == "description")
}

fn schema<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = parts(node);
    let mut head = Vec::new();
    for child in parts.by_ref() {
        if child.kind() == "{" {
            let fields = parts.filter(|child| child.is_named());
            let body = layouts::block(
                f,
                node,
                f.text("{"),
                Some(f.join_lines(fields)),
                f.text("}"),
            );
            return f.concat([sequence(f, head), f.space(), body]);
        }
        head.push(child);
    }
    sequence(f, head)
}

fn list<'a>(f: &Formatter<'a>, node: Node<'a>, brackets: [&'static str; 2]) -> Doc {
    if f.has_dangling_comments(node) {
        return layouts::block(f, node, f.text(brackets[0]), None, f.text(brackets[1]));
    }
    let mut body = Vec::new();
    for item in node.code_children() {
        if !body.is_empty() {
            body.push(f.if_break(f.empty(), f.text(",")));
            body.push(f.line());
            if described(item) {
                body.push(f.hard_line());
            }
        }
        body.push(f.node(item));
    }
    let edge = if node.kind() == "object_value" && !body.is_empty() {
        f.line()
    } else {
        f.soft_line()
    };
    let body = f.concat(body);
    layouts::enclosed(f, brackets, edge, body, false, false)
}

fn alternatives<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    for child in parts(node) {
        if !docs.is_empty() {
            docs.push(if matches!(child.kind(), "|" | "&") {
                f.line()
            } else {
                f.space()
            });
        }
        docs.push(f.node(child));
    }
    f.group(f.indent(f.concat(docs)))
}

fn parts<'a>(node: Node<'a>) -> impl Iterator<Item = Node<'a>> {
    node.children()
        .filter(|child| !child.is_extra() && child.kind() != ",")
}

fn sequence<'a>(f: &Formatter<'a>, items: impl IntoIterator<Item = Node<'a>>) -> Doc {
    let mut previous: Option<Node> = None;
    let mut docs = Vec::new();
    for child in items {
        if previous.is_some() && child.kind() == "directives" {
            docs.push(f.group(f.indent(f.concat([f.line(), f.node(child)]))));
            previous = Some(child);
            continue;
        }
        if let Some(left) = previous {
            docs.push(gap(f, left.kind(), child.kind()));
        }
        docs.push(f.node(child));
        previous = Some(child);
    }
    f.concat(docs)
}

fn gap(f: &Formatter, left: &str, right: &str) -> Doc {
    match (left, right) {
        ("description", _) => f.hard_line(),
        ("$" | "@" | "[", _) | ("...", "fragment_name") => f.empty(),
        (_, ":" | "!" | "]" | "arguments" | "arguments_definition" | "variable_definitions") => {
            f.empty()
        }
        _ => f.space(),
    }
}
