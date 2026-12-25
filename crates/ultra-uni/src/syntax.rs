//! One syntax tree for every formatter, whichever parser produced it: a tree-sitter grammar or a
//! hand-written parser for a language without one.
//!
//! Nodes are stored in preorder, so following a parent or a sibling takes constant time, unlike
//! `tree_sitter::Node`, which searches from the root.

pub mod json;

use std::ops::Range;

use tree_sitter::Tree;

pub struct SyntaxTree<'t> {
    pub source: &'t str,
    nodes: Vec<NodeData<'t>>,
    pub errors: Vec<SyntaxError>,
}

pub struct SyntaxError {
    pub range: Range<usize>,
    pub message: String,
    /// Whether the parser still understood the code, as with a comment in JSON. Formatting
    /// proceeds past such an error.
    pub tolerated: bool,
}

struct NodeData<'t> {
    kind: &'t str,
    field: Option<&'t str>,
    start: u32,
    end: u32,
    parent: u32,
    previous: u32,
    /// The index after the last descendant.
    subtree_end: u32,
    named: bool,
    extra: bool,
}

const NONE: u32 = u32::MAX;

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
            builder.open_node(node.kind(), node.start_byte(), node.is_named());
            let data = builder.tree.nodes.last_mut().expect("a node was opened");
            data.field = cursor.field_name();
            data.extra = node.is_extra();
            if node.is_error() || node.is_missing() {
                let message = if node.is_error() {
                    "Unexpected syntax".to_owned()
                } else {
                    format!("Missing {}", node.kind())
                };
                builder.error(node.byte_range(), message, false);
            }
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
    fn data(self) -> &'t NodeData<'t> {
        &self.tree.nodes[self.index as usize]
    }

    fn at(self, index: u32) -> Option<Self> {
        (index != NONE).then_some(Self {
            tree: self.tree,
            index,
        })
    }

    /// The node's preorder position.
    pub fn index(self) -> usize {
        self.index as usize
    }

    pub fn kind(self) -> &'t str {
        self.data().kind
    }

    pub fn is_named(self) -> bool {
        self.data().named
    }

    /// Whether the grammar allows the node anywhere, as it does comments.
    pub fn is_extra(self) -> bool {
        self.data().extra
    }

    pub fn start(self) -> usize {
        self.data().start as usize
    }

    pub fn end(self) -> usize {
        self.data().end as usize
    }

    pub fn range(self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn text(self) -> &'t str {
        &self.tree.source[self.range()]
    }

    /// The field of its parent that the node fills.
    pub fn field_name(self) -> Option<&'t str> {
        self.data().field
    }

    /// The first child that fills `field`.
    pub fn field(self, field: &str) -> Option<Self> {
        self.children()
            .find(|child| child.field_name() == Some(field))
    }

    pub fn parent(self) -> Option<Self> {
        self.at(self.data().parent)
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
        (self.data().subtree_end > self.index + 1)
            .then(|| self.at(self.index + 1))
            .flatten()
    }

    pub fn next_sibling(self) -> Option<Self> {
        let next = self.data().subtree_end;
        let data = self.tree.nodes.get(next as usize)?;
        (data.parent == self.data().parent)
            .then(|| self.at(next))
            .flatten()
    }

    pub fn previous_sibling(self) -> Option<Self> {
        self.at(self.data().previous)
    }
}

/// Builds a tree in preorder: `open` a node, add its children, then `close` it.
pub struct TreeBuilder<'t> {
    tree: SyntaxTree<'t>,
    /// Open nodes, each with its latest child.
    open: Vec<(u32, u32)>,
}

impl<'t> TreeBuilder<'t> {
    pub fn new(source: &'t str) -> Self {
        assert!(u32::try_from(source.len()).is_ok(), "source over 4 GiB");
        Self {
            tree: SyntaxTree {
                source,
                nodes: Vec::new(),
                errors: Vec::new(),
            },
            open: Vec::new(),
        }
    }

    pub fn open(&mut self, kind: &'t str, start: usize) {
        self.open_node(kind, start, true);
    }

    fn open_node(&mut self, kind: &'t str, start: usize, named: bool) {
        let index = self.tree.nodes.len() as u32;
        let (parent, previous) = match self.open.last_mut() {
            Some((parent, latest)) => (*parent, std::mem::replace(latest, index)),
            None => (NONE, NONE),
        };
        self.tree.nodes.push(NodeData {
            kind,
            field: None,
            start: start as u32,
            end: start as u32,
            parent,
            previous,
            subtree_end: index + 1,
            named,
            extra: false,
        });
        self.open.push((index, NONE));
    }

    pub fn close(&mut self, end: usize) {
        let (index, _) = self.open.pop().expect("a node is open");
        let subtree_end = self.tree.nodes.len() as u32;
        let data = &mut self.tree.nodes[index as usize];
        data.end = end as u32;
        data.subtree_end = subtree_end;
    }

    pub fn leaf(&mut self, kind: &'t str, range: Range<usize>) {
        self.open(kind, range.start);
        self.close(range.end);
    }

    /// Names the field that the latest node fills.
    pub fn set_field(&mut self, field: &'t str) {
        let data = self.tree.nodes.last_mut().expect("a node was added");
        data.field = Some(field);
    }

    /// A token whose kind is its text, such as punctuation.
    pub fn token(&mut self, range: Range<usize>) {
        let kind = &self.tree.source[range.clone()];
        self.open_node(kind, range.start, false);
        self.close(range.end);
    }

    pub fn comment(&mut self, range: Range<usize>) {
        self.leaf("comment", range);
        self.tree
            .nodes
            .last_mut()
            .expect("a comment was added")
            .extra = true;
    }

    pub fn error(&mut self, range: Range<usize>, message: String, tolerated: bool) {
        self.tree.errors.push(SyntaxError {
            range,
            message,
            tolerated,
        });
    }

    pub fn finish(self) -> SyntaxTree<'t> {
        debug_assert!(self.open.is_empty(), "every node is closed");
        self.tree
    }
}
