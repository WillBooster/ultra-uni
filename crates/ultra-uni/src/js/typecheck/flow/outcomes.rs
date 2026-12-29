use super::{
    Ast, F, Id, K,
    conditions::{has_break, statement_list},
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
};

pub(in super::super) struct Outcome {
    pub(super) test: Id,
    pub(super) truth: bool,
    pub(super) path: Path,
}

pub(super) enum Path {
    Assertion,
    Exit(Vec<Id>),
    Branches(Vec<Id>),
}

#[derive(Default)]
pub(in super::super) struct GuardIndex<'a> {
    by_name: HashMap<&'a str, Vec<usize>>,
    exits: Vec<usize>,
    confirmed: RefCell<Vec<usize>>,
    next: Cell<usize>,
    resolving: Cell<bool>,
}

impl<'a> GuardIndex<'a> {
    pub(super) fn build(ast: &Ast<'a>, entries: &[Outcome]) -> Self {
        let mut result = Self::default();
        for (index, outcome) in entries.iter().enumerate() {
            let tests = match &outcome.path {
                Path::Exit(_) => {
                    result.exits.push(index);
                    continue;
                }
                Path::Branches(tests) => &tests[..],
                Path::Assertion => std::slice::from_ref(&outcome.test),
            };
            for &test in tests {
                for leaf in ast.subtree(test).filter(|&node| ast.last(node) == node) {
                    let calls = result.by_name.entry(ast.text(leaf)).or_default();
                    if calls.last() != Some(&index) {
                        calls.push(index);
                    }
                }
            }
        }
        result
    }

    pub(super) fn resolve_before(
        &self,
        end: usize,
        entries: &[Outcome],
        is_certain: &dyn Fn(&Outcome) -> bool,
    ) -> bool {
        while let Some(&i) = self.exits.get(self.next.get()).filter(|&&i| i < end) {
            // Inferring the callee can itself ask for guards in this list.
            if self.resolving.replace(true) {
                return false;
            }
            if is_certain(&entries[i]) {
                self.confirmed.borrow_mut().push(i);
            }
            self.resolving.set(false);
            self.next.set(self.next.get() + 1);
        }
        true
    }

    pub(super) fn before(&self, name: &str, end: usize) -> impl Iterator<Item = usize> {
        let calls = self
            .by_name
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut calls = calls[..calls.partition_point(|&i| i < end)]
            .iter()
            .copied()
            .rev()
            .peekable();
        let mut count = self.confirmed.borrow().partition_point(|&i| i < end);
        let mut branches = std::iter::from_fn(move || {
            count = count.checked_sub(1)?;
            Some(self.confirmed.borrow()[count])
        })
        .peekable();
        std::iter::from_fn(move || {
            if calls.peek() > branches.peek() {
                calls.next()
            } else {
                branches.next()
            }
        })
    }
}

impl Outcome {
    /// The call that is a statement of its own, unlike the condition of an `if`.
    pub(super) fn call(&self) -> Option<Id> {
        matches!(self.path, Path::Assertion).then_some(self.test)
    }
}

/// What the statements in each list tell about the code after them.
pub(in super::super) fn outcomes(ast: &Ast, never: &HashSet<&str>) -> HashMap<Id, Vec<Outcome>> {
    let mut outcomes = HashMap::new();
    for (id, node) in ast.nodes.iter().enumerate() {
        if matches!(node.kind, K::If | K::ExpressionStatement)
            && let Some(list) = ast.parent(id)
            && statement_list(ast.kind(list))
            && let Some(outcome) = outcome(ast, id, never)
        {
            outcomes.entry(list).or_insert_with(Vec::new).push(outcome);
        }
    }
    outcomes
}

fn outcome(ast: &Ast, statement: Id, never: &HashSet<&str>) -> Option<Outcome> {
    if ast.kind(statement) != K::If {
        return Some(Outcome {
            test: call_of(ast, statement)?,
            truth: true,
            path: Path::Assertion,
        });
    }
    if ast.field(statement, F::Alternative).is_some() {
        let mut tests = Vec::new();
        collect_exit_tests(ast, statement, 0, &mut tests);
        if tests.len() > 1 {
            return Some(Outcome {
                test: statement,
                truth: true,
                path: Path::Branches(tests),
            });
        }
    }
    let test = ast.field(statement, F::Condition)?;
    [(F::Consequence, false), (F::Alternative, true)]
        .into_iter()
        .filter_map(|(field, truth)| {
            let calls = leaving_calls(ast, ast.field(statement, field)?, 0)?;
            Some((truth, calls))
        })
        .min_by_key(|(_, calls)| calls.len())
        .filter(|(_, calls)| {
            calls
                .iter()
                .all(|&id| possible_exit(ast, id, never).is_some())
        })
        .map(|(truth, calls)| Outcome {
            test,
            truth,
            path: Path::Exit(calls),
        })
}

