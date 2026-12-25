//! Comparisons that cannot mean what they say.

use std::cmp::Ordering;

use super::super::ast::{F, Id, K};
use super::super::{Ctx, Fix};
use super::literals::string_value;

pub fn binary(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(left), Some(right)) = (ast.field(id, F::Left), ast.field(id, F::Right)) else {
        return;
    };
    let operator = ast.operator(id);
    match operator {
        "&&" | "||" => logical(ctx, id, left, right),
        "==" | "===" | "!=" | "!==" | "<" | "<=" | ">" | ">=" => {
            comparison(ctx, id, operator, left, right)
        }
        "*" | "&" | "/" => erasing(ctx, id, operator, left, right),
        _ => {}
    }
}

fn comparison(ctx: &mut Ctx, id: Id, operator: &str, left: Id, right: Id) {
    let ast = ctx.ast;
    if ast.kind(left) == K::Binary {
        let inner = ast.operator(left);
        if matches!(inner, "==" | "===" | "!=" | "!==" | "<" | "<=" | ">" | ">=")
            && equality(inner) == equality(operator)
        {
            ctx.report(
                "oxc/bad-comparison-sequence",
                id,
                "This compares the boolean result of the first comparison; join two comparisons with `&&`",
            );
        }
    }
    let sides = [(left, right), (right, left)];
    for (side, other) in sides {
        let value = ast.peel_types(side);
        negative_zero(ctx, id, value, other);
        if is_nan(ctx, value) {
            nan(ctx, id, other);
            return;
        }
        if equality(operator) {
            type_name(ctx, value, other);
            char_at(ctx, id, value, other);
        }
    }
    if matches!(operator, "==" | "!=")
        && sides.iter().any(|&(side, _)| {
            let side = ast.peel_types(side);
            ast.is(side, &[K::Object, K::Array]) && ast.first(side).is_none()
        })
        && !(ctx.is_new_object(left) && ctx.is_new_object(right))
    {
        ctx.report(
            "oxc/bad-object-literal-comparison",
            id,
            "An empty literal is a new object that equals no other object; check the length or the number of keys",
        );
    }
    // `x !== x` and `x >= x` are traditional tests for NaN.
    let same = matches!(operator, "<" | ">")
        && ast.same(left, right)
        && !ast.has_effects(left)
        && ast
            .subtree(left)
            .any(|part| ast.is(part, &[K::Ident, K::This]));
    if same {
        ctx.report(
            "no-self-compare",
            id,
            "Both sides are the same, so the result is always false; correct one side",
        );
    }
}

fn equality(operator: &str) -> bool {
    operator.contains("==") || operator == "!="
}

/// Replaces an equality comparison with a call that returns the intended result.
fn call_instead(ctx: &Ctx, id: Id, call: String) -> Option<Fix> {
    let negation = if ctx.ast.operator(id).starts_with('!') {
        "!"
    } else {
        ""
    };
    ctx.replace(false, ctx.ast.range(id), format!("{negation}{call}"))
}

fn negative_zero(ctx: &mut Ctx, id: Id, value: Id, other: Id) {
    let ast = ctx.ast;
    let is_negative_zero = ast.kind(value) == K::Unary
        && ast.operator(value) == "-"
        && ast
            .field(value, F::Argument)
            .is_some_and(|zero| ast.text(zero) == "0");
    if !is_negative_zero {
        return;
    }
    let operator = ast.operator(id);
    let fix = if equality(operator) {
        call_instead(ctx, id, format!("Object.is({}, -0)", ast.text(other)))
    } else {
        ctx.replace(true, ast.range(value), "0")
    };
    ctx.report_fix(
        "no-compare-neg-zero",
        id,
        format!("`{operator}` does not tell -0 from 0; use `Object.is(x, -0)`, or compare with 0"),
        fix,
    );
}

fn nan(ctx: &mut Ctx, id: Id, other: Id) {
    let ast = ctx.ast;
    let operator = ast.operator(id);
    let fix = equality(operator)
        .then(|| call_instead(ctx, id, format!("Number.isNaN({})", ast.text(other))))
        .flatten();
    let result = operator.starts_with('!');
    ctx.report_fix(
        "use-isnan",
        id,
        format!("NaN equals nothing, so this comparison is always {result}; use `Number.isNaN(x)`"),
        fix,
    );
}

pub fn is_nan(ctx: &Ctx, id: Id) -> bool {
    ctx.global(id, "NaN") || ctx.global_member(id, "Number", "NaN")
}

