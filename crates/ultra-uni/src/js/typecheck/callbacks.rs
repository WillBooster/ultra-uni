use super::{F, Issue, K, Project, Site, Type, diagnostics::issue};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn empty_resolution(&self, call: Site) -> Option<Issue> {
        let ast = self.ast(call);
        let callee = ast.callee(call.id)?;
        if ast.kind(callee) != K::Ident || ast.first(ast.field(call.id, F::Arguments)?).is_some() {
            return None;
        }
        let resolver = self.declaration(call.at(callee))?;
        if call.file != resolver.file
            || !ast.is(resolver.id, &[K::Ident, K::RequiredParam])
            || ast.field(resolver.id, F::Type).is_some()
        {
            return None;
        }
        let callback = ast
            .near_ancestors(resolver.id)
            .find(|&id| ast.is_function(id))?;
        if self.parameters(call.at(callback)).first() != Some(&resolver) {
            return None;
        }
        let args = ast.parent(callback)?;
        let constructor = ast.parent(args)?;
        if ast.kind(constructor) != K::New
            || ast.first(args) != Some(callback)
            || !self.files[call.file].scopes.as_ref()?.is_global(
                ast,
                ast.callee(constructor)?,
                "Promise",
            )
            || !self.requires_resolution(call.at(constructor))
        {
            return None;
        }
        Some(issue(
            ast,
            callee,
            2794,
            "Expected a resolution value. Use Promise<void> for an operation with no result."
                .into(),
        ))
    }

    fn requires_resolution(&self, constructor: Site) -> bool {
        let ast = self.ast(constructor);
        if let Some(args) = ast
            .children(constructor.id)
            .find(|&id| ast.kind(id) == K::TypeArgs)
            && let Some(arg) = ast.first(args)
        {
            let result = self.infer(constructor.at(arg));
            return !result.unknown() && !self.compatible(&Type::Atom("void"), &result);
        }
        let Some(parent) = ast.parent(constructor.id) else {
            return false;
        };
        match ast.kind(parent) {
            K::Await | K::ExpressionStatement => true,
            K::Declarator | K::Field => ast.field(parent, F::Type).is_none(),
            K::Return => ast
                .near_ancestors(parent)
                .find(|&id| ast.is_function(id))
                .is_some_and(|id| self.annotation(constructor.at(id)).is_none()),
            _ => false,
        }
    }

    pub(super) fn implicit_receiver(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let function = ast
            .near_ancestors(site.id)
            .find(|&id| ast.is_function(id) && ast.kind(id) != K::Arrow)?;
        if ast.kind(function) != K::Function || self.explicit_receiver(site.at(function)).is_some()
        {
            return None;
        }
        let callback = site.at(function);
        let missing = match ast.parent_kind(function) {
            K::Args => self.unresolved_callback(callback),
            K::Return => self.returned_without_receiver(callback),
            _ => false,
        };
        missing.then(|| {
            issue(
                ast,
                site.id,
                2683,
                "'this' implicitly has type 'any' because the function has no receiver type."
                    .into(),
            )
        })
    }

    fn returned_without_receiver(&self, function: Site) -> bool {
        let ast = self.ast(function);
        let Some(outer) = ast
            .near_ancestors(function.id)
            .find(|&id| ast.is_function(id))
        else {
            return false;
        };
        let Some(annotation) = self.annotation(function.at(outer)) else {
            return false;
        };
        let Type::Function(expected) = self.infer(annotation) else {
            return false;
        };
        self.explicit_receiver(expected).is_none()
    }

    pub(super) fn implicit_any(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let (mut pattern, function) = self.untyped_parameter(site)?;
        if self.setter_has_getter(site.at(function)) {
            return None;
        }
        if ast.is(function, &[K::Function, K::Arrow]) {
            if !self.unresolved_callback(site.at(function)) {
                return None;
            }
            if ast.kind(pattern) == K::ObjectPattern {
                pattern = ast
                    .children(pattern)
                    .find(|&id| ast.kind(id) == K::ShorthandPattern)?;
                return Some(issue(
                    ast,
                    pattern,
                    7031,
                    format!(
                        "Binding element '{}' implicitly has type 'any'.",
                        ast.text(pattern)
                    ),
                ));
            }
        } else if !ast.is(function, &[K::FunctionDecl, K::GeneratorDecl, K::Method])
            || ast.parent_kind(function) == K::Object
        {
            return None;
        }
        (ast.kind(pattern) == K::Ident).then(|| {
            issue(
                ast,
                pattern,
                7006,
                format!(
                    "Parameter '{}' implicitly has type 'any'.",
                    ast.text(pattern)
                ),
            )
        })
    }

    fn untyped_parameter(&self, site: Site) -> Option<(usize, usize)> {
        let ast = self.ast(site);
        if ast.kind(site.id) == K::Ident {
            return Some((site.id, ast.parent(site.id)?));
        }
        if ast.field(site.id, F::Type).is_some() || ast.field(site.id, F::Value).is_some() {
            return None;
        }
        Some((
            ast.field(site.id, F::Pattern)?,
            ast.parent(site.id).and_then(|id| ast.parent(id))?,
        ))
    }

    fn setter_has_getter(&self, method: Site) -> bool {
        let ast = self.ast(method);
        ast.kind(method.id) == K::Method
            && ast.token(method.id, "set").is_some()
            && self
                .member_name(method)
                .zip(ast.parent(method.id))
                .is_some_and(|(name, parent)| {
                    ast.children(parent).any(|id| {
                        ast.kind(id) == K::Method
                            && ast.token(id, "get").is_some()
                            && self.member_name(method.at(id)) == Some(name)
                    })
                })
    }

    pub(super) fn unresolved_callback(&self, function: Site) -> bool {
        self.untyped_argument(function).unwrap_or(false)
    }

    fn untyped_argument(&self, function: Site) -> Option<bool> {
        let ast = self.ast(function);
        let args = ast.parent(function.id)?;
        if ast.kind(args) != K::Args {
            return None;
        }
        let call = ast.parent(args)?;
        let callee = ast.callee(call)?;
        if let Some(owner) = self.declaration(function.at(callee))
            && self
                .ast(owner)
                .is(owner.id, &[K::ImportClause, K::ImportSpecifier])
            && self.imported(owner).is_none()
        {
            return Some(true);
        }
        if self.untyped_receiver(function.at(callee)) {
            return Some(true);
        }
        let target = self.callable(&self.infer(function.at(callee)))?;
        let target = self.resolved_signature(function.at(call), target);
        let index = ast.children(args).position(|id| id == function.id)?;
        let parameter = *self.parameters(target).get(index)?;
        let ty = self.first(self.field(parameter, F::Type)?)?;
        Some(matches!(self.text(ty), "Function" | "any") && self.declaration(ty).is_none())
    }

    fn untyped_receiver(&self, callee: Site) -> bool {
        let ast = self.ast(callee);
        let mut receiver = callee.id;
        for _ in 0..16 {
            if ast.kind(receiver) == K::This {
                let Some(outer) = ast
                    .near_ancestors(receiver)
                    .find(|&id| ast.is_function(id) && ast.kind(id) != K::Arrow)
                else {
                    return false;
                };
                return ast.kind(outer) == K::Function
                    && ast.parent_kind(outer) == K::Return
                    && self.explicit_receiver(callee.at(outer)).is_none()
                    && self.returned_without_receiver(callee.at(outer));
            }
            let Some(next) = ast.field(receiver, F::Object) else {
                return false;
            };
            receiver = next
        }
        false
    }

    /// The type that a function called as `signature` gets for its `parameter` at the position.
    pub(super) fn supplied_parameter(
        &self,
        signature: Site,
        position: usize,
        parameter: Site,
    ) -> Option<Type<'a>> {
        let is_rest = |site: Site| {
            let ast = self.ast(site);
            ast.children(site.id).any(|id| ast.kind(id) == K::Rest)
        };
        let parameters = self.parameters(signature);
        let last = parameters.len().checked_sub(1)?;
        let rest = is_rest(parameters[last]).then_some(last);
        match rest.filter(|&rest| position >= rest) {
            Some(rest) => {
                let values = self.infer(parameters[rest]);
                if is_rest(parameter) {
                    return (position == rest).then_some(values);
                }
                match values {
                    Array(item) => Some((*item).clone()),
                    Tuple(items) => items.get(position - rest).cloned(),
                    _ => None,
                }
            }
            None if is_rest(parameter) => (rest.is_none() && position <= last).then(|| {
                Tuple((parameters[position..].iter().map(|&item| self.infer(item))).collect())
            }),
            None => (parameters.get(position)).map(|&item| self.infer(item)),
        }
    }
}
