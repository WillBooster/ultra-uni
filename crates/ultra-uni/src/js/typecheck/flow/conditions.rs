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
            return true;
        }
        sibling = previous;
    }
    false
}

fn preceding_write(ast: &Ast, statement: Id, id: Id) -> Option<Id> {
    if ast.kind(statement) == K::If {
        return guarded_initialization(ast, statement, id);
    }
    direct_write(ast, statement, id)
}

fn direct_write(ast: &Ast, statement: Id, id: Id) -> Option<Id> {
    if ast.kind(statement) != K::ExpressionStatement {
        return None;
    }
    let write = ast.first(statement)?;
    if !ast.is(write, &[K::Assign, K::AugAssign])
        || !same_value(ast, ast.field(write, F::Left)?, id)
    {
        return None;
    }
    Some(write)
}

fn guarded_initialization(ast: &Ast, statement: Id, id: Id) -> Option<Id> {
    let condition = ast.peel(ast.field(statement, F::Condition)?);
    if ast.operator(condition) != "!" || !same_value(ast, ast.field(condition, F::Argument)?, id) {
        return None;
    }
    let body = ast.field(statement, F::Consequence)?;
    let assign = if ast.kind(body) == K::Block {
        last_write_in_block(ast, body, id)?
    } else {
        direct_write(ast, body, id)?
    };
    if ast.kind(assign) != K::Assign {
        return None;
    }
    let value = ast.field(assign, F::Right)?;
    if !ast.is(
        value,
        &[
            K::New,
            K::Object,
            K::Array,
            K::Str,
            K::Number,
            K::Arrow,
            K::Function,
        ],
    ) {
        return None;
    }
    Some(id)
}

fn last_write_in_block(ast: &Ast, body: Id, id: Id) -> Option<Id> {
    let mut candidate = None;
    for statement in ast.children(body) {
        if let Some(write) = direct_write(ast, statement, id) {
            candidate = Some(write);
        } else if candidate.is_some()
            && ast.subtree(statement).any(|node| {
                ast.is(node, &[K::Assign, K::AugAssign])
                    && ast
                        .field(node, F::Left)
                        .is_some_and(|left| same_value(ast, left, id))
            })
        {
            candidate = None;
        }
    }
    candidate
}
