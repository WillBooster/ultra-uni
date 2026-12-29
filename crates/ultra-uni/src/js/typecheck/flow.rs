mod alternatives;
mod conditions;
mod discriminants;
mod instances;
mod predicates;
mod writes;

use super::{Access, Ast, F, Id, K, Meaning, Project, Site, Type, infer::primitive};
use Type::*;
use alternatives::has_alternatives;
pub(super) use conditions::{Outcome, exits, never_names, outcomes};
use conditions::{accesses, same_value};
pub(super) use writes::{last_writes, writes};

const NULL: (&str, &str) = ("null", "");
const UNDEFINED: (&str, &str) = ("undefined", "");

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
        let guards = self.conditions(read, self.stable_reference(read));
        for (test, positive) in guards.into_iter().rev() {
            ty = match ast.kind(test) {
                _ if test == conditions::UNKNOWN => Opaque,
                K::ForIn if ast.contains(test, site.id) => {
                    self.assigned_element(site, test).unwrap_or_else(|| {
                        if writes::header_writes(&self.files[site.file], test, site.id) {
                            Opaque
                        } else {
                            ty
                        }
                    })
                }
                K::Default => self.switch_default(site, test, ty),
                _ if conditions::is_statement(ast, test) => self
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
            _ if ast.kind(test) == K::Args => ty.without_null(),
            _ if writes::writes_binding(ast, test, site.id) => {
                self.after_write(site, test, ty.clone(), &ty)
            }
            _ if same_value(ast, test, site.id) => ty.when(truth),
            _ if let Some(key) = self.guard_key(site, test) => self.property_guard(ty, key, truth),
            _ if truth && accesses(ast, test, site.id) => ty.without_null(),
            _ => ty,
        }
    }

    /// `ty` after a test of the property `key` on its own.
    fn property_guard(&self, ty: Type<'a>, key: &str, truth: bool) -> Type<'a> {
        let value = if truth { ty.without_null() } else { ty };
        if !truth && !self.options.strict {
            return value;
        }
        self.narrow_by(value, key, truth, &|property| property.truth())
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
        let value = match ast.operator(subject) {
            "typeof" => ast.field(subject, F::Argument).unwrap_or(subject),
            _ => subject,
        };
        if !accesses(ast, value, site.id) && self.guard_key(site, value).is_none() {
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
        let labels = excluded_labels(ast, body, default, |id| self.singleton(site.at(id)));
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
        self.conditions(site, false).iter().any(|&(guard, truth)| {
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

    fn refine(&self, site: Site, ty: Type<'a>, test: Id, truth: bool) -> Type<'a> {
        let ast = self.ast(site);
        let op = ast.operator(test);
        let (Some(left), Some(right)) = (ast.field(test, F::Left), ast.field(test, F::Right))
        else {
            return ty;
        };
        let equal = truth != matches!(op, "!=" | "!==");
        if op == "in" && same_value(ast, right, site.id) {
            return match self.singleton(site.at(ast.peel(left))) {
                Some(("string", key)) => self.in_guard(ty, key, equal),
                // Which alternatives have the key is not looked up.
                _ if has_alternatives(&ty) => Opaque,
                _ => ty,
            };
        }
        if op == "instanceof" {
            return self.instance_guard(site, ty, (ast.peel(left), ast.peel(right)), equal);
        }
        let (left, right) = (ast.peel(left), ast.peel(right));
        let (subject, literal) = if is_value_literal(ast, left)
            || same_value(ast, right, site.id)
            || absent_label(ast, left).is_some()
        {
            (right, left)
        } else {
            (left, right)
        };
        self.equal_guard(site, ty, subject, literal, equal, op.len() == 2)
    }

    fn typeof_guard(&self, ty: Type<'a>, kind: &str, positive: bool) -> Type<'a> {
        let narrowed = primitive(kind);
        if !positive || matches!(narrowed, Opaque | Atom("object")) {
            return filter(ty, positive, |part| has_typeof(part, kind));
        }
        // The members of an enum are strings or numbers.
        let is_enum =
            |part: &Type| matches!(part, Shape(site) if self.ast(*site).kind(site.id) == K::Enum);
        let test = |part: &Type| (!is_enum(part)).then(|| has_typeof(part, kind)).flatten();
        let parts = ty.choices();
        if !parts.iter().any(|part| test(part) == Some(true)) {
            return narrowed;
        }
        Type::union(parts.iter().filter_map(|part| match test(part) {
            Some(true) => Some(part.clone()),
            Some(false) => None,
            None => Some(Opaque),
        }))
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
                return self.typeof_guard(ty, kind, equal);
            }
            return if equal && kind != "undefined" && accesses(ast, value, site.id) {
                ty.without_null()
            } else {
                ty
            };
        }
        if let Some(label) = absent_label(ast, literal) {
            let labels = if loose {
                &[NULL, UNDEFINED][..]
            } else {
                std::slice::from_ref(&label)
            };
            return self.null_guard(site, ty, subject, labels, equal);
        }
        let ty = if equal && self.compared_to_value(site, subject, literal, loose) {
            ty.without_null()
        } else {
            ty
        };
        self.discriminant(site, ty, subject, literal, equal)
    }

    fn null_guard(
        &self,
        site: Site,
        ty: Type<'a>,
        subject: Id,
        labels: &[(&'static str, &'static str)],
        equal: bool,
    ) -> Type<'a> {
        let ast = self.ast(site);
        if same_value(ast, subject, site.id) {
            if ty
                .choices()
                .iter()
                .any(|part| matches!(part, Atom("unknown")))
            {
                return Opaque;
            }
            return filter(ty, equal, |part| {
                Some(literal_matches(part, labels).unwrap_or(false))
            });
        }
        let ty = if !equal && labels.contains(&UNDEFINED) && accesses(ast, subject, site.id) {
            ty.without_null()
        } else {
            ty
        };
        if self.options.strict
            && has_alternatives(&ty)
            && let Some(key) = self.guard_key(site, subject)
            && self.has_absent_discriminant(&ty, key, labels)
        {
            return self.narrow_by_key(ty, key, labels, equal);
        }
        ty
    }

    fn has_absent_discriminant(&self, ty: &Type<'a>, key: &str, labels: &[(&str, &str)]) -> bool {
        let mut matches = false;
        let mut differs = false;
        for part in ty.choices() {
            let Some(property) = self.property(part, key) else {
                continue;
            };
            let choices = property.choices();
            if choices
                .iter()
                .all(|ty| ty.absent() || matches!(ty, Literal(..)))
                && choices
                    .iter()
                    .any(|ty| literal_matches(ty, labels) == Some(true))
            {
                matches = true;
            } else {
                differs = true;
            }
        }
        matches && differs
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
                            matches!(other, Opaque | Atom("any")) || definitely_present(&other)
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
            let is_undecided = self.is_unresolved_constant(site.at(literal))
                && self.guard_key(site, subject).is_some()
                && has_alternatives(&ty);
            return if is_undecided { Opaque } else { ty };
        };
        if same_value(ast, subject, site.id) {
            return if equal {
                Literal(kind, value)
            } else {
                let ty = if kind == "boolean" {
                    split_boolean(&ty)
                } else {
                    ty
                };
                filter(ty, false, |part| literal_matches(part, &[(kind, value)]))
            };
        }
        if let Some(key) = self.guard_key(site, subject) {
            return self.narrow_by_key(ty, key, &[(kind, value)], equal);
        }
        ty
    }

    /// Whether the value is a member of an enum, a constant with one, or cannot be resolved.
    fn is_unresolved_constant(&self, mut site: Site) -> bool {
        for _ in 0..16 {
            if let Some(object) = self.field(site, F::Object) {
                return self.is_enum(object)
                    || self.declaration(object).is_none() && self.infer(object).unknown();
            }
            let Some(declaration) = self.declaration(site) else {
                return false;
            };
            let Some(origin) = self.origin(declaration, Meaning::Value) else {
                return true;
            };
            let ast = self.ast(origin);
            let is_const = ast.kind(origin.id) == K::Declarator
                && (ast.parent(origin.id)).is_some_and(|id| ast.token(id, "const").is_some());
            let Some(value) = self.field(origin, F::Value).filter(|_| is_const) else {
                return false;
            };
            site = value.at(ast.peel(value.id));
        }
        false
    }

    fn singleton(&self, site: Site) -> Option<(&'static str, &'a str)> {
        let ast = self.ast(site);
        if self.options.strict
            && let Some(label) = absent_label(ast, site.id)
        {
            return Some(label);
        }
        if !ast.is(site.id, &[K::Ident, K::Member, K::Subscript]) {
            return guard_literal(ast, site.id);
        }
        match self.infer(site) {
            Literal(kind, value) => Some((kind, value)),
            _ => None,
        }
    }
}

pub(super) fn definitely_present(ty: &Type) -> bool {
    match ty {
        Type::Union(items) => items.iter().all(definitely_present),
        Type::Literal(..) | Type::Atom("number" | "bigint" | "string" | "boolean") => true,
        other => other.truth() == Some(true),
    }
}

fn absent_label(ast: &Ast, id: Id) -> Option<(&'static str, &'static str)> {
    if ast.kind(id) == K::Null {
        Some(NULL)
    } else {
        is_undefined(ast, id).then_some(UNDEFINED)
    }
}

fn is_undefined(ast: &Ast, id: Id) -> bool {
    let is_literal = |value| is_value_literal(ast, ast.peel(value));
    ast.is_ident(id, "undefined")
        || ast.operator(id) == "void" && ast.field(id, F::Argument).is_some_and(is_literal)
}

/// `boolean` as the two values that it stands for.
fn split_boolean<'a>(ty: &Type<'a>) -> Type<'a> {
    Type::union(ty.choices().iter().flat_map(|part| match part {
        Atom("boolean") => vec![Literal("boolean", "true"), Literal("boolean", "false")],
        _ => vec![part.clone()],
    }))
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

fn excluded_labels<'a>(
    ast: &Ast,
    body: Id,
    default: Id,
    value: impl Fn(Id) -> Option<(&'static str, &'a str)>,
) -> Vec<(&'static str, &'a str)> {
    let mut labels = Vec::new();
    let mut fallthrough_start = 0;
    for item in ast.children(body) {
        if item == default {
            labels.truncate(fallthrough_start);
            continue;
        }
        let Some(literal) = ast.field(item, F::Value).and_then(|id| value(ast.peel(id))) else {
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
        let equal = match choice {
            Literal(kind, text) => (values.iter()).any(|(other, value)| {
                kind == other && super::types::same_literal(kind, text, value)
            }),
            Atom("null") => values.contains(&NULL),
            Atom("undefined" | "void") => values.contains(&UNDEFINED),
            _ if definitely_present(choice)
                && values
                    .iter()
                    .all(|label| matches!(*label, NULL | UNDEFINED)) =>
            {
                false
            }
            _ => return None,
        };
        if result.is_some_and(|prev| prev != equal) {
            return None;
        }
        result = Some(equal);
    }
    result
}

fn filter<'a>(ty: Type<'a>, positive: bool, check: impl Fn(&Type<'a>) -> Option<bool>) -> Type<'a> {
    Type::union(
        ty.choices()
            .iter()
            .filter(|part| check(part).is_none_or(|value| value == positive))
            .cloned(),
    )
}

fn has_typeof(part: &Type, kind: &str) -> Option<bool> {
    match part {
        Atom("null")
        | Shape(_)
        | Applied(_, _)
        | Array(_)
        | Tuple(_)
        | Promise(_)
        | PromiseLike(_) => Some(kind == "object"),
        Function(_) => Some(kind == "function"),
        Atom(name) | Literal(name, _) if !part.unknown() => Some(*name == kind),
        Intersection(parts) => parts.iter().find_map(|part| has_typeof(part, kind)),
        _ => None,
    }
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
