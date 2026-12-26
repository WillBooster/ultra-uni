//! Statements that never run, never end, or jump where they should not.

use super::super::Ctx;
use super::super::ast::{Ast, F, Id, K};
use super::super::flow::jump_label;
use super::comparisons::is_nan;

/// How many earlier conditions to compare each condition of a chain with.
const MAX_EARLIER_CONDITIONS: usize = 100;

/// How many pairs of nodes to compare for each condition, because generated conditions can be huge.
const MAX_COMPARED_NODES: usize = 30_000;

/// How large a value of a `case` to compare. Values can contain further `switch` statements.
const MAX_CASE_NODES: usize = 1_000;

/// Reports an `else if` whose condition an earlier one of the chain covers.
pub fn duplicate_condition(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let mut remaining: Option<Vec<Vec<Id>>> = None;
    let earlier_branch = |branch: &Id| {
        ast.parent(*branch)
            .filter(|&clause| ast.kind(clause) == K::Else)
            .and_then(|clause| ast.parent(clause))
    };
    let nodes = |branch: Id| {
        ast.field(branch, F::Condition)
            .map_or(0, |test| ast.last(test) + 1 - test)
    };
    let size = nodes(id);
    let mut budget = MAX_COMPARED_NODES;
    for outer in
        std::iter::successors(earlier_branch(&id), earlier_branch).take(MAX_EARLIER_CONDITIONS)
    {
        let Some(rest) = budget.checked_sub(nodes(outer).saturating_mul(size)) else {
            return;
        };
        budget = rest;
        let remaining = remaining.get_or_insert_with(|| {
            ast.field(id, F::Condition).map_or_else(Vec::new, |test| {
                operands(ast, test, "||")
                    .into_iter()
                    .map(|part| operands(ast, part, "&&"))
                    .collect()
            })
        });
        let impure = remaining.iter().flatten().any(|&part| {
            ast.subtree(part).any(|part| {
                ast.is(
                    part,
                    &[
                        K::Assign,
                        K::AugAssign,
                        K::Update,
                        K::Await,
                        K::Yield,
                        K::Call,
                        K::New,
                    ],
                )
            })
        });
        if impure {
            return;
        }
        if let Some(test) = ast.field(outer, F::Condition) {
            for earlier in operands(ast, test, "||") {
                let earlier = operands(ast, earlier, "&&");
                remaining.retain(|parts| {
                    !earlier
                        .iter()
                        .all(|&a| parts.iter().any(|&b| ast.same(a, b)))
                });
            }
            if remaining.is_empty() {
                if let Some(test) = ast.field(id, F::Condition) {
                    ctx.report(
                        "no-dupe-else-if",
                        ast.peel(test),
                        "An earlier condition of this chain covers this one, so the branch never runs; correct the condition",
                    );
                }
                return;
            }
        }
    }
}

/// The operands of nested uses of one logical operator.
fn operands(ast: &Ast, id: Id, operator: &str) -> Vec<Id> {
    let mut found = Vec::new();
    let mut pending = vec![id];
    while let Some(id) = pending.pop() {
        let id = ast.peel(id);
        match (ast.field(id, F::Left), ast.field(id, F::Right)) {
            (Some(left), Some(right))
                if ast.kind(id) == K::Binary && ast.operator(id) == operator =>
            {
                pending.extend([right, left]);
            }
            _ => found.push(id),
        }
    }
    found
}

