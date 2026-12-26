//! Types, paths, and bounds.

use super::{
    Layout,
    calls::Brackets,
    lists::{ListFormat, Tactic, Trailing, write},
    shape::Shape,
    text::{is_extendable, is_multi_line, last_line, width},
};
use crate::syntax::Node;

impl<'t> Layout<'t> {
    // code-gauge-allow functionNcss -- a single match keeps overlapping type and path kinds visible together
    pub fn type_or_path(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        match node.kind() {
            "generic_type"
            | "generic_type_with_turbofish"
            | "generic_function"
            | "generic_pattern" => self.generic(node, shape),
            "scoped_identifier" | "scoped_type_identifier" => self.scoped(node, shape),
            "bracketed_type" => {
                let inner = node.code_children().next()?;
                let inner = self.node(inner, shape.after(1)?.narrower(1)?)?;
                Some(format!("<{inner}>"))
            }
            "qualified_type" => {
                let ty = self.node(node.field("type")?, shape)?;
                let alias = self.node(node.field("alias")?, shape.after(width(&ty) + 4)?)?;
                Some(format!("{ty} as {alias}"))
            }
            "reference_type" | "pointer_type" | "removed_trait_bound" | "modified_trait_bound" => {
                self.prefixed_type(node, shape)
            }
            "array_type" => {
                let element = node.field("element")?;
                match node.field("length") {
                    Some(length) => self.pair(element, length, ["[", "; ", "]"], shape),
                    None => {
                        let element = self.node(element, shape.after(1)?.narrower(1)?)?;
                        Some(format!("[{element}]"))
                    }
                }
            }
            "function_type" => self.function_type(node, shape),
            "bounded_type" | "dynamic_type" | "abstract_type" => self.bounded_type(node, shape),
            "higher_ranked_trait_bound" => {
                let parameters = self.node(node.field("type_parameters")?, shape.after(3)?)?;
                let used = 3 + width(&parameters) + 1;
                let ty = self.node(node.field("type")?, shape.after(used)?)?;
                Some(format!("for{parameters} {ty}"))
            }
            "for_lifetimes" => {
                let children: Vec<Node> = node.children().collect();
                let list = self.items_of(&children[2..children.len() - 1])?;
                self.brackets(&Brackets::angle("for", list), shape)
            }
            "type_parameters" | "type_arguments" => {
                self.brackets(&Brackets::angle("", self.items(node)?), shape)
            }
            "use_bounds" => {
                let children: Vec<Node> = node.children().collect();
                let list = self.items_of(&children[2..children.len() - 1])?;
                self.brackets(&Brackets::angle("use", list), shape)
            }
            "type_binding" => {
                let mut name = self.node(node.field("name")?, shape.narrower(2)?)?;
                if let Some(arguments) = node.field("type_arguments") {
                    name.push_str(&self.node(arguments, shape.after(width(&name))?)?);
                }
                let used = width(last_line(&name)) + 3;
                let ty = self.node(node.field("type")?, shape.after(used)?)?;
                Some(format!("{name} = {ty}"))
            }
            "type_parameter" | "lifetime_parameter" | "const_parameter" => {
                self.type_parameter(node, shape)
            }
            _ => None,
        }
    }

    fn generic(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let name = node.children().next()?;
        let arguments = node.field("type_arguments")?;
        let mut name = self.node(name, shape.narrower(2)?)?;
        if node.children().any(|child| child.kind() == "::") {
            name.push_str("::");
        }
        let text = self.brackets(&Brackets::angle(&name, self.items(arguments)?), shape)?;
        // The arguments of a call break before those of its name.
        let can_break = shape.is_lenient || node.kind() != "generic_function";
        (can_break || !is_multi_line(&text)).then_some(text)
    }

    fn scoped(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let name = self.text(node.field("name")?);
        let Some(path) = node.field("path") else {
            return Some(format!("::{name}"));
        };
        let path = self.node(path, shape.narrower(2)?)?;
        if !shape.is_lenient && node.kind() == "scoped_identifier" && is_multi_line(&path) {
            return None;
        }
        self.checked(format!("{path}::{name}"), shape)
    }

