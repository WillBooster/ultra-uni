use std::collections::HashMap;

use super::super::File;
use super::{Access, Ast, F, Id, K, Project, Site, Type};
use crate::js::scope::{Ref, Scopes, Symbol};

/// How many statements before a reference are searched.
const MAX_DISTANCE: usize = 16;

/// Tells whether a call never returns.
type IsNever<'f> = &'f dyn Fn(Id) -> bool;

/// Whether `id` is a variable that nothing assigns to once `function`, which is around it, exists.
fn keeps_type(file: &File, id: Id, function: Id) -> bool {
    let ast = &file.ast;
    let is_expression = match ast.kind(function) {
        K::Method => ast
            .parent(function)
            .is_some_and(|owner| ast.kind(owner) == K::Object),
        kind => matches!(kind, K::Arrow | K::Function | K::Generator),
    };
    is_expression
        // The function that declares the variable is around the assignments, too.
        && last_write(file, id).is_some_and(|last| ast.last(last) < function)
}

fn last_write(file: &File, id: Id) -> Option<Id> {
    let symbol = file.scopes.as_ref()?.resolve(id)?;
    file.last_writes.get(&symbol).copied()
}

/// The last statement that assigns to each `let` or parameter. Those that a nested function
/// assigns to are left out.
pub(in super::super) fn last_writes(ast: &Ast, scopes: &Scopes) -> HashMap<usize, Id> {
    let function_of = |id| ast.near_ancestors(id).find(|&owner| ast.is_function(owner));
    let last_of = |symbol: &Symbol| {
        let [declaration] = &symbol.decls[..] else {
            return None;
        };
        let declaration = declaration.node;
        let is_let = match ast.kind(declaration) {
            K::Declarator => ast.token(ast.parent(declaration)?, "let").is_some(),
            kind => matches!(kind, K::RequiredParam | K::OptionalParam),
        };
        let function = function_of(declaration);
        (scopes.refs_of(symbol))
            .filter(|usage| matches!(usage.access, Access::Write | Access::ReadWrite))
            .map(|write| {
                // A loop can run the assignment again after what follows it in the loop.
                let statement = (ast.near_ancestors(write.id))
                    .take_while(|&owner| owner > declaration)
                    .filter(|&owner| ends_assignment(ast.kind(owner)))
                    .last();
                (is_let && function_of(write.id) == function).then(|| statement.unwrap_or(write.id))
            })
            .try_fold(0, |last, end| Some(last.max(end?)))
    };
    (scopes.symbols.iter().enumerate())
        .filter(|(_, symbol)| symbol.written)
        .filter_map(|(index, symbol)| Some((index, last_of(symbol)?)))
        .collect()
}

fn ends_assignment(kind: K) -> bool {
    matches!(
        kind,
        K::ExpressionStatement
            | K::LexicalDecl
            | K::VarDecl
            | K::If
            | K::Do
            | K::While
            | K::For
            | K::ForIn
            | K::Switch
            | K::Try
            | K::With
    )
}

fn statement_list(kind: K) -> bool {
    matches!(kind, K::Case | K::Default | K::Block | K::Program)
}

fn stable_guards(
    file: &File,
    parent: Id,
    current: Id,
    is_never: IsNever,
    guards: &mut Vec<(Id, bool)>,
) {
    if let Some(tests) = file.exit_tests.get(&parent) {
        let end = tests.partition_point(|&(test, _)| test < current);
        guards.extend(
            (tests[..end].iter().rev())
                .filter(|(_, call)| call.is_none_or(is_never))
                .take(32 - guards.len())
                .map(|&(test, _)| (test, false)),
        );
    }
}

fn controlling_test(ast: &Ast, parent: Id, current: Id, id: Id) -> Option<(Id, bool)> {
    if ast.is(parent, &[K::Case, K::Default]) && ast.field_of(current) != F::Value {
        return Some((parent, true));
    }
    if ast.kind(parent) == K::ForIn
        && ast.field_of(current) == F::Body
        && ast.token(parent, "of").is_some()
    {
        return Some((parent, true));
    }
    if let Some(condition) = ast.field(parent, F::Condition) {
        return match ast.field_of(current) {
            F::Consequence | F::Body => Some((condition, true)),
            F::Alternative => Some((condition, false)),
            // The body runs in between.
            F::Increment
                if !ast
                    .field(parent, F::Body)
                    .is_some_and(|body| writes_any_part(ast, body, id))
                    && !writes_before(ast, current, id) =>
            {
                Some((condition, true))
            }
            _ => None,
        };
    }
    if ast.kind(parent) == K::Binary
        && ast.field_of(current) == F::Right
        && matches!(ast.operator(parent), "&&" | "||")
    {
        return Some((ast.field(parent, F::Left)?, ast.operator(parent) == "&&"));
    }
    None
}