// code-gauge-allow functionNcss -- the comparison and the update are matched against one table of directions
pub fn direction(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(test), Some(update)) = (ast.field(id, F::Condition), ast.field(id, F::Increment))
    else {
        return;
    };
    let test = ast.peel(test);
    if ast.kind(test) != K::Binary {
        return;
    }
    let (Some(left), Some(right)) = (ast.field(test, F::Left), ast.field(test, F::Right)) else {
        return;
    };
    let target = ast
        .field(update, F::Argument)
        .or_else(|| ast.field(update, F::Left));
    let Some(target) = target.filter(|&target| ast.kind(target) == K::Ident) else {
        return;
    };
    // Whether the counter has to grow for the loop to end.
    let grows = match ast.operator(test) {
        "<" | "<=" => ast.same(left, target),
        ">" | ">=" => !ast.same(left, target),
        _ => return,
    };
    if !ast.same(left, target) && !ast.same(right, target) {
        return;
    }
    let negative_step = ast.field(update, F::Right).map(|step| {
        let magnitude = if ast.kind(step) == K::Unary && ast.operator(step) == "-" {
            ast.field(step, F::Argument)
        } else {
            Some(step)
        };
        magnitude
            .filter(|&magnitude| ast.kind(magnitude) == K::Number && ast.text(magnitude) != "0")
            .map(|magnitude| magnitude != step)
    });
    let increases = match (ast.kind(update), ast.operator(update), negative_step) {
        (K::Update, "++", _) => true,
        (K::Update, "--", _) => false,
        (K::AugAssign, "+=", Some(Some(negative))) => !negative,
        (K::AugAssign, "-=", Some(Some(negative))) => negative,
        _ => return,
    };
    if increases != grows {
        let name = ast.text(target);
        let fix = ast.field(update, F::Operator).and_then(|operator| {
            let flipped = match ast.text(operator) {
                "++" => "--",
                "--" => "++",
                "+=" => "-=",
                _ => "+=",
            };
            ctx.replace(false, ast.range(operator), flipped)
        });
        ctx.report_fix(
            "for-direction",
            update,
            format!(
                "The update moves `{name}` away from the end of the loop; reverse its direction"
            ),
            fix,
        );
    }
}

