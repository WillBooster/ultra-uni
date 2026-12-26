use super::{Access, Ast, F, Id, K, Project, Site, Type, infer::primitive};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn narrow(&self, site: Site, mut ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        let stable = self.files[site.file].scopes.as_ref().is_some_and(|scopes| {
            scopes
                .resolve(site.id)
                .is_some_and(|index| !scopes.symbols[index].written)
        });
        let guards = conditions(ast, site.id, stable);
        for (test, positive) in guards.into_iter().rev() {
            ty = match ast.kind(test) {
                K::ForIn => self.assigned_element(site, test).unwrap_or(ty),
                K::Default => self.switch_default(site, test, ty),
                _ => self.assume(site, ty, test, positive),
            };
        }
        ty
    }

    fn assume(&self, site: Site, mut ty: Type<'a>, test: Id, positive: bool) -> Type<'a> {
        let ast = self.ast(site);
        let mut terms = vec![(test, positive)];
        for _ in 0..32 {
            let Some((condition, truth)) = terms.pop() else {
                break;
            };
            let test = ast.peel(condition);
            if ast.kind(test) == K::Ident
                && let Some(alias) = self.guard_alias(site.at(test))
            {
                terms.push((alias, truth));
            }
            if ast.kind(test) == K::Case {
                ty = self.case_type(site, test, ty);
                continue;
            }
            match ast.operator(test) {
                "!" => terms.extend(ast.field(test, F::Argument).map(|id| (id, !truth))),
                "&&" if truth => terms.extend(ast.children(test).map(|id| (id, true))),
                "||" if !truth => terms.extend(ast.children(test).map(|id| (id, false))),
                "==" | "===" | "!=" | "!==" | "instanceof" | "in" => {
                    ty = self.refine(site, ty, test, truth);
                }
                _ if ast.kind(test) == K::Call => ty = self.call_guard(site, test, ty, truth),
                _ if ast.is(test, &[K::Assign, K::AugAssign]) => {
                    ty = self.after_write(site, test, ty)
                }
                _ if truth && accesses(ast, test, site.id) => ty = ty.without_null(),
                _ => {}
            }
        }
        ty
    }

    fn assigned_element(&self, site: Site, loop_id: Id) -> Option<Type<'a>> {
        let ast = self.ast(site);
        let left = ast.field(loop_id, F::Left)?;
        if ast.kind(site.id) != K::Ident || !same_value(ast, left, site.id) {
            return None;
        }
        let scopes = self.files[site.file].scopes.as_ref()?;
        let symbol = scopes.resolve(site.id)?;
        if scopes.resolve(left) != Some(symbol) {
            return None;
        }
        let body = ast.field(loop_id, F::Body)?;
        if scopes.symbols[symbol].refs.iter().any(|&index| {
            let reference = &scopes.refs[index];
            (body..site.id).contains(&reference.id)
                && matches!(reference.access, Access::Write | Access::ReadWrite)
        }) {
            return None;
        }
        match self.infer(site.at(ast.field(loop_id, F::Right)?)) {
            Array(item) => Some((*item).clone()),
            Tuple(items) => Some(Type::union(items.iter().cloned())),
            _ => None,
        }
    }

    fn case_type(&self, site: Site, case: Id, ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        let Some(switch) = ast.parent(case).and_then(|body| ast.parent(body)) else {
            return ty;
        };
        let Some(subject) = ast.field(switch, F::Value) else {
            return ty;
        };
        let subject = ast.peel(subject);
        if !accesses(ast, subject, site.id) {
            return ty;
        }
        let mut choices = Vec::new();
        let mut label = case;
        loop {
            let Some(literal) = ast.field(label, F::Value) else {
                return ty;
            };
            choices.push(self.equal_guard(site, ty.clone(), subject, literal, true, false));
            let Some(previous) = ast.previous(label) else {
                break;
            };
            if ast.kind(previous) != K::Case || ast.field(previous, F::Body).is_some() {
                break;
            }
            if choices.len() >= 128 {
                return ty;
            }
            label = previous;
        }
        Type::union(choices)
    }

    fn switch_default(&self, site: Site, default: Id, ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        let Some(body) = ast.parent(default) else {
            return ty;
        };
        let Some(subject) = ast.parent(body).and_then(|id| ast.field(id, F::Value)) else {
            return ty;
        };
        let subject = ast.peel(subject);
        if !accesses(ast, subject, site.id) {
            return ty;
        }
        let labels = excluded_labels(ast, body, default);
        if same_value(ast, subject, site.id) {
            return filter(ty, false, |part| string_matches(part, &labels));
        }
        if ast
            .field(subject, F::Object)
            .is_some_and(|object| same_value(ast, object, site.id))
            && let Some(key) = ast.property_name(subject)
        {
            return filter(ty, false, |part| {
                string_matches(&self.property(part, key)?, &labels)
            });
        }
        ty
    }

    pub(super) fn yielded(&self, site: Site, object: Site) -> bool {
        let ast = self.ast(site);
        conditions(ast, site.id, false)
            .iter()
            .any(|&(guard, truth)| {
                let check = ast.peel(guard);
                !truth
                    && ast.property_name(check) == Some("done")
                    && ast
                        .field(check, F::Object)
                        .is_some_and(|id| same_value(ast, id, object.id))
            })
    }

    fn guard_alias(&self, site: Site) -> Option<Id> {
        let decl = self.declaration(site)?;
        let ast = self.ast(decl);
        if decl.file != site.file
            || ast.kind(decl.id) != K::Declarator
            || ast.token(ast.parent(decl.id)?, "const").is_none()
        {
            return None;
        }
        let expr = ast.field(decl.id, F::Value)?;
        ast.is(expr, &[K::Binary, K::Unary, K::Call, K::Paren])
            .then_some(expr)
    }

    fn call_guard(&self, site: Site, test: Id, ty: Type<'a>, truth: bool) -> Type<'a> {
        let ast = self.ast(site);
        let Some(callee) = ast.callee(test) else {
            return ty;
        };
        let args = ast.args(test);
        let Some(index) = args.iter().position(|&arg| same_value(ast, arg, site.id)) else {
            return ty;
        };
        if ast.property_name(callee) == Some("isArray")
            && ast.field(callee, F::Object).is_some_and(|id| {
                ast.is_ident(id, "Array") && self.declaration(site.at(id)).is_none()
            })
        {
            return filter(ty, truth, |item| match item {
                Array(_) | Tuple(_) => Some(true),
                _ if item.unknown() => None,
                _ => Some(false),
            });
        }
        let Some(target) = self.predicate(site.at(callee), index) else {
            return ty;
        };
        if truth {
            return target;
        }
        filter(ty, false, |option| match (&target, option) {
            (Shape(a) | Applied(a, _), Shape(b) | Applied(b, _)) => Some(a == b),
            _ if option.unknown() => None,
            _ => Some(self.compatible(option, &target)),
        })
    }

    fn predicate(&self, callee: Site, index: usize) -> Option<Type<'a>> {
        let Function(function) = self.infer(callee) else {
            return None;
        };
        let ast = self.ast(function);
        let annotation = ast
            .children(function.id)
            .find(|&id| ast.kind(id) == K::PredicateAnnotation)?;
        let predicate = ast.first(annotation)?;
        if ast.kind(predicate) != K::TypePredicate {
            return None;
        }
        let parameter = *self.parameters(function).get(index)?;
        let name = ast.field(predicate, F::Name)?;
        let pattern = ast.field(parameter.id, F::Pattern)?;
        if ast.text(name) != ast.text(pattern) {
            return None;
        }
        Some(self.infer(function.at(ast.field(predicate, F::Type)?)))
    }

    fn after_write(&self, site: Site, test: Id, ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        let Some(right) = ast.field(test, F::Right) else {
            return ty;
        };
        let rhs = self.infer(site.at(right));
        if matches!(ast.operator(test), "??=" | "||=") {
            return Type::union([ty.without_null(), rhs]);
        }
        if ast.kind(test) == K::Assign && self.compatible(&rhs, &ty) {
            return rhs;
        }
        ty
    }

    fn refine(&self, site: Site, ty: Type<'a>, test: Id, truth: bool) -> Type<'a> {
        let ast = self.ast(site);
        let op = ast.operator(test);
        let (Some(left), Some(right)) = (ast.field(test, F::Left), ast.field(test, F::Right))
        else {
            return ty;
        };
        let equal = truth != matches!(op, "!=" | "!==");
        if op == "in"
            && same_value(ast, right, site.id)
            && let Some(key) = ast.plain_string(left)
        {
            return filter(ty, equal, |part| {
                self.property(part, key)
                    .map_or(Some(false), |value| (!value.unknown()).then_some(true))
            });
        }
        if op == "instanceof" && same_value(ast, left, site.id) {
            let target = self.infer(site.at(right)).instance_shape();
            if equal {
                return target;
            }
            return filter(ty, false, |part| match (part, &target) {
                (Shape(a) | Applied(a, _), Shape(b)) => Some(a == b),
                _ => None,
            });
        }
        let (subject, literal) = if ast.kind(left) == K::Str
            || ast.kind(left) == K::Null
            || ast.is_ident(left, "undefined")
        {
            (right, left)
        } else {
            (left, right)
        };
        self.equal_guard(site, ty, subject, literal, equal, op.len() == 2)
    }

    fn equal_guard(
        &self,
        site: Site,
        ty: Type<'a>,
        subject: Id,
        literal: Id,
        equal: bool,
        loose: bool,
    ) -> Type<'a> {
        let ast = self.ast(site);
        if ast.operator(subject) == "typeof"
            && let Some(value) = ast.field(subject, F::Argument)
            && let Some(kind) = ast.plain_string(literal)
        {
            if same_value(ast, value, site.id) {
                return typeof_guard(ty, kind, equal);
            }
            return if equal && kind != "undefined" && accesses(ast, value, site.id) {
                ty.without_null()
            } else {
                ty
            };
        }
        if ast.kind(literal) == K::Null || ast.is_ident(literal, "undefined") {
            return null_guard(ast, site.id, ty, (subject, literal), equal, loose);
        }
        self.discriminant(site, ty, subject, literal, equal)
    }

    fn discriminant(
        &self,
        site: Site,
        ty: Type<'a>,
        subject: Id,
        literal: Id,
        equal: bool,
    ) -> Type<'a> {
        let ast = self.ast(site);
        let Some(value) = ast.plain_string(literal) else {
            return ty;
        };
        if same_value(ast, subject, site.id) {
            return if equal {
                Literal("string", value)
            } else {
                filter(ty, false, |part| string_matches(part, &[value]))
            };
        }
        let ty = if equal && accesses(ast, subject, site.id) {
            ty.without_null()
        } else {
            ty
        };
        if ast
            .field(subject, F::Object)
            .is_some_and(|object| same_value(ast, object, site.id))
            && let Some(key) = ast.property_name(subject)
        {
            return filter(ty, equal, |part| {
                string_matches(&self.property(part, key)?, &[value])
            });
        }
        ty
    }
}

