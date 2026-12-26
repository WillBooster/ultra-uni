//! Expressions, and the choice of the function for each kind of node.

use super::{
    Layout,
    calls::{Brackets, inner, is_literal},
    chains::is_chain,
    lists::{Item, ItemList, ListFormat, Tactic, Trailing, tactic_within, write},
    shape::Shape,
    text::{fits, is_multi_line, last_line, width},
};
use crate::syntax::Node;

/// The widest `Name { a: b }` on one line, counted between the braces.
const STRUCT_WIDTH: usize = 18;

impl<'t> Layout<'t> {
    /// Names and literals. The outer `None` is for other nodes.
    pub fn leaf(&self, node: Node<'t>, shape: Shape) -> Option<Option<String>> {
        let text = match node.kind() {
            "string_literal" => return Some(Some(self.text(node).to_owned())),
            "raw_string_literal" => {
                let text = self.text(node);
                let fits = shape.is_lenient || fits(text, shape);
                return Some(fits.then(|| text.to_owned()));
            }
            "scoped_identifier" | "scoped_type_identifier"
                if !(node.index()..node.subtree_end()).any(|index| {
                    let node = self.tree.node(index);
                    node.is_extra() || matches!(node.kind(), "type_arguments" | "bracketed_type")
                }) =>
            {
                self.text(node).split_whitespace().collect()
            }
            "lifetime" | "label" | "metavariable" | "boolean_literal" | "negative_literal"
            | "never_type" => self.text(node).split_whitespace().collect::<String>(),
            _ if node.first_child().is_none() => self.text(node).to_owned(),
            _ => return None,
        };
        let fits = shape.is_lenient || width(&text) <= shape.width;
        Some(fits.then_some(text))
    }

    // code-gauge-allow functionNcss -- one dispatch table makes the precedence of expression forms explicit
    pub fn expression(&self, node: Node<'t>, shape: Shape, is_statement: bool) -> Option<String> {
        let kind = node.kind();
        if is_chain(node) {
            return self.chain(node, shape);
        }
        match kind {
            "call_expression" => self.call(node, shape),
            "closure_expression" => self.closure(node, shape),
            "if_expression" => self.if_expression(node, shape, is_statement),
            "for_expression" | "while_expression" | "loop_expression" => {
                self.loop_expression(node, shape)
            }
            "match_expression" => self.match_expression(node, shape),
            "block" => self.block_expression(node, "", shape, !is_statement),
            "unsafe_block" | "async_block" | "gen_block" | "try_block" | "const_block" => {
                self.keyword_block(node, shape)
            }
            "binary_expression" | "let_chain" => self.operands(node, shape),
            "macro_invocation" => Some(self.opaque_macro(node, shape)),
            "attributed_expression" => self.attributed(node, shape, is_statement),
            _ if node.children().any(Node::is_extra) && !has_list(kind) => None,
            "let_condition" => self.let_condition(node, shape),
            "assignment_expression" | "compound_assignment_expr" => self.assignment(node, shape),
            "type_cast_expression" => {
                let [value, ty] = [node.field("value")?, node.field("type")?];
                self.pair(value, ty, ["", " as ", ""], shape)
            }
            "array_expression" => match node.field("length") {
                Some(length) => self.repeated(node, length, shape),
                None => self.brackets(&Brackets::square(self.items(node)?), shape),
            },
            "tuple_expression" | "tuple_type" | "tuple_pattern" => self.tuple(node, shape),
            "struct_expression" => self.struct_expression(node, shape),
            "range_expression" | "range_pattern" => self.range(node, shape),
            "index_expression" => self.index(node, shape),
            "parenthesized_expression" => self.parenthesized(node, shape),
            "unit_expression" | "unit_type" => Some("()".to_owned()),
            "unary_expression"
            | "reference_expression"
            | "return_expression"
            | "break_expression"
            | "become_expression"
            | "yield_expression"
            | "continue_expression" => self.prefixed(node, shape),
            _ if kind.ends_with("_pattern") => self.pattern(node, shape),
            _ => self.type_or_path(node, shape),
        }
    }

