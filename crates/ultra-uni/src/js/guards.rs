//! Statements such as `if (!name) return;`, after which a variable has a value.

use std::collections::HashMap;

use super::ast::{Ast, F, Id, K};
use super::flow::Flow;
use super::scope::{Scopes, SymbolId};

pub struct Guards {
    /// The last node of the first guard of a variable in a list of statements.
    ends: HashMap<(SymbolId, Id), Id>,
}

impl Guards {
    pub fn new(ast: &Ast, scopes: &Scopes, flow: &Flow) -> Self {
        let mut ends = HashMap::new();
        for id in (0..ast.nodes.len()).filter(|&id| ast.kind(id) == K::If) {
            if let Some(symbol) = guarded_symbol(ast, scopes, flow, id)
                && let Some(list) = ast.parent(id)
            {
                ends.entry((symbol, list)).or_insert(ast.last(id));
            }
        }
        Self { ends }
    }

    /// Whether a guard before `id` proves that the variable has a value there.
    pub fn cover(&self, ast: &Ast, symbol: SymbolId, id: Id) -> bool {
        ast.near_ancestors(id)
            .filter_map(|list| self.ends.get(&(symbol, list)))
            .any(|&end| end < id)
    }
}

fn guarded_symbol(ast: &Ast, scopes: &Scopes, flow: &Flow, statement: Id) -> Option<SymbolId> {
    let lists = [K::Program, K::Block, K::Case, K::Default];
    let test = ast.peel(ast.field(statement, F::Condition)?);
    let is_guard = ast.kind(test) == K::Unary
        && ast.operator(test) == "!"
        && ast.is(ast.parent(statement)?, &lists)
        && !flow.completes(ast.field(statement, F::Consequence)?);
    scopes
        .resolve(ast.peel(ast.field(test, F::Argument).filter(|_| is_guard)?))
        .filter(|&symbol| !scopes.symbols[symbol].written)
}
