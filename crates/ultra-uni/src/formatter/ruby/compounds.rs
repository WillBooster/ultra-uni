//! Definitions and control flow, which have suites.

use super::{
    expressions::{self, Continuation},
    is_suite, lists,
    suites::{self, section},
};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// The document of code that has a suite or is one, or `None` if `node` is something else.
// code-gauge-allow functionNcss -- one arm per kind of node
pub fn compound<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let header = |keyword: &'static str| {
        let value = node.field("condition")?;
        let value = expressions::condition(f, value, Continuation::Double);
        Some(f.concat([f.text(keyword), f.space(), value]))
    };
    Some(match node.kind() {
        "program" => program(f, node),
        "class" => {
            let mut parts = vec![f.text("class "), f.node(node.field("name")?)];
            if let Some(superclass) = node.field("superclass") {
                let value = superclass.code_children().next()?;
                parts.extend([f.text(" < "), f.node(value)]);
            }
            definition(f, node, f.concat(parts))
        }
        "module" => {
            let name = f.node(node.field("name")?);
            definition(f, node, f.concat([f.text("module "), name]))
        }
        "singleton_class" => {
            let value = f.node(node.field("value")?);
            definition(f, node, f.concat([f.text("class << "), value]))
        }
        "method" | "singleton_method" => method(f, node)?,
        "if" => conditional(f, node, header("if")?),
        "unless" => conditional(f, node, header("unless")?),
        kind @ ("while" | "until") => {
            let keyword = if kind == "while" { "while" } else { "until" };
            let header = header(keyword)?;
            ended(f, section(f, node, header, node.field("body")))
        }
        "for" => {
            let pattern = f.node(node.field("pattern")?);
            let value = f.node(node.field("value")?.code_children().next()?);
            let header = f.concat([f.text("for "), pattern, f.text(" in "), value]);
            ended(f, section(f, node, header, node.field("body")))
        }
        "case" | "case_match" => case(f, node),
        "else" => section(f, node, f.text("else"), Some(node)),
        "ensure" => section(f, node, f.text("ensure"), Some(node)),
        "rescue" => rescue(f, node)?,
        "begin" => ended(f, section(f, node, f.text("begin"), Some(node))),
        "begin_block" | "end_block" => {
            let open = if node.kind() == "begin_block" {
                "BEGIN {"
            } else {
                "END {"
            };
            f.concat([
                section(f, node, f.text(open), Some(node)),
                f.hard_line(),
                f.text("}"),
            ])
        }
        // The other suites are parts of the headers above.
        kind if kind != "parenthesized_statements" && is_suite(kind) => {
            suites::suite(f, node, 0..node.end(), None)
                .lines
                .unwrap_or(f.empty())
        }
        _ => return None,
    })
}

fn case<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let header = match node.field("value") {
        Some(value) => f.concat([
            f.text("case "),
            expressions::condition(f, value, Continuation::Double),
        ]),
        None => f.text("case"),
    };
    let mut parts = vec![section(f, node, header, None)];
    let clauses = node
        .code_children()
        .filter(|child| super::is_clause(child.kind()));
    let is_table = is_table(f, node);
    for clause in clauses {
        parts.push(f.hard_line());
        if clause.kind() != "else" && f.blank_lines_before(clause) > 0 {
            parts.push(f.hard_line());
        }
        parts.push(f.leading_comments(clause));
        parts.push(f.nested(|| self::clause(f, clause, is_table).unwrap_or(f.empty())));
        parts.push(f.trailing_comments(clause));
    }
    ended(f, f.concat(parts))
}

fn rescue<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let mut parts = vec![f.text("rescue")];
    if let Some(exceptions) = node.field("exceptions") {
        parts.extend([f.space(), f.node(exceptions)]);
    }
    if let Some(variable) = node.field("variable") {
        let variable = f.node(variable.code_children().next()?);
        parts.extend([f.text(" => "), variable]);
    }
    Some(section(f, node, f.concat(parts), node.field("body")))
}

fn ended(f: &Formatter, body: Doc) -> Doc {
    f.concat([body, f.hard_line(), f.text("end")])
}

fn program<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let suite = suites::suite(f, node, 0..node.source().len() + 1, None);
    let mut parts = suite.header;
    parts.extend(suite.lines);
    if let Some(data) = node
        .children()
        .find(|child| child.kind() == "uninterpreted")
    {
        if !parts.is_empty() {
            parts.push(f.hard_line());
            let marker = node.source()[..data.start()].trim_end();
            let before = marker.strip_suffix("__END__").unwrap_or(marker);
            if before.ends_with("\n\n") {
                parts.push(f.hard_line());
            }
        }
        parts.extend([f.text("__END__"), f.literal(data.text())]);
    }
    f.concat(parts)
}

