//! One syntax tree for every formatter, built from a Tree-sitter grammar or another parser.
//!
//! Parent and next-sibling lookups take constant time. Finding the previous sibling takes one
//! step per edge up from its last descendant in preorder.

pub mod css;
pub mod graphql;
pub mod json;
pub mod markdown;
pub mod yaml;

use std::{cell::RefCell, collections::HashMap, ops::Range};

use tree_sitter::Tree;

use crate::paged::Paged;

pub struct SyntaxTree<'t> {
    pub source: &'t str,
    nodes: Paged<NodeData>,
    /// The distinct kinds and field names, which nodes refer to by position.
    names: Vec<&'t str>,
    pub errors: Vec<SyntaxError>,
    /// The answers of [`Node::first_answer`].
    answers: RefCell<HashMap<(&'static str, u32), bool>>,
}

pub struct SyntaxError {
    pub range: Range<usize>,
    pub message: String,
    /// Whether the parser still understood the code, as with a comment in JSON. Formatting
    /// proceeds past such an error.
    pub tolerated: bool,
}

/// Kept small, because data files have a node for every few bytes and a Worker has little memory.
struct NodeData {
    kind: u16,
    field: u16,
    start: u32,
    /// Its highest bit tells whether the node is named.
    end: u32,
    /// Its highest bit tells whether the node is an extra.
    parent: u32,
    /// The index after the last descendant.
    subtree_end: u32,
}

const FLAG: u32 = 1 << 31;
const NO_PARENT: u32 = FLAG - 1;
const NO_FIELD: u16 = u16::MAX;

#[derive(Clone, Copy)]
pub struct Node<'t> {
    tree: &'t SyntaxTree<'t>,
    index: u32,
}

