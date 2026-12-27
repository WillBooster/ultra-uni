use super::super::File;
use super::{Ast, F, Id, K, Project, Site, Type, exits};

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
        if let Some(guard) = controlling_test(ast, parent, current) {
            guards.push(guard);
        }
        current = parent;
    }
    guards
}

pub(super) fn statement_list(kind: K) -> bool {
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

fn controlling_test(ast: &Ast, parent: Id, current: Id) -> Option<(Id, bool)> {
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
        if ast.is(previous, &[K::If, K::Try]) && writes_to(ast, previous, id) {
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

fn direct_write(ast: &Ast, statement: Id, id: Id) -> Option<Id> {
    if ast.kind(statement) != K::ExpressionStatement {
        return None;
    }
    let expression = ast.peel(ast.first(statement)?);
    if ast.kind(expression) != K::Call {
        return writes_binding(ast, expression, id).then_some(expression);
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

fn writes_binding(ast: &Ast, node: Id, id: Id) -> bool {
    ast.is(node, &[K::Assign, K::AugAssign])
        && ast
            .field(node, F::Left)
            .is_some_and(|left| same_value(ast, left, id))
}

fn writes_to(ast: &Ast, statement: Id, id: Id) -> bool {
    ast.subtree(statement)
        .any(|node| writes_binding(ast, node, id))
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
                    return Some(ty);
                }
                let alternatives =
                    writes.map(|write| self.after_write(site, write, ty.clone(), declared));
                Some(Type::alternatives(
                    std::iter::once(ty.clone()).chain(alternatives),
                ))
            }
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
        let Some(object) = ast.field(expr, F::Object) else {
            return false;
        };
        expr = object;
    }
    false
}

pub(super) fn same_value(ast: &Ast, mut a: Id, mut b: Id) -> bool {
    for _ in 0..16 {
        a = ast.peel_types(a);
        b = ast.peel_types(b);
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
