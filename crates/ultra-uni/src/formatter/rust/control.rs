//! `if`, loops, and `match`.

use super::{
    Layout,
    lists::{Entry, ListFormat, Tactic, Trailing, write},
    pairs::is_better_below,
    shape::{INDENT, Shape},
    text::{end_offset, first_line, is_extendable, is_multi_line, last_line, width},
};
use crate::{formatter::LINE_WIDTH, syntax::Node};

/// The widest `if a { b } else { c }` on one line.
const SHORT_IF: usize = 50;

impl<'t> Layout<'t> {
    pub fn if_expression(
        &self,
        node: Node<'t>,
        shape: Shape,
        is_statement: bool,
    ) -> Option<String> {
        let consequence = node.field("consequence")?;
        let alternatives: Vec<Node> = node
            .children()
            .filter(|child| child.field_name() == Some("alternative"))
            .collect();
        let has_misplaced_comment = node.children().any(|child| {
            let next = std::iter::successors(child.next_sibling(), |node| node.next_sibling())
                .find(|node| !node.is_extra());
            child.is_extra() && next.is_none_or(|next| next.field_name() != Some("alternative"))
        });
        if has_misplaced_comment {
            return None;
        }
        let head = self.condition(node, "if", shape)?;
        if !is_statement
            && let [alternative] = alternatives[..]
            && let Some(short) = self.short_if(node, &head, alternative, shape)
        {
            return Some(short);
        }
        let head = self.with_brace(head, shape);
        let block = if alternatives.is_empty() {
            self.block(consequence, shape)?
        } else {
            self.branch(consequence, shape)?
        };
        let mut result = head + &block;
        for alternative in alternatives {
            let comments = self.comments_before_else(alternative, shape.whole_line());
            let clause = self.else_clause(alternative, shape)?;
            if comments.is_empty() {
                result.push_str(&clause);
            } else {
                result.push_str(&comments);
                result.push_str(&shape.whole_line().line_break());
                result.push_str(clause.trim_start());
            }
        }
        Some(result)
    }

    /// A block beside an `else`, which has several lines even if it is empty.
    fn branch(&self, block: Node<'t>, shape: Shape) -> Option<String> {
        if self.is_empty_block(block) {
            return Some(format!("{{{}}}", shape.whole_line().line_break()));
        }
        self.block(block, shape)
    }

    fn short_if(
        &self,
        node: Node<'t>,
        head: &str,
        alternative: Node<'t>,
        shape: Shape,
    ) -> Option<String> {
        let has_comment = |node: Node<'t>| node.children().any(Node::is_extra);
        if is_multi_line(head)
            || alternative.field("condition").is_some()
            || has_comment(node)
            || has_comment(alternative)
        {
            return None;
        }
        let then = self.only_expression(node.field("consequence")?)?;
        let otherwise = self.only_expression(alternative.field("consequence")?)?;
        let limit = SHORT_IF.min(shape.width);
        let line = shape.lenient(false).with_width(limit);
        let then = self.node(then, line)?;
        let otherwise = self.node(otherwise, line)?;
        let result = format!("{head} {{ {then} }} else {{ {otherwise} }}");
        (!is_multi_line(&result) && width(&result) <= limit).then_some(result)
    }

    fn else_clause(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        if node.children().any(Node::is_extra) {
            return None;
        }
        let shape = shape.whole_line();
        let block = self.branch(node.field("consequence")?, shape)?;
        if node.field("condition").is_none() {
            return Some(format!(" else {block}"));
        }
        let line = shape.after(" else ".len() + 1)?;
        let head = self.condition(node, "if", line)?;
        Some(format!(" else {}{block}", self.with_brace(head, line)))
    }

