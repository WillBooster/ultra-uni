//! The arguments of calls.

use super::{
    super::{
        Grouping, List, bare, child, expressions, functions, functions::ArrowPlace, has_comments,
        jsx, list, parentheses, unparenthesized,
    },
    arrows, chains, is_call, is_function,
};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

// code-gauge-allow duplicateLines -- a list with delimiters of its own
pub fn arguments<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let arguments: Vec<Node> = node.code_children().collect();
    let call = node.parent();
    let with_grouping = |grouping: Grouping| {
        list(
            f,
            &List {
                node,
                open: "(",
                close: ")",
                items: &arguments,
                separator: ",",
                edge: f.soft_line(),
                trailing_separator: false,
                grouping,
            },
        )
    };
    if arguments.is_empty() || f.has_dangling_comments(node) {
        return with_grouping(Grouping::Broken);
    }
    if call.is_some_and(|call| stays_on_line(f, call, &arguments)) {
        let docs = arguments.iter().map(|argument| f.node(*argument));
        let docs = f.join(f.text(", "), docs.collect::<Vec<_>>());
        return f.concat([f.text("("), docs, f.text(")")]);
    }
    let is_decorator = call
        .and_then(Node::parent)
        .is_some_and(|parent| parent.kind() == "decorator");
    let has_gap = arguments.iter().skip(1).any(|argument| {
        f.blank_lines_before(*argument) > 0 || f.has_comment_line_before(*argument)
    });
    if has_gap || !is_decorator && composes_functions(f, &arguments) {
        return with_grouping(Grouping::Broken);
    }
    if let Some(index) = hugged_argument(f, &arguments) {
        return hug(f, &arguments, index, with_grouping(Grouping::Broken));
    }
    if call.is_some_and(is_long_curried_call) {
        return with_grouping(Grouping::Outer);
    }
    with_grouping(Grouping::Own)
}

/// Whether the arguments start on the line of the call whatever their length.
fn stays_on_line<'a>(f: &Formatter<'a>, call: Node<'a>, arguments: &[Node<'a>]) -> bool {
    is_module_call(f, call, arguments)
        || is_test_call(f, call)
        || is_multiline_template(f, arguments)
        || is_effect(f, arguments)
}

/// Whether `call` names a module, as in `require("a")` and `import("a")`, or defines one as AMD
/// does.
pub fn is_module_call<'a>(f: &Formatter<'a>, call: Node<'a>, arguments: &[Node<'a>]) -> bool {
    let Some(function) = child(call, "function") else {
        return false;
    };
    if arguments.iter().any(|argument| has_comments(f, *argument)) {
        return false;
    }
    let is_name = matches!(arguments, [only] if only.kind() == "string");
    match function.text() {
        "import" | "require.resolve" | "require.resolve.paths" | "import.meta.resolve" => is_name,
        "require" => is_name || arguments.len() != 1,
        "define" => {
            let is_statement =
                parentheses::context(call).is_some_and(|it| it.kind() == "expression_statement");
            is_statement
                && match arguments {
                    [_] => true,
                    [names, _] => names.kind() == "array",
                    [name, names, _] => name.kind() == "string" && names.kind() == "array",
                    _ => false,
                }
        }
        _ => false,
    }
}

/// Whether `call` declares a test, as in `it("...", () => { ... })`.
pub fn is_test_call<'a>(f: &Formatter<'a>, call: Node<'a>) -> bool {
    let (Some(function), Some(list)) = (child(call, "function"), child(call, "arguments")) else {
        return false;
    };
    let arguments: Vec<Node> = list.code_children().take(4).collect();
    let declares_test = match arguments[..] {
        [only] if is_angular_wrapper(call) => {
            is_function(only)
                && call
                    .parent()
                    .filter(|parent| parent.kind() == "arguments")
                    .and_then(Node::parent)
                    .is_some_and(|parent| is_test_call(f, parent))
        }
        [only] => {
            matches!(
                function.text(),
                "beforeEach" | "beforeAll" | "afterEach" | "afterAll"
            ) && is_angular_wrapper(only)
        }
        [title, block] | [title, block, _] => {
            if !matches!(title.kind(), "string" | "template_string")
                || !is_test_name(function)
                || arguments.get(2).is_some_and(|it| it.kind() != "number")
            {
                return false;
            }
            let has_simple_head = || {
                child(block, "parameters").is_none_or(|it| it.code_children().nth(1).is_none())
                    && child(block, "body").is_some_and(|body| body.kind() == "statement_block")
            };
            is_angular_wrapper(block)
                || is_function(block) && (arguments.len() == 2 || has_simple_head())
        }
        _ => false,
    };
    declares_test
        && is_call(call)
        && child(call, "optional_chain").is_none()
        && !arguments.iter().any(|argument| has_comments(f, *argument))
}