fn excluded_labels<'a>(ast: &Ast<'a>, body: Id, default: Id) -> Vec<&'a str> {
    let mut labels = Vec::new();
    let mut fallthrough_start = 0;
    for item in ast.children(body) {
        if item == default {
            labels.truncate(fallthrough_start);
            continue;
        }
        let Some(literal) = ast
            .field(item, F::Value)
            .and_then(|id| ast.plain_string(id))
        else {
            continue;
        };
        labels.push(literal);
        if labels.len() >= 128 {
            break;
        }
        let Some(mut last) = ast.children(item).last() else {
            continue;
        };
        if ast.kind(last) == K::Block {
            let Some(tail) = ast.children(last).last() else {
                continue;
            };
            last = tail;
        }
        if ast.is(last, &[K::Return, K::Throw, K::Break, K::Continue]) {
            fallthrough_start = labels.len()
        }
    }
    labels
}

fn string_matches(ty: &Type, values: &[&str]) -> Option<bool> {
    let choices = match ty {
        Union(items) => items.as_ref(),
        other => std::slice::from_ref(other),
    };
    let mut result = None;
    for choice in choices {
        let Literal("string", text) = choice else {
            return None;
        };
        let equal = values.contains(text);
        if result.is_some_and(|prev| prev != equal) {
            return None;
        }
        result = Some(equal);
    }
    result
}

