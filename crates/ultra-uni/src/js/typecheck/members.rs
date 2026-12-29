use std::{cell::Cell, rc::Rc};

use super::{
    Ast, F, HashMap, Id, K, Meaning, Project, RefCell, Site, Type,
    project::namespaces::namespace_members, types::function_member,
};

#[derive(Default)]
pub(super) struct Index<'a> {
    groups: RefCell<HashMap<(Site, Group), Lookup<'a>>>,
    entries: Cell<usize>,
}

#[derive(Clone)]
enum Lookup<'a> {
    Seen,
    Stream,
    Indexed(Rc<[Member<'a>]>),
}

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
enum Group {
    Instance,
    Static,
    Namespace,
}

#[derive(Clone, Copy)]
enum Member<'a> {
    Named(&'a str, Id),
    Parameter(&'a str, Id),
    Dynamic(Id),
}

impl<'a> Project<'a> {
    pub(super) fn member(&self, site: Site, key: &str, class_value: bool) -> Option<Type<'a>> {
        let (found, complete) = self.find_member(site, key, class_value);
        found.or_else(|| (!complete || object_member(key)).then_some(Type::Opaque))
    }

    /// The member, and whether all members are known if there is none.
    pub(super) fn find_member(
        &self,
        site: Site,
        key: &str,
        class_value: bool,
    ) -> (Option<Type<'a>>, bool) {
        let mut found = None;
        let mut adds_to_library = false;
        let mut callable = false;
        let complete = self.visit_hierarchy(site, class_value, &mut |owner, partial| {
            adds_to_library |= self.adds_to_library(owner);
            let static_members = class_value
                && self
                    .ast(owner)
                    .is(owner.id, &[K::Class, K::ClassDecl, K::AbstractClassDecl]);
            found = if class_value && let Some(member) = self.merged_value(owner, key) {
                Some(self.infer(member))
            } else {
                self.lookup_member(owner, key, static_members, &mut callable)
                    .map(|value| if partial { value.optional() } else { value })
            };
            found.is_none()
        });
        if found.is_none() && callable {
            found = if key == "prototype" {
                Some(Type::Opaque)
            } else {
                function_member(key)
            };
        }
        (found, complete && !adds_to_library)
    }

    pub(super) fn own_member(&self, site: Site, key: &str, class_value: bool) -> Option<Type<'a>> {
        self.lookup_member(site, key, class_value, &mut false)
    }

    fn lookup_member(
        &self,
        site: Site,
        key: &str,
        class_value: bool,
        callable: &mut bool,
    ) -> Option<Type<'a>> {
        if class_value && key == "prototype" {
            return Some(Type::Shape(site));
        }
        let group = member_group(class_value);
        let mut incomplete = false;
        let mut setter = None;
        let ast = self.ast(site);
        let members = || self.declared_members(site, class_value);
        let found = self
            .members
            .find(site, group, members, |member| match member {
                Member::Named(name, id) if name == key && is_setter(ast, id) => {
                    setter = setter.or(Some(id));
                    false
                }
                Member::Named(name, _) | Member::Parameter(name, _) => name == key,
                Member::Dynamic(id) if ast.is(id, &[K::CallSig, K::ConstructSig]) => {
                    *callable = true;
                    false
                }
                Member::Dynamic(id) => self.dynamic_match(site.at(id), key, &mut incomplete),
            });
        match found {
            Some(Member::Named(_, id) | Member::Dynamic(id)) => {
                let member = site.at(id);
                Some(if self.is_unannotated_getter(member) {
                    self.annotated_setter(site, key, class_value)
                        .unwrap_or_else(|| self.infer(member))
                } else {
                    self.member_type(member)
                })
            }
            Some(Member::Parameter(_, id)) => Some(self.infer(site.at(id))),
            None => setter
                .map(|id| self.infer(site.at(id)))
                .or(incomplete.then_some(Type::Opaque)),
        }
    }

    fn is_unannotated_getter(&self, member: Site) -> bool {
        let ast = self.ast(member);
        ast.is(member.id, &[K::Method, K::MethodSig])
            && ast.token(member.id, "get").is_some()
            && self.annotation(member).is_none()
    }

    /// The type that the setter gives a property whose getter has no annotation.
    fn annotated_setter(&self, owner: Site, key: &str, class_value: bool) -> Option<Type<'a>> {
        let setter = self.own_setter(owner, key, class_value).flatten()?;
        let value = *self.parameters(setter).first()?;
        self.field(value, F::Type)
            .map(|annotation| self.infer(annotation))
    }

    /// The setter that a write to a member of `owner` calls. `Some(None)` is a member without one,
    /// which hides those of the base types.
    pub(super) fn own_setter(
        &self,
        owner: Site,
        key: &str,
        class_value: bool,
    ) -> Option<Option<Site>> {
        let ast = self.ast(owner);
        let mut own = None;
        let members = || self.declared_members(owner, class_value);
        self.members
            .find(owner, member_group(class_value), members, |member| {
                match member {
                    Member::Named(name, id) if name == key && is_setter(ast, id) => {
                        own = Some(Some(owner.at(id)));
                        return true;
                    }
                    Member::Named(name, _) | Member::Parameter(name, _) if name == key => {
                        own = Some(None);
                    }
                    _ => {}
                }
                false
            });
        own
    }

    fn dynamic_match(&self, member: Site, key: &str, incomplete: &mut bool) -> bool {
        let ast = self.ast(member);
        let id = member.id;
        if ast.kind(id) == K::Spread || ast.kind(id) == K::IndexSig && accepts_index(ast, id, key) {
            *incomplete = true;
            return false;
        }
        if self.has_index_key(member) {
            *incomplete = true;
            return false;
        }
        self.member_name(member) == Some(key)
    }

    /// Whether the member is written like `{ [key]: value }` with a key that is only known when the
    /// code runs, which gives the object an index signature.
    fn has_index_key(&self, member: Site) -> bool {
        let ast = self.ast(member);
        if ast.parent_kind(member.id) != K::Object {
            return false;
        }
        let Some(key) = (ast.field(member.id, F::Key))
            .or_else(|| ast.field(member.id, F::Name))
            .filter(|&key| ast.kind(key) == K::Computed)
            .and_then(|key| ast.first(key))
            .map(|key| member.at(ast.peel(key)))
        else {
            return false;
        };
        if self.symbol_binding(key).is_some() {
            return false;
        }
        if let Some(object) = self.field(key, F::Object) {
            // `Symbol.iterator` and members of enums are known.
            if self.text(object) == "Symbol" || self.is_enum(object) {
                return false;
            }
        }
        !matches!(self.infer(key), Type::Literal(..) | Type::Atom("symbol"))
    }

    pub(super) fn is_enum(&self, name: Site) -> bool {
        (self.declaration(name))
            .and_then(|declaration| self.origin(declaration, Meaning::Value))
            .is_some_and(|origin| self.ast(origin).kind(origin.id) == K::Enum)
    }

    /// Whether the value is an object literal that may have the member only through a key that is
    /// known when the code runs. Such an object can be read, but it is not known to have the member.
    pub(super) fn only_computed(&self, value: &Type<'a>, key: &str) -> bool {
        let Type::Shape(owner) = value else {
            return false;
        };
        let ast = self.ast(*owner);
        if ast.kind(owner.id) != K::Object {
            return false;
        }
        let mut has_index = false;
        for id in ast.children(owner.id) {
            let member = owner.at(id);
            if ast.kind(id) == K::Spread {
                return false;
            }
            if self.has_index_key(member) {
                let key = (ast.field(id, F::Key).or_else(|| ast.field(id, F::Name)))
                    .and_then(|key| ast.first(key));
                if key.is_none_or(|key| self.infer(owner.at(key)).unknown()) {
                    return false;
                }
                has_index = true;
            } else if self.member_name(member) == Some(key) {
                return false;
            }
        }
        has_index
    }

    /// The member that code in the body `part` sees.
    pub(super) fn local_member(&self, part: Site, name: &str, meaning: Meaning) -> Option<Site> {
        match self.fragment_member(part, name, meaning, (true, true)) {
            (found, true) => found,
            (found, false) => self.member_of_parts(part, name, meaning, true).or(found),
        }
    }

    /// The member that the parts of a namespace or module share.
    pub(super) fn ambient_member(
        &self,
        module: Site,
        name: &str,
        meaning: Meaning,
    ) -> Option<Site> {
        self.member_of_parts(module, name, meaning, false)
    }

    fn member_of_parts(
        &self,
        module: Site,
        name: &str,
        meaning: Meaning,
        is_lexical: bool,
    ) -> Option<Site> {
        let mut other = None;
        // Fragments come last to first, and the first one names the member they share.
        for part in self.fragments(module).collect::<Vec<_>>().into_iter().rev() {
            match self.fragment_member(part, name, meaning, (false, is_lexical)) {
                (found, true) => return found,
                (found, false) => other = other.or(found),
            }
        }
        other
    }

    /// The first function of the name that one namespace body shows to the others.
    pub(super) fn visible_function(&self, part: Site, name: &str) -> Option<Site> {
        let ast = self.ast(part);
        let member = self.namespace_member(part, name, |id| {
            ast.is(id, &[K::FunctionSig, K::FunctionDecl]) && self.is_visible(part.at(id))
        });
        member.map(|id| part.at(id))
    }

    /// A member of one namespace body that can have the meaning, and whether it surely has.
    fn fragment_member(
        &self,
        part: Site,
        name: &str,
        meaning: Meaning,
        (is_local, is_lexical): (bool, bool),
    ) -> (Option<Site>, bool) {
        let ast = self.ast(part);
        let mut result = None;
        let exact = self.namespace_member(part, name, |id| {
            if is_local || self.is_visible(part.at(id)) {
                let is_namespace = self.is_namespace(part.at(id));
                let is_type = ast.is(id, &[K::Interface, K::TypeAlias]);
                let is_value = ast.is(id, &[K::Declarator, K::FunctionSig, K::FunctionDecl]);
                // A namespace is a value only if it has values, and enums have members too.
                let (is_possible, is_exact) = match meaning {
                    Meaning::Namespace => (!is_type && !is_value, is_namespace),
                    Meaning::Type => (!is_value && !is_namespace, !is_value && !is_namespace),
                    Meaning::Value => (!is_type, !is_type && !is_namespace),
                };
                // `A.b` with another meaning is reported elsewhere, but a name alone then stands
                // for what is around the namespace.
                if is_possible || !is_lexical {
                    result = Some(part.at(id));
                }
                return is_exact;
            }
            false
        });
        (result, exact.is_some())
    }

    fn namespace_member(
        &self,
        part: Site,
        name: &str,
        mut is_wanted: impl FnMut(Id) -> bool,
    ) -> Option<Id> {
        let members =
            || namespace_members(self.ast(part), part.id).map(|(name, id)| Member::Named(name, id));
        let found = (self.members).find(part, Group::Namespace, members, |member| {
            matches!(member, Member::Named(candidate, id) if candidate == name && is_wanted(id))
        })?;
        match found {
            Member::Named(_, id) => Some(id),
            _ => None,
        }
    }

    fn declared_members(&self, site: Site, class_value: bool) -> impl Iterator<Item = Member<'a>> {
        let ast = self.ast(site);
        let body = ast.field(site.id, F::Body).unwrap_or(site.id);
        ast.children(body)
            .filter(move |&id| class_value == ast.token(id, "static").is_some())
            .flat_map(move |id| {
                let parameters = (!class_value)
                    .then(|| parameter_properties(ast, id))
                    .into_iter()
                    .flatten()
                    .map(|(name, id)| Member::Parameter(name, id));
                parameters.chain(self.classify_member(site.at(id)))
            })
    }

    fn classify_member(&self, site: Site) -> Option<Member<'a>> {
        let ast = self.ast(site);
        let id = site.id;
        if self.class_constructor(site) {
            return None;
        }
        // Computed names must be inferred in lookup order, outside the cache borrow.
        if ast.is(id, &[K::Spread, K::IndexSig, K::CallSig, K::ConstructSig])
            || ast
                .field(id, F::Key)
                .or_else(|| ast.field(id, F::Name))
                .is_some_and(|key| ast.kind(key) == K::Computed)
        {
            return Some(Member::Dynamic(id));
        }
        self.member_name(site).map(|name| Member::Named(name, id))
    }
}

