use super::{Node, Writer};
use crate::formatter::format_embedded;
use crate::parse::vue::attribute;

pub(super) fn has_policy(source: &str, root: Node) -> bool {
    let mut policy = false;
    crate::tree::walk(root, |node, _| {
        if matches!(
            node.kind(),
            "void_element" | "self_closing_tag" | "start_tag"
        ) && node
            .named_child(0)
            .is_some_and(|tag| source[tag.byte_range()].eq_ignore_ascii_case("meta"))
            && attribute(source, node, "http-equiv")
                .is_some_and(|name| name.eq_ignore_ascii_case("Content-Security-Policy"))
        {
            policy = true;
        }
        !policy
    });
    policy
}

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
            .and_then(|language| format_embedded(language, body, indent, self.profile))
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
        if self.preserve_inline {
            return None;
        }
        embedded_language(self.source, node, open)
    }
}

/// The language of the code in `element`, a script or a style sheet with the start tag `open`.
pub(crate) fn embedded_language(source: &str, element: Node, open: Node) -> Option<&'static str> {
    if attribute(source, open, "src").is_some() {
        return None;
    }
    let lang = attribute(source, open, "lang")
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = attribute(source, open, "type")
        .unwrap_or("")
        .to_ascii_lowercase();
    match (element.kind(), lang.as_str(), mime.as_str()) {
        ("script_element", "" | "js" | "jsx" | "javascript", kind) if javascript(kind) => {
            Some("javascript")
        }
        ("script_element", "ts" | "typescript", "" | "module") => Some("typescript"),
        ("script_element", "tsx", "" | "module") => Some("tsx"),
        ("style_element", "" | "css", "" | "text/css") => Some("css"),
        ("style_element", "scss", "") => Some("scss"),
        ("style_element", "less", "") => Some("less"),
        _ => None,
    }
}

fn javascript(kind: &str) -> bool {
    matches!(kind, "" | "module")
        || matches!(
            kind.trim_matches(super::space),
            "application/ecmascript"
                | "application/javascript"
                | "application/x-ecmascript"
                | "application/x-javascript"
                | "text/ecmascript"
                | "text/javascript"
                | "text/javascript1.0"
                | "text/javascript1.1"
                | "text/javascript1.2"
                | "text/javascript1.3"
                | "text/javascript1.4"
                | "text/javascript1.5"
                | "text/jscript"
                | "text/livescript"
                | "text/x-ecmascript"
                | "text/x-javascript"
        )
}

#[cfg(test)]
mod tests {
    use crate::{parse, tree};

    #[test]
    fn formats_markup_without_changing_hash_protected_code() {
        for source in [
            include_str!("../../../../../test/fixtures/oss/workledger-index.html"),
            include_str!("../../../../../test/fixtures/oss/fixinator-index.html"),
        ] {
            let formatted = super::super::format("html", source, None, Default::default()).unwrap();
            assert_ne!(source, formatted);
            let expected = inline_bodies(source);
            assert!(!expected.is_empty());
            assert_eq!(expected, inline_bodies(&formatted));
        }
    }

    fn inline_bodies(source: &str) -> Vec<&str> {
        let tree = parse::parse("html", source).unwrap().1.unwrap();
        let mut bodies = Vec::new();
        tree::walk(tree.root_node(), |node, _| {
            if !matches!(node.kind(), "script_element" | "style_element") {
                return true;
            }
            let open = node.named_child(0).unwrap();
            let close = super::super::last_child(node).unwrap();
            bodies.push(&source[open.end_byte()..close.start_byte()]);
            false
        });
        bodies
    }
}
