//! Prints declarations, and the types and functions in them.

use super::{
    expressions::ListStyle,
    output::{NOT_ONE_LINE, Printer, Space},
    statements::{expressions, has_token, parts, statements_of},
    tree::{Expression, Form, field, only_child, token},
};
use crate::syntax::Node;

/// A function with its body on one line is at most this long.
const ONE_LINE_FUNCTION: usize = 100;

/// A struct or interface on one line has a type of at most this length.
const ONE_LINE_TYPE: usize = 30;

/// Parameters of one type, or a single result.
struct Parameter<'a> {
    node: Node<'a>,
    names: Vec<Node<'a>>,
    kind: Expression<'a>,
}

impl<'a> Printer<'a> {
    pub fn function_declaration(&mut self, node: Node<'a>) {
        self.punctuation("func");
        let start = self.column - "func ".len();
        self.space(Space::Blank);
        if let Some(receiver) = node.field("receiver") {
            self.parameters(receiver, false);
            self.space(Space::Blank);
        }
        self.expression(field(node, "name").into(), 1);
        self.signature(node);
        if let Some(body) = node.field("body") {
            let header = self.length_since(node.start(), start);
            self.function_body(header, Space::Column, body);
        }
    }

    /// The length of the output since the column `start`, where the code at `offset` starts, or
    /// more than any limit if it has several lines.
    pub fn length_since(&self, offset: usize, start: usize) -> usize {
        if self.line_of(offset) == self.is_at_line() {
            self.column - start
        } else {
            NOT_ONE_LINE
        }
    }

    pub fn signature(&mut self, node: Node<'a>) {
        if let Some(parameters) = node.field("type_parameters") {
            self.parameters(parameters, false);
        }
        self.parameters(field(node, "parameters"), false);
        let Some(result) = node.field("result") else {
            return;
        };
        if result.kind() != "parameter_list" {
            self.space(Space::Blank);
            self.expression(Expression::Node(result).without_parentheses(), 1);
            return;
        }
        match &read_parameters(result)[..] {
            [] => {}
            [single] if single.names.is_empty() => {
                self.space(Space::Blank);
                self.expression(single.kind.without_parentheses(), 1);
            }
            _ => {
                self.space(Space::Blank);
                self.parameters(result, false);
            }
        }
    }

    /// `is_type` tells whether they are the type parameters of a type, whose brackets could also
    /// be those of an array.
    // code-gauge-allow functionNcss -- the breaks of a parameter list depend on each other
    // code-gauge-allow functionCognitiveComplexity -- the breaks of a parameter list depend on each other
    fn parameters(&mut self, list: Node<'a>, is_type: bool) {
        let (open, close) = match list.kind() {
            "type_parameter_list" => ("[", "]"),
            _ => ("(", ")"),
        };
        self.at(list.start());
        self.punctuation(open);
        let parameters = read_parameters(list);
        let mut line_before = self.line_of(list.start());
        let mut is_indented = false;
        for (index, parameter) in parameters.iter().enumerate() {
            let line = self.line_of(parameter.node.start());
            let needs_break = line_before < line;
            if index > 0 {
                if !needs_break {
                    self.at(parameter.node.start());
                }
                self.punctuation(",");
            }
            let indent = (!is_indented).then_some(Space::Indent);
            if needs_break && self.break_to(line, 0, indent, true) > 0 {
                is_indented = true;
            } else if index > 0 {
                self.space(Space::Blank);
            }
            if !parameter.names.is_empty() {
                self.names(&parameter.names, !is_indented);
                self.space(Space::Blank);
            }
            self.expression(parameter.kind.without_parentheses(), 1);
            line_before = self.line_of(parameter.node.end() - 1);
        }
        let end = list.end() - 1;
        if !parameters.is_empty() && line_before < self.line_of(end) {
            self.punctuation(",");
            self.break_to(self.line_of(end), 0, None, true);
        } else if is_type
            && let [parameter] = &parameters[..]
            && parameter.names.len() == 1
            && could_be_length(parameter.kind.without_parentheses())
        {
            self.punctuation(",");
        }
        if is_indented {
            self.space(Space::Dedent);
        }
        self.at(end);
        self.punctuation(close);
    }

