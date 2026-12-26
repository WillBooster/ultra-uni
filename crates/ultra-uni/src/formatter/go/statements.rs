//! Prints statements.

use super::{
    comments::Comments,
    expressions::ListStyle,
    output::{NOT_ONE_LINE, Printer, Space},
    tree::{Expression, Form, field, only_child, static_operator, token},
};
use crate::syntax::Node;
impl<'a> Printer<'a> {
    // code-gauge-allow functionNcss -- one flat sequence of declarations
    pub fn file(&mut self, root: Node<'a>) {
        let items: Vec<Node> = parts(root).collect();
        let Some(package) = items.first().filter(|item| item.kind() == "package_clause") else {
            // A part of a file, which has statements.
            self.statements(&items, false, false);
            self.space(Space::Line);
            return;
        };
        self.at(package.start());
        self.punctuation("package");
        self.space(Space::Blank);
        self.expression(only_child(*package).into(), 1);
        let mut kind_before = "";
        let mut had_lines = false;
        for item in &items[1..] {
            let kind = match item.kind() {
                "method_declaration" => "function_declaration",
                kind => kind,
            };
            let is_function = kind == "function_declaration";
            let has_body = is_function && self.statement_size(*item) == NOT_ONE_LINE;
            let is_apart =
                kind != kind_before || has_body || had_lines || self.has_comment_above(*item);
            had_lines = has_body;
            let line = self.line_of(item.start());
            let has_lines = line < self.line_of(item.end() - 1);
            self.break_to(
                line,
                if is_apart { 2 } else { 1 },
                None,
                is_function && has_lines,
            );
            self.statement(*item, false);
            kind_before = kind;
        }
        self.space(Space::Line);
    }

