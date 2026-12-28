//! Statements that choose between branches, and calls that a module could await.

use super::super::super::ast::{Ast, F, Id, K};
use super::super::super::scope::flag;
use super::super::super::{Ctx, Fix};
use super::shape::{is_async, is_call, is_logical, method_call, outer_parent, same_expression};
use super::{BRACES, LONELY, Selection, TERNARY, TOP_LEVEL, TYPE_ERROR};

impl Selection {
    pub(super) fn branch(&self, ctx: &mut Ctx, id: Id) {
        match ctx.ast.kind(id) {
            K::If => {
                if self.ternary {
                    ternary(ctx, id);
                }
                if self.lonely {
                    lonely(ctx, id);
                }
            }
            K::Case | K::Default if self.braces => braces(ctx, id),
            K::Throw if self.type_error => type_error(ctx, id),
            _ => {}
        }
    }
}

/// Whether the statement is a directive such as `"use strict"`.
pub fn is_directive(ast: &Ast, statement: Id) -> bool {
    let is_string = |id: Id| {
        ast.kind(id) == K::ExpressionStatement
            && ast.first(id).is_some_and(|value| ast.kind(value) == K::Str)
    };
    let in_body = match ast.parent_kind(statement) {
        K::Program => true,
        K::Block => ast
            .ancestors(statement)
            .nth(1)
            .is_some_and(|outer| ast.is_function(outer)),
        _ => false,
    };
    in_body
        && std::iter::successors(Some(statement), |&id| ast.previous(id))
            .take(10)
            .filter(|&id| ast.nodes[id].named && ast.kind(id) != K::HashBang)
            .all(is_string)
}

fn braces(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let mut statements = ast
        .children(id)
        .filter(|&child| ast.field_of(child) != F::Value);
    let Some(first) = statements.next() else {
        return;
    };
    let is_single_block = ast.kind(first) == K::Block && statements.next().is_none();
    if is_single_block {
        if ast.first(first).is_none() {
            let fix = ctx.replace(true, ast.range(first), "");
            ctx.report_fix(BRACES, first, "Remove the empty braces of this clause", fix);
        }
        return;
    }
    let Some(colon) = ast.token(id, ":") else {
        return;
    };
    // A block would hide its declarations from the other clauses.
    let safe = !ast.children(id).any(|child| {
        ast.is(
            child,
            &[
                K::LexicalDecl,
                K::UsingDecl,
                K::FunctionDecl,
                K::GeneratorDecl,
                K::ClassDecl,
            ],
        )
    });
    let range = ast.range(id);
    let colon = ast.range(colon).end;
    let line = ast.src[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let indent = &ast.src[line..range.start];
    let close = if indent.trim().is_empty() {
        format!("\n{indent}}}")
    } else {
        " }".to_owned()
    };
    ctx.report_range(
        BRACES,
        range.start..colon,
        "Put the statements of this clause in braces",
        Some(Fix {
            safe,
            edits: vec![
                (colon..colon, " {".to_owned()),
                (range.end..range.end, close),
            ],
        }),
    );
}

fn ternary(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(test), Some(yes), Some(other)) = (
        ast.field(id, F::Condition),
        ast.field(id, F::Consequence),
        ast.field(id, F::Alternative),
    ) else {
        return;
    };
    let Some(no) = ast.first(other) else {
        return;
    };
    if ast.kind(ast.peel_types(test)) != K::Ternary
        && ast.parent_kind(id) != K::Else
        && is_mergeable(ast, sole_statement(ast, yes), sole_statement(ast, no))
    {
        ctx.report(
            TERNARY,
            id,
            "Both branches do the same with another value; use a ternary",
        );
    }
}

/// The only statement in nested blocks, and its expression for an expression statement.
fn sole_statement(ast: &Ast, statement: Id) -> Id {
    let mut id = statement;
    loop {
        match ast.kind(id) {
            K::ExpressionStatement => {
                return ast.first(id).map_or(id, |value| ast.peel_types(value));
            }
            K::Block => {
                let mut statements = ast
                    .children(id)
                    .filter(|&child| ast.kind(child) != K::Empty);
                match (statements.next(), statements.next()) {
                    (Some(only), None) => id = only,
                    _ => return id,
                }
            }
            _ => return id,
        }
    }
}

fn is_mergeable(ast: &Ast, yes: Id, no: Id) -> bool {
    let is_ternary = |id: Id| ast.kind(ast.peel_types(id)) == K::Ternary;
    let value = |id: Id| match ast.kind(id) {
        K::Assign | K::AugAssign => ast.field(id, F::Right),
        _ => ast.first(id),
    };
    if ast.kind(yes) != ast.kind(no) || [yes, no].into_iter().filter_map(value).any(is_ternary) {
        return false;
    }
    match ast.kind(yes) {
        K::Return | K::Throw | K::Await => true,
        K::Yield => ast.token(yes, "*").is_some() == ast.token(no, "*").is_some(),
        K::Assign | K::AugAssign => {
            let targets = ast.field(yes, F::Left).zip(ast.field(no, F::Left));
            ast.operator(yes) == ast.operator(no)
                && targets.is_some_and(|(yes, no)| same_expression(ast, yes, no))
        }
        _ => false,
    }
}

