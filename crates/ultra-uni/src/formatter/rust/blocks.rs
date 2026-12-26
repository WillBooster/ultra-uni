//! Blocks, statements, and the lines of files.

use super::{
    Layout,
    attributes::is_skip,
    control::is_jump,
    shape::Shape,
    text::{is_extendable, is_multi_line, last_line, width},
};
use crate::syntax::Node;

/// The widest `let ... else { ... }` on one line.
const SHORT_LET_ELSE: usize = 50;

/// A line of a file or of a block with what is on it.
struct Line {
    text: String,
    has_blank_before: bool,
    is_comment: bool,
    /// Whether the code reads better apart from the items around it, such as a function.
    stands_alone: bool,
    is_item: bool,
}

impl<'t> Layout<'t> {
    pub fn file(&self, root: Node<'t>) -> Option<String> {
        let children: Vec<Node> = root.children().collect();
        let mut result = self.lines(&children, Shape::indented(0), true)?;
        if !result.is_empty() {
            result.push('\n');
        }
        Some(result)
    }

    /// The statements or the items of `children`.
    pub fn lines(&self, children: &[Node<'t>], shape: Shape, is_file: bool) -> Option<String> {
        let mut lines: Vec<Line> = Vec::new();
        let mut end = None;
        for (index, &child) in children.iter().enumerate() {
            let start = child.start();
            let breaks = end.map_or(1, |end| self.breaks_between(end, start));
            let next = children.get(index + 1);
            if child.is_extra() {
                self.attach_comment(child, next.copied(), shape, breaks, &mut lines);
                end = Some(self.end(child));
                continue;
            }
            if child.kind() == "empty_statement" {
                continue;
            }
            let is_last = children[index + 1..].iter().all(Node::is_extra_node);
            let format = |shape| self.statement(child, shape, is_last && !is_file);
            let text = self
                .within_budget(child, shape, || {
                    format(shape)
                        .or_else(|| format(shape.lenient(true)))
                        .unwrap_or_else(|| self.statement_as_written(child, shape))
                })
                .unwrap_or_else(|| self.statement_as_written(child, shape));
            let text = if width(last_line(&text)) == 0 {
                text.trim_end().to_owned()
            } else {
                text
            };
            let follows_comment = lines.last().is_some_and(|line| line.is_comment)
                && breaks == 0
                && !children[index - 1].text().starts_with("//");
            if follows_comment && let Some(comment) = lines.last_mut() {
                comment.text.push(' ');
                comment.text.push_str(&text);
                comment.is_comment = false;
            } else {
                lines.push(Line {
                    has_blank_before: breaks > 1,
                    is_comment: false,
                    stands_alone: stands_alone(child) && is_multi_line(&text),
                    is_item: child.kind() != "inner_attribute_item",
                    text,
                });
            }
            end = Some(self.end(child));
        }
        Some(join_lines(lines, shape))
    }

    fn attach_comment(
        &self,
        child: Node<'t>,
        next: Option<Node<'t>>,
        shape: Shape,
        breaks: usize,
        lines: &mut Vec<Line>,
    ) {
        let text = self.comment(child, shape.indentation());
        let shares_line = next.is_some_and(|next| {
            self.breaks_between(self.end(child), next.start()) == 0 && !self.is_line_comment(child)
        });
        let joins_last = breaks == 0 && !shares_line;
        if let Some(last) = lines.last_mut().filter(|_| joins_last) {
            last.text.push(' ');
            last.text.push_str(&text);
        } else {
            lines.push(Line {
                text,
                has_blank_before: breaks > 1,
                is_comment: true,
                stands_alone: false,
                is_item: false,
            });
        }
    }

    pub fn statement_as_written(&self, node: Node<'t>, shape: Shape) -> String {
        let text = self.verbatim(&[node], shape.indentation());
        let has_semicolon = can_lack_semicolon(node) && ends_with_semicolon(node);
        text + if has_semicolon { ";" } else { "" }
    }

    fn statement(&self, node: Node<'t>, shape: Shape, is_last: bool) -> Option<String> {
        let (expression, has_semicolon) = match node.kind() {
            "expression_statement" if node.children().any(Node::is_extra) => return None,
            "expression_statement" => (node.code_children().next()?, ends_with_semicolon(node)),
            "macro_invocation" => (node, ends_with_semicolon(node)),
            _ if self.is_expression(node) => (node, false),
            _ => return self.declaration(node, shape),
        };
        let value = if expression.kind() == "attributed_expression" {
            expression.field("value").unwrap_or(expression)
        } else {
            expression
        };
        let has_semicolon = needs_semicolon(value, is_last, has_semicolon);
        if let Some(text) = self.brace_macro(value, shape) {
            return Some(text + if has_semicolon { ";" } else { "" });
        }
        let shape = shape.narrower(usize::from(has_semicolon))?;
        let mut text = if is_last && !has_semicolon {
            self.node(expression, shape)?
        } else {
            self.statement_expression(expression, shape)?
        };
        if has_semicolon {
            text.push(';');
        }
        Some(text)
    }

    /// `let` with its value and its `else`.
    pub fn let_declaration(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        if node.children().any(Node::is_extra) {
            return None;
        }
        let mut result = "let ".to_owned();
        if node
            .children()
            .any(|child| child.kind() == "mutable_specifier")
        {
            result.push_str("mut ");
        }
        let pattern_shape = shape.after(result.len())?.narrower(1)?;
        let pattern = self.node(node.field("pattern")?, pattern_shape)?;
        result.push_str(&pattern);
        if let Some(ty) = node.field("type") {
            let line = if is_multi_line(&pattern) {
                shape.whole_line()
            } else {
                shape
            };
            let line = line.after(width(last_line(&result)) + 2)?.narrower(2)?;
            result.push_str(": ");
            result.push_str(&self.node(ty, line)?);
        }
        if let Some(value) = node.field("value") {
            result.push_str(" =");
            result = self.after_operator(&result, value, shape.narrower(1)?)?;
        }
        if let Some(alternative) = node.field("alternative") {
            result = self.let_else(result, &pattern, alternative, shape)?;
        }
        result.push(';');
        Some(result)
    }

    fn let_else(
        &self,
        mut result: String,
        pattern: &str,
        alternative: Node<'t>,
        shape: Shape,
    ) -> Option<String> {
        let last = last_line(&result);
        let ends_at_indentation = is_multi_line(&result)
            && is_extendable(&result)
            && width(last) - width(last.trim_start()) == shape.indentation();
        let used = if is_multi_line(&result) {
            width(last).saturating_sub(shape.indentation())
        } else {
            width(last)
        };
        let fits = used + " else {".len() <= shape.width.saturating_sub(1);
        let stays =
            !is_multi_line(pattern) && fits && (!is_multi_line(&result) || ends_at_indentation);
        if stays {
            result.push_str(" else ");
        } else {
            result.push_str(&shape.line_break());
            result.push_str("else ");
        }
        let limit = SHORT_LET_ELSE.min(shape.width);
        let room = limit.saturating_sub(width(&result));
        if stays && room > 0 && !is_multi_line(&result) {
            let short = self.short_block(alternative, shape.lenient(false).with_width(room));
            if let Some(short) = short.filter(|short| width(short) < room) {
                return Some(result + &short);
            }
        }
        Some(result + &self.block(alternative, shape)?)
    }

    /// `{ value }`, if that fits. A jump gets no semicolon in it.
    fn short_block(&self, block: Node<'t>, shape: Shape) -> Option<String> {
        let only = self.only_expression(block)?;
        let text = self.node(only, shape.after(2)?.narrower(2)?)?;
        (!is_multi_line(&text)).then(|| format!("{{ {text} }}"))
    }

    /// The only expression of a block without anything else, which is its value.
    pub fn only_expression(&self, block: Node<'t>) -> Option<Node<'t>> {
        if block.kind() != "block" || block.first_child()?.kind() != "{" {
            return None;
        }
        let mut children = block.children().skip(1);
        let only = children.next()?;
        if children.next()?.kind() != "}" || only.is_extra() {
            return None;
        }
        let expression = if only.kind() == "expression_statement" {
            if only.children().count() != 1 {
                return None;
            }
            only.first_child()?
        } else {
            only
        };
        let is_plain =
            self.is_expression(expression) && expression.kind() != "attributed_expression";
        is_plain.then_some(expression)
    }

    pub fn is_empty_block(&self, block: Node<'t>) -> bool {
        block.children().count() == 2
    }

    /// A block with a line for each statement.
    pub fn block(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        self.block_expression(node, "", shape, false)
    }

    /// A block after `prefix`, on one line if it is a short value.
    pub fn block_expression(
        &self,
        node: Node<'t>,
        prefix: &str,
        shape: Shape,
        can_be_short: bool,
    ) -> Option<String> {
        let mut children: Vec<Node> = node.children().collect();
        let open = children.iter().position(|child| child.kind() == "{")?;
        let mut head = prefix.to_owned();
        if children[..open].iter().any(Node::is_extra_node) {
            return None;
        }
        if open > 0 {
            head.push_str(&format!("{}: ", self.text(children[0])));
        }
        children.pop();
        let content = &children[open + 1..];
        if content.is_empty() {
            return Some(format!("{head}{{}}"));
        }
        if let [comment] = content
            && open == 0
            && comment.is_extra()
            && !self.is_line_comment(*comment)
            && !is_multi_line(comment.text())
            && comment.text().len() + 4 <= shape.width
        {
            return Some(format!("{head}{{ {} }}", comment.text()));
        }
        let nested = shape.whole_line().nested();
        if can_be_short && open == 0 && self.only_expression(node).is_some() {
            let short = shape
                .lenient(false)
                .after(head.len())
                .and_then(|line| self.short_block(node, line));
            let is_jump_only = self.only_expression(node).is_some_and(is_jump);
            if let Some(short) = short.filter(|_| !is_jump_only) {
                return Some(head + &short);
            }
        }
        let text = self.with_one_line_chains(false, || self.lines(content, nested, false))?;
        if text.is_empty() {
            return Some(format!("{head}{{}}"));
        }
        Some(format!(
            "{head}{{{}{text}{}}}",
            nested.line_break(),
            shape.whole_line().line_break()
        ))
    }

    /// `unsafe { ... }` and others.
    pub fn keyword_block(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut prefix = String::new();
        let mut block = None;
        for child in node.children() {
            if child.is_extra() {
                return None;
            }
            if child.kind() == "block" {
                block = Some(child);
            } else {
                prefix.push_str(self.text(child));
                prefix.push(' ');
            }
        }
        self.block_expression(block?, &prefix, shape, true)
    }

    pub fn has_skip(&self, node: Node<'t>) -> bool {
        node.children().any(is_skip)
    }
}

/// Whether the statement has a semicolon, which the grammar takes for a statement of its own after
/// a block or a macro.
pub fn ends_with_semicolon(statement: Node) -> bool {
    let is_semicolon = |node: Node| matches!(node.kind(), ";" | "empty_statement");
    let statement = statement
        .parent()
        .filter(|parent| parent.kind() == "attributed_declaration")
        .unwrap_or(statement);
    if !can_lack_semicolon(statement) {
        return true;
    }
    statement.children().last().is_some_and(is_semicolon)
        || std::iter::successors(statement.next_sibling(), |node| node.next_sibling())
            .find(|node| !node.is_extra())
            .is_some_and(is_semicolon)
}

/// Whether the grammar can take the semicolon after the statement for a statement of its own.
pub fn can_lack_semicolon(statement: Node) -> bool {
    let item = statement.field("declaration").unwrap_or(statement);
    match item.kind() {
        "macro_invocation" => true,
        "expression_statement" => item
            .children()
            .last()
            .is_some_and(|last| last.kind() != ";"),
        _ => false,
    }
}

fn needs_semicolon(value: Node<'_>, is_last: bool, original: bool) -> bool {
    if !original {
        return is_jump(value);
    }
    match value.kind() {
        "while_expression" | "for_expression" => false,
        "loop_expression" => is_last,
        _ => true,
    }
}

fn join_lines(mut lines: Vec<Line>, shape: Shape) -> String {
    separate(&mut lines);
    let line_break = shape.line_break();
    let mut result = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            if line.has_blank_before {
                result.push('\n');
            }
            result.push_str(&line_break);
        }
        result.push_str(&line.text);
    }
    result
}

fn separate(lines: &mut [Line]) {
    let mut previous: Option<usize> = None;
    for index in 0..lines.len() {
        if !lines[index].is_item {
            continue;
        }
        if let Some(before) = previous
            && (lines[index].stands_alone && is_code(&lines[before])
                || lines[before].stands_alone && is_code(&lines[index]))
            && !lines[before + 1..=index]
                .iter()
                .any(|line| line.has_blank_before)
        {
            lines[before + 1].has_blank_before = true;
        }
        previous = Some(index);
    }
}

fn is_code(line: &Line) -> bool {
    line.is_item && !line.is_comment
}

fn stands_alone(node: Node) -> bool {
    let item = node.field("declaration").unwrap_or(node);
    matches!(
        item.kind(),
        "function_item"
            | "impl_item"
            | "trait_item"
            | "mod_item"
            | "struct_item"
            | "enum_item"
            | "union_item"
            | "macro_definition"
            | "decl_macro"
            | "foreign_mod_item"
    )
}

trait ExtraNode {
    fn is_extra_node(&self) -> bool;
}

impl ExtraNode for Node<'_> {
    fn is_extra_node(&self) -> bool {
        self.is_extra()
    }
}
