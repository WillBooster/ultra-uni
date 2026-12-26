use super::{Ast, F, Id, K, exits, same_value};

pub(super) fn conditions(ast: &Ast, id: Id, stable: bool) -> Vec<(Id, bool)> {
    let mut guards = Vec::new();
    let mut current = id;
    for parent in ast.near_ancestors(id) {
        if ast.is_function(parent) && !stable || guards.len() >= 32 {
            break;
        }
        if ast.is(parent, &[K::Case, K::Default]) {
            guards.push((parent, true));
        } else if ast.is(parent, &[K::Block, K::Program]) {
            if previous_guards(ast, current, id, &mut guards) {
                break;
            }
        } else if let Some(guard) = controlling_test(ast, parent, current) {
            guards.push(guard);
        }
        current = parent;
    }
    guards
}

fn controlling_test(ast: &Ast, parent: Id, current: Id) -> Option<(Id, bool)> {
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
        if ast.kind(previous) == K::If
            && exits(ast, previous)
            && let Some(test) = ast.field(previous, F::Condition)
        {
            guards.push((test, false));
        }
        if let Some(write) = preceding_write(ast, previous, id) {
            guards.push((write, true));
            if ast.kind(write) != K::If {
                return true;
            }
        }
        sibling = previous;
    }
    false
}

fn preceding_write(ast: &Ast, statement: Id, id: Id) -> Option<Id> {
    if ast.kind(statement) == K::If {
        return guarded_initialization(ast, statement, id)
            .or_else(|| conditional_value(ast, statement, id).map(|_| statement));
    }
    if ast.kind(statement) == K::Try {
        let handler = ast.field(statement, F::Handler)?;
        if !exits(ast, handler)
            || ast
                .field(statement, F::Finalizer)
                .is_some_and(|body| writes_to(ast, body, id))
        {
            return None;
        }
        let body = ast.field(statement, F::Body)?;
        return last_write(ast, body, id, |item| direct_write(ast, item, id));
    }
    direct_write(ast, statement, id)
}

pub(super) fn conditional_value(ast: &Ast, statement: Id, id: Id) -> Option<(Id, Id)> {
    if ast.field(statement, F::Alternative).is_some() {
        return None;
    }
    let mut body = ast.field(statement, F::Consequence)?;
    if ast.kind(body) == K::Block {
        let mut statements = ast.children(body);
        body = statements.next()?;
        if statements.next().is_some() {
            return None;
        }
    }
    let write = direct_write(ast, body, id)?;
    if ast.kind(write) != K::Assign {
        return None;
    }
    Some((
        ast.field(statement, F::Condition)?,
        ast.field(write, F::Right)?,
    ))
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

fn guarded_initialization(ast: &Ast, statement: Id, id: Id) -> Option<Id> {
    let condition = ast.peel(ast.field(statement, F::Condition)?);
    if ast.operator(condition) != "!" || !same_value(ast, ast.field(condition, F::Argument)?, id) {
        return None;
    }
    let body = ast.field(statement, F::Consequence)?;
    let initialized = after_branch(ast, body, id, false, 0).unwrap_or(true);
    let unchanged = ast
        .field(statement, F::Alternative)
        .is_none_or(|other| after_branch(ast, other, id, true, 0).unwrap_or(true));
    (initialized && unchanged).then_some(id)
}

fn after_branch(
    ast: &Ast,
    statement: Id,
    id: Id,
    mut initialized: bool,
    depth: usize,
) -> Option<bool> {
    if depth >= 16 {
        return Some(false);
    }
    match ast.kind(statement) {
        K::Throw | K::Return | K::Continue | K::Break => None,
        K::Block | K::Else => {
            for child in ast.children(statement) {
                initialized = after_branch(ast, child, id, initialized, depth + 1)?;
            }
            Some(initialized)
        }
        K::If => {
            let test = ast
                .field(statement, F::Condition)
                .map(|test| ast.peel(test));
            initialized &= !test.is_some_and(|test| writes_to(ast, test, id));
            let branch = |field| {
                let known =
                    initialized || test.is_some_and(|test| non_null_branch(ast, test, id, field));
                ast.field(statement, field).map_or(Some(known), |child| {
                    after_branch(ast, child, id, known, depth + 1)
                })
            };
            match (branch(F::Consequence), branch(F::Alternative)) {
                (None, other) | (other, None) => other,
                (Some(yes), Some(no)) => Some(yes && no),
            }
        }
        _ => {
            if let Some(write) = direct_write(ast, statement, id) {
                return Some(non_null_assignment(ast, write));
            }
            Some(initialized && !writes_to(ast, statement, id))
        }
    }
}

fn non_null_branch(ast: &Ast, test: Id, id: Id, branch: F) -> bool {
    if ast.operator(test) == "!" {
        branch == F::Alternative
            && ast
                .field(test, F::Argument)
                .is_some_and(|arg| same_value(ast, ast.peel(arg), id))
    } else {
        branch == F::Consequence && same_value(ast, test, id)
    }
}

fn writes_to(ast: &Ast, statement: Id, id: Id) -> bool {
    ast.subtree(statement)
        .any(|node| writes_binding(ast, node, id))
}

fn non_null_assignment(ast: &Ast, assign: Id) -> bool {
    ast.kind(assign) == K::Assign
        && ast.field(assign, F::Right).is_some_and(|value| {
            matches!(
                ast.kind(value),
                K::New | K::Object | K::Array | K::Str | K::Number | K::Arrow | K::Function
            )
        })
}