fn lonely(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let is_plain_if = |id: Id| ast.kind(id) == K::If && ast.field(id, F::Alternative).is_none();
    let Some(parent) = ast.parent(id).filter(|_| is_plain_if(id)) else {
        return;
    };
    let outer = if ast.kind(parent) == K::Block {
        ast.parent(parent)
            .filter(|_| ast.children(parent).nth(1).is_none())
    } else {
        Some(parent)
    };
    if outer.is_some_and(is_plain_if) {
        let start = ast.range(id).start;
        ctx.report_range(
            LONELY,
            start..start + 2,
            "Join this condition to the one of the outer `if` with `&&`",
            None,
        );
    }
}

fn type_error(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let created = ast.first(id).map(|value| ast.peel(value));
    let Some(callee) = created
        .filter(|&created| ast.kind(created) == K::New)
        .and_then(|created| ast.field(created, F::Constructor))
        .filter(|&callee| ast.is_ident(callee, "Error"))
    else {
        return;
    };
    let branch = match ast.parent(id) {
        Some(block) if ast.kind(block) == K::Block => {
            if ast.children(block).nth(1).is_some() {
                return;
            }
            block
        }
        _ => id,
    };
    if ast.field_of(branch) != F::Consequence || ast.parent_kind(branch) != K::If {
        return;
    }
    let test = ast
        .parent(branch)
        .and_then(|outer| ast.field(outer, F::Condition));
    if test.is_some_and(|test| checks_type(ast, test, MAX_CONDITIONS)) {
        // Code can tell the two classes apart.
        let fix = ctx.replace(false, ast.range(callee), "TypeError");
        ctx.report_fix(
            TYPE_ERROR,
            callee,
            "Throw a `TypeError` after a check of a type",
            fix,
        );
    }
}

/// How many nested operators of a condition to look at.
const MAX_CONDITIONS: usize = 100;

fn checks_type(ast: &Ast, test: Id, depth: usize) -> bool {
    let Some(depth) = depth.checked_sub(1) else {
        return false;
    };
    let test = ast.peel(test);
    let field = |name| {
        ast.field(test, name)
            .is_some_and(|operand| checks_type(ast, operand, depth))
    };
    match ast.kind(test) {
        K::Member | K::Subscript => {
            !super::shape::is_in_chain(ast, test)
                && ast.property_name(test).is_some_and(is_type_check)
        }
        K::Call => calls_type_check(ast, test),
        K::Unary => match ast.operator(test) {
            "typeof" => true,
            "!" => field(F::Argument),
            _ => false,
        },
        K::Binary if is_logical(ast, test) => field(F::Left) && field(F::Right),
        K::Binary => ast.operator(test) == "instanceof" || field(F::Left) || field(F::Right),
        _ => false,
    }
}

fn calls_type_check(ast: &Ast, call: Id) -> bool {
    is_call(ast, call)
        && !super::shape::is_in_chain(ast, call)
        && ast.args(call).first().is_some()
        && ast.callee(call).is_some_and(|callee| {
            if ast.kind(callee) == K::Ident {
                matches!(ast.text(callee), "isFinite" | "isNaN")
            } else {
                ast.property_name(callee).is_some_and(is_type_check)
            }
        })
}

fn is_type_check(name: &str) -> bool {
    matches!(
        name,
        "isArray"
            | "isArrayBuffer"
            | "isArrayLike"
            | "isArrayLikeObject"
            | "isBigInt"
            | "isBoolean"
            | "isBuffer"
            | "isDate"
            | "isElement"
            | "isError"
            | "isFinite"
            | "isFunction"
            | "isInteger"
            | "isLength"
            | "isMap"
            | "isNaN"
            | "isNative"
            | "isNil"
            | "isNull"
            | "isNumber"
            | "isObject"
            | "isObjectLike"
            | "isPlainObject"
            | "isPrototypeOf"
            | "isRegExp"
            | "isSafeInteger"
            | "isSet"
            | "isString"
            | "isSymbol"
            | "isTypedArray"
            | "isUndefined"
            | "isView"
            | "isWeakMap"
            | "isWeakSet"
            | "isWindow"
            | "isXMLDoc"
    )
}

/// Reports a promise that the top level of the file neither awaits nor passes on.
pub fn top_level_promise(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let in_function = ast.near_ancestors(id).any(|outer| match ast.kind(outer) {
        K::Arrow | K::ClassBody => true,
        K::Block => ast
            .parent(outer)
            .is_some_and(|owner| ast.is_function(owner)),
        _ => false,
    });
    if in_function || !is_call(ast, id) || is_handled(ast, id) {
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
        "Use top-level `await` instead of a promise chain"
    } else if is_async_function(ast.peel_types(callee)) {
        "Use top-level `await` instead of an async function that runs at once"
    } else if ast.kind(callee) == K::Ident
        && value_called_once(ctx, callee).is_some_and(is_async_function)
    {
        "Add `await` to this call of an async function"
    } else {
        return;
    };
    ctx.report(TOP_LEVEL, id, message);
}

/// The value of a name that nothing else in the file uses.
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

/// Whether the promise that the call returns goes to another promise method or an `await`.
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
    let combined = ast
        .parent(id)
        .filter(|&list| ast.kind(list) == K::Array)
        .and_then(|list| outer_parent(ast, list))
        .and_then(|call| method_call(ast, call).filter(|_| ast.args(call).len() == 1))
        .is_some_and(|call| {
            ast.is_ident(ast.peel_types(call.object), "Promise")
                && matches!(call.name, "all" | "allSettled" | "any" | "race")
        });
    chained || awaited || combined
}

fn is_promise_method(name: &str) -> bool {
    matches!(name, "then" | "catch" | "finally")
}
