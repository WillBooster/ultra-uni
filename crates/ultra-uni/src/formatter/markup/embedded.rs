use super::{Node, Writer};
use crate::formatter::format_embedded;

impl<'s> Writer<'s> {
    pub(super) fn embedded(&mut self, node: Node, level: usize) {
        let Some(open) = node.named_child(0) else {
            return;
        };
        let Some(close) = super::last_child(node).filter(|tag| tag.kind() == "end_tag") else {
            self.output.push_str(self.text(node));
            return;
        };
        let body = &self.source[open.end_byte()..close.start_byte()];
        self.tag(open, level);
        let indent = if self.vue && level == 0 { 0 } else { level + 1 };
        let part = self
            .language(node, open)
            .and_then(|language| format_embedded(language, body, indent))
            .and_then(Result::ok);
        match part {
            Some(code) if !code.is_empty() => {
                self.line(indent);
                self.output.push_str(&code);
                self.line(level);
            }
            Some(_) => {}
            None => self.output.push_str(body),
        }
        self.output.push_str(self.text(close));
    }

    fn language(&self, node: Node, open: Node) -> Option<&'static str> {
        if self.attribute(open, "src").is_some() {
            return None;
        }
        let lang = self
            .attribute(open, "lang")
            .unwrap_or("")
            .to_ascii_lowercase();
        let mime = self
            .attribute(open, "type")
            .unwrap_or("")
            .to_ascii_lowercase();
        match (node.kind(), lang.as_str(), mime.as_str()) {
            (
                "script_element",
                "" | "js" | "jsx" | "javascript",
                "" | "module" | "text/javascript" | "application/javascript",
            ) => Some("javascript"),
            ("script_element", "ts" | "typescript", "" | "module") => Some("typescript"),
            ("script_element", "tsx", "" | "module") => Some("tsx"),
            ("style_element", "" | "css", "" | "text/css") => Some("css"),
            ("style_element", "scss", "") => Some("scss"),
            ("style_element", "less", "") => Some("less"),
            _ => None,
        }
    }

    pub(super) fn attribute(&self, tag: Node, key: &str) -> Option<&'s str> {
        let mut cursor = tag.walk();
        let attr = tag.named_children(&mut cursor).find(|node| {
            node.kind() == "attribute"
                && node
                    .named_child(0)
                    .is_some_and(|name| self.text(name).eq_ignore_ascii_case(key))
        })?;
        Some(
            attr.named_child(1)
                .map_or("", |value| self.text(value).trim_matches(['"', '\''])),
        )
    }
}
