use tree_sitter::{Node, Tree};

use crate::tree;

pub(super) fn template_view(source: &str, tree: &Tree) -> Option<String> {
    if !source.contains("{{") {
        return None;
    }
    let mut view = Interpolations {
        source,
        visited: 0,
        copied: 0,
        masked: String::new(),
    };
    let root = tree.root_node();
    let mut cursor = root.walk();
    for block in root.named_children(&mut cursor) {
        let Some(open) = block.named_child(0) else {
            continue;
        };
        if block.kind() != "element"
            || open.kind() != "start_tag"
            || !open
                .named_child(0)
                .is_some_and(|tag| &source[tag.byte_range()] == "template")
        {
            continue;
        }
        tree::walk(block, |node, _| {
            if node.kind() == "text" {
                view.expressions(node);
                return false;
            }
            !verbatim(source, node)
        });
    }
    if view.copied == 0 {
        return None;
    }
    view.masked.push_str(&source[view.copied..]);
    Some(view.masked)
}

fn verbatim(source: &str, node: Node) -> bool {
    if node.kind() != "element" {
        return false;
    }
    let Some(open) = node.named_child(0) else {
        return false;
    };
    let mut cursor = open.walk();
    open.named_children(&mut cursor)
        .filter(|attr| attr.kind() == "attribute")
        .filter_map(|attr| attr.named_child(0))
        .any(|key| &source[key.byte_range()] == "v-pre")
}

struct Interpolations<'a> {
    source: &'a str,
    visited: usize,
    copied: usize,
    masked: String,
}

impl Interpolations<'_> {
    fn expressions(&mut self, node: Node) {
        for (at, _) in self.source[node.byte_range()].match_indices("{{") {
            let start = node.start_byte() + at + 2;
            if start < self.visited {
                continue;
            }
            // A less-than token can make the HTML parser end the text node inside the expression.
            // Vue ends the interpolation at the first closing delimiter, even in a string.
            let Some((body, _)) = self.source[start..].split_once("}}") else {
                self.visited = self.source.len();
                return;
            };
            let end = start + body.len();
            self.visited = end + 2;
            if !body.contains('<') || !is_expression(body) {
                continue;
            }
            self.masked.push_str(&self.source[self.copied..start]);
            self.masked.push_str(&body.replace('<', " "));
            self.copied = end;
        }
    }
}

fn is_expression(source: &str) -> bool {
    let wrapped = format!("({source}\n)");
    let Ok((_, Some(tree))) = super::parse("typescript", &wrapped) else {
        return false;
    };
    let root = tree.root_node();
    !root.has_error()
        && root.named_child_count() == 1
        && root
            .named_child(0)
            .and_then(|item| item.named_child(0))
            .is_some_and(|expression| expression.kind() == "parenthesized_expression")
}
