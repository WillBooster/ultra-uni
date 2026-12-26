use super::WhereComma;
use crate::{
    formatter::{
        LINE_WIDTH,
        rust::{
            Layout,
            lists::{ItemList, ListFormat, Tactic, Trailing, tactic_within, write},
            shape::Shape,
            text::{first_line, is_multi_line, last_line, width},
        },
    },
    syntax::Node,
};

impl<'t> Layout<'t> {
    pub(super) fn function(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let body = node.field("body");
        let overhead = if body.is_some() { 4 } else { 2 };
        let mut result = self.named_item(node, shape, overhead)?;
        let output = match node.field("return_type") {
            Some(output) => format!("-> {}", self.node(output, shape.after(3)?)?),
            None => String::new(),
        };
        let list = self.items(node.field("parameters")?)?;
        let predicates = self.predicates(node)?;
        let has_parameters = !list.items.is_empty() || !list.rest.is_empty();
        let room = parameter_space(
            &result,
            &output,
            shape,
            body.is_some() && predicates.is_none(),
        );
        let parameters = self.parameters(&list, room, shape)?;
        let wrapped = is_multi_line(&parameters);
        result.push_str(&parameters);
        let brace_below = predicates.is_some();
        if let Some(ty) = node.field("return_type") {
            let layout = ReturnType {
                text: &output,
                wrapped,
                has_parameters,
                has_where: brace_below,
            };
            self.append_return(&mut result, ty, shape, layout)?;
        }
        if let Some(predicates) = predicates {
            self.function_where(
                &mut result,
                &predicates,
                shape,
                body.is_some(),
                wrapped && output.is_empty(),
            )?;
        }
        match body {
            None => Some(result + ";"),
            Some(body) => self.function_body(result, body, shape, brace_below),
        }
    }

    fn function_where(
        &self,
        result: &mut String,
        predicates: &ItemList<'t>,
        shape: Shape,
        has_body: bool,
        after_wrap: bool,
    ) -> Option<()> {
        let comma = if has_body {
            WhereComma::Always
        } else {
            WhereComma::Never
        };
        if after_wrap {
            result.push(' ');
        } else {
            result.push_str(&shape.line_break());
        }
        result.push_str(&self.where_clause(predicates, comma, shape)?);
        Some(())
    }

    /// `(a: b, c: d)` within `room`, or a line for each parameter.
    fn parameters(&self, list: &ItemList<'t>, room: usize, shape: Shape) -> Option<String> {
        if list.items.is_empty() && list.rest.is_empty() {
            return Some("()".to_owned());
        }
        if let Some(content) = self.inline_parameters(list, shape.lenient(false).with_width(room)) {
            return Some(format!("({content})"));
        }
        self.vertical_parameters(list, shape, true)
    }

    pub(in crate::formatter::rust) fn vertical_parameters(
        &self,
        list: &ItemList<'t>,
        shape: Shape,
        keep_blanks: bool,
    ) -> Option<String> {
        let nested = shape.nested().narrower(1)?;
        let entries = self.entries(&list.items, nested, |item| self.item(item, nested));
        let mut format = ListFormat::commas(Tactic::Vertical, list.parameter_comma(), nested);
        if keep_blanks {
            format = format.keep_blanks();
        }
        let mut content = write(&entries, &format)?;
        self.add_rest(&mut content, &list.rest, nested);
        Some(format!(
            "({}{content}{})",
            nested.line_break(),
            shape.line_break()
        ))
    }

    pub(in crate::formatter::rust) fn inline_parameters(
        &self,
        list: &ItemList<'t>,
        line: Shape,
    ) -> Option<String> {
        if !list.rest.is_empty() {
            return None;
        }
        let entries = self.entries(&list.items, line, |item| self.item(item, line));
        if tactic_within(&entries, ",", line.width) != Tactic::Horizontal {
            return None;
        }
        let format = ListFormat::commas(Tactic::Horizontal, Trailing::Never, line);
        write(&entries, &format)
    }

    fn append_return(
        &self,
        result: &mut String,
        ty: Node<'t>,
        shape: Shape,
        layout: ReturnType,
    ) -> Option<()> {
        if layout.breaks_after(result, shape) {
            result.push_str(&shape.line_break());
            result.push_str(layout.text);
        } else {
            result.push(' ');
            if is_multi_line(layout.text) {
                let line = shape.whole_line().after(width(last_line(result)) + 3)?;
                let output = self.node(ty, line)?;
                result.push_str(&format!("-> {output}"));
            } else {
                result.push_str(layout.text);
            }
        }
        Some(())
    }

    fn function_body(
        &self,
        mut result: String,
        body: Node<'t>,
        shape: Shape,
        brace_below: bool,
    ) -> Option<String> {
        let used = width(last_line(&result))
            + if is_multi_line(&result) {
                0
            } else {
                shape.indentation()
            };
        if brace_below || used + 2 > LINE_WIDTH {
            result.push_str(&shape.line_break());
            if self.is_empty_block(body) {
                return Some(format!("{result}{{{}}}", shape.line_break()));
            }
        } else {
            result.push(' ');
        }
        Some(result + &self.block(body, shape)?)
    }
}

struct ReturnType<'a> {
    text: &'a str,
    wrapped: bool,
    has_parameters: bool,
    has_where: bool,
}

impl ReturnType<'_> {
    fn breaks_after(&self, head: &str, shape: Shape) -> bool {
        let start = shape.indentation() + width(head) + 1;
        if !self.has_parameters && is_multi_line(self.text) {
            return start + width(first_line(self.text)) > LINE_WIDTH + 1;
        }
        let length = start + width(self.text) + if self.has_where { 0 } else { 2 };
        if self.has_parameters {
            !self.wrapped
                && (is_multi_line(head) || is_multi_line(self.text) || length > LINE_WIDTH)
        } else {
            length > LINE_WIDTH + 1
        }
    }
}

fn parameter_space(head: &str, output: &str, shape: Shape, brace: bool) -> usize {
    if is_multi_line(output) || is_multi_line(head) {
        return 0;
    }
    let ending = if brace { 2 } else { 0 };
    let output = if output.is_empty() {
        0
    } else {
        width(output) + 1
    };
    LINE_WIDTH.saturating_sub(shape.indentation() + width(head) + 2 + output + ending)
}
