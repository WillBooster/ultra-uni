use std::rc::Rc;

use super::{Ast, F, Id, Inferred, K, Project, Site, Type};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn infer(&self, site: Site) -> Type<'a> {
        let types = &self.files[site.file].types;
        if let Some(result) = types.borrow().get(&site.id) {
            let Some(cached) = result else { return Opaque };
            self.height.set(self.height.get().max(cached.height));
            return cached.ty.clone();
        }
        let depth = self.depth.get();
        if depth >= 64 {
            return Opaque;
        }
        types.borrow_mut().insert(site.id, None);
        self.depth.set(depth + 1);
        let outer_height = self.height.replace(0);
        let result = self.in_context(site, self.expression(site));
        self.depth.set(depth);
        // A shallow hit in the cache can still extend a very deep chain of owned types.
        let (result, height) = if self.height.get() >= 64 {
            (Opaque, 1)
        } else {
            (result, self.height.get() + 1)
        };
        self.height.set(outer_height.max(height));
        types.borrow_mut().insert(
            site.id,
            Some(Inferred {
                ty: result.clone(),
                height,
            }),
        );
        result
    }

    /// What a type name or a reference of type `result` stands for at this place.
    fn in_context(&self, site: Site, result: Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        if ast.is(site.id, &[K::TypeId, K::NestedTypeId]) {
            let shape = result.instance_shape();
            // The arguments of a generic type say what its name stands for.
            if ast.parent_kind(site.id) == K::GenericType {
                shape
            } else {
                self.with_default_arguments(shape)
            }
        } else if matches!(
            result,
            Union(_)
                | Intersection(_)
                | Shape(_)
                | Applied(_, _)
                | Dictionary(_)
                | Evolving
                | Atom("unknown" | "string" | "boolean")
        ) && ast.is(
            site.id,
            &[K::Ident, K::ShorthandProp, K::Member, K::Subscript, K::This],
        ) {
            self.narrow(site, result)
        } else {
            result
        }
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
            K::AsExpr if is_constant_template(ast, id) => Opaque,
            K::AsExpr | K::Sequence | K::Assign => last(),
            K::TypeAssertion => self
                .first(site)
                .and_then(|args| self.first(args))
                .map_or(Opaque, |target| self.infer(target)),
            K::ArrayType => Array(Rc::new(first())),
            K::TupleType | K::Array => self.array_literal(site),
            K::UnionType => Type::union(ast.children(id).map(|item| self.infer(site.at(item)))),
            K::LookupType => self.lookup_value(site, Parameter).unwrap_or(Opaque),
            K::GenericType => self.generic_type(site),
            K::ConditionalType => Conditional(site),
            K::IntersectionType => Intersection(
                ast.children(id)
                    .map(|item| self.infer(site.at(item)))
                    .collect(),
            ),
            K::Member | K::Subscript => self.access(site),
            K::Ternary => self.conditional_expression(site),
            K::NonNull => first().without_null(),
            K::Unary => match ast.operator(id) {
                "typeof" => Atom("string"),
                "!" | "delete" => Atom("boolean"),
                "+" => Atom("number"),
                "-" | "~" => unary_numeric(first()),
                "void" => Atom("undefined"),
                _ => Opaque,
            },
            K::Binary => self.binary(site),
            K::Call | K::New => self.call_result(site),
            K::Await => self.awaited(first()),
            K::This => self.this_type(site),
            _ => self.literal_or_declaration(site),
        }
    }

    pub(super) fn contextual_parameter(&self, site: Site) -> Option<Type<'a>> {
        let ast = self.ast(site);
        let params = ast.parent(site.id)?;
        let (function, index) = if ast.kind(params) == K::Arrow {
            (params, 0)
        } else {
            (
                ast.parent(params)?,
                ast.children(params).position(|id| id == site.id)?,
            )
        };
        if !ast.is(function, &[K::Arrow, K::Function]) {
            return None;
        }
        let container = ast.parent(function)?;
        let expected = match ast.kind(container) {
            K::Args => return self.callback_argument(site.at(function), container, index),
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
        let parameters = self.parameters(target);
        let param = *parameters.get(index)?;
        if ast.children(site.id).any(|id| ast.kind(id) == K::Rest)
            && !self
                .ast(target)
                .children(param.id)
                .any(|id| self.ast(target).kind(id) == K::Rest)
        {
            return Some(Tuple(
                parameters[index..]
                    .iter()
                    .map(|&item| self.infer(item))
                    .collect(),
            ));
        }
        Some(self.infer(param))
    }

    fn literal_or_declaration(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let id = site.id;
        match ast.kind(id) {
            K::Str | K::Template => ast
                .plain_string(id)
                .map_or(Atom("string"), |text| Literal("string", text)),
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
            K::Ident if ast.field_of(id) == F::Parameter => {
                self.contextual_parameter(site).unwrap_or(Opaque)
            }
            K::TypeParam => Parameter(site),
            K::ObjectType => self.object_type(site),
            K::Object | K::Interface => Shape(site),
            K::Class | K::ClassDecl | K::AbstractClassDecl => Class(site),
            K::Namespace | K::Module => Module(site),
            K::PropId if self.is_namespace(site) => Module(site),
            K::Method | K::MethodSig if ast.token(id, "get").is_some() => self.returns(site),
            K::Method | K::MethodSig if ast.token(id, "set").is_some() => self
                .parameters(site)
                .first()
                .map_or(Opaque, |&value| self.infer(value)),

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
            K::ImportType | K::ImportRequire | K::NamespaceExport => {
                self.module_binding(site).map_or(Opaque, Module)
            }
            K::ExportSpecifier => self
                .forwarded(site)
                .map_or(Opaque, |target| target.infer(self)),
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
                        .map_or(Opaque, |target| target.infer_type(self));
                }
                self.property(&ty, ast.text(key)).unwrap_or(Opaque)
            }
            K::ImportSpecifier | K::ImportClause | K::NamespaceImport => {
                let Some((module, name)) = self.imported(site) else {
                    return Atom("any");
                };
                if name == "*" {
                    Module(module)
                } else {
                    self.exported(module, name)
                        .map_or(Opaque, |export| export.infer(self))
                }
            }

            _ => Opaque,
        }
    }

    fn reference(&self, site: Site) -> Type<'a> {
        if let Some(decl) = self.declaration(site) {
            if let Some(ty) = self.imported_reference(site, decl) {
                return ty;
            }
            let ast = self.ast(decl);
            if ast.kind(decl.id) == K::ForIn && ast.token(decl.id, "of").is_some() {
                return self.assigned_element(site, decl.id).unwrap_or(Opaque);
            }
            let ty = self.infer(decl);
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
            "window" | "self" if self.options.browser => Window,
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
        let (key, ty) = self.pattern_narrowing(site, decl, ty);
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
        if matches!(ty, Atom("any")) {
            return ty;
        }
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
            let (receiver, optional) = self.receiver(site, object, &ty);
            let member = self.property(&receiver, name).unwrap_or(Opaque);
            if self.options.strict && ty.can_be_null() && optional {
                if !member.can_be_null() {
                    self.short_circuits.borrow_mut().insert(site);
                }
                return member.optional();
            }
            return member;
        }
        self.index_value(site, ty)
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
                (left, right) => numeric_result(op, left, right),
            },
            _ if is_arithmetic(op) => numeric_result(op, get(F::Left).wide(), get(F::Right).wide()),
            "||" | "??" | "&&" => {
                let left = get(F::Left);
                self.logical_result(op, left.clone(), get(F::Right), &left)
            }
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

pub(super) fn is_arithmetic(op: &str) -> bool {
    matches!(
        op,
        "*" | "/" | "-" | "%" | "**" | ">>" | "<<" | ">>>" | "^" | "&" | "|"
    )
}

fn unary_numeric(operand: Type) -> Type<'static> {
    let domain = |item: &Type| match item {
        Atom("bigint") | Literal("bigint", _) => Atom("bigint"),
        _ => Atom("number"),
    };
    match operand {
        Union(parts) => Type::alternatives(parts.iter().map(domain)),
        ty => domain(&ty),
    }
}

fn numeric_result(op: &str, left: Type, right: Type) -> Type<'static> {
    match (left, right) {
        (Atom("number"), Atom("number")) => Atom("number"),
        (Atom("bigint"), Atom("bigint")) if op != ">>>" => Atom("bigint"),
        _ => Opaque,
    }
}

/// Whether it is `a${b}` with a const assertion, whose literal type is not worked out.
fn is_constant_template(ast: &Ast, assertion: Id) -> bool {
    ast.children(assertion).count() == 1
        && ast.first(assertion).is_some_and(|value| {
            ast.kind(value) == K::Template && ast.plain_string(value).is_none()
        })
}
