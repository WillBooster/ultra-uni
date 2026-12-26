//! Decides which node prints each comment.

use std::collections::{HashMap, HashSet};

use super::LanguageFormatter;
use crate::syntax::{Node, SyntaxTree};

#[derive(Clone, Copy)]
pub enum Placement<'t> {
    /// Printed before the node.
    Leading(Node<'t>),
    /// Printed after the node.
    Trailing(Node<'t>),
    /// Printed by the node itself, with `Formatter::dangling_comments`.
    Dangling(Node<'t>),
}

/// A comment and the code around it.
#[derive(Clone, Copy)]
pub struct CommentContext<'t> {
    pub comment: Node<'t>,
    /// The node that has the comment as its child.
    pub enclosing: Node<'t>,
    /// The nearest siblings that `LanguageFormatter::is_attachable` accepts.
    pub preceding: Option<Node<'t>>,
    pub following: Option<Node<'t>>,
    /// Whether a token such as a comma separates the comment from `following`.
    pub precedes_token: bool,
    /// Whether a token separates it from `preceding`.
    pub follows_token: bool,
    /// Whether only whitespace and other comments precede the comment on its line.
    pub starts_line: bool,
    /// Whether only whitespace follows the comment on its line.
    pub ends_line: bool,
}

#[derive(Default)]
pub(super) struct Attached {
    pub leading: Vec<usize>,
    pub trailing: Vec<usize>,
    pub dangling: Vec<usize>,
}

/// What comes after a comment on its line.
#[derive(Clone, Copy)]
pub(super) struct LineEnd {
    /// Whether no code can follow the comment, or none does in the source.
    pub ends: bool,
    pub only_comments_follow: bool,
    /// Whether an operator or a closing bracket is beside the comment.
    pub is_inside_expression: bool,
}

pub(super) struct Comments<'t> {
    pub nodes: Vec<Node<'t>>,
    pub starts: Vec<usize>,
    pub lines: Vec<LineEnd>,
    pub attached: HashMap<usize, Attached>,
}

impl<'t> Comments<'t> {
    pub fn new(
        language: &dyn LanguageFormatter,
        tree: &'t SyntaxTree<'t>,
        layout_bytes: usize,
    ) -> Option<Self> {
        let nodes: Vec<Node> = tree
            .nodes()
            .filter(|&node| language.is_comment(node))
            .collect();
        // Contexts, placements, neighbor and attachment maps can add
        // about 144 bytes per comment to a comment-heavy JSONC layout.
        let estimate = layout_bytes.saturating_add(nodes.len().saturating_mul(144));
        if !crate::worker::has_room(estimate) {
            return None;
        }
        let contexts = contexts(language, tree, &nodes);
        let mut placements = Vec::with_capacity(contexts.len());
        let same = |a: Option<Node>, b: Option<Node>| a.map(Node::index) == b.map(Node::index);
        // Whether a line comment came earlier in the same gap between two nodes.
        let mut line_ended = false;
        for (index, context) in contexts.iter().enumerate() {
            line_ended &= index > 0 && same(contexts[index - 1].following, context.following);
            let chosen = language.place_comment(context);
            let mut placement = chosen.unwrap_or_else(|| default_placement(context));
            // The comment gets a line of its own, where it describes the code below.
            if line_ended
                && chosen.is_none()
                && let (Placement::Trailing(_), Some(following)) = (placement, context.following)
            {
                placement = Placement::Leading(following);
            }
            placements.push(placement);
            line_ended |= !language.is_block_comment(context.comment.text());
        }
        // Comments keep their order, so one that would go behind the next one goes beside it.
        for index in (1..placements.len()).rev() {
            let position = |index: usize| position(placements[index], nodes[index]);
            if position(index - 1) > position(index) {
                placements[index - 1] = placements[index];
            }
        }
        let lines = line_ends(language, tree, &contexts);
        drop(contexts);
        Some(Self {
            starts: nodes.iter().map(|node| node.start()).collect(),
            lines,
            nodes,
            attached: attach(placements, estimate)?,
        })
    }
}

fn attach(placements: Vec<Placement>, estimate: usize) -> Option<HashMap<usize, Attached>> {
    let mut attached: HashMap<usize, Attached> = HashMap::new();
    for (index, placement) in placements.into_iter().enumerate() {
        let (Placement::Leading(node) | Placement::Trailing(node) | Placement::Dangling(node)) =
            placement;
        let index_key = node.index();
        if attached.len() == attached.capacity() && !attached.contains_key(&index_key) {
            // A fresh table must coexist with the old one during growth.
            // Reserve three slots per target for doubling and bucket slack.
            let replacement = attached
                .len()
                .saturating_mul(3 * std::mem::size_of::<(usize, Attached)>());
            if !crate::worker::has_room(estimate.saturating_add(replacement)) {
                return None;
            }
        }
        let group = attached.entry(index_key).or_default();
        match placement {
            Placement::Leading(_) => group.leading.push(index),
            Placement::Trailing(_) => group.trailing.push(index),
            Placement::Dangling(_) => group.dangling.push(index),
        }
    }
    Some(attached)
}