    /// `&'a mut T`, `*const T`, or `?T`.
    fn prefixed_type(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let children: Vec<Node> = node.children().collect();
        let (ty, before) = children.split_last()?;
        let mut prefix = String::new();
        for &child in before {
            let word: String = self.text(child).split_whitespace().collect();
            prefix.push_str(&word);
            if !matches!(child.kind(), "&" | "&&" | "*" | "?" | "~" | "[") {
                prefix.push(' ');
            }
        }
        let prefix = prefix.replace("const ]", "const]");
        let ty = self.node(*ty, shape.after(prefix.len())?)?;
        Some(prefix + &ty)
    }

    fn function_type(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let parameters = node.field("parameters")?;
        let prefix = self.function_type_prefix(node, parameters.start(), shape)?;
        let list = self.items(parameters)?;
        let used = width(last_line(&prefix));
        let output = match node.field("return_type") {
            Some(output) => {
                let line = shape
                    .after(used + 2 + 4)
                    .or_else(|| shape.nested().after(4))?;
                format!(" -> {}", self.node(output, line)?)
            }
            None => String::new(),
        };
        if list.items.is_empty() && list.rest.is_empty() {
            return self.checked(format!("{prefix}(){output}"), shape);
        }
        let nested = shape.nested().narrower(1)?;
        let line = shape
            .lenient(false)
            .after(used + 1)
            .and_then(|line| line.narrower(1 + width(output.lines().next().unwrap_or_default())));
        if let Some(content) = line.and_then(|line| self.inline_parameters(&list, line)) {
            return Some(format!("{prefix}({content}){output}"));
        }
        let entries = self.entries(&list.items, nested, |item| self.item(item, nested));
        let format = ListFormat::commas(Tactic::Vertical, Trailing::Vertical, nested);
        let mut content = write(&entries, &format)?;
        self.add_rest(&mut content, &list.rest, nested);
        let output = match node.field("return_type") {
            Some(ty) => format!(" -> {}", self.node(ty, shape.whole_line().after(5)?)?),
            None => String::new(),
        };
        Some(format!(
            "{prefix}({}{content}{}){output}",
            nested.line_break(),
            shape.line_break()
        ))
    }

    fn function_type_prefix(&self, node: Node<'t>, end: usize, shape: Shape) -> Option<String> {
        let mut prefix = String::new();
        for child in node.children() {
            if child.start() >= end {
                break;
            }
            if child.kind() == "for_lifetimes" {
                prefix.push_str(&self.node(child, shape)?);
                prefix.push(' ');
            } else if child.kind() == "function_modifiers" {
                prefix.push_str(&self.modifiers(child));
                prefix.push(' ');
            } else {
                prefix.push_str(&self.node(child, shape)?);
            }
        }
        Some(prefix)
    }

    /// `impl A + B`, whose first bound has the keyword.
    fn bounded_type(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut bounds = Vec::new();
        let mut keyword = String::new();
        let mut has_plus = false;
        self.read_bounds(node, &mut keyword, &mut bounds, &mut has_plus)?;
        let first = shape.after(keyword.len())?;
        let one_line = self.join_bounds(&bounds, first.lenient(false), " + ");
        if let Some(text) = one_line.filter(|text| bounds.len() < 2 || !is_multi_line(text)) {
            return self.checked(format!("{keyword}{text}"), shape);
        }
        let separator = format!("{}+ ", shape.nested().line_break());
        let text = self.join_bounds(&bounds, first, &separator)?;
        Some(format!("{keyword}{text}"))
    }