fn previous_guards(
    file: &File,
    current: Id,
    id: Id,
    is_never: IsNever,
    guards: &mut Vec<(Id, bool)>,
) -> bool {
    let ast = &file.ast;
    // Statements like `a += 1` keep the type before them, all in the same way.
    let mut compound = None;
    for previous in previous_statements(file, current, id) {
        if tells_by_running(ast, previous, id) {
            guards.push((previous, true));
        } else if ast.kind(previous) == K::If
            && (exits(ast, previous) || exit_call(ast, previous).is_some_and(is_never))
            && let Some(test) = ast.field(previous, F::Condition)
        {
            guards.push((test, false));
        } else if let Some(write) = direct_write(ast, previous, id) {
            let is_compound = is_compound(ast, write);
            if !is_compound || compound.is_none() {
                guards.push((write, true));
            }
            if !is_compound {
                return true;
            }
            compound = compound.or(guards.len().checked_sub(1));
        }
    }
    if let Some(index) = compound
        && previous_statements(file, current, id).count() >= MAX_DISTANCE
    {
        guards[index].1 = false;
    }
    false
}

/// The statements before `current` in its list, the nearest first. Far back, only those that have
/// the variable `id` in more than an expression that reads it.
fn previous_statements(file: &File, current: Id, id: Id) -> impl Iterator<Item = Id> {
    let ast = &file.ast;
    let near =
        std::iter::successors(ast.previous(current), |&at| ast.previous(at)).take(MAX_DISTANCE);
    let end = near
        .clone()
        .last()
        .filter(|&end| ast.previous(end).is_some());
    let mut far: Vec<_> = end
        .and_then(|end| {
            let scopes = file.scopes.as_ref()?;
            let symbol = &scopes.symbols[scopes.resolve(id)?];
            let list = ast.parent(current)?;
            let statement = move |usage: &Ref| {
                let owner = std::iter::once(usage.id)
                    .chain(ast.near_ancestors(usage.id))
                    .find(|&owner| ast.parent(owner) == Some(list))?;
                let is_read = usage.access == Access::Read
                    && ast.is(owner, &[K::ExpressionStatement, K::LexicalDecl]);
                (!is_read).then_some(owner)
            };
            Some(
                (scopes.refs_of(symbol))
                    .filter(|usage| usage.id < end)
                    .filter_map(statement)
                    .collect(),
            )
        })
        .unwrap_or_default();
    far.sort_unstable_by(|a, b| b.cmp(a));
    far.dedup();
    far.truncate(MAX_DISTANCE);
    near.chain(far)
}

/// Whether the type after the statement depends on what its parts do.
fn tells_by_running(ast: &Ast, statement: Id, id: Id) -> bool {
    if ast.kind(statement) == K::ExpressionStatement {
        return conditional_write(ast, statement, id).is_some();
    }
    ast.is(
        statement,
        &[K::If, K::Try, K::For, K::ForIn, K::While, K::Do],
    ) && (writes_to(ast, statement, id)
        || exit_test(ast, statement)
            .is_some_and(|test| ast.subtree(test).any(|part| accesses(ast, part, id))))
}

/// The parts of a statement like `test && (a = 1)`, and what the test is when `a` is assigned.
fn conditional_write(ast: &Ast, statement: Id, id: Id) -> Option<(Id, Id, bool)> {
    let expression = ast.peel(ast.first(statement)?);
    if ast.kind(expression) != K::Binary || !matches!(ast.operator(expression), "&&" | "||") {
        return None;
    }
    let write = ast.peel(ast.field(expression, F::Right)?);
    let test = ast.field(expression, F::Left)?;
    writes_binding(ast, write, id).then_some((test, write, ast.operator(expression) == "&&"))
}

/// Whether the node is an assignment like `a += 1`, but not `a ??= 1`.
pub(super) fn is_compound(ast: &Ast, write: Id) -> bool {
    ast.kind(write) == K::AugAssign && !matches!(ast.operator(write), "??=" | "||=" | "&&=")
}

