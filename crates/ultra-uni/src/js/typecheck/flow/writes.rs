use std::collections::HashMap;

use super::{
    super::File, Access, Ast, F, Id, K, Project, Site, Type, conditions::same_reference,
    definitely_present,
};
use crate::js::scope::{Scopes, Symbol};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn after_write(
        &self,
        site: Site,
        test: Id,
        ty: Type<'a>,
        declared: &Type<'a>,
    ) -> Type<'a> {
        let ast = self.ast(site);
        let Some(right) = ast.field(test, F::Right) else {
            return ty;
        };
        let rhs = self.infer(site.at(right));
        let op = ast.operator(test);
        if matches!(op, "??=" | "||=" | "&&=") {
            return self.logical_result(op, ty, self.assigned(rhs, declared), declared);
        }
        if ast.kind(test) == K::Assign && self.compatible(&rhs, declared) {
            if !matches!(declared, Union(_) | Evolving | Atom("boolean"))
                && !rhs.choices().iter().any(Type::unknown)
            {
                return declared.clone();
            }
            let target = declared.clone().without_null();
            // `a = b = {}` gives both what the literal is.
            let value = std::iter::successors(Some(ast.peel(right)), |&id| {
                (ast.kind(id) == K::Assign)
                    .then(|| ast.field(id, F::Right))
                    .flatten()
                    .map(|id| ast.peel(id))
            });
            if value.take(16).any(|id| ast.kind(id) == K::Object) {
                let mut matching =
                    (target.choices().iter()).filter(|part| self.normalizes_to(&rhs, part));
                if let Some(first) = matching.next()
                    && matching.next().is_none()
                {
                    return first.clone();
                }
            }
            return self.assigned(rhs, declared);
        }
        if ast.kind(test) == K::AugAssign {
            return Type::alternatives(ty.choices().iter().map(Type::wide));
        }
        if definitely_present(&rhs) {
            return declared.clone().without_null();
        }
        declared.clone()
    }

    /// The alternatives of `declared` that a value of the type `value` can be. A part of it that
    /// fits several is unknown, as `compatible` accepts what it cannot decide.
    fn assigned(&self, value: Type<'a>, declared: &Type<'a>) -> Type<'a> {
        if matches!(declared, Evolving) {
            return value;
        }
        let parts = value.choices().iter().map(|part| {
            let is_object = matches!(part, Shape(_) | Applied(..) | Intersection(_) | Tuple(_));
            let fits: Vec<_> = (declared.choices().iter())
                .filter(|choice| is_object && !choice.absent() && self.compatible(part, choice))
                .cloned()
                .collect();
            match &fits[..] {
                [] => part.clone(),
                [only] => only.clone(),
                _ if fits.iter().any(|choice| part.same_evidence(choice)) => part.clone(),
                _ => Opaque,
            }
        });
        Type::alternatives(parts.collect::<Vec<_>>())
    }
}

/// Where values are assigned to each name of a variable or member. Every name in a pattern counts.
pub(in super::super) fn writes<'a>(ast: &Ast<'a>) -> HashMap<&'a str, Vec<Id>> {
    let mut writes = HashMap::new();
    for (id, node) in ast.nodes.iter().enumerate() {
        let is_write = match node.kind {
            K::Assign | K::AugAssign => true,
            K::ForIn => !(["const", "let", "var"].iter()).any(|word| ast.token(id, word).is_some()),
            _ => false,
        };
        let Some(left) = ast.field(id, F::Left).filter(|_| is_write) else {
            continue;
        };
        let target = ast.peel(left);
        let end = if ast.is(target, &[K::ObjectPattern, K::ArrayPattern]) {
            ast.last(target)
        } else {
            target
        };
        for target in target..=end {
            (writes.entry(name_of(ast, target)).or_insert_with(Vec::new)).push(target);
        }
    }
    for targets in writes.values_mut() {
        targets.sort_unstable();
    }
    writes
}

pub(super) fn last_write(file: &File, id: Id) -> Option<Id> {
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
            K::Ident => ast.field_of(declaration) == F::Parameter,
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

pub(super) fn name_of<'a>(ast: &Ast<'a>, reference: Id) -> &'a str {
    let id = ast.peel(reference);
    match ast.kind(id) {
        K::Member | K::Subscript => ast.property_name(id).unwrap_or("[]"),
        _ => ast.text(id),
    }
}

pub(super) fn switch_writes(file: &File, case: Id, id: Id) -> bool {
    let ast = &file.ast;
    let Some(body) = ast.parent(case) else {
        return false;
    };
    let Some(switch) = ast.parent(body) else {
        return false;
    };
    ast.field(switch, F::Value)
        .is_some_and(|value| writes_any_part(file, value, id))
        || writes_any_part(file, body, id)
            && ast
                .children(body)
                .filter_map(|case| ast.field(case, F::Value))
                .any(|test| writes_any_part(file, test, id))
}

pub(super) fn header_writes(file: &File, loop_id: Id, id: Id) -> bool {
    file.ast
        .field(loop_id, F::Left)
        .is_some_and(|left| writes_any_part(file, left, id))
}

pub(super) fn writes_binding(ast: &Ast, node: Id, id: Id) -> bool {
    ast.is(node, &[K::Assign, K::AugAssign])
        && ast
            .field(node, F::Left)
            .is_some_and(|left| same_reference(ast, left, id, false))
}

pub(super) fn writes_to(file: &File, statement: Id, id: Id) -> bool {
    let ast = &file.ast;
    let Some(writes) = file.writes.get(name_of(ast, id)) else {
        return false;
    };
    let start = writes.partition_point(|&write| write < statement);
    (writes[start..].iter())
        .take_while(|&&write| write <= ast.last(statement))
        .any(|&target| same_reference(ast, target, id, false))
}

/// Whether the statement writes to the reference or to an object that it goes through.
pub(super) fn writes_any_part(file: &File, statement: Id, reference: Id) -> bool {
    parts_of(&file.ast, reference).any(|part| writes_to(file, statement, part))
}

/// The reference and the objects that it goes through.
pub(super) fn parts_of(ast: &Ast, reference: Id) -> impl Iterator<Item = Id> {
    std::iter::successors(Some(ast.peel(reference)), |&id| {
        ast.field(id, F::Object).map(|object| ast.peel(object))
    })
    .take(16)
}

pub(super) fn writes_before_increment(file: &File, loop_id: Id, increment: Id, id: Id) -> bool {
    file.ast
        .field(loop_id, F::Body)
        .is_some_and(|body| writes_any_part(file, body, id))
        || writes_before(file, increment, id)
}

fn writes_before(file: &File, expression: Id, reference: Id) -> bool {
    let ast = &file.ast;
    (ast.subtree(expression))
        .take_while(|&id| id < reference)
        .filter(|&id| ast.is(id, &[K::Assign, K::AugAssign]) && !ast.contains(id, reference))
        .any(|id| writes_any_part(file, id, reference))
}
