use super::{blocks, brackets, expressions, parentheses, patterns};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// The document of a statement or of a clause of one, or `None` if `node` is something else.
// code-gauge-allow functionNcss -- one arm per kind of statement
pub fn statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "module" | "block" => blocks::suite(f, node),
        "expression_statement" => expression_statement(f, node),
        "assignment" => assignment(f, node),
        "augmented_assignment" => {
            let target = expressions::fixed(f, node.field("left")?);
            let operator = f.text(expressions::operator(node));
            f.concat([
                target,
                f.space(),
                operator,
                f.space(),
                assigned(f, node.field("right")?, false),
            ])
        }
        "return_statement" => {
            let value = node.code_children().next();
            keyword(
                f,
                "return",
                value.map(|value| expressions::value_or_tuple(f, value)),
            )
        }
        "delete_statement" => {
            let targets = node.code_children().next()?;
            keyword(f, "del", Some(names(f, targets)))
        }
        "global_statement" => keyword(f, "global", Some(names(f, node))),
        "nonlocal_statement" => keyword(f, "nonlocal", Some(names(f, node))),
        "raise_statement" => raise(f, node),
        "assert_statement" => {
            let mut values = node.code_children();
            let mut parts = vec![parentheses::optional(f, values.next()?)];
            for message in values {
                parts.push(f.text(", "));
                parts.push(parentheses::message(f, message));
            }
            keyword(f, "assert", Some(f.concat(parts)))
        }
        "print_statement" => print(f, node),
        "exec_statement" => {
            let mut values = node
                .code_children()
                .map(|value| expressions::fixed(f, value));
            let code = values.next()?;
            let scopes: Vec<Doc> = values.collect();
            let scopes = if scopes.is_empty() {
                f.empty()
            } else {
                f.concat([f.text(" in "), f.join(f.text(", "), scopes)])
            };
            keyword(f, "exec", Some(f.concat([code, scopes])))
        }
        "type_alias_statement" => {
            let [name, value] = [node.field("left")?, node.field("right")?];
            let name = expressions::fixed(f, name);
            f.concat([
                f.text("type "),
                name,
                f.text(" = "),
                parentheses::optional(f, value),
            ])
        }
        "import_statement" => keyword(f, "import", Some(names(f, node))),
        "import_from_statement" | "future_import_statement" => import_from(f, node),
        "lazy_import_statement" => keyword(
            f,
            "lazy",
            node.code_children().next().map(|import| f.node(import)),
        ),
        "dotted_name" | "relative_import" => {
            let is_part = |c: &char| !c.is_whitespace() && *c != '\\';
            f.text(node.text().chars().filter(is_part).collect::<String>())
        }
        "aliased_import" => f.concat([
            f.node(node.field("name")?),
            f.text(" as "),
            f.node(node.field("alias")?),
        ]),
        _ => return compound_statement(f, node),
    })
}

/// The same for a statement or a clause that has a block, and for its parts.
// code-gauge-allow functionNcss -- one arm per kind of statement
fn compound_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "if_statement" | "elif_clause" | "while_statement" => {
            let header = match node.kind() {
                "if_statement" => "if",
                "elif_clause" => "elif",
                _ => "while",
            };
            let condition = parentheses::optional(f, node.field("condition")?);
            compound(f, node, keyword(f, header, Some(condition)))
        }
        "for_statement" => {
            let target = f.node(node.field("left")?);
            let values = node.field("right")?;
            let header = [
                is_async(f, node),
                f.text("for "),
                target,
                f.text(" in "),
                parentheses::optional(f, values),
            ];
            compound(f, node, f.concat(header))
        }
        "else_clause" => compound(f, node, f.text("else")),
        "finally_clause" => compound(f, node, f.text("finally")),
        "try_statement" => compound(f, node, f.text("try")),
        "except_clause" => except(f, node),
        "with_statement" => {
            let items = f.node(node.code_children().next()?);
            compound(
                f,
                node,
                f.concat([is_async(f, node), f.text("with "), items]),
            )
        }
        "with_clause" => with_items(f, node),
        "with_item" => with_item(f, node, true),
        "function_definition" => function(f, node),
        "class_definition" => class(f, node),
        "decorated_definition" => {
            let children = node.code_children().map(|child| f.node(child));
            f.join(f.hard_line(), children)
        }
        "decorator"
            if blocks::keeps_code(f, node.range())
                || parentheses::has_comments_outside_brackets(f, node.code_children().next()?) =>
        {
            blocks::as_written(f, node, node.range())
        }
        "decorator" => f.concat([
            f.text("@"),
            expressions::fixed(f, node.code_children().next()?),
        ]),
        "match_statement" => {
            let subject = subject(f, node);
            compound(f, node, keyword(f, "match", Some(subject)))
        }
        "case_clause" => {
            let guard = node.field("guard").map(|guard| {
                let condition = guard.code_children().next();
                let condition =
                    condition.map_or(f.empty(), |condition| parentheses::optional(f, condition));
                f.concat([f.text(" if "), condition])
            });
            let patterns = patterns::case_patterns(f, node);
            compound(
                f,
                node,
                keyword(
                    f,
                    "case",
                    Some(f.concat([patterns, guard.unwrap_or(f.empty())])),
                ),
            )
        }
        _ => return None,
    })
}

