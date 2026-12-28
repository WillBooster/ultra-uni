use super::{F, K, Project, Site, Type};
use crate::js::{Ast, Id};
use Type::*;
use std::rc::Rc;

impl<'a> Project<'a> {
    pub(super) fn generic_type(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let Some(name) = ast.first(site.id) else {
            return Opaque;
        };
        let Some(args) = ast
            .children(site.id)
            .find(|&id| ast.kind(id) == K::TypeArgs)
        else {
            return Opaque;
        };
        let mut types = ast.children(args).map(|id| self.infer(site.at(id)));
        match ast.text(name) {
            "NoInfer" => types.next().unwrap_or(Opaque),
            "IteratorResult" => Iteration(Rc::new([
                types.next().unwrap_or(Opaque),
                types.next().unwrap_or(Opaque),
            ])),
            "Generator" | "AsyncGenerator" | "Iterator" | "AsyncIterator" => Generator(Rc::new([
                types.next().unwrap_or(Opaque),
                types.next().unwrap_or(Opaque),
            ])),
            "Record" => match types.next() {
                Some(Atom("string")) => Dictionary(Rc::new(types.next().unwrap_or(Opaque))),
                _ => Opaque,
            },
            "Array" | "ReadonlyArray" => Array(Rc::new(types.next().unwrap_or(Opaque))),
            "Promise" => Promise(Rc::new(types.next().unwrap_or(Opaque))),
            "PromiseLike" => PromiseLike(Rc::new(types.next().unwrap_or(Opaque))),
            _ => self.specialize(
                self.infer(site.at(name)),
                &types.collect::<Vec<_>>(),
                0,
                &mut 256,
            ),
        }
    }

    fn specialize(
        &self,
        ty: Type<'a>,
        args: &[Type<'a>],
        depth: usize,
        budget: &mut usize,
    ) -> Type<'a> {
        if depth > 24 || *budget == 0 {
            return Opaque;
        }
        *budget -= 1;
        match ty {
            Shape(decl) => Applied(
                decl,
                self.complete_arguments(decl, args)
                    .unwrap_or_else(|| args.to_vec())
                    .into(),
            ),
            Intersection(parts) => Intersection(
                parts
                    .iter()
                    .map(|part| match part {
                        Parameter(param) => self
                            .alias_argument(*param, args)
                            .unwrap_or_else(|| part.clone()),
                        _ => self.specialize(part.clone(), args, depth + 1, budget),
                    })
                    .collect(),
            ),
            Conditional(test) => self
                .conditional(test, args, depth + 1, budget)
                .unwrap_or(Opaque),
            _ => ty,
        }
    }

