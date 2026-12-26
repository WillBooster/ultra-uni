//! Finds where to break lines that are too long.

use std::ops::Range;

use super::{
    docs::is_directive,
    lines::Lines,
    statements::{parts, statements_of},
    tree::{Expression, Form, List, precedence},
};
use crate::syntax::{Node, SyntaxTree};

/// Go has no limit, and most code has no lines longer than this.
pub const WIDTH: usize = 120;

/// How wide the limit counts a tab.
const TAB: usize = 4;

/// Lists with more items than this fill their lines if all items are short.
const SHORT_LIST: usize = 6;
const SHORT_ITEM: usize = 12;

/// A single item gets a line of its own only from this width on.
const LONG_ITEM: usize = 20;

/// Lists that are only together long enough break from this width on.
const LONG_LIST: usize = 40;

struct Search<'a, 't> {
    tree: &'t SyntaxTree<'t>,
    lines: &'a Lines,
    /// The source of the line.
    range: Range<usize>,
    /// The width of the indentation of the line.
    indentation: usize,
    /// How much of the line is beyond the limit.
    excess: usize,
    /// The least width of the content of a list that breaks.
    least: usize,
}

/// Where in the source new lines should start. `starts` has the output lines of the code that
/// begins a line, and where it is in the source.
pub fn find_breaks(
    tree: &SyntaxTree,
    lines: &Lines,
    text: &str,
    starts: &[(i32, usize)],
) -> Vec<usize> {
    let mut breaks = Vec::new();
    let mut starts = starts.iter().peekable();
    for (index, line) in text.lines().enumerate() {
        let number = index as i32 + 1;
        while starts.next_if(|start| start.0 < number).is_some() {}
        let Some(&&(first, start)) = starts.peek().filter(|start| start.0 == number) else {
            continue;
        };
        debug_assert_eq!(first, number);
        if line.len() + 3 * line.matches('\t').count() <= WIDTH {
            continue;
        }
        starts.next();
        let end = starts.peek().map_or(tree.source.len(), |start| start.1);
        let comment = comment_of(tree, line, start..end);
        if comment.is_some_and(is_about_line) {
            continue;
        }
        let code = line[..line.len() - comment.map_or(0, str::len)].trim_end();
        let Some(excess @ 1..) = width(code).checked_sub(WIDTH) else {
            continue;
        };
        let indentation = width(&line[..line.len() - line.trim_start_matches('\t').len()]);
        let search = Search {
            tree,
            lines,
            range: start..end,
            indentation,
            excess,
            least: excess,
        };
        breaks.extend(search.breaks().unwrap_or_default());
    }
    breaks
}

/// The line comment at the end of `line`, whose code is in `range` of the source.
fn comment_of<'t>(tree: &'t SyntaxTree<'t>, line: &str, range: Range<usize>) -> Option<&'t str> {
    (0..tree.first_node_at(range.end))
        .rev()
        .map(|index| tree.node(index))
        .take_while(|node| node.start() > range.start && matches!(node.kind(), "comment" | "\n"))
        .map(Node::text)
        .find(|text| text.starts_with("//") && line.ends_with(text))
}

/// Whether a comment is an instruction to a linter about the line that it is on.
fn is_about_line(comment: &str) -> bool {
    let text = comment.trim_start_matches(['/', ' ', '#']);
    is_directive(text) || text.starts_with("nolint") || text.starts_with("nosec")
}

fn width(text: &str) -> usize {
    text.chars().map(|c| if c == '\t' { TAB } else { 1 }).sum()
}