    /// The comments between a block and the `else` after it, each on a line of its own.
    fn comments_before_else(&self, alternative: Node<'t>, shape: Shape) -> String {
        let mut comments: Vec<Node> =
            std::iter::successors(alternative.previous_sibling(), |node| {
                node.previous_sibling()
            })
            .take_while(|node| node.is_extra())
            .collect();
        comments.reverse();
        let mut result = String::new();
        for comment in comments {
            result.push_str(&shape.line_break());
            result.push_str(&self.comment(comment, shape.indentation()));
        }
        result
    }

    /// `if a`, `while let b = c`, or `for d in e`.
    pub fn condition(&self, node: Node<'t>, keyword: &str, shape: Shape) -> Option<String> {
        let line = shape.with_width(LINE_WIDTH.saturating_sub(shape.used()));
        let line = line.after(keyword.len() + 1)?;
        if keyword == "for" {
            let pattern = self.node(node.field("pattern")?, line.narrower(" in".len())?)?;
            let value = node.field("value")?;
            let before = format!("{pattern} in");
            return Some(format!(
                "for {}",
                self.after_operator(&before, value, line)?
            ));
        }
        let condition = node.field("condition")?;
        if let Some(text) = self.node(condition, line.lenient(false)) {
            return Some(format!("{keyword} {text}"));
        }
        if keyword == "while" {
            let below = shape.lenient(false).nested();
            if let Some(text) = self.node(condition, below) {
                return Some(format!("while{}{text}", below.line_break()));
            }
        }
        let text = shape
            .is_lenient
            .then(|| self.node(condition, line))
            .flatten()?;
        Some(format!("{keyword} {text}"))
    }

    /// Adds the space or the line break before the `{` of a block.
    fn with_brace(&self, head: String, shape: Shape) -> String {
        let limit = LINE_WIDTH.saturating_sub(shape.used() + 2);
        let is_long = is_multi_line(&head) || width(&head) > limit;
        let leading = last_line(&head).len() - last_line(&head).trim_start().len();
        let is_offset = is_multi_line(&head) && leading > shape.used();
        if is_long && (!is_extendable(&head) || is_offset) {
            head + &shape.line_break()
        } else {
            head + " "
        }
    }

    pub fn loop_expression(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let label = match node.children().find(|child| child.kind() == "label") {
            Some(label) => format!("{}: ", self.text(label)),
            None => String::new(),
        };
        if node.children().any(Node::is_extra) {
            return None;
        }
        let keyword = node.kind().trim_end_matches("_expression");
        let body = self.block(node.field("body")?, shape)?;
        if keyword == "loop" {
            return Some(format!("{label}loop {body}"));
        }
        let line = shape.after(label.len())?;
        let head = self.condition(node, keyword, line)?;
        Some(format!("{label}{}{body}", self.with_brace(head, line)))
    }

    /// The header of an `if`, a loop, or a `match`, without what its block needs.
    pub fn condition_of(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        match node.kind() {
            "match_expression" => {
                let line = shape.after("match  {".len())?;
                self.node(node.field("value")?, line)
            }
            "if_expression" => self.condition(node, "if", shape),
            "while_expression" | "for_expression" => {
                self.condition(node, node.kind().trim_end_matches("_expression"), shape)
            }
            _ => None,
        }
    }

    pub fn match_expression(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        if node.children().any(Node::is_extra) {
            return None;
        }
        let line = shape.with_width(LINE_WIDTH.saturating_sub(shape.used()));
        let line = line.after("match ".len())?;
        let value = self.node(node.field("value")?, line)?;
        let body = node.field("body")?;
        let end = shape.line_break();
        let is_long = is_multi_line(&value) || width(&value) + 2 > line.width;
        let brace = if is_long && !is_extendable(&value) {
            &end
        } else {
            " "
        };
        let arms = self.match_arms(body, shape)?;
        if arms.is_empty() {
            return Some(format!("match {value} {{}}"));
        }
        let nested = shape.nested();
        Some(format!(
            "match {value}{brace}{{{}{arms}{end}}}",
            nested.line_break()
        ))
    }

