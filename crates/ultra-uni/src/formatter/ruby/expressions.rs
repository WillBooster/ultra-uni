use super::{calls, compounds, lists, parentheses, suites};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// How far the lines after the first one of an expression with operators are indented.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Continuation {
    None,
    Indent,
    /// Sets a condition apart from the code below it.
    Double,
}

/// The document of an expression, or `None` if `node` is something else.
// code-gauge-allow functionNcss -- one arm per kind of expression
pub fn expression<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let only_child = || node.code_children().next();
    Some(match node.kind() {
        "call" | "element_reference" | "scope_resolution" => calls::chain(f, node),
        "argument_list" => calls::arguments(f, node),
        "block" | "do_block" => calls::block(f, node),
        "lambda" => lambda(f, node, false),
        "array" => lists::array(f, node),
        "hash" => lists::hash(f, node),
        "assignment" => {
            let target = f.node(node.field("left")?);
            let value = assigned(f, node, node.field("right")?);
            f.concat([target, f.text(" ="), value])
        }
        "operator_assignment" => {
            let target = f.node(node.field("left")?);
            let operator = f.text(node.field("operator")?.kind());
            let value = assigned(f, node, node.field("right")?);
            f.concat([target, f.space(), operator, value])
        }
        "left_assignment_list" | "destructured_left_assignment" => targets(f, node),
        "right_assignment_list" | "exceptions" => {
            let elements: Vec<Node> = node.code_children().collect();
            lists::aligned(f, &elements)
        }
        "binary" => operators(f, node, Continuation::Indent),
        "conditional" => conditional(f, node)?,
        "range" => range(f, node)?,
        "unary" => unary(f, node)?,
        "parenthesized_statements" => parenthesized(f, node),
        "splat_argument"
        | "hash_splat_argument"
        | "block_argument"
        | "rest_assignment"
        | "splat_parameter"
        | "hash_splat_parameter"
        | "block_parameter"
        | "variable_reference_pattern" => {
            let operator = f.text(node.first_child()?.text());
            f.concat([
                operator,
                only_child().map_or(f.empty(), |child| f.node(child)),
            ])
        }
        "hash_splat_nil" => f.text("**nil"),
        "pair" => pair(f, node)?,
        _ => {
            return statement(f, node)
                .or_else(|| parameter(f, node))
                .or_else(|| pattern(f, node));
        }
    })
}

/// Statements without a suite, and values with a modifier.
// code-gauge-allow functionNcss -- one arm per kind of statement
fn statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "rescue_modifier" => modifier(f, node, "rescue", node.field("handler")?)?,
        "if_modifier" | "unless_modifier" => {
            let keyword = if node.kind() == "if_modifier" {
                "if"
            } else {
                "unless"
            };
            let modifier = modifier(f, node, keyword, node.field("condition")?)?;
            compounds::condition_first(f, node, keyword, modifier).unwrap_or(modifier)
        }
        "while_modifier" => modifier(f, node, "while", node.field("condition")?)?,
        "until_modifier" => modifier(f, node, "until", node.field("condition")?)?,
        "return" | "break" | "next" | "yield" | "redo" | "retry" => {
            let keyword = f.text(node.kind());
            let Some(value) = node.code_children().next() else {
                return Some(keyword);
            };
            let is_tight = value.kind() == "argument_list" && calls::has_parentheses(value);
            let space = if is_tight { f.empty() } else { f.space() };
            f.concat([keyword, space, f.node(value)])
        }
        "undef" => {
            let names = node.code_children().map(|name| f.node(name));
            f.concat([f.text("undef "), f.join(f.text(", "), names)])
        }
        "alias" => {
            let names = node.code_children().map(|name| f.node(name));
            f.concat([f.text("alias "), f.join(f.space(), names)])
        }
        _ => return None,
    })
}

fn range<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let part = |field| node.field(field).map_or(f.empty(), |part| f.node(part));
    let operator = f.text(node.field("operator")?.kind());
    let end = node
        .code_children()
        .last()
        .filter(|last| last.start() > node.field("operator").map_or(0, Node::start));
    let end = end.map_or(f.empty(), |end| f.node(end));
    Some(f.concat([part("begin"), operator, end]))
}