/// Checks what the result of `typeof` is compared with.
fn type_name(ctx: &mut Ctx, side: Id, other: Id) {
    let ast = ctx.ast;
    if ast.kind(side) != K::Unary || ast.operator(side) != "typeof" {
        return;
    }
    let other = ast.peel_types(other);
    let fix = if let Some(name) = string_value(ast, other) {
        if matches!(
            name.as_str(),
            "bigint"
                | "boolean"
                | "function"
                | "number"
                | "object"
                | "string"
                | "symbol"
                | "undefined"
        ) {
            return;
        }
        None
    } else if ctx.is_undefined(other) {
        ctx.replace(false, ast.range(other), "\"undefined\"")
    } else if ast.is(
        other,
        &[
            K::Number,
            K::Null,
            K::True,
            K::False,
            K::Object,
            K::Array,
            K::Regex,
        ],
    ) {
        None
    } else {
        return;
    };
    let text = ast.text(other);
    ctx.report_fix(
        "valid-typeof",
        other,
        format!("`typeof` never returns {text}; compare with a type name such as \"undefined\" or \"object\""),
        fix,
    );
}

fn char_at(ctx: &mut Ctx, id: Id, side: Id, other: Id) {
    let ast = ctx.ast;
    if ast
        .method_call(side)
        .is_some_and(|(_, name)| name == "charAt")
        && string_value(ast, ast.peel(other)).is_some_and(|text| text.encode_utf16().count() > 1)
    {
        ctx.report(
            "oxc/bad-char-at-comparison",
            id,
            "`charAt` returns at most one character, so it never equals a longer string; use `startsWith` or `slice`",
        );
    }
}

fn erasing(ctx: &mut Ctx, id: Id, operator: &str, left: Id, right: Id) {
    let ast = ctx.ast;
    let zero = |id: Id| {
        ast.kind(ast.peel(id)) == K::Number && ast.text(ast.peel(id)).parse::<f64>() == Ok(0.0)
    };
    let (left, right) = if zero(left) {
        (left, right)
    } else if zero(right) && operator != "/" {
        (right, left)
    } else {
        return;
    };
    debug_assert!(zero(left));
    let outer = ast.unpeel(id);
    // `x * 0 === 0` tests for a finite number.
    if operator == "*"
        && ast
            .parent(outer)
            .is_some_and(|parent| ast.kind(parent) == K::Binary && equality(ast.operator(parent)))
    {
        return;
    }
    if ast.kind(ast.peel(right)) == K::Number {
        return;
    }
    let fix = (!ast.has_effects(right))
        .then(|| ctx.replace(false, ast.range(id), "0"))
        .flatten();
    ctx.report_fix(
        "oxc/erasing-op",
        id,
        "This operation always gives 0; correct the operand or write 0",
        fix,
    );
}

/// One comparison with the variable side on the left.
struct Bound {
    subject: Id,
    operator: &'static str,
    limit: Id,
}

fn bound(ctx: &Ctx, id: Id) -> Option<Bound> {
    let ast = ctx.ast;
    let id = ast.peel(id);
    if ast.kind(id) != K::Binary {
        return None;
    }
    let (left, right) = (ast.field(id, F::Left)?, ast.field(id, F::Right)?);
    let index = ["<", "<=", ">", ">=", "==", "===", "!=", "!=="]
        .iter()
        .position(|&operator| operator == ast.operator(id))?;
    if is_literal(ctx, left) && !is_literal(ctx, right) {
        let operator = [">", ">=", "<", "<=", "==", "===", "!=", "!=="][index];
        return Some(Bound {
            subject: right,
            operator,
            limit: left,
        });
    }
    let operator = ["<", "<=", ">", ">=", "==", "===", "!=", "!=="][index];
    Some(Bound {
        subject: left,
        operator,
        limit: right,
    })
}

fn is_literal(ctx: &Ctx, id: Id) -> bool {
    number(ctx, id).is_some() || ctx.ast.kind(ctx.ast.peel(id)) == K::Str
}

fn number(ctx: &Ctx, id: Id) -> Option<f64> {
    let ast = ctx.ast;
    let id = ast.peel(id);
    match ast.kind(id) {
        K::Number => ast.text(id).parse().ok(),
        K::Unary if ast.operator(id) == "-" => {
            let argument = ast.field(id, F::Argument)?;
            (ast.kind(argument) == K::Number)
                .then(|| ast.text(argument).parse().ok().map(|n: f64| -n))?
        }
        _ => None,
    }
}

