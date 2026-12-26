//! Conditions and logical operators whose result does not depend on the program's state.

use super::super::Ctx;
use super::super::ast::{Ast, F, Id, K};
use super::control::own_nodes;

/// Checks what an `if`, a loop, or a ternary tests.
pub fn condition(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(test) = ast.field(id, F::Condition) else {
        return;
    };
    let is_loop = ast.is_loop(id);
    // The parentheses that the statement requires do not mark an assignment as intended.
    let bare = if ast.kind(test) == K::Paren && !ast.is(id, &[K::Ternary, K::For]) {
        ast.first(test)
    } else {
        Some(test)
    };
    if let Some(bare) = bare.filter(|&bare| ast.kind(bare) == K::Assign) {
        if steps(ast, bare) {
            return;
        }
        ctx.report(
            "no-cond-assign",
            bare,
            "This condition assigns instead of comparing; use `===`, or add parentheses around an intended assignment",
        );
        return;
    }
    let value = ast.peel_types(test);
    if ast.kind(value) == K::Empty {
        return;
    }
    // `while (true)` and `do { } while (false)` are deliberate forms.
    let deliberate = is_loop
        && ast.is(value, &[K::True, K::False, K::Number])
        && (ctx.truthiness(value) == Some(true) || ast.kind(id) == K::Do);
    // `no-constant-binary-expression` reports the constant operand itself.
    let covered = ast.kind(value) == K::Binary && constant_operand(ctx, value).is_some();
    if !deliberate && !covered && (ctx.truthiness(test).is_some() || ctx.is_constant(test)) {
        let result = match ctx.truthiness(test) {
            Some(true) => "always true",
            Some(false) => "always false",
            None => "constant",
        };
        ctx.report(
            "no-constant-condition",
            value,
            format!("This condition is {result}; test something that varies, or remove the branch that never runs"),
        );
    }
}

/// Whether an assignment takes the next value, as in `while (item = items.next())` and
/// `while (node = node.parent)`, which nobody writes for a comparison.
fn steps(ast: &Ast, assignment: Id) -> bool {
    let (Some(target), Some(value)) = (
        ast.field(assignment, F::Left),
        ast.field(assignment, F::Right),
    ) else {
        return false;
    };
    // Functions inside do not run here, and scanning them again at each level is quadratic.
    let mut nodes = own_nodes(ast, value).filter(|_| !ast.is_function(value));
    ast.has_effects(value) || nodes.any(|part| ast.same(part, target))
}

/// The left operand of `&&`, `||`, or `??` that decides the result alone, and how.
fn constant_operand(ctx: &Ctx, id: Id) -> Option<(Id, &'static str)> {
    let left = ctx.ast.field(id, F::Left)?;
    // `(x = new X()) && use(x)` only puts the assignment first.
    if ctx.ast.kind(ctx.ast.peel_types(left)) == K::Assign || names_exports(ctx, id) {
        return None;
    }
    let state = match ctx.ast.operator(id) {
        "&&" | "||" => match ctx.truthiness(left)? {
            true => "always truthy",
            false => "always falsy",
        },
        "??" => match ctx.nullishness(left)? {
            true => "always nullish",
            false => "never nullish",
        },
        _ => return None,
    };
    Some((left, state))
}

/// Whether the expression is a hint such as `0 && (module.exports = { a })`, from which Node.js
/// learns the names that a CommonJS module exports.
fn names_exports(ctx: &Ctx, id: Id) -> bool {
    let ast = ctx.ast;
    let mut target = ast
        .field(id, F::Right)
        .map(|right| ast.peel(right))
        .filter(|&right| ast.kind(right) == K::Assign)
        .and_then(|assignment| ast.field(assignment, F::Left));
    while let Some(object) = target.and_then(|target| ast.field(target, F::Object)) {
        target = Some(object);
    }
    target.is_some_and(|root| ctx.global(root, "module") || ctx.global(root, "exports"))
}

