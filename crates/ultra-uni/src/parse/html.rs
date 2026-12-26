use tree_sitter::Node;

use crate::tree;

pub(crate) fn missing_end_tags<'s, 't>(
    source: &'s str,
    root: Node<'t>,
) -> Vec<(&'s str, Node<'t>)> {
    let mut candidates = Vec::new();
    let mut boundaries = Vec::new();
    let mut after_split = None;
    tree::walk(root, |node, depth| {
        let in_directive = after_split.take() == Some(depth);
        if node.kind() == "document" {
            return true;
        }
        if in_directive || !markup_element(source, node) {
            let text = &source[node.byte_range()];
            if template_boundary(text) {
                boundaries.push(node.start_byte());
                if node.kind() == "text" && split_directive(text) {
                    after_split = Some(depth);
                }
            }
            return false;
        }
        if let Some(close) = last_child(node).filter(|child| child.kind() == "end_tag")
            && let Some(tag) = required_before_close(source, node)
        {
            candidates.push((node.start_byte(), tag, close));
        }
        true
    });
    // The HTML grammar sees every alternative in a template as real markup.
    // Check each explicit ancestor only within a single literal span.
    candidates
        .into_iter()
        .filter_map(|(start, tag, close)| {
            let next = boundaries.partition_point(|offset| *offset < start);
            boundaries
                .get(next)
                .is_none_or(|offset| *offset >= close.end_byte())
                .then_some((tag, close))
        })
        .collect()
}

fn markup_element(source: &str, node: Node) -> bool {
    if node.kind() != "element" {
        return false;
    }
    let tag = name(source, node);
    !tag.eq_ignore_ascii_case("svg") && !literal(tag)
}

fn template_boundary(text: &str) -> bool {
    ["{{", "{%", "{#"]
        .iter()
        .any(|delimiter| text.contains(delimiter))
}

fn required_before_close<'s>(source: &'s str, parent: Node) -> Option<&'s str> {
    let index = parent.named_child_count().checked_sub(2)?;
    let mut child = parent.named_child(index.try_into().ok()?)?;
    // Several implicit ends can precede the same closing tag, as in a list
    // item with unclosed inline markup. Each chain belongs to one explicit end.
    while implicit(child) {
        let tag = name(source, child);
        let lower = tag.to_ascii_lowercase();
        if !optional(&lower) {
            return required(&lower).then_some(tag);
        }
        child = last_child(child)?;
    }
    None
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
