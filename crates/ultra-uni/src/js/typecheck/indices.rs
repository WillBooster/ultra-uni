use super::{
    F, Issue, K, Meaning, Project, Site, Type,
    diagnostics::{is_builtin, issue},
};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn check_index(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let object = self.field(site, F::Object)?;
        let receiver = self.infer(object);
        if ast.field(site.id, F::OptionalChain).is_none()
            && !self.inferences.short_circuits.borrow().contains(&object)
            && let Some(issue) = self.nullable_operand(object, &receiver)
        {
            return Some(issue);
        }
        if let Some((key, ty)) = self.invalid_index(site, &receiver) {
            return Some(issue(
                ast,
                key.id,
                2538,
                format!("Type '{ty}' cannot be used as an index type."),
            ));
        }
        let key = self.field(site, F::Index)?;
        match (&receiver, self.infer(key)) {
            (Window, Literal("string", name)) if self.unknown_window_key(name) => Some(issue(
                ast,
                key.id,
                7015,
                "Index expression must be numeric or name a window property.".into(),
            )),
            (Shape(owner), Atom("string")) if self.closed_literal(*owner) => Some(issue(
                ast,
                site.id,
                7053,
                "A string cannot index an object with no string index signature.".into(),
            )),
            _ => None,
        }
    }

    pub(super) fn array_from_source(&self, call: Site) -> Option<Type<'a>> {
        let ast = self.ast(call);
        let callee = ast.callee(call.id)?;
        if ast.property_name(callee)? != "from" {
            return None;
        }
        let receiver = ast.field(callee, F::Object)?;
        if !ast.is_ident(receiver, "Array")
            || self
                .declaration(call.at(receiver))
                .is_some_and(|site| self.files[site.file].checked)
        {
            return None;
        }
        let source = ast.first(ast.field(call.id, F::Arguments)?)?;
        self.element_type(&self.infer(call.at(source)))
    }

    pub(super) fn element_type(&self, input: &Type<'a>) -> Option<Type<'a>> {
        let owner = match input {
            Array(item) => return Some((**item).clone()),
            Tuple(items) if !items.is_empty() => return Some(Type::union(items.iter().cloned())),
            Shape(owner) | Applied(owner, _) => *owner,
            _ => return None,
        };
        let ast = self.ast(owner);
        let body = ast.field(owner.id, F::Body).unwrap_or(owner.id);
        let member = ast.children(body).find(|&id| {
            ast.kind(id) == K::IndexSig
                && ast
                    .children(id)
                    .any(|key| ast.kind(key) == K::Primitive && ast.text(key) == "number")
        })?;
        let element = self.infer(owner.at(ast.field(member, F::Type)?));
        let Applied(_, args) = input else {
            return Some(element);
        };
        Some(element.substitute(|param| {
            self.type_parameter_index(owner, param)
                .and_then(|index| args.get(index))
                .cloned()
                .unwrap_or(Parameter(param))
        }))
    }

    pub(super) fn index_value(&self, site: Site, ty: Type<'a>) -> Type<'a> {
        if self.options.no_implicit_any() && self.invalid_index(site, &ty).is_some() {
            return Opaque;
        }
        let Some(key) = self.field(site, F::Index) else {
            return Opaque;
        };
        if let Some(symbol) = self.symbol_binding(key)
            && let Some(member) = self.symbol_property(&ty, symbol)
        {
            return member;
        }
        if matches!(ty, Array(_) | Tuple(_))
            && let Some(object) = self.field(key, F::Object)
            && self.ast(key).is_ident(object.id, "Symbol")
            && self.declaration(object).is_none()
        {
            return Opaque;
        }
        let index = || self.text(key).parse::<usize>().ok();
        match ty {
            Array(item) | Dictionary(item) => (*item).clone(),
            Tuple(items) if items.is_empty() => Opaque,
            Tuple(items) => index()
                .and_then(|index| items.get(index).cloned())
                .unwrap_or_else(|| Type::union(items.iter().cloned())),
            Union(parts) => {
                let Some(index) = index() else { return Opaque };
                if !parts
                    .iter()
                    .any(|part| matches!(part, Tuple(tuple) if index < tuple.len()))
                {
                    return Opaque;
                }
                Type::alternatives(parts.iter().map(|part| match part {
                    Tuple(tuple) => tuple.get(index).cloned().unwrap_or(Atom("undefined")),
                    _ => Opaque,
                }))
            }
            _ => Opaque,
        }
    }

    pub(super) fn symbol_binding(&self, key: Site) -> Option<Site> {
        if self.ast(key).kind(key.id) != K::Ident {
            return None;
        }
        let decl = self.origin(self.declaration(key)?, Meaning::Value)?;
        let ast = self.ast(decl);
        if ast.kind(decl.id) != K::Declarator || ast.token(ast.parent(decl.id)?, "const").is_none()
        {
            return None;
        }
        let call = ast.field(decl.id, F::Value)?;
        let symbol = ast.callee(call)?;
        (ast.kind(call) == K::Call
            && ast.is_ident(symbol, "Symbol")
            && self.declaration(decl.at(symbol)).is_none())
        .then_some(decl)
    }

    pub(super) fn symbol_property(&self, receiver: &Type<'a>, symbol: Site) -> Option<Type<'a>> {
        let choices = match receiver {
            Type::Intersection(parts) => parts.as_ref(),
            value => std::slice::from_ref(value),
        };
        choices.iter().find_map(|part| {
            let (Type::Shape(owner) | Type::Applied(owner, _)) = part else {
                return None;
            };
            let ast = self.ast(*owner);
            let body = ast.field(owner.id, F::Body).unwrap_or(owner.id);
            ast.children(body).find_map(|field| {
                let name = ast
                    .field(field, F::Name)
                    .or_else(|| ast.field(field, F::Key))?;
                if ast.kind(name) != K::Computed
                    || self.symbol_binding(owner.at(ast.first(name)?)) != Some(symbol)
                {
                    return None;
                }
                Some(self.member_type(owner.at(field)))
            })
        })
    }

    fn invalid_index(&self, site: Site, receiver: &Type) -> Option<(Site, &'static str)> {
        if !matches!(receiver, Array(_) | Tuple(_)) {
            return None;
        }
        let key = self.field(site, F::Index)?;
        let ty = self.infer(key);
        let items = match &ty {
            Union(parts) => parts.as_ref(),
            _ => std::slice::from_ref(&ty),
        };
        items.iter().find_map(|part| match part {
            Atom(kind @ ("undefined" | "null")) => Some((key, *kind)),
            _ => None,
        })
    }

    fn unknown_window_key(&self, key: &str) -> bool {
        !is_builtin(key, true)
            && !self.globals.values.contains_key(key)
            && key.parse::<u32>().is_err()
            && self
                .globals
                .types
                .get("Window")
                .is_some_and(|&owner| self.property(&Shape(owner), key).is_none())
    }

    fn closed_literal(&self, owner: Site) -> bool {
        let ast = self.ast(owner);
        ast.kind(owner.id) == K::Object
            && ast.children(owner.id).all(|id| {
                let member = owner.at(id);
                ast.kind(id) != K::Spread
                    && self.member_name(member).is_some()
                    && self.index_key_type(member).is_none_or(|key| {
                        key.choices()
                            .iter()
                            .all(|part| matches!(part, Atom("number") | Literal("number", _)))
                    })
            })
    }

    pub(super) fn is_fallback_property(&self, ty: &Type<'a>, key: &str) -> bool {
        match ty {
            Dictionary(_) => true,
            Function(site) => self.function_property(*site, key).is_none(),
            Shape(owner) | Applied(owner, _) => {
                self.has_index_signature(*owner)
                    && (self.structural_members(*owner))
                        .is_some_and(|members| members.iter().all(|(name, _)| *name != key))
            }
            _ => false,
        }
    }

    /// Whether an interface or an object type has an index signature of its own.
    pub(super) fn has_index_signature(&self, owner: Site) -> bool {
        let ast = self.ast(owner);
        let body = ast.field(owner.id, F::Body).unwrap_or(owner.id);
        ast.children(body).any(|id| ast.kind(id) == K::IndexSig)
    }
}