    fn match_arms(&self, body: Node<'t>, shape: Shape) -> Option<String> {
        let nested = shape.whole_line().nested();
        let mut children: Vec<Node> = body.children().collect();
        children.pop();
        let mut result = String::new();
        let mut arms = Vec::new();
        for &child in &children[1..] {
            if child.is_extra() || child.kind() == "match_arm" {
                arms.push(child);
            } else {
                return None;
            }
        }
        let list = self.items_without_separators(&arms);
        let entries: Vec<Entry> = self.entries(&list.items, nested, |item| {
            self.unit(&item.nodes, nested, |shape| {
                self.match_arm(item.node(), shape)
            })
        });
        let format = ListFormat {
            separator: "",
            aligns_comments: false,
            ..ListFormat::commas(Tactic::Vertical, Trailing::Never, nested).keep_blanks()
        };
        result.push_str(&write(&entries, &format)?);
        self.add_rest(&mut result, &list.rest, nested);
        Some(result)
    }

    fn match_arm(&self, arm: Node<'t>, shape: Shape) -> Option<String> {
        let pattern = arm.field("pattern")?;
        let value = arm.field("value")?;
        let mut attributes = Vec::new();
        let mut arrow_comments = Vec::new();
        for child in arm.children() {
            match child.kind() {
                "attribute_item" | "inner_attribute_item" => attributes.push(child),
                _ if !child.is_extra() => {}
                _ if child.start() < pattern.start() && !attributes.is_empty() => {
                    attributes.push(child);
                }
                _ if child.start() > pattern.start() && child.start() < value.start() => {
                    let arrow = arm.children().find(|child| child.kind() == "=>")?;
                    if child.start() < arrow.start() {
                        return None;
                    }
                    arrow_comments.push(child);
                }
                _ => return None,
            }
        }
        let mut head = self.attributes(&attributes, shape)?;
        if !head.is_empty() {
            head.push_str(&shape.line_break());
        }
        let (pattern, has_long_guard) = self.match_pattern(pattern, shape)?;
        head.push_str(&pattern);
        self.arm_body(value, &head, has_long_guard, &arrow_comments, shape)
    }

    /// The pattern with its guard, and whether the guard has several lines.
    fn match_pattern(&self, node: Node<'t>, shape: Shape) -> Option<(String, bool)> {
        if node.children().any(Node::is_extra) {
            return None;
        }
        let pattern = node.first_child()?;
        let mut result = self.node(pattern, shape.narrower(5)?)?;
        let Some(guard) = node.field("condition") else {
            return Some((result, false));
        };
        let used = width(last_line(&result).trim());
        let is_short = used <= INDENT;
        if !is_multi_line(&result) || is_short {
            let line = shape
                .lenient(false)
                .after(used + 4)
                .and_then(|line| line.narrower(5));
            let guard = line.and_then(|line| self.node(guard, line));
            if let Some(guard) = guard.filter(|guard| !is_multi_line(guard) || is_short) {
                result.push_str(&format!(" if {guard}"));
                return Some((result, is_multi_line(&guard)));
            }
        }
        let nested = shape.nested();
        let guard = self.node(guard, nested.after(3)?.narrower(5)?)?;
        result.push_str(&format!("{}if {guard}", nested.line_break()));
        Some((result, true))
    }

