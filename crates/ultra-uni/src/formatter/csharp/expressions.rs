//! Operators, assignments, initializers, patterns, and queries.

use super::{calls, declarations, directives, join_pieces, pieces, sticks, texts};
use crate::{
    formatter::{
        Doc, Formatter, LINE_WIDTH,
        layouts::{self, TextPart, ValueLayout},
        nodes::{child, empty_list, has_comments, part, parts, starts_with_comment_line},
    },
    syntax::Node,
};

/// How many rows of a table have a line each. The rows of a longer one fill the lines.
const MAX_ROWS: usize = 32;

/// The width of the values that fill the lines of a list instead of having a line each.
const SHORT_VALUE: usize = 16;

/// How many columns the members of a new object take at most to stay on one line.
const SHORT_OBJECT: usize = 50;

/// How many clauses a query has at most on one line.
const SHORT_QUERY: usize = 3;

/// `node`, if it is one of the expressions that need more than spaces between their parts.
// code-gauge-allow functionNcss -- one arm per kind of node
pub fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "invocation_expression"
        | "member_access_expression"
        | "conditional_access_expression"
        | "element_access_expression"
        | "postfix_unary_expression" => calls::chain(f, node),
        "argument_list" => calls::arguments(f, node, ["(", ")"]),
        "tuple_expression" => calls::arguments(f, node, ["(", ")"]),
        "bracketed_argument_list" | "element_binding_expression" => {
            calls::arguments(f, node, ["[", "]"])
        }
        "lambda_expression" => calls::lambda(f, node, false),
        "anonymous_method_expression" => calls::anonymous_method(f, node),
        "assignment_expression" => assignment(f, node),
        "binary_expression" | "or_pattern" | "and_pattern" => binary(f, node),
        "conditional_expression" => conditional(f, node),
        "parenthesized_expression" | "parenthesized_pattern" => parenthesized(f, node),
        "prefix_unary_expression" => unary(f, node),
        "initializer_expression" => initializer(f, node),
        "object_creation_expression"
        | "array_creation_expression"
        | "implicit_array_creation_expression"
        | "implicit_object_creation_expression"
        | "stackalloc_expression"
        | "implicit_stackalloc_expression" => creation(f, node),
        "anonymous_object_creation_expression" | "with_expression" => object(f, node),
        "with_initializer" => named_value(f, node),
        "switch_expression" => switch(f, node),
        "switch_expression_arm" => switch_arm(f, node),
        "recursive_pattern" => recursive_pattern(f, node),
        "property_pattern_clause" => braced_list(f, node, false, false),
        "positional_pattern_clause" => plain_list(f, node, ["(", ")"]),
        "list_pattern" => list_pattern(f, node),
        "collection_expression" => collection(f, node),
        "tuple_type" | "tuple_pattern" => plain_list(f, node, ["(", ")"]),
        "parenthesized_variable_designation" => plain_list(f, node, ["(", ")"]),
        "query_expression" => query(f, node),
        "order_by_clause" => ordering(f, node),
        _ => return None,
    })
}

fn unary<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let all: Vec<Node> = parts(node).collect();
    let [operator, operand] = all[..] else {
        return pieces(f, node);
    };
    // `- -a` is not `--a`.
    let is_doubled =
        matches!(operator.kind(), "+" | "-" | "&") && operand.text().starts_with(operator.text());
    let space = if is_doubled { f.space() } else { f.empty() };
    f.concat([part(f, operator), space, part(f, operand)])
}

fn parenthesized<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let value = parts(node).nth(1).map_or(f.empty(), |value| part(f, value));
    f.group(layouts::bracketed(f, f.text("("), value, f.text(")")))
}