/// What a `match` compares.
fn subject<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_subject = |child: &Node| child.is_named() && child.field_name() == Some("subject");
    let subjects: Vec<Node> = node.children().filter(is_subject).collect();
    let fixed = |&subject| expressions::fixed(f, subject);
    match subjects[..] {
        [subject] if node.children().any(|child| child.kind() == ",") => {
            f.concat([fixed(&subject), f.text(",")])
        }
        [subject] => parentheses::optional(f, subject),
        _ => f.join(f.text(", "), subjects.iter().map(fixed)),
    }
}

fn keyword(f: &Formatter, text: &'static str, value: Option<Doc>) -> Doc {
    match value {
        Some(value) => f.concat([f.text(text), f.space(), value]),
        None => f.text(text),
    }
}

/// A header with its block and the clauses after it.
fn compound<'a>(f: &Formatter<'a>, node: Node<'a>, header: Doc) -> Doc {
    let mut parts = vec![header, f.text(":")];
    let comments = f.dangling(node);
    let colon = node.children().filter(|child| child.kind() == ":").last();
    if let Some(colon) = colon.filter(|colon| blocks::is_header_kept(f, node, colon.end())) {
        parts = vec![blocks::as_written(f, node, node.start()..colon.end())];
    }
    let kept_end = blocks::kept_line_end(f, node);
    if let Some(end) = kept_end {
        parts = vec![blocks::as_written(f, node, node.start()..end)];
    }
    if let Some(colon) = colon {
        parts[0] = blocks::on_checked_line(f, node.start()..colon.end(), &comments, parts[0]);
    }
    let checked = node.code_children().find(|child| child.kind() == "block");
    let checked = checked.filter(|&block| blocks::is_checked_line(f, node, block));
    if checked.is_some() {
        parts[0] = f.flat(parts[0]);
    }
    let is_plain = comments.is_empty();
    for (_, comment) in comments {
        parts.push(f.line_suffix(f.concat([f.text("  "), comment])));
    }
    let mut has_block = false;
    for child in node.code_children() {
        match child.kind() {
            "block" if kept_end.is_some() => has_block = true,
            "block" => {
                let is_stub = is_plain
                    && matches!(node.kind(), "function_definition" | "class_definition")
                    && blocks::is_ellipsis_block(child);
                let block = f.node(child);
                parts.push(if is_stub || checked.is_some() {
                    f.concat([f.space(), block])
                } else {
                    f.indent(f.concat([f.hard_line(), block]))
                });
                has_block = true;
            }
            "elif_clause" | "else_clause" | "except_clause" | "finally_clause" if has_block => {
                parts.extend([f.hard_line(), f.node(child)]);
            }
            _ => {}
        }
    }
    f.concat(parts)
}

fn is_async(f: &Formatter, node: Node) -> Doc {
    let is_async = node
        .first_child()
        .is_some_and(|child| child.kind() == "async");
    f.text(if is_async { "async " } else { "" })
}

