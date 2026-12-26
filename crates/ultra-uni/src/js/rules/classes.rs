use std::collections::{HashMap, HashSet};

use super::super::Ctx;
use super::super::ast::{Ast, F, Id, K};
use super::control::own_nodes;
use super::objects::{Members, static_key};

pub fn static_block(ctx: &mut Ctx, id: Id) {
    let empty = ctx
        .ast
        .field(id, F::Body)
        .is_some_and(|body| ctx.ast.first(body).is_none());
    if empty && !ctx.ast.has_comment(ctx.ast.range(id)) {
        let fix = ctx.delete_statement(true, id);
        ctx.report_fix(
            "no-empty-static-block",
            id,
            "This static block is empty; remove it",
            fix,
        );
    }
}

pub fn body(ctx: &mut Ctx, id: Id) {
    duplicate_members(ctx, id);
    unused_private_members(ctx, id);
    let Some(class) = ctx.ast.parent(id) else {
        return;
    };
    for member in ctx.ast.children(id) {
        let is_constructor = ctx.ast.kind(member) == K::Method
            && ctx.ast.token(member, "static").is_none()
            && ctx
                .ast
                .field(member, F::Name)
                .is_some_and(|name| ctx.ast.text(name) == "constructor");
        if is_constructor {
            constructor(ctx, class, member);
        }
    }
}

fn duplicate_members(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let mut seen = Members::default();
    for member in ast
        .children(id)
        .filter(|&member| ast.is(member, &[K::Method, K::Field]))
    {
        let Some(name) = ast.field(member, F::Name) else {
            continue;
        };
        let Some(key) = static_key(ast, name) else {
            continue;
        };
        let is_static = ast.token(member, "static").is_some();
        if ast.token(member, "declare").is_none() && !seen.add(ast, member, is_static, &key) {
            ctx.report(
                "no-dupe-class-members",
                name,
                format!(
                    "This `{key}` replaces an earlier member of the same name; rename or remove one"
                ),
            );
        }
    }
}

/// Reports `#x` members that nothing reads.
fn unused_private_members(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let mut private: HashMap<&str, (Id, bool)> = HashMap::new();
    // Writing to an accessor runs code.
    let mut accessors: HashSet<&str> = HashSet::new();
    for member in ast
        .children(id)
        .filter(|&member| ast.is(member, &[K::Method, K::Field]))
    {
        if let Some(name) = ast
            .field(member, F::Name)
            .filter(|&name| ast.kind(name) == K::PrivateId)
        {
            private.entry(ast.text(name)).or_insert((name, false));
            if ast.token(member, "set").is_some() {
                accessors.insert(ast.text(name));
            }
        }
    }
    if private.is_empty() || !has_code(ast, id) {
        return;
    }
    for at in ast.subtree(id).filter(|&at| ast.kind(at) == K::PrivateId) {
        let Some((name, used)) = private.get_mut(ast.text(at)) else {
            continue;
        };
        let Some(member) = ast.parent(at) else {
            continue;
        };
        let is_declaration = ast.is(member, &[K::Method, K::Field]) && ast.field_of(at) == F::Name;
        let acts = accessors.contains(ast.text(at)) || !is_only_written(ast, member);
        if *name != at && !is_declaration && acts {
            *used = true;
        }
    }
    let mut unused: Vec<Id> = private
        .into_values()
        .filter(|(_, used)| !used)
        .map(|(name, _)| name)
        .collect();
    unused.sort_unstable();
    for name in unused {
        let text = ast.text(name);
        ctx.report(
            "no-unused-private-class-members",
            name,
            format!("Nothing in the class reads `{text}`; remove it"),
        );
    }
}

/// Whether the class can read its members, unlike one in a declaration file.
pub fn has_code(ast: &Ast, class: Id) -> bool {
    ast.subtree(class)
        .any(|id| ast.is_function(id) || ast.kind(id) == K::StaticBlock)
}

fn is_only_written(ast: &Ast, member: Id) -> bool {
    let Some(parent) = ast.parent(member) else {
        return false;
    };
    match ast.kind(parent) {
        K::Assign => ast.field_of(member) == F::Left,
        K::AugAssign => {
            ast.field_of(member) == F::Left && super::unused::is_value_unused(ast, parent)
        }
        K::Update => super::unused::is_value_unused(ast, parent),
        _ => false,
    }
}

fn constructor(ctx: &mut Ctx, class: Id, method: Id) {
    let ast = ctx.ast;
    let (Some(name), Some(body)) = (ast.field(method, F::Name), ast.field(method, F::Body)) else {
        return;
    };
    let heritage = ast
        .children(class)
        .find(|&part| ast.kind(part) == K::ClassHeritage);
    // The JavaScript grammar puts the superclass directly into the heritage.
    let superclass = heritage.and_then(|heritage| {
        let clause = ast
            .children(heritage)
            .find(|&part| ast.kind(part) == K::ExtendsClause);
        match clause {
            Some(clause) => ast.field(clause, F::Value),
            None => ast
                .first(heritage)
                .filter(|&part| ast.kind(part) != K::ImplementsClause),
        }
    });
    let is_super_call = |id: Id| {
        ast.kind(id) == K::Call
            && ast
                .callee(id)
                .is_some_and(|callee| ast.kind(callee) == K::Super)
    };
    // Arrow functions share `super` and `this`, but they may run later.
    let calls: Vec<Id> = ast
        .subtree(method)
        .filter(|&id| is_super_call(id))
        .collect();
    let Some(_) = superclass
        .map(|id| ast.peel(id))
        .filter(|&id| ast.kind(id) != K::Null)
    else {
        for call in calls
            .into_iter()
            .filter(|&call| belongs_to(ast, call, method))
        {
            ctx.report(
                "constructor-super",
                call,
                "`super()` needs a superclass; add `extends` or remove the call",
            );
        }
        return;
    };
    let Some(&first) = calls.first() else {
        let returns_object =
            own_nodes(ast, body).any(|id| ast.kind(id) == K::Return && ast.first(id).is_some());
        if ctx.flow.completes(body) && !returns_object {
            ctx.report(
                "constructor-super",
                name,
                "The constructor of a derived class has to call `super()`",
            );
        }
        return;
    };
    let early = own_nodes(ast, body).find(|&id| {
        id < ast.last(first)
            && ast.is(id, &[K::This, K::Super])
            && ast.parent(id) != Some(first)
            && belongs_to(ast, id, method)
    });
    if let Some(early) = early.filter(|_| belongs_to(ast, first, method)) {
        let text = ast.text(early);
        ctx.report(
            "no-this-before-super",
            early,
            format!("`{text}` is not available before `super()`; call `super()` first"),
        );
    }
}

/// Whether the nearest function around `id` is `method`.
fn belongs_to(ast: &Ast, id: Id, method: Id) -> bool {
    ast.ancestors(id)
        .find(|&outer| ast.is_function(outer) || ast.is(outer, &[K::Field, K::StaticBlock]))
        == Some(method)
}
