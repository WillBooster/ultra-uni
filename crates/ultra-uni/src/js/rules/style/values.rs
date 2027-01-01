use std::ops::ControlFlow::{Break, Continue};

use super::super::super::Ctx;
use super::super::super::ast::{Ast, F, Id, K};
use super::shape::{
    ExpressionDistances, ExpressionParents, is_call, is_number, parameter_default, parameters,
};
use super::{GLOBAL_THIS, LENGTH, OBJECT_DEFAULT, Selection};

#[derive(Default)]
pub(super) struct LengthContext {
    optional: ExpressionDistances,
    boolean: ExpressionDistances,
}

impl Selection {
    pub(super) fn value(&mut self, ctx: &mut Ctx, id: Id) {
        let kind = ctx.ast.kind(id);
        match kind {
            K::Member if self.length => length(ctx, id, &self.parents, &mut self.length_context),
            _ if self.object_default && ctx.ast.is_function(id) => object_default(ctx, id),
            _ => {}
        }
        if self.global_this && matches!(kind, K::Ident | K::ShorthandProp) {
            global_this(ctx, id);
        }
    }
}

fn length(ctx: &mut Ctx, id: Id, parents: &ExpressionParents, context: &mut LengthContext) {
    let ast = ctx.ast;
    let (Some(name), Some(object)) = (ast.property_name(id), ast.field(id, F::Object)) else {
        return;
    };
    if !matches!(name, "length" | "size")
        || ast.kind(object) == K::This
        || context.optional.in_optional_chain(ast, id)
    {
        return;
    }
    let compared = ast
        .parent(id)
        .and_then(|parent| Some((parent, zero_check(ast, parent)?)));
    let (start, checks_zero) = compared.unwrap_or((id, false));
    let (check, negated) = boolean_ancestor(ast, start, parents);
    let checks_zero = checks_zero != negated;
    if compared.is_none()
        && !guards_value(ast, id)
        && !is_boolean(ast, check, parents, &mut context.boolean)
    {
        return;
    }
    let operator = if checks_zero { "===" } else { ">" };
    let is_explicit = ast.kind(check) == K::Binary
        && ast.operator(check) == operator
        && ast
            .field(check, F::Right)
            .is_some_and(|right| is_number(ast, right, 0.0));
    if !is_explicit {
        ctx.report(
            LENGTH,
            check,
            format!("This `{name}` check omits an explicit `{operator} 0` comparison"),
        );
    }
}

/// Whether a comparison tells zero from other lengths, and if so whether it holds for zero.
// code-gauge-allow functionNcss -- one arm per comparison operator
fn zero_check(ast: &Ast, comparison: Id) -> Option<bool> {
    if ast.kind(comparison) != K::Binary {
        return None;
    }
    let right = ast.field(comparison, F::Right)?;
    let left = ast.field(comparison, F::Left)?;
    let (number, operator) = if ast.kind(right) == K::Number {
        (right, ast.operator(comparison))
    } else {
        let mirrored = match ast.operator(comparison) {
            ">" => "<",
            ">=" => "<=",
            "<" => ">",
            "<=" => ">=",
            other => other,
        };
        (left, mirrored)
    };
    let value = |value| is_number(ast, number, value);
    match operator {
        "===" | "==" | "<=" if value(0.0) => Some(true),
        "<" if value(1.0) => Some(true),
        "!==" | "!=" | ">" if value(0.0) => Some(false),
        ">=" if value(1.0) => Some(false),
        _ => None,
    }
}

fn boolean_ancestor(ast: &Ast, id: Id, parents: &ExpressionParents) -> (Id, bool) {
    let mut outer = id;
    let mut negated = false;
    while let Some(parent) = parents.outer_parent(ast, outer) {
        if is_not(ast, parent) {
            negated = !negated;
        } else if !is_boolean_call(ast, parent) {
            break;
        }
        outer = parent;
    }
    (outer, negated)
}

fn is_not(ast: &Ast, id: Id) -> bool {
    ast.kind(id) == K::Unary && ast.operator(id) == "!"
}

fn is_boolean_call(ast: &Ast, id: Id) -> bool {
    is_call(ast, id)
        && ast
            .field(id, F::Function)
            .is_some_and(|callee| ast.is_ident(callee, "Boolean"))
        && ast.arguments(id).take(2).count() == 1
}

const MAX_OPERANDS: usize = 1_000;