fn expression_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let values: Vec<Node> = node.code_children().collect();
    match values[..] {
        [value] if !node.children().any(|child| child.kind() == ",") => match value.kind() {
            "assignment" | "augmented_assignment" | "ellipsis" => f.node(value),
            // Python 2 does not allow parentheses around a statement.
            kind if kind != "call" && super::starts_with_print(value) => {
                expressions::fixed(f, value)
            }
            _ => parentheses::optional(f, value),
        },
        _ => {
            let ends_with_comma = node
                .children()
                .filter(|child| !child.is_extra())
                .last()
                .is_some_and(|child| child.kind() == ",");
            // Python 2 prints no line break after a trailing comma.
            let is_kept =
                values.len() == 1 || ends_with_comma && super::starts_with_print(values[0]);
            let comma = if is_kept { "," } else { "" };
            let values = values.iter().map(|&value| expressions::fixed(f, value));
            f.concat([f.join(f.text(", "), values), f.text(comma)])
        }
    }
}

fn assignment<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = Vec::new();
    let mut node = node;
    let mut unpacks = false;
    // `a = b = c` nests to the right.
    loop {
        let Some(target) = node.field("left") else {
            return f.text(node.text());
        };
        unpacks |= matches!(
            target.kind(),
            "pattern_list" | "tuple_pattern" | "list_pattern"
        );
        parts.push(expressions::fixed(f, target));
        if let Some(annotation) = node.field("type") {
            parts.extend([f.text(": "), parentheses::optional(f, annotation)]);
        }
        let Some(value) = node.field("right") else {
            return f.concat(parts);
        };
        parts.push(f.text(" = "));
        if value.kind() != "assignment" {
            parts.push(assigned(f, value, unpacks));
            return f.concat(parts);
        }
        node = value;
    }
}

/// The value of an assignment. A tuple has parentheses, except where it swaps or unpacks values
/// into targets that have none either.
fn assigned<'a>(f: &Formatter<'a>, value: Node<'a>, unpacks: bool) -> Doc {
    let inner = parentheses::unwrapped(value);
    match inner.kind() {
        "tuple" | "expression_list" if unpacks && !parentheses::needs_lines(f, value) => {
            let content = brackets::bare_tuple(f, inner);
            parentheses::with_outer_comments(f, value, inner, content)
        }
        _ => parentheses::optional(f, value),
    }
}

/// Names after a keyword that does not allow parentheses.
fn names<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_tuple = node.kind() == "expression_list";
    if !is_tuple
        && !matches!(
            node.kind(),
            "import_statement" | "global_statement" | "nonlocal_statement"
        )
    {
        return parentheses::optional(f, node);
    }
    let separator = f.concat([f.if_break(f.text(" \\"), f.empty()), f.line()]);
    let count = node.code_children().count();
    let mut parts = Vec::new();
    for (index, name) in node.code_children().enumerate() {
        if index > 0 {
            parts.push(separator);
        }
        let has_comma = index + 1 < count || is_tuple && count == 1;
        let comma = f.text(if has_comma { "," } else { "" });
        parts.push(f.concat([expressions::fixed(f, name), comma]));
    }
    f.indent(f.fill(parts))
}

fn raise<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let cause = node.field("cause");
    let mut parts = vec![f.text("raise")];
    let value = node.code_children().next();
    if let Some(value) = value.filter(|value| Some(value.index()) != cause.map(Node::index)) {
        parts.push(f.space());
        if value.kind() == "expression_list" {
            // Python 2 raises `E, "message", traceback`.
            let values = value
                .code_children()
                .map(|value| expressions::fixed(f, value));
            parts.push(f.join(f.text(", "), values));
        } else {
            parts.push(parentheses::optional(f, value));
        }
    }
    if let Some(cause) = cause {
        let is_simple = expressions::is_simple(parentheses::unwrapped(cause), true);
        let cause = if is_simple {
            expressions::fixed(f, cause)
        } else {
            parentheses::optional(f, cause)
        };
        parts.extend([f.text(" from "), cause]);
    }
    f.concat(parts)
}

fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let values: Vec<Doc> = node
        .code_children()
        .map(|value| match value.kind() {
            "chevron" => {
                let stream = value.code_children().next();
                let stream = stream.map_or(f.empty(), |stream| expressions::fixed(f, stream));
                f.concat([f.text(">>"), stream])
            }
            _ => expressions::fixed(f, value),
        })
        .collect();
    // A trailing comma keeps the line open.
    let ends_open = node
        .children()
        .last()
        .is_some_and(|child| child.kind() == ",");
    let comma = f.text(if ends_open { "," } else { "" });
    f.concat([f.text("print "), f.join(f.text(", "), values), comma])
}