/// The operands of operators of the same precedence.
// code-gauge-allow functionNcss -- one pass over the operands
fn binary<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (first, operations) = operations(f, node);
    let is_text = operator(node) == "+"
        && first
            .into_iter()
            .chain(operations.iter().map(|(_, right)| *right))
            .any(is_string);
    let mut previous = first;
    let operands = operations.into_iter().map(|(operator, right)| {
        let starts_line = previous.is_some_and(|previous| {
            is_string(previous) && (previous.text().ends_with("\\n\"") || is_string(right))
        });
        let follows_lines = previous.is_some_and(texts::is_multiline);
        previous = Some(right);
        let mark = f.text(operator);
        let comments = f.comments_in(f.start_with_comments(right)..right.start());
        let has_directive = comments.iter().any(|it| directives::is_mark(it.text()));
        // The operator after the comment, so that the comment is not between it and its operand.
        if f.has_comment_line_before(right) && !has_directive {
            TextPart {
                operator: f.concat([f.leading_comments(right), mark]),
                operand: f.node_without_leading_comments(right),
                starts_line: true,
                follows_lines: false,
            }
        } else {
            TextPart {
                operator: mark,
                operand: part(f, right),
                starts_line,
                follows_lines,
            }
        }
    });
    let operands: Vec<TextPart> = operands.collect();
    let first = first.map_or(f.empty(), |first| part(f, first));
    let doc = if is_text {
        layouts::text_operands(f, first, operands)
    } else {
        let operands = operands
            .into_iter()
            .map(|part| (part.operator, part.operand));
        layouts::operands(f, first, operands)
    };
    f.group(if is_indented(node) {
        doc
    } else {
        f.indent(doc)
    })
}

/// The first operand of `node`, and the others with the operators before them. Both the operators
/// that group to the left and `??`, which groups to the right, read as a list.
type Operations<'a> = (Option<Node<'a>>, Vec<(&'a str, Node<'a>)>);

fn operations<'a>(f: &Formatter<'a>, node: Node<'a>) -> Operations<'a> {
    let level = precedence(node);
    let continues = |next: Node<'a>| {
        next.kind() == node.kind() && precedence(next) == level && !has_comments(f, next)
    };
    let mut operations = Vec::new();
    let mut current = node;
    if operator(node) == "??" {
        let first = node.field("left");
        while let Some(right) = current.field("right") {
            if !continues(right) {
                operations.push(("??", right));
                break;
            }
            operations.extend(right.field("left").map(|left| ("??", left)));
            current = right;
        }
        return (first, operations);
    }
    loop {
        operations.extend(
            current
                .field("right")
                .map(|right| (operator(current), right)),
        );
        match current.field("left") {
            Some(left) if continues(left) => current = left,
            first => {
                operations.reverse();
                return (first, operations);
            }
        }
    }
}

fn is_string(node: Node) -> bool {
    matches!(
        node.kind(),
        "string_literal"
            | "interpolated_string_expression"
            | "verbatim_string_literal"
            | "raw_string_literal"
    )
}

fn operator<'a>(node: Node<'a>) -> &'a str {
    node.field("operator").map_or("", Node::kind)
}

/// Operators of the same level read as a list. Comparisons do not chain.
fn precedence(node: Node) -> u32 {
    match operator(node) {
        "??" => 0,
        "||" | "or" => 1,
        "&&" | "and" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "+" | "-" => 6,
        "*" | "/" | "%" => 7,
        _ => node.start() as u32 + 8,
    }
}

/// Whether the lines of an expression after the first one need no indentation, because it starts
/// a line that only it is on.
fn is_indented(node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    match parent.kind() {
        "parenthesized_expression"
        | "parenthesized_pattern"
        | "variable_declarator"
        | "assignment_expression"
        | "enum_member_declaration"
        | "property_declaration"
        | "arrow_expression_clause"
        | "with_initializer"
        | "lambda_expression"
        | "if_statement"
        | "while_statement"
        | "do_statement"
        | "lock_statement"
        | "catch_filter_clause"
        | "switch_expression_arm" => true,
        "switch_statement" => true,
        "argument" => {
            parent
                .parent()
                .is_some_and(|list| list.code_children().nth(1).is_none())
                && parent.start() == node.start()
        }
        _ => false,
    }
}

