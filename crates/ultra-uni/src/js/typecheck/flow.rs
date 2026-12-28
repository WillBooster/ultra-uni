mod conditions;
mod discriminants;
mod instances;
mod predicates;

use super::{Access, Ast, F, Id, K, Project, Site, Type, exports::Export, infer::primitive};
use Type::*;
use conditions::{accesses, conditions, same_value};
pub(super) use conditions::{exit_tests, exits};

enum Guard<'a> {
    Check(Id, bool),
    Alternative(Id, bool, Type<'a>),
    Join(Type<'a>),
}

impl<'a> Project<'a> {
    pub(super) fn narrow(&self, site: Site, ty: Type<'a>) -> Type<'a> {
        self.narrow_at(site, site, ty)
    }

    fn narrow_at(&self, read: Site, site: Site, mut ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        let declared = ty.clone();
        let guards = conditions(&self.files[read.file], read.id, self.stable_reference(read));
        for (test, positive) in guards.into_iter().rev() {
            ty = match ast.kind(test) {
                K::ForIn => self.assigned_element(site, test).unwrap_or(ty),
                K::Default => self.switch_default(site, test, ty),
                K::If | K::Try => self
                    .after_branch(site, test, ty, &declared, 0)
                    .unwrap_or(Atom("never")),
                _ => self.assume(site, ty, test, positive),
            };
        }
        ty
    }

    fn assume(&self, site: Site, mut ty: Type<'a>, test: Id, positive: bool) -> Type<'a> {
        let ast = self.ast(site);
        use Guard::*;
        let input = ty.clone();
        let mut terms = vec![Check(test, positive)];
        for _ in 0..32 {
            match terms.pop() {
                None => return ty,
                Some(Alternative(right, truth, original)) => {
                    terms.extend([Join(ty), Check(right, truth)]);
                    ty = original;
                }
                Some(Join(left)) => ty = Type::alternatives([left, ty]),
                Some(Check(condition, truth)) => {
                    let test = ast.peel(condition);
                    if ast.kind(test) == K::Ident
                        && let Some(alias) = self.guard_alias(site.at(test))
                    {
                        terms.push(Check(alias, truth));
                    }
                    if !expand_boolean(ast, test, truth, &ty, &mut terms) {
                        ty = self.refine_term(site, ty, test, truth);
                    }
                }
            }
        }
        input
    }

    fn refine_term(&self, site: Site, ty: Type<'a>, test: Id, truth: bool) -> Type<'a> {
        let ast = self.ast(site);
        match ast.operator(test) {
            "==" | "===" | "!=" | "!==" | "instanceof" | "in" => self.refine(site, ty, test, truth),
            _ if ast.kind(test) == K::Case => self.case_type(site, test, ty),
            _ if ast.kind(test) == K::Call => self.call_guard(site, test, ty, truth),
            _ if conditions::writes_binding(ast, test, site.id) => {
                self.after_write(site, test, ty.clone(), &ty)
            }
            _ if same_value(ast, test, site.id) => ty.when(truth),
            _ if let Some(key) = self.guard_key(site, test) => {
                let value = if truth { ty.without_null() } else { ty };
                if !truth && !self.options.strict {
                    return value;
                }
                filter(value, truth, |part| self.property(part, key)?.truth())
            }
            _ if truth && accesses(ast, test, site.id) => ty.without_null(),
            _ => ty,
        }
    }

    pub(super) fn assigned_element(&self, site: Site, loop_id: Id) -> Option<Type<'a>> {
        let ast = self.ast(site);
        let left = ast.field(loop_id, F::Left)?;
        if ast.kind(site.id) != K::Ident || !same_value(ast, left, site.id) {
            return None;
        }
        let scopes = self.files[site.file].scopes.as_ref()?;
        let symbol = scopes.resolve(site.id)?;
        if scopes.resolve(left) != Some(symbol)
            && !scopes.symbols[symbol]
                .decls
                .iter()
                .any(|decl| decl.name == left)
        {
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
        self.element_type(&self.infer(site.at(ast.field(loop_id, F::Right)?)))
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
        if !accesses(ast, subject, site.id) && self.guard_key(site, subject).is_none() {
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
        Type::alternatives(choices)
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
        if !accesses(ast, subject, site.id) && self.guard_key(site, subject).is_none() {
            return ty;
        }
        let labels = excluded_labels(ast, body, default);
        if same_value(ast, subject, site.id) {
            return filter(ty, false, |part| literal_matches(part, &labels));
        }
        if let Some(key) = self.guard_key(site, subject) {
            return self.narrow_by_key(ty, key, &labels, false);
        }
        ty
    }

    pub(super) fn yielded(&self, site: Site, object: Site) -> bool {
        let ast = self.ast(site);
        conditions(&self.files[site.file], site.id, false)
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
        let ty = if truth && accesses(ast, callee, site.id) && optional_call(ast, test, callee) {
            ty.without_null()
        } else {
            ty
        };
        let Some(index) = ast
            .args(test)
            .iter()
            .position(|&arg| same_value(ast, arg, site.id))
        else {
            return ty;
        };
        if self.is_array_test(site.at(callee)) {
            return array_guard(ty, truth);
        }
        self.predicate_guard(site.at(callee), index, ty, truth)
    }

    /// Whether the callee is `Array.isArray` or a name for it.
    fn is_array_test(&self, mut callee: Site) -> bool {
        for _ in 0..16 {
            let ast = self.ast(callee);
            if ast.property_name(callee.id) == Some("isArray") {
                return self.field(callee, F::Object).is_some_and(|object| {
                    ast.is_ident(ast.peel(object.id), "Array") && self.declaration(object).is_none()
                });
            }
            let next = match ast.kind(callee.id) {
                K::Ident => self.declaration(callee),
                K::ImportSpecifier | K::ImportClause => (self.imported(callee))
                    .and_then(|(module, name)| self.exported(module, name)?.declaration()),
                K::ExportSpecifier => self.forwarded(callee).and_then(Export::declaration),
                // `const isArray: typeof Array.isArray`
                K::Declarator if let Some(annotation) = self.field(callee, F::Type) => (self
                    .first(annotation))
                .filter(|query| ast.kind(query.id) == K::TypeQuery)
                .and_then(|query| self.first(query)),
                K::Declarator
                    if ast
                        .parent(callee.id)
                        .is_some_and(|id| ast.token(id, "const").is_some()) =>
                {
                    self.field(callee, F::Value)
                }
                _ => None,
            };
            let Some(next) = next else {
                return false;
            };
            callee = next;
        }
        false
    }

    fn after_write(&self, site: Site, test: Id, ty: Type<'a>, declared: &Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        let Some(right) = ast.field(test, F::Right) else {
            return ty;
        };
        let rhs = self.infer(site.at(right));
        let op = ast.operator(test);
        if matches!(op, "??=" | "||=" | "&&=") {
            return self.logical_result(op, ty, rhs, declared);
        }
        if ast.kind(test) == K::Assign && self.compatible(&rhs, declared) {
            let target = declared.clone().without_null();
            if ast.kind(ast.peel(right)) == K::Object {
                if matches!(
                    target,
                    Shape(_) | Applied(_, _) | Intersection(_) | Dictionary(_)
                ) {
                    return target;
                }
                if let Union(parts) = &target {
                    let mut matching = parts.iter().filter(|part| self.normalizes_to(&rhs, part));
                    if let Some(first) = matching.next()
                        && matching.next().is_none()
                    {
                        return first.clone();
                    }
                }
            }
            return rhs;
        }
        declared.clone()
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
            return self.in_guard(ty, key, equal);
        }
        if op == "instanceof" {
            return self.instance_guard(site, ty, (ast.peel(left), ast.peel(right)), equal);
        }
        let (left, right) = (ast.peel(left), ast.peel(right));
        let (subject, literal) = if is_value_literal(ast, left)
            || same_value(ast, right, site.id)
            || ast.kind(left) == K::Null
            || ast.is_ident(left, "undefined")
        {
            (right, left)
        } else {
            (left, right)
        };
        self.equal_guard(site, ty, subject, literal, equal, op.len() == 2)
    }

    fn in_guard(&self, ty: Type<'a>, key: &'a str, truth: bool) -> Type<'a> {
        let declared = |part: &Type<'a>| {
            self.property(part, key)
                .map_or(Some(false), |value| (!value.unknown()).then_some(true))
        };
        if truth
            && ty
                .choices()
                .iter()
                .all(|part| declared(part) == Some(false))
        {
            let mut parts = match ty {
                Intersection(parts) if parts.len() >= 128 => return Opaque,
                Intersection(parts) => parts.to_vec(),
                other => vec![other],
            };
            parts.push(UnknownProperty(key));
            return Intersection(parts.into());
        }
        filter(ty, truth, declared)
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
        let ty = if equal && self.compared_to_value(site, subject, literal, loose) {
            ty.without_null()
        } else {
            ty
        };
        if loose {
            return ty;
        }
        self.discriminant(site, ty, subject, literal, equal)
    }

    fn compared_to_value(&self, site: Site, left: Id, right: Id, loose: bool) -> bool {
        let ast = self.ast(site);
        [(left, right), (right, left)]
            .into_iter()
            .any(|(tested, other)| {
                accesses(ast, tested, site.id)
                    && (is_value_literal(ast, other)
                        || !loose && {
                            let other = self.infer(site.at(other));
                            matches!(other, Opaque) || definitely_present(&other)
                        })
            })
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
        let Some((kind, value)) = self.singleton(site.at(literal)) else {
            return ty;
        };
        if same_value(ast, subject, site.id) {
            return if equal {
                Literal(kind, value)
            } else {
                filter(ty, false, |part| literal_matches(part, &[(kind, value)]))
            };
        }
        if let Some(key) = self.guard_key(site, subject) {
            return self.narrow_by_key(ty, key, &[(kind, value)], equal);
        }
        ty
    }

    /// The alternatives of `ty` whose property `key` is one of `values`, or is none of them.
    fn narrow_by_key(
        &self,
        ty: Type<'a>,
        key: &str,
        values: &[(&'static str, &'a str)],
        equal: bool,
    ) -> Type<'a> {
        let mut is_uncertain = false;
        let narrowed = Type::union(ty.choices().iter().filter_map(|part| {
            let property = self.property(part, key);
            is_uncertain |= property.as_ref().is_some_and(Type::unknown);
            match property.and_then(|ty| literal_matches(&ty, values)) {
                Some(matches) => (matches == equal).then(|| part.clone()),
                None => Some(self.narrow_union_parts(part, key, values, equal)),
            }
        }));
        // Members of an alternative that may not be left would be reported as missing.
        if is_uncertain && matches!(ty, Type::Union(_)) {
            Opaque
        } else {
            narrowed
        }
    }

    /// Narrows `B | C` in `A & (B | C)`.
    fn narrow_union_parts(
        &self,
        ty: &Type<'a>,
        key: &str,
        values: &[(&'static str, &'a str)],
        equal: bool,
    ) -> Type<'a> {
        let Intersection(parts) = ty else {
            return ty.clone();
        };
        Intersection(
            (parts.iter())
                .map(|part| match part {
                    Type::Union(_) if self.property(part, key).is_some() => {
                        self.narrow_by_key(part.clone(), key, values, equal)
                    }
                    Intersection(_) => self.narrow_union_parts(part, key, values, equal),
                    _ => part.clone(),
                })
                .collect(),
        )
    }

    fn singleton(&self, site: Site) -> Option<(&'static str, &'a str)> {
        let ast = self.ast(site);
        if ast.kind(site.id) != K::Ident {
            return guard_literal(ast, site.id);
        }
        let decl = self.declaration(site)?;
        let ast = self.ast(decl);
        if ast.kind(decl.id) != K::Declarator || ast.token(ast.parent(decl.id)?, "const").is_none()
        {
            return None;
        }
        let Literal(kind, value) = self.infer(decl) else {
            return None;
        };
        Some((kind, value))
    }
}

