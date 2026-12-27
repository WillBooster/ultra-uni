use super::{
    F, Issue, K, Project, Site, Type,
    diagnostics::{is_builtin, issue},
};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn check_index(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let object = self.field(site, F::Object)?;
        let receiver = self.infer(object);
        if ast.field(site.id, F::OptionalChain).is_none()
            && !self.short_circuits.borrow().contains(&object)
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

    pub(super) fn index_value(&self, site: Site, ty: Type<'a>) -> Type<'a> {
        if self.options.strict && self.invalid_index(site, &ty).is_some() {
            return Opaque;
        }
        if let Some(key) = self.field(site, F::Index)
            && let Some(symbol) = self.symbol_binding(key)
            && let Some(member) = self.symbol_property(&ty, symbol)
        {
            return member;
        }
        match ty {
            Array(item) | Dictionary(item) => (*item).clone(),
            Tuple(items) if items.is_empty() => Opaque,
            Tuple(items) => self
                .field(site, F::Index)
                .and_then(|index| self.text(index).parse::<usize>().ok())
                .and_then(|index| items.get(index).cloned())
                .unwrap_or_else(|| Type::union(items.iter().cloned())),
            _ => Opaque,
        }
    }

    pub(super) fn symbol_binding(&self, key: Site) -> Option<Site> {
        if self.ast(key).kind(key.id) != K::Ident {
            return None;
        }
        let mut decl = self.declaration(key)?;
        if self.ast(decl).kind(decl.id) == K::ImportSpecifier {
            let (module, name) = self.imported(decl)?;
            decl = self.exported(module, name)?.declaration()?;
        }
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
            && ast
                .children(owner.id)
                .all(|id| ast.kind(id) != K::Spread && self.member_name(owner.at(id)).is_some())
    }
}
