use std::rc::Rc;

use super::{F, Inferred, K, Project, Site, Type};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn infer(&self, site: Site) -> Type<'a> {
        if let Some(result) = self.types.borrow().get(&site) {
            let Some(cached) = result else { return Opaque };
            self.height.set(self.height.get().max(cached.height));
            return cached.ty.clone();
        }
        let depth = self.depth.get();
        if depth >= 64 {
            return Opaque;
        }
        self.types.borrow_mut().insert(site, None);
        self.depth.set(depth + 1);
        let outer_height = self.height.replace(0);
        let result = self.expression(site);
        let ast = self.ast(site);
        let result = if ast.is(site.id, &[K::TypeId, K::NestedTypeId]) {
            result.instance_shape()
        } else if matches!(
            result,
            Union(_) | Shape(_) | Applied(_, _) | Evolving | Atom("unknown" | "string")
        ) && ast.is(
            site.id,
            &[K::Ident, K::ShorthandProp, K::Member, K::Subscript],
        ) {
            self.narrow(site, result)
        } else {
            result
        };
        self.depth.set(depth);
        // A shallow hit in the cache can still extend a very deep chain of owned types.
        let (result, height) = if self.height.get() >= 64 {
            (Opaque, 1)
        } else {
            (result, self.height.get() + 1)
        };
        self.height.set(outer_height.max(height));
        self.types.borrow_mut().insert(
            site,
            Some(Inferred {
                ty: result.clone(),
                height,
            }),
        );
        result
    }

    // code-gauge-allow functionNcss -- each syntax kind selects its inference rule in one table
    pub(super) fn expression(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let id = site.id;
        let first = || self.first(site).map_or(Opaque, |first| self.infer(first));
        let last = || {
            ast.children(id)
                .last()
                .map_or(Opaque, |last| self.infer(site.at(last)))
        };
        match ast.kind(id) {
            K::Declarator
            | K::Field
            | K::Pair
            | K::RequiredParam
            | K::OptionalParam
            | K::PropertySignature
            | K::TypeAlias => self.declared_type(site),

            K::TypeAnnotation
            | K::LiteralType
            | K::ParenthesizedType
            | K::Paren
            | K::TypeQuery
            | K::Satisfies => first(),
            K::AsExpr | K::TypeAssertion | K::Sequence | K::Assign => last(),
            K::ArrayType => Array(Rc::new(first())),
            K::TupleType | K::Array => Tuple(
                ast.children(id)
                    .map(|item| self.infer(site.at(item)))
                    .collect(),
            ),
            K::UnionType => Type::union(ast.children(id).map(|item| self.infer(site.at(item)))),
            K::GenericType => self.generic_type(site),
            K::ConditionalType => Conditional(site),
            K::IntersectionType => Intersection(
                ast.children(id)
                    .map(|item| self.infer(site.at(item)))
                    .collect(),
            ),
            K::Member | K::Subscript => self.access(site),
            K::Ternary => Type::union(
                ast.children(id)
                    .skip(1)
                    .map(|item| self.infer(site.at(item))),
            ),
            K::NonNull => first().without_null(),
            K::Unary => match ast.operator(id) {
                "typeof" => Atom("string"),
                "!" | "delete" => Atom("boolean"),
                "+" | "-" | "~" => Atom("number"),
                "void" => Atom("undefined"),
                _ => Opaque,
            },
            K::Binary => self.binary(site),
            K::Call | K::New => self.call_result(site),
            K::Await => first().awaited(),
            K::This => ast
                .ancestors(id)
                .find(|&parent| ast.is(parent, &[K::ClassDecl, K::Class, K::AbstractClassDecl]))
                .map_or(Opaque, |item| Shape(site.at(item))),
            _ => self.literal_or_declaration(site),
        }
    }

    fn declared_type(&self, site: Site) -> Type<'a> {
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
            if ast.field(id, F::Value).is_some() {
                target.without_null()
            } else {
                target
            }
        } else {
            value()
        };
        if ast.kind(id) == K::OptionalParam {
            ty.optional()
        } else if ast.field(id, F::Type).is_some() {
            ty
        } else if ast.is(id, &[K::Field, K::RequiredParam]) {
            ty.wide()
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
            self.mutable_initializer(initializer, ty, 0)
        } else {
            ty
        }
    }

    fn mutable_initializer(&self, site: Site, ty: Type<'a>, depth: usize) -> Type<'a> {
        let ast = self.ast(site);
        let id = ast.peel(site.id);
        match ast.kind(id) {
            K::AsExpr | K::TypeAssertion => ty,
            K::Ternary if depth < 32 => Type::union(ast.children(id).skip(1).map(|item| {
                let branch = site.at(item);
                self.mutable_initializer(branch, self.infer(branch), depth + 1)
            })),
            _ => ty.wide(),
        }
    }

    fn contextual_parameter(&self, site: Site) -> Option<Type<'a>> {
        let ast = self.ast(site);
        let params = ast.parent(site.id)?;
        let function = ast.parent(params)?;
        if !ast.is(function, &[K::Arrow, K::Function]) {
            return None;
        }
        let container = ast.parent(function)?;
        let expected = match ast.kind(container) {
            K::Declarator | K::Field => self.infer(self.field(site.at(container), F::Type)?),
            K::Return => {
                let outer = ast
                    .near_ancestors(container)
                    .find(|&id| ast.is_function(id))?;
                self.infer(self.annotation(site.at(outer))?)
            }
            _ => return None,
        };
        let Function(target) = expected else {
            return None;
        };
        let index = ast.children(params).position(|item| item == site.id)?;
        let param = *self.parameters(target).get(index)?;
        Some(self.infer(param))
    }

    fn literal_or_declaration(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let id = site.id;
        match ast.kind(id) {
            K::Str => ast
                .plain_string(id)
                .map_or(Atom("string"), |text| Literal("string", text)),
            K::Template => Atom("string"),
            K::Number if ast.text(id).ends_with('n') => Atom("bigint"),
            K::Number => Literal("number", ast.text(id)),
            K::True | K::False => Literal("boolean", ast.text(id)),
            K::Null => Atom("null"),
            K::Primitive => primitive(ast.text(id)),
            _ => self.declaration_type(site),
        }
    }

    fn declaration_type(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let id = site.id;
        match ast.kind(id) {
            K::TypeParam => Parameter(site),
            K::Object | K::ObjectType | K::Interface | K::Class => Shape(site),
            K::ClassDecl | K::AbstractClassDecl => self.class_value(site),
            K::Namespace | K::Module => Module(site),
            K::Method | K::MethodSig if ast.token(id, "get").is_some() => self.returns(site),

            K::Arrow
            | K::Function
            | K::Generator
            | K::GeneratorDecl
            | K::FunctionDecl
            | K::FunctionSig
            | K::Method
            | K::MethodSig
            | K::CallSig
            | K::FunctionType => Function(site),
            _ => self.resolve_reference(site),
        }
    }

    fn resolve_reference(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let id = site.id;
        match ast.kind(id) {
            K::Ident | K::TypeId | K::ShorthandProp => self.reference(site),
            K::ImportType => ast
                .field(id, F::Source)
                .and_then(|spec| ast.plain_string(spec))
                .and_then(|name| self.module(site, name))
                .map_or(Opaque, Module),
            K::NamespaceExport => ast
                .parent(id)
                .and_then(|stmt| ast.field(stmt, F::Source))
                .and_then(|spec| ast.plain_string(spec))
                .and_then(|spec| self.module(site, spec))
                .map_or(Opaque, Module),
            K::ExportSpecifier => self
                .forwarded(site)
                .map_or(Opaque, |target| self.infer(target)),
            K::NestedTypeId | K::NestedId => {
                let Some(first) = self.first(site) else {
                    return Opaque;
                };
                let Some(key) = ast.children(id).last() else {
                    return Opaque;
                };
                let ty = self.infer(first);
                if ast.kind(id) == K::NestedTypeId
                    && let Module(module) = ty
                {
                    return self
                        .export(module, ast.text(key), true)
                        .map_or(Opaque, |site| self.infer(site));
                }
                self.property(&ty, ast.text(key)).unwrap_or(Opaque)
            }
            K::ImportSpecifier | K::ImportClause | K::NamespaceImport => {
                let Some((module, name)) = self.imported(site) else {
                    return Opaque;
                };
                if name == "*" {
                    Module(module)
                } else {
                    self.exported(module, name)
                        .map_or(Opaque, |export| self.infer(export))
                }
            }

            _ => Opaque,
        }
    }

    fn reference(&self, site: Site) -> Type<'a> {
        if let Some(decl) = self.declaration(site) {
            if self.ast(site).kind(site.id) == K::TypeId
                && self.ast(decl).kind(decl.id) == K::ImportSpecifier
                && let Some((module, name)) = self.imported(decl)
            {
                return self
                    .export(module, name, true)
                    .map_or(Opaque, |target| self.infer(target));
            }
            let ty = self.infer(decl);
            let ast = self.ast(decl);
            if ast.is(
                decl.id,
                &[K::Declarator, K::OptionalParam, K::RequiredParam],
            ) && let Some(pattern) = ast
                .field(decl.id, F::Name)
                .or_else(|| ast.field(decl.id, F::Pattern))
            {
                return match ast.kind(pattern) {
                    K::ObjectPattern => self.destructure(site, decl, ty),
                    K::ArrayPattern => self.array_binding(site, decl.at(pattern), ty),
                    _ => ty,
                };
            }
            return ty;
        }
        match self.text(site) {
            "undefined" => Atom("undefined"),
            "window" if self.options.browser => Window,
            "NaN" | "Infinity" => Atom("number"),
            name if super::diagnostics::is_builtin(name, self.options.browser) => self
                .globals
                .types
                .get(name)
                .copied()
                .map_or(Opaque, Augmented),
            _ => Opaque,
        }
    }

    fn array_binding(&self, site: Site, pattern: Site, ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(pattern);
        let mut index = 0;
        for id in ast.tokens(pattern.id) {
            if ast.is_ident(id, self.text(site)) {
                return match ty {
                    Tuple(items) => items.get(index).cloned().unwrap_or(Opaque),
                    Array(item) => (*item).clone(),
                    _ => Opaque,
                };
            }
            if ast.text(id) == "," {
                index += 1
            }
        }
        Opaque
    }

    fn destructure(&self, site: Site, decl: Site, ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(decl);
        let key = self.text(site);
        if self.options.strict
            && key == "value"
            && let Iteration(parts) = &ty
            && self.has_yielded_value(site, decl)
        {
            return parts[0].clone();
        }
        let value = self.property(&ty, key).unwrap_or(Opaque);
        if let Some(pattern) = ast
            .field(decl.id, F::Name)
            .or_else(|| ast.field(decl.id, F::Pattern))
            && ast.children(pattern).any(|child| {
                ast.kind(child) == K::ObjectAssignPattern
                    && ast
                        .field(child, F::Left)
                        .is_some_and(|id| ast.text(id) == key)
            })
            && let Union(items) = &value
        {
            return Type::union(
                items
                    .iter()
                    .filter(|ty| !matches!(ty, Atom("undefined")))
                    .cloned(),
            );
        }
        return value;
    }

    fn has_yielded_value(&self, site: Site, decl: Site) -> bool {
        let ast = self.ast(site);
        for statement in ast
            .near_ancestors(site.id)
            .take_while(|&id| !ast.is_function(id))
        {
            if ast.parent_kind(statement) != K::Block {
                continue;
            }
            let mut at = statement;
            for _ in 0..16 {
                let Some(previous) = ast.previous(at) else {
                    break;
                };
                at = previous;
                if ast.kind(previous) != K::If {
                    continue;
                }
                let Some(test) = ast.field(previous, F::Condition).map(|id| ast.peel(id)) else {
                    continue;
                };
                if ast.is_ident(test, "done")
                    && self.declaration(site.at(test)) == Some(decl)
                    && super::flow::exits(ast, previous)
                {
                    return true;
                }
            }
        }
        false
    }

    fn access(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let Some(object) = self.field(site, F::Object) else {
            return Opaque;
        };
        let ty = self.infer(object);
        if let Some(name) = ast.property_name(site.id) {
            if name == "value"
                && let Iteration(parts) = &ty
                && self.options.strict
                && self.yielded(site, object)
            {
                return parts[0].clone();
            }
            if ast.is_ident(object.id, "globalThis")
                && self.declaration(object).is_none()
                && let Some(&site) = self.globals.values.get(name)
            {
                return self.infer(site);
            }
            let member = self.property(&ty, name).unwrap_or(Opaque);
            if self.options.strict
                && ty.can_be_null()
                && (ast.field(site.id, F::OptionalChain).is_some()
                    || self.short_circuits.borrow().contains(&object))
            {
                if !member.can_be_null() {
                    self.short_circuits.borrow_mut().insert(site);
                }
                return member.optional();
            }
            return member;
        }
        match ty {
            Array(item) => (*item).clone(),
            Tuple(items) if items.is_empty() => Opaque,
            Tuple(items) => self
                .field(site, F::Index)
                .and_then(|index| self.text(index).parse::<usize>().ok())
                .and_then(|index| items.get(index).cloned())
                .unwrap_or_else(|| Type::union(items.iter().cloned())),
            _ => Opaque,
        }
    }

    fn binary(&self, site: Site) -> Type<'a> {
        let op = self.ast(site).operator(site.id);
        let get = |field| {
            self.field(site, field)
                .map_or(Opaque, |value| self.infer(value))
        };
        match op {
            "==" | "!=" | "===" | "!==" | "<" | ">" | "<=" | ">=" | "instanceof" | "in" => {
                Atom("boolean")
            }
            "+" => match (get(F::Left).wide(), get(F::Right).wide()) {
                (Atom("string"), _) | (_, Atom("string")) => Atom("string"),
                (Atom("number"), Atom("number")) => Atom("number"),
                _ => Opaque,
            },
            "||" => Type::union([get(F::Left).without_null(), get(F::Right)]),
            "??" => Type::union([get(F::Left).without_null(), get(F::Right)]),
            "&&" => Type::union([get(F::Left), get(F::Right)]),
            _ => Opaque,
        }
    }

    pub(super) fn annotation(&self, function: Site) -> Option<Site> {
        let ast = self.ast(function);
        ast.children(function.id)
            .find(|&id| ast.kind(id) == K::TypeAnnotation)
            .map(|id| function.at(id))
    }

    pub(super) fn returns(&self, function: Site) -> Type<'a> {
        if let Some(annotation) = self.annotation(function) {
            return self.infer(annotation);
        }
        let ast = self.ast(function);
        if ast.is(function.id, &[K::FunctionType, K::CallSig])
            && let Some(ty) = ast.children(function.id).last()
        {
            return self.infer(function.at(ty));
        }
        let Some(body) = ast.field(function.id, F::Body) else {
            return Opaque;
        };
        if ast.kind(body) != K::Block {
            return self.infer(function.at(body));
        }
        self.block_result(function, body)
    }

    fn block_result(&self, function: Site, body: usize) -> Type<'a> {
        let ast = self.ast(function);
        let mut returns = Vec::new();
        let mut yields = Vec::new();
        for id in ast.subtree(body) {
            if ast.is(id, &[K::Return, K::Yield])
                && ast.near_ancestors(id).find(|&node| ast.is_function(node)) == Some(function.id)
            {
                let values = if ast.kind(id) == K::Yield {
                    &mut yields
                } else {
                    &mut returns
                };
                values.push(
                    ast.first(id)
                        .map_or(Atom("undefined"), |expr| self.infer(function.at(expr))),
                );
            }
        }
        let result = if returns.is_empty() {
            Atom("void")
        } else {
            Type::union(returns)
        };
        if ast.is(function.id, &[K::GeneratorDecl, K::Generator]) {
            Generator(Rc::new([Type::union(yields), result]))
        } else if ast.token(function.id, "async").is_some() {
            Promise(Rc::new(result))
        } else {
            result
        }
    }
}

pub(super) fn primitive(name: &str) -> Type<'static> {
    let result = match name {
        "undefined" => "undefined",
        "number" => "number",
        "string" => "string",
        "boolean" => "boolean",
        "bigint" => "bigint",
        "object" => "object",
        "any" => "any",
        "unknown" => "unknown",
        "never" => "never",
        "void" => "void",
        "symbol" => "symbol",
        _ => return Opaque,
    };
    Atom(result)
}
