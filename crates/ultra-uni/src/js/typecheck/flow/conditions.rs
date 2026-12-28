use std::collections::HashMap;

use super::super::File;
use super::writes::{name_of, parts_of, writes_any_part, writes_before, writes_binding, writes_to};
use super::{Access, Ast, F, Id, K, Project, Site, Type};
use crate::js::scope::{Ref, Scopes, Symbol};

/// How many statements before a reference are searched.
const MAX_DISTANCE: usize = 16;

/// Stands for a condition that was not looked at. The root of a file is no condition.
pub(super) const UNKNOWN: Id = 0;

/// The condition that has the result `truth` after a statement, if none of `calls` returns.
pub(in super::super) struct Outcome {
    test: Id,
    truth: bool,
    calls: Vec<Id>,
    is_call: bool,
}

impl Outcome {
    pub(super) fn is_before(&self, other: &Self) -> bool {
        self.test < other.test
    }

    /// The call that is a statement of its own, unlike the condition of an `if`.
    pub(super) fn call(&self) -> Option<Id> {
        self.is_call.then_some(self.test)
    }
}

/// Tells whether an outcome is certain.
type IsCertain<'f> = &'f dyn Fn(&Outcome) -> bool;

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

/// Whether the node is in a list of statements, unlike a condition.
pub(super) fn is_statement(ast: &Ast, id: Id) -> bool {
    statement_list(ast.parent_kind(id)) && ast.field_of(id) != F::Value
}

fn statement_list(kind: K) -> bool {
    matches!(kind, K::Case | K::Default | K::Block | K::Program)
}

fn stable_guards(
    file: &File,
    parent: Id,
    current: Id,
    id: Id,
    is_certain: IsCertain,
    guards: &mut Vec<(Id, bool)>,
) {
    if let Some(outcomes) = file.outcomes.get(&parent) {
        let end = outcomes.partition_point(|outcome| outcome.test < current);
        guards.extend(
            (outcomes[..end].iter().rev())
                .filter(|outcome| is_certain(outcome))
                .take(32 - guards.len())
                .map(|outcome| guard(file, outcome.test, outcome.truth, id)),
        );
    }
}

fn controlling_test(file: &File, parent: Id, current: Id, id: Id) -> Option<(Id, bool)> {
    let ast = &file.ast;
    if ast.is(parent, &[K::Case, K::Default]) {
        if switch_writes(file, parent, id) {
            return Some((UNKNOWN, true));
        }
        return (ast.field_of(current) != F::Value).then_some((parent, true));
    }
    if ast.kind(parent) == K::ForIn && ast.field_of(current) == F::Body {
        if ast.token(parent, "of").is_some() {
            return Some((parent, true));
        }
        return header_writes(file, parent, id).then_some((UNKNOWN, true));
    }
    if let Some(condition) = ast.field(parent, F::Condition) {
        return match ast.field_of(current) {
            F::Consequence | F::Body => Some(guard(file, condition, true, id)),
            F::Alternative => Some(guard(file, condition, false, id)),
            // The body runs in between.
            F::Increment
                if !ast
                    .field(parent, F::Body)
                    .is_some_and(|body| writes_any_part(file, body, id))
                    && !writes_before(file, current, id) =>
            {
                Some(guard(file, condition, true, id))
            }
            _ => None,
        };
    }
    if ast.kind(parent) == K::Binary
        && ast.field_of(current) == F::Right
        && matches!(ast.operator(parent), "&&" | "||")
    {
        let left = ast.field(parent, F::Left)?;
        return Some(guard(file, left, ast.operator(parent) == "&&", id));
    }
    // An optional chain evaluates its arguments and indices only if it does not end early.
    let chain = match ast.kind(parent) {
        K::Args => ast.parent(parent)?,
        K::Subscript if ast.field_of(current) == F::Index => parent,
        _ => return None,
    };
    depends_on(ast, chain, id).then(|| guard(file, parent, true, id))
}

/// Whether the value or a test of the `switch` around the case writes to the reference.
fn switch_writes(file: &File, case: Id, id: Id) -> bool {
    let ast = &file.ast;
    let Some((body, switch)) = ast
        .parent(case)
        .and_then(|body| Some((body, ast.parent(body)?)))
    else {
        return false;
    };
    (ast.field(switch, F::Value)).is_some_and(|value| writes_any_part(file, value, id))
        || writes_any_part(file, body, id)
            && (ast
                .children(body)
                .filter_map(|case| ast.field(case, F::Value)))
            .any(|test| writes_any_part(file, test, id))
}