/// A class, a module, or a method, on one line if it is empty, because a second line would show
/// nothing.
fn definition<'a>(f: &Formatter<'a>, node: Node<'a>, header: Doc) -> Doc {
    let body = suites::body(node);
    if body.is_none() && !f.has_dangling_comments(node) {
        return f.concat([header, f.text("; end")]);
    }
    ended(f, section(f, node, header, body))
}

fn method<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let mut parts = vec![f.text("def ")];
    if let Some(object) = node.field("object") {
        let has_parentheses = node.children().any(|child| child.kind() == "(");
        let object = f.node(object);
        parts.push(if has_parentheses {
            f.concat([f.text("("), object, f.text(")")])
        } else {
            object
        });
        let operator = node
            .children()
            .find(|child| matches!(child.kind(), "." | "::"))?;
        parts.push(f.text(operator.kind()));
    }
    parts.push(f.text(node.field("name")?.text()));
    let is_endless = node.children().any(|child| child.kind() == "=");
    if let Some(parameters) = node.field("parameters") {
        let parameters = f.node(parameters);
        // Without explicit parentheses RDoc can read an endless body as the parameter list.
        parts.push(if is_endless && parameters == f.empty() {
            f.text("()")
        } else {
            parameters
        });
    }
    if is_endless {
        let value = expressions::assigned(f, node, node.field("body")?);
        parts.extend([f.text(" ="), value]);
        return Some(f.concat(parts));
    }
    Some(definition(f, node, f.concat(parts)))
}

fn conditional<'a>(f: &Formatter<'a>, node: Node<'a>, header: Doc) -> Doc {
    let mut parts = vec![section(f, node, header, node.field("consequence"))];
    let mut alternative = node.field("alternative");
    // A chain of `elsif` nests deeply.
    while let Some(clause) = alternative {
        let header = clause
            .field("condition")
            .filter(|_| clause.kind() == "elsif");
        parts.extend([f.hard_line(), f.leading_comments(clause)]);
        match header {
            Some(condition) => {
                let condition = expressions::condition(f, condition, Continuation::Double);
                let header = f.concat([f.text("elsif "), condition]);
                parts.push(section(f, clause, header, clause.field("consequence")));
            }
            None => parts.push(section(f, clause, f.text("else"), Some(clause))),
        }
        parts.push(f.trailing_comments(clause));
        alternative = clause.field("alternative");
    }
    ended(f, f.concat(parts))
}

/// The condition of a conditional without alternatives and the only statement that depends on it.
pub fn condition_and_statement<'a>(node: Node<'a>) -> Option<[Node<'a>; 2]> {
    let condition = node.field("condition")?;
    if let Some(body) = node.field("body") {
        return Some([condition, body]);
    }
    if node.field("alternative").is_some() {
        return None;
    }
    let is_statement = |child: &Node| child.kind() != "empty_statement";
    let mut statements = node
        .field("consequence")?
        .code_children()
        .filter(is_statement);
    match (statements.next(), statements.next()) {
        (Some(statement), None) => Some([condition, statement]),
        _ => None,
    }
}

fn nodes_in<'a>(node: Node<'a>) -> impl Iterator<Item = Node<'a>> {
    (node.index()..node.subtree_end()).map(move |index| node.at_index(index))
}