fn conditional<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let of = |node: Node<'a>, field: &str| node.field(field).map_or(f.empty(), |it| part(f, it));
    let mut cases = Vec::new();
    let mut last = node;
    // A string on several lines hides that its line ends, but after calls on one, the next case is
    // hard to see.
    let mut hides_case = false;
    while last.kind() == node.kind() && (last.index() == node.index() || !has_comments(f, last)) {
        cases.push((of(last, "condition"), of(last, "consequence")));
        hides_case |= last.field("consequence").is_some_and(|result| {
            !texts::is_multiline(result) && starts_with_multiline_text(result)
        });
        let Some(alternative) = last.field("alternative") else {
            return pieces(f, node);
        };
        last = alternative;
    }
    let content = layouts::conditional(f, cases, part(f, last), is_indented(node));
    if hides_case {
        f.broken_group(content)
    } else {
        f.group(content)
    }
}

fn assignment<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (Some(left), Some(operator), Some(right)) = (
        node.field("left"),
        node.field("operator"),
        node.field("right"),
    ) else {
        return pieces(f, node);
    };
    let left = f.concat([part(f, left), f.space(), f.text(operator.text())]);
    f.group(assign(f, left, right))
}

/// `name = value`, or only a value.
fn named_value<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let all: Vec<Node> = parts(node).collect();
    match all[..] {
        [name, _, value] => {
            let left = f.concat([part(f, name), f.text(" =")]);
            f.group(assign(f, left, value))
        }
        _ => pieces(f, node),
    }
}

/// `left`, which ends with an operator, and `value`.
pub fn assign<'a>(f: &Formatter<'a>, left: Doc, value: Node<'a>) -> Doc {
    if value.kind() == "initializer_expression" && !starts_with_comment_line(f, value) {
        return f.concat([left, f.group(f.concat([f.line(), f.node(value)]))]);
    }
    layouts::assign(f, left, part(f, value), value_layout(f, value))
}

pub fn value_layout<'a>(f: &Formatter<'a>, value: Node<'a>) -> ValueLayout {
    if starts_with_comment_line(f, value) {
        return ValueLayout::Separate;
    }
    let mut core = value;
    while matches!(
        core.kind(),
        "cast_expression" | "prefix_unary_expression" | "await_expression" | "ref_expression"
    ) && let Some(inner) = core.code_children().last()
    {
        core = inner;
    }
    if ends_with_braces(core) {
        return if core.kind().ends_with("creation_expression") {
            ValueLayout::Fluid
        } else {
            ValueLayout::Inline
        };
    }
    match core.kind() {
        _ if starts_with_multiline_text(core) => ValueLayout::Inline,
        // A text that is as long as a line does not fit on the next one either.
        _ if is_string(core) && core.text().len() > LINE_WIDTH - 4 => ValueLayout::Inline,
        "assignment_expression" | "lambda_expression" => ValueLayout::Inline,
        "conditional_expression" => {
            let is_simple = core
                .field("condition")
                .is_some_and(|it| it.kind() != "binary_expression")
                && core
                    .field("alternative")
                    .is_some_and(|it| it.kind() != "conditional_expression");
            if is_simple {
                ValueLayout::Fluid
            } else {
                ValueLayout::Below
            }
        }
        "invocation_expression"
        | "member_access_expression"
        | "object_creation_expression"
        | "implicit_object_creation_expression"
            if calls::is_poorly_breakable(f, core) =>
        {
            ValueLayout::Below
        }
        "invocation_expression"
        | "member_access_expression"
        | "object_creation_expression"
        | "implicit_object_creation_expression"
        | "conditional_access_expression"
        | "parenthesized_expression"
        | "tuple_expression"
        | "array_creation_expression" => ValueLayout::Fluid,
        _ => ValueLayout::Below,
    }
}

/// Whether `node` is a string on several lines or calls on one.
fn starts_with_multiline_text(node: Node) -> bool {
    let head = std::iter::successors(Some(node), |node| calls::object(*node)).last();
    head.is_some_and(texts::is_multiline)
}

/// Whether `node` has its longest part in braces at its end, as a block lambda does.
pub fn ends_with_braces(node: Node) -> bool {
    match node.kind() {
        "object_creation_expression"
        | "array_creation_expression"
        | "implicit_array_creation_expression"
        | "implicit_object_creation_expression"
        | "stackalloc_expression"
        | "implicit_stackalloc_expression" => initializer_of(node).is_some(),
        "anonymous_object_creation_expression"
        | "with_expression"
        | "switch_expression"
        | "collection_expression"
        | "anonymous_method_expression" => true,
        "lambda_expression" => node
            .field("body")
            .is_some_and(|body| body.kind() == "block"),
        "cast_expression" => node.field("value").is_some_and(ends_with_braces),
        _ => false,
    }
}

