use std::{cell::RefCell, collections::HashMap};

use super::{
    super::File,
    Access, Ast, Id, K,
    writes::{name_of, parts_of, writes_any_part},
};
use crate::js::scope::{Scopes, SymbolId};

pub(super) const MAX_DISTANCE: usize = 16;

#[derive(Default)]
pub(in super::super) struct Histories<'a> {
    symbols: RefCell<HashMap<(Id, SymbolId), History>>,
    first_member_writes: RefCell<HashMap<(Id, &'a str), Option<Id>>>,
}

struct History {
    statements: Vec<Id>,
    first_write: Option<Id>,
}

/// The statements before `current` in its list, the nearest first. Far back, only those that have
/// the variable `id` in more than an expression that reads it, or that assign to the member `id`.
pub(super) fn previous_statements(file: &File, current: Id, id: Id) -> impl Iterator<Item = Id> {
    let ast = &file.ast;
    let near =
        std::iter::successors(ast.previous(current), |&at| ast.previous(at)).take(MAX_DISTANCE);
    let window = near.clone();
    let far = std::iter::once_with(move || {
        let end = window.last().filter(|&end| ast.previous(end).is_some());
        distant_statements(file, current, id, end)
    });
    near.chain(far.flatten())
}

fn distant_statements(file: &File, current: Id, id: Id, end: Option<Id>) -> Vec<Id> {
    let ast = &file.ast;
    let (Some(list), Some(end)) = (ast.parent(current), end) else {
        return Vec::new();
    };
    if ast.is(ast.peel(id), &[K::Member, K::Subscript]) {
        return member_writes(file, list, id, end);
    }
    let Some(scopes) = &file.scopes else {
        return Vec::new();
    };
    let Some(symbol) = scopes.resolve(id) else {
        return Vec::new();
    };
    let mut histories = file.histories.symbols.borrow_mut();
    let history = histories
        .entry((list, symbol))
        .or_insert_with(|| History::new(file, scopes, list, symbol, id));
    history.before(end)
}

impl History {
    fn new(file: &File, scopes: &Scopes, list: Id, symbol: SymbolId, id: Id) -> Self {
        let ast = &file.ast;
        let refs = &scopes.symbols[symbol].refs;
        let start = refs.partition_point(|&index| scopes.refs[index].id <= list);
        let end = refs.partition_point(|&index| scopes.refs[index].id <= ast.last(list));
        let mut statements: Vec<_> = refs[start..end]
            .iter()
            .filter_map(|&index| {
                let usage = &scopes.refs[index];
                let owner = statement(ast, list, usage.id)?;
                let is_read = usage.access == Access::Read
                    && ast.is(owner, &[K::ExpressionStatement, K::LexicalDecl]);
                (!is_read).then_some(owner)
            })
            .collect();
        statements.dedup();
        let first_write = statements
            .iter()
            .copied()
            .find(|&owner| writes_any_part(file, owner, id));
        Self {
            statements,
            first_write,
        }
    }

    fn before(&self, end: Id) -> Vec<Id> {
        let end = self.statements.partition_point(|&owner| owner < end);
        let start = end.saturating_sub(MAX_DISTANCE);
        let recent = self.statements[start..end].iter().rev().copied();
        let older = self
            .first_write
            .filter(|&write| start > 0 && write < self.statements[start]);
        recent.chain(older).collect()
    }
}

fn member_writes(file: &File, list: Id, id: Id, mut end: Id) -> Vec<Id> {
    let ast = &file.ast;
    let sources: Vec<_> = parts_of(ast, id)
        .filter_map(|part| file.writes.get(name_of(ast, part)).map(Vec::as_slice))
        .collect();
    let mut result = Vec::new();
    while let Some(write) = sources
        .iter()
        .filter_map(|writes| {
            let count = writes.partition_point(|&write| write < end);
            writes[..count].last().copied()
        })
        .max()
        .filter(|&write| write > list)
    {
        end = write;
        let Some(owner) = statement(ast, list, write) else {
            continue;
        };
        end = owner;
        result.push(owner);
        if result.len() == MAX_DISTANCE {
            let mut cache = file.histories.first_member_writes.borrow_mut();
            let first = cache
                .entry((list, ast.text(id)))
                .or_insert_with(|| first_member_write(file, list, id, &sources));
            result.extend(first.filter(|&write| write < owner));
            break;
        }
    }
    result
}

fn first_member_write(file: &File, list: Id, id: Id, sources: &[&[Id]]) -> Option<Id> {
    let ast = &file.ast;
    sources
        .iter()
        .filter_map(|writes| {
            let start = writes.partition_point(|&write| write <= list);
            writes[start..]
                .iter()
                .take_while(|&&write| write <= ast.last(list))
                .filter_map(|&write| statement(ast, list, write))
                .find(|&owner| writes_any_part(file, owner, id))
        })
        .min()
}

fn statement(ast: &Ast, list: Id, id: Id) -> Option<Id> {
    std::iter::once(id)
        .chain(ast.near_ancestors(id))
        .find(|&owner| ast.parent(owner) == Some(list))
}