    /// Prints each statement on a line of its own, without a line break after the last one.
    /// `ends_block` tells whether a closing brace follows.
    fn statements(&mut self, nodes: &[Node<'a>], is_indented: bool, ends_block: bool) {
        if is_indented {
            self.space(Space::Indent);
        }
        let mut mark = None;
        let mut labels = 0;
        for (index, node) in nodes.iter().enumerate() {
            if node.kind() == "empty_statement" {
                continue;
            }
            let ends_columns =
                mark.is_none_or(|mark| !is_indented || self.has_lines_since(mark, labels));
            if !self.is_empty() {
                self.break_to(self.line_of(node.start()), 1, None, ends_columns);
            }
            mark = Some(self.mark_line());
            self.statement(*node, ends_block && index == nodes.len() - 1);
            labels = labels_of(*node).count() as i32;
        }
        if is_indented {
            self.space(Space::Dedent);
        }
    }

    pub fn statement_size(&self, node: Node<'a>) -> usize {
        self.measure(node.index() as u64, |printer| {
            printer.statement(node, false)
        })
    }

    pub fn statement(&mut self, node: Node<'a>, ends_block: bool) {
        self.nested(|printer| {
            printer.at(node.start());
            printer.statement_unchecked(node, ends_block);
        });
    }

    fn statement_unchecked(&mut self, node: Node<'a>, ends_block: bool) {
        match node.kind() {
            "const_declaration" | "var_declaration" | "type_declaration" | "import_declaration" => {
                self.declaration(node)
            }
            "function_declaration" | "method_declaration" => self.function_declaration(node),
            "package_clause" => {
                self.punctuation("package");
                self.space(Space::Blank);
                self.expression(only_child(node).into(), 1);
            }
            "empty_statement" => {}
            "labeled_statement" => self.labeled(node, ends_block),
            "expression_statement" => self.expression(only_child(node).into(), 1),
            "send_statement" => {
                self.expression(field(node, "channel").into(), 1);
                self.space(Space::Blank);
                self.at(token(node, "<-"));
                self.punctuation("<-");
                self.space(Space::Blank);
                self.expression(field(node, "value").into(), 1);
            }
            "inc_statement" | "dec_statement" => {
                self.expression(only_child(node).into(), 2);
                let operator = if node.kind() == "inc_statement" {
                    "++"
                } else {
                    "--"
                };
                self.at(token(node, operator));
                self.punctuation(operator);
            }
            "assignment_statement" | "short_var_declaration" => {
                let right = expressions(field(node, "right"));
                self.assignment(node, field(node, "left"), &right);
            }
            "receive_statement" => match node.field("left") {
                Some(left) => {
                    self.assignment(node, left, &[field(node, "right").into()]);
                }
                None => self.expression(field(node, "right").into(), 1),
            },
            "go_statement" | "defer_statement" => {
                self.punctuation(if node.kind() == "go_statement" {
                    "go"
                } else {
                    "defer"
                });
                self.space(Space::Blank);
                self.expression(only_child(node).into(), 1);
            }
            "return_statement" => self.return_statement(node),
            "break_statement" => self.jump("break", node),
            "continue_statement" => self.jump("continue", node),
            "goto_statement" => self.jump("goto", node),
            "fallthrough_statement" => self.punctuation("fallthrough"),
            "block" => self.block(node),
            "if_statement" => self.if_statement(node),
            "for_statement" => self.for_statement(node),
            "expression_switch_statement" => {
                self.punctuation("switch");
                let value = node.field("value").map(Into::into);
                let has_header = has_token(node, ";");
                self.header(node.field("initializer"), has_header, value);
                self.cases(node);
            }
            "type_switch_statement" => self.type_switch(node),
            "select_statement" => {
                self.punctuation("select");
                self.space(Space::Blank);
                self.cases(node);
            }
            "expression_case" | "type_case" | "communication_case" | "default_case" => {
                self.case(node, ends_block);
            }
            _ => self.expression(node.into(), 1),
        }
    }

    fn assignment(&mut self, node: Node<'a>, left: Node<'a>, right: &[Expression<'a>]) {
        let left = expressions(left);
        let operator = match node.field("operator") {
            Some(operator) => operator,
            None => node
                .children()
                .find(|child| matches!(child.kind(), "=" | ":="))
                .expect("an assignment has an operator"),
        };
        let depth = if left.len() > 1 && right.len() > 1 {
            2
        } else {
            1
        };
        let (start, position) = (left[0].start(), operator.start());
        self.list(
            Some(start),
            &left,
            depth,
            ListStyle::default(),
            Some(position),
        );
        self.space(Space::Blank);
        self.at(position);
        self.punctuation(static_operator(operator.kind()));
        self.space(Space::Blank);
        self.list(Some(position), right, depth, ListStyle::default(), None);
    }

    fn return_statement(&mut self, node: Node<'a>) {
        self.punctuation("return");
        let Some(values) = parts(node).next() else {
            return;
        };
        self.space(Space::Blank);
        let values = expressions(values);
        // A line break before the first value would end the statement, so no place is known.
        let is_flush = self.is_better_indented(&values);
        if is_flush {
            self.space(Space::Indent);
        }
        let style = ListStyle {
            ends_with_comma: false,
            is_flush,
        };
        self.list(None, &values, 1, style, None);
        if is_flush {
            self.space(Space::Dedent);
        }
    }

    /// Whether several values take several lines, so that all of them should have the same
    /// indentation.
    fn is_better_indented(&self, values: &[Expression<'a>]) -> bool {
        if values.len() < 2 {
            return false;
        }
        let mut line = self.line_of(values[0].start());
        let mut count = 0;
        for value in values {
            let (start, end) = (self.line_of(value.start()), self.line_of(value.end() - 1));
            if line < start {
                return true;
            }
            if start < end && !is_composite(*value) {
                count += 1;
            }
            line = end;
        }
        count > 1
    }

    fn jump(&mut self, keyword: &'static str, node: Node<'a>) {
        self.punctuation(keyword);
        if let Some(label) = parts(node).next() {
            self.space(Space::Blank);
            self.expression(label.into(), 1);
        }
    }

    fn labeled(&mut self, node: Node<'a>, ends_block: bool) {
        self.space(Space::Dedent);
        self.expression(field(node, "label").into(), 1);
        self.at(token(node, ":"));
        self.punctuation(":");
        self.space(Space::Indent);
        let statement = parts(node).nth(1);
        match statement {
            Some(statement) if statement.kind() != "empty_statement" => {
                self.break_to(self.line_of(statement.start()), 1, None, true);
                self.statement(statement, ends_block);
            }
            _ if ends_block => {}
            _ => {
                self.space(Space::Line);
                self.at(statement.map_or(node.end(), Node::start));
                self.punctuation(";");
            }
        }
    }

    pub fn block(&mut self, node: Node<'a>) {
        self.at(node.start());
        self.punctuation("{");
        self.statements(&statements_of(node), true, true);
        self.close_block(node.end() - 1);
    }

    fn close_block(&mut self, close: usize) {
        self.break_to(self.line_of(close), 1, None, true);
        self.at(close);
        self.punctuation("}");
    }

    fn if_statement(&mut self, node: Node<'a>) {
        let mut node = node;
        loop {
            self.punctuation("if");
            let condition = field(node, "condition").into();
            let has_header = has_token(node, ";");
            self.header(node.field("initializer"), has_header, Some(condition));
            self.block(field(node, "consequence"));
            let Some(alternative) = node.field("alternative") else {
                return;
            };
            self.space(Space::Blank);
            self.punctuation("else");
            self.space(Space::Blank);
            self.at(alternative.start());
            if alternative.kind() == "block" {
                self.block(alternative);
                return;
            }
            node = alternative;
        }
    }

    /// What is between the keyword of a statement and its body.
    fn header(
        &mut self,
        initializer: Option<Node<'a>>,
        has_separator: bool,
        value: Option<Expression<'a>>,
    ) {
        self.space(Space::Blank);
        if has_separator && let Some(initializer) = initializer {
            self.statement(initializer, false);
            self.punctuation(";");
            self.space(Space::Blank);
        }
        if let Some(value) = value {
            self.expression(without_redundant_parentheses(value), 1);
            self.space(Space::Blank);
        }
    }

    // code-gauge-allow functionNcss -- one flat sequence of tokens
    // code-gauge-allow functionCognitiveComplexity -- one flat sequence of tokens
    fn for_statement(&mut self, node: Node<'a>) {
        self.punctuation("for");
        let header = parts(node).next().expect("a loop has a body");
        match header.kind() {
            "block" => self.space(Space::Blank),
            "for_clause" => {
                let get = |name| header.field(name);
                let condition = get("condition").map(Expression::Node);
                match (get("initializer"), get("update")) {
                    (None, None) => self.header(None, false, condition),
                    (initializer, update) => {
                        self.space(Space::Blank);
                        if let Some(initializer) = initializer {
                            self.statement(initializer, false);
                        }
                        self.punctuation(";");
                        self.space(Space::Blank);
                        if let Some(condition) = condition {
                            self.expression(without_redundant_parentheses(condition), 1);
                        }
                        self.punctuation(";");
                        self.space(Space::Blank);
                        if let Some(update) = update {
                            self.statement(update, false);
                            self.space(Space::Blank);
                        }
                    }
                }
            }
            "range_clause" => {
                self.space(Space::Blank);
                if let Some(left) = header.field("left") {
                    for (index, target) in expressions(left).into_iter().enumerate() {
                        if index > 0 {
                            self.at(target.start());
                            self.punctuation(",");
                            self.space(Space::Blank);
                        }
                        self.expression(target, 1);
                    }
                    self.space(Space::Blank);
                    let operator = header
                        .children()
                        .find(|child| matches!(child.kind(), "=" | ":="))
                        .expect("the targets have an operator");
                    self.at(operator.start());
                    self.punctuation(static_operator(operator.kind()));
                    self.space(Space::Blank);
                }
                self.punctuation("range");
                self.space(Space::Blank);
                let value = field(header, "right").into();
                self.expression(without_redundant_parentheses(value), 1);
                self.space(Space::Blank);
            }
            _ => self.header(None, false, Some(header.into())),
        }
        self.block(field(node, "body"));
    }

    fn type_switch(&mut self, node: Node<'a>) {
        self.punctuation("switch");
        if let Some(initializer) = node.field("initializer") {
            self.space(Space::Blank);
            self.statement(initializer, false);
            self.punctuation(";");
        }
        self.space(Space::Blank);
        let value = Expression::TypeOf(node);
        match node.field("alias") {
            Some(alias) => {
                self.at(alias.start());
                self.assignment(node, alias, &[value]);
            }
            None => self.expression(value, 1),
        }
        self.space(Space::Blank);
        self.cases(node);
    }

    fn cases(&mut self, node: Node<'a>) {
        let open = token(node, "{");
        let close = node.end() - 1;
        let cases: Vec<Node> = parts(node)
            .filter(|part| part.kind().ends_with("_case"))
            .collect();
        self.at(open);
        self.punctuation("{");
        let is_select = node.kind() == "select_statement";
        if is_select && cases.is_empty() && !self.has_comment_before(close) {
            self.at(close);
            self.punctuation("}");
            return;
        }
        self.statements(&cases, false, true);
        self.close_block(close);
    }

    fn case(&mut self, node: Node<'a>, ends_block: bool) {
        let colon = token(node, ":");
        let values: Vec<Expression> = match node.kind() {
            "expression_case" => expressions(field(node, "value")),
            "type_case" => node
                .children()
                .filter(|child| child.is_named() && child.field_name() == Some("type"))
                .map(Into::into)
                .collect(),
            _ => Vec::new(),
        };
        if node.kind() == "default_case" {
            self.punctuation("default");
        } else {
            self.punctuation("case");
            self.space(Space::Blank);
            if let Some(communication) = node.field("communication") {
                self.statement(communication, false);
            } else {
                let style = ListStyle::default();
                self.list(Some(node.start()), &values, 1, style, Some(colon));
            }
        }
        self.at(colon);
        self.punctuation(":");
        self.statements(&statements_of(node), true, ends_block);
    }

    fn comments(&self) -> &'a Comments {
        &self.file.comments
    }

    pub fn has_comment_beside(&self, node: Node<'a>) -> bool {
        self.comments()
            .is_after(node.end(), self.file.source, &self.file.lines)
    }

    fn has_comment_above(&self, node: Node<'a>) -> bool {
        self.comments()
            .is_before(node.start(), self.file.source, &self.file.lines)
    }
}

/// The named children that are code. A comment that ends a statement is a part of the tree, unlike
/// other comments.
pub fn parts(node: Node) -> impl Iterator<Item = Node> {
    node.code_children()
        .filter(|child| child.kind() != "comment")
}

pub fn statements_of(node: Node) -> Vec<Node> {
    parts(node)
        .find(|part| part.kind() == "statement_list")
        .into_iter()
        .flat_map(parts)
        .collect()
}

fn labels_of(node: Node) -> impl Iterator<Item = Node> {
    std::iter::successors(Some(node), |node| parts(*node).nth(1))
        .take_while(|node| node.kind() == "labeled_statement")
}

pub fn expressions(node: Node) -> Vec<Expression> {
    node.code_children().map(Into::into).collect()
}

pub fn has_token(node: Node, text: &str) -> bool {
    node.children().any(|child| child.kind() == text)
}

/// Whether the value is a composite literal or the address of one.
fn is_composite(value: Expression) -> bool {
    match value.without_parentheses().form() {
        Form::Composite { .. } => true,
        Form::Unary("&", operand) => {
            matches!(operand.without_parentheses().form(), Form::Composite { .. })
        }
        _ => false,
    }
}

/// Removes the parentheses around a whole condition. They stay if they protect a composite
/// literal, whose brace would otherwise start the body.
fn without_redundant_parentheses(value: Expression) -> Expression {
    let mut value = value;
    while let Form::Parenthesized {
        content: Expression::Node(content),
        ..
    } = value.form()
    {
        if has_open_literal(content) {
            break;
        }
        value = content.into();
    }
    value
}

fn has_open_literal(root: Node) -> bool {
    let mut nodes = vec![root];
    while let Some(node) = nodes.pop() {
        match node.kind() {
            "parenthesized_expression" | "parenthesized_type" => {}
            "composite_literal" => {
                let kind = field(node, "type").kind();
                if matches!(kind, "type_identifier" | "qualified_type") {
                    return true;
                }
            }
            _ => nodes.extend(node.children()),
        }
    }
    false
}
