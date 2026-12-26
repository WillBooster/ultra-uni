//! Helpers for the nodes of a grammar with braces.

use super::{
    CommentContext, Doc, Formatter, Placement,
    layouts::{self, Chain, ChainLayout, Link},
};
use crate::syntax::Node;

const UNBROKEN_TYPES: usize = 60;

pub fn type_list<'a>(f: &Formatter<'a>, node: Node<'a>, keep_short: bool) -> Doc {
    let items: Vec<Doc> = node.code_children().map(|part| f.node(part)).collect();
    if keep_short {
        let types = f.join(f.text(", "), items.iter().copied());
        if f.is_within(types, UNBROKEN_TYPES) {
            return f.concat([f.text("<"), types, f.text(">")]);
        }
    }
    layouts::list(
        f,
        layouts::List {
            open: "<",
            close: ">",
            items,
            trailing_comma: false,
            is_broken: false,
        },
    )
}

pub fn place_in_line<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    if !ends_line(context) && !context.starts_line {
        return None;
    }
    if let Some(following) = context.following
        && following.kind() == "argument_list"
    {
        return Some(match following.code_children().next() {
            Some(first) => Placement::Leading(first),
            None => Placement::Dangling(following),
        });
    }
    let is_before_end = next_part(context.comment).is_some_and(|it| it.kind() == ";");
    (is_before_end && context.following.is_none() && !context.starts_line)
        .then_some(Placement::Trailing(context.enclosing))
}

pub fn before_else<'a>(
    context: &CommentContext<'a>,
    attached_brace: bool,
) -> Option<Placement<'a>> {
    let body = context
        .preceding
        .filter(|preceding| preceding.field_name() == Some("consequence") && ends_line(context))?;
    Some(
        if context.starts_line || attached_brace && body.kind() == "block" {
            Placement::Dangling(context.enclosing)
        } else {
            Placement::Trailing(body)
        },
    )
}

pub fn ends_line(context: &CommentContext) -> bool {
    context.ends_line || context.comment.text().starts_with("//")
}

/// A comment between two cases describes the next case unless it is indented like the
/// statements above it, as `// falls through` is.
pub fn place_in_switch<'a>(
    context: &CommentContext<'a>,
    body: &str,
    trailing: impl FnOnce(Node<'a>) -> Option<Placement<'a>>,
) -> Option<Placement<'a>> {
    let section = if context.enclosing.kind() == body {
        context.preceding?
    } else if context.following.is_none() {
        context.enclosing
    } else {
        return None;
    };
    let next = context.following.or_else(|| next_part(section));
    if context.starts_line
        && let Some(next) = next.filter(|next| next.is_named())
        && let Some(owner) = section.parent()
        && column(owner, context.comment) <= column(owner, next)
    {
        return Some(Placement::Leading(next));
    }
    trailing(section)
}

fn column(owner: Node, node: Node) -> usize {
    let before = &owner.text()[..node.start() - owner.start()];
    before.len() - before.rfind('\n').map_or(0, |at| at + 1)
}

pub fn is_field(node: Node, name: &str) -> bool {
    node.field_name() == Some(name)
}

/// The first named child in `field`.
pub fn child<'a>(node: Node<'a>, field: &str) -> Option<Node<'a>> {
    node.code_children().find(|child| is_field(*child, field))
}

pub fn has_comments<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    f.has_leading_comments(node) || f.has_trailing_comments(node) || f.has_dangling_comments(node)
}

/// Whether `node`, or the code that starts it, has a comment before it that ends its line.
pub fn starts_with_comment_line<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    std::iter::successors(Some(node), |node| {
        node.first_child()
            .filter(|first| first.is_named() && first.start() == node.start())
    })
    .any(|node| f.has_comment_line_before(node))
}

pub fn optional<'a>(f: &Formatter<'a>, node: Option<Node<'a>>) -> Doc {
    node.map_or(f.empty(), |node| f.node(node))
}

