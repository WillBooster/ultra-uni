use tree_sitter::{Node, Tree, TreeCursor};

/// A grammar symbol or an interned name has one spelling within a single tree.
pub(crate) struct KindCache<T>(Vec<Option<T>>);

impl<T: Copy> KindCache<T> {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn get(&mut self, id: u16, classify: impl FnOnce() -> T) -> T {
        // Tree-sitter reserves the largest symbol ID for ERROR.
        if id == u16::MAX {
            return classify();
        }
        let index = usize::from(id);
        if self.0.len() <= index {
            self.0.resize(index + 1, None);
        }
        *self.0[index].get_or_insert_with(classify)
    }
}

/// Visits `root` and its descendants as `walk_cursor` does.
pub fn walk<'tree>(root: Node<'tree>, mut visit: impl FnMut(Node<'tree>, usize) -> bool) {
    walk_cursor(root, |cursor, depth| visit(cursor.node(), depth));
}

/// Visits `root` and its descendants in preorder, descending into a node's children only when
/// `visit` returns `true`. It iterates instead of recursing because deeply nested input would
/// otherwise overflow the wasm stack, and a trap leaves the instance unusable for later calls.
pub fn walk_cursor<'tree>(
    root: Node<'tree>,
    mut visit: impl FnMut(&TreeCursor<'tree>, usize) -> bool,
) {
    let mut cursor = root.walk();
    let mut depth = 0;
    loop {
        if visit(&cursor, depth) && cursor.goto_first_child() {
            depth += 1;
            continue;
        }
        loop {
            if depth == 0 {
                return;
            }
            if cursor.goto_next_sibling() {
                break;
            }
            cursor.goto_parent();
            depth -= 1;
        }
    }
}

/// The nearest later sibling that is not an extra such as a comment, which is not code.
pub fn next_code_sibling(node: Node) -> Option<Node> {
    std::iter::successors(node.next_sibling(), Node::next_sibling)
        .find(|sibling| !sibling.is_extra())
}

/// The first named child that is not an extra such as a comment, which is not code.
pub fn first_code_child(node: Node) -> Option<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|child| !child.is_extra())
}

/// The named children that are not extras.
pub fn code_children(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !child.is_extra())
        .collect()
}

/// A preorder sequence with child counts identifies the whole ordered tree.
/// Keeping this instead of a Tree lets us free its arena before reparsing.
pub struct Structure(Vec<Shape>);

#[derive(PartialEq, Eq)]
struct Shape {
    kind: u16,
    children: u32,
    missing: bool,
    has_error: bool,
}

impl Structure {
    pub fn new(tree: &Tree) -> Self {
        let root = tree.root_node();
        let mut nodes = Vec::with_capacity(root.descendant_count());
        walk(root, |node, _| {
            nodes.push(Shape::of(node));
            true
        });
        Self(nodes)
    }

    pub fn matches(&self, other: &Tree) -> bool {
        let mut expected = self.0.iter();
        let mut matches = true;
        walk(other.root_node(), |node, _| {
            matches = matches && expected.next() == Some(&Shape::of(node));
            matches
        });
        matches && expected.next().is_none()
    }
}

impl Shape {
    fn of(node: Node) -> Self {
        Self {
            kind: node.kind_id(),
            children: node.child_count(),
            missing: node.is_missing(),
            has_error: node.has_error(),
        }
    }
}

/// The expression in parentheses, a cast, or an assertion, which has the same value.
pub fn wrapped_value(node: Node) -> Option<Node> {
    match node.kind() {
        // TypeScript's `<T>value`.
        "type_assertion" => code_children(node).last().copied(),
        "parenthesized_expression"
        | "parenthesized_statements"
        | "parens"
        | "as_expression"
        | "cast_expression"
        | "named_cast_expression"
        | "type_cast_expression"
        | "non_null_expression"
        | "null_assertion_expression"
        | "satisfies_expression" => node
            .child_by_field_name("value")
            .or_else(|| first_code_child(node)),
        // C#'s `a!` and Kotlin's `a!!`.
        "postfix_unary_expression" | "unary_expression" => node
            .child(node.child_count().checked_sub(1)? as u32)
            .filter(|operator| matches!(operator.kind(), "!" | "!!"))
            .and_then(|_| first_code_child(node)),
        _ => None,
    }
}