/// Whether `function` belongs to the arguments of a call that declares a test, whose parameters
/// stay on one line.
pub fn is_in_test_call<'a>(f: &Formatter<'a>, function: Node<'a>) -> bool {
    is_function(function)
        && function
            .parent()
            .filter(|parent| parent.kind() == "arguments")
            .and_then(Node::parent)
            .is_some_and(|call| !is_angular_wrapper(call) && is_test_call(f, call))
}

/// Whether `element` is what a function returns to a call between braces of JSX, as in
/// `{items.map((item) => <Item />)}`.
pub fn is_mapped_element(element: Node) -> bool {
    parentheses::context(element)
        .filter(|arrow| arrow.kind() == "arrow_function")
        .and_then(Node::parent)
        .filter(|list| list.kind() == "arguments")
        .and_then(Node::parent)
        .and_then(parentheses::context)
        .is_some_and(|owner| owner.kind() == "jsx_expression")
}

fn is_angular_wrapper(call: Node) -> bool {
    is_call(call)
        && child(call, "function").is_some_and(|function| {
            matches!(
                function.text(),
                "async" | "inject" | "fakeAsync" | "waitForAsync"
            )
        })
}

fn is_test_name(mut function: Node) -> bool {
    let mut names = [""; 4];
    let mut start = names.len() - 1;
    while function.kind() == "member_expression" {
        if start == 0
            || function
                .children()
                .any(|part| part.is_extra() || part.kind() == "optional_chain")
        {
            return false;
        }
        let (Some(object), Some(property)) =
            (child(function, "object"), child(function, "property"))
        else {
            return false;
        };
        names[start] = property.text();
        start -= 1;
        function = object;
    }
    if function.kind() != "identifier" {
        return false;
    }
    names[start] = function.text();
    is_test_api(&names[start..])
}

fn is_test_api(names: &[&str]) -> bool {
    let is_common = |name: &str| {
        matches!(
            name,
            "only" | "skip" | "skipIf" | "runIf" | "concurrent" | "sequential" | "todo"
        )
    };
    match *names {
        ["Deno", "test"] => true,
        [
            "it" | "describe" | "test" | "bench" | "skip" | "xit" | "xdescribe" | "xtest" | "fit"
            | "fdescribe" | "ftest",
        ] => true,
        ["it", name] => is_common(name) || name == "fails",
        ["describe", name] => is_common(name) || name == "shuffle",
        ["bench", name] => matches!(name, "only" | "skip" | "todo"),
        ["test", name] => {
            is_common(name) || matches!(name, "fails" | "extend" | "step" | "fixme" | "describe")
        }
        ["test", "describe", name] => {
            matches!(name, "only" | "skip" | "fixme" | "parallel" | "serial")
        }
        ["test", "describe", "parallel" | "serial", "only"] => true,
        _ => false,
    }
}

/// Whether the only argument is a template on several lines that starts on the line of the call.
pub fn is_multiline_template<'a>(f: &Formatter<'a>, arguments: &[Node<'a>]) -> bool {
    let [only] = arguments else {
        return false;
    };
    let template = bare(f, *only);
    expressions::is_template(template)
        && expressions::is_multiline_template(template)
        && !super::starts_line(template)
        && !f.has_comment_line_before(*only)
        && !f.has_trailing_comments(*only)
}

/// Whether a call takes a function without parameters and a list, as React's hooks do:
/// `useEffect(() => { ... }, [a, b])`.
fn is_effect<'a>(f: &Formatter<'a>, arguments: &[Node<'a>]) -> bool {
    let (effect, dependencies) = match arguments {
        [effect, dependencies] => (*effect, *dependencies),
        [first, effect, dependencies] if first.kind() == "identifier" => (*effect, *dependencies),
        _ => return false,
    };
    effect.kind() == "arrow_function"
        && dependencies.kind() == "array"
        && arguments.iter().all(|argument| !has_comments(f, *argument))
        && child(effect, "parameters").is_some_and(|parameters| {
            parameters.code_children().next().is_none() && !f.has_dangling_comments(parameters)
        })
        && child(effect, "body").is_some_and(|body| body.kind() == "statement_block")
}

