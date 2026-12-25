use tree_sitter::{Node, Tree, TreeCursor};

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

/// The nearest earlier sibling that is not an extra such as a comment, which is not code.
pub fn prev_code_sibling(node: Node) -> Option<Node> {
    std::iter::successors(node.prev_sibling(), Node::prev_sibling)
        .find(|sibling| !sibling.is_extra())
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

pub fn same_structure(before: &Tree, after: &Tree) -> bool {
    let mut a = before.walk();
    let mut b = after.walk();
    loop {
        let left = a.node();
        let right = b.node();
        if left.kind_id() != right.kind_id()
            || left.child_count() != right.child_count()
            || left.is_missing() != right.is_missing()
            || left.has_error() != right.has_error()
        {
            return false;
        }
        if a.goto_first_child() {
            b.goto_first_child();
            continue;
        }
        while !a.goto_next_sibling() {
            if !a.goto_parent() {
                return true;
            }
            b.goto_parent();
        }
        b.goto_next_sibling();
    }
}
