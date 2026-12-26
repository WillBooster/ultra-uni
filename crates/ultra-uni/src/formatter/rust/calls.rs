//! Lists between brackets, whose last item can stay beside the bracket and break itself:
//! `call(a, |b| {`.

use super::{
    Layout,
    lists::{Entry, Item, ItemList, ListFormat, Tactic, Trailing, tactic_within, write},
    shape::{INDENT, Shape},
    text::{count_breaks, end_offset, first_line, is_multi_line, last_line, width},
};
use crate::{formatter::LINE_WIDTH, syntax::Node};

/// The widest content of the parentheses of a call on one line.
pub const CALL_WIDTH: usize = 60;
pub const ARRAY_WIDTH: usize = 60;
pub const ATTRIBUTE_WIDTH: usize = 70;

/// Arrays of items up to this width fill their lines.
const SHORT_ITEM: usize = 10;

pub struct Brackets<'a, 't> {
    /// The formatted code before the opening bracket.
    pub prefix: &'a str,
    pub open: &'static str,
    pub close: &'static str,
    pub list: ItemList<'t>,
    /// The widest content on one line.
    pub limit: usize,
    pub trailing: Trailing,
    /// Whether items without a line of their own fill the lines.
    pub fills: bool,
}

impl<'a, 't> Brackets<'a, 't> {
    pub fn parentheses(prefix: &'a str, list: ItemList<'t>) -> Self {
        Self {
            prefix,
            open: "(",
            close: ")",
            list,
            limit: CALL_WIDTH,
            trailing: Trailing::Vertical,
            fills: false,
        }
    }

    pub fn square(list: ItemList<'t>) -> Self {
        Self {
            open: "[",
            close: "]",
            limit: ARRAY_WIDTH,
            ..Self::parentheses("", list)
        }
    }

    pub fn angle(prefix: &'a str, list: ItemList<'t>) -> Self {
        Self {
            open: "<",
            close: ">",
            limit: LINE_WIDTH,
            ..Self::parentheses(prefix, list)
        }
    }
}

impl<'t> Layout<'t> {
    pub fn brackets(&self, brackets: &Brackets<'_, 't>, shape: Shape) -> Option<String> {
        let Brackets {
            prefix,
            open,
            close,
            ref list,
            ..
        } = *brackets;
        if list.items.is_empty() {
            return self.empty_brackets(brackets, shape);
        }
        let used = end_offset(prefix, shape);
        let nested = shape.without_alignment().nested().narrower(1)?;
        let one_line_width = shape.width.saturating_sub(used + 2);
        let one_line = shape
            .after(width(last_line(prefix)) + 1)
            .and_then(|shape| shape.narrower(1))
            .unwrap_or(shape.with_width(0));
        let mut entries = self.entries(&list.items, nested, |item| self.item(item, nested));
        let tactic = if list.rest.is_empty() {
            self.tactic(brackets, &mut entries, one_line, one_line_width)
        } else {
            Tactic::Vertical
        };
        let format = ListFormat::commas(tactic, brackets.trailing, nested);
        let mut content = write(&entries, &format)?;
        self.add_rest(&mut content, &list.rest, nested);
        let rest_of_line = shape.width.saturating_sub(width(last_line(prefix)));
        let is_beside = tactic == Tactic::Horizontal
            && (width(first_line(&content)) < rest_of_line || shape.is_lenient);
        Some(if is_beside {
            format!("{prefix}{open}{content}{close}")
        } else {
            let end = shape.without_alignment().line_break();
            format!("{prefix}{open}{}{content}{end}{close}", nested.line_break())
        })
    }

    fn empty_brackets(&self, brackets: &Brackets<'_, 't>, shape: Shape) -> Option<String> {
        let Brackets {
            prefix,
            open,
            close,
            ref list,
            ..
        } = *brackets;
        let Some(last) = list.rest.last() else {
            if !shape.is_lenient && end_offset(prefix, shape) + 2 > shape.width {
                let end = shape.without_alignment().line_break();
                return Some(format!("{prefix}{open}{end}{close}"));
            }
            return Some(format!("{prefix}{open}{close}"));
        };
        let nested = shape.without_alignment().nested();
        let comments = self.comments(&list.rest, nested.indentation());
        if !self.is_line_comment(*last) && !is_multi_line(&comments) {
            return Some(format!("{prefix}{open}{comments}{close}"));
        }
        let end = shape.without_alignment().line_break();
        Some(format!(
            "{prefix}{open}{}{comments}{end}{close}",
            nested.line_break()
        ))
    }

    /// Chooses the layout, and lets the last entry break beside the bracket if that is it.
    fn tactic(
        &self,
        brackets: &Brackets<'_, 't>,
        entries: &mut [Entry],
        one_line: Shape,
        one_line_width: usize,
    ) -> Tactic {
        let items = &brackets.list.items;
        let limit = brackets.limit.min(one_line_width);
        let count = items.len();
        let last = &items[count - 1];
        let hugs_only = count == 1
            && self.is_expression(last.node())
            && last.nodes.len() == 1
            && brackets.prefix.len() < INDENT;
        let is_nested_meta = count == 1
            && last.nodes.len() > 1
            && last.nodes[last.nodes.len() - 1].kind() == "token_tree";
        if hugs_only
            || is_nested_meta
            || last.nodes.len() == 1 && self.can_break_beside(last.node(), count)
        {
            let forces_one_line = !hugs_only && self.is_method_call(last.node());
            let overflowed = self.with_one_line_chains(forces_one_line, || {
                self.last_beside(brackets, entries, one_line)
            });
            if let Some(overflowed) = overflowed {
                let nested_text = entries[count - 1].text.take();
                entries[count - 1].text = Some(first_line(&overflowed).to_owned());
                if tactic_within(entries, ",", limit) == Tactic::Horizontal {
                    let fits_below = nested_text.filter(|text| {
                        count == 1 && count_breaks(&overflowed) == 1 && !is_multi_line(text)
                    });
                    entries[count - 1].text = Some(fits_below.unwrap_or(overflowed));
                    return Tactic::Horizontal;
                }
                entries[count - 1].text = nested_text;
            }
        }
        let is_only_item_short = count == 1
            && one_line_width != 0
            && !entries[0].has_comment()
            && !is_multi_line(entries[0].text())
            && entries[0].width() <= one_line_width;
        if is_only_item_short {
            return Tactic::Horizontal;
        }
        match tactic_within(entries, ",", limit) {
            Tactic::Vertical => self.vertical_tactic(brackets, entries),
            tactic => tactic,
        }
    }