/// Whether a call combines functions, as in `pipe((a) => b, (c) => d)`.
fn composes_functions<'a>(f: &Formatter<'a>, arguments: &[Node<'a>]) -> bool {
    if arguments.len() < 2 {
        return false;
    }
    let arguments = || arguments.iter().map(|argument| bare(f, *argument));
    arguments().filter(|it| is_function(*it)).nth(1).is_some()
        || arguments().any(|argument| takes_function(chains::without_assertions(f, argument)))
}

pub fn takes_function(call: Node) -> bool {
    call.kind() == "call_expression"
        && child(call, "arguments")
            .is_some_and(|arguments| arguments.code_children().any(is_function))
}

/// Whether `call` is `f(a, b)` in `f(a, b)(c)`.
pub fn is_long_curried_call(call: Node) -> bool {
    let count = |call: Node| {
        child(call, "arguments")
            .filter(|arguments| arguments.kind() == "arguments")
            .map_or(0, |arguments| arguments.code_children().count())
    };
    call.kind() == "call_expression"
        && super::is_callee(call)
        && parentheses::context(call).is_some_and(|outer| {
            outer.kind() == "call_expression" && (1..count(call)).contains(&count(outer))
        })
}

/// The index of the argument whose brackets stay next to those of the call.
fn hugged_argument<'a>(f: &Formatter<'a>, arguments: &[Node<'a>]) -> Option<usize> {
    let (&last, others) = arguments.split_last()?;
    let is_commented =
        |argument: Node<'a>| f.has_leading_comments(argument) || f.has_trailing_comments(argument);
    if is_commented(last)
        || others
            .last()
            .is_some_and(|arg| arg.kind() == "spread_element")
            && others.iter().copied().any(is_commented)
    {
        return None;
    }
    let last = bare(f, last);
    if can_hug(f, last) {
        return hugs_last(last, others).then_some(others.len());
    }
    let [first] = others else {
        return None;
    };
    if is_commented(*first) {
        return None;
    }
    let first = bare(f, *first);
    let hugs_first = is_function(first)
        && !has_comments(f, first)
        && child(first, "body").is_some_and(|body| body.kind() == "statement_block")
        && !is_function(last)
        && last.kind() != "ternary_expression"
        && is_short(f, last);
    hugs_first.then_some(0)
}

fn hugs_last(last: Node, others: &[Node]) -> bool {
    let Some(mut previous) = others.last().copied() else {
        return true;
    };
    while previous.kind() == "parenthesized_expression"
        && let Some(inner) = previous.code_children().next()
    {
        previous = inner;
    }
    if previous.kind() == last.kind() {
        return false;
    }
    if last.kind() != "array" {
        return true;
    }
    !(others.len() == 1 && previous.kind() == "arrow_function")
        && !last.code_children().all(expressions::is_number)
}

fn can_hug<'a>(f: &Formatter<'a>, value: Node<'a>) -> bool {
    if has_comments(f, value) && !f.has_dangling_comments(value) {
        return false;
    }
    match value.kind() {
        "object" | "array" => {
            value.code_children().next().is_some() || f.has_dangling_comments(value)
        }
        "as_expression" | "satisfies_expression" | "type_assertion" => value
            .code_children()
            .find(|part| part.kind() != "type_arguments")
            .is_some_and(|inner| can_hug(f, unparenthesized(f, inner))),
        "function_expression" | "generator_function" => true,
        "arrow_function" => hugs_arrow(f, value, false),
        _ => false,
    }
}

fn hugs_arrow<'a>(f: &Formatter<'a>, arrow: Node<'a>, is_returned: bool) -> bool {
    let Some(body) = child(arrow, "body") else {
        return false;
    };
    let body = super::core(f, body);
    match body.kind() {
        "statement_block" | "object" | "array" => true,
        "arrow_function" => hugs_arrow(f, body, true),
        _ if jsx::is_element(body) => true,
        "ternary_expression" => !is_returned,
        _ => {
            let call = chains::without_assertions(f, body);
            !is_returned
                && is_call(call)
                && child(call, "function").is_none_or(|function| function.kind() != "import")
        }
    }
}

/// Whether a second argument leaves the attention to the function before it.
fn is_short<'a>(f: &Formatter<'a>, value: Node<'a>) -> bool {
    let is_part_simple =
        |field: &str| child(value, field).is_some_and(|part| chains::is_simple_at(f, part, 1));
    match value.kind() {
        "binary_expression" => is_part_simple("left") && is_part_simple("right"),
        "as_expression" | "satisfies_expression" => {
            let mut parts = value.code_children();
            let (Some(inner), Some(annotation)) = (parts.next(), parts.next()) else {
                return false;
            };
            chains::is_simple_at(f, inner, 1) && is_simple_type(annotation)
        }
        "regex" => true,
        "call_expression" | "new_expression" => {
            child(value, "arguments").is_none_or(|it| it.code_children().nth(1).is_none())
                && chains::is_simple_at(f, value, 0)
        }
        _ => chains::is_simple_at(f, value, 0),
    }
}

