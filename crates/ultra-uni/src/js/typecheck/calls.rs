use super::{
    F, Issue, K, Project, Site, Type, diagnostics::issue, project::namespaces::body_owner,
    types::function_member,
};
use Type::*;

#[derive(Clone, Copy)]
pub(super) struct Selection {
    signature: Site,
    ambiguous: bool,
}

#[derive(Default)]
struct Failures {
    arity: Option<Issue>,
    arguments: Option<Issue>,
    viable: usize,
}

impl<'a> Project<'a> {
    pub(super) fn call_result(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let Some(callee) = ast.callee(site.id) else {
            return Opaque;
        };
        if ast.property_name(callee) == Some("next")
            && let Some(object) = ast.field(callee, F::Object)
            && let Generator(yields) = self.infer(site.at(object))
        {
            return Iteration(yields);
        }
        if let Some(result) = self.array_call(site, callee) {
            return result;
        }
        let value = self.infer(site.at(callee));
        if matches!(value, Atom("any")) {
            return value;
        }
        if ast.kind(site.id) == K::New {
            return self.instance(value, Some(site)).unwrap_or(Opaque);
        }
        if let Some(function) = self.callable(&value) {
            return self.function_result(site, function);
        }
        match ast.text(callee) {
            "Number" | "parseInt" | "parseFloat" => Atom("number"),
            "String" => Atom("string"),
            "Boolean" | "isNaN" => Atom("boolean"),
            _ => Opaque,
        }
    }