    fn vertical_tactic(&self, brackets: &Brackets<'_, 't>, entries: &[Entry]) -> Tactic {
        let is_simple = |items: &[Item<'t>]| items.iter().all(|item| self.is_simple_item(item));
        let items = &brackets.list.items;
        let is_short = |entry: &Entry| width(entry.text()) <= SHORT_ITEM;
        if brackets.fills || is_simple(items) && entries.iter().all(is_short) {
            Tactic::Mixed
        } else {
            Tactic::Vertical
        }
    }

    /// The last item in the rest of the line of the bracket.
    fn last_beside(
        &self,
        brackets: &Brackets<'_, 't>,
        entries: &[Entry],
        one_line: Shape,
    ) -> Option<String> {
        let items = &brackets.list.items;
        let item = items.last()?;
        if item.nodes.len() > 1 {
            return self.item(item, one_line);
        }
        let last = item.node();
        let shape = if items.len() == 1 && !self.is_nested_call(last) {
            one_line
        } else {
            let before = &entries[..entries.len() - 1];
            let offset = before.iter().map(|entry| width(entry.text()) + 2).sum();
            let width = one_line.width.min(brackets.limit);
            one_line.with_width(width).after(offset)?
        };
        match last.kind() {
            "closure_expression" => {
                let closures = items
                    .iter()
                    .filter(|item| item.node().kind() == "closure_expression");
                if closures.count() > 1 {
                    None
                } else {
                    self.last_closure(last, shape)
                }
            }
            "if_expression" | "for_expression" | "loop_expression" | "while_expression"
            | "match_expression" => {
                let condition = self.condition_of(last, shape);
                if condition.is_some_and(|condition| is_multi_line(&condition)) {
                    None
                } else {
                    self.node(last, shape)
                }
            }
            _ => self.node(last, shape),
        }
    }

    /// Whether an item can break beside the bracket if it is the last of `count`.
    fn can_break_beside(&self, node: Node<'t>, count: usize) -> bool {
        match node.kind() {
            "async_block" | "gen_block" | "try_block" | "block" | "unsafe_block"
            | "closure_expression" => true,
            "match_expression"
            | "if_expression"
            | "for_expression"
            | "loop_expression"
            | "while_expression"
            | "array_expression"
            | "struct_expression"
            | "tuple_expression"
            | "call_expression"
            | "macro_invocation"
            | "tuple_pattern"
            | "struct_pattern"
            | "tuple_struct_pattern"
            | "tuple_type"
            | "unit_expression" => count == 1,
            "reference_expression"
            | "try_expression"
            | "unary_expression"
            | "type_cast_expression"
            | "reference_pattern"
            | "reference_type"
            | "pointer_type" => {
                inner(node).is_some_and(|inner| self.can_break_beside(inner, count))
            }
            _ => false,
        }
    }

    fn is_simple_item(&self, item: &Item<'t>) -> bool {
        item.nodes.len() == 1 && self.is_simple(item.node())
    }

    fn is_simple(&self, node: Node<'t>) -> bool {
        match node.kind() {
            "identifier" | "self" | "metavariable" => true,
            "reference_expression"
            | "try_expression"
            | "unary_expression"
            | "type_cast_expression"
            | "field_expression" => inner(node).is_some_and(|inner| self.is_simple(inner)),
            "index_expression" => node.code_children().all(|child| self.is_simple(child)),
            "array_expression" => {
                node.field("length").is_some()
                    && node.code_children().all(|child| self.is_simple(child))
            }
            kind => is_literal(kind),
        }
    }

    fn is_nested_call(&self, node: Node<'t>) -> bool {
        match node.kind() {
            "call_expression" => !self.is_method_call(node),
            "macro_invocation" => true,
            "reference_expression"
            | "try_expression"
            | "unary_expression"
            | "type_cast_expression" => inner(node).is_some_and(|inner| self.is_nested_call(inner)),
            _ => false,
        }
    }

    pub fn is_method_call(&self, node: Node<'t>) -> bool {
        match node.kind() {
            "call_expression" => method_of(node).is_some(),
            "reference_expression"
            | "try_expression"
            | "unary_expression"
            | "type_cast_expression" => inner(node).is_some_and(|inner| self.is_method_call(inner)),
            _ => false,
        }
    }
}

/// The expression, type, or pattern that a prefix or suffix is around.
pub fn inner(node: Node) -> Option<Node> {
    node.field("value")
        .or_else(|| node.field("type"))
        .or_else(|| node.code_children().last())
}

/// The `a.b` of the call `a.b::<C>(d)`.
pub fn method_of(call: Node) -> Option<Node> {
    let function = call.field("function")?;
    let function = match function.kind() {
        "generic_function" => function.field("function")?,
        _ => function,
    };
    (function.kind() == "field_expression").then_some(function)
}

pub fn is_literal(kind: &str) -> bool {
    kind.ends_with("_literal")
}