/// Whether the loop assigns each value to the reference or to a part of it.
pub(super) fn header_writes(file: &File, loop_id: Id, id: Id) -> bool {
    (file.ast.field(loop_id, F::Left)).is_some_and(|left| writes_any_part(file, left, id))
}

/// The test as a guard, unless it writes to what it guards.
fn guard(file: &File, test: Id, truth: bool, id: Id) -> (Id, bool) {
    if writes_any_part(file, test, id) {
        (UNKNOWN, true)
    } else {
        (test, truth)
    }
}

fn previous_guards(
    file: &File,
    current: Id,
    id: Id,
    is_certain: IsCertain,
    guards: &mut Vec<(Id, bool)>,
) -> bool {
    let ast = &file.ast;
    // Statements like `a += 1` keep the type before them, all in the same way.
    let mut has_compound = false;
    let mut previous = previous_statements(file, current, id);
    for statement in previous.by_ref().take(2 * MAX_DISTANCE) {
        if let Some(write) = direct_write(file, statement, id) {
            let is_compound = is_compound(ast, write);
            if !is_compound || !has_compound {
                guards.push((write, true));
            }
            if !is_compound {
                return true;
            }
            has_compound = true;
        } else if (parts_of(ast, id).skip(1))
            .any(|part| direct_write(file, statement, part).is_some())
        {
            // The member of another object has its declared type.
            return true;
        } else if tells_by_running(file, statement, id) {
            guards.push((statement, true));
        } else if let Some(outcome) =
            outcome_of(file, statement).filter(|outcome| is_certain(outcome))
        {
            guards.push((outcome.test, outcome.truth));
        }
    }
    if previous.any(|statement| writes_any_part(file, statement, id)) {
        guards.push((UNKNOWN, true));
        return true;
    }
    false
}

fn outcome_of<'f>(file: &'f File, statement: Id) -> Option<&'f Outcome> {
    let outcomes = file.outcomes.get(&file.ast.parent(statement)?)?;
    let index = outcomes.partition_point(|outcome| outcome.test < statement);
    (outcomes.get(index)).filter(|outcome| file.ast.contains(statement, outcome.test))
}

/// The statements before `current` in its list, the nearest first. Far back, only those that have
/// the variable `id` in more than an expression that reads it, or that assign to the member `id`.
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
            let list = ast.parent(current)?;
            let statement = |id| {
                std::iter::once(id)
                    .chain(ast.near_ancestors(id))
                    .find(|&owner| ast.parent(owner) == Some(list))
            };
            if ast.is(ast.peel(id), &[K::Member, K::Subscript]) {
                let writes = parts_of(ast, id)
                    .filter_map(|part| file.writes.get(name_of(ast, part)))
                    .flatten();
                return Some(
                    writes
                        .filter(|&&write| list < write && write < end)
                        .filter_map(|&write| statement(write))
                        .collect(),
                );
            }
            let scopes = file.scopes.as_ref()?;
            let symbol = &scopes.symbols[scopes.resolve(id)?];
            Some(
                (scopes.refs_of(symbol))
                    .filter(|usage| usage.id < end)
                    .filter_map(|usage: &Ref| {
                        let owner = statement(usage.id)?;
                        let is_read = usage.access == Access::Read
                            && ast.is(owner, &[K::ExpressionStatement, K::LexicalDecl]);
                        (!is_read).then_some(owner)
                    })
                    .collect(),
            )
        })
        .unwrap_or_default();
    far.sort_unstable_by(|a, b| b.cmp(a));
    far.dedup();
    near.chain(far)
}

/// Whether the statement decides what the reference is after it.
fn tells_by_running(file: &File, statement: Id, id: Id) -> bool {
    let ast = &file.ast;
    writes_any_part(file, statement, id)
        || exit_test(ast, statement)
            .is_some_and(|test| ast.subtree(test).any(|part| accesses(ast, part, id)))
}