    fn array_call(&self, site: Site, callee: usize) -> Option<Type<'a>> {
        let ast = self.ast(site);
        let name = ast.property_name(callee)?;
        if name == "from" {
            let element = self.array_from_source(site)?;
            let item = match ast.args(site.id).get(1) {
                Some(&callback) => self.returns(self.callable(&self.infer(site.at(callback)))?),
                None => element,
            };
            return Some(Array(std::rc::Rc::new(item)));
        }
        if !matches!(name, "pop" | "shift" | "slice") {
            return None;
        }
        let receiver = self.field(site.at(callee), F::Object)?;
        let Array(item) = self.infer(receiver) else {
            return None;
        };
        Some(match name {
            "slice" => Array(item),
            _ if self.options.strict => (*item).clone().optional(),
            _ => (*item).clone(),
        })
    }

    fn function_result(&self, site: Site, function: Site) -> Type<'a> {
        let selected = self.resolve_call(site, function);
        if selected.ambiguous {
            return Opaque;
        }
        let function = selected.signature;
        if let Some(indexed) = self.indexed_result(function, site, function) {
            return indexed;
        }
        let returns = self.returns(function);
        returns.substitute(|key| self.type_argument(function, site, key))
    }

    pub(super) fn this_type(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let mut class_value = false;
        for id in ast.near_ancestors(site.id) {
            if ast.is(
                id,
                &[K::Function, K::Generator, K::FunctionDecl, K::GeneratorDecl],
            ) {
                return self
                    .explicit_receiver(site.at(id))
                    .map_or(Opaque, |parameter| self.infer(parameter));
            }
            if ast.is(id, &[K::ClassDecl, K::Class, K::AbstractClassDecl]) {
                return if class_value {
                    Class(site.at(id))
                } else {
                    Shape(site.at(id))
                };
            }
            if ast.is(id, &[K::Method, K::Field]) {
                class_value = ast.token(id, "static").is_some();
            }
        }
        Opaque
    }

    pub(super) fn explicit_receiver(&self, function: Site) -> Option<Site> {
        let ast = self.ast(function);
        let params = ast.field(function.id, F::Parameters)?;
        let param = ast.first(params)?;
        (ast.kind(ast.field(param, F::Pattern)?) == K::This).then_some(function.at(param))
    }

    pub(super) fn instance(&self, value: Type<'a>, call: Option<Site>) -> Option<Type<'a>> {
        let (decl, args) = match &value {
            Class(decl) | Shape(decl) => (*decl, &[][..]),
            Applied(decl, args) => (*decl, args.as_ref()),
            _ => return None,
        };
        let signature = self.constructor(decl).map(|first| {
            let Some(site) = call else {
                return first;
            };
            self.resolved_signature(site, first)
        });
        if matches!(value, Class(_)) {
            return Some(self.constructed_class(decl, call));
        }
        let signature = signature?;
        let result = if call.is_none() {
            self.declared_instance(decl, signature)?
        } else {
            self.infer(self.annotation(signature)?)
        };
        Some(result.substitute(|key| {
            self.type_parameter_index(decl, key)
                .and_then(|i| args.get(i))
                .cloned()
                .or_else(|| call.map(|site| self.type_argument(signature, site, key)))
                .unwrap_or(Opaque)
        }))
    }

    fn declared_instance(&self, decl: Site, first: Site) -> Option<Type<'a>> {
        if let Some(prototype) = self
            .own_member(decl, "prototype", false)
            .filter(|ty| !ty.unknown())
        {
            return Some(prototype);
        }
        let result = self.annotation(first)?;
        let known = self.overloads(first).into_iter().all(|signature| {
            self.annotation(signature)
                .is_some_and(|ty| self.text(ty) == self.text(result))
        });
        known.then(|| self.infer(result))
    }

    fn constructed_class(&self, decl: Site, call: Option<Site>) -> Type<'a> {
        let Some(site) = call else { return Shape(decl) };
        let ast = self.ast(site);
        if let Some(args) = ast
            .children(site.id)
            .find(|&id| ast.kind(id) == K::TypeArgs)
        {
            Applied(
                decl,
                ast.children(args)
                    .map(|id| self.infer(site.at(id)))
                    .collect(),
            )
        } else if ast.args(site.id).is_empty()
            && let Some(applied) = self.default_instance(decl)
        {
            applied
        } else {
            Shape(decl)
        }
    }

    fn default_instance(&self, decl: Site) -> Option<Type<'a>> {
        let ast = self.ast(decl);
        let parameters = ast
            .children(decl.id)
            .find(|&id| ast.kind(id) == K::TypeParams)?;
        let mut arguments = Vec::new();
        for parameter in ast.children(parameters) {
            let value = ast.field(parameter, F::Value)?;
            arguments.push(self.infer(decl.at(ast.first(value)?)));
        }
        Some(Applied(decl, arguments.into()))
    }

    pub(super) fn parameters(&self, function: Site) -> Vec<Site> {
        let ast = self.ast(function);
        if let Some(params) = ast.field(function.id, F::Parameters) {
            return ast
                .children(params)
                .filter(|&id| {
                    ast.field(id, F::Pattern)
                        .is_none_or(|p| ast.kind(p) != K::This)
                })
                .map(|id| function.at(id))
                .collect();
        }
        self.field(function, F::Parameter).into_iter().collect()
    }

    pub(super) fn check_call(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let callee = ast.callee(site.id)?;
        let function = match self.infer(site.at(callee)) {
            Function(function) => function,
            Union(items)
                if self.options.strict
                    && ast.field(site.id, F::OptionalChain).is_none()
                    && !self
                        .inferences
                        .short_circuits
                        .borrow()
                        .contains(&site.at(callee))
                    && items.iter().any(|ty| matches!(ty, Atom("undefined")))
                    && items.iter().any(|ty| self.callable(ty).is_some()) =>
            {
                return Some(issue(
                    ast,
                    callee,
                    2722,
                    "Cannot invoke a function that may be undefined.".into(),
                ));
            }
            Shape(_) | Applied(_, _) | Class(_) if ast.kind(site.id) == K::New => {
                self.infer(site);
                return self.call_issue(site);
            }
            Atom("number" | "string" | "boolean" | "bigint")
            | Literal(_, _)
            | Array(_)
            | Tuple(_) => {
                return Some(issue(
                    ast,
                    callee,
                    2349,
                    "This expression is not callable.".into(),
                ));
            }
            other => self.callable(&other)?,
        };
        self.resolved_signature(site, function);
        self.call_issue(site)
    }

    fn call_issue(&self, site: Site) -> Option<Issue> {
        self.inferences
            .call_signatures
            .borrow_mut()
            .get_mut(&site)?
            .1
            .take()
    }

    pub(super) fn callable(&self, ty: &Type<'a>) -> Option<Site> {
        match ty {
            Function(function) => Some(*function),
            Shape(decl) | Applied(decl, _) => self.signatures(*decl, K::CallSig, None).next(),
            _ => None,
        }
    }

    /// Whether values of the type can be called, also where only a base says so, as in
    /// `interface Setter<T> extends Getter<T> {}` with `type Getter<T> = () => T`.
    pub(super) fn can_be_called(&self, ty: &Type<'a>) -> bool {
        if ty.unknown() || self.callable(ty).is_some() {
            return true;
        }
        match ty {
            Intersection(parts) => parts.iter().any(|part| self.can_be_called(part)),
            // A base that is not an object type, such as a function type, ends the walk early.
            Shape(owner) | Applied(owner, _) => {
                !self.visit_hierarchy(*owner, false, &mut |part, _| {
                    self.callable(&Shape(part)).is_none()
                })
            }
            _ => false,
        }
    }

    pub(super) fn constructor_compatible(
        &self,
        value: &Type<'a>,
        target: Site,
        compare: &mut impl FnMut(&Type<'a>, &Type<'a>) -> bool,
    ) -> bool {
        let Some(instance) = self.instance(value.clone(), None) else {
            return false;
        };
        if !compare(&instance, &Shape(target)) {
            return false;
        }
        let (Class(owner) | Shape(owner) | Applied(owner, _)) = value else {
            return false;
        };
        if self.ast(*owner).kind(owner.id) == K::AbstractClassDecl
            && self.ast(target).kind(target.id) != K::AbstractClassDecl
        {
            return false;
        }
        let Some(source) = self.constructor(*owner) else {
            return true;
        };
        let required = self
            .constructor(target)
            .map(|ctor| self.parameters(ctor))
            .unwrap_or_default();
        let actual = self.parameters(source);
        for (index, param) in actual.iter().enumerate() {
            let ast = self.ast(*param);
            if ast.children(param.id).any(|id| ast.kind(id) == K::Rest) {
                return true;
            }
            let Some(&input) = required.get(index) else {
                return ast.kind(param.id) == K::OptionalParam
                    || ast.field(param.id, F::Value).is_some();
            };
            if self
                .ast(input)
                .children(input.id)
                .any(|id| self.ast(input).kind(id) == K::Rest)
            {
                return true;
            }
            if !compare(&self.infer(input), &self.infer(*param)) {
                return false;
            }
        }
        true
    }

    fn constructor(&self, decl: Site) -> Option<Site> {
        self.signatures(decl, K::ConstructSig, None).next()
    }

    pub(super) fn resolved_signature(&self, site: Site, function: Site) -> Site {
        self.resolve_call(site, function).signature
    }

    fn resolve_call(&self, site: Site, function: Site) -> Selection {
        let cache = &self.inferences.call_signatures;
        if let Some(&(selected, _)) = cache.borrow().get(&site) {
            return selected;
        }
        let (selected, issue) = self.select_signature(site, function);
        cache.borrow_mut().insert(site, (selected, issue));
        selected
    }

    fn select_signature(&self, site: Site, function: Site) -> (Selection, Option<Issue>) {
        let ast = self.ast(site);
        let args = ast.args(site.id);
        let unchecked = args.iter().any(|&id| ast.kind(id) == K::Spread)
            || ast
                .field(site.id, F::Arguments)
                .is_some_and(|id| ast.kind(id) == K::Template);
        let signatures = self.overloads(function);
        let overloaded = signatures.len() > 1;
        let mut selected = unchecked.then_some(function);
        let mut ambiguous = (!overloaded || ast.kind(site.id) == K::New).then_some(false);
        let mut first_result = None;
        let mut failures = Failures::default();
        let mut matched = unchecked;
        let unknown = ambiguous.is_none()
            && args
                .iter()
                .any(|&arg| self.infer(site.at(arg)).choices().iter().any(Type::unknown));
        for candidate in signatures {
            if selected.is_some() && ambiguous.is_some() {
                break;
            }
            if let Some(problem) = self.check_arguments(site, candidate, &args) {
                failures.record(problem);
                continue;
            }
            matched = true;
            if selected.is_none() && !(overloaded && self.breaks_constraint(site, candidate, &args))
            {
                selected = Some(candidate);
            }
            ambiguous = ambiguous.or_else(|| {
                self.compare_returns(candidate, args.len(), unknown, &mut first_result)
            });
        }
        let choice = Selection {
            signature: selected.unwrap_or(function),
            ambiguous: ambiguous.unwrap_or(false),
        };
        let issue = if matched {
            None
        } else {
            failures.issue(overloaded)
        };
        (choice, issue)
    }

    fn compare_returns(
        &self,
        candidate: Site,
        count: usize,
        unknown: bool,
        first: &mut Option<Type<'a>>,
    ) -> Option<bool> {
        let uncertain = unknown
            || self
                .parameters(candidate)
                .into_iter()
                .take(count)
                .any(|param| {
                    self.infer(param)
                        .choices()
                        .iter()
                        .any(|part| matches!(part, Opaque))
                });
        if let Some(previous) = first {
            if !self.returns(candidate).same_evidence(previous) {
                return Some(true);
            }
        } else if uncertain {
            *first = Some(self.returns(candidate));
        }
        (!uncertain).then_some(false)
    }

    pub(super) fn overloads(&self, function: Site) -> Vec<Site> {
        if let Some(signatures) = self.member_signatures(function) {
            return signatures;
        }
        let parts = self.shared_functions(function);
        if parts.is_empty() {
            return self.adjacent_overloads(function);
        }
        (parts.into_iter())
            .flat_map(|part| self.adjacent_overloads(part))
            .collect()
    }

    /// The first function of the name in each part of the namespace around it that has one, if the
    /// namespace has several parts.
    fn shared_functions(&self, function: Site) -> Vec<Site> {
        let ast = self.ast(function);
        let owner = (ast.ancestors(function.id))
            .find(|&id| !ast.is(id, &[K::ExportStatement, K::Ambient, K::Block]))
            .filter(|&id| ast.is(id, &[K::Namespace, K::Module]));
        let (Some(owner), Some(name)) = (owner, self.field(function, F::Name)) else {
            return Vec::new();
        };
        if !self.is_visible(function) {
            return Vec::new();
        }
        let mut parts: Vec<_> = (self.fragments(function.at(body_owner(ast, owner)))).collect();
        if parts.len() == 1 {
            return Vec::new();
        }
        parts.reverse();
        (parts.into_iter())
            .filter_map(|part| self.visible_function(part, self.text(name)))
            .collect()
    }

    fn adjacent_overloads(&self, function: Site) -> Vec<Site> {
        let ast = self.ast(function);
        if !ast.is(
            function.id,
            &[K::FunctionSig, K::FunctionDecl, K::MethodSig, K::Method],
        ) {
            return vec![function];
        }
        let Some(name) = ast.field(function.id, F::Name) else {
            return vec![function];
        };
        const WRAPPERS: [K; 2] = [K::ExportStatement, K::Ambient];
        let outer = (ast.ancestors(function.id))
            .take_while(|&id| ast.is(id, &WRAPPERS))
            .last()
            .unwrap_or(function.id);
        let signature = |index| {
            let mut id = index;
            while ast.is(id, &WRAPPERS) {
                id = ast.first(id)?;
            }
            (ast.is(id, &[K::MethodSig, K::FunctionSig])
                && ast.token(id, "static").is_some() == ast.token(function.id, "static").is_some()
                && ast
                    .field(id, F::Name)
                    .is_some_and(|other| ast.text(name) == ast.text(other)))
            .then_some(function.at(id))
        };
        let mut results = Vec::new();
        let mut at = outer;
        while let Some(previous) = std::iter::successors(ast.previous(at), |&id| ast.previous(id))
            .find(|&id| ast.nodes[id].named)
            && let Some(item) = signature(previous)
        {
            results.push(item);
            at = previous;
        }
        results.reverse();
        let mut next = Some(outer);
        while let Some(index) = next
            && let Some(item) = signature(index)
        {
            results.push(item);
            next = std::iter::successors(ast.next(index), |&id| ast.next(id))
                .find(|&id| ast.nodes[id].named);
        }
        if results.is_empty() {
            results.push(function)
        }
        results
    }

    fn member_signatures(&self, function: Site) -> Option<Vec<Site>> {
        let ast = self.ast(function);
        let body = ast.parent(function.id)?;
        let owner = ast.parent(body).filter(|&id| ast.kind(id) == K::Interface);
        let kind = ast.kind(function.id);
        let name = match kind {
            K::MethodSig if owner.is_some() => Some(self.member_name(function)?),
            K::CallSig | K::ConstructSig => None,
            _ => return None,
        };
        Some(
            self.signatures(function.at(owner.unwrap_or(body)), kind, name)
                .collect(),
        )
    }

    fn signatures(
        &self,
        owner: Site,
        kind: K,
        name: Option<&'a str>,
    ) -> impl Iterator<Item = Site> + '_ {
        self.fragments(owner).flat_map(move |fragment| {
            let ast = self.ast(fragment);
            let body = ast.field(fragment.id, F::Body).unwrap_or(fragment.id);
            ast.children(body)
                .map(move |id| fragment.at(id))
                .filter(move |&member| {
                    (ast.kind(member.id) == kind
                        && name.is_none_or(|key| self.member_name(member) == Some(key)))
                        || kind == K::ConstructSig && self.class_constructor(member)
                })
        })
    }

    fn check_arguments(&self, site: Site, function: Site, args: &[usize]) -> Option<Issue> {
        let ast = self.ast(site);
        let params = self.parameters(function);
        let signature = self.ast(function);
        let rest = params.last().is_some_and(|p| {
            signature
                .children(p.id)
                .any(|id| signature.kind(id) == K::Rest)
        });
        let min = self.minimum_arguments(site, function, &params, args.len(), rest);
        if args.len() < min || !rest && args.len() > params.len() {
            let mut problem = issue(
                ast,
                ast.callee(site.id)?,
                2554,
                format!(
                    "Expected {} arguments, received {}.",
                    params.len(),
                    args.len()
                ),
            );
            if let (Some(&extra), Some(&last)) = (args.get(params.len()), args.last()) {
                problem.range = ast.range(extra).start..ast.range(last).end;
            }
            return Some(problem);
        }
        for (i, &arg) in args.iter().enumerate() {
            let expected = self.parameter_type(site, function, &params, i, rest)?;
            if let Some(problem) = self.extra_property(site.at(arg), &expected) {
                return Some(problem);
            }
            let actual = self.infer(site.at(arg));
            if !self.compatible(&actual, &expected) {
                return Some(issue(
                    ast,
                    arg,
                    2345,
                    format!(
                        "Argument of type '{}' cannot be passed to a parameter of type '{}'.",
                        actual.label(self),
                        expected.label(self)
                    ),
                ));
            }
        }
        None
    }

    /// Whether an argument is no value of the constraint on the type parameter that takes it.
    fn breaks_constraint(&self, site: Site, function: Site, args: &[usize]) -> bool {
        let params = self.parameters(function);
        params.iter().zip(args).any(|(&param, &arg)| {
            let expected = self.infer(param);
            let parts = match &expected {
                Intersection(parts) => parts.as_ref(),
                ty => std::slice::from_ref(ty),
            };
            parts.iter().any(|part| {
                matches!(part, Parameter(key) if self
                    .constraint(*key)
                    .is_some_and(|bound| !self.meets_constraint(site.at(arg), &bound)))
            })
        })
    }

    fn meets_constraint(&self, argument: Site, bound: &Type<'a>) -> bool {
        let ast = self.ast(argument);
        // The members that a function may lack are only known where nothing can be added to it.
        if ast.is(ast.peel(argument.id), &[K::Arrow, K::Function])
            && let Shape(owner) | Applied(owner, _) = bound
            && let Some(members) = self.structural_members(*owner)
        {
            return (members.iter())
                .all(|&(name, optional)| optional || function_member(name).is_some());
        }
        self.compatible(&self.infer(argument), bound)
    }

    fn minimum_arguments(
        &self,
        site: Site,
        function: Site,
        params: &[Site],
        supplied: usize,
        rest: bool,
    ) -> usize {
        let signature = self.ast(function);
        params
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, param)| {
                if signature.kind(param.id) == K::OptionalParam
                    || signature.field(param.id, F::Value).is_some()
                    || (rest && i + 1 == params.len())
                {
                    return None;
                }
                if i >= supplied
                    && self
                        .parameter_type(site, function, params, i, rest)
                        .is_some_and(|ty| {
                            ty.accepts_void() || self.may_stand_for_void(function, &ty)
                        })
                {
                    return None;
                }
                Some(i + 1)
            })
            .unwrap_or(0)
    }

    /// Whether `T` of a function around `function` is in `ty`, as in the `resolve` that an own
    /// `withResolvers<void>()` returns.
    fn may_stand_for_void(&self, function: Site, ty: &Type<'a>) -> bool {
        ty.choices().iter().any(|part| {
            matches!(part, Type::Parameter(id) if self.type_parameter_index(function, *id).is_none())
        })
    }

    fn parameter_type(
        &self,
        site: Site,
        function: Site,
        params: &[Site],
        i: usize,
        rest: bool,
    ) -> Option<Type<'a>> {
        let ast = self.ast(site);
        let position = i.min(params.len().checked_sub(1)?);
        let param = params[position];
        let mut expected = self.infer(param);
        if self.field(param, F::Value).is_some() {
            expected = expected.optional();
        }
        if rest && position + 1 == params.len() {
            expected = if let Array(item) = expected {
                (*item).clone()
            } else {
                Opaque
            };
        }
        let explicit = ast.children(site.id).any(|id| ast.kind(id) == K::TypeArgs);
        Some(expected.substitute(|key| {
            if explicit {
                self.type_argument(function, site, key)
            } else {
                self.receiver_type_argument(site, key)
                    .unwrap_or(Parameter(key))
            }
        }))
    }
}

impl Failures {
    fn record(&mut self, problem: Issue) {
        if problem.code == 2554 {
            self.arity.get_or_insert(problem);
        } else {
            self.viable += 1;
            self.arguments.get_or_insert(problem);
        }
    }

    fn issue(self, overloaded: bool) -> Option<Issue> {
        let mut problem = self.arguments.or(self.arity)?;
        if overloaded && self.viable != 1 {
            problem.code = 2769;
            problem.message = "No overload matches this call.".into();
        }
        Some(problem)
    }
}