fn logical(ctx: &mut Ctx, id: Id, left: Id, right: Id) {
    let ast = ctx.ast;
    let operator = ast.operator(id);
    let and = operator == "&&";
    if ast.same(left, right) && !ast.has_effects(left) {
        ctx.report(
            "oxc/const-comparisons",
            id,
            format!("Both sides of `{operator}` are the same; correct one of them or remove it"),
        );
        return;
    }
    // In `a && b && c`, compare `c` with `b`.
    let previous = if ast.kind(left) == K::Binary && ast.operator(left) == operator {
        ast.field(left, F::Right).unwrap_or(left)
    } else {
        left
    };
    let (Some(first), Some(second)) = (bound(ctx, previous), bound(ctx, right)) else {
        return;
    };
    if ast.has_effects(first.subject) || ast.has_effects(first.limit) {
        return;
    }
    if !and && previous == left {
        double_comparison(ctx, id, &first, &second);
    }
    if !ast.same(first.subject, second.subject) {
        return;
    }
    let message = match (number(ctx, first.limit), number(ctx, second.limit)) {
        (Some(a), Some(b)) => numeric_verdict(and, first.operator, a, second.operator, b),
        _ => {
            let both_strings = [&first, &second]
                .iter()
                .all(|bound| ast.kind(ast.peel(bound.limit)) == K::Str);
            (both_strings
                && string_value(ast, ast.peel(first.limit))
                    != string_value(ast, ast.peel(second.limit)))
            .then(|| exclusive_verdict(and, first.operator, second.operator))
            .flatten()
        }
    };
    if let Some(message) = message {
        ctx.report("oxc/const-comparisons", id, message);
    }
}

/// The verdict on comparing one value with two different constants.
fn exclusive_verdict(and: bool, first: &str, second: &str) -> Option<&'static str> {
    match (and, first, second) {
        (true, "==" | "===", "==" | "===") => {
            Some("A value cannot equal both constants, so this is always false; use `||`")
        }
        (false, "!=" | "!==", "!=" | "!==") => Some(
            "Every value differs from one of the two constants, so this is always true; use `&&`",
        ),
        _ => None,
    }
}

fn numeric_verdict(and: bool, first: &str, a: f64, second: &str, b: f64) -> Option<&'static str> {
    if a != b
        && let Some(verdict) = exclusive_verdict(and, first, second)
    {
        return Some(verdict);
    }
    let is_lower = |operator: &str| operator.starts_with('>');
    let is_bound = |operator: &str| matches!(operator, "<" | "<=" | ">" | ">=");
    if !is_bound(first) || !is_bound(second) {
        return None;
    }
    if is_lower(first) == is_lower(second) {
        return Some("One of the two bounds already implies the other; remove one or correct it");
    }
    let ((low, low_operator), (high, high_operator)) = if is_lower(first) {
        ((a, first), (b, second))
    } else {
        ((b, second), (a, first))
    };
    let inclusive = low_operator == ">=" && high_operator == "<=";
    match (and, low.partial_cmp(&high)?) {
        (true, Ordering::Greater) => Some(
            "No number satisfies both comparisons, so this is always false; use `||` or correct a bound",
        ),
        (true, Ordering::Equal) if !inclusive => Some(
            "No number satisfies both comparisons, so this is always false; use `||` or correct a bound",
        ),
        (false, Ordering::Less) => Some(
            "Every number satisfies one of the comparisons, so this is always true; use `&&` or correct a bound",
        ),
        _ => None,
    }
}

/// Reports `a === b || a < b`, which `a <= b` says at once.
fn double_comparison(ctx: &mut Ctx, id: Id, first: &Bound, second: &Bound) {
    let ast = ctx.ast;
    let same = ast.same(first.subject, second.subject) && ast.same(first.limit, second.limit);
    if !same {
        return;
    }
    let combined = match (first.operator, second.operator) {
        ("==" | "===", "<") | ("<", "==" | "===") => "<=",
        ("==" | "===", ">") | (">", "==" | "===") => ">=",
        _ => return,
    };
    let text = format!(
        "{} {combined} {}",
        ast.text(first.subject),
        ast.text(first.limit)
    );
    let fix = ctx.replace(false, ast.range(id), text);
    ctx.report_fix(
        "oxc/double-comparisons",
        id,
        format!("Write the two comparisons as one with `{combined}`"),
        fix,
    );
}