    pub fn is_expression(&self, node: Node<'t>) -> bool {
        let kind = node.kind();
        kind.ends_with("_expression")
            || kind.ends_with("_block")
            || kind.ends_with("_expr")
            || is_literal(kind)
            || matches!(
                kind,
                "identifier"
                    | "self"
                    | "scoped_identifier"
                    | "generic_function"
                    | "block"
                    | "macro_invocation"
                    | "metavariable"
            )
    }

    /// Operators and keywords before an expression.
    fn prefixed(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut prefix = String::new();
        let mut value = None;
        for child in node.children() {
            let is_word =
                matches!(child.kind(), "label" | "mutable_specifier") || !child.is_named();
            if is_word {
                prefix.push_str(&self.leaf(child, shape.lenient(true))??);
                if !matches!(child.kind(), "&" | "-" | "*" | "!") {
                    prefix.push(' ');
                }
            } else {
                value = Some(child);
            }
        }
        let Some(value) = value else {
            return Some(prefix.trim_end().to_owned());
        };
        let text = self.node(value, shape.after(prefix.len())?)?;
        Some(prefix + &text)
    }

    fn attributed(&self, node: Node<'t>, shape: Shape, is_statement: bool) -> Option<String> {
        let value = node.field("value")?;
        let before: Vec<Node> = node
            .children()
            .take_while(|child| child.start() < value.start())
            .collect();
        if before.iter().any(|&node| super::attributes::is_skip(node)) {
            return Some(self.verbatim(&[node], shape.indentation()));
        }
        let mut result = self.attributes(&before, shape);
        result.push_str(&shape.line_break());
        // A block below its attribute is no value on one line.
        let is_statement = is_statement || value.kind() == "block";
        result.push_str(&self.node_as(value, shape, is_statement)?);
        Some(result)
    }

    fn let_condition(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        if node.first_child()?.kind() != "let" {
            return None;
        }
        let pattern = self.node(node.field("pattern")?, shape.after(4)?)?;
        self.after_operator(&format!("let {pattern} ="), node.field("value")?, shape)
    }

    fn repeated(&self, node: Node<'t>, length: Node<'t>, shape: Shape) -> Option<String> {
        let mut values = node.children().skip(1);
        let value = values.next()?;
        if value.kind() == "attribute_item" {
            return None;
        }
        self.pair(value, length, ["[", "; ", "]"], shape)
    }

    pub fn tuple(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let list = self.items(node)?;
        if let [item] = list.items.as_slice()
            && !list.has_comments()
        {
            let is_rest = item.node().kind() == "remaining_field_pattern";
            if is_rest {
                return Some("(..)".to_owned());
            }
            if !list.has_trailing_separator {
                let text = self.item(item, shape.after(1)?.narrower(1)?)?;
                return Some(format!("({text})"));
            }
            let text = self.item(item, shape.after(1)?.narrower(2)?)?;
            return Some(format!("({text},)"));
        }
        let mut brackets = Brackets::parentheses("", list);
        if node.kind() == "tuple_pattern" {
            brackets.limit = crate::formatter::LINE_WIDTH;
        }
        self.brackets(&brackets, shape)
    }

    fn struct_expression(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let name = self.node(node.field("name")?, shape.narrower(2)?)?;
        let list = self.items(node.field("body")?)?;
        if list.items.is_empty() && list.rest.is_empty() {
            return Some(format!("{name} {{}}"));
        }
        self.fields(&name, list, STRUCT_WIDTH, shape)
    }

