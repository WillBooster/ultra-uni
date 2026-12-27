use super::{Doc, Formatter, Node, ends_in_php, layouts, parts, pieces};

pub(super) fn program<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut nodes = parts(node).peekable();
    let Some(first) = nodes.peek().copied() else {
        return f.verbatim(0..f.source().len());
    };
    let mut docs = Vec::new();
    let mut previous: Option<Node> = None;
    if first.start() > 0 {
        docs.push(f.verbatim(0..first.start()));
    }
    for child in nodes {
        if let Some(left) = previous {
            docs.push(program_gap(f, left, child));
        }
        docs.push(f.node(child));
        previous = Some(child);
    }
    if let Some(last) = previous
        && matches!(last.kind(), "text" | "text_interpolation")
        && !ends_in_php(last)
        && last.end() < f.source().len()
    {
        docs.push(f.verbatim(last.end()..f.source().len()));
    }
    f.concat(docs)
}

fn program_gap<'a>(f: &Formatter<'a>, left: Node<'a>, right: Node<'a>) -> Doc {
    if left.kind() == "text" {
        return f.verbatim(left.end()..right.start());
    }
    let inline = left.kind() == "text_interpolation"
        || left.kind() == "php_tag"
            && !separates(left, right)
            && right
                .next_sibling()
                .is_none_or(|next| next.kind() == "text_interpolation");
    let gap = left.end()..right.start();
    if !f.source()[gap.clone()].contains('\n')
        && (inline
            || right.kind() == "text_interpolation"
            || f.comments_in(gap)
                .iter()
                .any(|&comment| super::directive(comment).is_some()))
    {
        return f.space();
    }
    if f.blank_lines_before(right) > 0 || separates(left, right) {
        return f.concat([f.hard_line(), f.hard_line()]);
    }
    f.hard_line()
}

pub(super) fn block<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut children = parts(node);
    let Some(open) = children.next() else {
        return f.verbatim(node.range());
    };
    if open.kind() != "{" {
        return f.verbatim(node.range());
    }
    let nodes: Vec<Node> = children.take_while(|child| child.kind() != "}").collect();
    let lines = layouts::lines(f, &nodes, separates);
    layouts::block(f, node, f.text("{"), lines, f.text("}"))
}

fn separates(left: Node, right: Node) -> bool {
    let item = |node: Node| {
        matches!(
            node.kind(),
            "method_declaration"
                | "function_definition"
                | "class_declaration"
                | "interface_declaration"
                | "trait_declaration"
                | "enum_declaration"
        )
    };
    let space_after = matches!(left.kind(), "namespace_definition" | "declare_statement")
        || left.kind() == "namespace_use_declaration"
            && right.kind() != "namespace_use_declaration";
    space_after || item(left) || item(right)
}

pub(super) fn statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "function_static_declaration" | "global_declaration" => declarations(f, node)?,
        "case_statement" | "default_statement" | "colon_block" => clause(f, node),
        "if_statement" | "else_if_clause" | "else_clause" | "while_statement" | "for_statement"
        | "foreach_statement" | "do_statement" => control(f, node),
        _ => return None,
    })
}

fn declarations<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let children: Vec<_> = parts(node).collect();
    let mut items = children
        .split_inclusive(|child| child.kind() == ",")
        .map(|item| pieces(f, node, item.iter().copied()));
    let first = items.next()?;
    let rest = items.map(|item| f.concat([f.line(), item]));
    Some(f.group(f.concat([first, f.indent(f.concat_iter(rest))])))
}

fn clause<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut nodes = parts(node);
    let mut head = Vec::new();
    for child in nodes.by_ref() {
        head.push(child);
        if matches!(child.kind(), ":" | ";") {
            break;
        }
    }
    let body: Vec<Node> = nodes.collect();
    let head = pieces(f, node, head);
    match layouts::lines(f, &body, separates) {
        Some(body) => f.concat([head, f.indent(f.concat([f.hard_line(), body]))]),
        None => head,
    }
}

fn control<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    let mut previous: Option<Node> = None;
    for child in parts(node) {
        let bare = child.field_name() == Some("body")
            && !matches!(child.kind(), "compound_statement" | "colon_block" | ";");
        if bare {
            docs.push(f.indent(f.concat([f.hard_line(), f.node(child)])));
        } else {
            if let Some(left) = previous {
                let rest = matches!(
                    child.kind(),
                    "else_clause"
                        | "else_if_clause"
                        | "endif"
                        | "endwhile"
                        | "endfor"
                        | "endforeach"
                );
                let gap = if rest && left.kind() != "compound_statement" {
                    f.hard_line()
                } else {
                    super::gap(f, node, left, child)
                };
                docs.push(gap);
            }
            docs.push(f.node(child));
        }
        previous = Some(child);
    }
    f.concat(docs)
}