/// The condition that does not hold after the loop.
fn exit_test(ast: &Ast, statement: Id) -> Option<Id> {
    if !ast.is(statement, &[K::For, K::While, K::Do]) {
        return None;
    }
    let test = ast.field(statement, F::Condition)?;
    let leaves = |id| {
        ast.kind(id) == K::Break
            && (ast.first(id).is_some()
                || (ast.ancestors(id))
                    .find(|&owner| ast.is_loop(owner) || ast.kind(owner) == K::Switch)
                    == Some(statement))
    };
    (ast.subtree(statement).all(|id| !leaves(id))).then_some(test)
}

fn direct_write(ast: &Ast, statement: Id, id: Id) -> Option<Id> {
    if ast.kind(statement) != K::ExpressionStatement {
        return None;
    }
    let expression = ast.peel(ast.first(statement)?);
    if ast.kind(expression) != K::Call {
        let mut next = expression;
        for _ in 0..16 {
            if writes_binding(ast, next, id) {
                return Some(next);
            }
            if ast.kind(next) != K::Assign {
                return None;
            }
            next = ast.peel(ast.field(next, F::Right)?)
        }
        return None;
    }
    let callee = ast.callee(expression)?;
    if ast.field(expression, F::OptionalChain).is_some()
        || ast.token(expression, "?.").is_some()
        || ast.subtree(callee).any(|node| ast.text(node) == "?.")
    {
        return None;
    }
    last_unconditional(ast, ast.field(expression, F::Arguments)?, id, |arg| {
        let arg = ast.peel(arg);
        writes_binding(ast, arg, id).then_some(arg)
    })
}

fn last_unconditional(
    ast: &Ast,
    body: Id,
    id: Id,
    unconditional: impl Fn(Id) -> Option<Id>,
) -> Option<Id> {
    let mut write = None;
    for item in ast.children(body) {
        if let Some(next) = unconditional(item) {
            write = Some(next);
        } else if write.is_some() && writes_to(ast, item, id) {
            write = None;
        }
    }
    write
}

pub(super) fn writes_binding(ast: &Ast, node: Id, id: Id) -> bool {
    ast.is(node, &[K::Assign, K::AugAssign])
        && ast
            .field(node, F::Left)
            .is_some_and(|left| same_reference(ast, left, id, false))
}

fn writes_to(ast: &Ast, statement: Id, id: Id) -> bool {
    ast.subtree(statement)
        .any(|node| writes_binding(ast, node, id))
}

/// Whether the statement writes to the reference or to an object that it goes through.
fn writes_any_part(ast: &Ast, statement: Id, reference: Id) -> bool {
    std::iter::successors(Some(reference), |&id| ast.field(ast.peel(id), F::Object))
        .take(16)
        .any(|part| writes_to(ast, statement, part))
}

/// Whether the expression writes to the reference before it reads it.
fn writes_before(ast: &Ast, expression: Id, reference: Id) -> bool {
    (ast.subtree(expression))
        .take_while(|&id| id < reference)
        .any(|id| !ast.contains(id, reference) && writes_any_part(ast, id, reference))
}

impl<'a> Project<'a> {
    pub(super) fn conditions(&self, read: Site, stable: bool) -> Vec<(Id, bool)> {
        let file = &self.files[read.file];
        let id = read.id;
        let ast = &file.ast;
        let is_never = |call| self.never_returns(read.at(call));
        let mut guards = Vec::new();
        let mut current = id;
        for parent in ast.near_ancestors(id) {
            if ast.is_function(parent) && !stable && !keeps_type(file, id, parent)
                || guards.len() >= 32
            {
                break;
            }
            if statement_list(ast.kind(parent)) {
                if stable {
                    stable_guards(file, parent, current, &is_never, &mut guards);
                } else if previous_guards(file, current, id, &is_never, &mut guards) {
                    break;
                }
            }
            if let Some(guard) = controlling_test(ast, parent, current, id) {
                guards.push(guard);
            }
            current = parent;
        }
        guards
    }

    /// Whether the call is one of a function that is declared to return `never`.
    fn never_returns(&self, call: Site) -> bool {
        let ast = self.ast(call);
        let Some(callee) = ast.callee(call.id) else {
            return false;
        };
        let name = ast.property_name(callee).unwrap_or(ast.text(callee));
        self.never_names.contains(name)
            && matches!(self.infer(call.at(callee)), Type::Function(function)
                if !self.ast(function).is(function.id, &[K::Arrow, K::Function])
                    && matches!(self.returns(function), Type::Atom("never")))
    }