    /// `name { a, b }` with the items on one line within `limit`, or each on a line of its own.
    pub fn fields(
        &self,
        name: &str,
        list: ItemList<'t>,
        limit: usize,
        shape: Shape,
    ) -> Option<String> {
        let nested = shape.whole_line().nested().narrower(1)?;
        let line = shape
            .lenient(false)
            .after(width(last_line(name)) + 3)
            .and_then(|line| line.narrower(2));
        let has_rest = list.items.last().is_some_and(|item| {
            matches!(
                item.node().kind(),
                "base_field_initializer" | "remaining_field_pattern"
            )
        });
        let trailing = if has_rest {
            Trailing::Never
        } else {
            Trailing::Vertical
        };
        if let Some(line) = line
            && list.rest.is_empty()
        {
            let limit = line.width.min(limit);
            let entries = self.entries(&list.items, line, |item| self.item(item, line));
            if tactic_within(&entries, ",", limit) == Tactic::Horizontal {
                let format = ListFormat::commas(Tactic::Horizontal, trailing, line);
                if let Some(content) = write(&entries, &format) {
                    return Some(format!("{name} {{ {content} }}"));
                }
            }
        }
        let entries = self.entries(&list.items, nested, |item| self.item(item, nested));
        // Only `..` may be too much for the line. As in rustfmt, the fields before it stay on one.
        let is_pattern = has_rest && name_of_rest(&list) == "remaining_field_pattern";
        let fields = &entries[..entries.len().saturating_sub(1)];
        let fits = line.is_some_and(|line| {
            tactic_within(fields, ",", line.width.min(limit)) == Tactic::Horizontal
        });
        let has_comments = list.has_comments();
        let tactic = if is_pattern && fits && !has_comments {
            Tactic::Horizontal
        } else {
            Tactic::Vertical
        };
        let format = ListFormat::commas(tactic, trailing, nested).keep_blanks();
        let mut content = write(&entries, &format)?;
        self.add_rest(&mut content, &list.rest, nested);
        Some(format!(
            "{name} {{{}{content}{}}}",
            nested.line_break(),
            shape.line_break()
        ))
    }

    fn range(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let children: Vec<Node> = node.code_children().collect();
        let operator = node
            .children()
            .find(|child| matches!(child.kind(), ".." | "..=" | "..."))?;
        let dots = operator.kind();
        match children[..] {
            [] => Some(dots.to_owned()),
            [only] if only.start() > operator.start() => Some(format!(
                "{dots}{}",
                self.node(only, shape.after(dots.len())?)?
            )),
            [only] => Some(format!(
                "{}{dots}",
                self.node(only, shape.narrower(dots.len())?)?
            )),
            [left, right] => {
                let needs_space = left.kind() == "float_literal" && self.text(left).ends_with('.');
                if needs_space {
                    return self.pair(left, right, ["", &format!(" {dots}"), ""], shape);
                }
                self.pair(left, right, ["", dots, ""], shape)
            }
            _ => None,
        }
    }

    fn index(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut children = node.code_children();
        let value = self.node(children.next()?, shape)?;
        let index = children.next()?;
        let used = width(last_line(&value)) + 1;
        let beside = shape
            .lenient(false)
            .after(used)
            .and_then(|line| line.narrower(1))
            .and_then(|line| self.node(index, line));
        if let Some(beside) = &beside
            && !is_multi_line(beside)
        {
            return Some(format!("{value}[{beside}]"));
        }
        let nested = shape.nested();
        let below = nested
            .lenient(false)
            .after(1)
            .and_then(|line| line.narrower(1))
            .and_then(|line| self.node(index, line));
        match (beside, below) {
            (beside, Some(below)) if beside.is_none() || !is_multi_line(&below) => {
                Some(format!("{value}{}[{below}]", nested.line_break()))
            }
            (Some(beside), _) => Some(format!("{value}[{beside}]")),
            _ if shape.is_lenient => {
                let text = self.node(index, shape.after(used)?)?;
                Some(format!("{value}[{text}]"))
            }
            _ => None,
        }
    }

    fn parenthesized(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut content = node.code_children().next()?;
        while content.kind() == "parenthesized_expression"
            && !content.children().any(Node::is_extra)
        {
            content = content.code_children().next()?;
        }
        if content.kind() == "attribute_item" {
            return None;
        }
        let text = self.node(content, shape.after(1)?.narrower(1)?)?;
        Some(format!("({text})"))
    }