fn initializer_of(node: Node) -> Option<Node> {
    node.code_children()
        .find(|part| part.kind() == "initializer_expression")
}

/// `new T(…) { … }`
fn creation<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some(initializer) = initializer_of(node) else {
        return pieces(f, node);
    };
    let head = parts(node).take_while(|part| part.index() != initializer.index());
    let head = join_pieces(f, head);
    if f.has_leading_comments(initializer) {
        return f.concat([head, f.break_parent(), declarations::braces(f, initializer)]);
    }
    f.concat([head, f.group(f.concat([f.line(), f.node(initializer)]))])
}

/// Whether the values are the members of an object.
fn is_object(node: Node) -> bool {
    node.code_children()
        .next()
        .is_some_and(|value| value.kind() == "assignment_expression")
}

/// Whether `node` has the arguments of one `Add`, as `{ 1, "a" }` in a dictionary has. The grammar
/// accepts a comma after the last one, but compilers do not.
fn is_element(node: Node) -> bool {
    let parents = std::iter::successors(node.parent(), |node| node.parent());
    let mut owners = parents.skip_while(|parent| parent.kind() == node.kind());
    let is_inner = node
        .parent()
        .is_some_and(|parent| parent.kind() == node.kind());
    is_inner
        && owners.next().is_some_and(|owner| {
            matches!(
                owner.kind(),
                "object_creation_expression"
                    | "implicit_object_creation_expression"
                    | "assignment_expression"
            )
        })
}

/// The values between braces. The group around them decides about their lines.
fn initializer<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    // `this` has no name in the grammar.
    let is_value = |part: &Node| !matches!(part.kind(), "{" | "}" | ",");
    let values: Vec<Node> = parts(node).filter(is_value).collect();
    if values.is_empty() && !f.has_dangling_comments(node) {
        return f.text("{ }");
    }
    if is_object(node) {
        return braced_list(f, node, !is_element(node), true);
    }
    let is_table = values.iter().all(|value| value.kind() == node.kind());
    if fills_lines(f, node, &values) && (!is_table || values.len() > MAX_ROWS) {
        return f.concat([
            f.text("{"),
            f.indent(f.concat([f.line(), cells(f, node, &values)])),
            f.line(),
            f.text("}"),
        ]);
    }
    let rows = is_table && values.len() > 1;
    let has_rows = rows
        && values
            .iter()
            .all(|row| row.code_children().next().is_some());
    let list = braced_list(f, node, !is_element(node), false);
    if has_rows {
        f.concat([f.break_parent(), list])
    } else {
        list
    }
}

/// `{ A, B }` from the parts of `node` after its opening brace. `is_object` tells whether only a
/// short one stays on one line.
fn braced_list<'a>(f: &Formatter<'a>, node: Node<'a>, adds_comma: bool, is_object: bool) -> Doc {
    let nodes = parts(node).skip_while(|part| part.kind() != "{").skip(1);
    let nodes = nodes.take_while(|part| part.kind() != "}");
    let items = items(f, node, nodes, adds_comma);
    if items.is_empty() {
        return declarations::block(f, node, None);
    }
    let content = f.concat(items);
    let is_long = is_object && !f.is_within(content, SHORT_OBJECT)
        || texts::separates(&node.code_children().collect::<Vec<_>>());
    f.concat([
        if is_long { f.break_parent() } else { f.empty() },
        f.text("{"),
        f.indent(f.concat([f.line(), content])),
        f.line(),
        f.text("}"),
    ])
}

