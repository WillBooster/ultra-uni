use tree_sitter::{Node, Tree};

use crate::tree::walk;

// Use the grammar's token ranges to parse old statement and literal forms once more.
// Every substitution is the same byte length. Layout and verification both read
// the original source, including the exact bytes between backticks.
pub(super) fn legacy(source: &str, tree: &Tree) -> Option<Tree> {
    let mut code = source.to_owned();
    let mut opening = None;
    let mut integer_end = None;
    walk(tree.root_node(), |node, _| {
        if node.child_count() != 0 {
            return true;
        }
        let range = node.byte_range();
        let text = &source[range.clone()];
        if node.is_error() && text == "`" {
            backtick(&mut code, &mut opening, node.start_byte());
        } else if node.kind() == "identifier" && opening.is_none() {
            match text {
                "print" if starts_statement(node, source) => code.replace_range(range, "yield"),
                "exec" if starts_statement(node, source) => code.replace_range(range, "del "),
                "L" | "l" if integer_end == Some(range.start) => code.replace_range(range, "0"),
                _ => {}
            }
        }
        integer_end = (node.kind() == "integer").then_some(node.end_byte());
        false
    });
    if code == source {
        return None;
    }
    let (_, recovered) = super::parse("python", &code).ok()?;
    recovered.filter(|tree| !tree.root_node().has_error())
}

fn backtick(code: &mut String, opening: &mut Option<usize>, at: usize) {
    if let Some(start) = opening.take() {
        if !code[start..at].contains('\n') {
            code.replace_range(start..=at, &"x".repeat(at + 1 - start));
        }
    } else {
        *opening = Some(at);
    }
}

fn starts_statement(node: Node, source: &str) -> bool {
    let rest = &source[node.end_byte()..];
    if !rest.starts_with([' ', '\t'])
        || rest
            .trim_start_matches([' ', '\t'])
            .starts_with(['(', '=', '#', '\n'])
    {
        return false;
    }
    std::iter::successors(node.parent(), |node| node.parent())
        .take(4)
        .take_while(|outer| outer.start_byte() == node.start_byte())
        .any(|outer| outer.kind() == "expression_statement" || outer.is_error())
}
