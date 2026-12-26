//! Checks that the output is the same program as the source.

use std::borrow::Cow;

use super::{
    comments::without_returns, docs::is_constraint, expressions::normalized_number,
    statements::parts,
};
use crate::syntax::{Node, SyntaxTree};

pub fn is_same_code(before: &SyntaxTree, after: &SyntaxTree) -> bool {
    events(before).eq(events(after)) && imports(before) == imports(after)
}

/// Compares the words of all comments, because documentation gets a new layout, in which links and
/// directives move to its end.
pub fn has_same_comments(before: &SyntaxTree, after: &SyntaxTree) -> bool {
    comment_words(before) == comment_words(after) && preambles(before) == preambles(after)
}

/// The lines of the C code in the comments above `import "C"`.
fn preambles<'t>(tree: &'t SyntaxTree<'t>) -> Vec<&'t str> {
    let mut preambles = Vec::new();
    let mut above = Vec::new();
    for node in tree.root().children() {
        match node.kind() {
            "comment" => above.push(node),
            "\n" => {}
            "import_declaration" if node.text().ends_with("\"C\"") => preambles.append(&mut above),
            _ => above.clear(),
        }
    }
    let lines = preambles.into_iter().flat_map(|node| node.text().lines());
    lines.map(str::trim_end).collect()
}

fn comment_words<'t>(tree: &'t SyntaxTree<'t>) -> Vec<&'t str> {
    let mut words: Vec<&str> = tree
        .nodes()
        .filter(|node| node.kind() == "comment" && !is_constraint(node.text()))
        .flat_map(|node| node.text().split(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty())
        .collect();
    words.sort_unstable();
    words
}

/// Each package that the file imports, in an order that does not depend on the source.
fn imports<'t>(tree: &'t SyntaxTree<'t>) -> Vec<(&'t str, &'t str)> {
    let text = |node: Option<Node<'t>>| node.map_or("", Node::text).trim_matches(['"', '`']);
    let mut imports: Vec<(&str, &str)> = parts(tree.root())
        .filter(|node| node.kind() == "import_declaration")
        .flat_map(parts)
        .flat_map(|node| {
            let specs = (node.kind() == "import_spec_list").then(|| parts(node));
            let single = (node.kind() == "import_spec").then_some(node);
            specs.into_iter().flatten().chain(single)
        })
        .map(|spec| (text(spec.field("path")), text(spec.field("name"))))
        .collect();
    imports.sort_unstable();
    imports.dedup();
    imports
}

/// The depth, kind, and text of the parts that the layout cannot change.
// code-gauge-allow functionNcss -- one arm per kind of node
fn events<'t>(tree: &'t SyntaxTree<'t>) -> impl Iterator<Item = (u32, &'t str, Cow<'t, str>)> {
    let mut open: Vec<(usize, u32)> = Vec::new();
    let mut index = 0;
    std::iter::from_fn(move || {
        while index < tree.len() {
            let node = tree.node(index);
            while open.pop_if(|(end, _)| *end <= index).is_some() {}
            let depth = open.last().map_or(0, |&(_, depth)| depth);
            index += 1;
            let text = match node.kind() {
                "comment" | "empty_statement" | "\n" | ";" | "," | "(" | ")" => continue,
                "import_declaration" => {
                    index = node.subtree_end();
                    continue;
                }
                "parenthesized_expression"
                | "parenthesized_type"
                | "for_clause"
                | "statement_list"
                | "parameter_list"
                | "parameter_declaration" => {
                    open.push((node.subtree_end(), depth));
                    continue;
                }
                "int_literal" | "float_literal" | "imaginary_literal" => {
                    normalized_number(node.text())
                }
                "interpreted_string_literal" => node.text().into(),
                "raw_string_literal" => without_returns(node.text()),
                _ if node.first_child().is_none() => node.text().into(),
                kind => {
                    open.push((node.subtree_end(), depth + 1));
                    return Some((depth, kind, "".into()));
                }
            };
            index = node.subtree_end();
            return Some((depth, node.kind(), text));
        }
        None
    })
}