impl<'t> SyntaxTree<'t> {
    /// `source` is the text that `tree` was parsed from.
    pub fn from_tree_sitter(source: &'t str, tree: &'t Tree) -> Self {
        let mut builder = TreeBuilder::new(source);
        let mut cursor = tree.walk();
        loop {
            let node = cursor.node();
            builder.open_grammar_node(node, cursor.field_name());
            if cursor.goto_first_child() {
                continue;
            }
            builder.close(node.end_byte());
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return builder.finish();
                }
                builder.close(cursor.node().end_byte());
            }
        }
    }

    pub fn root(&'t self) -> Node<'t> {
        self.node(0)
    }

    pub fn node(&'t self, index: usize) -> Node<'t> {
        Node {
            tree: self,
            index: index as u32,
        }
    }

    /// Every node in preorder.
    pub fn nodes(&'t self) -> impl Iterator<Item = Node<'t>> {
        (0..self.nodes.len()).map(|index| self.node(index))
    }

    /// The first position of a node that starts at or after `offset`.
    pub fn first_node_at(&self, offset: usize) -> usize {
        self.nodes
            .partition_point(|node| (node.start as usize) < offset)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn is_formattable(&self) -> bool {
        self.errors.iter().all(|error| error.tolerated)
    }

    pub fn to_sexp(&'t self) -> String {
        let mut text = String::new();
        let mut ends: Vec<u32> = Vec::new();
        for node in self.nodes().filter(|node| node.is_named()) {
            while ends.last().is_some_and(|&end| end <= node.index) {
                ends.pop();
                text.push(')');
            }
            if !text.is_empty() {
                text.push(' ');
            }
            if let Some(field) = node.field_name() {
                text.push_str(field);
                text.push_str(": ");
            }
            text.push('(');
            text.push_str(node.kind());
            ends.push(node.data().subtree_end);
        }
        text.extend(ends.iter().map(|_| ')'));
        text
    }
}

impl<'t> Node<'t> {
    fn data(self) -> &'t NodeData {
        &self.tree.nodes[self.index as usize]
    }

    /// The node at a preorder position of the same tree.
    pub fn at_index(self, index: usize) -> Self {
        self.at(index as u32)
    }

    fn at(self, index: u32) -> Self {
        Self {
            tree: self.tree,
            index,
        }
    }

    /// The first answer to `question` that `own_answer` gives for this node or the ones that
    /// follow it by `next`, or `false`. Answers are kept, so each node is asked once, however many
    /// nodes lead to it.
    pub fn first_answer(
        self,
        question: &'static str,
        next: impl Fn(Self) -> Option<Self>,
        own_answer: impl Fn(Self) -> Option<bool>,
    ) -> bool {
        let mut path = Vec::new();
        let mut current = Some(self);
        let answer = loop {
            let Some(node) = current else { break false };
            let known = self
                .tree
                .answers
                .borrow()
                .get(&(question, node.index))
                .copied();
            if let Some(answer) = known {
                break answer;
            }
            path.push(node.index);
            if let Some(answer) = own_answer(node) {
                break answer;
            }
            current = next(node);
        };
        let answers = path.into_iter().map(|index| ((question, index), answer));
        self.tree.answers.borrow_mut().extend(answers);
        answer
    }

    fn parent_index(self) -> u32 {
        self.data().parent & !FLAG
    }

    /// The node's preorder position.
    pub fn index(self) -> usize {
        self.index as usize
    }

    /// The preorder position after the node's last descendant.
    pub fn subtree_end(self) -> usize {
        self.data().subtree_end as usize
    }

    pub fn kind(self) -> &'t str {
        self.tree.names[usize::from(self.data().kind)]
    }

    pub fn is_named(self) -> bool {
        self.data().end & FLAG != 0
    }

    /// Whether the grammar allows the node anywhere, as it does comments.
    pub fn is_extra(self) -> bool {
        self.data().parent & FLAG != 0
    }

    pub fn start(self) -> usize {
        self.data().start as usize
    }

    pub fn end(self) -> usize {
        (self.data().end & !FLAG) as usize
    }

    pub fn range(self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn text(self) -> &'t str {
        &self.tree.source[self.range()]
    }

    /// The source of the whole tree.
    pub fn source(self) -> &'t str {
        self.tree.source
    }

    /// The field of its parent that the node fills.
    pub fn field_name(self) -> Option<&'t str> {
        self.tree.names.get(usize::from(self.data().field)).copied()
    }

    /// The first child that fills `field`.
    pub fn field(self, field: &str) -> Option<Self> {
        self.children()
            .find(|child| child.field_name() == Some(field))
    }

    pub fn parent(self) -> Option<Self> {
        let parent = self.parent_index();
        (parent != NO_PARENT).then(|| self.at(parent))
    }

    pub fn children(self) -> impl Iterator<Item = Self> {
        std::iter::successors(self.first_child(), |child| child.next_sibling())
    }

    /// Named children other than extras such as comments.
    pub fn code_children(self) -> impl Iterator<Item = Self> {
        self.children()
            .filter(|child| child.is_named() && !child.is_extra())
    }

    pub fn first_child(self) -> Option<Self> {
        (self.data().subtree_end > self.index + 1).then(|| self.at(self.index + 1))
    }

    /// The node before this one in preorder: the parent, or the end of the previous sibling.
    pub fn previous(self) -> Option<Self> {
        (self.index > 0).then(|| self.at(self.index - 1))
    }

    pub fn next_sibling(self) -> Option<Self> {
        let next = self.data().subtree_end;
        ((next as usize) < self.tree.len() && self.at(next).parent_index() == self.parent_index())
            .then(|| self.at(next))
    }

    pub fn previous_sibling(self) -> Option<Self> {
        let parent = self.parent()?;
        let last = self.at(self.index - 1);
        std::iter::successors(Some(last), |node| node.parent())
            .take_while(|node| node.index > parent.index)
            .last()
    }
}

/// Builds a tree in preorder: `open` a node, add its children, then `close` it.
pub struct TreeBuilder<'t> {
    tree: SyntaxTree<'t>,
    open: Vec<u32>,
    names: HashMap<&'t str, u16>,
    cancelled: bool,
}

impl<'t> TreeBuilder<'t> {
    pub fn new(source: &'t str) -> Self {
        assert!(source.len() < FLAG as usize, "the source is under 2 GiB");
        Self {
            tree: SyntaxTree {
                source,
                nodes: Paged::default(),
                names: Vec::new(),
                errors: Vec::new(),
                answers: RefCell::default(),
            },
            open: Vec::new(),
            names: HashMap::new(),
            cancelled: false,
        }
    }

