use super::{Node, Writer};
use crate::{
    parse::vue::attribute,
    syntax::{SyntaxTree, css},
    tree,
};

pub(super) fn styled(source: &str, root: Node) -> bool {
    let mut sensitive = false;
    tree::walk(root, |node, _| {
        if sensitive {
            return false;
        }
        if node.kind() != "style_element" {
            return true;
        }
        if let Some(open) = node.named_child(0)
            && let Some(body) = node.named_child(1).filter(|item| item.kind() == "raw_text")
        {
            let content = &source[body.byte_range()];
            sensitive = match attribute(source, open, "lang").unwrap_or("css") {
                "css" | "" => may_preserve(css::parse_css(content)),
                "scss" => may_preserve(css::parse_scss(content)),
                "less" => may_preserve(css::parse_less(content)),
                _ => true,
            };
        }
        false
    });
    sensitive
}

fn may_preserve(sheet: SyntaxTree) -> bool {
    sheet.nodes().any(|key| {
        matches!(key.kind(), "property" | "name")
            && (key.text().eq_ignore_ascii_case("white-space")
                || key.text().eq_ignore_ascii_case("white-space-collapse"))
            && !key
                .parent()
                .and_then(|decl| decl.children().find(|node| node.kind() == "value"))
                .is_some_and(collapses)
    })
}

fn collapses(value: crate::syntax::Node) -> bool {
    let mut words = value
        .children()
        .flat_map(|item| item.children())
        .filter(|part| !matches!(part.kind(), "space" | "flag"))
        .peekable();
    words.peek().is_some()
        && words.all(|part| {
            part.kind() == "word"
                && matches!(
                    part.text().to_ascii_lowercase().as_str(),
                    "normal" | "nowrap" | "collapse" | "wrap" | "initial"
                )
        })
}

impl Writer<'_> {
    pub(super) fn preformatted(&self, node: Node) -> bool {
        let Some(open) = node.named_child(0) else {
            return false;
        };
        attribute(self.source, open, "style")
            .is_some_and(|text| may_preserve(css::parse_declarations(text)))
            || attribute(self.source, open, "class")
                .is_some_and(|classes| classes.split_ascii_whitespace().any(preserves_spaces))
            || self.has_attribute(open, preserves_spaces)
    }

    pub(super) fn preserve_spacing(&self, parent: Node) -> bool {
        if self.styled && !(self.vue && parent.kind() == "document") {
            return true;
        }
        if parent.kind() != "element" {
            return false;
        }
        let name = self.name(parent);
        if name == "slot" {
            return true;
        }
        self.vue
            && (name.contains('-')
                || name.starts_with(|c: char| c.is_ascii_uppercase())
                || name == "component"
                || parent.named_child(0).is_some_and(|open| {
                    self.has_attribute(open, |key| {
                        matches!(key, "v-slot" | "slot" | "slot-scope")
                            || key.starts_with('#')
                            || key.starts_with("v-slot:")
                    })
                }))
    }

    fn has_attribute(&self, open: Node, check: impl Fn(&str) -> bool) -> bool {
        open.named_children(&mut open.walk()).any(|node| {
            node.kind() == "attribute"
                && node
                    .named_child(0)
                    .is_some_and(|name| check(self.text(name)))
        })
    }
}

fn preserves_spaces(name: &str) -> bool {
    matches!(
        name,
        "whitespace-pre"
            | "whitespace-pre-line"
            | "whitespace-pre-wrap"
            | "whitespace-break-spaces"
    )
}