    /// The type that the name of a generic type stands for without arguments.
    pub(super) fn with_default_arguments(&self, ty: Type<'a>) -> Type<'a> {
        match ty {
            Shape(decl) => match self.complete_arguments(decl, &[]) {
                Some(args) if !args.is_empty() => Applied(decl, args.into()),
                _ => ty,
            },
            _ => ty,
        }
    }

    /// The arguments followed by the defaults of the other type parameters, if all have one.
    fn complete_arguments(&self, declaration: Site, args: &[Type<'a>]) -> Option<Vec<Type<'a>>> {
        let mut complete = args.to_vec();
        for parameter in self.type_parameters(declaration).skip(args.len()) {
            let default = self.first(self.field(parameter, F::Value)?)?;
            let ty = self.infer(default).substitute(|key| {
                self.type_parameter_index(declaration, key)
                    .and_then(|index| complete.get(index).cloned())
                    .unwrap_or(Opaque)
            });
            complete.push(ty);
        }
        Some(complete)
    }

    fn alias_argument(&self, param: Site, args: &[Type<'a>]) -> Option<Type<'a>> {
        let ast = self.ast(param);
        if !matches!(self.constraint(param)?, Shape(_) | Applied(_, _)) {
            return None;
        }
        let alias = ast
            .near_ancestors(param.id)
            .find(|&id| ast.kind(id) == K::TypeAlias)?;
        args.get(self.type_parameter_index(param.at(alias), param)?)
            .cloned()
    }

    fn conditional(
        &self,
        test: Site,
        args: &[Type<'a>],
        depth: usize,
        budget: &mut usize,
    ) -> Option<Type<'a>> {
        if args.len() > 128 {
            return None;
        }
        let (alias, checked, parameter) = self.conditional_subject(test, args)?;
        let right = self.infer(self.field(test, F::Right)?);
        let mut bindings = args.to_vec();
        let mut results = Vec::new();
        let choices = match &checked {
            Union(parts) if parameter.is_some() => parts.as_ref(),
            other => std::slice::from_ref(other),
        };
        for item in choices {
            if *budget == 0 || item.unknown() {
                return None;
            }
            if let Some(index) = parameter {
                *bindings.get_mut(index)? = item.clone();
            }
            let target = self.conditional_operand(alias, &right, &bindings)?;
            let branch = if self.compatible(item, &target) {
                F::Consequence
            } else {
                F::Alternative
            };
            let value = self.infer(self.field(test, branch)?);
            let selected = self.bind_alias(alias, &value, &bindings);
            results.push(self.specialize(selected, &bindings, depth, budget));
        }
        Some(Type::alternatives(results))
    }

    fn conditional_subject(
        &self,
        test: Site,
        args: &[Type<'a>],
    ) -> Option<(Site, Type<'a>, Option<usize>)> {
        let ast = self.ast(test);
        let alias = test.at(ast
            .near_ancestors(test.id)
            .find(|&id| ast.kind(id) == K::TypeAlias)?);
        let subject = self.field(test, F::Left)?;
        let left = self.infer(subject);
        // What a type parameter of a function stands for decides, not its constraint.
        if matches!(self.bind_alias(alias, &left, args), Parameter(_)) {
            return None;
        }
        let checked = self.conditional_operand(alias, &left, args)?;
        let parameter = match left {
            Parameter(key) if ast.kind(subject.id) == K::TypeId => {
                self.type_parameter_index(alias, key)
            }
            _ => None,
        };
        Some((alias, checked, parameter))
    }

    fn conditional_operand(
        &self,
        alias: Site,
        ty: &Type<'a>,
        args: &[Type<'a>],
    ) -> Option<Type<'a>> {
        let resolved = self.bind_alias(alias, ty, args);
        let value = if let Parameter(key) = resolved {
            self.constraint(key)?
        } else {
            resolved
        };
        if value.unknown()
            || matches!(&value, Union(items) | Tuple(items) | Intersection(items) if items.iter().any(Type::unknown))
        {
            return None;
        }
        Some(value)
    }

    fn bind_alias(&self, alias: Site, ty: &Type<'a>, args: &[Type<'a>]) -> Type<'a> {
        ty.substitute(|key| {
            self.type_parameter_index(alias, key)
                .and_then(|i| args.get(i))
                .cloned()
                .unwrap_or(Parameter(key))
        })
    }

    pub(super) fn constraint(&self, parameter: Site) -> Option<Type<'a>> {
        let ast = self.ast(parameter);
        let bound = ast
            .children(parameter.id)
            .find(|&id| ast.kind(id) == K::Constraint)?;
        let ty = self.infer(self.first(parameter.at(bound))?);
        Some(if self.options.strict {
            ty
        } else {
            ty.without_null()
        })
    }

    pub(super) fn object_type(&self, owner: Site) -> Type<'a> {
        let Some(clause) = self.mapped_clause(owner) else {
            return Shape(owner);
        };
        match self.mapped_keys(clause) {
            Some((source, None)) => source,
            Some((_, Some(_))) => Shape(owner),
            None => Opaque,
        }
    }

    pub(super) fn mapped_clause(&self, owner: Site) -> Option<Site> {
        let ast = self.ast(owner);
        if ast.kind(owner.id) != K::ObjectType {
            return None;
        }
        let signature = ast
            .children(owner.id)
            .find(|&id| ast.kind(id) == K::IndexSig)?;
        ast.children(signature)
            .find(|&id| ast.kind(id) == K::MappedClause)
            .map(|id| owner.at(id))
    }

    pub(super) fn mapped_keys(&self, site: Site) -> Option<(Type<'a>, Option<&'a str>)> {
        let ast = self.ast(site);
        let clause = site.id;
        let signature = ast.parent(clause)?;
        let variable = ast.field(clause, F::Name)?;
        let keys = ast.field(clause, F::Type)?;
        ast.token(keys, "keyof")?;
        let source = ast.first(keys)?;
        let target = ast.field(signature, F::Type)?;
        if ast.kind(target) != K::TypeAnnotation {
            return None;
        }
        let projection = ast.first(target)?;
        if ast.kind(projection) != K::LookupType
            || !ast.same(ast.first(projection)?, source)
            || ast.text(ast.children(projection).nth(1)?) != ast.text(variable)
        {
            return None;
        }
        let excluded = if let Some(alias) = ast.field(clause, F::Alias) {
            if ast.kind(alias) != K::ConditionalType
                || ast.text(ast.field(alias, F::Left)?) != ast.text(variable)
                || ast.text(ast.field(alias, F::Consequence)?) != "never"
                || ast.text(ast.field(alias, F::Alternative)?) != ast.text(variable)
            {
                return None;
            }
            Some(ast.plain_string(ast.first(ast.field(alias, F::Right)?)?)?)
        } else {
            None
        };
        Some((self.infer(site.at(source)), excluded))
    }

    pub(super) fn callback_argument(
        &self,
        callback: Site,
        args: super::Id,
        (parameter, position): (Site, usize),
    ) -> Option<Type<'a>> {
        let ast = self.ast(callback);
        let call = callback.at(ast.parent(args)?);
        let callee = call.at(ast.callee(call.id)?);
        if ast.children(args).nth(1) == Some(callback.id)
            && let Some(element) = self.array_from_source(call)
        {
            return match position {
                0 => Some(element),
                1 => Some(Atom("number")),
                _ => None,
            };
        }
        if ast.first(args) == Some(callback.id)
            && matches!(
                ast.property_name(callee.id),
                Some("forEach" | "map" | "filter" | "some" | "every" | "find" | "findIndex")
            )
            && let Some(source) = self.field(callee, F::Object)
            && let Array(item) = self.infer(source)
        {
            return match position {
                0 => Some((*item).clone()),
                1 => Some(Atom("number")),
                2 => Some(Array(item)),
                _ => None,
            };
        }
        let target = self.callable(&self.infer(callee))?;
        let function = self.resolved_signature(call, target);
        let index = ast.children(args).position(|arg| arg == callback.id)?;
        let listener = *self.parameters(function).get(index)?;
        let signature = self.callable(&self.infer(listener))?;
        (self.parameters(signature).get(position))
            .and_then(|&value| self.indexed_result(function, call, value))
            .or_else(|| self.supplied_parameter(signature, position, parameter))
    }

    pub(super) fn indexed_result(
        &self,
        function: Site,
        call: Site,
        owner: Site,
    ) -> Option<Type<'a>> {
        let annotation = self.annotation(owner)?;
        let lookup = self.first(annotation)?;
        let ast = self.ast(lookup);
        if ast.kind(lookup.id) != K::LookupType {
            return None;
        }
        self.lookup_value(lookup, |id| self.type_argument(function, call, id))
    }