pub fn switch(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let value = ast.field(id, F::Value).map(|value| ast.peel(value));
    if let Some(value) = value.filter(|&value| is_nan(ctx, value)) {
        ctx.report(
            "use-isnan",
            value,
            "`switch` compares with `===`, so NaN matches no case; use `Number.isNaN(x)`",
        );
    }
    let mut seen = std::collections::HashSet::new();
    let Some(body) = ast.field(id, F::Body) else {
        return;
    };
    for case in ast.children(body) {
        let Some(value) = ast.field(case, F::Value) else {
            continue;
        };
        if is_nan(ctx, value) {
            ctx.report(
                "use-isnan",
                value,
                "`switch` compares with `===`, so this case never matches; use `Number.isNaN(x)`",
            );
        }
        if ast.last(value) - value > MAX_CASE_NODES {
            continue;
        }
        // Quotes and spaces do not change the value.
        let key: String = match super::literals::string_value(ast, ast.peel(value)) {
            Some(text) => format!("\"{text}"),
            None => {
                let peeled = ast.peel(value);
                ast.subtree(peeled)
                    .filter(|&leaf| ast.last(leaf) == leaf)
                    .map(|leaf| ast.text(leaf))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        };
        if !seen.insert(key) && !ast.has_effects(value) {
            ctx.report(
                "no-duplicate-case",
                value,
                "An earlier case has the same value, so this one never runs; correct or remove it",
            );
        }
    }
}

/// Reports the statements after one that never completes.
pub fn statements(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let mut children = ast.children(id);
    if !children.by_ref().any(|child| !ctx.flow.completes(child)) {
        return;
    }
    let mut unreachable = children
        .filter(|&child| !is_declaration(ast, child))
        .peekable();
    // A `break` after `return` in a `switch` is a harmless habit.
    let Some(first) = unreachable.peek().copied() else {
        return;
    };
    let last = unreachable.last().unwrap_or(first);
    if first == last && ast.kind(first) == K::Break {
        return;
    }
    let range = ast.range(first).start..ast.range(last).end;
    ctx.report_range(
        "no-unreachable",
        range,
        "This code never runs because the statement before it never completes; remove it or correct the control flow",
        None,
    );
}

/// Whether the statement has a meaning even where control never arrives.
fn is_declaration(ast: &Ast, id: Id) -> bool {
    match ast.kind(id) {
        K::FunctionDecl
        | K::GeneratorDecl
        | K::FunctionSig
        | K::Empty
        | K::Ambient
        | K::Interface
        | K::TypeAlias
        | K::ImportStatement
        | K::ExportStatement => true,
        K::VarDecl => ast
            .children(id)
            .all(|declarator| ast.field(declarator, F::Value).is_none()),
        _ => false,
    }
}

pub fn try_statement(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(handler) = ast.field(id, F::Handler) else {
        return;
    };
    let parameter = ast
        .field(handler, F::Parameter)
        .filter(|&name| ast.kind(name) == K::Ident);
    let first = ast.field(handler, F::Body).and_then(|body| ast.first(body));
    let rethrows = first
        .filter(|&first| ast.kind(first) == K::Throw)
        .and_then(|throw| ast.first(throw))
        .is_some_and(|value| parameter.is_some_and(|name| ast.is_ident(value, ast.text(name))));
    if rethrows {
        let advice = if ast.field(id, F::Finalizer).is_some() {
            "the `catch` clause"
        } else {
            "the `try` statement around the code"
        };
        ctx.report(
            "no-useless-catch",
            handler,
            format!("This `catch` only throws the error again; remove {advice}"),
        );
    }
}

pub fn jump(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let around = ctx.flow.around(id);
    if ast.kind(id) == K::Return
        && ast.first(id).is_some_and(|value| !ast.has_effects(value))
        && let Some(function) = around.function
        && accessor(ctx, function) == Some("set")
    {
        ctx.report(
            "no-setter-return",
            id,
            "The value that a setter returns is ignored; remove it",
        );
    }
    let Some(finalizer) = around.finalizer else {
        return;
    };
    let target = match (ast.kind(id), jump_label(ast, id)) {
        (_, Some(label)) => ast.near_ancestors(id).find(|&outer| {
            ast.kind(outer) == K::Labeled
                && ast.field(outer, F::Label).map(|name| ast.text(name)) == Some(label)
        }),
        (K::Break, None) => around.breakable,
        (K::Continue, None) => around.looped,
        _ => None,
    };
    // The jump stays inside the `finally`.
    if target > Some(finalizer) {
        return;
    }
    let keyword = ast
        .text(id)
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or_default();
    ctx.report(
        "no-unsafe-finally",
        id,
        format!("`{keyword}` in `finally` replaces the error or return value of the `try` statement; move it after the statement unless it should win"),
    );
}

pub fn discouraged(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    if ast.kind(id) == K::Debugger {
        let fix = ctx.delete_statement(false, id);
        ctx.report_fix("no-debugger", id, "Remove the `debugger` statement", fix);
    } else if let Some(keyword) = ast.token(id, "with") {
        ctx.report("no-with", keyword, "`with` hides which variables the code uses, and modules reject it; name the object instead");
    }
}

pub fn function(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(body) = ast
        .field(id, F::Body)
        .filter(|&body| ast.kind(body) == K::Block)
    else {
        return;
    };
    let name = ast.field(id, F::Name).unwrap_or(id);
    if accessor(ctx, id) == Some("get") {
        // A bare `return` beside one with a value says that there is no value.
        let returns_value = own_nodes(ast, body)
            .any(|node| ast.kind(node) == K::Return && ast.first(node).is_some());
        let returns_nothing =
            !returns_value && own_nodes(ast, body).any(|node| ast.kind(node) == K::Return);
        if returns_nothing || falls_through(ctx, body) {
            ctx.report(
                "getter-return",
                name,
                "This getter does not return a value on every path; return one or throw",
            );
        }
    }
}

/// Whether a path certainly reaches the end of a function body with nothing to show for it. A call at
/// the end may always throw, an assignment to a variable records the read, and a TypeScript
/// `switch` without a default may cover every case.
// code-gauge-allow functionCognitiveComplexity -- one flat match states how each kind of last statement can end
// code-gauge-allow functionNcss -- one flat match states how each kind of last statement can end
fn falls_through(ctx: &Ctx, body: Id) -> bool {
    let ast = ctx.ast;
    let mut pending = vec![body];
    while let Some(id) = pending.pop() {
        if !ctx.flow.completes(id) {
            continue;
        }
        let field = |name| ast.field(id, name);
        match ast.kind(id) {
            K::Block | K::Case | K::Default | K::Else => match ast.children(id).last() {
                Some(last) if last != id && Some(last) != field(F::Value) => pending.push(last),
                _ => return true,
            },
            K::ExpressionStatement => {
                let value = ast.first(id).map(|value| ast.peel_types(value));
                let is_accepted = value.is_some_and(|value| match ast.kind(value) {
                    K::Call | K::Await => true,
                    K::Assign | K::AugAssign | K::Update => ast
                        .field(value, F::Left)
                        .or_else(|| ast.field(value, F::Argument))
                        .is_some_and(|target| ast.kind(target) == K::Ident),
                    _ => false,
                });
                if !is_accepted {
                    return true;
                }
            }
            K::If => {
                let Some(alternative) = field(F::Alternative) else {
                    return true;
                };
                pending.extend(field(F::Consequence));
                pending.push(alternative);
            }
            K::Switch => {
                let Some(cases) = field(F::Body) else {
                    return true;
                };
                let has_default = ast.children(cases).any(|case| ast.kind(case) == K::Default);
                if ctx.flow.is_broken(id) || !has_default && !ctx.typescript {
                    return true;
                }
                pending.extend(ast.children(cases).last());
            }
            K::Try => {
                pending.extend(field(F::Body));
                pending.extend(field(F::Handler).and_then(|handler| ast.field(handler, F::Body)));
            }
            _ => return true,
        }
    }
    false
}

/// Whether a function is the `get` or `set` of a property.
fn accessor(ctx: &Ctx, function: Id) -> Option<&'static str> {
    let ast = ctx.ast;
    if ast.kind(function) == K::Method {
        if ast.token(function, "get").is_some() {
            return Some("get");
        }
        if ast.token(function, "set").is_some() {
            return Some("set");
        }
    }
    // The descriptor of `Object.defineProperty(object, name, descriptor)`.
    let property = if ast.kind(function) == K::Method {
        function
    } else {
        ast.parent(function)?
    };
    let key = match ast.kind(property) {
        K::Method => ast.field(property, F::Name)?,
        K::Pair => ast.field(property, F::Key)?,
        _ => return None,
    };
    let descriptor = ast
        .parent(property)
        .filter(|&object| ast.kind(object) == K::Object)?;
    let call = ast
        .parent(ast.parent(descriptor)?)
        .filter(|&call| ast.kind(call) == K::Call)?;
    let callee = ast.callee(call)?;
    if !["Object", "Reflect"]
        .iter()
        .any(|object| ctx.global_member(callee, object, "defineProperty"))
    {
        return None;
    }
    match ast.text(key) {
        "get" => Some("get"),
        "set" => Some("set"),
        _ => None,
    }
}

/// The nodes of a function body without those of the functions inside it.
pub fn own_nodes(ast: &Ast, body: Id) -> impl Iterator<Item = Id> {
    nodes_outside(ast, body, |id| ast.is_function(id))
}

/// The nodes of `body` without those inside the nodes that match `is_left_out`.
pub fn nodes_outside(
    ast: &Ast,
    body: Id,
    is_left_out: impl Fn(Id) -> bool,
) -> impl Iterator<Item = Id> {
    let mut next = body;
    std::iter::from_fn(move || {
        if next > ast.last(body) {
            return None;
        }
        let id = next;
        next = if id != body && is_left_out(id) {
            ast.last(id) + 1
        } else {
            id + 1
        };
        Some(id)
    })
}