fn is_simple_type(mut annotation: Node) -> bool {
    for _ in 0..2 {
        if annotation.kind() == "array_type"
            && let Some(element) = annotation.code_children().next()
        {
            annotation = element;
        }
    }
    if annotation.kind() == "generic_type"
        && let Some(arguments) = annotation
            .code_children()
            .find(|part| part.kind() == "type_arguments")
    {
        let mut arguments = arguments.code_children();
        let (Some(only), None) = (arguments.next(), arguments.next()) else {
            return false;
        };
        annotation = only;
    }
    matches!(
        annotation.kind(),
        "predefined_type"
            | "type_identifier"
            | "nested_type_identifier"
            | "literal_type"
            | "template_literal_type"
            | "this_type"
    )
}

/// Keeps the brackets of one argument next to those of the call if only it needs several lines.
fn hug<'a>(f: &Formatter<'a>, arguments: &[Node<'a>], index: usize, broken: Doc) -> Doc {
    let (mut flat, mut expanded) = (Vec::new(), Vec::new());
    for (at, &argument) in arguments.iter().enumerate() {
        if at == index {
            let Some(doc) = hugged(f, argument, index > 0 || arguments.len() == 1) else {
                return broken;
            };
            flat.push(doc);
            expanded.push(f.broken_group(doc));
            continue;
        }
        let doc = f.node(argument);
        if f.forces_break(doc) {
            return broken;
        }
        flat.push(f.flat(doc));
        expanded.push(f.flat(doc));
    }
    let in_parentheses =
        |parts: Vec<Doc>| f.concat([f.text("("), f.join(f.text(", "), parts), f.text(")")]);
    let (flat, expanded) = (in_parentheses(flat), in_parentheses(expanded));
    if f.forces_break(flat) || f.forces_break(f.node(arguments[index])) {
        // A conditional group hides the lines that it needs from the groups around it.
        let chosen = f.conditional_group([expanded, expanded, broken]);
        f.concat([f.break_parent(), chosen])
    } else {
        f.conditional_group([flat, expanded, broken])
    }
}

/// `argument` with its parameters on one line, or `None` if they need several.
fn hugged<'a>(f: &Formatter<'a>, argument: Node<'a>, is_last: bool) -> Option<Doc> {
    let value = bare(f, argument);
    let is_only = argument
        .parent()
        .is_some_and(|list| list.code_children().nth(1).is_none());
    let parameters = child(value, "parameters");
    match value.kind() {
        "arrow_function" if is_only && is_decorated(value) => Some(f.node(argument)),
        "arrow_function" => {
            if f.forces_break(arrows::head(f, value)) {
                return None;
            }
            Some(arrows::arrow(f, value, ArrowPlace::Hugged))
        }
        "function_expression" | "generator_function"
            if !is_last || !is_only || parameters.is_some_and(functions::are_names) =>
        {
            if parameters.is_some_and(|parameters| f.forces_break(f.node(parameters))) {
                return None;
            }
            Some(if is_last {
                functions::function_with(f, value, true)
            } else {
                f.node(argument)
            })
        }
        _ => Some(f.node(argument)),
    }
}

/// Whether `arrow` is what the result of a call wraps where it gets a name or is exported:
/// `const a = observer(b)((c) => { ... })`.
fn is_decorated(arrow: Node) -> bool {
    let Some(call) = arrow
        .parent()
        .filter(|list| list.kind() == "arguments")
        .and_then(Node::parent)
    else {
        return false;
    };
    let decorator = child(call, "function")
        .filter(|inner| is_call(*inner))
        .and_then(|inner| child(inner, "function"));
    let is_name = decorator.is_some_and(|decorator| {
        decorator.kind() == "identifier"
            || child(decorator, "object").is_some_and(|object| object.kind() == "identifier")
    });
    is_name
        && child(arrow, "body").is_some_and(|body| body.kind() == "statement_block")
        && call.parent().is_some_and(|parent| match parent.kind() {
            "variable_declarator" | "export_statement" => true,
            "assignment_expression" => {
                child(parent, "left").is_some_and(|left| left.text() == "module.exports")
            }
            _ => false,
        })
}