fn is_boolean(
    ast: &Ast,
    id: Id,
    parents: &ExpressionParents,
    distances: &mut ExpressionDistances,
) -> bool {
    if is_not(ast, id) || is_boolean_call(ast, id) {
        return true;
    }
    distances.matches_within(id, MAX_OPERANDS, |id| {
        let Some(parent) = parents.outer_parent(ast, id) else {
            return Break(false);
        };
        if is_not(ast, parent) || is_boolean_call(ast, parent) {
            return Break(true);
        }
        match ast.kind(parent) {
            K::If | K::While | K::Do | K::For => Break(true),
            K::Ternary => Break(
                ast.field(parent, F::Condition)
                    .is_some_and(|test| ast.peel_types(test) == id),
            ),
            K::Binary if matches!(ast.operator(parent), "&&" | "||") => Continue(parent),
            _ => Break(false),
        }
    })
}

fn guards_value(ast: &Ast, id: Id) -> bool {
    ast.parent(id)
        .filter(|&parent| ast.kind(parent) == K::Binary)
        .is_some_and(|parent| match ast.operator(parent) {
            "&&" => true,
            "||" => ast
                .field(parent, F::Right)
                .is_some_and(|right| ast.kind(right) != K::Number),
            _ => false,
        })
}

fn object_default(ctx: &mut Ctx, function: Id) {
    let ast = ctx.ast;
    for parameter in parameters(ast, function) {
        let object = parameter_default(ast, parameter)
            .map(|value| ast.peel_types(value))
            .filter(|&value| ast.kind(value) == K::Object && ast.first(value).is_some());
        if let Some(object) = object {
            ctx.report(
                OBJECT_DEFAULT,
                object,
                "An argument replaces all of this default object; give each property its own default",
            );
        }
    }
}

pub fn return_type(ast: &Ast, function: Id) -> Option<Id> {
    ast.children(function).find(|&part| {
        ast.is(
            part,
            &[
                K::TypeAnnotation,
                K::PredicateAnnotation,
                K::AssertsAnnotation,
            ],
        )
    })
}

fn global_this(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    if !matches!(ast.text(id), "window" | "self" | "global") || !ctx.scopes.is_unresolved(id) {
        return;
    }
    let Some(parent) = ast.parent(id) else {
        return;
    };
    let is_window_member = ast.kind(parent) == K::Member
        && ast.parent_kind(parent) != K::TypeQuery
        && ast.text(id) == "window"
        && ast
            .property_name(parent)
            .is_some_and(|name| belongs_to_window(ast, parent, name));
    let is_typeof = ast
        .parent(ast.unpeel(id))
        .is_some_and(|outer| ast.kind(outer) == K::Unary && ast.operator(outer) == "typeof");
    let is_indexed = ast.kind(parent) == K::Subscript && ast.field_of(id) == F::Object;
    if is_window_member || is_typeof || is_indexed {
        return;
    }
    ctx.report(
        GLOBAL_THIS,
        id,
        format!(
            "This expression references the environment-specific global `{}`",
            ast.text(id)
        ),
    );
}

fn belongs_to_window(ast: &Ast, member: Id, name: &str) -> bool {
    if matches!(
        name,
        "addEventListener" | "removeEventListener" | "dispatchEvent"
    ) {
        let call = ast
            .parent(member)
            .filter(|&call| is_call(ast, call) && ast.field_of(member) == F::Function);
        return call.is_none_or(|call| {
            ast.arguments(call).next().is_some_and(|event| {
                ast.kind(event) == K::Str && ast.plain_string(event).is_some_and(is_window_event)
            })
        });
    }
    name.strip_prefix("on").is_some_and(is_window_event) || is_window_property(name)
}

fn is_window_event(name: &str) -> bool {
    matches!(
        name,
        "resize"
            | "blur"
            | "focus"
            | "load"
            | "scroll"
            | "scrollend"
            | "wheel"
            | "beforeunload"
            | "message"
            | "messageerror"
            | "pagehide"
            | "pagereveal"
            | "pageshow"
            | "pageswap"
            | "unload"
    )
}

fn is_window_property(name: &str) -> bool {
    matches!(
        name,
        "name"
            | "locationbar"
            | "menubar"
            | "personalbar"
            | "scrollbars"
            | "statusbar"
            | "toolbar"
            | "status"
            | "close"
            | "closed"
            | "stop"
            | "focus"
            | "blur"
            | "frames"
            | "length"
            | "top"
            | "opener"
            | "parent"
            | "frameElement"
            | "open"
            | "originAgentCluster"
            | "postMessage"
            | "event"
            | "screen"
            | "visualViewport"
            | "moveTo"
            | "moveBy"
            | "resizeTo"
            | "resizeBy"
            | "innerWidth"
            | "innerHeight"
            | "outerWidth"
            | "outerHeight"
            | "scrollX"
            | "pageXOffset"
            | "scrollY"
            | "pageYOffset"
            | "scroll"
            | "scrollTo"
            | "scrollBy"
            | "screenX"
            | "screenLeft"
            | "screenY"
            | "screenTop"
            | "screenWidth"
            | "screenHeight"
            | "devicePixelRatio"
    )
}