/// The items of `list` between the commas in `nodes`, with the commas, the lines between them, and
/// the comments after the last comma.
fn items<'a>(
    f: &Formatter<'a>,
    list: Node<'a>,
    nodes: impl Iterator<Item = Node<'a>>,
    adds_comma: bool,
) -> Vec<Doc> {
    let mut docs = Vec::new();
    let mut item: Vec<Node> = Vec::new();
    let mut nodes = nodes.peekable();
    while let Some(node) = nodes.next() {
        if node.kind() != "," {
            if item.is_empty() && !docs.is_empty() {
                if f.blank_lines_before(node) > 0 {
                    docs.push(f.soft_line());
                }
                docs.push(f.line());
            }
            item.push(node);
        }
        let is_end = nodes.peek().is_none_or(|next| next.kind() == ",");
        if node.kind() != "," && is_end {
            // The lines of the comments do not break the item.
            docs.push(f.leading_comments(item[0]));
            docs.push(f.group(item_doc(f, &item)));
            item.clear();
        }
        if node.kind() == "," && (nodes.peek().is_some() || !f.adds_commas()) {
            docs.push(f.text(","));
        }
    }
    if adds_comma && f.adds_commas() && !docs.is_empty() {
        docs.push(f.if_break(f.text(","), f.empty()));
    }
    if !docs.is_empty() && f.has_dangling_comments(list) {
        docs.extend([f.hard_line(), f.dangling_comments(list)]);
    }
    docs
}

/// One node, or `name = value` of an anonymous object.
fn item_doc<'a>(f: &Formatter<'a>, nodes: &[Node<'a>]) -> Doc {
    match *nodes {
        [name, equals, value] if equals.kind() == "=" => {
            let left = f.concat([f.node_without_leading_comments(name), f.text(" =")]);
            assign(f, left, value)
        }
        [value] if value.is_named() => f.node_without_leading_comments(value),
        _ => join_pieces(f, nodes.iter().copied()),
    }
}

/// `new { … }` or `value with { … }`
fn object<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let head = join_pieces(f, parts(node).take_while(|part| part.kind() != "{"));
    let list = braced_list(f, node, true, true);
    f.concat([head, f.group(f.concat([f.line(), list]))])
}

fn recursive_pattern<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    let mut previous: Option<Node> = None;
    for next in parts(node) {
        if next.kind() == "property_pattern_clause" {
            let line = if previous.is_some() {
                f.line()
            } else {
                f.empty()
            };
            docs.push(f.group(f.concat([line, f.node(next)])));
        } else {
            if previous.is_some_and(|previous| !sticks(previous, next)) {
                docs.push(f.space());
            }
            docs.push(part(f, next));
        }
        previous = Some(next);
    }
    f.concat(docs)
}

/// Items between brackets, on one line or on a line each, without a comma after the last one.
fn plain_list<'a>(f: &Formatter<'a>, node: Node<'a>, [open, close]: [&'static str; 2]) -> Doc {
    let nodes = parts(node).skip(1).take_while(|part| part.kind() != close);
    let items = items(f, node, nodes, false);
    if items.is_empty() {
        return empty_list(f, node, open, close);
    }
    f.group(layouts::bracketed(
        f,
        f.text(open),
        f.concat(items),
        f.text(close),
    ))
}

fn list_pattern<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let list = plain_list(f, node, ["[", "]"]);
    match parts(node).skip_while(|part| part.kind() != "]").nth(1) {
        Some(name) => f.concat([list, f.space(), part(f, name)]),
        None => list,
    }
}

/// `[a, b]`
fn collection<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let values: Vec<Node> = node.code_children().collect();
    if values.is_empty() {
        return empty_list(f, node, "[", "]");
    }
    if fills_lines(f, node, &values) {
        let content = cells(f, node, &values);
        return f.group(layouts::bracketed(f, f.text("["), content, f.text("]")));
    }
    let nodes = parts(node).skip(1).take_while(|part| part.kind() != "]");
    let items = f.concat(items(f, node, nodes, true));
    let is_row = |value: &Node| {
        let only = value.code_children().next();
        only.is_some_and(|only| only.kind() == "collection_expression")
    };
    let content = layouts::bracketed(f, f.text("["), items, f.text("]"));
    if values.len() > 1 && values.iter().all(is_row) || texts::separates(&values) {
        f.broken_group(content)
    } else {
        f.group(content)
    }
}