/// The parameters of a method that declare properties, which only those of a constructor can.
pub(super) fn parameter_properties<'t, 'a>(
    ast: &'t Ast<'a>,
    method: Id,
) -> impl Iterator<Item = (&'a str, Id)> + 't {
    let params = (ast.kind(method) == K::Method).then(|| ast.field(method, F::Parameters));
    (params.flatten().into_iter())
        .flat_map(|params| ast.children(params))
        .filter(|&param| ast.is_parameter_property(param))
        .filter_map(|param| Some((ast.text(ast.field(param, F::Pattern)?), param)))
}

impl<'a> Index<'a> {
    fn find<I: Iterator<Item = Member<'a>>>(
        &self,
        site: Site,
        group: Group,
        members: impl FnOnce() -> I,
        mut matches: impl FnMut(Member<'a>) -> bool,
    ) -> Option<Member<'a>> {
        // One-off lookups can touch thousands of large catalogs. Charge one slot
        // per group and member so even repeated lookups cannot duplicate the AST.
        const SLOTS: usize = 16_384;
        let key = (site, group);
        let cached = self.groups.borrow().get(&key).cloned();
        let wanted = |member: &Member<'a>| matches(*member);
        let room = SLOTS - self.entries.get();
        match cached {
            Some(Lookup::Indexed(index)) => return index.iter().copied().find(wanted),
            Some(Lookup::Stream) => return members().find(wanted),
            _ if room == 0 => return members().find(wanted),
            None => {
                self.groups.borrow_mut().insert(key, Lookup::Seen);
                self.entries.set(self.entries.get() + 1);
                return members().find(wanted);
            }
            Some(Lookup::Seen) => {}
        }
        let mut members = members();
        let prefix: Vec<_> = members.by_ref().take(room + 1).collect();
        if prefix.len() > room {
            self.groups.borrow_mut().insert(key, Lookup::Stream);
            return prefix.into_iter().chain(members).find(wanted);
        }
        let index: Rc<[_]> = prefix.into();
        self.entries.set(self.entries.get() + index.len());
        self.groups
            .borrow_mut()
            .insert(key, Lookup::Indexed(index.clone()));
        index.iter().copied().find(wanted)
    }
}

fn member_group(class_value: bool) -> Group {
    if class_value {
        Group::Static
    } else {
        Group::Instance
    }
}

fn is_setter(ast: &Ast, member: Id) -> bool {
    ast.is(member, &[K::Method, K::MethodSig]) && ast.token(member, "set").is_some()
}

fn accepts_index(ast: &Ast, member: Id, key: &str) -> bool {
    !ast.children(member)
        .any(|child| ast.kind(child) == K::Primitive && ast.text(child) == "number")
        || key.parse::<f64>().is_ok()
}

pub(super) fn object_member(name: &str) -> bool {
    matches!(
        name,
        "valueOf"
            | "toString"
            | "toLocaleString"
            | "constructor"
            | "hasOwnProperty"
            | "isPrototypeOf"
            | "propertyIsEnumerable"
    )
}