fn unary<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let operator = node.field("operator")?;
    let operand = node.field("operand")?;
    let is_word = matches!(operator.kind(), "not" | "defined?");
    let is_number = matches!(operator.kind(), "-" | "+")
        && operand.text().starts_with(|c: char| c.is_ascii_digit());
    // `not (a).b` is not `not(a).b`, and `- 1.abs` is not `-1.abs`.
    let has_space = operand.start() > operator.end() && (is_word || is_number);
    let space = if has_space { f.space() } else { f.empty() };
    Some(f.concat([f.text(operator.kind()), space, f.node(operand)]))
}

/// The parameters of a function or a block.
fn parameter<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "method_parameters" => lists::parameters(f, node),
        "lambda_parameters" => {
            let content = inline(f, node);
            if content == f.empty() {
                content
            } else {
                f.concat([f.text("("), content, f.text(")")])
            }
        }
        "block_parameters" => f.concat([f.text("|"), inline(f, node), f.text("|")]),
        "destructured_parameter" => f.concat([f.text("("), inline(f, node), f.text(")")]),
        "optional_parameter" => {
            let [name, value] = ["name", "value"].map(|field| node.field(field));
            f.concat([f.node(name?), f.text(" = "), f.node(value?)])
        }
        "keyword_parameter" => {
            let name = f.concat([f.node(node.field("name")?), f.text(":")]);
            match node.field("value") {
                Some(value) => f.concat([name, f.space(), f.node(value)]),
                None => name,
            }
        }
        _ => return None,
    })
}

/// The children of `node` between its brackets on one line.
fn inline<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = Vec::new();
    let mut needs_space = false;
    for child in node.children().filter(|child| !child.is_extra()) {
        match child.kind() {
            "(" | ")" | "|" if !child.is_named() => {}
            separator @ ("," | ";") => {
                parts.push(f.text(separator));
                needs_space = true;
            }
            _ => {
                if needs_space {
                    parts.push(f.space());
                }
                parts.push(f.node(child));
                needs_space = false;
            }
        }
    }
    if parts.is_empty() {
        f.empty()
    } else {
        f.concat(parts)
    }
}

fn targets<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let content = inline(f, node);
    if node.kind() == "destructured_left_assignment" {
        f.concat([f.text("("), content, f.text(")")])
    } else {
        content
    }
}

/// The value of `assignment` with the space or the line break before it.
// code-gauge-allow functionNcss -- one arm per kind of value
pub fn assigned<'a>(f: &Formatter<'a>, assignment: Node<'a>, value: Node<'a>) -> Doc {
    let inner = parentheses::unwrapped(value);
    if f.has_dangling_comments(assignment) {
        let comments = f.dangling(assignment).into_iter();
        let comments = comments.map(|(comment, doc)| {
            if suites::starts_line(comment) {
                f.concat([f.hard_line(), doc])
            } else {
                f.line_suffix(f.concat([f.space(), doc]))
            }
        });
        let comments = f.concat(comments);
        return f.indent(f.concat([comments, f.hard_line(), f.node(value)]));
    }
    if suites::is_checked(f, assignment.start()..value.end()) {
        let protected = if matches!(inner.kind(), "binary" | "conditional") {
            suites::written(f, value)
        } else {
            f.node(value)
        };
        return f.concat([f.space(), protected]);
    }
    match inner.kind() {
        _ if starts_with_keyword(inner) => f.indent(f.concat([f.hard_line(), f.node(value)])),
        "binary" => {
            let content = |continuation| {
                f.concat([
                    f.leading_comments(value),
                    operators(f, inner, continuation),
                    f.trailing_comments(inner),
                ])
            };
            let below = f.group(f.indent(f.concat([f.line(), content(Continuation::None)])));
            let opens = inner.field("right").is_some_and(|right| {
                matches!(right.kind(), "array" | "hash") && right.code_children().next().is_some()
            }) && inner
                .field("left")
                .is_some_and(|left| left.kind() != "binary");
            if opens && f.comments_in(inner.range()).is_empty() {
                let here = f.concat([f.space(), content(Continuation::Indent)]);
                return f.conditional_group([below, here]);
            }
            below
        }
        "conditional" => f.group(f.indent(f.concat([f.line(), f.node(value)]))),
        "string" | "chained_string" | "scope_resolution" | "identifier" | "constant"
        | "simple_symbol" | "integer" | "float" | "regex" => {
            f.next_line_if_fits(f.space(), f.node(value))
        }
        _ => f.concat([f.space(), f.node(value)]),
    }
}