/// Whether the node is an assignment like `a += 1`, but not `a ??= 1`.
fn is_compound(ast: &Ast, write: Id) -> bool {
    ast.kind(write) == K::AugAssign && !matches!(ast.operator(write), "??=" | "||=" | "&&=")
}

/// The condition that does not hold after the loop.
fn exit_test(ast: &Ast, statement: Id) -> Option<Id> {
    if !ast.is(statement, &[K::For, K::While, K::Do]) {
        return None;
    }
    let test = ast.field(statement, F::Condition)?;
    (!has_break(ast, statement)).then_some(test)
}

/// Whether a `break` can end the loop or `switch`.
fn has_break(ast: &Ast, statement: Id) -> bool {
    ast.subtree(statement).any(|id| {
        ast.kind(id) == K::Break
            && (ast.first(id).is_some()
                || (ast.ancestors(id))
                    .find(|&owner| ast.is_loop(owner) || ast.kind(owner) == K::Switch)
                    == Some(statement))
    })
}

fn direct_write(file: &File, statement: Id, id: Id) -> Option<Id> {
    let ast = &file.ast;
    if ast.is(statement, &[K::LexicalDecl, K::VarDecl]) {
        return last_unconditional(file, statement, id, |declarator| {
            chained_write(ast, ast.field(declarator, F::Value)?, id)
        });
    }
    if ast.kind(statement) != K::ExpressionStatement {
        return None;
    }
    let expression = ast.peel(ast.first(statement)?);
    if ast.kind(expression) != K::Call {
        return chained_write(ast, expression, id);
    }
    let callee = ast.callee(expression)?;
    if ast.field(expression, F::OptionalChain).is_some()
        || ast.token(expression, "?.").is_some()
        || ast.subtree(callee).any(|node| ast.text(node) == "?.")
    {
        return None;
    }
    last_unconditional(file, ast.field(expression, F::Arguments)?, id, |arg| {
        let arg = ast.peel(arg);
        writes_binding(ast, arg, id).then_some(arg)
    })
}

/// The assignment to the reference in an expression like `a = b = 1`.
fn chained_write(ast: &Ast, expression: Id, id: Id) -> Option<Id> {
    let mut next = ast.peel(expression);
    for _ in 0..16 {
        if writes_binding(ast, next, id) {
            return Some(next);
        }
        if ast.kind(next) != K::Assign {
            return None;
        }
        next = ast.peel(ast.field(next, F::Right)?)
    }
    None
}

fn last_unconditional(
    file: &File,
    body: Id,
    id: Id,
    unconditional: impl Fn(Id) -> Option<Id>,
) -> Option<Id> {
    let mut write = None;
    for item in file.ast.children(body) {
        if let Some(next) = unconditional(item) {
            write = Some(next);
        } else if write.is_some() && writes_to(file, item, id) {
            write = None;
        }
    }
    write
}

impl<'a> Project<'a> {
    pub(super) fn conditions(&self, read: Site, stable: bool) -> Vec<(Id, bool)> {
        let file = &self.files[read.file];
        let id = read.id;
        let ast = &file.ast;
        let is_certain = |outcome: &Outcome| self.is_certain(read, outcome);
        let mut guards = Vec::new();
        let mut current = id;
        for parent in ast.near_ancestors(id) {
            if ast.is_function(parent) && !stable && !keeps_type(file, id, parent) {
                break;
            }
            if guards.len() >= 32 {
                guards.push((UNKNOWN, true));
                break;
            }
            if statement_list(ast.kind(parent)) {
                if stable {
                    stable_guards(file, parent, current, id, &is_certain, &mut guards);
                } else if previous_guards(file, current, id, &is_certain, &mut guards) {
                    break;
                }
            }
            if let Some(guard) = controlling_test(file, parent, current, id) {
                guards.push(guard);
            }
            current = parent;
        }
        guards
    }

    /// Whether what follows the outcome runs only with its test decided.
    fn is_certain(&self, read: Site, outcome: &Outcome) -> bool {
        let ast = self.ast(read);
        let Outcome { calls, .. } = outcome;
        if let Some(call) = outcome.call() {
            return ast.subtree(call).any(|part| accesses(ast, part, read.id));
        }
        (calls.iter()).all(|&call| self.never_returns(read.at(call)))
    }