/// `node`, a statement printed as `modifier`, with its condition on a line above it if the two do
/// not fit on one line: a condition at the end of several lines is easy to miss. `None` if the
/// change of order could change the meaning.
pub fn condition_first<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    keyword: &'static str,
    modifier: Doc,
) -> Option<Doc> {
    let [condition, body] = condition_and_statement(node)?;
    // `a if b unless c`
    let outer = std::iter::successors(Some(node), |node| {
        let parent = node.parent()?;
        (matches!(parent.kind(), "if_modifier" | "unless_modifier")
            && node.field_name() == Some("body"))
        .then_some(parent)
    });
    let is_statement = outer
        .last()
        .and_then(|outer| outer.parent())
        .is_some_and(|parent| {
            is_suite(parent.kind()) && parent.kind() != "parenthesized_statements"
        });
    let assigns = |node: Node| {
        matches!(
            node.kind(),
            "assignment" | "operator_assignment" | "match_pattern" | "test_pattern" | "=~"
        )
    };
    // A variable exists only below the place that assigns it.
    let is_only_target = |node: Node| {
        let target = node
            .field("left")
            .filter(|_| node.kind().ends_with("assignment"));
        target.is_some_and(|target| match target.kind() {
            "identifier" => !nodes_in(condition)
                .any(|node| node.kind() == "identifier" && node.text() == target.text()),
            "instance_variable" | "global_variable" | "class_variable" | "constant" | "call"
            | "element_reference" => true,
            _ => false,
        })
    };
    // Moving a declaration under a condition can separate it from the documentation RDoc reads.
    let changes_scope = nodes_in(condition).any(assigns)
        || nodes_in(body).any(|node| {
            matches!(
                node.kind(),
                "class" | "module" | "method" | "singleton_method" | "singleton_class"
            ) || assigns(node) && !is_only_target(node)
        });
    if !is_statement || changes_scope || !f.comments_in(node.range()).is_empty() {
        return None;
    }
    let modifier = if suites::has_statement_lines(body) {
        f.concat([modifier, f.break_parent()])
    } else {
        modifier
    };
    let condition = expressions::condition(f, condition, Continuation::Double);
    let body = f.indent(f.concat([f.hard_line(), f.node(body)]));
    let block = f.concat([f.text(keyword), f.space(), condition, body]);
    Some(f.conditional_group([modifier, ended(f, block)]))
}

/// A clause of a `case`. Clauses that are all short and written with `then` stay on one line each,
/// like the rows of a table.
fn clause<'a>(f: &Formatter<'a>, node: Node<'a>, is_row: bool) -> Option<Doc> {
    let mut header = match node.kind() {
        "when" => when_header(f, node, is_row)?,
        "in_clause" => vec![f.text("in "), f.node(node.field("pattern")?)],
        _ => vec![f.text("else")],
    };
    if let Some(guard) = node.field("guard") {
        let keyword = if guard.kind() == "if_guard" {
            " if "
        } else {
            " unless "
        };
        let condition = guard.field("condition")?;
        let condition = expressions::condition(f, condition, Continuation::Double);
        header.extend([f.text(keyword), condition]);
    }
    let is_else = node.kind() == "else";
    let body = node.field("body").unwrap_or(node);
    let statement = body.code_children().next();
    if let Some(statement) = statement.filter(|_| is_row) {
        header.push(f.text(if is_else { " " } else { " then " }));
        header.push(f.node(statement));
        return Some(f.concat(header));
    }
    Some(section(f, node, f.concat(header), Some(body)))
}

fn when_header<'a>(f: &Formatter<'a>, node: Node<'a>, is_row: bool) -> Option<Vec<Doc>> {
    let is_value = |child: &Node| child.field_name() == Some("pattern") && child.is_named();
    let patterns: Vec<Node> = node.children().filter(is_value).collect();
    let mut header = vec![f.text("when "), lists::aligned(f, &patterns)];
    let last = patterns.last()?.code_children().next()?;
    if !is_row && last.kind() == "range" && last.field("end").is_none() {
        header.push(f.text(" then"));
    }
    Some(header)
}

/// The longest row of a table of clauses.
const MAX_ROW: usize = 80;

fn is_table<'a>(f: &Formatter<'a>, case: Node<'a>) -> bool {
    let is_row = |clause: Node<'a>| {
        let body = if clause.kind() == "else" {
            Some(clause)
        } else {
            clause.field("body")
        };
        let Some(body) = body else {
            return false;
        };
        let mut statements = body.code_children();
        let (Some(statement), None) = (statements.next(), statements.next()) else {
            return false;
        };
        let has_then = clause.kind() == "else"
            || body
                .first_child()
                .is_some_and(|child| child.kind() == "then");
        let code = &clause.source()[clause.start()..statement.end()];
        let words = code.split_whitespace();
        has_then
            && words.map(|word| word.len() + 1).sum::<usize>() <= MAX_ROW
            && !suites::has_statement_lines(statement)
            && !f.has_dangling_comments(clause)
            && !f.has_dangling_comments(body)
            && !f.forces_break(f.node_without_leading_comments(statement))
    };
    matches!(case.kind(), "case" | "case_match")
        && case
            .code_children()
            .filter(|child| super::is_clause(child.kind()))
            .all(is_row)
}
