//! Closures.

use super::{
    Layout,
    lists::{ListFormat, Tactic, Trailing, tactic_within, write},
    shape::Shape,
    text::{count_breaks, first_line, is_multi_line, last_line, width},
};
use crate::syntax::Node;

/// A closure over an `if` or a loop gets braces, unless it has at most this many lines with them
/// and fits on one line without them.
const SHORT_BLOCK: usize = 7;

impl<'t> Layout<'t> {
    pub fn closure(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let text = self.closure_after(&self.closure_prefix(node, shape, false)?, node, shape)?;
        if width(first_line(&text)) <= shape.width {
            return Some(text);
        }
        let prefix = self.closure_prefix(node, shape, true)?;
        self.closure_after(&prefix, node, shape)
    }

    fn closure_after(&self, prefix: &str, node: Node<'t>, shape: Shape) -> Option<String> {
        let body = node.field("body")?;
        let body_shape = shape.after(width(last_line(prefix)) + 1)?;
        if body.kind() != "block" {
            return self
                .closure_expression(body, prefix, body_shape.lenient(false))
                .or_else(|| self.closure_with_braces(body, prefix, body_shape))
                .or_else(|| self.closure_expression(body, prefix, body_shape));
        }
        if self.is_empty_block(body) {
            return Some(format!("{prefix} {}", self.node(body, shape)?));
        }
        let keeps_braces = node.field("return_type").is_some();
        let without_braces = if keeps_braces {
            None
        } else {
            let inner = self.body_without_braces(body, prefix);
            if needs_braces(inner) {
                self.closure_with_braces(inner, prefix, shape)
            } else {
                self.closure_expression(inner, prefix, body_shape.lenient(false))
            }
        };
        without_braces.or_else(|| Some(format!("{prefix} {}", self.node(body, body_shape)?)))
    }

    /// A closure that is the last argument of a call. `None` if it should not break beside the
    /// parenthesis.
    pub fn last_closure(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut body = node.field("body")?;
        if let Some(only) = self.only_expression(body) {
            body = only;
        }
        let prefix = self.closure_prefix(node, shape, false)?;
        if is_multi_line(&prefix) {
            return None;
        }
        let body_shape = shape.after(width(&prefix) + 1)?;
        if needs_braces(body) {
            let with_braces = self.closure_with_braces(body, &prefix, body_shape)?;
            if node.field("return_type").is_none() && count_breaks(&with_braces) < SHORT_BLOCK {
                let short = self.closure_expression(body, &prefix, shape);
                if let Some(short) = short.filter(|short| !is_multi_line(short)) {
                    return Some(short);
                }
            }
            return Some(with_braces);
        }
        let condition = self.condition_of(body, body_shape);
        if condition.is_some_and(|condition| {
            is_multi_line(&condition) || width(&condition) > body_shape.width
        }) {
            return self.closure_with_braces(body, &prefix, body_shape);
        }
        self.closure_after(&prefix, node, shape)
            .filter(|text| width(first_line(text)) <= shape.width)
    }

    /// The code before the body, with the parameters on one line if they fit.
    fn closure_prefix(&self, node: Node<'t>, shape: Shape, is_vertical: bool) -> Option<String> {
        let parameters = node.field("parameters")?;
        let keywords = self.closure_keywords(node, parameters.start())?;
        let nested = shape.after(keywords.len())?.narrower(4)?;
        let parameter_shape = nested.after(1)?.aligned();
        let output = match node.field("return_type") {
            Some(output) => format!("-> {}", self.node(output, parameter_shape.after(3)?)?),
            None => String::new(),
        };
        let parameters = self.closure_parameters(parameters, nested, &output, is_vertical)?;
        let mut prefix = format!("{keywords}|{parameters}|");
        if !output.is_empty() {
            if is_multi_line(&prefix) {
                prefix.push_str(&parameter_shape.line_break());
            } else {
                prefix.push(' ');
            }
            prefix.push_str(&output);
        }
        Some(prefix)
    }

    fn closure_keywords(&self, node: Node<'t>, end: usize) -> Option<String> {
        let mut keywords = String::new();
        for child in node.children() {
            if child.is_extra() {
                return None;
            }
            if child.start() < end {
                keywords.push_str(self.text(child));
                keywords.push(' ');
            }
        }
        Some(keywords)
    }

