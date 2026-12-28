use super::super::File;
use super::{Access, Ast, F, Id, K, Project, Site, Type};

pub(super) fn conditions(file: &File, id: Id, stable: bool) -> Vec<(Id, bool)> {
    let ast = &file.ast;
    let mut guards = Vec::new();
    let mut current = id;
    for parent in ast.near_ancestors(id) {
        if ast.is_function(parent) && !stable || guards.len() >= 32 {
            break;
        }
        if statement_list(ast.kind(parent)) {
            if stable {
                stable_guards(file, parent, current, &mut guards);
            } else if previous_guards(ast, current, id, &mut guards) {
                break;
            }
        }
        if let Some(guard) = controlling_test(ast, parent, current, id) {
            guards.push(guard);
        }
        current = parent;
    }
    if !stable
        && let Some(write) = stable_assignment(file, id)
        && !guards.iter().any(|&(guard, _)| guard == write)
    {
        guards.push((write, true))
    }
    guards
}

fn stable_assignment(file: &File, read: Id) -> Option<Id> {
    let ast = &file.ast;
    if ast.kind(read) != K::Ident {
        return None;
    }
    let scopes = file.scopes.as_ref()?;
    let symbol = &scopes.symbols[scopes.resolve(read)?];
    if symbol.decls.len() != 1
        || ast.kind(symbol.decls[0].node) != K::OptionalParam
        || symbol.refs.len() > 256
    {
        return None;
    }
    let mut writes = scopes
        .refs_of(symbol)
        .filter(|r| matches!(r.access, Access::Write | Access::ReadWrite));
    let left = writes.next()?.id;
    if writes.next().is_some() {
        return None;
    }
    let write = ast.parent(left)?;
    let statement = ast.parent(write)?;
    if ast.kind(statement) != K::ExpressionStatement
        || ast.kind(write) != K::Assign
        || ast.field(write, F::Left) != Some(left)
        || ast.last(statement) >= read
    {
        return None;
    }
    let block = ast.parent(statement)?;
    if !statement_list(ast.kind(block)) {
        return None;
    }
    for owner in ast.near_ancestors(read) {
        if owner == block {
            return Some(write);
        }
        if ast.is(owner, &[K::FunctionDecl, K::GeneratorDecl, K::Method]) {
            return None;
        }
    }
    None
}

fn statement_list(kind: K) -> bool {
    matches!(kind, K::Case | K::Default | K::Block | K::Program)
}

fn stable_guards(file: &File, parent: Id, current: Id, guards: &mut Vec<(Id, bool)>) {
    if let Some(tests) = file.exit_tests.get(&parent) {
        let end = tests.partition_point(|&test| test < current);
        guards.extend(
            tests[..end]
                .iter()
                .rev()
                .take(32 - guards.len())
                .map(|&test| (test, false)),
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

fn previous_guards(ast: &Ast, current: Id, id: Id, guards: &mut Vec<(Id, bool)>) -> bool {
    let mut sibling = current;
    for _ in 0..16 {
        let Some(previous) = ast.previous(sibling) else {
            break;
        };
        if ast.is(
            previous,
            &[K::If, K::Try, K::For, K::ForIn, K::While, K::Do],
        ) && (writes_to(ast, previous, id)
            || exit_test(ast, previous)
                .is_some_and(|test| ast.subtree(test).any(|part| accesses(ast, part, id))))
        {
            guards.push((previous, true));
        } else if ast.kind(previous) == K::If
            && exits(ast, previous)
            && let Some(test) = ast.field(previous, F::Condition)
        {
            guards.push((test, false));
        } else if let Some(write) = direct_write(ast, previous, id) {
            guards.push((write, true));
            return true;
        }
        sibling = previous;
    }
    false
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
    last_write(ast, ast.field(expression, F::Arguments)?, id, |arg| {
        let arg = ast.peel(arg);
        writes_binding(ast, arg, id).then_some(arg)
    })
}

fn last_write(ast: &Ast, body: Id, id: Id, unconditional: impl Fn(Id) -> Option<Id>) -> Option<Id> {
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
            K::Try
                if ast
                    .field(stmt, F::Handler)
                    .is_some_and(|handler| exits(ast, handler))
                    && !ast
                        .field(stmt, F::Finalizer)
                        .is_some_and(|body| writes_to(ast, body, site.id))
                    && let Some(body) = ast.field(stmt, F::Body) =>
            {
                self.after_branch(site, body, ty, declared, depth + 1)
            }
            _ if let Some(write) = direct_write(ast, stmt, site.id) => {
                Some(self.after_write(site, write, ty, declared))
            }
            _ => {
                let mut writes = ast
                    .subtree(stmt)
                    .filter(|&id| writes_binding(ast, id, site.id))
                    .peekable();
                if writes.peek().is_none() {
                    return Some(self.after_loop(site, stmt, ty));
                }
                let alternatives =
                    writes.map(|write| self.after_write(site, write, ty.clone(), declared));
                let any = Type::alternatives(std::iter::once(ty.clone()).chain(alternatives));
                let after = self.after_body(site, stmt, ty, any, declared, depth);
                Some(self.after_loop(site, stmt, after))
            }
        }
    }

    /// The type after the runs of a loop, of which `any` has every value that the statement gives.
    fn after_body(
        &self,
        site: Site,
        stmt: Id,
        before: Type<'a>,
        any: Type<'a>,
        declared: &Type<'a>,
        depth: usize,
    ) -> Type<'a> {
        let ast = self.ast(site);
        let Some(body) = ast.field(stmt, F::Body).filter(|_| ast.is_loop(stmt)) else {
            return any;
        };
        let is_written_outside = (ast.subtree(stmt))
            .any(|id| !ast.contains(body, id) && writes_binding(ast, id, site.id));
        let jumps = (ast.subtree(body)).any(|id| ast.is(id, &[K::Break, K::Continue]));
        if is_written_outside || jumps {
            return any;
        }
        match self.after_branch(site, body, any, declared, depth + 1) {
            None => before,
            Some(after) if ast.kind(stmt) == K::Do => after,
            Some(after) => Type::alternatives([before, after]),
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
            let input = if writes_to(ast, test, site.id) {
                declared.clone()
            } else {
                self.assume(site, ty.clone(), test, field == F::Consequence)
            };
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

pub(in super::super) fn exit_tests(ast: &Ast) -> std::collections::HashMap<Id, Vec<Id>> {
    let mut tests = std::collections::HashMap::new();
    for (id, node) in ast.nodes.iter().enumerate() {
        if node.kind == K::If
            && let Some(block) = ast.parent(id)
            && statement_list(ast.kind(block))
            && exits(ast, id)
            && let Some(condition) = ast.field(id, F::Condition)
        {
            tests.entry(block).or_insert_with(Vec::new).push(condition);
        }
    }
    tests
}

pub(in super::super) fn exits(ast: &Ast, statement: Id) -> bool {
    let field = if ast.kind(statement) == K::Catch {
        F::Body
    } else {
        F::Consequence
    };
    let Some(mut then) = ast.field(statement, field) else {
        return false;
    };
    if ast.kind(then) == K::Block
        && let Some(last) = ast.children(then).last()
    {
        then = last;
    }
    ast.is(then, &[K::Return, K::Throw, K::Break, K::Continue])
}
