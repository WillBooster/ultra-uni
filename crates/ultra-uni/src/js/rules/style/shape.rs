use std::collections::HashMap;
use std::ops::ControlFlow::{self, Break, Continue};

use super::super::super::ast::{Ast, F, Id, K};
use super::super::literals::string_value;

/// How deep the comparison of two expressions goes, because each level can start two others.
const MAX_COMPARED_DEPTH: usize = 20;

/// How many links of a chain to look at, because each link can start a search of its own.
const MAX_CHAIN: usize = 1_000;

pub struct MethodCall<'a> {
    pub member: Id,
    pub object: Id,
    pub property: Id,
    pub name: &'a str,
}

pub fn method_call<'a>(ast: &Ast<'a>, call: Id) -> Option<MethodCall<'a>> {
    if !is_call(ast, call) {
        return None;
    }
    let member = ast.peel_types(ast.field(call, F::Function)?);
    Some(MethodCall {
        member,
        object: ast.field(member, F::Object)?,
        property: ast
            .field(member, F::Property)
            .or_else(|| ast.field(member, F::Index))?,
        name: ast.property_name(member)?,
    })
}

/// Whether `id` is a call, which neither `import()` nor a tagged template is.
pub fn is_call(ast: &Ast, id: Id) -> bool {
    ast.kind(id) == K::Call
        && ast
            .field(id, F::Arguments)
            .is_some_and(|args| ast.kind(args) == K::Args)
        && ast
            .field(id, F::Function)
            .is_some_and(|callee| ast.kind(callee) != K::Other || ast.text(callee) != "import")
}

pub fn exact_arguments<const N: usize>(ast: &Ast, call: Id) -> Option<[Id; N]> {
    let mut arguments = ast.arguments(call);
    let mut result = [0; N];
    for argument in &mut result {
        *argument = arguments.next()?;
    }
    arguments.next().is_none().then_some(result)
}

pub fn is_optional_link(ast: &Ast, id: Id) -> bool {
    ast.field(id, F::OptionalChain).is_some()
}

pub fn is_in_chain(ast: &Ast, id: Id) -> bool {
    let mut current = ast.peel_types(id);
    for _ in 0..MAX_CHAIN {
        match chain_link(ast, current) {
            Break(optional) => return optional,
            Continue(inner) => current = inner,
        }
    }
    false
}

fn chain_link(ast: &Ast, id: Id) -> ControlFlow<bool, Id> {
    if matches!(ast.kind(id), K::Member | K::Subscript | K::Call) && is_optional_link(ast, id) {
        return Break(true);
    }
    let inner = ast.field(id, F::Object).or_else(|| {
        (ast.kind(id) == K::Call)
            .then(|| ast.field(id, F::Function))
            .flatten()
    });
    inner.map_or(Break(false), |inner| Continue(ast.peel_types(inner)))
}

#[derive(Default)]
pub struct ExpressionDistances(HashMap<Id, Option<usize>>);

impl ExpressionDistances {
    pub fn in_optional_chain(&mut self, ast: &Ast, id: Id) -> bool {
        self.matches_within(ast.peel_types(id), MAX_CHAIN, |id| chain_link(ast, id))
    }

    pub fn matches_within(
        &mut self,
        mut id: Id,
        limit: usize,
        step: impl Fn(Id) -> ControlFlow<bool, Id>,
    ) -> bool {
        if let Some(distance) = self.0.get(&id) {
            return distance.is_some_and(|steps| steps < limit);
        }
        let mut path = Vec::new();
        let mut distance = loop {
            match step(id) {
                Break(matches) => break matches.then_some(0),
                Continue(next) => id = next,
            }
            path.push(id);
            // A cycle reaches a pending entry before the reverse walk can fill it.
            if let Some(cached) = self.0.insert(id, None) {
                break cached;
            }
        };
        for node in path.into_iter().rev() {
            self.0.insert(node, distance);
            distance = distance.map(|steps| steps + 1);
        }
        distance.is_some_and(|steps| steps < limit)
    }
}

#[derive(Default)]
pub struct ExpressionParents(HashMap<Id, Id>);

