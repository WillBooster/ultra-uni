mod expressions;
mod statements;

use super::{
    CommentContext, Doc, Formatter, Indent, LanguageFormatter, Placement, Preserved, directives,
    layouts,
};
use crate::syntax::{Node, SyntaxTree};

pub struct Php;

impl LanguageFormatter for Php {
    // 262,146 nodes of simple assignments take 112 MiB before the caller copies the output.
    fn wasm_node_limit(&self) -> usize {
        240_000
    }

    fn indent(&self) -> Indent {
        Indent::Spaces(4)
    }

    fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        if node.kind() == "program" {
            return statements::program(f, node);
        }
        if node.first_child().is_none() || is_literal(node.kind()) {
            return f.verbatim(node.range());
        }
        if self.has_lines(node) {
            return statements::block(f, node);
        }
        if f.has_dangling_comments(node) {
            let mut items = parts(node);
            if let (Some(open), Some(close), None) = (items.next(), items.next(), items.next())
                && matches!((open.kind(), close.kind()), ("[", "]") | ("(", ")"))
            {
                return layouts::block(f, node, f.node(open), None, f.node(close));
            }
            return f.verbatim(node.range());
        }
        let doc = expressions::expression(f, node)
            .or_else(|| statements::statement(f, node))
            .unwrap_or_else(|| pieces(f, node, parts(node)));
        // The grammar can hide adjacent closing and opening tags in the statement terminator.
        if node.kind().ends_with("_statement")
            && let Some(last) = node.children().last()
            && !f.source()[last.end()..node.end()].trim().is_empty()
        {
            return f.concat([doc, f.verbatim(last.end()..node.end())]);
        }
        doc
    }

    fn has_lines(&self, node: Node) -> bool {
        matches!(
            node.kind(),
            "program"
                | "compound_statement"
                | "declaration_list"
                | "enum_declaration_list"
                | "switch_block"
                | "match_block"
                | "property_hook_list"
        )
    }

    fn moves_comments(&self) -> bool {
        true
    }

    fn changed_coverage(&self, before: &SyntaxTree, after: &SyntaxTree) -> Vec<Preserved> {
        if !before
            .nodes()
            .any(|node| self.is_comment(node) && directive(node).is_some())
        {
            return Vec::new();
        }
        directives::changed_coverage(self, before, after, directive)
    }

    fn place_comment<'a>(&self, context: &CommentContext<'a>) -> Option<Placement<'a>> {
        if context.follows_token
            && !context.precedes_token
            && (matches!(
                context.enclosing.kind(),
                "binary_expression" | "conditional_expression"
            ) || expressions::uses_assignment_layout(context.enclosing.kind()))
            && let Some(right) = context.following
        {
            return Some(Placement::Leading(right));
        }
        if self.has_lines(context.enclosing)
            && context.preceding.is_none()
            && !context.starts_line
            && context.ends_line
        {
            return Some(Placement::Dangling(context.enclosing));
        }
        None
    }

    fn preserves_ending(&self, root: Node) -> bool {
        root.children().last().is_none_or(|last| match last.kind() {
            "text" => true,
            "text_interpolation" => !ends_in_php(last),
            _ => false,
        })
    }

    fn keeps_crlf_in_literals(&self) -> bool {
        true
    }

    fn adds_commas(&self) -> bool {
        false
    }
}

// A location such as `__LINE__ - 17` points at another statement. Even the
// spacing fallback can insert line breaks, so only clean trailing whitespace.
pub(super) fn keep_line_offsets(source: &str, tree: Option<&tree_sitter::Tree>) -> Option<String> {
    if !source.contains("__") {
        return None;
    }
    let parsed;
    let tree = match tree {
        Some(tree) => tree,
        None => {
            parsed = crate::parse::parse("php", source).ok()?.1?;
            &parsed
        }
    };
    if tree.root_node().has_error() {
        return None;
    }
    let mut relative = false;
    crate::tree::walk(tree.root_node(), |node, _| {
        if !relative
            && node.kind() == "name"
            && source[node.byte_range()].eq_ignore_ascii_case("__LINE__")
        {
            relative = std::iter::successors(node.parent(), |node| node.parent())
                .find(|parent| parent.kind() != "parenthesized_expression")
                .is_some_and(|parent| {
                    parent.kind() == "binary_expression"
                        && parent
                            .child_by_field_name("operator")
                            .is_some_and(|op| matches!(op.kind(), "+" | "-"))
                });
        }
        !relative
    });
    relative.then(|| crate::format::format("php", source, Some(tree), &[]))
}

