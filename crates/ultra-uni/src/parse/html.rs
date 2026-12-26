use std::{collections::BTreeMap, ops::Range};

use tree_sitter::Node;

use crate::tree;

pub(crate) fn missing_end_tags<'s, 't>(
    source: &'s str,
    root: Node<'t>,
) -> Vec<(&'s str, Node<'t>)> {
    let mut candidates = Vec::new();
    let mut templates = TemplateBoundaries::default();
    tree::walk(root, |node, depth| {
        if node.kind() == "document" {
            return true;
        }
        if !templates.enter_element(source, node, depth) {
            return false;
        }
        if let Some(close) = last_child(node).filter(|child| child.kind() == "end_tag")
            && let Some(missing) = required_before_close(source, node)
            && !alternate_end(source, node, name(source, missing))
        {
            candidates.push((missing, close));
        }
        true
    });
    candidates
        .into_iter()
        .filter_map(|(open, close)| {
            let tag = name(source, open);
            (!templates.ambiguous(tag, open.start_byte()..close.start_byte()))
                .then_some((tag, close))
        })
        .collect()
}

// The grammar nests alternative openers. With a shared close the apparent
// imbalance can surface on an outer element of the same name.
#[derive(Default)]
struct TemplateBoundaries {
    alternatives: BTreeMap<String, Vec<usize>>,
    split_tags: Vec<usize>,
    after_split: Option<usize>,
    after_control: Option<usize>,
}

impl TemplateBoundaries {
    fn enter_element(&mut self, source: &str, node: Node, depth: usize) -> bool {
        let in_string = self.after_split.take() == Some(depth);
        let conditional = self.after_control.take() == Some(depth);
        if node.kind() == "text" {
            let text = &source[node.byte_range()];
            if split_directive(text) {
                self.split_tags.push(node.start_byte());
                self.after_split = Some(depth);
            } else if control_marker(text) {
                self.after_control = Some(depth);
            }
        }
        if node.kind() != "element" || in_string {
            return false;
        }
        let tag = name(source, node);
        if tag.eq_ignore_ascii_case("svg") || literal(tag) {
            return false;
        }
        if split_directive(tag) {
            self.split_tags.push(node.start_byte());
        }
        if conditional {
            self.record_alternatives(source, node);
        }
        true
    }

    fn record_alternatives(&mut self, source: &str, node: Node) {
        let mut cursor = node.walk();
        let mut children = node.named_children(&mut cursor);
        while let Some(child) = children.next() {
            if child.kind() == "text"
                && else_marker(&source[child.byte_range()])
                && let Some(open) = children.next().filter(|child| child.kind() == "element")
            {
                self.alternatives
                    .entry(name(source, open).to_ascii_lowercase())
                    .or_default()
                    .push(open.start_byte());
                break;
            }
        }
    }

    fn ambiguous(&self, tag: &str, range: Range<usize>) -> bool {
        contains_offset(&self.split_tags, &range)
            || self
                .alternatives
                .get(&tag.to_ascii_lowercase())
                .is_some_and(|starts| contains_offset(starts, &range))
    }
}

fn contains_offset(starts: &[usize], range: &Range<usize>) -> bool {
    let i = starts.partition_point(|start| *start < range.start);
    starts.get(i).is_some_and(|start| *start < range.end)
}

fn control_marker(text: &str) -> bool {
    text.contains("{%")
        || text.contains("{{#")
        || text.contains("{{/")
        || matches!(
            action(text, "{{", "}}").and_then(|body| body.split_whitespace().next()),
            Some("if" | "else" | "with" | "range" | "end")
        )
}

fn else_marker(text: &str) -> bool {
    action(text, "{%", "%}") == Some("else") || action(text, "{{", "}}") == Some("else")
}

fn action<'s>(text: &'s str, open: &str, close: &str) -> Option<&'s str> {
    let (_, last) = text.trim_end().rsplit_once(open)?;
    Some(
        last.strip_suffix(close)?
            .trim_matches(['-', '+', '~'])
            .trim(),
    )
}