/// Whether the value has lines that would look like statements of the code around it.
fn starts_with_keyword(value: Node) -> bool {
    let first = std::iter::successors(Some(value), |value| match value.kind() {
        "call" => value.field("receiver"),
        "element_reference" => value.field("object"),
        _ => None,
    });
    first.last().is_some_and(|first| {
        matches!(
            first.kind(),
            "if" | "unless"
                | "case"
                | "case_match"
                | "while"
                | "until"
                | "for"
                | "class"
                | "module"
                | "singleton_class"
        )
    })
}

/// How loosely an operator binds, lowest first.
fn rank(operator: &str) -> u32 {
    match operator {
        "and" | "or" => 0,
        "||" => 1,
        "&&" => 2,
        "<=>" | "==" | "===" | "!=" | "=~" | "!~" => 3,
        "<" | "<=" | ">" | ">=" => 4,
        "|" | "^" => 5,
        "&" => 6,
        "<<" | ">>" => 7,
        "+" | "-" => 8,
        "*" | "/" | "%" => 9,
        _ => 10,
    }
}

/// Operators that bind equally, each at the end of a line if they do not fit on one: a line that
/// starts with an operator is another statement.
pub fn operators<'a>(f: &Formatter<'a>, node: Node<'a>, continuation: Continuation) -> Doc {
    let operator = |node: Node<'a>| node.field("operator").map_or("", Node::kind);
    let level = rank(operator(node));
    let mut nodes = vec![node];
    // `a + b + c` is `(a + b) + c`, which nests deeply.
    let mut left = node.field("left");
    while let Some(inner) = left.filter(|left| {
        left.kind() == "binary" && rank(operator(*left)) == level && !f.has_leading_comments(*left)
    }) {
        nodes.push(inner);
        left = inner.field("left");
    }
    let first = left.map_or(f.empty(), |left| f.node(left));
    if let Some(opened) = opened(f, node, &nodes, first) {
        let separated = separated_operators(f, first, &nodes, continuation);
        return f.conditional_group([separated, opened, separated]);
    }
    let is_tight = level == 10
        && nodes.len() == 1
        && node.code_children().all(|child| {
            matches!(
                child.kind(),
                "identifier" | "integer" | "float" | "constant" | "instance_variable"
            )
        });
    if is_tight {
        let right = node.field("right").map_or(f.empty(), |right| f.node(right));
        return f.concat([first, f.text("**"), right]);
    }
    separated_operators(f, first, &nodes, continuation)
}

/// A single operator on one line with the brackets that its right side opens.
fn opened<'a>(f: &Formatter<'a>, node: Node<'a>, nodes: &[Node<'a>], left: Doc) -> Option<Doc> {
    let right = node.field("right").filter(|_| nodes.len() == 1)?;
    // `[…].sort` opens at its start too.
    let value = std::iter::successors(Some(right), |value| {
        let is_name =
            value.kind() == "call" && value.field("arguments").or(value.field("block")).is_none();
        value.field("receiver").filter(|_| is_name)
    });
    let is_open = value.last().is_some_and(|value| {
        matches!(value.kind(), "array" | "hash") && value.code_children().next().is_some()
    });
    if !is_open || !f.comments_in(node.range()).is_empty() {
        return None;
    }
    let operator = node.field("operator")?.kind();
    let right = f.node(right);
    Some(f.concat([left, f.space(), f.text(operator), f.space(), right]))
}

