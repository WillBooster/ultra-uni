//! Binary operators, assignments, and other pairs of expressions.

use super::{
    Layout,
    shape::{INDENT, Shape},
    text::{count_breaks, first_line, fits, is_multi_line, last_line, width},
};
use crate::{formatter::LINE_WIDTH, syntax::Node};

struct Operand<'t> {
    node: Node<'t>,
    /// The operator before it.
    operator: &'t str,
    /// The comments before the operator.
    comments: Vec<Node<'t>>,
    /// Its layout on a line of its own.
    text: Option<String>,
}

type Part<'t> = (Node<'t>, &'t str, Vec<Node<'t>>);

fn split_operands<'t>(current: Node<'t>, operator: &'t str) -> Option<Vec<Part<'t>>> {
    let mut before = Vec::new();
    let mut comments = Vec::new();
    let mut parts = Vec::new();
    for child in current.children() {
        if child.is_extra() {
            comments.push(child);
        } else if child.is_named() {
            parts.push((child, operator, std::mem::take(&mut before)));
        } else {
            before = std::mem::take(&mut comments);
        }
    }
    if !comments.is_empty() {
        return None;
    }
    Some(parts)
}

impl<'t> Layout<'t> {
    /// Operands of the same operator: all on one line, or each on its own after the operator.
    pub fn operands(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let operands = self.read_operands(node, shape)?;
        let conditions = operands
            .iter()
            .filter(|operand| operand.node.kind() == "let_condition")
            .count();
        let is_short = operands.len() == 2
            && operands[1].node.kind() == "let_condition"
            && is_flag(operands[0].node);
        let has_comments = operands.iter().any(|operand| !operand.comments.is_empty());
        if !has_comments && (conditions == 0 || is_short) {
            let one_line = self.operands_on_one_line(&operands, shape.lenient(false));
            if one_line.is_some() {
                return one_line;
            }
        }
        self.operands_on_lines(&operands, shape)
    }