/// The document of a child, which is a token if it is not named.
pub fn part<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if node.is_named() {
        f.node(node)
    } else {
        f.text(node.text())
    }
}

/// The sibling after `node` other than comments.
pub fn next_part<'a>(node: Node<'a>) -> Option<Node<'a>> {
    std::iter::successors(node.next_sibling(), |next| next.next_sibling())
        .find(|next| !next.is_extra())
}

/// The children of `node` other than comments.
pub fn parts<'a>(node: Node<'a>) -> impl Iterator<Item = Node<'a>> {
    node.children().filter(|child| !child.is_extra())
}

/// `children` on one line, with a space between two of them unless `sticks` tells otherwise.
pub fn join_parts<'a>(
    f: &Formatter<'a>,
    children: impl IntoIterator<Item = Node<'a>>,
    sticks: impl Fn(Node<'a>, Node<'a>) -> bool,
) -> Doc {
    let mut docs = Vec::new();
    let mut previous: Option<Node> = None;
    for child in children {
        if previous.is_some_and(|previous| !sticks(previous, child)) {
            docs.push(f.space());
        }
        docs.push(part(f, child));
        previous = Some(child);
    }
    f.concat(docs)
}

/// Brackets with nothing but comments in them.
pub fn empty_list<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    open: &'static str,
    close: &'static str,
) -> Doc {
    if !f.has_dangling_comments(node) {
        return f.concat([f.text(open), f.text(close)]);
    }
    let comments = f.dangling_comments(node);
    f.group(layouts::bracketed(f, f.text(open), comments, f.text(close)))
}

pub struct ChainRules {
    pub call_kind: &'static str,
    pub object: fn(Node) -> Option<Node>,
    pub is_function: fn(Node) -> bool,
}

impl ChainRules {
    pub fn print<'a>(
        &self,
        f: &Formatter<'a>,
        node: Node<'a>,
        link: fn(&Formatter<'a>, Node<'a>, Doc) -> Link,
    ) -> Option<Doc> {
        let mut nodes = Vec::new();
        let mut head = node;
        while let Some(object) = (self.object)(head) {
            nodes.push(head);
            head = object;
        }
        if nodes.is_empty() {
            return None;
        }
        nodes.reverse();
        let links = nodes.iter().map(|&part| {
            // The node printer attaches trailing comments of the entire chain.
            let trailing = if part.index() == node.index() {
                f.empty()
            } else {
                f.trailing_comments(part)
            };
            link(f, part, trailing)
        });
        let receiver = part(f, head);
        let chain = layouts::chain(
            f,
            Chain {
                head: receiver,
                head_is_call: self.is_call(head),
                layout: self.layout(std::iter::once(head).chain(nodes.iter().copied())),
                head_ends_line: f.forces_break(f.trailing_comments(head)),
                links: links.collect(),
            },
        );
        let has_call = self.is_call(head) || head.kind() == "object_creation_expression";
        Some(if self.is_call(node) && has_call {
            f.concat_with_head([chain], Some(receiver))
        } else {
            chain
        })
    }

    pub fn layout<'a>(&self, path: impl Iterator<Item = Node<'a>>) -> ChainLayout {
        let mut calls = 0;
        let mut with_arguments = 0;
        let mut has_function = false;
        for call in path.filter(|node| self.is_call(*node)) {
            calls += 1;
            let Some(arguments) = child(call, "arguments") else {
                continue;
            };
            let mut values = arguments.code_children().peekable();
            if values.peek().is_none() {
                continue;
            }
            with_arguments += 1;
            has_function = has_function || values.any(self.is_function);
            if has_function && with_arguments > 2 {
                return ChainLayout::Pipeline;
            }
        }
        if calls == 1 {
            ChainLayout::Single
        } else {
            ChainLayout::Wrap
        }
    }

    pub fn is_call(&self, node: Node) -> bool {
        node.kind() == self.call_kind
    }
}
