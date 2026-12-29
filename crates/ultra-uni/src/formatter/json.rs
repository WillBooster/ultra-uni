use std::borrow::Cow;

use super::{
    CommentContext, Doc, Formatter, Indent, LanguageFormatter, Normalized, Placement, Profile,
    layouts, quotes::preferred_quotes,
};
use crate::syntax::Node;

pub struct Json {
    pub profile: Profile,
    /// Adds trailing commas and removes the quotes that JSON5 does not need.
    pub json5: bool,
}

pub const JSON: Json = Json {
    json5: false,
    profile: Profile::Default,
};
pub const JSON5: Json = Json {
    json5: true,
    ..JSON
};

impl LanguageFormatter for Json {
    fn profile(&self) -> Profile {
        self.profile
    }

    fn indent(&self) -> Indent {
        Indent::Spaces(2)
    }

    fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        match node.kind() {
            "document" => match node.code_children().next() {
                Some(value) => f.node(value),
                None => f.dangling_comments(node),
            },
            "object" => self.object(f, node),
            "array" => self.array(f, node),
            "pair" => self.pair(f, node),
            _ if self.json5 => f.literal(json5_token(node, self.profile)),
            _ => f.text(node.text()),
        }
    }

    fn place_comment<'a>(&self, context: &CommentContext<'a>) -> Option<Placement<'a>> {
        // Only the value follows a comment in a pair, whose key and colon stay together.
        context
            .following
            .filter(|_| context.enclosing.kind() == "pair")
            .map(Placement::Leading)
    }

    fn normalize<'a>(&self, node: Node<'a>) -> Normalized<'a> {
        match node.kind() {
            "," => Normalized::Skip,
            "string" | "identifier" if self.json5 => {
                Normalized::Text(json5_token(node, self.profile))
            }
            _ => Normalized::Keep,
        }
    }
}

impl Json {
    fn object<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        let pairs: Vec<Node> = node.code_children().collect();
        let broken = match self.profile {
            Profile::Default => node.parent().is_none_or(|parent| parent.kind() != "array"),
            Profile::Oxfmt => pairs
                .first()
                .is_some_and(|pair| node.source()[node.start()..pair.start()].contains('\n')),
        };
        let body = self.lines(f, &pairs);
        self.delimited(f, node, ["{", "}"], body, f.line(), broken)
    }

    fn array<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        let elements: Vec<Node> = node.code_children().collect();
        let is_container = |node: &&Node| {
            matches!(node.kind(), "object" | "array") && node.code_children().next().is_some()
        };
        let has_rows = match self.profile {
            Profile::Default => elements.iter().filter(is_container).nth(1).is_some(),
            Profile::Oxfmt => layouts::is_table(&elements),
        };
        let is_numeric = elements.iter().all(|element| element.kind() == "number");
        let body = if is_numeric {
            numbers(f, &elements)
        } else {
            self.lines(f, &elements)
        };
        self.delimited(f, node, ["[", "]"], body, f.soft_line(), has_rows)
    }

    fn delimited<'a>(
        &self,
        f: &Formatter<'a>,
        node: Node<'a>,
        [open, close]: [&'static str; 2],
        body: Doc,
        edge: Doc,
        broken: bool,
    ) -> Doc {
        if node.code_children().next().is_none() {
            if !f.has_dangling_comments(node) {
                return f.concat([f.text(open), f.text(close)]);
            }
            let comments = f.indent(f.concat([f.hard_line(), f.dangling_comments(node)]));
            return f.concat([f.text(open), comments, f.hard_line(), f.text(close)]);
        }
        layouts::enclosed(f, [open, close], edge, body, self.json5, broken)
    }

    /// One node per line, or all of them on one line, keeping blank lines only in the former.
    fn lines<'a>(&self, f: &Formatter<'a>, nodes: &[Node<'a>]) -> Doc {
        let comma = f.text(",");
        let mut parts = Vec::new();
        for &node in nodes {
            if !parts.is_empty() {
                parts.push(comma);
                if f.blank_lines_before(node) > 0 {
                    parts.push(f.soft_line());
                }
                parts.push(f.line());
            }
            parts.push(f.node(node));
        }
        f.concat(parts)
    }

    fn pair<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        let children = [node.field("key"), node.field("value")];
        let [Some(key), Some(value)] = children else {
            return f.text(node.text());
        };
        let content = f.node(value);
        let separated = if f.has_comment_line_before(value) {
            f.indent(f.concat([f.hard_line(), content]))
        } else {
            f.concat([f.space(), content])
        };
        f.concat([f.node(key), f.text(":"), separated])
    }
}

/// As many numbers on each line as fit. Comment lines separate runs of numbers, each of which
/// fills its own lines.
// code-gauge-allow functionNcss -- one pass that carries the open run and the next comments
pub(super) fn numbers<'a>(f: &Formatter<'a>, nodes: &[Node<'a>]) -> Doc {
    let comma = f.text(",");
    let comments_of = |node| {
        f.has_leading_comments(node)
            .then(|| f.leading_comments(node))
    };
    let mut comments = nodes.first().and_then(|&node| comments_of(node));
    let mut runs = Vec::new();
    let mut run = Vec::new();
    for (index, &node) in nodes.iter().enumerate() {
        let mut number = f.node_without_leading_comments(node);
        let ends_line = f.forces_break(number);
        match comments {
            Some(lines) if f.forces_break(lines) => runs.push(lines),
            Some(inline) => number = f.concat([inline, number]),
            None => {}
        }
        let Some(&next) = nodes.get(index + 1) else {
            run.push(number);
            break;
        };
        run.push(f.concat([number, comma]));
        let line = if f.blank_lines_before(next) > 0 {
            f.concat([f.soft_line(), f.line()])
        } else {
            f.line()
        };
        comments = comments_of(next);
        if ends_line || comments.is_some_and(|lines| f.forces_break(lines)) {
            runs.push(f.fill(std::mem::take(&mut run)));
            runs.push(line);
        } else {
            run.push(line);
        }
    }
    runs.push(f.fill(run));
    f.concat(runs)
}

/// The text of a key or a scalar in its JSON5 form.
fn json5_token<'a>(node: Node<'a>, profile: Profile) -> Cow<'a, str> {
    let text = node.text();
    if node.kind() != "string" {
        return Cow::Borrowed(text);
    }
    let inner = &text[1..text.len() - 1];
    if node.field_name() == Some("key") && is_plain_name(inner) {
        return Cow::Borrowed(inner);
    }
    Cow::Owned(preferred_quotes(text, profile.quote()))
}

/// Whether every JSON5 parser reads `name` as a key without quotes.
fn is_plain_name(name: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '$');
    name.starts_with(|c: char| is_part(c) && !c.is_ascii_digit()) && name.chars().all(is_part)
}