impl<'t> Search<'_, 't> {
    fn breaks(&self) -> Option<Vec<usize>> {
        self.breaks_between_items()
            .or_else(|| self.find(0..self.tree.len()))
            .or_else(|| {
                let least = LONG_LIST.min(self.excess);
                let range = self.range.clone();
                let search = Search {
                    range,
                    least,
                    ..*self
                };
                search.find(0..self.tree.len())
            })
    }

    /// Gives the items of a list that starts on an earlier line a line each.
    fn breaks_between_items(&self) -> Option<Vec<usize>> {
        let mut child = self.tree.node(self.tree.first_node_at(self.range.start));
        let mut breaks = None;
        while let Some(parent) = child.parent() {
            let is_list = matches!(
                parent.kind(),
                "argument_list" | "literal_value" | "parameter_list"
            );
            if is_list && parent.start() < self.range.start && child.is_named() {
                let before = self.tree.source.get(self.range.start..child.start());
                let is_first = before.is_none_or(|before| before.trim().is_empty());
                let mut end = self.range.start;
                let starts = std::iter::successors(Some(child), |node| node.next_sibling())
                    .filter(|node| node.is_named() && !node.is_extra())
                    .take_while(|item| {
                        // The items after one of several lines would otherwise take a pass each.
                        let continues_line = item.start() < end
                            || self.lines.line(item.start()) == self.lines.line(end);
                        end = item.end() - 1;
                        continues_line
                    })
                    .map(Node::start)
                    .skip(usize::from(is_first));
                let starts: Vec<usize> = starts.collect();
                breaks = (!starts.is_empty()).then_some(starts).or(breaks);
            }
            child = parent;
        }
        breaks
    }

    /// The breaks of the outermost code among `nodes` that can break, or `None` if nothing in them
    /// is long. An empty list means that no break helps.
    fn find(&self, nodes: Range<usize>) -> Option<Vec<usize>> {
        let first = self.tree.first_node_at(self.range.start).max(nodes.start);
        (first..nodes.end)
            .map(|index| self.tree.node(index))
            .take_while(|node| node.start() < self.range.end)
            .find_map(|node| self.breaks_of(node))
    }

    /// The breaks of `node` itself, or `None` to look into its children.
    // code-gauge-allow functionNcss -- one arm per kind of node
    fn breaks_of(&self, node: Node<'t>) -> Option<Vec<usize>> {
        match node.kind() {
            // Its lines would have the indentation of the body.
            "call_expression" if self.continues_header(node) => Some(Vec::new()),
            "function_declaration" | "method_declaration" | "func_literal" => {
                let body = node.field("body")?;
                let close = body.end() - 1;
                let is_one_line = self.is_on_line(body.start()) && self.is_on_line(close);
                let first = *statements_of(body).first()?;
                is_one_line.then(|| vec![first.start(), close])
            }
            "binary_expression" => self.operator_breaks(node),
            "call_expression" | "type_conversion_expression" => {
                let Form::Call {
                    arguments, dots, ..
                } = Expression::Node(node).form()
                else {
                    return None;
                };
                self.chain_breaks(node)
                    .or_else(|| self.list_breaks(&arguments, dots.is_some()))
            }
            // The call starts on an earlier line, or it has no list on this one.
            "argument_list" => {
                let Form::Call {
                    arguments, dots, ..
                } = Expression::Node(node.parent()?).form()
                else {
                    return None;
                };
                self.list_breaks(&arguments, dots.is_some())
            }
            "composite_literal" | "literal_value" => {
                let Form::Composite { elements, .. } = Expression::Node(node).form() else {
                    return None;
                };
                self.list_breaks(&elements, false)
            }
            "parameter_list" if node.field_name() != Some("receiver") => {
                let items: Vec<Expression> = parts(node).map(Into::into).collect();
                let list = List {
                    open: node.start(),
                    items,
                    close: node.end() - 1,
                };
                self.list_breaks(&list, false)
            }
            "expression_case" | "type_case" => {
                let values: Vec<Node> = node
                    .children()
                    .find(|child| child.kind() == "expression_list")
                    .map_or_else(
                        || {
                            node.children()
                                .filter(|child| child.field_name() == Some("type"))
                                .filter(|child| child.is_named())
                                .collect()
                        },
                        |list| parts(list).collect(),
                    );
                let is_on_line = values
                    .last()
                    .is_some_and(|last| self.is_on_line(last.end() - 1))
                    && self.is_on_line(node.start());
                (is_on_line && values.len() > 1).then(|| {
                    let items = values.iter().map(|value| value.range());
                    self.filled(items.collect(), self.indentation + "case ".len(), ", ")
                })
            }
            _ => None,
        }
    }

    fn is_on_line(&self, offset: usize) -> bool {
        self.range.contains(&offset) && self.lines.line(offset) == self.lines.line(self.range.start)
    }

    fn continues_header(&self, node: Node<'t>) -> bool {
        statement_with_header(node).is_some_and(|statement| {
            self.lines.line(statement.start()) < self.lines.line(node.start())
                && self.is_on_line(node.start())
        })
    }

    /// Each operand of `&&` and `||` gets a line, and those of `+` and `|` fill the lines.
    fn operator_breaks(&self, node: Node<'t>) -> Option<Vec<usize>> {
        let mut binary = Expression::Node(node).binary()?;
        if !self.is_on_line(node.start()) || !self.is_on_line(node.end() - 1) {
            return None;
        }
        let level = precedence(binary.operator);
        if !matches!(level, 1 | 2 | 4) {
            return None;
        }
        // The operands would have the indentation of the body.
        if statement_with_header(node).is_some() {
            return Some(Vec::new());
        }
        let mut operands = Vec::new();
        loop {
            operands.push(binary.right.start()..binary.right.end());
            match binary.left.binary() {
                Some(left) if precedence(left.operator) == level => binary = left,
                _ => break,
            }
        }
        operands.push(binary.left.start()..binary.left.end());
        operands.reverse();
        if level == 4 {
            let used = width(&self.tree.source[self.range.start..node.start()]);
            return Some(self.filled(operands, self.indentation + used, " + "));
        }
        Some(operands[1..].iter().map(|operand| operand.start).collect())
    }

    /// Each call of a long chain of calls gets a line.
    fn chain_breaks(&self, node: Node<'t>) -> Option<Vec<usize>> {
        if !self.is_on_line(node.start()) || !self.is_on_line(node.end() - 1) {
            return None;
        }
        let mut fields = Vec::new();
        let mut call = node;
        while call.kind() == "call_expression" {
            let function = call.field("function")?;
            if function.kind() != "selector_expression" {
                break;
            }
            let operand = function.field("operand")?;
            if operand.kind() == "call_expression" {
                fields.push(function.field("field")?.start());
            }
            call = operand;
        }
        fields.reverse();
        (fields.len() >= 2).then_some(fields)
    }

    /// Each item gets a line, except that a literal at the end stays beside the bracket and breaks
    /// itself.
    // code-gauge-allow functionNcss -- each rule depends on the ones before it
    // code-gauge-allow functionCognitiveComplexity -- each rule depends on the ones before it
    fn list_breaks(&self, list: &List<'t>, has_dots: bool) -> Option<Vec<usize>> {
        let last = list.items.last()?;
        if !self.is_on_line(list.open) {
            return None;
        }
        if !self.is_on_line(list.close) {
            return self.breaks_of_opened(list);
        }
        let content = width(&self.tree.source[list.open + 1..list.close]);
        let is_worthwhile = list.items.len() > 1 || content >= LONG_ITEM;
        if content < self.least || !is_worthwhile {
            return None;
        }
        let before = &self.tree.source[self.range.start..last.start()];
        // Looking twice would take exponential time for nested lists.
        let mut in_last = None;
        if !has_dots
            && let Some(inner) = hugged(*last)
            && self.indentation + width(before) + (inner.open - last.start()) < WIDTH
            && !list.items[..list.items.len() - 1]
                .iter()
                .any(|item| hugged(*item).is_some())
        {
            let breaks = self.find_in_item(*last);
            if !breaks.is_empty() {
                return Some(breaks);
            }
            in_last = Some(breaks);
        }
        let widths: Vec<usize> = list
            .items
            .iter()
            .map(|item| width(&self.tree.source[item.start()..item.end()]))
            .collect();
        if list.items.len() > SHORT_LIST && widths.iter().all(|&width| width <= SHORT_ITEM) {
            let items = list.items.iter().map(|item| item.start()..item.end());
            let mut breaks = vec![list.items[0].start()];
            breaks.extend(self.filled(items.collect(), self.indentation + TAB, ", "));
            breaks.push(list.close);
            return Some(breaks);
        }
        let longest = widths.iter().max().expect("the list has items");
        if self.indentation + TAB + longest + 1 > WIDTH {
            // Something in the longest item has to break anyway, or the line can only get shorter.
            let mut inner = in_last.unwrap_or_else(|| self.find_in_item(*last));
            for item in &list.items[..list.items.len() - 1] {
                if inner.is_empty() {
                    inner = self.find_in_item(*item);
                }
            }
            let is_shorter = self.indentation + TAB + longest + 1 < WIDTH + self.excess;
            if list.items.len() == 1 || inner.is_empty() && !is_shorter {
                return Some(inner);
            }
        }
        let starts = list.items.iter().map(|item| item.start());
        Some(starts.chain([list.close]).collect())
    }

    /// The breaks of a list that ends on a later line.
    fn breaks_of_opened(&self, list: &List<'t>) -> Option<Vec<usize>> {
        let last = *list.items.last()?;
        let last_line = self.lines.line(last.end() - 1);
        let is_hugged = self.is_on_line(last.start())
            && ends_with_literal(last)
            && last_line == self.lines.line(list.close);
        let starts = list.items.iter().map(|item| item.start());
        let mut starts: Vec<usize> = starts.take_while(|&start| self.is_on_line(start)).collect();
        if is_hugged || starts.is_empty() {
            return None;
        }
        starts.push(list.close);
        Some(starts)
    }

    fn find_in_item(&self, item: Expression<'t>) -> Vec<usize> {
        let breaks = match item {
            Expression::Node(node) => self.find(node.index()..node.subtree_end()),
            _ => None,
        };
        breaks.unwrap_or_default()
    }

    /// Starts a line before each item that does not fit after the one before it. The first one is
    /// at the column `start`.
    fn filled(&self, items: Vec<Range<usize>>, start: usize, separator: &str) -> Vec<usize> {
        let mut breaks = Vec::new();
        let mut column = start;
        for (index, item) in items.iter().enumerate() {
            // The space of the separator may be beyond the limit.
            let width = width(&self.tree.source[item.clone()]) + separator.len();
            if index > 0 && column + width - 1 > WIDTH {
                breaks.push(item.start);
                column = self.indentation + TAB;
            }
            column += width;
        }
        breaks
    }
}