/// Where `comment` goes in the source.
fn position(placement: Placement, comment: Node) -> usize {
    match placement {
        Placement::Leading(node) => node.start(),
        Placement::Trailing(node) => node.end(),
        Placement::Dangling(node) => comment.start().clamp(node.start(), node.end()),
    }
}

fn line_ends(
    language: &dyn LanguageFormatter,
    tree: &SyntaxTree,
    contexts: &[CommentContext],
) -> Vec<LineEnd> {
    let mut lines = Vec::with_capacity(contexts.len());
    // The start of the next comment, if nothing but comments follows on its line.
    let mut next = None;
    for context in contexts.iter().rev() {
        let comment = context.comment;
        let ends = context.ends_line
            || !language.is_block_comment(comment.text())
            || language.ends_line(context);
        let only_comments_follow =
            ends || next.is_some_and(|next| tree.source[comment.end()..next].trim().is_empty());
        next = only_comments_follow.then(|| comment.start());
        lines.push(LineEnd {
            ends,
            only_comments_follow,
            is_inside_expression: is_inside_expression(tree, context),
        });
    }
    lines.reverse();
    lines
}

/// Whether an operator is before or after the comment of `context`, or a closing bracket after it.
fn is_inside_expression(tree: &SyntaxTree, context: &CommentContext) -> bool {
    let comment = context.comment;
    let before = tree.source[..comment.start()].trim_end();
    // A colon before the comment ends a label.
    if context.follows_token && before.ends_with(|c| "?&|=<>+-*%.".contains(c)) {
        return true;
    }
    // Operands and selectors can start with the same characters, but they are named.
    let next = std::iter::successors(Some(comment), |node| node.parent())
        .find_map(|node| node.next_sibling());
    next.is_some_and(|next| {
        !next.is_named() && next.text().starts_with(|c| ")]?:&|=<>+-*%.".contains(c))
    })
}

/// The context of each of `comments`, which are in document order. Each parent's children are
/// visited once, so a long run of comments takes linear time.
fn contexts<'t>(
    language: &dyn LanguageFormatter,
    tree: &'t SyntaxTree<'t>,
    comments: &[Node<'t>],
) -> Vec<CommentContext<'t>> {
    let neighbors = neighbors(language, comments);
    // The end of the latest comment that starts its line.
    let mut line_start = None;
    comments
        .iter()
        .map(|&comment| {
            let (preceding, following, precedes_token, follows_token) =
                neighbors.get(&comment.index()).copied().unwrap_or_default();
            let before = tree.source[..comment.start()].trim_end_matches([' ', '\t']);
            let after = tree.source[comment.end()..].trim_start_matches([' ', '\t']);
            let starts_line =
                before.is_empty() || before.ends_with('\n') || line_start == Some(before.len());
            line_start = starts_line.then_some(comment.end());
            CommentContext {
                comment,
                enclosing: comment.parent().unwrap_or(comment),
                preceding,
                following,
                precedes_token,
                follows_token,
                starts_line,
                ends_line: after.is_empty()
                    || after.starts_with(['\n', '\r'])
                    // Some grammars end a line comment after its line break.
                    || comment.text().ends_with('\n'),
            }
        })
        .collect()
}

/// The attachable nodes before and after a comment, and whether tokens separate it from the latter
/// and from the former.
type Neighbors<'t> = (Option<Node<'t>>, Option<Node<'t>>, bool, bool);

fn neighbors<'t>(
    language: &dyn LanguageFormatter,
    comments: &[Node<'t>],
) -> HashMap<usize, Neighbors<'t>> {
    let mut neighbors = HashMap::with_capacity(comments.len());
    let mut visited = HashSet::new();
    let parents = comments
        .iter()
        .filter_map(|comment| comment.parent())
        .filter(|parent| visited.insert(parent.index()));
    for parent in parents {
        let mut preceding = None;
        // Comments whose following node is not known yet. A token came after the first ones.
        let mut waiting: Vec<usize> = Vec::new();
        let mut before_token = 0;
        let mut after_token = false;
        for child in parent.children() {
            if language.is_comment(child) {
                neighbors.insert(child.index(), (preceding, None, false, after_token));
                waiting.push(child.index());
            } else if language.is_attachable(child) {
                for (position, index) in waiting.drain(..).enumerate() {
                    let found = neighbors.get_mut(&index).expect("a waiting comment");
                    (found.1, found.2) = (Some(child), position < before_token);
                }
                after_token = false;
                before_token = 0;
                preceding = Some(child);
            } else {
                before_token = waiting.len();
                after_token = true;
            }
        }
    }
    neighbors
}

/// A comment on its own line describes the code below it, and one at the end of a line the code
/// before it. One in the middle of a line belongs to the code that it touches.
pub fn default_placement<'t>(context: &CommentContext<'t>) -> Placement<'t> {
    let leading = context.following.map(Placement::Leading);
    let trailing = context.preceding.map(Placement::Trailing);
    let preferred = if !context.starts_line && (context.ends_line || context.precedes_token) {
        trailing.or(leading)
    } else {
        leading.or(trailing)
    };
    preferred.unwrap_or(Placement::Dangling(context.enclosing))
}
