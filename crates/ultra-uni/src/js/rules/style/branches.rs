use std::collections::HashSet;
use std::ops::ControlFlow::{Break, Continue};

use super::super::super::Ctx;
use super::super::super::ast::{Ast, F, Id, K, MAX_ANCESTORS};
use super::super::super::scope::flag;
use super::TOP_LEVEL;
use super::shape::{ExpressionDistances, ExpressionParents, is_async, is_call, method_call};

pub fn combined_arrays(ast: &Ast, parents: &ExpressionParents) -> HashSet<Id> {
    let mut combined = HashSet::new();
    for list in (0..ast.nodes.len()).filter(|&id| ast.kind(id) == K::Array) {
        let Some(call) = parents.outer_parent(ast, list) else {
            continue;
        };
        if ast.arguments(call).take(2).count() == 1
            && let Some(method) = method_call(ast, call)
            && ast.is_ident(ast.peel_types(method.object), "Promise")
            && matches!(method.name, "all" | "allSettled" | "any" | "race")
        {
            combined.insert(list);
        }
    }
    combined
}

pub fn top_level_promise(
    ctx: &mut Ctx,
    id: Id,
    combined: &HashSet<Id>,
    distances: &mut ExpressionDistances,
) {
    let ast = ctx.ast;
    if !is_call(ast, id) || ast.parent(id).is_some_and(|list| combined.contains(&list)) {
        return;
    }
    let Some(callee) = ast.field(id, F::Function) else {
        return;
    };
    let is_async_function = |value: Id| {
        ast.is(value, &[K::Arrow, K::Function, K::FunctionDecl]) && is_async(ast, value)
    };
    let message = if ast.kind(callee) == K::Member
        && ast.property_name(callee).is_some_and(is_promise_method)
    {
        "This top-level call chains promise handlers"
    } else if is_async_function(ast.peel_types(callee)) {
        "This async function runs immediately at the top level"
    } else if ast.kind(callee) == K::Ident
        && value_called_once(ctx, callee).is_some_and(is_async_function)
    {
        "This top-level call invokes an async function without `await`"
    } else {
        return;
    };
    if !is_handled(ast, id) && !in_function_or_class(ast, id, distances) {
        ctx.report(TOP_LEVEL, id, message);
    }
}

fn in_function_or_class(ast: &Ast, id: Id, distances: &mut ExpressionDistances) -> bool {
    distances.matches_within(id, MAX_ANCESTORS, |id| {
        let Some(outer) = ast.parent(id) else {
            return Break(false);
        };
        match ast.kind(outer) {
            K::Arrow | K::ClassBody => Break(true),
            K::Block
                if ast
                    .parent(outer)
                    .is_some_and(|owner| ast.is_function(owner)) =>
            {
                Break(true)
            }
            _ => Continue(outer),
        }
    })
}

fn value_called_once(ctx: &Ctx, callee: Id) -> Option<Id> {
    let ast = ctx.ast;
    let symbol = &ctx.scopes.symbols[ctx.scopes.resolve(callee)?];
    let node = symbol.decls.first()?.node;
    if symbol.refs.len() != 1 {
        None
    } else if symbol.flags & flag::CONST != 0 {
        ast.field(node, F::Value).map(|value| ast.peel_types(value))
    } else {
        Some(node)
    }
}

fn is_handled(ast: &Ast, id: Id) -> bool {
    let chained = ast.parent(id).is_some_and(|member| {
        ast.kind(member) == K::Member
            && ast.property_name(member).is_some_and(is_promise_method)
            && ast.parent_kind(member) == K::Call
            && ast.field_of(member) == F::Function
    });
    let awaited = ast
        .near_ancestors(id)
        .find(|&outer| !ast.is(outer, &[K::Paren, K::AsExpr, K::Satisfies, K::Member]))
        .is_some_and(|outer| ast.kind(outer) == K::Await);
    chained || awaited
}

fn is_promise_method(name: &str) -> bool {
    matches!(name, "then" | "catch" | "finally")
}