fn optional_call(ast: &Ast, test: Id, callee: Id) -> bool {
    ast.field(test, F::OptionalChain).is_some()
        || std::iter::successors(Some(callee), |&id| ast.field(id, F::Object))
            .take(16)
            .any(|id| ast.field(id, F::OptionalChain).is_some())
}

pub(super) fn definitely_present(ty: &Type) -> bool {
    match ty {
        Type::Union(items) => items.iter().all(definitely_present),
        Type::Literal(..) | Type::Atom("number" | "bigint" | "string" | "boolean") => true,
        other => other.truth() == Some(true),
    }
}

fn is_value_literal(ast: &Ast, id: Id) -> bool {
    ast.is(id, &[K::Str, K::Number, K::True, K::False, K::Template])
}

fn guard_literal<'a>(ast: &Ast<'a>, id: Id) -> Option<(&'static str, &'a str)> {
    match ast.kind(id) {
        K::True | K::False => Some(("boolean", ast.text(id))),
        K::Number if !ast.text(id).ends_with('n') => Some(("number", ast.text(id))),
        _ => ast.plain_string(id).map(|value| ("string", value)),
    }
}

fn excluded_labels<'a>(ast: &Ast<'a>, body: Id, default: Id) -> Vec<(&'static str, &'a str)> {
    let mut labels = Vec::new();
    let mut fallthrough_start = 0;
    for item in ast.children(body) {
        if item == default {
            labels.truncate(fallthrough_start);
            continue;
        }
        let Some(literal) = ast
            .field(item, F::Value)
            .and_then(|id| guard_literal(ast, id))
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

fn literal_matches(ty: &Type, values: &[(&str, &str)]) -> Option<bool> {
    let mut result = None;
    for choice in ty.choices() {
        let Literal(kind, text) = choice else {
            return None;
        };
        let equal = values
            .iter()
            .any(|(other, value)| kind == other && super::types::same_literal(kind, text, value));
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
                Atom("undefined" | "void") => loose || ast.is_ident(literal, "undefined"),
                _ => false,
            })
        });
    }
    if !equal && (loose || ast.is_ident(literal, "undefined")) && accesses(ast, subject, id) {
        ty.without_null()
    } else {
        ty
    }
}

