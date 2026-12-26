//! Attributes.

use super::{
    Context, Layout,
    calls::{ATTRIBUTE_WIDTH, Brackets},
    lists::Trailing,
    shape::Shape,
    text::{is_multi_line, width},
};
use crate::syntax::Node;

/// The columns that `#[derive()]` takes, as rustfmt counts them.
const DERIVE_MARGIN: usize = 11;

/// Whether an attribute asks to keep the code after it, as `#[rustfmt::skip]` does.
pub fn is_skip(node: Node) -> bool {
    let text = node.text();
    node.kind().ends_with("attribute_item")
        && text.starts_with('#')
        && text.contains("rustfmt::skip")
}

pub fn skips_file(root: Node) -> bool {
    root.children()
        .any(|node| node.kind() == "inner_attribute_item" && is_skip(node))
}

impl<'t> Layout<'t> {
    /// Attributes and the comments among them, each on a line of its own.
    pub fn attributes(&self, nodes: &[Node<'t>], shape: Shape) -> Option<String> {
        Some(self.remarks(nodes, shape.indentation(), |node| {
            self.attribute(node, shape)
        }))
    }

    pub fn attribute(&self, node: Node<'t>, shape: Shape) -> String {
        let text = self.text(node);
        if !text.starts_with('#') {
            return self.comment(node, shape.indentation());
        }
        let has_comment = (node.index()..node.subtree_end()).any(|index| {
            let node = self.tree.node(index);
            node.is_extra() || node.kind().ends_with("comment")
        });
        let formatted = if has_comment {
            None
        } else {
            self.attribute_content(node, shape)
        };
        formatted.unwrap_or_else(|| self.verbatim(&[node], shape.indentation()))
    }

    fn attribute_content(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let prefix = match node.kind() {
            "inner_attribute_item" => "#![",
            _ => "#[",
        };
        let attribute = node.children().find(|child| child.kind() == "attribute")?;
        let tokens: Vec<Node> = attribute.children().collect();
        let shape = shape.after(prefix.len())?.narrower(1)?;
        let is_unsafe = tokens.len() == 2 && self.text(tokens[0]) == "unsafe";
        if is_unsafe {
            let inner: Vec<Node> = tokens[1].children().collect();
            let shape = shape.after("unsafe(".len())?.narrower(1)?;
            let content = self.meta(&inner[1..inner.len() - 1], shape)?;
            return Some(format!("{prefix}unsafe({content})]"));
        }
        Some(format!("{prefix}{}]", self.meta(&tokens, shape)?))
    }

    /// `path`, `path = literal`, `path(meta, ...)`, or a literal. Other tokens have no layout.
    pub fn meta(&self, tokens: &[Node<'t>], shape: Shape) -> Option<String> {
        self.cached(*tokens.first()?, shape, Context::Attribute, || {
            self.meta_content(tokens, shape)
        })
    }

    fn meta_content(&self, tokens: &[Node<'t>], shape: Shape) -> Option<String> {
        let (last, before) = tokens.split_last()?;
        if last.kind() == "token_tree" {
            if last.children().next()?.kind() != "(" {
                return None;
            }
            let prefix = self.meta_path(before)?;
            let list = self.items(*last)?;
            let derive = prefix == "derive";
            let limit = if derive {
                shape.width.saturating_sub(DERIVE_MARGIN)
            } else {
                ATTRIBUTE_WIDTH
            };
            let trailing = if derive {
                Trailing::Vertical
            } else if list.has_trailing_separator {
                Trailing::Always
            } else {
                Trailing::Never
            };
            let brackets = Brackets {
                limit,
                trailing,
                fills: derive,
                ..Brackets::parentheses(&prefix, list)
            };
            return self.brackets(&brackets, shape);
        }
        if let [path @ .., equals, value] = tokens
            && equals.kind() == "="
            && is_value(*value)
        {
            return Some(format!("{} = {}", self.meta_path(path)?, self.text(*value)));
        }
        if tokens.len() == 1 && is_value(*last) {
            return Some(self.text(*last).to_owned());
        }
        self.meta_path(tokens)
    }

    fn meta_path(&self, tokens: &[Node<'t>]) -> Option<String> {
        let mut path = String::new();
        for (i, &token) in tokens.iter().enumerate() {
            let valid = if i % 2 == 1 {
                token.kind() == "::"
            } else {
                is_word(token)
            };
            if !valid {
                return None;
            }
            path.push_str(self.text(token));
        }
        (!tokens.is_empty()).then_some(path)
    }

    /// Attributes before a parameter, on its line if they were.
    pub fn with_attributes(
        &self,
        attributes: &[Node<'t>],
        start: usize,
        text: String,
        shape: Shape,
    ) -> Option<String> {
        let Some(last) = attributes.last() else {
            return Some(text);
        };
        let result = self.attributes(attributes, shape)?;
        let is_beside = !is_multi_line(&result)
            && !result.starts_with("//")
            && self.breaks_between(self.end(*last), start) == 0
            && width(&result) + 1 + width(&text) <= shape.width;
        let separator = if is_beside {
            " ".to_owned()
        } else {
            shape.line_break()
        };
        Some(result + &separator + &text)
    }
}

fn is_word(node: Node) -> bool {
    node.is_named() && !is_value(node) && !matches!(node.kind(), "token_tree" | "metavariable")
        || node.text().chars().all(|char| char.is_ascii_alphanumeric())
}

fn is_value(node: Node) -> bool {
    node.kind().ends_with("_literal")
}