    pub(super) fn after_branch(
        &self,
        site: Site,
        stmt: Id,
        mut ty: Type<'a>,
        declared: &Type<'a>,
        depth: usize,
    ) -> Option<Type<'a>> {
        if depth >= 16 {
            return Some(declared.clone());
        }
        let ast = self.ast(site);
        match ast.kind(stmt) {
            K::Throw | K::Return | K::Continue | K::Break => None,
            K::Block | K::Else => {
                for child in ast.children(stmt) {
                    ty = self.after_branch(site, child, ty, declared, depth + 1)?;
                }
                Some(ty)
            }
            K::If => self.after_if(site, stmt, ty, declared, depth),
            K::Try => self.after_try(site, stmt, ty, declared, depth),
            K::ExpressionStatement
                if call_of(ast, stmt).is_some_and(|call| self.never_returns(site.at(call))) =>
            {
                None
            }
            K::ExpressionStatement
                if let Some((test, write, truth)) = conditional_write(ast, stmt, site.id) =>
            {
                let [before, skipped] =
                    [truth, !truth].map(|truth| self.after_test(site, test, &ty, declared, truth));
                let written = self.after_write(site, write, before, declared);
                Some(Type::alternatives([written, skipped]))
            }
            _ if let Some(write) = direct_write(ast, stmt, site.id) => {
                Some(self.after_write(site, write, ty, declared))
            }
            _ => {
                if !writes_to(ast, stmt, site.id) {
                    return Some(self.after_loop(site, stmt, ty));
                }
                let after = self.after_writes(site, stmt, ty, declared);
                Some(self.after_loop(site, stmt, after))
            }
        }
    }

    /// The type after a statement, such as a loop, whose writes depend on what it runs.
    fn after_writes(&self, site: Site, stmt: Id, ty: Type<'a>, declared: &Type<'a>) -> Type<'a> {
        let any = self.during(site, stmt, &ty, declared);
        let adds = (any.choices().iter())
            .any(|part| !ty.choices().iter().any(|old| old.same_evidence(part)));
        // The statement can rule out again what an assignment in it adds.
        if adds { Type::Opaque } else { ty }
    }

    /// What the reference can be at any time while the statement runs.
    fn during(&self, site: Site, stmt: Id, ty: &Type<'a>, declared: &Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        let writes = (ast.subtree(stmt))
            .filter(|&id| writes_binding(ast, id, site.id))
            .map(|write| self.after_write(site, write, ty.clone(), declared));
        Type::alternatives(std::iter::once(ty.clone()).chain(writes))
    }

    fn after_try(
        &self,
        site: Site,
        stmt: Id,
        ty: Type<'a>,
        declared: &Type<'a>,
        depth: usize,
    ) -> Option<Type<'a>> {
        let ast = self.ast(site);
        let Some(body) = ast.field(stmt, F::Body) else {
            return Some(declared.clone());
        };
        let handler = ast.field(stmt, F::Handler).and_then(|handler| {
            let handler = ast.field(handler, F::Body)?;
            let thrown = self.during(site, body, &ty, declared);
            self.after_branch(site, handler, thrown, declared, depth + 1)
        });
        let after = match (
            self.after_branch(site, body, ty, declared, depth + 1),
            handler,
        ) {
            (Some(body), Some(handler)) => Type::alternatives([body, handler]),
            (body, handler) => body.or(handler)?,
        };
        match ast.field(stmt, F::Finalizer) {
            Some(finalizer) => {
                let block = ast.field(finalizer, F::Body).unwrap_or(finalizer);
                self.after_branch(site, block, after, declared, depth + 1)
            }
            None => Some(after),
        }
    }

    fn after_loop(&self, site: Site, stmt: Id, ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        match exit_test(ast, stmt) {
            Some(test) if !writes_to(ast, test, site.id) => self.assume(site, ty, test, false),
            _ => ty,
        }
    }

    fn after_if(
        &self,
        site: Site,
        stmt: Id,
        ty: Type<'a>,
        declared: &Type<'a>,
        depth: usize,
    ) -> Option<Type<'a>> {
        let ast = self.ast(site);
        let Some(test) = ast.field(stmt, F::Condition) else {
            return Some(declared.clone());
        };
        let branch = |field| {
            let input = self.after_test(site, test, &ty, declared, field == F::Consequence);
            match ast.field(stmt, field) {
                Some(child) => self.after_branch(site, child, input, declared, depth + 1),
                None => Some(input),
            }
        };
        match (branch(F::Consequence), branch(F::Alternative)) {
            (None, other) | (other, None) => other,
            (Some(yes), Some(no)) => Some(Type::alternatives([yes, no])),
        }
    }

    fn after_test(
        &self,
        site: Site,
        test: Id,
        ty: &Type<'a>,
        declared: &Type<'a>,
        truth: bool,
    ) -> Type<'a> {
        if writes_to(self.ast(site), test, site.id) {
            declared.clone()
        } else {
            self.assume(site, ty.clone(), test, truth)
        }
    }
}

