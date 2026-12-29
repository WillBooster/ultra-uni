use std::cmp::Ordering;

use tree_sitter::{Node, Tree};

use crate::js;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Builtin,
    External,
    Internal,
    Relative,
    Style,
}

struct Import<'a> {
    group: Group,
    name: String,
    text: &'a str,
    start: usize,
}

pub(super) fn order(source: &str, tree: &Tree) -> Option<String> {
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let mut output = String::new();
    let mut offset = 0;
    let mut imports = Vec::new();
    let mut cursor = root.walk();
    let mut statements = root.named_children(&mut cursor).peekable();
    let mut leading_comment = false;
    while let Some(statement) = statements.next() {
        let end = statement.end_position().row;
        let trailing_comment = statements
            .peek()
            .is_some_and(|next| next.is_extra() && next.start_position().row == end);
        if !leading_comment
            && !trailing_comment
            && let Some(import) = read_import(statement, source)
        {
            imports.push(import);
        } else {
            flush(source, &mut imports, &mut output, &mut offset);
        }
        leading_comment = statement.is_extra()
            && statements
                .peek()
                .is_some_and(|next| next.start_position().row <= end + 1)
            && statement.prev_named_sibling().is_none_or(|prev| {
                prev.is_extra() || prev.end_position().row != statement.start_position().row
            });
    }
    flush(source, &mut imports, &mut output, &mut offset);
    if offset == 0 {
        return None;
    }
    output.push_str(&source[offset..]);
    Some(output)
}

fn read_import<'a>(node: Node, source: &'a str) -> Option<Import<'a>> {
    if node.kind() != "import_statement" {
        return None;
    }
    let clause = crate::tree::first_code_child(node)?;
    if clause.kind() != "import_clause" {
        return None;
    }
    let binding = crate::tree::first_code_child(clause)?;
    if binding.kind() == "named_imports" && crate::tree::first_code_child(binding).is_none() {
        return None;
    }
    let module = node.child_by_field_name("source")?;
    let part = module.named_child(0)?;
    if module.named_child_count() != 1 || part.kind() != "string_fragment" {
        return None;
    }
    let name = &source[part.byte_range()];
    Some(Import {
        group: group(name),
        name: name.to_ascii_lowercase(),
        text: &source[node.byte_range()],
        start: node.start_byte(),
    })
}

fn group(name: &str) -> Group {
    let path = name.split_once('?').map_or(name, |(path, _)| path);
    if matches!(
        path.rsplit_once('.'),
        Some((
            _,
            "css" | "scss" | "sass" | "less" | "styl" | "pcss" | "sss"
        ))
    ) {
        Group::Style
    } else if name == "bun"
        || name.starts_with("node:")
        || name.starts_with("bun:")
        || js::node_builtin(name)
    {
        Group::Builtin
    } else if matches!(name, "." | "..") || name.starts_with("./") || name.starts_with("../") {
        Group::Relative
    } else if name.starts_with('#') || name.starts_with("@/") || name.starts_with("~/") {
        Group::Internal
    } else {
        Group::External
    }
}

fn flush(source: &str, imports: &mut Vec<Import>, output: &mut String, offset: &mut usize) {
    if let [first, .., last] = imports.as_slice() {
        let start = first.start;
        let end = last.start + last.text.len();
        imports.sort_by(|a, b| {
            a.group
                .cmp(&b.group)
                .then_with(|| natural(&a.name, &b.name))
        });
        let mut block = String::with_capacity(end - start);
        for (index, import) in imports.iter().enumerate() {
            if index > 0 {
                block.push('\n');
                if imports[index - 1].group != import.group {
                    block.push('\n');
                }
            }
            block.push_str(import.text);
        }
        if block != source[start..end] {
            output.push_str(&source[*offset..start]);
            output.push_str(&block);
            *offset = end;
        }
    }
    imports.clear();
}

fn natural(mut left: &str, mut right: &str) -> Ordering {
    while let (Some(a), Some(b)) = (left.chars().next(), right.chars().next()) {
        if a.is_ascii_digit() && b.is_ascii_digit() {
            let (x, rest) = digits(left);
            let (y, tail) = digits(right);
            let order = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if order != Ordering::Equal {
                return order;
            }
            (left, right) = (rest, tail);
        } else if a != b {
            return a.cmp(&b);
        } else {
            left = &left[a.len_utf8()..];
            right = &right[b.len_utf8()..];
        }
    }
    left.len().cmp(&right.len())
}

fn digits(text: &str) -> (&str, &str) {
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    (
        text[..text.len() - rest.len()].trim_start_matches('0'),
        rest,
    )
}
