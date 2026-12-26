use tree_sitter::{Node, Tree};

use crate::tree;

pub(super) fn template_view(source: &str, tree: &Tree) -> Option<String> {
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
        if block.kind() != "element" || open.kind() != "start_tag" {
            continue;
        }
        if !html_template(source, open) {
            if let Some(close) = block
                .named_children(&mut block.walk())
                .last()
                .filter(|node| node.kind() == "end_tag")
            {
                view.mask(open.end_byte(), close.start_byte());
            }
            continue;
        }
        tree::walk(block, |node, _| {
            if node.kind() == "text" || node.is_error() && node.start_byte() < view.copied {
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

pub(crate) fn html_template(source: &str, open: Node) -> bool {
    open.named_child(0)
        .is_some_and(|tag| &source[tag.byte_range()] == "template")
        && attribute(source, open, "lang").is_none_or(|lang| lang == "html")
}

pub(crate) fn attribute<'s>(source: &'s str, tag: Node, key: &str) -> Option<&'s str> {
    let mut cursor = tag.walk();
    let attr = tag.named_children(&mut cursor).find(|node| {
        node.kind() == "attribute"
            && node
                .named_child(0)
                .is_some_and(|name| source[name.byte_range()].eq_ignore_ascii_case(key))
    })?;
    Some(attr.named_child(1).map_or("", |value| {
        source[value.byte_range()].trim_matches(['"', '\''])
    }))
}

fn verbatim(source: &str, node: Node) -> bool {
    node.kind() == "element"
        && node
            .named_child(0)
            .is_some_and(|open| attribute(source, open, "v-pre").is_some())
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
            // Recovery can put the next interpolation in the same error node. A fresh
            // markup delimiter ends that text run. Resume only at another parsed text node.
            if node.is_error() && self.source[self.visited..start].contains('<') {
                return;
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
            self.mask(start, end);
        }
    }

    fn mask(&mut self, start: usize, end: usize) {
        if start < self.copied || !self.source[start..end].contains(['<', '&']) {
            return;
        }
        self.masked.push_str(&self.source[self.copied..start]);
        self.masked
            .push_str(&self.source[start..end].replace(['<', '&'], " "));
        self.copied = end;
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