fn separated_operators<'a>(
    f: &Formatter<'a>,
    first: Doc,
    nodes: &[Node<'a>],
    continuation: Continuation,
) -> Doc {
    let mut rest = Vec::new();
    for (index, &inner) in nodes.iter().enumerate().rev() {
        let operator = inner.field("operator").map_or("", Node::kind);
        rest.extend([f.space(), f.text(operator), f.line()]);
        rest.extend(inner.field("right").map(|right| f.node(right)));
        // Those of the first node are for the caller to print.
        if index > 0 {
            rest.push(f.trailing_comments(inner));
        }
    }
    let rest = f.concat(rest);
    let rest = match continuation {
        Continuation::None => rest,
        Continuation::Indent => f.indent(rest),
        Continuation::Double => f.indent(f.indent(rest)),
    };
    // The end of a value with several lines, such as a block, has room for a single operation.
    let is_commented = nodes
        .iter()
        .filter_map(|node| node.field("left"))
        .any(|left| f.has_trailing_comments(left));
    if nodes.len() == 1 && !is_commented {
        return f.concat([first, f.group(rest)]);
    }
    // The outermost left subtree contains every earlier operand in the chain.
    let is_apart = nodes
        .first()
        .and_then(|node| node.field("left"))
        .is_some_and(suites::has_statement_lines);
    let line_break = if is_apart {
        f.break_parent()
    } else {
        f.empty()
    };
    f.group(f.concat([line_break, first, rest]))
}

/// What decides whether the code below or before it runs.
pub fn condition<'a>(f: &Formatter<'a>, node: Node<'a>, continuation: Continuation) -> Doc {
    let inner = parentheses::unwrapped(node);
    if inner.kind() != "binary" {
        return f.node(node);
    }
    f.concat([
        f.leading_comments(node),
        operators(f, inner, continuation),
        f.trailing_comments(inner),
    ])
}

fn modifier<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    keyword: &'static str,
    condition: Node<'a>,
) -> Option<Doc> {
    let body = node.field("body")?;
    // In `return (a ? b : c) if d` the parentheses separate the two conditions.
    let argument = body.code_children().next().filter(|arguments| {
        matches!(body.kind(), "return" | "break" | "next")
            && arguments.kind() == "argument_list"
            && arguments.children().nth(1).is_none()
    });
    let value = argument.and_then(|arguments| arguments.first_child());
    let body = match value {
        Some(value)
            if value.kind() == "parenthesized_statements"
                && parentheses::unwrapped(value).kind() == "conditional" =>
        {
            f.concat([
                f.text(body.kind()),
                f.text(" ("),
                f.node(value),
                f.text(")"),
            ])
        }
        _ => f.node(body),
    };
    let condition = self::condition(f, condition, Continuation::Indent);
    Some(f.concat([body, f.space(), f.text(keyword), f.space(), condition]))
}

fn conditional<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let [condition, consequence, alternative] =
        ["condition", "consequence", "alternative"].map(|field| node.field(field));
    let cases = f.concat([
        f.line(),
        f.node(consequence?),
        f.text(" :"),
        f.line(),
        f.node(alternative?),
    ]);
    Some(f.group(f.concat([f.node(condition?), f.text(" ?"), f.indent(cases)])))
}

fn parenthesized<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let statements: Vec<Node> = node
        .code_children()
        .filter(|child| child.kind() != "empty_statement")
        .collect();
    if f.has_dangling_comments(node) {
        let section = suites::section(f, node, f.text("("), Some(node));
        return f.concat([section, f.hard_line(), f.text(")")]);
    }
    if statements.is_empty() {
        return f.text("()");
    }
    if let (true, [statement]) = (parentheses::is_dropped(node), &statements[..]) {
        return f.node(*statement);
    }
    let separator = f.concat([f.if_break(f.empty(), f.text(";")), f.line()]);
    let content = match statements[..] {
        [statement] => condition(f, statement, Continuation::None),
        _ => f.join(
            separator,
            statements.iter().map(|&statement| f.node(statement)),
        ),
    };
    let content = f.indent(f.concat([f.soft_line(), content]));
    f.group(f.concat([f.text("("), content, f.soft_line(), f.text(")")]))
}