// code-gauge-allow functionCognitiveComplexity -- the operand cases share the constant values of both sides
pub fn binary(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let rule = "no-constant-binary-expression";
    let operator = ast.operator(id);
    if let Some((left, state)) = constant_operand(ctx, id) {
        ctx.report(
            rule,
            left,
            format!("The left side of `{operator}` is {state}, so one side has no effect; check the precedence or remove it"),
        );
        return;
    }
    if !matches!(operator, "==" | "===" | "!=" | "!==") {
        return;
    }
    let (Some(left), Some(right)) = (ast.field(id, F::Left), ast.field(id, F::Right)) else {
        return;
    };
    let strict = operator.len() == 3;
    let result = if operator.starts_with('!') {
        "always true"
    } else {
        "always false"
    };
    let new = |id| ctx.is_new_object(id);
    if strict && (new(left) || new(right)) || new(left) && new(right) {
        ctx.report(
            rule,
            id,
            format!("A new object equals nothing else, so this comparison is {result}; compare the contents"),
        );
        return;
    }
    let peeled = [ast.peel_types(left), ast.peel_types(right)];
    if peeled
        .iter()
        .any(|&side| ast.kind(side) == K::Unary && ast.operator(side) == "typeof")
    {
        // `valid-typeof` reports it.
        return;
    }
    for (side, other) in [(peeled[0], peeled[1]), (peeled[1], peeled[0])] {
        let compares_nullish = ctx.nullishness(side) == Some(true)
            && ctx.nullishness(other) == Some(false)
            && !ast.is(other, &[K::New]);
        let compares_boolean = strict
            && ast.is(side, &[K::True, K::False])
            && matches!(ast.kind(other), K::Number | K::Str | K::Template | K::Null)
            && !ctx.is_placeholder(other);
        if compares_nullish || compares_boolean {
            let text = ast.excerpt(side);
            ctx.report(
                rule,
                id,
                format!("The other side is never `{text}`, so this comparison is {result}; check the precedence or remove it"),
            );
            return;
        }
    }
}

/// Reports `!!x` and `Boolean(x)` where only the truthiness counts.
// code-gauge-allow functionNcss -- the forms of a cast build the same fix
pub fn boolean_cast(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (inner, spelled) = match ast.kind(id) {
        K::Unary if ast.operator(id) == "!" => {
            let Some(second) = ast.field(id, F::Argument).map(|id| ast.peel(id)) else {
                return;
            };
            if ast.kind(second) != K::Unary || ast.operator(second) != "!" {
                return;
            }
            (ast.field(second, F::Argument), "The double negation")
        }
        K::Call
            if ast
                .callee(id)
                .is_some_and(|callee| ctx.global(callee, "Boolean")) =>
        {
            match ast.args(id).as_slice() {
                &[argument] if ast.kind(argument) != K::Spread => {
                    (Some(argument), "The `Boolean` call")
                }
                _ => return,
            }
        }
        _ => return,
    };
    let Some(inner) = inner else {
        return;
    };
    let mut outer = id;
    while let Some(parent) = ast
        .parent(outer)
        .filter(|&parent| ast.kind(parent) == K::Paren)
    {
        outer = parent;
    }
    let Some(parent) = ast.parent(outer) else {
        return;
    };
    let is_test = match ast.kind(parent) {
        K::If | K::While | K::Do | K::For | K::Ternary => ast.field_of(outer) == F::Condition,
        K::Unary => ast.operator(parent) == "!",
        K::Args => {
            ast.kind(id) == K::Unary
                && ast
                    .parent(parent)
                    .and_then(|call| ast.callee(call))
                    .is_some_and(|callee| ctx.global(callee, "Boolean"))
        }
        _ => false,
    };
    if is_test {
        let fix = ctx.unwrap(true, id, inner);
        ctx.report_fix(
            "no-extra-boolean-cast",
            id,
            format!("{spelled} is redundant because only the truthiness of the value counts here; remove it"),
            fix,
        );
    }
}
