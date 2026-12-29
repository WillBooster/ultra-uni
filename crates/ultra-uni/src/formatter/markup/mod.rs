mod embedded;
mod prose;
mod tags;
mod whitespace;

use super::{Document, Profile, Rejection};
use crate::{
    lint, parse,
    parse::html::{self, last_child},
    tree,
};
use tree_sitter::{Node, Tree};

pub(super) fn format(
    language: &str,
    source: &str,
    tree: Option<&Tree>,
    document: Document<'_>,
) -> Result<String, Rejection> {
    let parsed;
    let tree = match tree {
        Some(tree) => tree,
        None => {
            parsed = read(language, source)?;
            &parsed
        }
    };
    if lint::has_syntax_errors(tree)
        || language == "html" && !html::missing_end_tags(source, tree.root_node()).is_empty()
    {
        return Err(Rejection::SyntaxError);
    }
    let root = tree.root_node();
    if cfg!(target_arch = "wasm32") && root.descendant_count() > 300_000 {
        return Err(Rejection::TooLarge);
    }
    let result = render(language, source, root, document)?;
    if result != source {
        let after = read(language, &result)?;
        if lint::has_syntax_errors(&after)
            || structure(root, source) != structure(after.root_node(), &result)
            || render(language, &result, after.root_node(), document)? != result
        {
            return Err(Rejection::CodeChanged);
        }
    }
    Ok(result)
}

fn render(
    language: &str,
    source: &str,
    root: Node,
    document: Document<'_>,
) -> Result<String, Rejection> {
    let mut writer = Writer {
        document,
        profile: document.profile,
        source,
        vue: language == "vue",
        output: String::with_capacity(source.len()),
        styled: whitespace::styled(source, root),
        preserve_inline: embedded::has_policy(source, root),
    };
    if source.starts_with('\u{feff}') {
        writer.output.push('\u{feff}');
    }
    writer.children(root, 0)?;
    Ok(writer.output)
}

fn read(language: &str, source: &str) -> Result<Tree, Rejection> {
    parse::parse(language, source)
        .map_err(Rejection::ParseFailed)?
        .1
        .ok_or(Rejection::Misread)
}

fn whitespace_only(source: &str, item: Node) -> bool {
    item.kind() == "text" && source[item.byte_range()].trim_matches(space).is_empty()
}

fn structure<'s>(node: Node, source: &'s str) -> Vec<(usize, u16, std::borrow::Cow<'s, str>)> {
    let mut items = Vec::new();
    tree::walk(node, |item, depth| {
        let text = &source[item.byte_range()];
        if whitespace_only(source, item) {
            return false;
        }
        let value = match item.kind() {
            "text" if depth == 1 && item.end_byte() == source.len() => {
                prose::signature(text.trim_end_matches(space))
            }
            "text" => prose::signature(text),
            "raw_text" => std::borrow::Cow::Borrowed(""),
            _ if item.child_count() == 0 => std::borrow::Cow::Borrowed(text),
            _ => std::borrow::Cow::Borrowed(""),
        };
        items.push((depth, item.kind_id(), value));
        true
    });
    items
}

struct Writer<'s> {
    document: Document<'s>,
    profile: Profile,
    source: &'s str,
    vue: bool,
    styled: bool,
    preserve_inline: bool,
    output: String,
}

impl<'s> Writer<'s> {
    fn children(&mut self, parent: Node, level: usize) -> Result<(), Rejection> {
        if level > 96 {
            return Err(Rejection::TooDeep);
        }
        let root = parent.kind() == "document";
        let mut offset = if root {
            self.output.len()
        } else {
            parent.start_byte()
        };
        let preserve = self.preserve_spacing(parent);
        let mut previous = None;
        let mut keep = false;
        let mut cursor = parent.walk();
        let source = self.source;
        for child in parent
            .named_children(&mut cursor)
            .filter(|item| !whitespace_only(source, *item))
        {
            let text = self.text(child);
            let depth = child_level(root, child, level);
            let gap = self
                .source
                .get(offset..child.start_byte())
                .ok_or(Rejection::Misread)?;
            if preserve {
                self.output.push_str(gap);
            } else if let Some(before) = previous {
                self.boundary(before, child, gap, depth, root);
            }
            if keep {
                self.output.push_str(text);
            } else {
                self.node(child, depth, preserve)?;
            }
            keep = child.kind() == "comment" && self.ignore(text);
            previous = Some(child);
            offset = child.end_byte();
        }
        self.finish(parent, offset)
    }

    fn finish(&mut self, parent: Node, offset: usize) -> Result<(), Rejection> {
        let root = parent.kind() == "document";
        let end = if root {
            self.source.len()
        } else {
            parent.end_byte()
        };
        let rest = &self.source[offset..end];
        if root && !self.open_literal(parent) {
            if !rest.trim_matches(space).is_empty() {
                return Err(Rejection::Misread);
            }
            let length = self.output.trim_end_matches(space).len();
            self.output.truncate(length);
            if !self.output.is_empty() {
                self.output.push('\n');
            }
        } else {
            self.output.push_str(rest);
        }
        Ok(())
    }

    fn node(&mut self, node: Node, level: usize, preserve: bool) -> Result<(), Rejection> {
        match node.kind() {
            "element" if self.preserve(node, level) => self.output.push_str(self.text(node)),
            "element"
                if self.literal(node)
                    && let Some(open) = node.named_child(0)
                    && open.kind() == "start_tag" =>
            {
                self.tag(open, level);
                self.output
                    .push_str(&self.source[open.end_byte()..node.end_byte()]);
            }
            "element" => self.children(node, level)?,
            "script_element" | "style_element" => self.embedded(node, level),
            "start_tag" | "self_closing_tag" | "void_element" => self.tag(node, level),
            "text" if !self.vue && html::split_directive(self.text(node)) => {
                return Err(Rejection::Misread);
            }
            "text" if !preserve => self.prose(node, level),
            _ => self.output.push_str(self.text(node)),
        }
        Ok(())
    }

    fn text(&self, node: Node) -> &'s str {
        &self.source[node.byte_range()]
    }

    fn ignore(&self, comment: &str) -> bool {
        let inner = comment
            .strip_prefix("<!--")
            .and_then(|t| t.strip_suffix("-->"));
        inner.is_some_and(|text| super::IGNORE_MARKERS.contains(&text.trim()))
    }

    fn line(&mut self, level: usize) {
        self.output.push('\n');
        self.output.push_str(&"  ".repeat(level));
    }
}

fn child_level(root: bool, child: Node, level: usize) -> usize {
    if root || matches!(child.kind(), "start_tag" | "end_tag" | "self_closing_tag") {
        level
    } else {
        level + 1
    }
}

fn space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n' | '\x0c')
}