    fn closure_parameters(
        &self,
        parameters: Node<'t>,
        nested: Shape,
        output: &str,
        is_vertical: bool,
    ) -> Option<String> {
        let list = match self.text(parameters) {
            "||" => Default::default(),
            _ => self.items(parameters)?,
        };
        if !list.rest.is_empty() {
            return None;
        }
        let parameter_shape = nested.after(1)?.aligned();
        let entries = self.entries(&list.items, parameter_shape, |item| match item.nodes[..] {
            [name] if name.kind() == "identifier" => Some(self.text(name).to_owned()),
            _ => self.item(item, parameter_shape),
        });
        let limit = nested.width.saturating_sub(output.len() + 1);
        let tactic = if is_vertical {
            Tactic::Vertical
        } else {
            tactic_within(&entries, ",", limit)
        };
        let list_shape = match tactic {
            Tactic::Horizontal => parameter_shape.narrower(output.len() + 1)?,
            _ => parameter_shape,
        };
        let format = ListFormat::commas(tactic, Trailing::Never, list_shape).keep_blanks();
        write(&entries, &format)
    }

    /// The expression inside the braces of `body`, or `body` if it needs them.
    fn body_without_braces(&self, body: Node<'t>, prefix: &str) -> Node<'t> {
        let mut body = body;
        while !is_multi_line(prefix)
            && let Some(only) = self.only_expression(body)
        {
            body = only;
        }
        body
    }

    fn closure_expression(&self, body: Node<'t>, prefix: &str, shape: Shape) -> Option<String> {
        let text = self.node(body, shape)?;
        let can_break = can_have_lines(body);
        (can_break || !is_multi_line(&text)).then(|| format!("{prefix} {text}"))
    }

    fn closure_with_braces(&self, body: Node<'t>, prefix: &str, shape: Shape) -> Option<String> {
        if starts_with_statement(body) {
            return None;
        }
        let nested = shape.nested();
        let text = self.node(body, nested)?;
        let end = shape.line_break();
        Some(format!("{prefix} {{{}{text}{end}}}", nested.line_break()))
    }
}

fn needs_braces(body: Node) -> bool {
    match body.kind() {
        "if_expression" | "while_expression" | "for_expression" | "loop_expression" => true,
        "reference_expression" | "try_expression" | "unary_expression" | "type_cast_expression" => {
            super::calls::inner(body).is_some_and(needs_braces)
        }
        _ => false,
    }
}

fn can_have_lines(body: Node) -> bool {
    match body.kind() {
        "match_expression" | "async_block" | "gen_block" | "block" | "unsafe_block"
        | "try_block" | "loop_expression" | "struct_expression" => true,
        "reference_expression" | "try_expression" | "unary_expression" | "type_cast_expression" => {
            super::calls::inner(body).is_some_and(can_have_lines)
        }
        _ => false,
    }
}

/// Whether the start of the expression would be a statement of its own inside braces.
fn starts_with_statement(body: Node) -> bool {
    let mut node = body;
    let is_open = match node.kind() {
        "call_expression" => super::calls::method_of(node).is_none(),
        "binary_expression"
        | "type_cast_expression"
        | "assignment_expression"
        | "compound_assignment_expr"
        | "field_expression"
        | "index_expression"
        | "range_expression"
        | "try_expression" => true,
        _ => false,
    };
    if !is_open {
        return false;
    }
    while let Some(first) = node.first_child() {
        if !matches!(
            node.kind(),
            "call_expression"
                | "binary_expression"
                | "type_cast_expression"
                | "assignment_expression"
                | "compound_assignment_expr"
                | "field_expression"
                | "index_expression"
                | "range_expression"
                | "try_expression"
                | "await_expression"
                | "generic_function"
        ) {
            break;
        }
        node = first;
    }
    matches!(
        node.kind(),
        "if_expression"
            | "match_expression"
            | "block"
            | "while_expression"
            | "loop_expression"
            | "for_expression"
            | "try_block"
            | "unsafe_block"
    )
}