fn import_from<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let module = match node.field("module_name") {
        Some(module) => f.node(module),
        None => f.text("__future__"),
    };
    let is_name = |child: &Node| child.field_name() == Some("name");
    let names: Vec<Node> = node.code_children().filter(is_name).collect();
    let start = f.concat([f.text("from "), module, f.text(" import ")]);
    if names.is_empty() {
        return f.concat([start, f.text("*")]);
    }
    let content = brackets::separated(f, &names, |name| f.node(name));
    let content = if f.has_dangling_comments(node) {
        brackets::enclosed(f, node, ["(", ")"], content)
    } else {
        f.group(parentheses::if_broken(f, content))
    };
    f.concat([start, content])
}

fn except<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_group = node.children().any(|child| child.kind() == "*");
    let mut header = vec![f.text(if is_group { "except*" } else { "except" })];
    let alias = node.field("alias");
    let is_value = |child: &Node| child.is_named() && child.field_name() == Some("value");
    let values: Vec<Node> = node.children().filter(is_value).collect();
    if !values.is_empty() {
        header.push(f.space());
    }
    header.push(match values[..] {
        [value] => parentheses::optional(f, value),
        _ => f.join(
            f.text(", "),
            values.iter().map(|&value| expressions::fixed(f, value)),
        ),
    });
    if let Some(alias) = alias {
        header.extend([f.text(" as "), f.node(alias)]);
    }
    compound(f, node, f.concat(header))
}

fn with_items<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let items: Vec<Node> = node.code_children().collect();
    // `:=` needs the parentheses.
    let is_named = |item: &Node| {
        item.field("value")
            .is_some_and(|value| value.kind() == "named_expression")
    };
    if f.has_dangling_comments(node) || items.len() > 1 && items.iter().any(is_named) {
        let content = brackets::separated(f, &items, |item| f.node(item));
        return brackets::enclosed(f, node, ["(", ")"], content);
    }
    if let [item] = items[..]
        && !f.has_leading_comments(item)
        && !f.has_trailing_comments(item)
    {
        return with_item(f, item, false);
    }
    if f.is_old {
        // Python 2 does not allow the parentheses.
        let items = items.iter().map(|&item| with_item(f, item, false));
        return f.join(f.text(", "), items);
    }
    let content = brackets::separated(f, &items, |item| f.node(item));
    f.group(parentheses::if_broken(f, content))
}

fn with_item<'a>(f: &Formatter<'a>, node: Node<'a>, in_parentheses: bool) -> Doc {
    let Some(value) = node.field("value") else {
        return f.text(node.text());
    };
    if in_parentheses {
        return expressions::element(f, value);
    }
    if value.kind() != "as_pattern" {
        return parentheses::optional(f, value);
    }
    let mut children = value.code_children();
    let [Some(value), Some(target)] = [children.next(), children.next()] else {
        return f.text(node.text());
    };
    f.concat([
        parentheses::optional(f, value),
        f.text(" as "),
        expressions::fixed(f, target),
    ])
}

fn function<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut header = vec![is_async(f, node), f.text("def ")];
    header.extend(node.field("name").map(|name| f.node(name)));
    header.extend(node.field("type_parameters").map(|types| f.node(types)));
    let Some(parameters) = node.field("parameters") else {
        return f.text(node.text());
    };
    let (list, group) = brackets::parameters(f, parameters);
    header.push(list);
    if let Some(result) = node.field("return_type") {
        header.push(f.text(" -> "));
        header.push(if parameters.code_children().next().is_none() {
            parentheses::optional(f, result)
        } else {
            // The parameters break first.
            let result = expressions::fixed(f, result);
            f.if_group_breaks(group, result, f.flat(result))
        });
    }
    compound(f, node, f.concat(header))
}

fn class<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut header = vec![f.text("class ")];
    header.extend(node.field("name").map(|name| f.node(name)));
    header.extend(node.field("type_parameters").map(|types| f.node(types)));
    let bases = node.field("superclasses");
    let has_bases = |bases: &Node<'a>| {
        bases.code_children().next().is_some() || f.has_dangling_comments(*bases)
    };
    header.extend(bases.filter(has_bases).map(|bases| f.node(bases)));
    compound(f, node, f.concat(header))
}