    pub(super) fn lookup_value(
        &self,
        lookup: Site,
        argument: impl FnOnce(Site) -> Type<'a>,
    ) -> Option<Type<'a>> {
        let target = self.infer(self.first(lookup)?);
        let key = lookup.at(self.ast(lookup).children(lookup.id).nth(1)?);
        let key = match self.infer(key) {
            Parameter(id) => argument(id),
            other => other,
        };
        let Literal("string", name) = key else {
            return None;
        };
        if matches!(target, Opaque | Atom("any")) {
            return Some(Atom("any"));
        }
        self.property(&target, name)
    }

    pub(super) fn type_argument(&self, function: Site, call: Site, key: Site) -> Type<'a> {
        let ast = self.ast(call);
        if let Some(args) = ast
            .children(call.id)
            .find(|&id| ast.kind(id) == K::TypeArgs)
            && let Some(index) = self.type_parameter_index(function, key)
            && let Some(arg) = ast.children(args).nth(index)
        {
            return self.infer(call.at(arg));
        }
        if let Some(bound) = self.receiver_type_argument(call, key) {
            return bound;
        }
        self.parameters(function)
            .into_iter()
            .zip(ast.args(call.id))
            .find_map(|(parameter, arg)| {
                let argument = call.at(arg);
                let value = self.infer(argument);
                let value = if self.keeps_literals(function, key) {
                    value
                } else {
                    self.expected_argument(call, argument, value)
                };
                self.inferred_argument(self.infer(parameter), value, key)
            })
            .unwrap_or(Opaque)
    }

    /// The type of an argument, without its literals unless what surrounds the call expects them.
    fn expected_argument(&self, call: Site, argument: Site, value: Type<'a>) -> Type<'a> {
        let widened = self.widened_argument(argument, value.clone());
        if widened.same_evidence(&value) {
            return value;
        }
        match self.has_expected_type(call) {
            Some(true) => value,
            Some(false) => widened,
            None => Opaque,
        }
    }

    /// Whether an annotation says what type the value has, or `None` if that takes more than a look
    /// at what surrounds it.
    pub(super) fn has_expected_type(&self, site: Site) -> Option<bool> {
        let ast = self.ast(site);
        let mut value = site.id;
        let mut path = ast.near_ancestors(site.id);
        while let Some(owner) = path.next() {
            let mut function = ast.is_function(owner).then_some(owner);
            if function.is_none() {
                match expectation(ast, owner, value) {
                    Expectation::Outer => {}
                    Expectation::Known(answer) => return Some(answer),
                    Expectation::Unknown => return None,
                    Expectation::Result => function = path.find(|&id| ast.is_function(id)),
                }
            }
            if let Some(function) = function {
                if self.annotation(site.at(function)).is_some() {
                    return Some(true);
                }
                if ast.is(function, &[K::FunctionDecl, K::GeneratorDecl])
                    || ast.parent_kind(function) == K::ClassBody
                {
                    return Some(false);
                }
            }
            value = function.unwrap_or(owner);
        }
        None
    }

    /// Whether `T` stands for `1` rather than `number` after a call with `1`. It does not where the
    /// result only contains `T`, as in `<T>(value: T): Signal<T>`.
    fn keeps_literals(&self, function: Site, parameter: Site) -> bool {
        let holds_parameter = |ty: &Type<'a>| matches!(ty, Parameter(id) if *id == parameter);
        let is_result = self.annotation(function).is_none_or(|annotation| {
            (self.infer(annotation).choices().iter()).any(holds_parameter)
        });
        !self.is_unbounded(parameter) || is_result
    }

    /// Whether the type parameter has neither a constraint nor `const`.
    pub(super) fn is_unbounded(&self, parameter: Site) -> bool {
        let ast = self.ast(parameter);
        (ast.children(parameter.id)).all(|id| ast.kind(id) != K::Constraint)
            && ast.token(parameter.id, "const").is_none()
    }

    /// The type of an argument without its literals, unless an annotation declares them.
    fn widened_argument(&self, argument: Site, ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(argument);
        let id = ast.peel(argument.id);
        if ast.is(id, &[K::Ident, K::Member, K::Subscript, K::Call]) {
            let is_declared = self.declaration(argument.at(id)).is_none_or(|declaration| {
                self.ast(declaration).kind(declaration.id) != K::Declarator
                    || self.field(declaration, F::Type).is_some()
            });
            if is_declared {
                return ty;
            }
        }
        match ty {
            Tuple(items) => Array(Rc::new(Type::union(items.iter().map(Type::wide)))),
            ty => self.mutable_initializer(argument, ty, 0),
        }
    }

    fn inferred_argument(
        &self,
        parameter: Type<'a>,
        value: Type<'a>,
        key: Site,
    ) -> Option<Type<'a>> {
        let matches_key = |item: &Type<'a>| matches!(item,Parameter(id) if *id==key);
        match (parameter, value) {
            (Parameter(id), ty) if id == key => Some(ty),
            (Array(item), ty) if matches_key(&item) => Some(match ty {
                Array(element) => (*element).clone(),
                Tuple(items) => Type::union(items.iter().cloned()),
                _ => Opaque,
            }),
            (Applied(a, params), Applied(b, values)) if a == b => {
                let index = params.iter().position(matches_key)?;
                Some(values.get(index).cloned().unwrap_or(Opaque))
            }
            (Shape(owner), value) => self.property_argument(owner, &value, key),
            _ => None,
        }
    }

    fn property_argument(&self, owner: Site, value: &Type<'a>, key: Site) -> Option<Type<'a>> {
        let ast = self.ast(owner);
        if !ast.is(owner.id, &[K::ObjectType, K::Interface]) {
            return None;
        }
        let body = ast.field(owner.id, F::Body).unwrap_or(owner.id);
        let mut found = None;
        for (index, member) in ast.children(body).enumerate() {
            if index >= 64 {
                return None;
            }
            if ast.kind(member) != K::PropertySignature
                || !matches!(self.infer(owner.at(member)), Parameter(id) if id==key)
            {
                continue;
            }
            let name = self.member_name(owner.at(member))?;
            let next = self.property(value, name)?;
            if found.is_some() {
                return None;
            }
            found = Some(next);
        }
        found
    }

    pub(super) fn receiver_type_argument(&self, call: Site, key: Site) -> Option<Type<'a>> {
        let ast = self.ast(call);
        let callee = ast.callee(call.id)?;
        let receiver = ast.field(callee, F::Object)?;
        let Applied(decl, args) = self.infer(call.at(receiver)) else {
            return None;
        };
        args.get(self.type_parameter_index(decl, key)?).cloned()
    }

    pub(super) fn type_parameter_index(&self, declaration: Site, parameter: Site) -> Option<usize> {
        if declaration.file != parameter.file {
            return None;
        }
        self.type_parameters(declaration)
            .position(|item| item == parameter)
    }

    fn type_parameters(&self, declaration: Site) -> impl Iterator<Item = Site> + use<'_, 'a> {
        let ast = self.ast(declaration);
        let owner = match ast.parent(declaration.id) {
            Some(alias) if ast.kind(alias) == K::TypeAlias => alias,
            _ => declaration.id,
        };
        (ast.children(owner))
            .find(|&child| ast.kind(child) == K::TypeParams)
            .into_iter()
            .flat_map(move |parameters| ast.children(parameters))
            .map(move |id| declaration.at(id))
    }
}