    fn read_bounds(
        &self,
        node: Node<'t>,
        keyword: &mut String,
        bounds: &mut Vec<Node<'t>>,
        has_plus: &mut bool,
    ) -> Option<()> {
        for child in node.children() {
            if child.is_extra() {
                return None;
            }
            match child.kind() {
                "+" => *has_plus = true,
                "dyn" | "impl" if bounds.is_empty() && keyword.is_empty() => {
                    keyword.push_str(child.kind());
                    keyword.push(' ');
                }
                "dyn" | "impl" => return None,
                "for" => keyword.push_str("for"),
                "type_parameters" if keyword.ends_with("for") => {
                    keyword.push_str(&self.node(child, Shape::indented(0))?);
                    keyword.push(' ');
                }
                "bounded_type" => self.read_bounds(child, keyword, bounds, has_plus)?,
                "dynamic_type" | "abstract_type" if bounds.is_empty() && keyword.is_empty() => {
                    self.read_bounds(child, keyword, bounds, has_plus)?;
                }
                _ => bounds.push(child),
            }
        }
        // A bound may not end with a plus sign in the output, which has the grammar drop it.
        let ends_with_plus = node.children().last()?.kind() == "+";
        (!ends_with_plus).then_some(())
    }

    fn join_bounds(&self, bounds: &[Node<'t>], shape: Shape, separator: &str) -> Option<String> {
        let mut result = String::new();
        let is_multi = separator.contains('\n');
        for (index, &bound) in bounds.iter().enumerate() {
            if index > 0 {
                let continues = is_multi && is_multi_line(&result) && is_extendable(&result);
                result.push_str(if continues { " + " } else { separator });
            }
            let line = if !is_multi {
                shape.after(width(last_line(&result)))?
            } else if bounds.len() > 1 && !result.ends_with(" + ") {
                shape.nested().after(2)?
            } else {
                shape
            };
            result.push_str(&self.node(bound, line)?);
        }
        if is_multi {
            Some(result)
        } else {
            self.checked(result, shape)
        }
    }

    /// `before: A + B`.
    pub fn bounds(&self, before: &str, bounds: Node<'t>, shape: Shape) -> Option<String> {
        if bounds.children().any(Node::is_extra) {
            return None;
        }
        let list: Vec<Node> = bounds.code_children().collect();
        if list.is_empty() {
            return Some(format!("{before}:"));
        }
        self.right_side(&format!("{before}:"), shape, |shape| {
            self.bound_list(&list, shape)
        })
    }

    /// `A + B` on one line, or with a line for each.
    pub fn bound_list(&self, bounds: &[Node<'t>], shape: Shape) -> Option<String> {
        let one_line = self.join_bounds(bounds, shape.lenient(false), " + ");
        if let Some(text) = one_line.filter(|text| bounds.len() < 2 || !is_multi_line(text)) {
            return Some(text);
        }
        let separator = format!("{}+ ", shape.nested().line_break());
        self.join_bounds(bounds, shape, &separator)
    }

    fn type_parameter(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let mut result = String::new();
        if node.kind() == "const_parameter" {
            result.push_str("const ");
        }
        result.push_str(&self.node(node.field("name")?, shape)?);
        if let Some(bounds) = node.field("bounds") {
            result = self.bounds(&result, bounds, shape)?;
        }
        if let Some(ty) = node.field("type") {
            let ty = self.node(ty, shape.after(width(&result) + 2)?)?;
            result.push_str(&format!(": {ty}"));
        }
        let default = node.field("default_type").or_else(|| node.field("value"));
        if let Some(default) = default {
            let line = shape.after(width(last_line(&result)) + 3)?;
            result.push_str(&format!(" = {}", self.node(default, line)?));
        }
        self.checked(result, shape)
    }

    pub fn modifiers(&self, node: Node<'t>) -> String {
        let words: Vec<String> = node
            .children()
            .map(|child| match child.kind() {
                "extern_modifier" => self.abi(child),
                _ => self.text(child).to_owned(),
            })
            .collect();
        if words.is_empty() {
            return self.text(node).to_owned();
        }
        words.join(" ")
    }

    /// `extern "C"`, which is also what `extern` alone means.
    pub fn abi(&self, node: Node<'t>) -> String {
        let name = node.code_children().next();
        format!("extern {}", name.map_or("\"C\"", |name| self.text(name)))
    }

    pub fn visibility(&self, node: Node<'t>) -> String {
        let text: String = self.text(node).split_whitespace().collect();
        text.replacen(
            "(in",
            "(in ",
            usize::from(node.children().any(|child| child.kind() == "in")),
        )
    }
}
