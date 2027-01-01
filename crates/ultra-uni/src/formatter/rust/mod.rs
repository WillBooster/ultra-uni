//! Lays out Rust like rustfmt's default style, edition 2024.
//!
//! Each kind of code has a function that writes it into a [`Shape`]. Without a layout that fits,
//! the function returns `None` and the code around it takes another layout.

mod attributes;
mod blocks;
mod calls;
mod chains;
mod closures;
mod comments;
mod control;
mod expressions;
mod items;
mod lists;
mod macros;
mod pairs;
mod patterns;
mod shape;
mod text;
mod types;
mod verify;

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use self::shape::Shape;
use super::{MAX_DEPTH, Rejection};
use crate::syntax::{Node, SyntaxTree};

/// The line width of rustfmt.
const LINE_WIDTH: usize = 100;

/// How many bytes the layouts of a statement may have together for each byte of its source. Nested
/// code has a layout for each indentation that the code around it can give it, so that deeply
/// nested code would take much more time and memory than its size suggests.
const WORK_PER_BYTE: usize = 2000;
/// The same limit for long statements, which would otherwise not leave enough memory.
const WORK_OF_LONG: usize = 32 << 20;
const WORK_PER_BYTE_OF_LONG: usize = 50;
/// Code that starts further to the right stays as written, because no layout fits there.
pub const MAX_INDENTATION: usize = 2 * LINE_WIDTH;
/// What a layout costs besides its bytes.
const STEP: usize = 100;

// A file of small functions used 79 MiB of Wasm memory at 311k nodes and
// 104 MiB at 467k. The Worker also needs room for the host and the caller.
const WASM_NODE_LIMIT: usize = 320_000;

pub(super) fn format(source: &str, tree: Option<&tree_sitter::Tree>) -> Result<String, Rejection> {
    let parsed;
    let tree = match tree {
        Some(tree) => tree,
        None => {
            parsed = crate::parse::parse("rust", source)
                .map_err(Rejection::ParseFailed)?
                .1
                .ok_or(Rejection::SyntaxError)?;
            &parsed
        }
    };
    if super::layout_too_large(WASM_NODE_LIMIT, tree.root_node().descendant_count()) {
        return Err(Rejection::TooLarge);
    }
    let input = SyntaxTree::from_tree_sitter(source, tree);
    if !input.is_formattable() {
        return Err(Rejection::SyntaxError);
    }
    if attributes::skips_file(input.root()) || exceeds_depth(&input) {
        return Ok(source.to_owned());
    }
    let mut output = {
        let layout = Layout::new(source, &input);
        let text = layout.file(input.root());
        if let Some(failure) = layout.failure.into_inner() {
            return Err(failure);
        }
        text
    };
    if source.starts_with('\u{feff}') && !output.starts_with('\u{feff}') {
        output.insert(0, '\u{feff}');
    }
    if output != source {
        super::with_syntax("rust", &output, |tree| verify::same_program(&input, tree))?;
    }
    Ok(output)
}