    // code-gauge-allow functionNcss -- each layout is tried after the ones before it
    // code-gauge-allow functionCognitiveComplexity -- the fallback depends on both the inline and indented layouts and keeps the same width budget
    fn arm_body(
        &self,
        value: Node<'t>,
        head: &str,
        has_long_guard: bool,
        comments: &[Node<'t>],
        shape: Shape,
    ) -> Option<String> {
        let line = shape.lenient(false).after(end_offset(head, shape) + 4);
        let value = self.arm_value(value, line);
        let is_block = value.kind() == "block";
        let is_empty = is_block && self.is_empty_block(value);
        let comma = if is_block { "" } else { "," };
        let must_break = has_long_guard && !is_empty
            || matches!(value.kind(), "attributed_expression")
            || !comments.is_empty();
        let below_shape = if is_block && !is_empty {
            shape.whole_line()
        } else {
            shape.nested()
        };
        let beside_shape = line.and_then(|line| line.narrower(comma.len()));
        let beside = beside_shape
            .filter(|_| !must_break)
            .and_then(|shape| self.statement_expression(value, shape));
        if let (Some(beside), Some(line)) = (&beside, beside_shape)
            && (is_block || !is_multi_line(beside) && width(beside) <= line.width)
        {
            return Some(format!("{head} => {beside}{comma}"));
        }
        if !comments.is_empty() && !is_block {
            return None;
        }
        let below = self.statement_expression(value, below_shape.lenient(false));
        if let Some(beside) = beside
            && keep_beside(value, &beside, below.as_deref(), beside_shape?)
        {
            return Some(format!("{head} => {beside}{comma}"));
        }
        let below = match below {
            Some(text) => text,
            None if !shape.is_lenient => return None,
            None if is_block && !must_break => {
                let text = self.statement_expression(value, shape)?;
                return Some(format!("{head} => {text}{comma}"));
            }
            None => self.statement_expression(value, below_shape)?,
        };
        if is_block {
            return Some(self.arm_block(head, comments, below_shape, &below));
        }
        Some(braced_arm(head, value, &below, shape, must_break))
    }

    fn arm_block(
        &self,
        head: &str,
        comments: &[Node<'t>],
        below_shape: Shape,
        below: &str,
    ) -> String {
        let mut result = format!("{head} =>");
        if !comments.is_empty() {
            result.push_str(&below_shape.line_break());
            result.push_str(&self.comments(comments, below_shape.indentation()));
        }
        result + &below_shape.line_break() + below
    }

    /// The value of an arm without braces that are around a single expression.
    fn arm_value(&self, value: Node<'t>, line: Option<Shape>) -> Node<'t> {
        let mut value = value;
        while let Some(only) = self.only_expression(value)
            && only.kind() != "macro_invocation"
        {
            if only.kind() == "block" {
                value = only;
                continue;
            }
            let condition = line.and_then(|line| self.condition_of(only, line));
            if condition.is_some_and(|condition| is_multi_line(&condition)) {
                return value;
            }
            return only;
        }
        value
    }
}

pub fn is_jump(node: Node) -> bool {
    matches!(
        node.kind(),
        "return_expression" | "continue_expression" | "break_expression"
    )
}

fn braced_arm(head: &str, value: Node<'_>, below: &str, shape: Shape, must_break: bool) -> String {
    let semicolon = if is_jump(value) { ";" } else { "" };
    let end = shape.line_break();
    let brace = if must_break { &end } else { " " };
    let start = shape.nested().line_break();
    format!("{head} =>{brace}{{{start}{below}{semicolon}{end}}}")
}

fn keep_beside(value: Node, beside: &str, below: Option<&str>, line: Shape) -> bool {
    below.is_none_or(|below| {
        !is_better_below(beside, below)
            && can_open_arm(value)
            && width(first_line(beside)) <= line.width
    })
}

fn can_open_arm(value: Node) -> bool {
    match value.kind() {
        "loop_expression" | "match_expression" | "block" | "unsafe_block" | "async_block"
        | "try_block" | "closure_expression" | "array_expression" | "call_expression"
        | "macro_invocation" | "struct_expression" | "tuple_expression" => true,
        "reference_expression" | "try_expression" | "unary_expression" | "type_cast_expression" => {
            super::calls::inner(value).is_some_and(can_open_arm)
        }
        "index_expression" => value.code_children().next().is_some_and(can_open_arm),
        _ => false,
    }
}