    /// Whether the call is one of a function that is declared to return `never`, or `process.exit()`
    /// without the declarations of Node.js.
    fn never_returns(&self, call: Site) -> bool {
        let ast = self.ast(call);
        let Some(callee) = ast.callee(call.id) else {
            return false;
        };
        let name = ast.property_name(callee).unwrap_or(ast.text(callee));
        let is_missing_exit = name == "exit"
            && ast.field(callee, F::Object).is_some_and(|object| {
                ast.is_ident(object, "process")
                    && (self.declaration(call.at(object)).is_none()
                        || self.is_from_missing_module(call.at(object)))
            });
        is_missing_exit
            || self.never_names.contains(name)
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
            return Some(Type::Opaque);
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
            K::ExpressionStatement | K::Switch
                if leaving_calls(ast, stmt, 0).is_some_and(|calls| {
                    (calls.iter()).all(|&call| self.never_returns(site.at(call)))
                }) =>
            {
                None
            }
            K::ExpressionStatement
                if let Some(call) = call_of(ast, stmt)
                    && self.assertions.contains(&site.at(call)) =>
            {
                Some(self.assume(site, ty, call, true))
            }
            _ if let Some(write) = direct_write(&self.files[site.file], stmt, site.id) => {
                Some(self.after_write(site, write, ty, declared))
            }
            _ => {
                let after = if writes_any_part(&self.files[site.file], stmt, site.id) {
                    Type::Opaque
                } else {
                    ty
                };
                Some(self.after_loop(site, stmt, after))
            }
        }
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
            let thrown = if writes_any_part(&self.files[site.file], body, site.id) {
                Type::Opaque
            } else {
                ty.clone()
            };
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
            Some(test) if !writes_to(&self.files[site.file], test, site.id) => {
                self.assume(site, ty, test, false)
            }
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
            let input = if writes_any_part(&self.files[site.file], test, site.id) {
                Type::Opaque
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

/// Whether the expression is an optional chain that ends early if the value is missing.
fn depends_on(ast: &Ast, mut expr: Id, value: Id) -> bool {
    for _ in 0..16 {
        let object = (ast.field(expr, F::Object)).or_else(|| ast.callee(expr));
        let Some(object) = object.map(|object| ast.peel(object)) else {
            return false;
        };
        if ast.field(expr, F::OptionalChain).is_some() && same_value(ast, object, value) {
            return true;
        }
        expr = object;
    }
    false
}

pub(super) fn same_value(ast: &Ast, a: Id, b: Id) -> bool {
    same_reference(ast, a, b, true)
}

pub(super) fn same_reference(ast: &Ast, mut a: Id, mut b: Id, ignore_casts: bool) -> bool {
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

/// What the statements in each list tell about the code after them.
pub(in super::super) fn outcomes(ast: &Ast) -> HashMap<Id, Vec<Outcome>> {
    let mut outcomes = HashMap::new();
    for (id, node) in ast.nodes.iter().enumerate() {
        if matches!(node.kind, K::If | K::ExpressionStatement)
            && let Some(list) = ast.parent(id)
            && statement_list(ast.kind(list))
            && let Some(outcome) = outcome(ast, id)
        {
            (outcomes.entry(list).or_insert_with(Vec::new)).push(outcome);
        }
    }
    outcomes
}

fn outcome(ast: &Ast, statement: Id) -> Option<Outcome> {
    if ast.kind(statement) != K::If {
        // Its function may be declared as `asserts value`.
        let test = call_of(ast, statement)?;
        return Some(Outcome {
            test,
            truth: true,
            calls: Vec::new(),
            is_call: true,
        });
    }
    let test = ast.field(statement, F::Condition)?;
    [(F::Consequence, false), (F::Alternative, true)]
        .into_iter()
        .find_map(|(field, truth)| {
            let calls = leaving_calls(ast, ast.field(statement, field)?, 0)?;
            Some(Outcome {
                test,
                truth,
                calls,
                is_call: false,
            })
        })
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
fn leaving_calls(ast: &Ast, statement: Id, depth: usize) -> Option<Vec<Id>> {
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

fn call_of(ast: &Ast, statement: Id) -> Option<Id> {
    (ast.kind(statement) == K::ExpressionStatement)
        .then(|| ast.first(statement))
        .flatten()
        .filter(|&call| ast.kind(call) == K::Call)
}