fn directive(node: Node) -> Option<bool> {
    let text = node.text();
    if text.contains("@psalm-suppress") {
        return Some(true);
    }
    let following = crate::layout::php_directive_following_rows(text)?;
    if following == 0 || text.contains("@phpstan-ignore-line") {
        return Some(false);
    }
    let before = node.source()[..node.start()].trim_end_matches([' ', '\t']);
    Some(text.contains("@phpstan-ignore-next-line") || before.is_empty() || before.ends_with('\n'))
}

fn ends_in_php(node: Node) -> bool {
    node.kind() == "php_tag"
        || node
            .children()
            .last()
            .is_some_and(|last| last.kind() == "php_tag")
}

fn is_literal(kind: &str) -> bool {
    matches!(
        kind,
        "string"
            | "encapsed_string"
            | "heredoc"
            | "nowdoc"
            | "shell_command_expression"
            | "text_interpolation"
            | "text"
    )
}

fn parts<'a>(node: Node<'a>) -> impl Iterator<Item = Node<'a>> {
    node.children().filter(|child| !child.is_extra())
}

fn pieces<'a>(
    f: &Formatter<'a>,
    parent: Node<'a>,
    children: impl IntoIterator<Item = Node<'a>>,
) -> Doc {
    let mut docs = Vec::new();
    let mut previous = None;
    let mut parameters = None;
    for child in children {
        if let Some(left) = previous {
            let separator = match (child.kind(), parameters) {
                ("compound_statement", Some(id)) => f.if_group_breaks(id, f.space(), f.hard_line()),
                _ => gap(f, parent, left, child),
            };
            docs.push(separator);
        }
        let doc = f.node(child);
        if child.kind() == "formal_parameters"
            && matches!(parent.kind(), "function_definition" | "method_declaration")
        {
            let id = f.group_id();
            parameters = Some(id);
            docs.push(f.group_with_id(id, doc));
        } else {
            docs.push(doc);
        }
        previous = Some(child);
    }
    f.concat(docs)
}

fn gap<'a>(f: &Formatter<'a>, parent: Node<'a>, left: Node<'a>, right: Node<'a>) -> Doc {
    let (owner, a, b) = (parent.kind(), left.kind(), right.kind());
    if a == "attribute_list" && !owner.ends_with("parameter") || owner == "attribute_list" {
        return f.hard_line();
    }
    if matches!(b, "declaration_list" | "enum_declaration_list") && owner != "anonymous_class" {
        return f.hard_line();
    }
    if matches!(
        owner,
        "unary_op_expression"
            | "error_suppression_expression"
            | "by_ref"
            | "update_expression"
            | "optional_type"
            | "union_type"
            | "intersection_type"
            | "disjunctive_normal_form_type"
            | "variadic_unpacking"
            | "namespace_name"
            | "qualified_name"
            | "relative_name"
            | "variable_name"
            | "dynamic_variable_name"
            | "declare_directive"
    ) {
        return f.empty();
    }
    if matches!(
        a,
        "(" | "[" | "#[" | "->" | "?->" | "::" | "\\" | "$" | "..." | "reference_modifier"
    ) || matches!(
        b,
        ")" | "]" | ";" | "," | "->" | "?->" | "::" | "\\" | "arguments" | "colon_block"
    ) {
        return f.empty();
    }
    match (a, b) {
        ("?", ":") | ("{", _) | (_, "}") => f.empty(),
        (_, "formal_parameters") if a != "function" => f.empty(),
        (_, "[") if owner == "subscript_expression" => f.empty(),
        (_, ":") if owner != "conditional_expression" => f.empty(),
        (_, "(") if matches!(owner, "declare_statement" | "cast_expression") => f.empty(),
        ("&", _) if owner == "reference_assignment_expression" => f.empty(),
        _ => f.space(),
    }
}