/// The brackets of a literal that can stay beside the parenthesis of a call.
fn hugged(item: Expression<'_>) -> Option<List<'_>> {
    match item.form() {
        Form::Composite { elements, .. } => (!elements.items.is_empty()).then_some(elements),
        Form::Unary("&", operand) => hugged(operand),
        Form::Function(node) => {
            let body = node.field("body")?;
            Some(List {
                open: body.start(),
                items: Vec::new(),
                close: body.end() - 1,
            })
        }
        _ => None,
    }
}

/// Whether the last line of the item has only closing brackets, as after the body of a function
/// that is the last argument of a call.
fn ends_with_literal(item: Expression) -> bool {
    match item.form() {
        Form::Call { arguments, .. } => {
            let last = arguments.items.last();
            last.is_some_and(|last| ends_with_literal(*last))
        }
        _ => hugged(item).is_some(),
    }
}

/// The statement that has `node` in its header, outside brackets.
fn statement_with_header(node: Node) -> Option<Node> {
    let mut node = node;
    while let Some(parent) = node.parent() {
        if parent.kind().ends_with("_statement") {
            let has_header = matches!(
                parent.kind(),
                "if_statement" | "for_statement" | "expression_switch_statement"
            );
            return has_header.then_some(parent);
        }
        if matches!(
            parent.kind(),
            "argument_list" | "literal_value" | "parenthesized_expression" | "block"
        ) {
            return None;
        }
        node = parent;
    }
    None
}
