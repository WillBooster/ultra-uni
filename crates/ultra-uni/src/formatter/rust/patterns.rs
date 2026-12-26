//! Patterns.

use super::{
    Layout,
    calls::Brackets,
    lists::{Entry, Item, ListFormat, Tactic, Trailing, tactic_within, write},
    shape::Shape,
    text::{is_multi_line, last_line, width},
};
use crate::{formatter::LINE_WIDTH, syntax::Node};

/// Alternatives up to this width fill their lines.
const SHORT_PATTERN: usize = 20;

/// The widest `Name { a, b }` on one line, counted between the braces.
const STRUCT_WIDTH: usize = 18;

fn collect_alternatives(node: Node) -> Option<(Vec<Node>, Vec<Node>)> {
    let mut patterns = Vec::new();
    let mut comments = Vec::new();
    let mut current = node;
    loop {
        comments.extend(current.children().filter(|child| child.is_extra()));
        let children: Vec<Node> = alternatives_of(current).collect();
        let has_leading_bar = children.len() == 1;
        children.first()?;
        patterns.extend(children[usize::from(!has_leading_bar)..].iter().rev());
        if has_leading_bar {
            break;
        }
        current = children[0];
        if current.kind() != "or_pattern" {
            patterns.push(current);
            break;
        }
    }
    patterns.reverse();
    Some((patterns, comments))
}

impl<'t> Layout<'t> {
    pub fn pattern(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        match node.kind() {
            "or_pattern" => self.alternatives(node, shape),
            "slice_pattern" => {
                let mut brackets = Brackets::square(self.items(node)?);
                brackets.limit = LINE_WIDTH;
                self.brackets(&brackets, shape)
            }
            "tuple_struct_pattern" => {
                let ty = self.node(node.field("type")?, shape.narrower(2)?)?;
                let children: Vec<Node> = node.children().collect();
                let open = children.iter().position(|child| child.kind() == "(")?;
                let list = self.items_of(&children[open + 1..children.len() - 1])?;
                let mut brackets = Brackets::parentheses(&ty, list);
                brackets.limit = LINE_WIDTH;
                self.brackets(&brackets, shape)
            }
            "struct_pattern" => {
                let ty = self.node(node.field("type")?, shape.narrower(2)?)?;
                let children: Vec<Node> = node.children().collect();
                let open = children.iter().position(|child| child.kind() == "{")?;
                let list = self.items_of(&children[open + 1..children.len() - 1])?;
                if list.items.is_empty() && list.rest.is_empty() {
                    return Some(format!("{ty} {{}}"));
                }
                self.fields(&ty, list, STRUCT_WIDTH, shape)
            }
            "remaining_field_pattern" => Some("..".to_owned()),
            "field_pattern" | "captured_pattern" | "reference_pattern" | "ref_pattern"
            | "box_pattern" | "mut_pattern" => self.prefixed_pattern(node, shape),
            _ => self.type_or_path(node, shape),
        }
    }

    /// Words, `name @`, `name:`, or `&` before a pattern.
    fn prefixed_pattern(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut children: Vec<Node> = node.children().collect();
        let last = children.pop()?;
        let split = children
            .iter()
            .position(|child| child.kind() != "attribute_item")
            .unwrap_or(children.len());
        let (attributes, before) = children.split_at(split);
        let mut prefix = String::new();
        for &child in before {
            if child.kind() == ":" {
                prefix.truncate(prefix.trim_end().len());
            }
            prefix.push_str(self.text(child));
            if !matches!(child.kind(), "&" | "&&") {
                prefix.push(' ');
            }
        }
        let pattern = self.node(last, shape.after(prefix.len())?)?;
        let start = before.first().unwrap_or(&last).start();
        Some(self.with_attributes(attributes, start, prefix + &pattern, shape))
    }

    fn alternatives(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let (patterns, mut comments) = collect_alternatives(node)?;
        let mut items: Vec<Item> = patterns.iter().map(|&pattern| Item::new(pattern)).collect();
        comments.sort_by_key(|comment| comment.start());
        for comment in comments {
            let item = items
                .iter_mut()
                .rfind(|item| item.node().start() < comment.start())?;
            if item.has_comments() || self.breaks_between(item.node().end(), comment.start()) > 0 {
                return None;
            }
            item.after.push(comment);
        }
        let entries = self.entries(&items, shape, |item| self.node(item.node(), shape));
        let mut tactic = tactic_within(&entries, " |", shape.width);
        let is_short = |(pattern, entry): (&Node<'t>, &Entry)| {
            width(entry.text()) <= SHORT_PATTERN && is_short(*pattern)
        };
        if tactic == Tactic::Vertical
            && !entries.iter().any(Entry::is_multi_line)
            && patterns.iter().zip(&entries).all(is_short)
        {
            tactic = Tactic::Mixed;
        }
        let format = ListFormat {
            separator: if tactic == Tactic::Horizontal {
                " |"
            } else {
                "|"
            },
            is_leading: tactic != Tactic::Horizontal,
            ..ListFormat::commas(tactic, Trailing::Never, shape)
        };
        write(&entries, &format)
    }

    /// A function parameter, or one of a closure with a type.
    pub fn parameter(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        if node.children().any(Node::is_extra) {
            return None;
        }
        let mut result = String::new();
        for child in node.children() {
            match child.kind() {
                ":" => {
                    result.truncate(result.trim_end().len());
                    result.push_str(": ");
                }
                "&" => result.push('&'),
                _ => {
                    let used = if is_multi_line(&result) {
                        width(last_line(&result)).saturating_sub(shape.indentation())
                    } else {
                        width(&result)
                    };
                    let text = match child.kind() {
                        "..." => "...".to_owned(),
                        _ => self.node(child, shape.after(used)?)?,
                    };
                    result.push_str(&text);
                    result.push(' ');
                }
            }
        }
        result.truncate(result.trim_end().len());
        Some(result)
    }
}

/// The patterns around the bar of an `or_pattern`. The grammar has no name for `_`.
pub fn alternatives_of(node: Node) -> impl Iterator<Item = Node> {
    node.children()
        .filter(|child| !child.is_extra() && child.kind() != "|")
}

/// Whether the pattern is a name or a literal, possibly inside one pair of parentheses.
fn is_short(node: Node) -> bool {
    match node.kind() {
        "tuple_struct_pattern" => {
            node.code_children().count() <= 2
                && node
                    .field("type")
                    .is_some_and(|ty| ty.kind() == "identifier")
        }
        "tuple_pattern" | "slice_pattern" => node.code_children().count() <= 1,
        "reference_pattern" | "box_pattern" => node.code_children().all(is_short),
        kind => {
            matches!(kind, "identifier" | "_" | "remaining_field_pattern")
                || kind.ends_with("_literal")
        }
    }
}