fn filter<'a>(ty: Type<'a>, positive: bool, check: impl Fn(&Type<'a>) -> Option<bool>) -> Type<'a> {
    Type::union(
        ty.choices()
            .iter()
            .filter(|part| check(part).is_none_or(|value| value == positive))
            .cloned(),
    )
}

fn array_guard(ty: Type, truth: bool) -> Type {
    if truth && matches!(ty, Atom("unknown")) {
        return Array(std::rc::Rc::new(Atom("any")));
    }
    filter(ty, truth, |item| match item {
        Array(_) | Tuple(_) => Some(true),
        _ if item.unknown() => None,
        _ => Some(false),
    })
}

fn typeof_guard<'a>(ty: Type<'a>, kind: &str, positive: bool) -> Type<'a> {
    let narrowed = primitive(kind);
    if positive && !matches!(narrowed, Opaque | Atom("object")) {
        return narrowed;
    }
    filter(ty, positive, |part| match part {
        Atom("null")
        | Shape(_)
        | Applied(_, _)
        | Array(_)
        | Tuple(_)
        | Promise(_)
        | PromiseLike(_) => Some(kind == "object"),
        Function(_) => Some(kind == "function"),
        Atom(name) | Literal(name, _) if !part.unknown() => Some(*name == kind),
        _ => None,
    })
}

fn expand_boolean<'a>(
    ast: &Ast,
    test: Id,
    truth: bool,
    ty: &Type<'a>,
    terms: &mut Vec<Guard<'a>>,
) -> bool {
    use Guard::*;
    let operator = ast.operator(test);
    if operator == "!"
        && let Some(id) = ast.field(test, F::Argument)
    {
        terms.push(Check(id, !truth));
        return true;
    }
    if !matches!(operator, "&&" | "||") {
        return false;
    }
    let (Some(left), Some(right)) = (ast.field(test, F::Left), ast.field(test, F::Right)) else {
        return false;
    };
    if truth == (operator == "&&") {
        terms.push(Check(right, truth));
    } else {
        terms.push(Alternative(right, truth, ty.clone()));
    }
    terms.push(Check(left, truth));
    true
}
