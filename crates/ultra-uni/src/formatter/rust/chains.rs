//! Chains of method calls, fields, `?`, and `.await`.

use super::{
    Layout,
    calls::method_of,
    shape::{INDENT, Shape},
    text::{count_breaks, first_line, fits, is_extendable, is_multi_line, last_line, width},
};
use crate::syntax::Node;

/// The widest chain on one line.
const CHAIN_WIDTH: usize = 60;

/// A last call with this many lines stays on the line of a chain that is otherwise on one line.
const TALL_CALL: usize = 5;

enum Link<'t> {
    /// `.a`, `.0`, or `.await`.
    Name(&'t str),
    Call {
        name: &'t str,
        type_arguments: Option<Node<'t>>,
        call: Node<'t>,
    },
    Comments {
        comments: Vec<Node<'t>>,
        ends_line: bool,
    },
}

struct ChainItem<'t> {
    link: Link<'t>,
    /// How many `?` follow.
    tries: usize,
}

struct Chain<'t> {
    root: Node<'t>,
    root_tries: usize,
    links: Vec<ChainItem<'t>>,
}

pub fn is_chain(node: Node) -> bool {
    match node.kind() {
        "field_expression" | "await_expression" | "try_expression" => true,
        "call_expression" => method_of(node).is_some(),
        _ => false,
    }
}

