use std::{cell::Cell, rc::Rc};

use super::{
    Ast, F, HashMap, Id, K, Meaning, Project, RefCell, Site, Type,
    project::namespaces::namespace_members,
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
    pub(super) fn own_member(&self, site: Site, key: &str, class_value: bool) -> Option<Type<'a>> {
        if class_value && key == "prototype" {
            return Some(Type::Shape(site));
        }
        let group = member_group(class_value);
        let mut incomplete = false;
        let mut setter = None;
        let ast = self.ast(site);
        let members = self.declared_members(site, class_value);
        let found = self
            .members
            .find(site, group, members, |member| match member {
                Member::Named(name, id) if name == key && is_setter(ast, id) => {
                    setter = setter.or(Some(id));
                    false
                }
                Member::Named(name, _) | Member::Parameter(name, _) => name == key,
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
        let members = self.declared_members(owner, class_value);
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
        if ast.is(id, &[K::CallSig, K::ConstructSig]) {
            // An explicit declaration takes priority over Function.prototype's fallback.
            *incomplete |= matches!(key, "call" | "bind" | "apply" | "prototype");
        }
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
            let is_enum = |site| self.ast(site).kind(site.id) == K::Enum;
            if self.text(object) == "Symbol"
                || (self.declaration(object))
                    .and_then(|declaration| self.origin(declaration, Meaning::Value))
                    .is_some_and(is_enum)
            {
                return false;
            }
        }
        !matches!(self.infer(key), Type::Literal(..) | Type::Atom("symbol"))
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
        match self.fragment_member(part, name, meaning, true) {
            (found, true) => found,
            (found, false) => self.ambient_member(part, name, meaning).or(found),
        }
    }

    /// The member that the parts of a namespace or module share.
    pub(super) fn ambient_member(
        &self,
        module: Site,
        name: &str,
        meaning: Meaning,
    ) -> Option<Site> {
        let mut other = None;
        // Fragments come last to first, and the first one names the member they share.
        for part in self.fragments(module).collect::<Vec<_>>().into_iter().rev() {
            match self.fragment_member(part, name, meaning, false) {
                (found, true) => return found,
                (found, false) => other = other.or(found),
            }
        }
        other
    }

    /// A member of one namespace body, and whether it has the meaning.
    fn fragment_member(
        &self,
        part: Site,
        name: &str,
        meaning: Meaning,
        is_local: bool,
    ) -> (Option<Site>, bool) {
        let ast = self.ast(part);
        let members = namespace_members(ast, part.id).map(|(name, id)| Member::Named(name, id));
        let mut result = None;
        let exact = self
            .members
            .find(part, Group::Namespace, members, |member| {
                if let Member::Named(candidate, id) = member
                    && candidate == name
                    && (is_local || self.is_visible(part.at(id)))
                {
                    result = Some(part.at(id));
                    let is_namespace = self.is_namespace(part.at(id));
                    return match meaning {
                        Meaning::Namespace => is_namespace,
                        Meaning::Type => {
                            !is_namespace
                                && !ast.is(id, &[K::Declarator, K::FunctionSig, K::FunctionDecl])
                        }
                        Meaning::Value => {
                            !is_namespace && !ast.is(id, &[K::Interface, K::TypeAlias])
                        }
                    };
                }
                false
            });
        (result, exact.is_some())
    }

    fn declared_members(&self, site: Site, class_value: bool) -> impl Iterator<Item = Member<'a>> {
        let ast = self.ast(site);
        let body = ast.field(site.id, F::Body).unwrap_or(site.id);
        ast.children(body)
            .filter(move |&id| class_value == ast.token(id, "static").is_some())
            .flat_map(move |id| {
                let params = (!class_value && ast.kind(id) == K::Method)
                    .then(|| ast.field(id, F::Parameters))
                    .flatten();
                let parameters = params
                    .into_iter()
                    .flat_map(|params| ast.children(params))
                    .filter_map(|param| {
                        let name = ast.field(param, F::Pattern)?;
                        ast.is_parameter_property(param)
                            .then(|| Member::Parameter(ast.text(name), param))
                    });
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

impl<'a> Index<'a> {
    fn find(
        &self,
        site: Site,
        group: Group,
        mut members: impl Iterator<Item = Member<'a>>,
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
            Some(Lookup::Stream) => return members.find(wanted),
            _ if room == 0 => return members.find(wanted),
            None => {
                self.groups.borrow_mut().insert(key, Lookup::Seen);
                self.entries.set(self.entries.get() + 1);
                return members.find(wanted);
            }
            Some(Lookup::Seen) => {}
        }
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