fn pair<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let key = f.node(node.field("key")?);
    let is_arrow = node.children().any(|child| child.kind() == "=>");
    let key = f.concat([key, f.text(if is_arrow { " =>" } else { ":" })]);
    Some(match node.field("value") {
        Some(value) => f.concat([key, f.space(), f.node(value)]),
        None => key,
    })
}

/// A function literal, `opened` if its body is on lines of its own.
pub fn lambda<'a>(f: &Formatter<'a>, node: Node<'a>, opened: bool) -> Doc {
    let parameters = node
        .field("parameters")
        .map_or(f.empty(), |parameters| f.node(parameters));
    let body = node.field("body").map_or(f.empty(), |body| {
        if opened {
            calls::block_forms(f, body).1
        } else {
            f.node(body)
        }
    });
    f.concat([f.text("->"), parameters, f.space(), body])
}

/// Patterns of `case … in`.
// code-gauge-allow functionCognitiveComplexity -- one arm per kind of pattern
// code-gauge-allow functionNcss -- one arm per kind of pattern
fn pattern<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "pattern" => f.node(node.code_children().next()?),
        "match_pattern" | "test_pattern" => {
            let is_match = node.kind() == "match_pattern";
            let value = f.node(node.field("value")?);
            let operator = f.text(if is_match { " => " } else { " in " });
            f.concat([value, operator, f.node(node.field("pattern")?)])
        }
        "as_pattern" => {
            let value = f.node(node.field("value")?);
            f.concat([value, f.text(" => "), f.node(node.field("name")?)])
        }
        "alternative_pattern" => {
            let separator = f.concat([f.text(" |"), f.line()]);
            let patterns = node.code_children().map(|pattern| f.node(pattern));
            f.group(f.indent(f.join(separator, patterns)))
        }
        "parenthesized_pattern" => f.concat([
            f.text("("),
            f.node(node.code_children().next()?),
            f.text(")"),
        ]),
        "expression_reference_pattern" => {
            f.concat([f.text("^("), f.node(node.field("value")?), f.text(")")])
        }
        "keyword_pattern" => pair(f, node)?,
        "array_pattern" | "find_pattern" | "hash_pattern" => {
            let class = node.field("class");
            let is_part =
                |child: &Node| child.is_named() && Some(child.index()) != class.map(Node::index);
            let mut elements: Vec<Node> = node.code_children().filter(is_part).collect();
            // `a,` matches a longer array too.
            let ends_open = elements.last().is_some_and(|last| last.text() == ",");
            if ends_open {
                elements.pop();
            }
            let has_last_comma = ends_open
                || node
                    .children()
                    .filter(|child| !child.is_extra() && !matches!(child.kind(), "]" | ")" | "}"))
                    .last()
                    .is_some_and(|child| child.kind() == ",");
            let mut content = lists::separated(f, &elements, false);
            if has_last_comma {
                content = f.concat([content, f.text(",")]);
            }
            let open = node
                .children()
                .find(|child| matches!(child.kind(), "[" | "(" | "{"));
            let Some(open) = open else {
                return Some(f.group(f.indent(content)));
            };
            let (brackets, padding) = match open.kind() {
                "[" => (["[", "]"], f.soft_line()),
                "(" => (["(", ")"], f.soft_line()),
                _ => (
                    ["{", "}"],
                    if elements.is_empty() {
                        f.soft_line()
                    } else {
                        f.line()
                    },
                ),
            };
            let content = if elements.is_empty() {
                f.empty()
            } else {
                content
            };
            let class = class.map_or(f.empty(), |class| f.node(class));
            f.concat([class, lists::enclosed(f, node, brackets, padding, content)])
        }
        _ => return None,
    })
}