// Some recursive shapes, including generic parameters and match patterns, are
// built without going through the expression cache.
fn exceeds_depth(tree: &SyntaxTree) -> bool {
    let mut ends = Vec::new();
    for node in tree.nodes() {
        while ends.pop_if(|&mut end| end <= node.index()).is_some() {}
        if ends.len() >= MAX_DEPTH as usize {
            return true;
        }
        ends.push(node.subtree_end());
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Context {
    Expression { is_statement: bool },
    Attribute,
}

type Key = (usize, Shape, Context, bool);

pub struct Layout<'t> {
    source: &'t str,
    tree: &'t SyntaxTree<'t>,
    memo: RefCell<HashMap<Key, Option<Rc<str>>>>,
    has_one_line_chains: Cell<bool>,
    depth: Cell<u32>,
    /// What the layouts of the current statement may still take. `None` after they took too much.
    budget: Cell<Option<usize>>,
    failure: OnceCell<Rejection>,
}

impl<'t> Layout<'t> {
    fn new(source: &'t str, tree: &'t SyntaxTree<'t>) -> Self {
        Self {
            source,
            tree,
            memo: RefCell::default(),
            has_one_line_chains: Cell::new(false),
            depth: Cell::new(0),
            budget: Cell::new(Some(usize::MAX)),
            failure: OnceCell::new(),
        }
    }

    /// An expression, a type, or a pattern.
    pub fn node(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        self.node_as(node, shape, false)
    }

    /// An expression that is a statement, whose blocks have lines of their own.
    pub fn statement_expression(&self, node: Node<'t>, shape: Shape) -> Option<String> {
        self.node_as(node, shape, true)
    }

    fn node_as(&self, node: Node<'t>, shape: Shape, is_statement: bool) -> Option<String> {
        if let Some(leaf) = self.leaf(node, shape) {
            return leaf;
        }
        if shape.is_lenient {
            let strict = self.node_as(node, shape.lenient(false), is_statement);
            if strict.is_some() {
                return strict;
            }
        }
        self.cached(node, shape, Context::Expression { is_statement }, || {
            self.expression(node, shape, is_statement)
        })
    }

    fn cached(
        &self,
        node: Node<'t>,
        shape: Shape,
        context: Context,
        format: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        let key = (node.index(), shape, context, self.has_one_line_chains.get());
        if let Some(text) = self.memo.borrow().get(&key) {
            return text.as_deref().map(str::to_owned);
        }
        if self.depth.get() >= MAX_DEPTH {
            self.failure.get_or_init(|| Rejection::TooDeep);
        } else if shape.indentation() > MAX_INDENTATION {
            self.budget.set(None);
        }
        if self.failure.get().is_some() || self.budget.get().is_none() {
            return None;
        }
        self.depth.set(self.depth.get() + 1);
        let text = format();
        self.depth.set(self.depth.get() - 1);
        let work = STEP + text.as_ref().map_or(0, String::len);
        let budget = self
            .budget
            .get()
            .and_then(|budget| budget.checked_sub(work));
        self.budget.set(budget);
        self.memo
            .borrow_mut()
            .insert(key, text.as_deref().map(Rc::from));
        text
    }

    /// The layout of code that stays as written if it has none.
    pub fn unit(
        &self,
        nodes: &[Node<'t>],
        shape: Shape,
        format: impl Fn(Shape) -> Option<String>,
    ) -> Option<String> {
        format(shape.lenient(false))
            .or_else(|| format(shape.lenient(true)))
            .or_else(|| Some(self.verbatim(nodes, shape.indentation())))
    }

    /// Lays out a statement or an item. `None` if it is nested so deeply that it stays as written.
    pub fn within_budget(
        &self,
        node: Node<'t>,
        shape: Shape,
        format: impl FnOnce() -> String,
    ) -> Option<String> {
        if shape.indentation() > MAX_INDENTATION {
            return None;
        }
        if self.depth.get() > 0 {
            // The code around it has the budget, and can need the layouts again.
            return Some(format());
        }
        let length = node.end() - node.start();
        let work = WORK_PER_BYTE
            .saturating_mul(length)
            .min(WORK_OF_LONG.saturating_add(WORK_PER_BYTE_OF_LONG.saturating_mul(length)));
        let outer = self.budget.replace(Some(work));
        let text = format();
        self.memo.borrow_mut().clear();
        self.budget.replace(outer).map(|_| text)
    }

    pub fn has_one_line_chains(&self) -> bool {
        self.has_one_line_chains.get()
    }

    pub fn with_one_line_chains<T>(&self, only: bool, format: impl FnOnce() -> T) -> T {
        let before = self.has_one_line_chains.replace(only);
        let result = format();
        self.has_one_line_chains.set(before);
        result
    }
}
