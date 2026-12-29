use super::{F, Id, K, Meaning, Project, Site, Type, flow::definitely_present};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn conditional_expression(&self, site: Site) -> Type<'a> {
        let branch = |field| {
            self.field(site, field)
                .map_or(Opaque, |item| self.infer(item))
        };
        let yes = branch(F::Consequence);
        let no = branch(F::Alternative);
        if self.normalizes_to(&yes, &no) {
            no
        } else if self.normalizes_to(&no, &yes) {
            yes
        } else {
            Type::alternatives([yes, no])
        }
    }

    pub(super) fn logical_result(
        &self,
        op: &str,
        left: Type<'a>,
        right: Type<'a>,
        declared: &Type<'a>,
    ) -> Type<'a> {
        if self.options.strict_null_checks() && op == "||" && left.truth() == Some(true) {
            return left;
        }
        if self.options.strict_null_checks() && op == "??" && definitely_present(&left) {
            return left;
        }
        let kept = match op {
            "&&" | "&&=" => left.when(false),
            "||" | "||=" => left.when(true),
            _ => left.without_null(),
        };
        // Without null checks, `length && list[0]` is not taken to be `0`.
        if !self.options.strict_null_checks() && matches!(op, "&&" | "&&=") {
            return right;
        }
        let target = declared.clone().without_null();
        let has_default = match &target {
            Shape(_) | Applied(_, _) | Intersection(_) | Dictionary(_) => {
                self.normalizes_to(&right, &target)
            }
            // `(options || {}).key` with a constrained `options` has the properties of the constraint.
            Parameter(parameter) => {
                self.is_empty_literal(&right) && self.constraint(*parameter).is_some()
            }
            _ => false,
        };
        if has_default && !matches!(op, "&&" | "&&=") {
            return target;
        }
        Type::alternatives([kept, right])
    }

    pub(super) fn normalizes_to(&self, actual: &Type<'a>, target: &Type<'a>) -> bool {
        let Shape(literal) = actual else { return false };
        self.is_object_literal(actual) && self.accepts_literal(*literal, target, &mut 256)
    }

    fn is_empty_literal(&self, ty: &Type<'a>) -> bool {
        matches!(ty, Shape(literal) if self.ast(*literal).first(literal.id).is_none())
            && self.is_object_literal(ty)
    }

    fn accepts_literal(&self, literal: Site, target: &Type<'a>, budget: &mut usize) -> bool {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let ast = self.ast(literal);
        match target {
            Union(options) => options
                .iter()
                .any(|option| self.accepts_literal(literal, option, budget)),
            Intersection(parts) => {
                ast.first(literal.id).is_none()
                    && parts
                        .iter()
                        .all(|part| self.accepts_literal(literal, part, budget))
            }
            Dictionary(_) => ast.first(literal.id).is_none(),
            Shape(owner) | Applied(owner, _) => self.matches_literal(literal, target, *owner),
            _ => false,
        }
    }

    fn matches_literal(&self, literal: Site, target: &Type<'a>, owner: Site) -> bool {
        let ast = self.ast(literal);
        let mut keys = std::collections::HashSet::new();
        for field in ast.children(literal.id) {
            let Some(key) = self.member_name(literal.at(field)) else {
                return false;
            };
            keys.insert(key);
        }

        if !self.ast(owner).is(owner.id, &[K::Interface, K::ObjectType]) {
            return false;
        }
        let Some(members) = self.structural_members(owner) else {
            return false;
        };
        for &(key, optional) in members.iter() {
            if let Some(value) = self.property(&Shape(literal), key) {
                if !self
                    .property(target, key)
                    .is_some_and(|expected| self.compatible(&value, &expected))
                {
                    return false;
                }
                keys.remove(key);
            } else if !optional {
                return false;
            }
        }
        keys.is_empty()
    }

    pub(super) fn array_literal(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let items = ast.children(site.id).map(|item| site.at(item));
        let is_empty = ast.first(site.id).is_none();
        if ast.kind(site.id) == K::Array && !(is_empty && self.options.strict_null_checks()) {
            match self.widens_literals(site) {
                Some(true) if is_empty => return Array(std::rc::Rc::new(Opaque)),
                Some(true) => {
                    let element =
                        Type::union(items.map(|item| self.element_of_literal(site, item)));
                    return Array(std::rc::Rc::new(element));
                }
                // A call can expect a tuple.
                None => return Opaque,
                Some(false) => {}
            }
        }
        // The positions behind an optional or a rest element vary.
        if ast.children(site.id).any(|item| {
            ast.is(item, &[K::OptionalType, K::RestType, K::OptionalParam])
                || ast.kind(item) == K::RequiredParam
                    && ast.children(item).any(|name| ast.kind(name) == K::Rest)
        }) {
            return Array(std::rc::Rc::new(Opaque));
        }
        self.listed_elements(site)
    }

    fn listed_elements(&self, site: Site) -> Type<'a> {
        const MAX_SPREAD_ELEMENTS: usize = 1024;
        let ast = self.ast(site);
        let mut elements = Vec::new();
        let mut remaining = MAX_SPREAD_ELEMENTS;
        let mut has_fixed_length = true;
        for item in ast.children(site.id).map(|item| site.at(item)) {
            if ast.kind(item.id) != K::Spread {
                elements.push(self.infer(item));
                continue;
            }
            match self.first(item).map(|value| self.infer(value)) {
                Some(Tuple(parts)) if parts.len() <= remaining => {
                    remaining -= parts.len();
                    elements.extend(parts.iter().cloned());
                }
                Some(Array(element)) if !element.has_unknown_part() => {
                    has_fixed_length = false;
                    elements.push((*element).clone());
                }
                _ => return Opaque,
            }
        }
        if has_fixed_length {
            Tuple(elements.into())
        } else {
            Array(std::rc::Rc::new(Type::union(elements)))
        }
    }

    pub(super) fn declared_type(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let id = site.id;
        let value = || {
            self.field(site, F::Value)
                .map_or(Opaque, |value| self.infer(value))
        };
        let ty = if let Some(annotation) = self.field(site, F::Type) {
            self.infer(annotation)
        } else if ast.is(id, &[K::RequiredParam, K::OptionalParam])
            && let Some(target) = self.contextual_parameter(site)
        {
            return if ast.field(id, F::Value).is_some() {
                target.without_null()
            } else if ast.kind(id) == K::OptionalParam {
                target.optional()
            } else {
                target
            };
        } else {
            value()
        };
        if ast.kind(id) == K::OptionalParam {
            ty.optional()
        } else if ast.field(id, F::Type).is_some() {
            ty
        } else {
            self.inferred_initializer(site, ty)
        }
    }

    fn inferred_initializer(&self, site: Site, ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        let id = site.id;
        if ast.kind(id) == K::Pair
            && let Some(item) = self.field(site, F::Value)
        {
            self.element_of_literal(site, item)
        } else if ast.kind(id) == K::Field
            && ast.token(id, "readonly").is_none()
            && let Some(initializer) = self.field(site, F::Value)
        {
            self.mutable_initializer(initializer, ty)
        } else if ast.kind(id) == K::RequiredParam {
            match self.field(site, F::Value) {
                Some(value) => self.mutable_initializer(value, ty),
                None => ty,
            }
        } else if ast.kind(id) == K::Declarator
            && ast
                .parent(id)
                .is_some_and(|decl| ast.token(decl, "const").is_none())
            && let Some(initializer) = self.field(site, F::Value)
        {
            if matches!(ty, Atom("null" | "undefined"))
                && !ast.is(initializer.id, &[K::AsExpr, K::TypeAssertion])
            {
                return Evolving;
            }
            // The first assignment tells what the elements are.
            let literal = ast.peel(initializer.id);
            if ast.kind(literal) == K::Array && ast.first(literal).is_none() {
                return Array(std::rc::Rc::new(Opaque));
            }
            self.mutable_initializer(initializer, ty)
        } else {
            ty
        }
    }

    /// The type of a variable that can be assigned to and starts with the value. `ty` is that of the
    /// value.
    pub(super) fn mutable_initializer(&self, value: Site, ty: Type<'a>) -> Type<'a> {
        if !ty.choices().iter().any(|item| matches!(item, Literal(..))) {
            return ty;
        }
        let (mut fresh, mut declared) = (Vec::new(), Vec::new());
        if (self.collect_literals(value, &mut fresh, &mut declared, 0)).is_none() {
            return Opaque;
        }
        if fresh
            .iter()
            .all(|item| (declared.iter()).any(|other: &Type| other.same_evidence(item)))
        {
            return ty;
        }
        let wide = Type::alternatives(ty.choices().iter().map(Type::wide));
        // The value tells which alternatives a wider variable starts with.
        if wide.choices().len() > 1 {
            return Opaque;
        }
        wide
    }

    fn collect_literals(
        &self,
        site: Site,
        fresh: &mut Vec<Type<'a>>,
        declared: &mut Vec<Type<'a>>,
        depth: usize,
    ) -> Option<()> {
        if depth >= 16 {
            return None;
        }
        let ast = self.ast(site);
        let site = site.at(ast.peel(site.id));
        let mut add = |part| self.collect_literals(part, fresh, declared, depth + 1);
        let is_fresh = match ast.kind(site.id) {
            K::Ternary => {
                return ast
                    .children(site.id)
                    .skip(1)
                    .try_for_each(|part| add(site.at(part)));
            }
            K::Binary if matches!(ast.operator(site.id), "||" | "&&" | "??") => {
                add(self.field(site, F::Left)?)?;
                return add(self.field(site, F::Right)?);
            }
            K::Ident | K::ShorthandProp => {
                return self.collect_reference_literals(site, fresh, declared, depth);
            }
            K::Member if self.has_declared_member_literals(self.field(site, F::Object)?) => false,
            K::Unary => matches!(ast.operator(site.id), "-" | "+"),
            K::Str | K::Template | K::Number | K::True | K::False => true,
            K::AsExpr | K::TypeAssertion => false,
            _ => return None,
        };
        self.append_literals(site, if is_fresh { fresh } else { declared });
        Some(())
    }

    fn collect_reference_literals(
        &self,
        site: Site,
        fresh: &mut Vec<Type<'a>>,
        declared: &mut Vec<Type<'a>>,
        depth: usize,
    ) -> Option<()> {
        let declaration = self.origin(self.declaration(site)?, Meaning::Value)?;
        let ast = self.ast(declaration);
        if ast.kind(declaration.id) == K::Declarator
            && ast
                .parent(declaration.id)
                .is_some_and(|id| ast.token(id, "const").is_some())
            && self.field(declaration, F::Type).is_none()
        {
            let name = ast.field(declaration.id, F::Name)?;
            if ast.kind(name) != K::Ident {
                return None;
            }
            return self.collect_literals(
                self.field(declaration, F::Value)?,
                fresh,
                declared,
                depth + 1,
            );
        }
        self.append_literals(site, declared);
        Some(())
    }

    fn has_declared_member_literals(&self, object: Site) -> bool {
        match self.infer(object) {
            Class(_) | Module(_) => false,
            Shape(owner) if self.is_object_literal(&Shape(owner)) => self.is_constant_object(owner),
            Shape(owner) => !self
                .ast(owner)
                .is(owner.id, &[K::Class, K::ClassDecl, K::AbstractClassDecl]),
            _ => true,
        }
    }

    fn append_literals(&self, site: Site, literals: &mut Vec<Type<'a>>) {
        let ast = self.ast(site);
        let ty = if ast.kind(site.id) == K::ShorthandProp {
            self.reference(site)
        } else {
            self.infer(site)
        };
        literals.extend(
            (ty.choices().iter())
                .filter(|item| matches!(item, Literal(..)))
                .cloned(),
        );
    }

    fn is_constant_object(&self, object: Site) -> bool {
        let ast = self.ast(object);
        ast.ancestors(object.id)
            .find(|&id| !ast.is(id, &[K::Object, K::Pair, K::Array, K::Paren]))
            .is_some_and(|id| ast.kind(id) == K::AsExpr)
    }

    /// The type that a value in the object or array literal around `part` gives it.
    fn element_of_literal(&self, part: Site, value: Site) -> Type<'a> {
        self.widened_part(part, value, self.infer(value))
    }

    /// The type of the shorthand property `site` of an object.
    pub(super) fn shorthand_property(&self, site: Site) -> Type<'a> {
        self.widened_part(site, site, self.reference(site))
    }

    fn widened_part(&self, part: Site, value: Site, ty: Type<'a>) -> Type<'a> {
        let widens = self.widens_literals(part);
        if widens == Some(false) {
            return ty;
        }
        let wide = self.mutable_initializer(value, ty.clone());
        if widens.is_none() && !wide.same_evidence(&ty) {
            return Opaque;
        }
        wide
    }

    /// Whether `1` in the object or array literal around `site` gives a `number`, or `None` if that
    /// depends on what a call around it is for.
    fn widens_literals(&self, site: Site) -> Option<bool> {
        let ast = self.ast(site);
        let mut value = site.id;
        for owner in ast.near_ancestors(site.id) {
            match ast.kind(owner) {
                K::Object | K::Pair | K::Array | K::Paren | K::Ternary => value = owner,
                K::Declarator | K::Field | K::RequiredParam => {
                    return Some(ast.field(owner, F::Type).is_none());
                }
                K::Call if self.takes_any_type(site.at(owner), value) => {
                    return self.has_expected_type(site.at(owner)).map(|is| !is);
                }
                _ if ast.field_of(owner) == F::Arguments => {}
                _ => break,
            }
        }
        Some(self.has_expected_type(site) == Some(false))
    }

    /// Whether every overload has a parameter for `argument` whose type is a `T` without bounds that
    /// the call does not give.
    fn takes_any_type(&self, call: Site, argument: Id) -> bool {
        let ast = self.ast(call);
        if ast.children(call.id).any(|id| ast.kind(id) == K::TypeArgs) {
            return false;
        }
        let Some(index) = ast.args(call.id).iter().position(|&id| id == argument) else {
            return false;
        };
        let Some(Function(function)) = ast.callee(call.id).map(|id| self.infer(call.at(id))) else {
            return false;
        };
        let signatures = self.overloads(function);
        let mut parameters = signatures
            .iter()
            .copied()
            .filter_map(|overload| Some((overload, *self.parameters(overload).get(index)?)))
            .peekable();
        parameters.peek().is_some()
            && parameters.all(|(overload, parameter)| {
                matches!(self.infer(parameter), Parameter(key)
                    if self.is_unbounded(key) && self.type_parameter_index(overload, key).is_some())
            })
    }
}
