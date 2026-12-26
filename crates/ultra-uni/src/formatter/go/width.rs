//! Finds where to break lines that are too long.

use std::ops::Range;

use super::{
    docs::is_directive,
    lines::Lines,
    statements::{parts, statements_of},
    tree::{Expression, Form, List, precedence, siblings_before},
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

#[derive(Clone, Copy, Default)]
struct Context {
    /// The ancestor directly inside a list or case, or the root.
    item: u32,
    /// One-based, zero outside a statement header.
    header_line: i32,
}

struct Search<'a, 't> {
    tree: &'t SyntaxTree<'t>,
    lines: &'a Lines,
    contexts: &'a [Context],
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
    let contexts = std::cell::OnceCell::new();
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
        if comment.is_some_and(is_about_line) || follows_instruction(tree.source, start) {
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
            contexts: contexts.get_or_init(|| contexts_of(tree, lines)),
            range: start..end,
            indentation,
            excess,
            least: excess,
        };
        breaks.extend(search.breaks().unwrap_or_default());
    }
    breaks
}

/// Walking up the tree for every call or continuation line makes long chains quadratic.
fn contexts_of(tree: &SyntaxTree, lines: &Lines) -> Vec<Context> {
    let mut contexts: Vec<Context> = Vec::with_capacity(tree.len());
    for node in tree.nodes() {
        let Some(parent) = node.parent() else {
            contexts.push(Context::default());
            continue;
        };
        let mut context = contexts[parent.index()];
        if holds_items(parent) {
            context.item = node.index() as u32;
        }
        context.header_line = match parent.kind() {
            "if_statement" | "for_statement" | "expression_switch_statement" => {
                lines.line(parent.start())
            }
            "argument_list" | "literal_value" | "parenthesized_expression" | "statement_list" => 0,
            kind if kind.ends_with("_statement") => 0,
            _ => context.header_line,
        };
        contexts.push(context);
    }
    contexts
}

fn holds_items(node: Node) -> bool {
    is_list(node) || matches!(node.kind(), "expression_case" | "type_case")
}