pub(super) fn accesses(ast: &Ast, mut expr: Id, value: Id) -> bool {
    for _ in 0..16 {
        if same_value(ast, expr, value) {
            return true;
        }
        let Some(object) = (ast.field(expr, F::Object)).or_else(|| ast.callee(expr)) else {
            return false;
        };
        expr = object;
    }
    false
}

pub(super) fn same_value(ast: &Ast, a: Id, b: Id) -> bool {
    same_reference(ast, a, b, true)
}

fn same_reference(ast: &Ast, mut a: Id, mut b: Id, ignore_casts: bool) -> bool {
    let peel = |id| {
        if ignore_casts {
            ast.peel_types(id)
        } else {
            ast.peel(id)
        }
    };
    for _ in 0..16 {
        a = peel(a);
        b = peel(b);
        if ast.same(a, b) {
            return true;
        }
        let Some(key) = ast.property_name(a) else {
            return false;
        };
        if ast.property_name(b) != Some(key) {
            return false;
        }
        let Some(pair) = ast.field(a, F::Object).zip(ast.field(b, F::Object)) else {
            return false;
        };
        (a, b) = pair;
    }
    false
}

/// The conditions of `if` statements in each list whose branch leaves it. Some do if a call never
/// returns.
pub(in super::super) fn exit_tests(ast: &Ast) -> HashMap<Id, Vec<(Id, Option<Id>)>> {
    let mut tests = HashMap::new();
    for (id, node) in ast.nodes.iter().enumerate() {
        if node.kind != K::If {
            continue;
        }
        let call = exit_call(ast, id);
        if let Some(block) = ast.parent(id)
            && statement_list(ast.kind(block))
            && (call.is_some() || exits(ast, id))
            && let Some(condition) = ast.field(id, F::Condition)
        {
            tests
                .entry(block)
                .or_insert_with(Vec::new)
                .push((condition, call));
        }
    }
    tests
}

/// The names of what is declared to return `never`.
pub(in super::super) fn never_names<'a>(ast: &Ast<'a>) -> impl Iterator<Item = &'a str> {
    (0..ast.nodes.len()).filter_map(|id| {
        if ast.kind(id) != K::Primitive || ast.text(id) != "never" {
            return None;
        }
        let owner = (ast.near_ancestors(id)).find(|&owner| {
            !ast.is(
                owner,
                &[K::TypeAnnotation, K::FunctionType, K::ParenthesizedType],
            )
        })?;
        let name = (ast.field(owner, F::Name)).or_else(|| ast.field(owner, F::Pattern))?;
        Some(ast.text(name))
    })
}

pub(in super::super) fn exits(ast: &Ast, statement: Id) -> bool {
    last_of_branch(ast, statement)
        .is_some_and(|last| ast.is(last, &[K::Return, K::Throw, K::Break, K::Continue]))
}

/// The call that ends the branch of the `if` statement.
fn exit_call(ast: &Ast, statement: Id) -> Option<Id> {
    call_of(ast, last_of_branch(ast, statement)?)
}

fn call_of(ast: &Ast, statement: Id) -> Option<Id> {
    (ast.kind(statement) == K::ExpressionStatement)
        .then(|| ast.first(statement))
        .flatten()
        .filter(|&call| ast.kind(call) == K::Call)
}

fn last_of_branch(ast: &Ast, statement: Id) -> Option<Id> {
    let branch = ast.field(statement, F::Consequence)?;
    let last = (ast.kind(branch) == K::Block).then(|| ast.children(branch).last());
    Some(last.flatten().unwrap_or(branch))
}
