use super::{Node, Writer};
use crate::formatter::{LINE_WIDTH, printer::text_width};
use crate::parse::vue::{attribute, html_template};

impl<'s> Writer<'s> {
    pub(super) fn tag(&mut self, node: Node, level: usize) {
        let Some(start) = node.named_child(0).filter(|name| name.kind() == "tag_name") else {
            self.output.push_str(self.text(node));
            return;
        };
        let mut cursor = node.walk();
        let attributes: Vec<_> = node
            .named_children(&mut cursor)
            .skip(1)
            .map(|attr| self.attribute_parts(attr))
            .collect();
        if attributes
            .iter()
            .any(|parts| parts[0].starts_with(['{', '%']))
        {
            self.output.push_str(self.text(node));
            return;
        }
        let (close, before_slash) = self.tag_ending(node, !attributes.is_empty());
        let name = self.text(start);
        let width = self.column()
            + text_width(name)
            + 1
            + close.len()
            + usize::from(before_slash)
            + attributes
                .iter()
                .map(|parts| parts.iter().map(|text| text_width(text)).sum::<usize>() + 1)
                .sum::<usize>();
        let multiline = !attributes.is_empty() && width > LINE_WIDTH;
        self.output.push('<');
        self.output.push_str(name);
        for attr in attributes {
            if multiline {
                self.line(level + 1)
            } else {
                self.output.push(' ')
            }
            self.output.extend(attr);
        }
        if multiline {
            self.line(level)
        } else if before_slash {
            self.output.push(' ');
        }
        self.output.push_str(close);
    }

    fn tag_ending(&self, node: Node, has_attributes: bool) -> (&'static str, bool) {
        let close = if node
            .children(&mut node.walk())
            .last()
            .is_some_and(|token| token.kind() == "/>")
        {
            "/>"
        } else {
            ">"
        };
        let before_slash =
            close == "/>" && (self.vue || has_attributes || node.kind() == "void_element");
        (close, before_slash)
    }

    fn attribute_parts(&self, attr: Node) -> [&'s str; 3] {
        if attr.kind() == "attribute"
            && attr.named_child_count() == 2
            && let (Some(key), Some(value)) = (attr.named_child(0), attr.named_child(1))
            && key.kind() == "attribute_name"
            && attr.end_byte() == value.end_byte()
        {
            return [self.text(key), "=", self.text(value)];
        }
        [self.text(attr), "", ""]
    }

    pub(super) fn boundary(
        &mut self,
        left: Node,
        right: Node,
        gap: &str,
        level: usize,
        root: bool,
    ) {
        let before = left.kind();
        let after = right.kind();
        if self.implicit(left) {
            self.output.push_str(gap);
            if !self.open_literal(left) {
                self.align_next_line(level);
            }
            return;
        }
        if self.keep_gap(left, right, gap) {
            self.output.push_str(gap);
            return;
        }
        let block = gap.contains(['\n', '\r']) || self.break_between(left, right, gap, root);
        if block {
            if root && self.vue
                || before != "start_tag" && after != "end_tag" && gap.matches('\n').count() > 1
            {
                self.output.push('\n');
            }
            self.line(level);
        } else if !gap.is_empty() {
            self.output.push(' ');
        }
    }

    fn break_between(&self, left: Node, right: Node, gap: &str, root: bool) -> bool {
        if self.vue {
            if root || !gap.is_empty() {
                return root;
            }
            if left.kind() == "start_tag" || right.kind() == "end_tag" {
                return true;
            }
        }
        self.block(left) || self.block(right)
    }

    fn keep_gap(&self, left: Node, right: Node, gap: &str) -> bool {
        let before = left.kind();
        let after = right.kind();
        before == "text"
            || after == "text"
            || self.incomplete_literal(right)
            || (before == "entity"
                || after == "entity"
                || before == "start_tag" && after == "end_tag")
                && !gap.contains('\n')
    }

    fn align_next_line(&mut self, level: usize) {
        let trimmed = self.output.trim_end_matches([' ', '\t']);
        if trimmed.ends_with('\n') {
            self.output.truncate(trimmed.len());
            self.output.push_str(&"  ".repeat(level));
        }
    }

    fn block(&self, node: Node) -> bool {
        match node.kind() {
            "doctype" | "script_element" | "style_element" => true,
            "start_tag" | "end_tag" => matches!(
                self.name(node).to_ascii_lowercase().as_str(),
                "html"
                    | "head"
                    | "body"
                    | "div"
                    | "main"
                    | "form"
                    | "section"
                    | "article"
                    | "footer"
                    | "header"
                    | "nav"
                    | "aside"
                    | "ul"
                    | "ol"
                    | "svg"
            ),

            "element" | "void_element" => matches!(
                self.name(node).to_ascii_lowercase().as_str(),
                "html"
                    | "head"
                    | "body"
                    | "title"
                    | "meta"
                    | "link"
                    | "base"
                    | "div"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "header"
                    | "footer"
                    | "nav"
                    | "main"
                    | "section"
                    | "article"
                    | "address"
                    | "aside"
                    | "blockquote"
                    | "details"
                    | "dialog"
                    | "dl"
                    | "dt"
                    | "dd"
                    | "fieldset"
                    | "figure"
                    | "figcaption"
                    | "form"
                    | "hgroup"
                    | "hr"
                    | "ol"
                    | "ul"
                    | "li"
                    | "menu"
                    | "p"
                    | "pre"
                    | "table"
                    | "thead"
                    | "tbody"
                    | "tfoot"
                    | "caption"
                    | "tr"
                    | "td"
                    | "th"
                    | "template"
            ),
            _ => false,
        }
    }

    pub(super) fn name(&self, node: Node) -> &'s str {
        let tag = if node.kind() == "element" {
            node.named_child(0).unwrap_or(node)
        } else {
            node
        };
        tag.named_child(0).map_or("", |name| self.text(name))
    }

    pub(super) fn preserve(&self, node: Node, level: usize) -> bool {
        self.vue
            && node.named_child(0).is_some_and(|open| {
                attribute(self.source, open, "v-pre").is_some()
                    || level == 0 && !html_template(self.source, open)
            })
    }

    pub(super) fn literal(&self, node: Node) -> bool {
        self.preformatted(node)
            || matches!(
                self.name(node).to_ascii_lowercase().as_str(),
                "pre"
                    | "textarea"
                    | "title"
                    | "listing"
                    | "xmp"
                    | "plaintext"
                    | "code"
                    | "text"
                    | "tspan"
                    | "foreignobject"
                    | "math"
                    | "iframe"
                    | "noscript"
                    | "noembed"
                    | "noframes"
            )
    }

    fn incomplete_literal(&self, node: Node) -> bool {
        self.implicit(node) && self.literal(node)
    }

    fn implicit(&self, node: Node) -> bool {
        node.kind() == "element"
            && super::last_child(node)
                .is_some_and(|last| !matches!(last.kind(), "end_tag" | "self_closing_tag"))
    }

    pub(super) fn open_literal(&self, mut node: Node) -> bool {
        loop {
            let Some(last) = super::last_child(node) else {
                return false;
            };
            if self.incomplete_literal(node) {
                return true;
            }
            if last.kind() != "element" {
                return false;
            }
            node = last;
        }
    }
}