    /// `indents` tells whether the names after a line break are indented.
    fn names(&mut self, names: &[Node<'a>], indents: bool) {
        let names: Vec<Expression> = names.iter().map(|&name| name.into()).collect();
        let style = ListStyle {
            ends_with_comma: false,
            is_flush: !indents,
        };
        self.list(None, &names, 1, style, None);
    }

    /// Prints the body on the line of the header if the source does and both are short.
    pub fn function_body(&mut self, header: usize, separator: Space, body: Node<'a>) {
        let literal_depth = std::mem::take(&mut self.literal_depth);
        let statements = statements_of(body);
        let (open, close) = (body.start(), body.end() - 1);
        if self.is_one_line_body(header, &statements, open, close) {
            self.space(separator);
            self.at(open);
            self.punctuation("{");
            for (index, statement) in statements.iter().enumerate() {
                if index > 0 {
                    self.punctuation(";");
                }
                self.space(Space::Blank);
                self.statement(*statement, index == statements.len() - 1);
            }
            if !statements.is_empty() {
                self.space(Space::Blank);
            }
            self.note_opening();
            self.keeps_comment_line = true;
            self.at(close);
            self.punctuation("}");
            self.keeps_comment_line = false;
        } else {
            self.space(Space::Blank);
            self.block(body);
        }
        self.literal_depth = literal_depth;
    }

    fn is_one_line_body(
        &self,
        header: usize,
        statements: &[Node<'a>],
        open: usize,
        close: usize,
    ) -> bool {
        if self.line_of(open) != self.line_of(close) || statements.len() > 5 {
            return false;
        }
        let mut size = header + self.comment_length_before(close);
        for (index, statement) in statements.iter().enumerate() {
            if size > ONE_LINE_FUNCTION {
                return false;
            }
            size += self.statement_size(*statement) + if index > 0 { 2 } else { 0 };
        }
        size <= ONE_LINE_FUNCTION
    }

    // code-gauge-allow functionNcss -- one flat sequence of tokens
    pub fn declaration(&mut self, node: Node<'a>) {
        let keyword = match node.kind() {
            "const_declaration" => "const",
            "var_declaration" => "var",
            "type_declaration" => "type",
            _ => "import",
        };
        self.punctuation(keyword);
        self.space(Space::Blank);
        let list = parts(node)
            .find(|part| part.kind().ends_with("_spec_list"))
            .unwrap_or(node);
        let specs: Vec<Node> = parts(list).collect();
        if !has_token(list, "(") {
            self.spec(specs[0], false, true);
            return;
        }
        self.at(token(list, "("));
        self.punctuation("(");
        if !specs.is_empty() {
            self.space(Space::Indent);
            self.space(Space::Section);
            let is_table = specs.len() > 1;
            let has_values = matches!(keyword, "const" | "var");
            let type_columns = has_type_columns(&specs);
            let mut mark = None;
            for (index, spec) in specs.iter().enumerate() {
                if let Some(mark) = mark {
                    let ends_columns = self.has_lines_since(mark, 0);
                    self.break_to(self.line_of(spec.start()), 1, None, ends_columns);
                }
                mark = Some(self.mark_line());
                if is_table && has_values {
                    self.value_row(*spec, type_columns[index]);
                } else {
                    self.spec(*spec, is_table, false);
                }
            }
            self.space(Space::Dedent);
            self.space(Space::Section);
        }
        self.at(list.end() - 1);
        self.punctuation(")");
    }

    fn value_row(&mut self, spec: Node<'a>, has_type_column: bool) {
        self.names(&names_of(spec), false);
        let kind = spec.field("type");
        let value = spec.field("value");
        let mut columns = 3;
        if kind.is_some() || has_type_column {
            self.space(Space::Column);
            columns -= 1;
        }
        if let Some(kind) = kind {
            self.expression(kind.into(), 1);
        }
        if let Some(value) = value {
            self.space(Space::Column);
            self.punctuation("=");
            self.space(Space::Blank);
            self.list(None, &expressions(value), 1, ListStyle::default(), None);
            columns -= 1;
        }
        if self.has_comment_beside(spec) {
            (0..columns).for_each(|_| self.space(Space::Column));
        }
    }

    // code-gauge-allow functionNcss -- one arm per kind of declaration
    fn spec(&mut self, spec: Node<'a>, is_table: bool, is_alone: bool) {
        match spec.kind() {
            "import_spec" => {
                if let Some(name) = spec.field("name") {
                    self.expression(name.into(), 1);
                    self.space(Space::Blank);
                }
                let path = field(spec, "path");
                self.at(path.start());
                self.literal(&import_path(path.text()));
            }
            "type_spec" | "type_alias" => {
                self.expression(field(spec, "name").into(), 1);
                if let Some(parameters) = spec.field("type_parameters") {
                    self.parameters(parameters, true);
                }
                self.space(if is_table {
                    Space::Column
                } else {
                    Space::Blank
                });
                if spec.kind() == "type_alias" {
                    self.punctuation("=");
                    self.space(Space::Blank);
                }
                self.expression(field(spec, "type").into(), 1);
            }
            _ => {
                self.names(&names_of(spec), is_alone);
                if let Some(kind) = spec.field("type") {
                    self.space(Space::Blank);
                    self.expression(kind.into(), 1);
                }
                if let Some(value) = spec.field("value") {
                    self.space(Space::Blank);
                    self.punctuation("=");
                    self.space(Space::Blank);
                    self.list(None, &expressions(value), 1, ListStyle::default(), None);
                }
            }
        }
    }

    pub fn structure(&mut self, node: Node<'a>) {
        self.punctuation("struct");
        let list = only_child(node);
        let fields: Vec<Node> = parts(list).collect();
        let (open, close) = (list.start(), list.end() - 1);
        let has_comments = self.has_comment_before(close);
        if !has_comments && self.line_of(open) == self.line_of(close) {
            match fields[..] {
                [] => {
                    self.empty_braces(open, close);
                    return;
                }
                [single] if self.is_short_field(single) => {
                    self.one_line_structure(open, single, close);
                    return;
                }
                _ => {}
            }
        }
        self.space(Space::Blank);
        self.at(open);
        self.punctuation("{");
        self.space(Space::Indent);
        if has_comments || !fields.is_empty() {
            self.space(Space::Section);
        }
        self.fields(&fields);
        self.space(Space::Dedent);
        self.space(Space::Section);
        self.at(close);
        self.punctuation("}");
    }

    fn one_line_structure(&mut self, open: usize, field: Node<'a>, close: usize) {
        self.at(open);
        self.punctuation("{");
        self.space(Space::Blank);
        for (index, name) in names_of(field).into_iter().enumerate() {
            if index > 0 {
                self.punctuation(",");
                self.space(Space::Blank);
            }
            self.expression(name.into(), 1);
        }
        if field.field("name").is_some() {
            self.space(Space::Blank);
        }
        self.expression(field_type(field), 1);
        self.space(Space::Blank);
        self.at(close);
        self.punctuation("}");
    }

    fn fields(&mut self, fields: &[Node<'a>]) {
        let separator = if fields.len() == 1 {
            Space::Blank
        } else {
            Space::Column
        };
        let mut mark = None;
        for node in fields {
            if let Some(mark) = mark {
                let ends_columns = self.has_lines_since(mark, 0);
                self.break_to(self.line_of(node.start()), 1, None, ends_columns);
            }
            mark = Some(self.mark_line());
            let names = names_of(*node);
            let mut columns = 2;
            if !names.is_empty() {
                self.names(&names, false);
                self.space(separator);
                columns = 1;
            }
            self.expression(field_type(*node), 1);
            if let Some(tag) = node.field("tag") {
                if !names.is_empty() && separator == Space::Column {
                    self.space(separator);
                }
                self.space(separator);
                self.expression(tag.into(), 1);
                columns = 0;
            }
            if self.has_comment_beside(*node) {
                (0..columns).for_each(|_| self.space(separator));
            }
        }
    }

    /// Whether a field is short enough for a struct on one line.
    fn is_short_field(&self, node: Node<'a>) -> bool {
        let name = usize::from(node.field("name").is_some());
        node.field("tag").is_none()
            && !self.has_comment_beside(node)
            && name + self.size(field_type(node)) <= ONE_LINE_TYPE
    }

    fn empty_braces(&mut self, open: usize, close: usize) {
        self.at(open);
        self.punctuation("{");
        self.at(close);
        self.punctuation("}");
    }

    // code-gauge-allow functionNcss -- one flat sequence of tokens
    pub fn interface(&mut self, node: Node<'a>) {
        self.punctuation("interface");
        let members: Vec<Node> = parts(node).collect();
        let (open, close) = (token(node, "{"), node.end() - 1);
        let has_comments = self.has_comment_before(close);
        if !has_comments && self.line_of(open) == self.line_of(close) {
            match members[..] {
                [] => {
                    self.empty_braces(open, close);
                    return;
                }
                [single] if self.is_short_member(single) => {
                    self.at(open);
                    self.punctuation("{");
                    self.space(Space::Blank);
                    self.member(single);
                    self.space(Space::Blank);
                    self.at(close);
                    self.punctuation("}");
                    return;
                }
                _ => {}
            }
        }
        self.space(Space::Blank);
        self.at(open);
        self.punctuation("{");
        self.space(Space::Indent);
        if has_comments || !members.is_empty() {
            self.space(Space::Section);
        }
        let mut mark = None;
        for member in &members {
            if let Some(mark) = mark {
                let ends_columns = self.has_lines_since(mark, 0);
                self.break_to(self.line_of(member.start()), 1, None, ends_columns);
            }
            mark = Some(self.mark_line());
            self.member(*member);
        }
        self.space(Space::Dedent);
        self.space(Space::Section);
        self.at(close);
        self.punctuation("}");
    }

    fn member(&mut self, node: Node<'a>) {
        if node.kind() == "method_elem" {
            self.expression(field(node, "name").into(), 1);
            self.signature(node);
        } else {
            self.expression(node.into(), 1);
        }
    }

    fn is_short_member(&self, node: Node<'a>) -> bool {
        let size = if node.kind() == "method_elem" {
            // The size of the method as a type, which has `func` in place of the name.
            1 + "func".len()
                + self.measure(node.index() as u64, |printer| {
                    printer.at(node.start());
                    printer.signature(node);
                })
        } else {
            self.size(node.into())
        };
        !self.has_comment_beside(node) && size <= ONE_LINE_TYPE
    }
}

fn names_of(node: Node) -> Vec<Node> {
    node.children()
        .filter(|child| child.is_named() && child.field_name() == Some("name"))
        .collect()
}

fn field_type(node: Node) -> Expression {
    match node.first_child() {
        Some(child) if child.kind() == "*" => Expression::Embedded(node),
        _ => field(node, "type").into(),
    }
}

fn read_parameters(list: Node) -> Vec<Parameter> {
    list.code_children()
        .map(|node| Parameter {
            node,
            names: names_of(node),
            kind: match node.kind() {
                "variadic_parameter_declaration" => Expression::Variadic(node),
                _ => field(node, "type").into(),
            },
        })
        .collect()
}

/// Whether `P` and this type in `type T[P *A] B` could also be the length of an array.
fn could_be_length(kind: Expression) -> bool {
    let mut kind = kind;
    loop {
        match kind.form() {
            Form::Star(operand) => return !is_only_type(operand),
            Form::Binary(binary) if !is_only_type(binary.right) => kind = binary.left,
            Form::Parenthesized { content, .. } => return !is_only_type(content),
            _ => return false,
        }
    }
}

fn is_only_type(kind: Expression) -> bool {
    let mut parts = vec![kind];
    while let Some(part) = parts.pop() {
        match part.form() {
            Form::Array { .. }
            | Form::Struct(_)
            | Form::Function(_)
            | Form::Interface(_)
            | Form::Map { .. }
            | Form::Channel { .. }
            | Form::Unary("~", _) => return true,
            Form::Binary(binary) => parts.extend([binary.left, binary.right]),
            Form::Parenthesized { content, .. } => parts.push(content),
            _ => {}
        }
    }
    false
}

/// Whether each row keeps an empty column for the type. A run of rows with values keeps it if one
/// of them has a type.
fn has_type_columns(specs: &[Node]) -> Vec<bool> {
    let mut columns = vec![false; specs.len()];
    let mut start = 0;
    while start < specs.len() {
        if specs[start].field("value").is_none() {
            start += 1;
            continue;
        }
        let run = &specs[start..];
        let length = run
            .iter()
            .take_while(|spec| spec.field("value").is_some())
            .count();
        // The row that ends the run does not decide for it.
        let has_type = run[..length]
            .iter()
            .any(|spec| spec.field("type").is_some());
        columns[start..start + length].fill(has_type);
        start += length;
    }
    columns
}

/// Import paths have double quotes unless they are invalid.
fn import_path(text: &str) -> String {
    let content = &text[1..text.len() - 1];
    let is_valid = !content.is_empty()
        && !content.contains(|c: char| {
            c.is_whitespace() || c.is_control() || "!\"#$%&'()*,:;<=>?[\\]^{|}`\u{fffd}".contains(c)
        });
    if is_valid {
        format!("\"{content}\"")
    } else {
        text.to_owned()
    }
}