fn required_before_close<'t>(source: &str, mut parent: Node<'t>) -> Option<Node<'t>> {
    // Several implicit ends can precede the same closing tag, as in a list
    // item with unclosed inline markup. Each chain belongs to one explicit end.
    let mut index: u32 = parent.named_child_count().checked_sub(2)?.try_into().ok()?;
    loop {
        let child = parent.named_child(index)?;
        if !implicit(child)
            || index > 0
                && parent.named_child(index - 1).is_some_and(|prior| {
                    prior.kind() == "text" && split_directive(&source[prior.byte_range()])
                })
        {
            return None;
        }
        let tag = name(source, child);
        let lower = tag.to_ascii_lowercase();
        if !optional(&lower) {
            return required(&lower).then_some(child);
        }
        parent = child;
        index = parent.named_child_count().checked_sub(1)?.try_into().ok()?;
    }
}

// Conditional branches can pair a recovered close with a different opener.
// Look for the displaced closing tag in the adjacent template boundaries.
fn alternate_end(source: &str, parent: Node, missing: &str) -> bool {
    let mut conditional = false;
    let mut sibling = parent.next_named_sibling();
    while let Some(node) = sibling {
        match node.kind() {
            "text" => {
                let text = &source[node.byte_range()];
                conditional |= control_marker(text);
            }
            "erroneous_end_tag" => {
                if conditional && name(source, node).eq_ignore_ascii_case(missing) {
                    return true;
                }
            }
            _ => break,
        }
        sibling = node.next_named_sibling();
    }
    false
}

pub(crate) fn implicit(node: Node) -> bool {
    node.kind() == "element"
        && last_child(node)
            .is_some_and(|last| !matches!(last.kind(), "end_tag" | "self_closing_tag"))
}

pub(crate) fn last_child(node: Node) -> Option<Node> {
    let last = node.named_child_count().checked_sub(1)?;
    node.named_child(last.try_into().ok()?)
}

pub(crate) fn name<'s>(source: &'s str, node: Node) -> &'s str {
    let tag = if node.kind() == "element" {
        node.named_child(0).unwrap_or(node)
    } else {
        node
    };
    tag.named_child(0)
        .map_or("", |name| &source[name.byte_range()])
}

pub(crate) fn literal(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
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

// HTML permits omission only in specific contexts. Leave those judgments
// to the grammar. https://html.spec.whatwg.org/multipage/syntax.html#optional-tags
fn optional(name: &str) -> bool {
    matches!(
        name,
        "html"
            | "head"
            | "body"
            | "li"
            | "dt"
            | "dd"
            | "p"
            | "rt"
            | "rp"
            | "option"
            | "optgroup"
            | "caption"
            | "colgroup"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "td"
            | "th"
    )
}

// Unknown tags can be framework directives or placeholders with their own
// closure rules. Only diagnose standard HTML elements with required ends.
fn required(name: &str) -> bool {
    matches!(
        name,
        "a" | "abbr"
            | "address"
            | "article"
            | "aside"
            | "audio"
            | "b"
            | "bdi"
            | "bdo"
            | "blockquote"
            | "button"
            | "canvas"
            | "cite"
            | "data"
            | "datalist"
            | "del"
            | "details"
            | "dfn"
            | "dialog"
            | "div"
            | "em"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "i"
            | "ins"
            | "kbd"
            | "label"
            | "legend"
            | "main"
            | "map"
            | "mark"
            | "menu"
            | "meter"
            | "nav"
            | "object"
            | "ol"
            | "output"
            | "picture"
            | "progress"
            | "q"
            | "ruby"
            | "s"
            | "samp"
            | "search"
            | "section"
            | "select"
            | "selectedcontent"
            | "slot"
            | "small"
            | "span"
            | "strong"
            | "sub"
            | "summary"
            | "sup"
            | "table"
            | "template"
            | "time"
            | "u"
            | "ul"
            | "var"
            | "video"
    )
}

pub(crate) fn split_directive(text: &str) -> bool {
    [("{{", "}}"), ("{%", "%}"), ("{#", "#}")]
        .into_iter()
        .any(|(open, close)| {
            text.rsplit_once(open)
                .is_some_and(|(_, tail)| !tail.contains(close))
        })
}
