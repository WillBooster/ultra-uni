//! Items.

mod functions;
mod imports;

use super::{
    Layout,
    blocks::ends_with_semicolon,
    calls::Brackets,
    lists::{ItemList, ListFormat, Tactic, Trailing, write},
    shape::Shape,
    text::{is_multi_line, last_line, width},
};
use crate::{formatter::LINE_WIDTH, syntax::Node};

/// The widest `Name { a: b }` of a variant on one line, counted between the braces.
const VARIANT_WIDTH: usize = 35;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WhereComma {
    Always,
    Never,
}

impl<'t> Layout<'t> {
    // code-gauge-allow functionNcss -- keep the item kinds together so each is dispatched once
    pub fn declaration(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        if node.kind() == "attributed_declaration" {
            return self.attributed_declaration(node, shape);
        }
        let has_comment = node
            .children()
            .any(|child| child.is_extra() && !follows_where_clause(child));
        if has_comment || self.has_skip(node) {
            return None;
        }
        match node.kind() {
            "inner_attribute_item" => Some(self.attribute(node, shape)),
            "use_declaration" => self.use_declaration(node, shape),
            "let_declaration" => self.let_declaration(node, shape),
            "function_item" | "function_signature_item" => self.function(node, shape),
            "struct_item" | "union_item" => self.structure(node, shape),
            "enum_item" => self.enumeration(node, shape),
            "impl_item" => self.implementation(node, shape),
            "trait_item" => self.trait_item(node, shape),
            "mod_item" | "foreign_mod_item" => self.module(node, shape),
            "const_item" | "static_item" => self.constant(node, shape),
            "type_item" | "associated_type" => self.type_alias(node, shape),
            "extern_crate_declaration" => {
                let words: Vec<String> = self.words(node, node.end());
                Some(words.join(" ").replace(" ;", ";"))
            }
            "macro_invocation" => {
                let semicolon = if ends_with_semicolon(node) { ";" } else { "" };
                Some(self.opaque_macro(node, shape) + semicolon)
            }
            _ => None,
        }
    }

    fn attributed_declaration(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let item = node.field("declaration")?;
        if self.has_skip(node) {
            return Some(self.statement_as_written(node, shape));
        }
        let before: Vec<Node> = node
            .children()
            .take_while(|child| child.start() < item.start())
            .collect();
        let mut result = self.attributes(&before, shape)?;
        let last = before.last()?;
        if last.is_extra() && self.has_blank_between(self.end(*last), item.start()) {
            result.push('\n');
        }
        result.push_str(&shape.line_break());
        let item = self.unit(&[item], shape, |shape| self.declaration(item, shape))?;
        Some(result + &item)
    }

    fn named_item(&self, node: Node<'t>, shape: Shape, overhead: usize) -> Option<String> {
        let mut result = self.head(node)?;
        let line = shape.after(result.len())?.narrower(overhead)?;
        result.push_str(&self.name(node, line)?);
        Some(result)
    }

    /// The words of `node` before `end`.
    fn words(&self, node: Node<'t>, end: usize) -> Vec<String> {
        node.children()
            .take_while(|child| child.start() < end)
            .map(|child| match child.kind() {
                "visibility_modifier" => self.visibility(child),
                "function_modifiers" => self.modifiers(child),
                "extern_modifier" => self.abi(child),
                _ => self.text(child).to_owned(),
            })
            .collect()
    }

    /// The words of `node` before its name, with a space after them.
    fn head(&self, node: Node<'t>) -> Option<String> {
        let words = self.words(node, node.field("name")?.start());
        Some(words.join(" ") + " ")
    }

    /// The name with its type parameters.
    fn name(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let name = self.text(node.field("name")?);
        match node.field("type_parameters") {
            Some(parameters) => {
                self.brackets(&Brackets::angle(name, self.items(parameters)?), shape)
            }
            None => Some(name.to_owned()),
        }
    }

