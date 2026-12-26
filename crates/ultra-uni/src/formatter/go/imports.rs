//! Sorts imports.
//!
//! The order has no effect on the program: packages are initialized in the order of their paths.

use super::statements::{has_token, parts};
use crate::syntax::{Node, SyntaxTree};

struct Import<'a> {
    line: &'a str,
    path: &'a str,
    name: &'a str,
    comment: &'a str,
}

/// The laid out code with each block of imports sorted, or `None` if all are. A blank line or a
/// comment on a line of its own ends a block.
// code-gauge-allow functionCognitiveComplexity -- one pass over the lines of each group
pub fn sort(tree: &SyntaxTree) -> Option<String> {
    let mut output = String::new();
    let mut copied = 0;
    let lists = parts(tree.root())
        .filter(|node| node.kind() == "import_declaration")
        .flat_map(parts)
        .filter(|node| node.kind() == "import_spec_list" && has_token(*node, "("));
    for list in lists {
        let imports: Vec<(usize, Import)> = parts(list)
            .map(|spec| read_import(tree.source, spec))
            .collect();
        let blocks =
            imports.chunk_by(|(start, import), (next, _)| start + import.line.len() == *next);
        for block in blocks {
            let mut sorted: Vec<&Import> = block.iter().map(|(_, import)| import).collect();
            sorted.sort_by_key(|import| (import.path, import.name, import.comment));
            // Of the same imports, those with a comment stay.
            let mut kept: Vec<&Import> = Vec::new();
            for import in sorted.iter().rev() {
                let is_repeated = kept.last().is_some_and(|next| {
                    (next.path, next.name) == (import.path, import.name)
                        && import.comment.is_empty()
                });
                if !is_repeated {
                    kept.push(import);
                }
            }
            let before = block.iter().map(|(_, import)| import.line);
            let after = kept.iter().rev().map(|import| import.line);
            if before.eq(after.clone()) {
                continue;
            }
            let (start, last) = (block[0].0, &block[block.len() - 1]);
            output.push_str(&tree.source[copied..start]);
            output.extend(after);
            copied = last.0 + last.1.line.len();
        }
    }
    if copied == 0 {
        return None;
    }
    output.push_str(&tree.source[copied..]);
    Some(output)
}

/// The import and where its line starts.
fn read_import<'a>(source: &'a str, spec: Node<'a>) -> (usize, Import<'a>) {
    let start = source[..spec.start()].rfind('\n').map_or(0, |at| at + 1);
    let end = source[spec.end()..]
        .find('\n')
        .map_or(source.len(), |at| spec.end() + at + 1);
    let path = spec.field("path").map_or("", Node::text);
    let import = Import {
        line: &source[start..end],
        path: path.trim_matches(['"', '`']),
        name: spec.field("name").map_or("", Node::text),
        comment: source[spec.end()..end].trim(),
    };
    (start, import)
}
