use std::collections::HashSet;
use std::ops::ControlFlow::{Break, Continue};

use super::super::super::ast::{Ast, F, Id, K, MAX_ANCESTORS};
use super::super::super::scope::flag;
use super::super::super::{Ctx, Fix};
use super::shape::{
    ExpressionDistances, ExpressionParents, is_async, is_call, is_logical, method_call,
    same_expression,
};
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
    let prefix = &ast.src[..range.start];
    let before_indent = prefix.trim_end_matches(|c: char| c != '\n' && c.is_whitespace());
    let close = if before_indent.is_empty() || before_indent.ends_with('\n') {
        let indent = &prefix[before_indent.len()..];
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
    if test.is_some_and(|test| checks_type(ctx, test, MAX_CONDITIONS)) {
        ctx.report(
            TYPE_ERROR,
            callee,
            "This type check throws a generic `Error`",
        );
    }
}

const MAX_CONDITIONS: usize = 100;

fn checks_type(ctx: &Ctx, test: Id, depth: usize) -> bool {
    let Some(depth) = depth.checked_sub(1) else {
        return false;
    };
    let ast = ctx.ast;
    let test = ast.peel(test);
    let field = |name| {
        ast.field(test, name)
            .is_some_and(|operand| checks_type(ctx, operand, depth))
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
        K::Binary if checks_global_availability(ctx, test) => false,
        K::Binary => ast.operator(test) == "instanceof" || field(F::Left) || field(F::Right),
        _ => false,
    }
}

fn checks_global_availability(ctx: &Ctx, test: Id) -> bool {
    let ast = ctx.ast;
    if !matches!(ast.operator(test), "===" | "!==" | "==" | "!=") {
        return false;
    }
    let (Some(left), Some(right)) = (ast.field(test, F::Left), ast.field(test, F::Right)) else {
        return false;
    };
    [(left, right), (right, left)]
        .into_iter()
        .any(|(operand, value)| {
            let operand = ast.peel_types(operand);
            ast.kind(operand) == K::Unary
                && ast.operator(operand) == "typeof"
                && ast
                    .field(operand, F::Argument)
                    .is_some_and(|arg| ctx.scopes.is_unresolved(ast.peel_types(arg)))
                && matches!(
                    ast.plain_string(ast.peel_types(value)),
                    Some("undefined" | "function" | "object")
                )
        })
}

fn calls_type_check(ast: &Ast, call: Id) -> bool {
    is_call(ast, call)
        && !super::shape::is_in_chain(ast, call)
        && ast.arguments(call).next().is_some()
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