    /// The predicates of `where`, if there are any. The outer `None` is for comments that have no
    /// place.
    fn predicates(&self, node: Node<'t>) -> Option<Option<ItemList<'t>>> {
        let mut clauses = node
            .children()
            .filter(|child| child.kind() == "where_clause");
        let Some(clause) = clauses.next() else {
            return Some(None);
        };
        if clauses.next().is_some() {
            return None;
        }
        let comments = node
            .children()
            .filter(|child| child.is_extra() && follows_where_clause(*child));
        let children: Vec<Node> = clause.children().skip(1).chain(comments).collect();
        let list = self.items_of(&children)?;
        if !list.rest.is_empty() {
            return None;
        }
        Some((!list.items.is_empty()).then_some(list))
    }

    fn where_clause(
        &self,
        predicates: &ItemList<'t>,
        comma: WhereComma,
        shape: Shape,
    ) -> Option<String> {
        let nested = shape.whole_line().nested().narrower(1)?;
        let entries = self.entries(&predicates.items, nested, |item| {
            self.predicate(item.node(), nested)
        });
        let trailing = match comma {
            WhereComma::Always => Trailing::Always,
            WhereComma::Never => Trailing::Never,
        };
        let format = ListFormat::commas(Tactic::Vertical, trailing, nested);
        Some(format!(
            "where{}{}",
            nested.line_break(),
            write(&entries, &format)?
        ))
    }

    fn predicate(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        if node.children().any(Node::is_extra) {
            return None;
        }
        let left = self.node(node.field("left")?, shape.narrower(1)?)?;
        self.bounds(&left, node.field("bounds")?, shape)
    }

    fn structure(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut result = self.named_item(node, shape, 2)?;
        let predicates = self.predicates(node)?;
        let body = node.field("body");
        if let Some(body) = body.filter(|body| body.kind() == "ordered_field_declaration_list") {
            let brackets = Brackets::parentheses(&result, self.items(body)?);
            result = self.brackets(&brackets, shape.narrower(1)?)?;
            if let Some(predicates) = predicates {
                result.push_str(&shape.line_break());
                result.push_str(&self.where_clause(&predicates, WhereComma::Never, shape)?);
            }
            return Some(result + ";");
        }
        let has_where = predicates.is_some();
        if let Some(predicates) = predicates {
            let comma = match body {
                Some(_) => WhereComma::Always,
                None => WhereComma::Never,
            };
            result.push_str(&shape.line_break());
            result.push_str(&self.where_clause(&predicates, comma, shape)?);
        }
        let Some(body) = body else {
            return Some(result + ";");
        };
        let brace = if has_where {
            shape.line_break()
        } else {
            " ".to_owned()
        };
        Some(result + &brace + &self.field_list(body, shape)?)
    }

    /// `{` and a line for each field.
    fn field_list(&self, body: Node<'t>, shape: Shape) -> Option<String> {
        let list = self.items(body)?;
        if list.items.is_empty() && list.rest.is_empty() {
            return Some("{}".to_owned());
        }
        let nested = shape.whole_line().nested().narrower(1)?;
        let entries = self.entries(&list.items, nested, |item| {
            self.unit(&item.nodes, nested, |shape| self.item(item, shape))
        });
        let format = ListFormat::commas(Tactic::Vertical, Trailing::Always, nested).keep_blanks();
        let mut content = write(&entries, &format)?;
        self.add_rest(&mut content, &list.rest, nested);
        Some(format!(
            "{{{}{content}{}}}",
            nested.line_break(),
            shape.whole_line().line_break()
        ))
    }

    pub fn field_declaration(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        if node.children().any(Node::is_extra) {
            return None;
        }
        let name = node.field("name")?;
        let mut before = self.words(node, name.start()).join(" ");
        if !before.is_empty() {
            before.push(' ');
        }
        before.push_str(self.text(name));
        before.push(':');
        self.after_operator(&before, node.field("type")?, shape)
    }

    fn enumeration(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut result = self.named_item(node, shape, 2)?;
        let brace = match self.predicates(node)? {
            Some(predicates) => {
                result.push_str(&shape.line_break());
                result.push_str(&self.where_clause(&predicates, WhereComma::Always, shape)?);
                shape.line_break()
            }
            None => " ".to_owned(),
        };
        let list = self.items(node.field("body")?)?;
        if list.items.is_empty() && list.rest.is_empty() {
            return Some(result + &brace + "{}");
        }
        let nested = shape.whole_line().nested().narrower(1)?;
        let format_variants = |limit: usize| {
            self.entries(&list.items, nested, |item| {
                self.unit(&item.nodes, nested, |shape| {
                    let (variant, attributes) = item.nodes.split_last()?;
                    let text = self.variant(*variant, limit, shape)?;
                    if attributes.is_empty() {
                        return Some(text);
                    }
                    let attributes = self.attributes(attributes, shape)?;
                    Some(attributes + &shape.line_break() + &text)
                })
            })
        };
        let mut entries = format_variants(VARIANT_WIDTH);
        let is_long = |entry: &super::lists::Entry| is_multi_line(entry.text());
        if entries.iter().any(is_long) && !entries.iter().all(is_long) {
            entries = format_variants(0);
        }
        let format = ListFormat::commas(Tactic::Vertical, Trailing::Always, nested).keep_blanks();
        let mut content = write(&entries, &format)?;
        self.add_rest(&mut content, &list.rest, nested);
        Some(format!(
            "{result}{brace}{{{}{content}{}}}",
            nested.line_break(),
            shape.line_break()
        ))
    }

    fn variant(&self, node: Node<'t>, limit: usize, shape: Shape) -> Option<String> {
        if node.children().any(Node::is_extra) {
            return None;
        }
        let name = node.field("name")?;
        let mut result = self.words(node, name.start()).join(" ");
        if !result.is_empty() {
            result.push(' ');
        }
        result.push_str(self.text(name));
        if let Some(body) = node.field("body") {
            let list = self.items(body)?;
            let is_empty = list.items.is_empty() && list.rest.is_empty();
            result = if body.kind() == "ordered_field_declaration_list" {
                self.brackets(&Brackets::parentheses(&result, list), shape)?
            } else if is_empty {
                result + " {}"
            } else {
                self.fields(&result, list, limit, shape)?
            };
        }
        match node.field("value") {
            Some(value) => self.after_operator(&(result + " ="), value, shape),
            None => Some(result),
        }
    }

    fn implementation(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let ty = node.field("type")?;
        let (mut result, has_trait) = self.implementation_head(node, ty.start(), shape)?;
        let predicates = self.predicates(node)?;
        let ending = if predicates.is_none() { 2 } else { 0 };
        let infix = if has_trait { " for " } else { "" };
        result = self.implemented_type(result, infix, ty, ending, shape)?;
        let body = node.field("body")?;
        let is_empty = self.is_empty_block(body);
        if let Some(predicates) = predicates {
            if is_empty && let Some(clause) = self.single_predicate(&result, &predicates, shape) {
                return Some(format!("{result} where {clause} {{}}"));
            }
            result.push_str(&shape.line_break());
            result.push_str(&self.where_clause(&predicates, WhereComma::Always, shape)?);
        }
        let brace = if is_multi_line(&result) {
            shape.line_break()
        } else {
            " ".to_owned()
        };
        if is_empty && is_multi_line(&result) {
            return Some(format!("{result}{brace}{{{}}}", shape.line_break()));
        }
        Some(result + &brace + &self.item_block(body, shape)?)
    }

    fn implementation_head(
        &self,
        node: Node<'t>,
        end: usize,
        shape: Shape,
    ) -> Option<(String, bool)> {
        let mut result = String::new();
        let mut has_trait = false;
        for child in node.children() {
            if child.start() >= end {
                break;
            }
            match child.kind() {
                "impl" => {
                    result.push_str("impl");
                    if let Some(parameters) = node.field("type_parameters") {
                        let list = self.items(parameters)?;
                        let line = shape.lenient(false).after(result.len());
                        let line = line.or_else(|| shape.after(result.len()))?;
                        result = self.brackets(&Brackets::angle(&result, list), line)?;
                    }
                    result.push(' ');
                }
                "type_parameters" => {}
                "for" => has_trait = true,
                "!" | "~" => result.push_str(child.kind()),
                _ if child.field_name() == Some("trait") => {
                    let used = width(last_line(&result));
                    let line = shape.after(used)?.narrower(" for".len())?;
                    result.push_str(&self.node(child, line)?);
                }
                _ => {
                    result.push_str(self.text(child));
                    result.push(' ');
                }
            }
        }
        Some((result, has_trait))
    }

    fn single_predicate(
        &self,
        head: &str,
        predicates: &ItemList<'t>,
        shape: Shape,
    ) -> Option<String> {
        let [only] = predicates.items.as_slice() else {
            return None;
        };
        if only.has_comments() || is_multi_line(head) {
            return None;
        }
        let line = shape
            .lenient(false)
            .after(width(head) + " where ".len())?
            .narrower(3)?;
        self.predicate(only.node(), line)
            .filter(|text| !is_multi_line(text))
    }

    /// Adds `for Type`, on the next line if it does not fit.
    fn implemented_type(
        &self,
        before: String,
        infix: &str,
        ty: Node<'t>,
        ending: usize,
        shape: Shape,
    ) -> Option<String> {
        let line = after_header(shape, &before, infix.len(), ending);
        if let Some(text) = line.and_then(|line| self.node(ty, line))
            && !is_multi_line(&before)
            && !is_multi_line(&text)
        {
            return Some(format!("{before}{infix}{text}"));
        }
        let nested = shape.nested();
        let infix = infix.trim_start();
        let text = self.node(ty, nested.after(infix.len())?)?;
        let before = before.trim_end();
        Some(format!("{before}{}{infix}{text}", nested.line_break()))
    }

    /// `{` and the items of an `impl`, a trait, or a module.
    fn item_block(&self, body: Node<'t>, shape: Shape) -> Option<String> {
        let mut children: Vec<Node> = body.children().collect();
        children.pop();
        let nested = shape.whole_line().nested();
        let text = self.lines(&children[1..], nested, true)?;
        if text.is_empty() {
            return Some("{}".to_owned());
        }
        Some(format!(
            "{{{}{text}{}}}",
            nested.line_break(),
            shape.whole_line().line_break()
        ))
    }

    fn trait_item(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut result = self.named_item(node, shape, 2)?;
        if let Some(bounds) = node.field("bounds") {
            let list: Vec<Node> = bounds.code_children().collect();
            if bounds.children().any(Node::is_extra) {
                return None;
            }
            if !list.is_empty() {
                result = self.supertraits(node, &result, &list, shape)?;
            }
        }
        let body = node.field("body")?;
        let is_empty = self.is_empty_block(body);
        let mut is_below = is_multi_line(&result);
        if let Some(predicates) = self.predicates(node)? {
            result.push_str(&shape.line_break());
            result.push_str(&self.where_clause(&predicates, WhereComma::Always, shape)?);
            is_below = true;
        }
        let used = width(last_line(&result)) + 2;
        is_below |= used + shape.indentation() > LINE_WIDTH;
        if !is_below {
            return Some(format!("{result} {}", self.item_block(body, shape)?));
        }
        let line_break = shape.line_break();
        if is_empty {
            return Some(format!("{result}{line_break}{{{line_break}}}"));
        }
        Some(result + &line_break + &self.item_block(body, shape)?)
    }

    /// `Name: A + B`, or the bounds on the next line. rustfmt counts the words before the name twice.
    fn supertraits(
        &self,
        node: Node<'t>,
        before: &str,
        bounds: &[Node<'t>],
        shape: Shape,
    ) -> Option<String> {
        let line = after_header(shape, before, 2, self.head(node)?.len());
        let one_line = line.and_then(|line| self.bound_list(bounds, line));
        if let Some(text) = one_line.filter(|text| !is_multi_line(text)) {
            return Some(format!("{before}: {text}"));
        }
        let nested = shape.nested();
        let text = self.bound_list(bounds, nested)?;
        Some(format!("{before}:{}{text}", nested.line_break()))
    }

    fn module(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let body = node.field("body");
        let end = body.map_or(node.end(), Node::start);
        let words = self.words(node, end).join(" ");
        match body {
            Some(body) => Some(format!("{words} {}", self.item_block(body, shape)?)),
            None => Some(words.replace(" ;", ";")),
        }
    }

    fn constant(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let head = self.head(node)?;
        let shape = shape.narrower(1)?;
        let before = format!("{head}{}:", self.text(node.field("name")?));
        let line = shape.narrower(if node.field("value").is_some() { 2 } else { 0 })?;
        let ty = node.field("type")?;
        let used = width(&before) + 1;
        let mut result = match self.node(ty, line.after(used)?) {
            Some(ty) => format!("{before} {ty}"),
            None => self.after_operator(&before, ty, line)?,
        };
        if let Some(value) = node.field("value") {
            result = self.after_operator(&(result + " ="), value, shape)?;
        }
        Some(result + ";")
    }

    fn type_alias(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut result = self.named_item(node, shape, 2)?;
        self.alias_bounds(&mut result, node, shape)?;
        let predicates = self.predicates(node)?;
        let Some(ty) = node.field("type") else {
            if let Some(predicates) = predicates {
                result.push_str(&shape.line_break());
                result.push_str(&self.where_clause(&predicates, WhereComma::Never, shape)?);
            }
            return Some(result + ";");
        };
        let equals = node.children().find(|child| child.kind() == "=")?;
        let is_where_first = node
            .children()
            .any(|child| child.kind() == "where_clause" && child.start() < equals.start());
        match predicates {
            Some(predicates) if is_where_first => {
                result.push_str(&shape.line_break());
                result.push_str(&self.where_clause(&predicates, WhereComma::Always, shape)?);
                result.push_str(&shape.line_break());
                result.push('=');
                result = self.after_operator(&result, ty, shape.narrower(1)?)?;
            }
            Some(predicates) => {
                let nested = shape.nested();
                let text = self.node(ty, nested.after(2)?.narrower(1)?)?;
                result.push_str(&format!("{}= {text}", nested.line_break()));
                result.push_str(&shape.line_break());
                result.push_str(&self.where_clause(&predicates, WhereComma::Never, shape)?);
            }
            None => {
                result = self.after_operator(&(result + " ="), ty, shape.narrower(1)?)?;
            }
        }
        Some(result + ";")
    }

    fn alias_bounds(&self, result: &mut String, node: Node<'t>, shape: Shape) -> Option<()> {
        if let Some(bounds) = node.field("bounds") {
            let bounds_list: Vec<Node> = bounds.code_children().collect();
            if bounds.children().any(Node::is_extra) || bounds_list.is_empty() {
                return None;
            }
            let line = shape.after(width(last_line(result)) + 2)?;
            result.push_str(&format!(": {}", self.bound_list(&bounds_list, line)?));
        }
        Some(())
    }
}

fn follows_where_clause(comment: Node) -> bool {
    std::iter::successors(comment.previous_sibling(), |node| node.previous_sibling())
        .find(|node| !node.is_extra())
        .is_some_and(|node| node.kind() == "where_clause")
}

fn after_header(shape: Shape, header: &str, separator: usize, ending: usize) -> Option<Shape> {
    shape
        .lenient(false)
        .after(width(last_line(header)) + separator)?
        .narrower(ending)
}
