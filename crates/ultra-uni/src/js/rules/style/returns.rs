//! Which functions must declare the type that they return.

use super::super::super::Ctx;
use super::super::super::ast::{Ast, F, Id, K};
use super::RETURN_TYPE;
use super::shape::arrow_expression;
use super::values::return_type;

const FUNCTIONS: &[K] = &[K::Arrow, K::Function, K::Generator];

pub fn check(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    if !ctx.typescript || return_type(ast, id).is_some() || ast.field(id, F::Body).is_none() {
        return;
    }
    let kind = ast.kind(id);
    let is_untyped = match kind {
        K::FunctionDecl | K::GeneratorDecl => true,
        K::Method => !has_no_return_type(ast, id) && !is_property_of_typed_object(ast, id),
        _ => !is_typed(ast, id) && !inherits_return_type(ast, id) && !returns_constant(ast, id),
    };
    if is_untyped && !returns_function(ast, id) {
        ctx.report_range(
            RETURN_TYPE,
            head(ast, id),
            "Declare the type that this function returns",
            None,
        );
    }
}

/// Whether the method is a constructor or a setter.
fn has_no_return_type(ast: &Ast, method: Id) -> bool {
    ast.token(method, "set").is_some()
        || ast.parent_kind(method) == K::ClassBody
            && ast.token(method, "static").is_none()
            && ast
                .field(method, F::Name)
                .is_some_and(|name| ast.text(name).trim_matches(['"', '\'']) == "constructor")
}

/// The part of the function that names it.
fn head(ast: &Ast, id: Id) -> std::ops::Range<usize> {
    let range = ast.range(id);
    let parameters = ast
        .field(id, F::Parameters)
        .or_else(|| ast.field(id, F::Parameter))
        .map_or(range.end, |parameters| ast.range(parameters).start);
    let owner = ast
        .near_ancestors(id)
        .find(|&outer| ast.kind(outer) != K::Paren)
        .filter(|&outer| ast.is(outer, &[K::Pair, K::Field]));
    match ast.kind(id) {
        K::FunctionDecl | K::GeneratorDecl => {
            let end = ast
                .field(id, F::Name)
                .map_or(parameters, |name| ast.range(name).end);
            range.start..end
        }
        K::Arrow if owner.is_none() => ast.token(id, "=>").map_or(range, |arrow| ast.range(arrow)),
        _ => owner.map_or(range.start, |owner| ast.range(owner).start)..parameters,
    }
}

/// Whether the place of the function gives it a type.
fn is_typed(ast: &Ast, id: Id) -> bool {
    let Some((outer, inner)) = place(ast, id) else {
        return false;
    };
    ast.kind(outer) == K::New
        || gives_type(ast, outer, inner)
        || is_property_of_typed_object(ast, outer)
}

/// The nearest ancestor of a value that is no parenthesis, and its child around the value.
fn place(ast: &Ast, id: Id) -> Option<(Id, Id)> {
    let mut inner = id;
    loop {
        let outer = ast.parent(inner)?;
        if !ast.is(outer, &[K::Paren, K::Args]) {
            return Some((outer, inner));
        }
        inner = outer;
    }
}

fn gives_type(ast: &Ast, outer: Id, inner: Id) -> bool {
    match ast.kind(outer) {
        K::AsExpr | K::TypeAssertion | K::JsxExpression => true,
        K::Spread => ast.parent_kind(outer) == K::JsxExpression,
        K::Declarator | K::Field | K::RequiredParam | K::OptionalParam => {
            ast.field(outer, F::Type).is_some()
        }
        K::Call => ast.field_of(inner) == F::Arguments && ast.kind(inner) == K::Args,
        _ => false,
    }
}

/// How many objects around a function to look at, because each function in them looks.
const MAX_OBJECTS: usize = 1_000;

fn is_property_of_typed_object(ast: &Ast, property: Id) -> bool {
    let mut property = property;
    for _ in 0..MAX_OBJECTS {
        if !ast.is(property, &[K::Pair, K::Method]) || ast.parent_kind(property) != K::Object {
            return false;
        }
        let Some((outer, inner)) = ast.parent(property).and_then(|object| place(ast, object))
        else {
            return false;
        };
        if gives_type(ast, outer, inner) {
            return true;
        }
        property = outer;
    }
    false
}

/// Whether the function is the result of code that declares its type.
fn inherits_return_type(ast: &Ast, id: Id) -> bool {
    let Some((outer, _)) = place(ast, id) else {
        return false;
    };
    let is_result = match ast.kind(outer) {
        K::Return => true,
        K::Arrow => arrow_expression(ast, outer).is_some(),
        K::Pair => arrow_expression(ast, id).is_some(),
        _ => false,
    };
    if !is_result {
        return false;
    }
    for outer in ast.near_ancestors(id) {
        match ast.kind(outer) {
            K::Declarator | K::Field => return ast.field(outer, F::Type).is_some(),
            K::ExpressionStatement => return false,
            _ if ast.is_function(outer) && return_type(ast, outer).is_some() => return true,
            _ => {}
        }
    }
    false
}

/// Whether the function returns `value as const`.
fn returns_constant(ast: &Ast, id: Id) -> bool {
    let mut value = arrow_expression(ast, id);
    while let Some(inner) = value.filter(|&value| ast.kind(value) == K::Satisfies) {
        value = ast.first(inner);
    }
    value.is_some_and(|value| match ast.kind(value) {
        K::AsExpr => ast.token(value, "const").is_some(),
        K::TypeAssertion => ast
            .first(value)
            .is_some_and(|asserted| ast.text(asserted) == "<const>"),
        _ => false,
    })
}

/// Whether every `return` of the function gives another function.
fn returns_function(ast: &Ast, id: Id) -> bool {
    let is_function = |value: Id| ast.is(ast.peel_types(value), FUNCTIONS);
    if let Some(value) = arrow_expression(ast, id) {
        return is_function(value);
    }
    let Some(body) = ast.field(id, F::Body) else {
        return false;
    };
    let mut returns = false;
    let mut at = body;
    while at <= ast.last(body) {
        if ast.is_function(at) {
            at = ast.last(at) + 1;
            continue;
        }
        if ast.kind(at) == K::Return {
            if !ast.first(at).is_some_and(is_function) {
                return false;
            }
            returns = true;
        }
        at += 1;
    }
    returns
}