impl<'a> Type<'a> {
    pub(super) fn substitute(&self, argument: impl Fn(Site) -> Self) -> Self {
        self.resolve_parameters(&argument, &mut 256, 0)
    }

    fn resolve_parameters(
        &self,
        argument: &dyn Fn(Site) -> Self,
        budget: &mut usize,
        depth: usize,
    ) -> Self {
        if *budget == 0 || depth >= 24 {
            return Opaque;
        }
        *budget -= 1;
        let mut resolve = |ty: &Self| ty.resolve_parameters(argument, budget, depth + 1);
        match self {
            Parameter(site) => argument(*site),
            Applied(site, args) => Applied(*site, args.iter().map(resolve).collect()),
            Array(item) => Array(Rc::new(resolve(item))),
            Dictionary(item) => Dictionary(Rc::new(resolve(item))),
            Promise(item) => Promise(Rc::new(resolve(item))),
            PromiseLike(item) => PromiseLike(Rc::new(resolve(item))),
            Tuple(items) => Tuple(items.iter().map(resolve).collect()),
            Union(items) => Self::union(items.iter().map(resolve)),
            Iteration(args) => Iteration(Rc::new([resolve(&args[0]), resolve(&args[1])])),
            Generator(args) => Generator(Rc::new([resolve(&args[0]), resolve(&args[1])])),
            _ => self.clone(),
        }
    }
}

/// What a node says about the type that is expected of a value in it.
enum Expectation {
    /// The same as what surrounds the node.
    Outer,
    /// The value is what the function around it returns.
    Result,
    Known(bool),
    Unknown,
}

fn expectation(ast: &Ast, owner: Id, value: Id) -> Expectation {
    match ast.kind(owner) {
        K::Paren | K::Ternary | K::NonNull | K::Await | K::Object | K::Pair | K::Array => {
            Expectation::Outer
        }
        K::Return => Expectation::Result,
        K::Declarator | K::Field => Expectation::Known(ast.field(owner, F::Type).is_some()),
        K::RequiredParam | K::OptionalParam if ast.field(owner, F::Type).is_some() => {
            Expectation::Known(true)
        }
        K::AsExpr | K::Satisfies | K::TypeAssertion => Expectation::Known(true),
        K::ExpressionStatement | K::ExportStatement => Expectation::Known(false),
        K::Member | K::Subscript if ast.field(owner, F::Object) == Some(value) => {
            Expectation::Known(false)
        }
        K::Call if ast.callee(owner) == Some(value) => Expectation::Known(false),
        _ => Expectation::Unknown,
    }
}