    fn read_operands(&self, node: Node<'t>, shape: Shape) -> Option<Vec<Operand<'t>>> {
        let operator = match node.kind() {
            "let_chain" => "&&",
            _ => self.text(node.field("operator")?),
        };
        let mut operands: Vec<Part<'t>> = Vec::new();
        let mut current = node;
        loop {
            let mut parts = split_operands(current, operator)?;
            let first = parts.first()?.0;
            operands.extend(parts.drain(1..).rev());
            let is_same = match first.kind() {
                "binary_expression" => {
                    first.field("operator").map(|node| self.text(node)) == Some(operator)
                }
                "let_chain" => true,
                _ => false,
            };
            if !is_same {
                operands.push((first, "", Vec::new()));
                break;
            }
            current = first;
        }
        let nested = shape.nested().narrower(shape.overhead())?;
        Some(
            operands
                .into_iter()
                .rev()
                .map(|(node, operator, comments)| {
                    let line = if operator.is_empty() {
                        Some(shape)
                    } else {
                        nested.after(operator.len() + 1)
                    };
                    Operand {
                        node,
                        operator,
                        comments,
                        text: line.and_then(|line| self.node(node, line)),
                    }
                })
                .collect(),
        )
    }

    fn operands_on_one_line(&self, operands: &[Operand<'t>], shape: Shape) -> Option<String> {
        let (last, before) = operands.split_last()?;
        let mut result = String::new();
        for operand in before {
            let text = operand.text.as_deref()?;
            if is_multi_line(text) || width(&result) > shape.width {
                return None;
            }
            if !operand.operator.is_empty() {
                result.push_str(operand.operator);
                result.push(' ');
            }
            result.push_str(text);
            result.push(' ');
        }
        result.push_str(last.operator);
        result.push(' ');
        let used = width(&result);
        let text = self.node(last.node, shape.without_alignment().after(used)?)?;
        result.push_str(&text);
        let breaks = is_multi_line(&text);
        if breaks && !text.starts_with('{') && (text.starts_with('(') || used > INDENT) {
            return None;
        }
        self.checked(result, shape)
    }

    fn operands_on_lines(&self, operands: &[Operand<'t>], shape: Shape) -> Option<String> {
        let nested = shape.nested();
        let mut result = operands[0].text.clone()?;
        for operand in &operands[1..] {
            let start = if is_multi_line(&result) {
                0
            } else {
                shape.used()
            };
            // The operand goes on after a first line that is not wider than the indentation.
            if operand.comments.is_empty() && width(last_line(&result)) + start <= nested.used() {
                let used = operand.operator.len() + 2 + width(last_line(&result).trim());
                let line = shape.lenient(false).after(used);
                if let Some(text) = line.and_then(|line| self.node(operand.node, line)) {
                    result.push_str(&format!(" {} {text}", operand.operator));
                    continue;
                }
            }
            self.operand_comments(&mut result, &operand.comments, nested)?;
            result.push_str(&nested.line_break());
            result.push_str(operand.operator);
            result.push(' ');
            result.push_str(operand.text.as_deref()?);
        }
        Some(result)
    }

    fn operand_comments(
        &self,
        result: &mut String,
        comments: &[Node<'t>],
        nested: Shape,
    ) -> Option<()> {
        for &comment in comments {
            let end = self.end(comment.previous_sibling()?);
            if self.breaks_between(end, comment.start()) == 0 {
                result.push(' ');
            } else {
                result.push_str(&nested.line_break());
            }
            result.push_str(&self.comment(comment, nested.indentation()));
        }
        Some(())
    }

    /// `left as right`, which breaks before the infix, and `[left; right]`, which breaks after it.
    pub fn pair(
        &self,
        left: Node<'t>,
        right: Node<'t>,
        [prefix, infix, suffix]: [&str; 3],
        shape: Shape,
    ) -> Option<String> {
        let is_leading = prefix.is_empty();
        let overhead = if is_leading {
            0
        } else {
            prefix.len() + infix.trim_end().len()
        };
        let line = shape.with_width(LINE_WIDTH.saturating_sub(shape.used() + overhead));
        let left = format!("{prefix}{}", self.node(left, line)?);
        let used = width(last_line(&left)) + infix.len();
        let beside = shape
            .lenient(false)
            .after(used)
            .and_then(|shape| shape.narrower(suffix.len()))
            .and_then(|shape| self.node(right, shape));
        if let Some(beside) = beside {
            let first = first_line(&beside);
            let can_stay =
                !is_multi_line(&beside) || width(&left) <= INDENT || first.ends_with('{');
            if can_stay && used + width(first) + suffix.len() <= shape.width {
                return Some(format!("{left}{infix}{beside}{suffix}"));
            }
        }
        let nested = shape.nested().narrower(shape.overhead())?;
        let line_break = nested.line_break();
        Some(if is_leading {
            let infix = infix.trim_start();
            let right = self.node(right, nested.after(infix.len())?)?;
            format!("{left}{line_break}{infix}{right}{suffix}")
        } else {
            let infix = infix.trim_end();
            let right = self.node(right, nested)?;
            format!("{left}{infix}{line_break}{right}{suffix}")
        })
    }

    pub fn assignment(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let left = node.field("left")?;
        let right = node.field("right")?;
        let operator = node
            .field("operator")
            .map_or("=", |operator| self.text(operator));
        let left = self.node(left, shape.narrower(operator.len() + 1)?)?;
        self.after_operator(&format!("{left} {operator}"), right, shape)
    }

    /// `before` and then `node`, on the same line or, if that is better, on the next one.
    pub fn after_operator(&self, before: &str, node: Node<'t>, shape: Shape) -> Option<String> {
        self.right_side(before, shape, |shape| self.node(node, shape))
    }

    pub fn right_side(
        &self,
        before: &str,
        shape: Shape,
        format: impl Fn(Shape) -> Option<String>,
    ) -> Option<String> {
        let last = width(last_line(before));
        let used = if is_multi_line(before) {
            last.saturating_sub(shape.indentation())
        } else {
            last
        };
        let strict = shape.lenient(false);
        let beside_shape = strict.after(used + 1);
        let beside = beside_shape.and_then(|shape| {
            format(shape).filter(|text| {
                let first = first_line(text);
                !first.ends_with('(') || width(first) <= shape.width
            })
        });
        if let (Some(beside), Some(shape)) = (&beside, beside_shape)
            && !is_multi_line(beside)
            && width(beside) <= shape.width
        {
            return Some(format!("{before} {beside}"));
        }
        let below_shape = strict.nested().narrower(shape.overhead());
        let below = below_shape.and_then(&format);
        let below_text = |below: &str| format!("{before}{}{below}", strict.nested().line_break());
        match (beside, below) {
            (Some(beside), Some(below))
                if below_shape.is_some_and(|s| fits(&below, s))
                    && is_better_below(&beside, &below) =>
            {
                Some(below_text(&below))
            }
            (Some(beside), _) => Some(format!("{before} {beside}")),
            (None, Some(below)) => Some(below_text(&below)),
            (None, None) if shape.is_lenient => {
                let text = format(shape.after(used + 1)?)?;
                Some(format!("{before} {text}"))
            }
            (None, None) => None,
        }
    }
}

/// Whether code is easier to read on the next line, as `below`, than where it starts now.
pub fn is_better_below(beside: &str, below: &str) -> bool {
    let opens = |bracket: char| {
        first_line(beside).ends_with(bracket) && !first_line(below).ends_with(bracket)
    };
    !is_multi_line(below)
        || count_breaks(beside) > count_breaks(below) + 1
        || opens('(')
        || opens('{')
        || opens('[')
}

/// A name or a boolean, possibly behind operators such as `!`.
fn is_flag(node: Node) -> bool {
    match node.kind() {
        "identifier" | "self" | "boolean_literal" => true,
        "unary_expression"
        | "reference_expression"
        | "parenthesized_expression"
        | "try_expression" => super::calls::inner(node).is_some_and(is_flag),
        _ => false,
    }
}