fn is_list(node: Node) -> bool {
    matches!(
        node.kind(),
        "argument_list" | "literal_value" | "parameter_list"
    )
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

/// Whether a comment is an instruction to a linter about the line that it is on. Like Go, linters
/// take a space after the slashes for the start of prose, except before these two words.
fn is_about_line(comment: &str) -> bool {
    let text = comment.trim_start_matches('/');
    let word = text.trim_start_matches([' ', '#']);
    is_directive(text) || word.starts_with("nolint") || word.starts_with("nosec")
}

/// Whether a comment right above the line at `start` is an instruction to a linter, such as
/// `//lint:ignore`, which covers only one line. Those to the compiler are about declarations.
pub fn follows_instruction(source: &str, start: usize) -> bool {
    let before = source[..start].trim_end_matches([' ', '\t']);
    let is_comment = |line: &&str| line.trim_start().starts_with("//");
    before.ends_with('\n')
        && before
            .lines()
            .rev()
            .map_while(|line| Some(line.trim()).filter(is_comment))
            .any(|comment| {
                let is_for_compiler = ["//go:", "//export ", "//extern ", "//line "]
                    .iter()
                    .any(|prefix| comment.starts_with(prefix));
                !is_for_compiler && is_about_line(comment)
            })
}

/// Whether an instruction to a linter is at the end of the line that starts at `start`, possibly
/// after another comment.
pub fn ends_with_instruction(tree: &SyntaxTree, start: usize) -> bool {
    let length = tree.source[start..].find('\n');
    let end = length.map_or(tree.source.len(), |length| start + length);
    let last = tree.first_node_at(end).checked_sub(1);
    last.map(|index| tree.node(index).text())
        .is_some_and(|text| text.starts_with("//") && text.split(" //").any(is_about_line))
}

fn width(text: &str) -> usize {
    text.chars().map(|c| if c == '\t' { TAB } else { 1 }).sum()
}

impl<'t> Search<'_, 't> {
    fn breaks(&self) -> Option<Vec<usize>> {
        self.breaks_between_items()
            .or_else(|| self.find(0..self.tree.len()))
            .or_else(|| {
                if self.least <= LONG_LIST {
                    return None;
                }
                let search = Search {
                    range: self.range.clone(),
                    least: LONG_LIST,
                    ..*self
                };
                search.find(0..self.tree.len())
            })
    }

    /// Gives the items of a list that starts on an earlier line a line each.
    fn breaks_between_items(&self) -> Option<Vec<usize>> {
        let in_list = |node: Node| self.tree.node(self.contexts[node.index()].item as usize);
        let mut child = in_list(self.tree.node(self.tree.first_node_at(self.range.start)));
        let mut breaks = None;
        while let Some(parent) = child.parent() {
            let continues = parent.start() < self.range.start;
            if continues && !is_list(parent) {
                let starts = self.case_breaks(parent).filter(|starts| !starts.is_empty());
                breaks = starts.or(breaks);
            }
            if is_list(parent) && continues && child.is_named() {
                let start = self.start_with_comments(child.start());
                let before = self.tree.source.get(self.range.start..start);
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
                    .map(|item| self.start_with_comments(item.start()))
                    .skip(usize::from(is_first));
                let starts: Vec<usize> = starts.collect();
                breaks = (!starts.is_empty()).then_some(starts).or(breaks);
            }
            child = in_list(parent);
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
            "expression_case" | "type_case" => self.case_breaks(node),
            _ => None,
        }
    }

    /// Fills the current line of the values of a `case`.
    fn case_breaks(&self, node: Node<'t>) -> Option<Vec<usize>> {
        let list = match node.kind() {
            "expression_case" => parts(node)
                .next()
                .filter(|child| child.kind() == "expression_list")?,
            "type_case" => node,
            _ => return None,
        };
        let (start, next_start) = if self.is_on_line(node.start()) {
            (self.indentation + "case ".len(), self.indentation + TAB)
        } else {
            (self.indentation, self.indentation)
        };
        let first = self
            .tree
            .first_node_at(self.range.start)
            .max(list.index() + 1);
        let values: Vec<_> = (first..list.subtree_end())
            .map(|index| self.tree.node(index))
            .take_while(|value| self.is_on_line(value.start()))
            .filter(|value| {
                value.is_named()
                    && !value.is_extra()
                    && value.kind() != "comment"
                    && value
                        .parent()
                        .is_some_and(|parent| parent.index() == list.index())
                    && (node.kind() != "type_case" || value.field_name() == Some("type"))
            })
            .map(|value| self.start_with_comments(value.start())..value.end())
            .collect();
        (values.len() > 1).then(|| self.filled(values, start, next_start, ", "))
    }

    /// Where an item starts with the comments before it, such as its name: `/* name= */ nil`.
    fn start_with_comments(&self, start: usize) -> usize {
        let node = self.tree.node(self.tree.first_node_at(start));
        let line = self.lines.line(start);
        let names_item = |comment: Node| {
            let text = comment.text().trim_end_matches("*/").trim_end();
            text.ends_with(['=', ':'])
        };
        let mut start = start;
        let mut follows_comma = false;
        for node in siblings_before(node) {
            if self.lines.line(node.start()) != line {
                break;
            }
            // gofmt keeps a comment before the comma that it was written before, so that the name of
            // an item can be there too: `true /* name= */, false`.
            if node.is_extra() && (!follows_comma || names_item(node)) {
                start = node.start();
            } else if node.kind() == "," && !follows_comma {
                follows_comma = true;
            } else {
                break;
            }
        }
        start
    }

    fn is_on_line(&self, offset: usize) -> bool {
        self.range.contains(&offset) && self.lines.line(offset) == self.lines.line(self.range.start)
    }

    fn continues_header(&self, node: Node<'t>) -> bool {
        let header = self.contexts[node.index()].header_line;
        header != 0 && header < self.lines.line(node.start()) && self.is_on_line(node.start())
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
        if self.contexts[node.index()].header_line != 0 {
            return Some(Vec::new());
        }
        let mut operands = Vec::new();
        loop {
            let start = self.start_with_comments(binary.right.start());
            operands.push(start..binary.right.end());
            match binary.left.binary() {
                Some(left) if precedence(left.operator) == level => binary = left,
                _ => break,
            }
        }
        operands.push(binary.left.start()..binary.left.end());
        operands.reverse();
        if level == 4 {
            let used = width(&self.tree.source[self.range.start..node.start()]);
            let breaks = self.filled(
                operands,
                self.indentation + used,
                self.indentation + TAB,
                " + ",
            );
            // What is too long can be inside an operand or after them.
            return (!breaks.is_empty()).then_some(breaks);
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
        let items: Vec<Range<usize>> = list
            .items
            .iter()
            .map(|item| self.start_with_comments(item.start())..item.end())
            .collect();
        let widths: Vec<usize> = items
            .iter()
            .map(|item| width(&self.tree.source[item.clone()]))
            .collect();
        if list.items.len() > SHORT_LIST && widths.iter().all(|&width| width <= SHORT_ITEM) {
            let start = self.indentation + TAB;
            let mut breaks = vec![items[0].start];
            breaks.extend(self.filled(items, start, start, ", "));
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
        let starts = items.iter().map(|item| item.start);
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
        let mut starts: Vec<usize> = starts
            .take_while(|&start| self.is_on_line(start))
            .map(|start| self.start_with_comments(start))
            .collect();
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
    /// at the column `start`, and the lines that it starts are at `next_start`.
    fn filled(
        &self,
        items: Vec<Range<usize>>,
        start: usize,
        next_start: usize,
        separator: &str,
    ) -> Vec<usize> {
        let mut breaks = Vec::new();
        let mut column = start;
        for (index, item) in items.iter().enumerate() {
            // The space of the separator may be beyond the limit.
            let width = width(&self.tree.source[item.clone()]) + separator.len();
            if index > 0 && column + width - 1 > WIDTH {
                breaks.push(item.start);
                column = next_start;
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
