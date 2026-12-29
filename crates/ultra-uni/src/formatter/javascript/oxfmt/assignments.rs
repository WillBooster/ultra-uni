//! Where a line breaks between a name and its value.

use super::{
    super::{
        bare, calls::has_only_short_arguments, child, classes, expressions, jsx, operators,
        parentheses, types,
    },
    chains, is_call,
};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// How a value follows its operator.
enum Layout {
    /// On the same line, whatever its length.
    Inline,
    /// On the same line, below a target that may take several.
    AfterBrokenTarget,
    /// The same for a union, whose lines start on the next one.
    BelowBrokenTarget,
    /// On the next line if it does not fit on this one as a whole.
    Below,
    /// On the next line only if even its first part does not fit on this one.
    Fluid,
}

/// What gets a value.
pub struct Target<'a> {
    /// The declarator, the assignment, the pair, the field, or the type alias.
    pub owner: Node<'a>,
    pub doc: Doc,
    /// Whether it is a key about as wide as the indentation.
    pub is_short: bool,
}

/// `target`, `operator`, and `right`, the value on the same line if it can start there.
pub fn assign<'a>(f: &Formatter<'a>, target: &Target<'a>, operator: &str, right: Node<'a>) -> Doc {
    let value = f.node(right);
    let operator = f.text(operator.to_owned());
    let left = f.concat([f.group(target.doc), operator]);
    f.group(match layout(f, target, right) {
        Layout::Inline => f.concat([left, f.space(), value]),
        Layout::AfterBrokenTarget => f.concat([target.doc, operator, f.space(), f.group(value)]),
        Layout::BelowBrokenTarget => {
            let below = f.group(f.indent(f.concat([f.soft_line(), value])));
            f.concat([target.doc, operator, f.space(), below])
        }
        Layout::Below => {
            let below = f.indent(f.concat([f.line(), value]));
            f.concat([left, f.group(below)])
        }
        Layout::Fluid => {
            let id = f.group_id();
            let line = f.group_with_id(id, f.indent(f.line()));
            f.concat([
                left,
                line,
                f.line_suffix_boundary(),
                f.indent_if_group_breaks(id, f.group(value)),
            ])
        }
    })
}

fn layout<'a>(f: &Formatter<'a>, target: &Target<'a>, right: Node<'a>) -> Layout {
    let value = bare(f, right);
    let is_require = value.kind() == "call_expression"
        && child(value, "function").is_some_and(|function| function.text() == "require");
    if is_require {
        return Layout::Inline;
    }
    if breaks_target(f, target, value) {
        return Layout::AfterBrokenTarget;
    }
    let is_elaborate = has_elaborate_type_parameters(target.owner);
    if breaks_after_operator(f, target, value) {
        return if is_elaborate && value.kind() == "union_type" {
            Layout::BelowBrokenTarget
        } else {
            Layout::Below
        };
    }
    if is_elaborate {
        return Layout::AfterBrokenTarget;
    }
    let stays = target.is_short
        || matches!(value.kind(), "class" | "true" | "false" | "number")
        || expressions::is_template(value);
    if stays && !f.has_line(target.doc) {
        return Layout::Inline;
    }
    Layout::Fluid
}

/// Whether `node` is the value of a variable.
pub fn is_declared(node: Node) -> bool {
    parentheses::context(node).is_some_and(|parent| parent.kind() == "variable_declarator")
}

/// `a = b = value`, with a line for each target if they do not fit on one.
pub fn assignment_chain<'a>(
    f: &Formatter<'a>,
    targets: Vec<(Node<'a>, &str)>,
    value: Node<'a>,
    is_nested: bool,
) -> Doc {
    let targets = targets.into_iter().map(|(target, operator)| {
        f.concat([f.node(target), f.space(), f.text(operator.to_owned())])
    });
    let mut targets = targets.collect::<Vec<_>>().into_iter();
    let first = targets.next().unwrap_or(f.empty());
    let mut rest: Vec<Doc> = targets.flat_map(|target| [f.line(), target]).collect();
    let arrow = bare(f, value);
    let returns_arrow = arrow.kind() == "arrow_function"
        && child(arrow, "body").is_some_and(|body| bare(f, body).kind() == "arrow_function");
    rest.push(if returns_arrow {
        f.concat([f.space(), f.node(value)])
    } else {
        f.indent(f.concat([f.line(), f.node(value)]))
    });
    let rest = f.concat(rest);
    if is_nested {
        f.concat([first, rest])
    } else {
        f.group(f.concat([first, f.group(f.indent(rest))]))
    }
}

