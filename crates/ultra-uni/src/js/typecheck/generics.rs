use super::{F, K, Project, Site, Type};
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
            Shape(decl) => Applied(decl, args.to_vec().into()),
            Intersection(parts) => Intersection(
                parts
                    .iter()
                    .cloned()
                    .map(|part| self.specialize(part, args, depth + 1, budget))
                    .collect(),
            ),
            Conditional(test) => self
                .conditional(test, args, depth + 1, budget)
                .unwrap_or(Opaque),
            _ => ty,
        }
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
            || matches!(&value,Union(items)|Tuple(items) if items.iter().any(Type::unknown))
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
        for (parameter, arg) in self.parameters(function).into_iter().zip(ast.args(call.id)) {
            let actual = self.infer(call.at(arg));
            match (self.infer(parameter), actual) {
                (Parameter(id), ty) if id == key => return ty,
                (Array(item), ty) if matches!(item.as_ref(),Parameter(id) if *id==key) => {
                    return match ty {
                        Array(element) => (*element).clone(),
                        Tuple(items) => Type::union(items.iter().cloned()),
                        _ => Opaque,
                    };
                }
                (Applied(a, params), Applied(b, values)) if a == b => {
                    if let Some(index) = params
                        .iter()
                        .position(|item| matches!(item,Parameter(id) if *id==key))
                    {
                        return values.get(index).cloned().unwrap_or(Opaque);
                    }
                }
                _ => {}
            }
        }
        Opaque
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
        let ast = self.ast(declaration);
        let mut id = declaration.id;
        if ast.parent_kind(id) == K::TypeAlias {
            id = ast.parent(id)?;
        }
        let parameters = ast
            .children(id)
            .find(|&child| ast.kind(child) == K::TypeParams)?;
        ast.children(parameters)
            .position(|item| item == parameter.id)
    }
}

impl<'a> Type<'a> {
    pub(super) fn substitute(&self, argument: impl Fn(Site) -> Self) -> Self {
        self.resolve_parameters(&argument, &mut 256, 0)
    }

    fn resolve_parameters(
        &self,
        argument: &impl Fn(Site) -> Self,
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