/// Whether `value` takes little room, so that a line of its own would waste space.
fn is_short(value: Node) -> bool {
    value.text().len() <= SHORT_VALUE
        && (is_atom(value) && value.kind() != "string_literal"
            || value.kind() == "initializer_expression" && value.code_children().all(is_atom))
}

/// Whether `node` is a name or a literal.
fn is_atom(node: Node) -> bool {
    match node.kind() {
        "identifier" | "null_literal" | "character_literal" | "string_literal"
        | "integer_literal" | "real_literal" | "boolean_literal" => true,
        "prefix_unary_expression" | "expression_element" => {
            node.code_children().next().is_some_and(is_atom)
        }
        "member_access_expression" => child(node, "expression").is_some_and(is_atom),
        _ => false,
    }
}

fn fills_lines<'a>(f: &Formatter<'a>, node: Node<'a>, values: &[Node<'a>]) -> bool {
    !f.has_dangling_comments(node)
        && values
            .iter()
            .all(|value| !has_comments(f, *value) && is_short(*value))
}

fn cells<'a>(f: &Formatter<'a>, node: Node<'a>, values: &[Node<'a>]) -> Doc {
    let mut line_end = node.start();
    let docs = values.iter().map(|value| {
        let starts_line = f.source()[line_end..value.start()].contains('\n');
        line_end = value.end();
        (f.group(f.node(*value)), starts_line)
    });
    let content = layouts::cells(f, &docs.collect::<Vec<_>>(), LINE_WIDTH / 5 * 4);
    let has_comma = f.source()[line_end..node.end()]
        .trim_start()
        .starts_with(',');
    let comma = if is_element(node) {
        f.empty()
    } else if f.adds_commas() {
        f.if_break(f.text(","), f.empty())
    } else if has_comma {
        f.text(",")
    } else {
        f.empty()
    };
    f.concat([content, comma])
}

/// `value switch { … }`
fn switch<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let head = join_pieces(f, parts(node).take_while(|part| part.kind() != "{"));
    let arms = braced_list(f, node, true, false);
    if node.code_children().nth(1).is_none() {
        return f.concat([head, f.space(), arms]);
    }
    f.concat([head, f.hard_line(), arms])
}

fn switch_arm<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_arrow = |part: &Node| part.kind() == "=>";
    let pattern = join_pieces(f, parts(node).take_while(|part| !is_arrow(part)));
    let Some(value) = parts(node).skip_while(|part| !is_arrow(part)).nth(1) else {
        return pieces(f, node);
    };
    let left = f.concat([pattern, f.text(" =>")]);
    f.group(assign(f, left, value))
}

/// The clauses of a query, on a line each if they do not fit or are many.
fn query<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    let mut count = 0;
    for clause in parts(node) {
        let follows_into = !clause.is_named() || clause.kind() == "identifier";
        if !docs.is_empty() {
            docs.push(if follows_into { f.space() } else { f.line() });
        }
        count += usize::from(!follows_into);
        docs.push(part(f, clause));
    }
    let clauses = f.concat(docs);
    let clauses = if node.parent().is_some_and(|parent| {
        matches!(
            parent.kind(),
            "variable_declarator"
                | "assignment_expression"
                | "arrow_expression_clause"
                | "parenthesized_expression"
        )
    }) {
        clauses
    } else {
        f.indent(clauses)
    };
    if count > SHORT_QUERY {
        f.broken_group(clauses)
    } else {
        f.group(clauses)
    }
}

/// `orderby a, b descending`
fn ordering<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    for value in parts(node) {
        if value.kind() == "," {
            docs.extend([f.text(","), f.line()]);
            continue;
        }
        if docs.len() > 1 && matches!(value.kind(), "ascending" | "descending") || docs.len() == 1 {
            docs.push(f.space());
        }
        docs.push(part(f, value));
    }
    f.group(f.indent(f.concat(docs)))
}

/// Items and the comments after the last one between braces.
pub fn closed_by_comments<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Option<Doc>) -> Doc {
    let content = f.concat([
        f.hard_line(),
        lines.unwrap_or(f.empty()),
        f.hard_line(),
        f.dangling_comments(node),
    ]);
    f.concat([f.text("{"), f.indent(content), f.hard_line(), f.text("}")])
}