/// Whether the lines of the target break before those of the value.
fn breaks_target<'a>(f: &Formatter<'a>, target: &Target<'a>, value: Node<'a>) -> bool {
    let (name, is_declarator) = match target.owner.kind() {
        "variable_declarator" => ("name", true),
        "assignment_expression" => ("left", false),
        _ => return false,
    };
    if child(target.owner, name).is_some_and(is_elaborate_pattern) {
        return true;
    }
    is_declarator
        && (child(target.owner, "type").is_some_and(is_elaborate_type)
            || value.kind() == "arrow_function" && f.has_line(target.doc))
}

/// Whether `pattern` takes apart more than two properties and does more than naming one.
fn is_elaborate_pattern(pattern: Node) -> bool {
    pattern.kind() == "object_pattern"
        && pattern.code_children().nth(2).is_some()
        && pattern
            .code_children()
            .any(|member| matches!(member.kind(), "pair_pattern" | "object_assignment_pattern"))
}

/// Whether `annotation` is a type with several arguments, one of which has arguments itself.
fn is_elaborate_type(annotation: Node) -> bool {
    annotation
        .code_children()
        .next()
        .filter(|annotation| annotation.kind() == "generic_type")
        .and_then(|annotation| {
            annotation
                .code_children()
                .find(|part| part.kind() == "type_arguments")
        })
        .is_some_and(|arguments| {
            arguments.code_children().nth(1).is_some()
                && arguments
                    .code_children()
                    .any(|it| matches!(it.kind(), "generic_type" | "conditional_type"))
        })
}

fn has_elaborate_type_parameters(owner: Node) -> bool {
    owner.kind() == "type_alias_declaration"
        && child(owner, "type_parameters").is_some_and(|parameters| {
            parameters.code_children().nth(1).is_some()
                && parameters.code_children().any(|parameter| {
                    child(parameter, "constraint").is_some() || child(parameter, "value").is_some()
                })
        })
}

fn breaks_after_operator<'a>(f: &Formatter<'a>, target: &Target<'a>, value: Node<'a>) -> bool {
    let value = match super::core(f, value) {
        core if matches!(core.kind(), "sequence_expression" | "assignment_expression") => core,
        _ => value,
    };
    match value.kind() {
        _ if jsx::is_element(value) => false,
        "binary_expression" => operators::is_breakable_binary(f, value),
        "ternary_expression" => operators::has_breakable_condition(f, value),
        "class" => classes::is_decorated(value),
        "sequence_expression" => true,
        "assignment_expression" => {
            target.owner.kind() == "variable_declarator"
                && child(value, "right")
                    .is_some_and(|right| bare(f, right).kind() == "assignment_expression")
        }
        "union_type" => !types::hugs_union(f, value),
        "conditional_type" => value
            .code_children()
            .take(2)
            .any(|part| part.kind() == "generic_type" || child(part, "type_parameters").is_some()),
        _ if target.is_short => false,
        _ => {
            let mut core = value;
            while matches!(
                core.kind(),
                "unary_expression"
                    | "await_expression"
                    | "non_null_expression"
                    | "yield_expression"
            ) && let Some(inner) = core.code_children().last()
            {
                core = bare(f, inner);
            }
            core.kind() == "string" || is_poorly_breakable(f, core)
        }
    }
}

/// Whether the only places to break in a chain are inside nearly empty parentheses.
// code-gauge-allow duplicateLines -- the profiles stop at different links
fn is_poorly_breakable<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let mut last_call = None;
    let mut current = node;
    loop {
        let next = match current.kind() {
            "call_expression" if is_call(current) => {
                if !has_only_short_arguments(f, current) || has_elaborate_arguments(f, current) {
                    return false;
                }
                last_call = last_call.or(Some(current));
                child(current, "function")
            }
            "member_expression" | "subscript_expression" => child(current, "object"),
            "non_null_expression" => current.code_children().next(),
            _ => break,
        };
        let Some(next) = next else {
            return false;
        };
        current = bare(f, next);
    }
    current.index() != node.index()
        && matches!(current.kind(), "identifier" | "this")
        && !last_call.is_some_and(|call| chains::is_breakable_chain(f, call))
}

/// Whether the type arguments of `call` can take several lines.
fn has_elaborate_arguments<'a>(f: &Formatter<'a>, call: Node<'a>) -> bool {
    child(call, "type_arguments").is_some_and(|arguments| {
        arguments.code_children().nth(1).is_some()
            || arguments.code_children().next().is_some_and(|only| {
                matches!(
                    only.kind(),
                    "union_type" | "intersection_type" | "object_type"
                )
            })
            || f.forces_break(f.node(arguments))
    })
}

/// Whether the outermost parentheses around `node` are a value in an assignment, a declaration, or
/// an object, which indents what is below its first line.
pub fn is_indented_value(node: Node) -> bool {
    parentheses::context(node).is_some_and(|parent| {
        matches!(
            parent.kind(),
            "assignment_expression"
                | "augmented_assignment_expression"
                | "variable_declarator"
                | "pair"
                | "field_definition"
        )
    })
}
