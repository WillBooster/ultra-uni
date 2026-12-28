//! Access to elements counted from the end, and to characters.

use super::super::super::Ctx;
use super::super::super::ast::{Ast, F, Id, K};
use super::shape::{
    MethodCall, is_call, is_in_chain, is_number, is_optional_link, method_call, same_expression,
};
use super::{AT, CODE_POINT};

/// The `N` of `object.length - N`.
fn from_end(ast: &Ast, index: Id, object: Id) -> bool {
    let index = ast.peel_types(index);
    if ast.kind(index) != K::Binary || ast.operator(index) != "-" {
        return false;
    }
    let (Some(length), Some(offset)) = (ast.field(index, F::Left), ast.field(index, F::Right))
    else {
        return false;
    };
    let length = ast.peel_types(length);
    let offset = ast.peel_types(offset);
    ast.kind(length) == K::Member
        && ast.property_name(length) == Some("length")
        && ast.kind(offset) == K::Number
        && ast.signed_number(offset).is_some_and(|n| n > 0.0)
        && ast.field(length, F::Object).is_some_and(|measured| {
            ast.peel_types(measured) == measured
                && !is_in_chain(ast, measured)
                && same_expression(ast, measured, object)
        })
}

pub fn at_index(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(object), Some(index)) = (ast.field(id, F::Object), ast.field(id, F::Index)) else {
        return;
    };
    if is_written(ast, id) {
        return;
    }
    if from_end(ast, index, object) {
        let offset = ast
            .field(ast.peel_types(index), F::Right)
            .map(|offset| ast.text(ast.peel_types(offset)));
        let is_arguments = ast.is_ident(object, "arguments");
        let dot = if is_optional_link(ast, id) { "?." } else { "." };
        // An object with a `length` can lack `at`, which also truncates a fraction.
        let fix = offset.filter(|_| !is_arguments).and_then(|offset| {
            ctx.replace(
                false,
                ast.range(object).end..ast.range(id).end,
                format!("{dot}at(-{offset})"),
            )
        });
        ctx.report_fix(AT, id, "Use `at` with a negative index", fix);
    } else if is_number(ast, ast.peel_types(index), 0.0)
        && !is_optional_link(ast, id)
        && method_call(ast, ast.peel_types(object)).is_some_and(|call| {
            call.name == "slice"
                && ast.kind(call.member) == K::Member
                && takes_from_end(ast, ast.peel_types(object))
        })
    {
        ctx.report(AT, id, "Use `at` instead of a slice with one used element");
    }
}

/// Whether the index of the first element of a `slice` counts from the end.
fn takes_from_end(ast: &Ast, slice: Id) -> bool {
    let args = ast.args(slice);
    if is_optional_link(ast, slice) || args.iter().any(|&arg| ast.kind(arg) == K::Spread) {
        return false;
    }
    match args[..] {
        [start] => negative_integer(ast, start).is_some_and(|start| start >= -5.0),
        [start, end] => {
            negative_integer(ast, start).is_some() && !is_number(ast, ast.peel_types(end), 0.0)
        }
        _ => false,
    }
}

fn negative_integer(ast: &Ast, id: Id) -> Option<f64> {
    ast.signed_number(ast.peel_types(id))
        .filter(|value| *value < 0.0 && value.fract() == 0.0)
}

fn is_written(ast: &Ast, id: Id) -> bool {
    let Some(parent) = ast.parent(id) else {
        return false;
    };
    match ast.kind(parent) {
        K::Update | K::ArrayPattern => true,
        K::Unary => ast.operator(parent) == "delete",
        K::Assign | K::AugAssign | K::AssignPattern | K::ObjectAssignPattern => {
            ast.field_of(id) == F::Left
        }
        _ => false,
    }
}

pub fn at_call(ctx: &mut Ctx, id: Id, call: &MethodCall) {
    let ast = ctx.ast;
    let args = ast.args(id);
    let is_optional = is_optional_link(ast, id);
    let message = match call.name {
        "charAt" if !is_optional && args.len() == 1 && from_end(ast, args[0], call.object) => {
            "Use `at` with a negative index"
        }
        "substring" if args.len() == 2 && takes_one_character(ast, args[0], args[1]) => {
            "Use `at` to get one character"
        }
        "pop" | "shift"
            if args.is_empty()
                && !is_optional
                && !is_optional_link(ast, call.member)
                && takes_one_element(ast, call) =>
        {
            "Use `at` instead of a slice with one used element"
        }
        "last"
            if args.len() == 1
                && ast.kind(args[0]) != K::Spread
                && ast.kind(call.object) == K::Ident
                && matches!(ast.text(call.object), "_" | "lodash" | "underscore")
                && !is_optional
                && !is_optional_link(ast, call.member) =>
        {
            "Use `at(-1)` to get the last element"
        }
        _ => return,
    };
    if !is_written(ast, id) {
        ctx.report(AT, id, message);
    }
}

fn takes_one_element(ast: &Ast, call: &MethodCall) -> bool {
    let slice = ast.peel_types(call.object);
    let is_slice = method_call(ast, slice).is_some_and(|inner| {
        inner.name == "slice"
            && ast.kind(inner.member) == K::Member
            && !is_optional_link(ast, inner.member)
    });
    if !is_slice || !takes_from_end(ast, slice) {
        return false;
    }
    let bounds: Vec<_> = ast
        .args(slice)
        .iter()
        .map(|&arg| negative_integer(ast, arg))
        .collect();
    match bounds[..] {
        [start] => start == Some(-1.0),
        [Some(start), end] => call.name == "shift" || end == Some(start + 1.0),
        _ => false,
    }
}

fn takes_one_character(ast: &Ast, first: Id, second: Id) -> bool {
    let (first, second) = (ast.peel_types(first), ast.peel_types(second));
    if let (K::Number, K::Number) = (ast.kind(first), ast.kind(second)) {
        let distance = ast.signed_number(first).zip(ast.signed_number(second));
        return distance.is_some_and(|(first, second)| {
            first.fract() == 0.0 && second.fract() == 0.0 && (first - second).abs() == 1.0
        });
    }
    let differs_by_one = |sum: Id, operator: &str, index: Id| {
        let part = |field| ast.field(sum, field).map(|part| ast.peel_types(part));
        let (Some(left), Some(right)) = (part(F::Left), part(F::Right)) else {
            return false;
        };
        ast.kind(sum) == K::Binary
            && ast.operator(sum) == operator
            && (is_number(ast, right, 1.0) && same_expression(ast, left, index)
                || operator == "+"
                    && is_number(ast, left, 1.0)
                    && same_expression(ast, right, index))
    };
    differs_by_one(second, "+", first)
        || differs_by_one(first, "+", second)
        || differs_by_one(first, "-", second)
}

pub fn code_point(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(name), Some(property), Some(object)) = (
        ast.property_name(id),
        ast.field(id, F::Property),
        ast.field(id, F::Object),
    ) else {
        return;
    };
    let replacement = match name {
        "fromCharCode" if ast.is_ident(object, "String") => "fromCodePoint",
        "charCodeAt" => {
            let call = ast
                .parent(id)
                .filter(|&call| is_call(ast, call) && !is_optional_link(ast, call));
            if call.is_none() || ast.field_of(id) != F::Function {
                return;
            }
            "codePointAt"
        }
        _ => return,
    };
    ctx.report(
        CODE_POINT,
        property,
        format!("Use `{replacement}`, which supports every character, instead of `{name}`"),
    );
}