pub(super) struct ExitCall {
    pub(super) callee: Id,
    pub(super) process: Option<Id>,
    pub(super) declared: bool,
}

pub(super) fn possible_exit(ast: &Ast, call: Id, never: &HashSet<&str>) -> Option<ExitCall> {
    let callee = ast.callee(call)?;
    let name = ast.property_name(callee).unwrap_or(ast.text(callee));
    let process = ast
        .field(callee, F::Object)
        .filter(|&id| name == "exit" && ast.is_ident(id, "process"));
    let declared = never.contains(name);
    (process.is_some() || declared).then_some(ExitCall {
        callee,
        process,
        declared,
    })
}

fn collect_exit_tests(ast: &Ast, statement: Id, depth: usize, tests: &mut Vec<Id>) -> bool {
    if depth >= 16 {
        return false;
    }
    let mut can_exit = false;
    match ast.kind(statement) {
        K::If => {
            for field in [F::Consequence, F::Alternative] {
                if let Some(child) = ast.field(statement, field) {
                    can_exit |= collect_exit_tests(ast, child, depth + 1, tests);
                }
            }
            if can_exit {
                tests.extend(ast.field(statement, F::Condition));
            }
        }
        K::Block | K::Else => {
            for child in ast.children(statement) {
                can_exit |= collect_exit_tests(ast, child, depth + 1, tests);
            }
        }
        _ => return leaving_calls(ast, statement, depth).is_some(),
    }
    can_exit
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

/// Whether the consequence of the `if` statement leaves the list of statements around it.
pub(in super::super) fn exits(ast: &Ast, statement: Id) -> bool {
    (ast.field(statement, F::Consequence))
        .and_then(|branch| leaving_calls(ast, branch, 0))
        .is_some_and(|calls| calls.is_empty())
}

/// The calls that must not return so that nothing runs after the statement, if that is possible.
// code-gauge-allow functionNcss -- one table says how each kind of statement leaves
pub(super) fn leaving_calls(ast: &Ast, statement: Id, depth: usize) -> Option<Vec<Id>> {
    if depth >= 16 {
        return None;
    }
    let inner = |id| leaving_calls(ast, id, depth + 1);
    let both = |a: Vec<Id>, b| Some([a, inner(b)?].concat());
    match ast.kind(statement) {
        K::Return | K::Throw | K::Break | K::Continue => Some(Vec::new()),
        K::ExpressionStatement => Some(vec![call_of(ast, statement)?]),
        K::Block | K::Else => inner(ast.children(statement).last()?),
        K::If => both(
            inner(ast.field(statement, F::Consequence)?)?,
            ast.field(statement, F::Alternative)?,
        ),
        K::Try => {
            let body_of = |field| {
                let part = ast.field(statement, field)?;
                Some(ast.field(part, F::Body).unwrap_or(part))
            };
            if let Some(calls) = body_of(F::Finalizer).and_then(inner) {
                return Some(calls);
            }
            let calls = inner(ast.field(statement, F::Body)?)?;
            match body_of(F::Handler) {
                Some(handler) => both(calls, handler),
                None => Some(calls),
            }
        }
        K::Switch => {
            let clauses = ast.field(statement, F::Body)?;
            let has_default = ast.children(clauses).any(|id| ast.kind(id) == K::Default);
            if !has_default || has_break(ast, statement) {
                return None;
            }
            // The other clauses leave too or run into the last one.
            inner(ast.children(ast.children(clauses).last()?).last()?)
        }
        _ => None,
    }
}

pub(super) fn call_of(ast: &Ast, statement: Id) -> Option<Id> {
    (ast.kind(statement) == K::ExpressionStatement)
        .then(|| ast.first(statement))
        .flatten()
        .filter(|&call| ast.kind(call) == K::Call)
}
