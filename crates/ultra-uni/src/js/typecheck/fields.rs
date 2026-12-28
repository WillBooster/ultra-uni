use std::collections::{HashMap, HashSet};

use super::{Ast, F, Id, Issue, K, Project, Site, Type, diagnostics::issue};

impl<'a> Project<'a> {
    pub(super) fn check_fields(&self, body: Site, issues: &mut Vec<Issue>) {
        let ast = self.ast(body);
        if ast.nodes[body.id].ambient {
            return;
        }
        let constructor = ast
            .children(body.id)
            .find(|&id| self.class_constructor(body.at(id)) && ast.field(id, F::Body).is_some());
        let mut assigned = HashSet::new();
        if let Some(id) = constructor {
            for stmt in ast.subtree(id).filter(|&stmt| ast.kind(stmt) == K::Assign) {
                if let Some(name) = assigned_field(ast, stmt, id) {
                    assigned.insert(name);
                }
            }
        }
        self.check_overrides(body, &assigned, issues);
        for member in ast.children(body.id).filter(|&m| ast.kind(m) == K::Field) {
            if self.options.no_implicit_any()
                && ast.field(member, F::Value).is_none()
                && ast.field(member, F::Type).is_none()
                && let Some(name) = ast.field(member, F::Name)
                && !assigned.contains(ast.text(name))
            {
                issues.push(issue(
                    ast,
                    name,
                    7008,
                    format!("Member '{}' implicitly has type 'any'.", ast.text(name)),
                ));
            }
            if self.options.strict_property_initialization()
                && let Some(name) = self.required_field(body.at(member))
                && !assigned.contains(ast.text(name))
            {
                issues.push(issue(
                    ast,
                    name,
                    2564,
                    format!(
                        "Property '{}' has no initializer and is not assigned in the constructor.",
                        ast.text(name)
                    ),
                ));
            }
        }
    }

    fn check_overrides(&self, body: Site, assigned: &HashSet<&str>, issues: &mut Vec<Issue>) {
        let ast = self.ast(body);
        let Some(class) = ast.parent(body.id) else {
            return;
        };
        if !ast
            .children(class)
            .any(|id| ast.kind(id) == K::ClassHeritage)
        {
            return;
        }
        let fields = self.inherited_fields(body.at(class));
        let mut visible = true;
        for id in ast.children(body.id).filter(|&id| ast.kind(id) == K::Field) {
            if ast
                .field(id, F::Name)
                .is_some_and(|name| ast.kind(name) == K::PrivateId)
                || ["declare", "abstract", "static"]
                    .iter()
                    .any(|k| ast.token(id, k).is_some())
            {
                continue;
            }
            let Some(key) = self.member_name(body.at(id)) else {
                continue;
            };
            let Some(&base) = fields.get(key) else {
                continue;
            };
            if visible
                && restricted(ast, id)
                && !restricted(self.ast(base), base.id)
                && let Some(at) = ast.field(class, F::Name)
            {
                visible = false;
                issues.push(issue(
                    ast,
                    at,
                    2415,
                    format!(
                        "Class '{}' restricts access to the inherited property '{key}'.",
                        ast.text(at)
                    ),
                ));
            }
            if ast.field(id, F::Value).is_none()
                && !assigned.contains(key)
                && let Some(at) = ast.field(id, F::Name)
            {
                let message = format!(
                    "Property '{key}' will overwrite the inherited field. Initialize it or use 'declare'."
                );
                issues.push(issue(ast, at, 2612, message));
            }
        }
    }

    fn inherited_fields(&self, class: Site) -> HashMap<&'a str, Site> {
        let mut fields = HashMap::new();
        self.visit_hierarchy(class, false, &mut |owner, _| {
            let ast = self.ast(owner);
            if owner != class
                && ast.is(owner.id, &[K::ClassDecl, K::AbstractClassDecl, K::Class])
                && let Some(body) = ast.field(owner.id, F::Body)
            {
                for id in ast.children(body) {
                    if ast.kind(id) == K::Field
                        && ast.token(id, "static").is_none()
                        && ast.token(id, "abstract").is_none()
                        && let Some(name) = self.member_name(owner.at(id))
                    {
                        fields.entry(name).or_insert(owner.at(id));
                    }
                }
            }
            true
        });
        fields
    }

    fn required_field(&self, field: Site) -> Option<Id> {
        let ast = self.ast(field);
        let id = field.id;
        if ast.field(id, F::Value).is_some()
            || ast.nodes[id].ambient
            || ["static", "declare", "abstract", "?", "!"]
                .iter()
                .any(|token| ast.token(id, token).is_some())
        {
            return None;
        }
        let name = ast.field(id, F::Name)?;
        if ast.kind(name) == K::Computed {
            return None;
        }
        let declared = self.field(field, F::Type)?;
        let ty = self.infer(declared);
        if permits_uninitialized(&ty) {
            return None;
        }
        Some(name)
    }
}

fn restricted(ast: &Ast, id: Id) -> bool {
    ast.children(id)
        .any(|part| ast.kind(part) == K::AccessModifier && ast.text(part) != "public")
}

fn assigned_field<'a>(ast: &Ast<'a>, assignment: Id, constructor: Id) -> Option<&'a str> {
    let left = ast.field(assignment, F::Left)?;
    let object = ast.field(left, F::Object)?;
    if ast.kind(object) != K::This
        || ast
            .near_ancestors(assignment)
            .find(|&id| ast.is_function(id))
            != Some(constructor)
    {
        return None;
    }
    ast.property_name(left)
}

fn permits_uninitialized(ty: &Type) -> bool {
    match ty {
        Type::Union(parts) => parts.iter().any(permits_uninitialized),
        Type::Atom("unknown" | "any" | "undefined") | Type::Opaque | Type::Conditional(_) => true,
        _ => false,
    }
}