fn join_links(texts: Vec<String>, links: &[ChainItem<'_>], line_break: &str) -> Option<String> {
    let mut texts = texts.into_iter();
    let mut result = texts.next()?;
    for (text, item) in texts.zip(links) {
        match item.link {
            Link::Comments {
                ends_line: true, ..
            } => result.push(' '),
            _ => result.push_str(line_break),
        }
        result.push_str(&text);
    }
    Some(result)
}

impl<'t> Layout<'t> {
    // code-gauge-allow functionNcss -- each step depends on what is on the line before it
    pub fn chain(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        let chain = self.read_chain(node)?;
        let root_shape = shape.narrower(chain.root_tries)?;
        let mut root = self.node(chain.root, root_shape)?;
        root.push_str(&"?".repeat(chain.root_tries));
        let mut links = chain.links.as_slice();
        if links.is_empty() {
            return Some(root);
        }
        let is_single = links.len() == 1;
        let mut ends_with_block = is_block_like(chain.root, &root);
        // Links stay beside a root that is not wider than the indentation, such as `self`.
        let room = INDENT.saturating_sub(shape.used() - shape.block);
        while width(&root) <= room && !is_multi_line(&root) {
            let Some((first, rest)) = links.split_first() else {
                break;
            };
            if matches!(first.link, Link::Comments { .. }) {
                break;
            }
            let Some(text) = self.link(first, shape.after(width(&root))?) else {
                break;
            };
            root.push_str(&text);
            ends_with_block = is_extendable(&root);
            links = rest;
        }
        let Some((last, middle)) = links.split_last() else {
            return self.checked(root, shape);
        };
        let child_shape = if ends_with_block {
            shape.whole_line()
        } else {
            shape.nested()
        };
        let mut texts = vec![root];
        for item in middle {
            texts.push(self.link(item, child_shape)?);
        }
        let limit = if is_single {
            shape.width
        } else {
            shape.width.min(CHAIN_WIDTH)
        };
        let shapes = (shape, child_shape);
        let (text, is_one_line) = self.last_link(last, links, &texts, shapes, limit)?;
        texts.push(text);
        let line_break = if is_one_line {
            String::new()
        } else if self.has_one_line_chains() {
            return None;
        } else {
            child_shape.line_break()
        };
        let result = join_links(texts, links, &line_break)?;
        self.checked(result, shape)
    }

    /// The last link, and whether the whole chain is on one line up to its end.
    fn last_link(
        &self,
        last: &ChainItem<'t>,
        links: &[ChainItem<'t>],
        texts: &[String],
        (shape, child_shape): (Shape, Shape),
        limit: usize,
    ) -> Option<(String, bool)> {
        let extends_root = is_extendable(&texts[0]);
        let used = if extends_root {
            width(last_line(&texts[0]))
        } else {
            texts.iter().map(|text| width(text)).sum()
        } + last.tries;
        let limit = limit.saturating_sub(used);
        let has_comments = links
            .iter()
            .any(|item| matches!(item.link, Link::Comments { .. }));
        let is_one_line =
            !has_comments && limit > 0 && !texts.iter().any(|text| is_multi_line(text));
        let below = || self.link(last, child_shape.narrower(shape.overhead())?);
        if !is_one_line && !extends_root {
            return Some((below()?, false));
        }
        let line = if is_one_line { shape } else { child_shape };
        let Some(beside) = line
            .after(used - last.tries)
            .and_then(|line| self.link(last, line))
        else {
            return Some((below()?, false));
        };
        let fits_line = width(first_line(&beside)) <= limit;
        if fits_line && count_breaks(&beside) + 1 >= TALL_CALL {
            return Some((beside, is_one_line));
        }
        Some(match below() {
            Some(text) if !fits_line || count_breaks(&text) < count_breaks(&beside) => {
                (text, false)
            }
            _ => (beside, fits_line && is_one_line),
        })
    }

    fn link(&self, item: &ChainItem<'t>, shape: Shape) -> Option<String> {
        let shape = shape.narrower(item.tries)?;
        let mut text = match &item.link {
            Link::Name(name) => format!(".{name}"),
            Link::Call {
                name,
                type_arguments,
                call,
            } => {
                let mut callee = format!(".{name}");
                if let Some(type_arguments) = type_arguments {
                    let types = self.items(*type_arguments)?;
                    let types: Option<Vec<String>> = types
                        .items
                        .iter()
                        .map(|item| self.item(item, shape))
                        .collect();
                    callee.push_str(&format!("::<{}>", types?.join(", ")));
                }
                self.call_arguments(*call, &callee, shape)?
            }
            Link::Comments { comments, .. } => self.comments(comments, shape.indentation()),
        };
        text.push_str(&"?".repeat(item.tries));
        Some(text)
    }

    /// `None` if a comment is where the layout has no place for it.
    fn read_chain(&self, node: Node<'t>) -> Option<Chain<'t>> {
        let mut links = Vec::new();
        let mut tries = 0;
        let mut node = node;
        while is_chain(node) {
            let mut link_node = node;
            let link = match node.kind() {
                "try_expression" => {
                    if node.children().any(Node::is_extra) {
                        return None;
                    }
                    tries += 1;
                    node = node.code_children().next()?;
                    continue;
                }
                "await_expression" => Link::Name("await"),
                "field_expression" => Link::Name(self.text(node.field("field")?)),
                _ => {
                    link_node = method_of(node)?;
                    let function = node.field("function")?;
                    if node
                        .children()
                        .chain(function.children())
                        .any(Node::is_extra)
                        && function.index() != link_node.index()
                        || node.children().any(Node::is_extra)
                    {
                        return None;
                    }
                    Link::Call {
                        name: self.text(link_node.field("field")?),
                        type_arguments: function.field("type_arguments"),
                        call: node,
                    }
                }
            };
            links.push(ChainItem { link, tries });
            tries = 0;
            let receiver = link_node.code_children().next()?;
            self.read_link_comments(link_node, receiver, &mut links)?;
            node = receiver;
        }
        links.reverse();
        Some(Chain {
            root: node,
            root_tries: tries,
            links,
        })
    }

    fn read_link_comments(
        &self,
        link: Node<'t>,
        receiver: Node<'t>,
        links: &mut Vec<ChainItem<'t>>,
    ) -> Option<()> {
        let dot = link.children().find(|child| child.kind() == ".")?;
        let comments: Vec<Node> = link.children().filter(|child| child.is_extra()).collect();
        let last = comments.last();
        if last.is_some_and(|last| last.start() > dot.start()) {
            return None;
        }
        let split = comments
            .iter()
            .position(|comment| self.breaks_between(receiver.end(), comment.start()) > 0)
            .unwrap_or(comments.len());
        let (ending, own_line) = comments.split_at(split);
        for (comments, ends_line) in [(own_line, false), (ending, true)] {
            if !comments.is_empty() {
                links.push(ChainItem {
                    link: Link::Comments {
                        comments: comments.to_vec(),
                        ends_line,
                    },
                    tries: 0,
                });
            }
        }
        Some(())
    }

    /// `text`, unless it has to fit and does not.
    pub fn checked(&self, text: String, shape: Shape) -> Option<String> {
        (shape.is_lenient || fits(&text, shape)).then_some(text)
    }
}

/// Whether `text`, the code of `node`, ends with a block that further code can follow.
fn is_block_like(node: Node, text: &str) -> bool {
    match node.kind() {
        "call_expression" | "macro_invocation" | "array_expression" | "struct_expression"
        | "while_expression" | "if_expression" | "block" | "unsafe_block" | "const_block"
        | "async_block" | "gen_block" | "loop_expression" | "for_expression" | "try_block"
        | "match_expression" => is_multi_line(text),
        "parenthesized_expression"
        | "binary_expression"
        | "unary_expression"
        | "closure_expression"
        | "try_expression" => node
            .code_children()
            .last()
            .is_some_and(|inner| is_block_like(inner, text)),
        "index_expression" => node
            .code_children()
            .next()
            .is_some_and(|inner| is_block_like(inner, text)),
        kind if kind.ends_with("string_literal") => {
            is_multi_line(text) && width(last_line(text).trim()) <= INDENT
        }
        _ => false,
    }
}