fn null_guard<'a>(
    ast: &Ast,
    id: Id,
    ty: Type<'a>,
    (subject, literal): (Id, Id),
    equal: bool,
    loose: bool,
) -> Type<'a> {
    if same_value(ast, subject, id) {
        return filter(ty, equal, |part| {
            Some(match part {
                Atom("null") => loose || ast.kind(literal) == K::Null,
                Atom("undefined") => loose || ast.is_ident(literal, "undefined"),
                _ => false,
            })
        });
    }
    if !equal && accesses(ast, subject, id) {
        ty.without_null()
    } else {
        ty
    }
}

fn filter<'a>(ty: Type<'a>, positive: bool, check: impl Fn(&Type<'a>) -> Option<bool>) -> Type<'a> {
    if let Union(parts) = ty {
        return Type::union(
            parts
                .iter()
                .filter(|part| check(part).is_none_or(|value| value == positive))
                .cloned(),
        );
    }
    ty
}

fn typeof_guard<'a>(ty: Type<'a>, kind: &str, positive: bool) -> Type<'a> {
    let narrowed = primitive(kind);
    if positive && !matches!(narrowed, Opaque | Atom("object")) {
        return narrowed;
    }
    filter(ty, positive, |part| match part {
        Atom("null") | Shape(_) | Applied(_, _) | Array(_) | Tuple(_) | Promise(_) => {
            Some(kind == "object")
        }
        Function(_) => Some(kind == "function"),
        Atom(name) | Literal(name, _) if !part.unknown() => Some(*name == kind),
        _ => None,
    })
}

fn conditions(ast: &Ast, id: Id, stable: bool) -> Vec<(Id, bool)> {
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

fn accesses(ast: &Ast, mut expr: Id, value: Id) -> bool {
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

fn same_value(ast: &Ast, a: Id, b: Id) -> bool {
    ast.same(a, b)
        || ast.property_name(a).is_some()
            && ast.property_name(a) == ast.property_name(b)
            && ast
                .field(a, F::Object)
                .zip(ast.field(b, F::Object))
                .is_some_and(|(x, y)| ast.same(x, y))
}
pub(super) fn exits(ast: &Ast, statement: Id) -> bool {
    let Some(mut then) = ast.field(statement, F::Consequence) else {
        return false;
    };
    if ast.kind(then) == K::Block
        && let Some(last) = ast.children(then).last()
    {
        then = last;
    }
    ast.is(then, &[K::Return, K::Throw, K::Break, K::Continue])
}