    pub fn open(&mut self, kind: &'t str, start: usize) {
        self.open_node(kind, start, true);
    }

    fn open_grammar_node(&mut self, node: tree_sitter::Node<'t>, field: Option<&'t str>) {
        self.open_node(node.kind(), node.start_byte(), node.is_named());
        if let Some(field) = field {
            self.set_field(field);
        }
        if node.is_extra() {
            self.set_extra();
        }
        if node.is_error() {
            let message = "Unexpected syntax".to_owned();
            self.error(node.byte_range(), message, false);
        } else if node.is_missing() {
            let message = format!("Missing {}", node.kind());
            self.error(node.byte_range(), message, false);
        }
    }

    fn open_node(&mut self, kind: &'t str, start: usize, named: bool) {
        let index = self.tree.nodes.len() as u32;
        if self.cancelled || index != 0 && index.is_multiple_of(2048) && !self.can_grow() {
            // Some parsers also use the builder's open depth to limit nesting.
            self.cancelled = true;
            self.open.push(NO_PARENT);
            return;
        }
        let kind = self.name(kind);
        let node = NodeData {
            kind,
            field: NO_FIELD,
            start: start as u32,
            end: if named { FLAG } else { 0 },
            parent: self.open.last().copied().unwrap_or(NO_PARENT),
            subtree_end: index + 1,
        };
        self.tree.nodes.push(node);
        self.open.push(index);
    }

    fn can_grow(&self) -> bool {
        // Growing a deep open stack can require both allocations at once.
        // The caller can still hold the input in JS as the tree grows.
        let next_stack = self
            .open
            .capacity()
            .saturating_mul(2 * std::mem::size_of::<u32>());
        crate::worker::has_room(next_stack.saturating_add(self.tree.source.len()))
    }

    fn name(&mut self, name: &'t str) -> u16 {
        *self.names.entry(name).or_insert_with(|| {
            let position = self.tree.names.len() as u16;
            self.tree.names.push(name);
            position
        })
    }

    pub fn close(&mut self, end: usize) {
        let index = self.open.pop().expect("a node is open");
        if self.cancelled {
            return;
        }
        let subtree_end = self.tree.nodes.len() as u32;
        let data = &mut self.tree.nodes[index as usize];
        data.end |= end as u32;
        data.subtree_end = subtree_end;
    }

    pub fn leaf(&mut self, kind: &'t str, range: Range<usize>) {
        self.open(kind, range.start);
        self.close(range.end);
    }

    /// Names the field that the latest node fills.
    pub fn set_field(&mut self, field: &'t str) {
        if self.cancelled {
            return;
        }
        let field = self.name(field);
        self.latest().field = field;
    }

    fn set_extra(&mut self) {
        if self.cancelled {
            return;
        }
        self.latest().parent |= FLAG;
    }

    fn latest(&mut self) -> &mut NodeData {
        self.tree.nodes.last_mut().expect("a node was added")
    }

    /// A token whose kind is its text, such as punctuation.
    pub fn token(&mut self, range: Range<usize>) {
        let kind = &self.tree.source[range.clone()];
        self.open_node(kind, range.start, false);
        self.close(range.end);
    }

    pub fn comment(&mut self, range: Range<usize>) {
        self.leaf("comment", range);
        self.set_extra();
    }

    pub fn error(&mut self, range: Range<usize>, message: String, tolerated: bool) {
        if self.cancelled
            || !crate::worker::can_collect(&self.tree.errors)
            || self.tree.errors.len().is_multiple_of(2048) && !self.can_grow()
        {
            self.cancelled = true;
            return;
        }
        self.tree.errors.push(SyntaxError {
            range,
            message,
            tolerated,
        });
    }

    pub fn finish(self) -> SyntaxTree<'t> {
        if self.cancelled {
            let mut stopped = Self::new(self.tree.source);
            stopped.leaf("ERROR", 0..self.tree.source.len());
            stopped.tree.errors.push(SyntaxError {
                range: 0..0,
                message: crate::worker::ERROR.to_owned(),
                tolerated: false,
            });
            return stopped.tree;
        }
        debug_assert!(self.open.is_empty(), "every node is closed");
        self.tree
    }
}