    /// The parts of an item of a list: attributes, a visibility, and the item.
    pub fn item(&self, item: &Item<'t>, shape: Shape) -> Option<String> {
        let node = item.node();
        if node
            .parent()
            .is_some_and(|parent| parent.kind() == "token_tree")
        {
            return self.meta(&item.nodes, shape);
        }
        let split = item
            .nodes
            .iter()
            .position(|node| node.kind() != "attribute_item" && !node.is_extra())?;
        let (attributes, rest) = item.nodes.split_at(split);
        let start = rest[0].start();
        let text = match *rest {
            [node] => self.list_item(node, shape)?,
            [visibility, ty] if visibility.kind() == "visibility_modifier" => {
                let visibility = self.visibility(visibility);
                let ty = self.node(ty, shape.after(visibility.len() + 1)?)?;
                format!("{visibility} {ty}")
            }
            [ty, bounds] if bounds.kind() == "trait_bounds" => {
                let ty = self.node(ty, shape.narrower(1)?)?;
                self.bounds(&ty, bounds, shape)?
            }
            _ => return None,
        };
        if node.kind() == "field_declaration" && !attributes.is_empty() {
            // As in rustfmt, except that where the author put them makes no difference.
            return Some(self.attributes(attributes, shape) + &shape.line_break() + &text);
        }
        Some(self.with_attributes(attributes, start, text, shape))
    }

    fn list_item(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        match node.kind() {
            "field_initializer" | "shorthand_field_initializer" | "base_field_initializer" => {
                self.field_initializer(node, shape)
            }
            "field_declaration" => self.field_declaration(node, shape),
            "parameter" | "self_parameter" | "variadic_parameter" => self.parameter(node, shape),
            _ => self.node(node, shape),
        }
    }

    fn field_initializer(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let attributes: Vec<Node> = node
            .children()
            .take_while(|child| child.is_extra() || child.kind() == "attribute_item")
            .collect();
        let mut rest = node.children().skip(attributes.len());
        let first = rest.next()?;
        if attributes.first().is_some_and(|node| node.is_extra()) || rest.any(Node::is_extra) {
            return None;
        }
        let text = match (node.kind(), node.field("field")) {
            ("base_field_initializer", _) => {
                let value = self.node(inner(node)?, shape.after(2)?)?;
                format!("..{value}")
            }
            (_, Some(name)) => {
                let name = format!("{}:", self.text(name));
                let value = node.field("value")?;
                let beside = shape
                    .lenient(false)
                    .after(width(&name) + 1)
                    .and_then(|shape| self.node(value, shape));
                match beside {
                    Some(beside) => format!("{name} {beside}"),
                    None => self.after_operator(&name, value, shape)?,
                }
            }
            _ => self.text(first).to_owned(),
        };
        if attributes.is_empty() {
            return Some(text);
        }
        let attributes = self.attributes(&attributes, shape);
        Some(attributes + &shape.line_break() + &text)
    }

    pub fn call_arguments(&self, call: Node<'t>, callee: &str, shape: Shape) -> Option<String> {
        let arguments = call.field("arguments")?;
        let list = self.items(arguments)?;
        self.brackets(&Brackets::parentheses(callee, list), shape)
    }

    fn call(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        if node.children().any(Node::is_extra) {
            return None;
        }
        let function = node.field("function")?;
        let callee = match self.leaf(function, shape.lenient(true)) {
            Some(callee) => callee?,
            None => self.node(function, shape.narrower(2)?)?,
        };
        let text = self.call_arguments(node, &callee, shape)?;
        // The code around a call with several lines sees whether its first line fits.
        let fits = shape.is_lenient || is_multi_line(&text) || width(&text) <= shape.width;
        fits.then_some(text)
    }
}

fn name_of_rest<'t>(list: &ItemList<'t>) -> &'t str {
    list.items.last().map_or("", |item| item.node().kind())
}

/// Whether comments among the children of the node are part of a list.
fn has_list(kind: &str) -> bool {
    matches!(
        kind,
        "or_pattern"
            | "array_expression"
            | "tuple_expression"
            | "tuple_type"
            | "tuple_pattern"
            | "slice_pattern"
            | "tuple_struct_pattern"
            | "struct_pattern"
            | "type_arguments"
    )
}