impl ExpressionParents {
    pub fn new(ast: &Ast) -> Self {
        let mut parents = HashMap::new();
        for id in 0..ast.nodes.len() {
            if ast.kind(id) == K::Paren
                && let Some(parent) = ast.parent(id)
            {
                let outer = parents.get(&parent).copied().unwrap_or(parent);
                parents.insert(id, outer);
            }
        }
        Self(parents)
    }

    pub fn outer_parent(&self, ast: &Ast, id: Id) -> Option<Id> {
        let parent = ast.parent(id)?;
        let outer = if ast.kind(parent) == K::Paren {
            *self.0.get(&parent)?
        } else {
            parent
        };
        if ast.kind(outer) == K::Args {
            ast.parent(outer)
        } else {
            Some(outer)
        }
    }
}

pub fn is_logical(ast: &Ast, id: Id) -> bool {
    ast.kind(id) == K::Binary && matches!(ast.operator(id), "&&" | "||" | "??")
}

pub fn is_number(ast: &Ast, id: Id, value: f64) -> bool {
    ast.kind(id) == K::Number && ast.signed_number(id) == Some(value)
}

pub fn is_async(ast: &Ast, function: Id) -> bool {
    ast.token(function, "async").is_some()
}

pub fn arrow_expression(ast: &Ast, function: Id) -> Option<Id> {
    ast.field(function, F::Body)
        .filter(|&body| ast.kind(function) == K::Arrow && ast.kind(body) != K::Block)
}

/// The parameters of a function without `this` and the rest parameter.
pub fn parameters(ast: &Ast, function: Id) -> impl Iterator<Item = Id> {
    let list = ast.field(function, F::Parameters);
    let listed = list.into_iter().flat_map(|list| ast.children(list));
    ast.field(function, F::Parameter)
        .into_iter()
        .chain(listed)
        .filter(|&parameter| {
            !ast.is(parameter_pattern(ast, parameter), &[K::This, K::Rest])
                && ast.kind(parameter) != K::Decorator
        })
}

pub fn parameter_pattern(ast: &Ast, parameter: Id) -> Id {
    match ast.kind(parameter) {
        K::RequiredParam | K::OptionalParam => ast.field(parameter, F::Pattern),
        K::AssignPattern => ast.field(parameter, F::Left),
        _ => None,
    }
    .unwrap_or(parameter)
}

pub fn parameter_default(ast: &Ast, parameter: Id) -> Option<Id> {
    match ast.kind(parameter) {
        K::RequiredParam | K::OptionalParam => ast.field(parameter, F::Value),
        K::AssignPattern => ast.field(parameter, F::Right),
        _ => None,
    }
}

pub fn same_expression(ast: &Ast, left: Id, right: Id) -> bool {
    same_within(ast, left, right, MAX_COMPARED_DEPTH)
}

// code-gauge-allow functionNcss -- one arm per kind of expression
fn same_within(ast: &Ast, left: Id, right: Id, depth: usize) -> bool {
    let Some(depth) = depth.checked_sub(1) else {
        return false;
    };
    let (left, right) = (ast.peel_types(left), ast.peel_types(right));
    let same_field = |field| match (ast.field(left, field), ast.field(right, field)) {
        (Some(left), Some(right)) => same_within(ast, left, right, depth),
        _ => false,
    };
    match (ast.kind(left), ast.kind(right)) {
        (K::Super, K::Super) | (K::This, K::This) | (K::Null, K::Null) => true,
        (K::Ident, K::Ident) | (K::Number, K::Number) | (K::Regex, K::Regex) => {
            ast.text(left) == ast.text(right)
        }
        (K::True, K::True) | (K::False, K::False) => true,
        (K::Str | K::Template, K::Str | K::Template) => match string_value(ast, left) {
            Some(value) => string_value(ast, right) == Some(value),
            None => ast.same(left, right),
        },
        (K::Binary, K::Binary) => {
            ast.operator(left) == ast.operator(right) && same_field(F::Left) && same_field(F::Right)
        }
        (K::Unary, K::Unary) => {
            ast.operator(left) == ast.operator(right) && same_field(F::Argument)
        }
        (K::Member | K::Subscript, K::Member | K::Subscript) => {
            let same_name = match (ast.property_name(left), ast.property_name(right)) {
                (Some(left), Some(right)) => left == right,
                (None, None) => same_field(F::Index),
                _ => false,
            };
            same_name && same_field(F::Object)
        }
        _ => false,
    }
}
