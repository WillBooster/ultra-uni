use tree_sitter::{Node, Tree};

use crate::tree::walk;

// Use the grammar's token ranges to parse old statement and literal forms once more.
// Every substitution is the same byte length. Layout and verification both read
// the original source, including the exact bytes between backticks.
pub(super) fn legacy(source: &str, tree: &Tree) -> Option<Tree> {
    let mut code = source.to_owned();
    let mut opening = None;
    let mut previous: Option<Node> = None;
    let mut parameters = Parameters::default();
    walk(tree.root_node(), |node, _| {
        if node.child_count() != 0 {
            return true;
        }
        if node.is_missing() {
            return false;
        }
        parameters.visit(node, previous, &mut code);
        if node.is_error() && &source[node.byte_range()] == "`" {
            backtick(&mut code, &mut opening, node.start_byte());
        } else if opening.is_none()
            && let Some(replacement) = substitution(previous, node, source)
        {
            code.replace_range(node.byte_range(), replacement);
        }
        previous = Some(node);
        false
    });
    if code == source {
        return None;
    }
    let (_, recovered) = super::parse("python", &code).ok()?;
    recovered.filter(|tree| !tree.root_node().has_error())
}

fn substitution(previous: Option<Node>, node: Node, source: &str) -> Option<&'static str> {
    let adjacent = |kind: &str| {
        previous.is_some_and(|token| token.kind() == kind && token.end_byte() == node.start_byte())
    };
    match (node.kind(), &source[node.byte_range()]) {
        ("identifier", "print") if starts_statement(previous, node, source) => Some("yield"),
        ("identifier", "exec") if starts_statement(previous, node, source) => Some("del "),
        ("identifier", "L" | "l") if adjacent("integer") => Some("0"),
        ("raise", _) if has_rejected_comma(node) => Some("yield"),
        ("<", _) if source[node.end_byte()..].starts_with('>') => Some("!"),
        (">", _) if adjacent("<") => Some("="),
        _ => None,
    }
}

fn has_rejected_comma(keyword: Node) -> bool {
    let Some(statement) = keyword
        .parent()
        .filter(|parent| parent.kind() == "raise_statement")
    else {
        return false;
    };
    // The extra operand can be rejected either within or just after the statement.
    statement
        .children(&mut statement.walk())
        .chain(statement.next_sibling())
        .filter(|node| node.is_error())
        .any(|error| {
            error
                .children(&mut error.walk())
                .any(|token| token.kind() == ",")
        })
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

fn starts_statement(previous: Option<Node>, node: Node, source: &str) -> bool {
    // An error can cover several statements or hide the first operand in a call.
    // Find the boundary in the token stream, independent of those wrappers.
    if let Some(token) = previous
        && !matches!(token.kind(), ":" | ";")
        && (token.kind() == "line_continuation"
            || token.end_position().row == node.start_position().row)
    {
        return false;
    }
    let rest = &source[node.end_byte()..];
    rest.starts_with([' ', '\t'])
        && !rest
            .trim_start_matches([' ', '\t'])
            .starts_with(['(', '=', '#', '\n', '>'])
}

// Rejected unpacking parameters can split a signature among several error nodes.
// Match their delimiters in the grammar's tokens, treating each binding as one name.
#[derive(Default)]
struct Parameters {
    after_def: bool,
    depth: usize,
    binding: Option<usize>,
}

impl Parameters {
    fn visit(&mut self, node: Node, previous: Option<Node>, code: &mut String) {
        match node.kind() {
            "def" | "lambda" => {
                let after_def = node.kind() == "def";
                *self = Self {
                    after_def,
                    depth: usize::from(!after_def),
                    binding: None,
                }
            }
            ":" if self.depth == 1 => self.depth = 0,
            "(" if self.after_def => {
                self.after_def = false;
                self.depth = 1;
            }
            _ if self.depth == 0 => {}
            "(" | "[" | "{" => {
                if self.depth == 1
                    && node.kind() == "("
                    && previous.is_some_and(|token| matches!(token.kind(), "(" | "," | "lambda"))
                {
                    self.binding = Some(node.start_byte());
                }
                self.depth += 1;
            }
            ")" | "]" | "}" => {
                self.depth -= 1;
                if self.depth == 1
                    && let Some(start) = self.binding.take()
                {
                    let end = node.end_byte();
                    code.replace_range(start..end, &"x".repeat(end - start));
                }
            }
            "identifier" | "," => {}
            _ => self.binding = None,
        }
    }
}
