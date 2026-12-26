use std::collections::{HashMap, HashSet};

use super::super::Ctx;
use super::super::ast::{Ast, F, Id, K};
use super::control::{nodes_outside, own_nodes};
use super::objects::{Members, static_key};

pub fn static_block(ctx: &mut Ctx, id: Id) {
    let empty = ctx
        .ast
        .field(id, F::Body)
        .is_some_and(|body| ctx.ast.first(body).is_none());
    if empty && !ctx.ast.has_comment(ctx.ast.range(id)) {
        let fix = ctx.delete_statement(true, id);
        ctx.report_fix(
            "no-empty-static-block",
            id,
            "This static block is empty; remove it",
            fix,
        );
    }
}

pub fn body(ctx: &mut Ctx, id: Id) {
    duplicate_members(ctx, id);
    let Some(class) = ctx.ast.parent(id) else {
        return;
    };
    for member in ctx.ast.children(id) {
        if is_constructor(ctx.ast, member) {
            constructor(ctx, class, member);
        }
    }
}

fn is_constructor(ast: &Ast, member: Id) -> bool {
    ast.kind(member) == K::Method
        && ast.token(member, "static").is_none()
        && ast
            .field(member, F::Name)
            .is_some_and(|name| ast.text(name) == "constructor")
}

fn duplicate_members(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let mut seen = Members::default();
    for member in ast
        .children(id)
        .filter(|&member| ast.is(member, &[K::Method, K::Field]))
    {
        let Some(name) = ast.field(member, F::Name) else {
            continue;
        };
        let Some(key) = static_key(ast, name) else {
            continue;
        };
        let is_static = ast.token(member, "static").is_some();
        if ast.token(member, "declare").is_none() && !seen.add(ast, member, is_static, &key) {
            ctx.report(
                "no-dupe-class-members",
                name,
                format!(
                    "This `{key}` replaces an earlier member of the same name; rename or remove one"
                ),
            );
        }
    }
}

struct PrivateMember {
    name: Id,
    /// Writing to it runs code.
    is_accessor: bool,
    used: bool,
}

struct OpenClass<'a> {
    body: Id,
    members: HashMap<&'a str, PrivateMember>,
}

/// Reports unread private members, including TypeScript constructor parameter properties.
// code-gauge-allow functionCognitiveComplexity -- one pass opens classes, records reads, and closes classes in order
pub fn unused_private_members(ctx: &mut Ctx) {
    let ast = ctx.ast;
    let templates = template_bodies(ctx);
    let mut open: Vec<OpenClass> = Vec::new();
    // For each name, the positions in `open` of the classes that declare it.
    let mut declaring: HashMap<&str, Vec<usize>> = HashMap::new();
    // A class in a declaration file has no code that could read its members.
    let mut last_code = None;
    let mut type_query_end = 0;
    let mut unused = Vec::new();
    for id in 0..=ast.nodes.len() {
        while let Some(class) = open.pop_if(|class| ast.last(class.body) < id) {
            for (name, member) in class.members {
                declaring.get_mut(name).and_then(Vec::pop);
                if !member.used && last_code > Some(class.body) {
                    unused.push((class.body, member.name));
                }
            }
        }
        if id == ast.nodes.len() {
            break;
        }
        if ast.is_function(id) || ast.kind(id) == K::StaticBlock {
            last_code = Some(id);
        }
        if ast.kind(id) == K::ClassBody {
            let members = private_members(ast, id, templates.contains(&id));
            for name in members.keys() {
                declaring.entry(name).or_default().push(open.len());
            }
            open.push(OpenClass { body: id, members });
        } else if ast.kind(id) == K::TypeQuery {
            type_query_end = ast.last(id);
        } else if id > type_query_end
            && let Some((name, access)) = private_access(ast, id)
            && let Some(&class) = declaring.get(name).and_then(|open| open.last())
            && let Some(member) = open[class].members.get_mut(name)
        {
            member.used |= member.is_accessor || !is_only_written(ast, access);
        }
    }
    report_unused(ctx, unused);
}

fn report_unused(ctx: &mut Ctx, unused: Vec<(Id, Id)>) {
    let ast = ctx.ast;
    let reads = if unused
        .iter()
        .any(|&(_, name)| ast.kind(name) != K::PrivateId)
    {
        typed_reads(ast)
    } else {
        HashSet::new()
    };
    let angular = ast.children(0).any(|statement| {
        ast.kind(statement) == K::ImportStatement
            && ast
                .field(statement, F::Source)
                .and_then(|source| ast.plain_string(source))
                .is_some_and(|source| source.starts_with("@angular/"))
    });
    let shared = shared_field_bodies(ast, &unused, &reads);
    for (body, name) in unused {
        if shared.contains(&body)
            && ast.parent_kind(name) == K::Field
            && ast.kind(name) != K::PrivateId
        {
            continue;
        }
        // Angular uses ɵ-prefixed hooks through structural types in other packages.
        if angular
            && ast.text(name).starts_with('ɵ')
            && ast
                .parent(body)
                .is_some_and(|class| ast.parent_kind(class) == K::ExportStatement)
        {
            continue;
        }
        if ast.kind(name) != K::PrivateId
            && let Some(class) = ast.parent(body)
            && ast
                .field(class, F::Name)
                .into_iter()
                .chain(interfaces(ast, class))
                .any(|ty| reads.contains(&(ast.text(ty), ast.text(name))))
        {
            continue;
        }
        let text = ast.text(name);
        ctx.report(
            "no-unused-private-class-members",
            name,
            format!("No runtime read of the private member `{text}` was found"),
        );
    }
}

// A private tag checked through a public interface is evidence that other modules
// can read the payload through the same interface.
fn shared_field_bodies(
    ast: &Ast,
    unused: &[(Id, Id)],
    reads: &HashSet<(&str, &str)>,
) -> HashSet<Id> {
    unused
        .iter()
        .filter_map(|&(body, name)| {
            let class = ast.parent(body)?;
            (ast.parent_kind(class) == K::ExportStatement
                && ast.parent_kind(name) == K::Field
                && ast.kind(name) != K::PrivateId
                && interfaces(ast, class).any(|ty| reads.contains(&(ast.text(ty), ast.text(name)))))
            .then_some(body)
        })
        .collect()
}

fn interfaces(ast: &Ast, class: Id) -> impl Iterator<Item = Id> {
    ast.children(class)
        .filter(|&id| ast.kind(id) == K::ClassHeritage)
        .flat_map(|id| ast.children(id))
        .filter(|&id| ast.kind(id) == K::ImplementsClause)
        .flat_map(|id| ast.children(id))
        .filter(|&id| ast.kind(id) == K::TypeId)
}

/// A companion type guard can read a private tag through an untyped parameter.
fn typed_reads<'a>(ast: &Ast<'a>) -> HashSet<(&'a str, &'a str)> {
    let mut reads = HashSet::new();
    let mut functions = Vec::new();
    let mut query_end = 0;
    for id in 0..ast.nodes.len() {
        while functions.pop_if(|(end, _)| *end < id).is_some() {}
        if ast.kind(id) == K::TypeQuery {
            query_end = ast.last(id);
        } else if ast.is_function(id) {
            functions.push((ast.last(id), parameter_types(ast, id)));
        } else if id > query_end
            && ast.is(id, &[K::Member, K::Subscript])
            && let Some((_, types)) = functions.last()
            && let Some(object) = ast.field(id, F::Object)
            && ast.kind(object) == K::Ident
            && let Some(&class) = types.get(ast.text(object))
            && let Some(name) = ast.property_name(id)
            && !is_only_written(ast, id)
        {
            reads.insert((class, name));
        }
    }
    reads
}

fn parameter_types<'a>(ast: &Ast<'a>, function: Id) -> HashMap<&'a str, &'a str> {
    let mut types = HashMap::new();
    if let Some(params) = ast.field(function, F::Parameters) {
        for param in ast.children(params) {
            if let Some(name) = ast.field(param, F::Pattern)
                && let Some(ty) = ast.field(param, F::Type).and_then(|id| ast.first(id))
                && ast.kind(ty) == K::TypeId
            {
                types.insert(ast.text(name), ast.text(ty));
            }
        }
    }
    for part in ast.children(function) {
        if let Some(predicate) = ast.first(part)
            && ast.kind(predicate) == K::TypePredicate
            && let Some(name) = ast.field(predicate, F::Name)
            && let Some(ty) = ast.field(predicate, F::Type)
        {
            types.insert(ast.text(name), ast.text(ty));
        }
    }
    types
}

fn private_access<'a>(ast: &Ast<'a>, id: Id) -> Option<(&'a str, Id)> {
    match ast.kind(id) {
        K::PrivateId => {
            let parent = ast.parent(id)?;
            if ast.is(parent, &[K::Method, K::Field]) && ast.field_of(id) == F::Name {
                return None;
            }
            Some((ast.text(id), parent))
        }
        // Without type information a receiver can be another instance of the class.
        K::Member | K::Subscript => {
            let name = ast.property_name(id)?;
            (!name.starts_with('#')).then_some((name, id))
        }
        K::ShorthandPattern => Some((ast.text(id), id)),
        K::PairPattern => {
            let key = ast.field(id, F::Key)?;
            Some((ast.plain_string(key).unwrap_or_else(|| ast.text(key)), id))
        }
        _ => None,
    }
}

fn is_ts_private(ast: &Ast, id: Id) -> bool {
    ast.children(id)
        .any(|part| ast.kind(part) == K::AccessModifier && ast.text(part) == "private")
}

fn template_bodies(ctx: &Ctx) -> HashSet<Id> {
    let ast = ctx.ast;
    let mut bodies = HashSet::new();
    for mut body in 0..ast.nodes.len() {
        if ast.kind(body) != K::ClassBody || !has_template_bindings(ast, body) {
            continue;
        }
        while bodies.insert(body)
            && let Some(class) = ast.parent(body)
            && let Some(base) = superclass_expression(ast, class)
            && let Some(symbol) = ctx.scopes.resolve(base)
            && let Some(decl) = ctx.scopes.symbols[symbol]
                .decls
                .iter()
                .find(|decl| ast.is(decl.node, &[K::ClassDecl, K::AbstractClassDecl]))
            && let Some(parent_body) = ast.field(decl.node, F::Body)
        {
            body = parent_body;
        }
    }
    bodies
}

fn superclass_expression(ast: &Ast, class: Id) -> Option<Id> {
    let heritage = ast
        .children(class)
        .find(|&part| ast.kind(part) == K::ClassHeritage);
    // The JavaScript grammar puts the superclass directly into the heritage.
    heritage.and_then(|heritage| {
        let clause = ast
            .children(heritage)
            .find(|&part| ast.kind(part) == K::ExtendsClause);
        match clause {
            Some(clause) => ast.field(clause, F::Value),
            None => ast
                .first(heritage)
                .filter(|&part| ast.kind(part) != K::ImplementsClause),
        }
    })
}

/// Angular templates can use TypeScript members without a read in the class file.
fn has_template_bindings(ast: &Ast, body: Id) -> bool {
    let Some(class) = ast.parent(body) else {
        return false;
    };
    let export = ast
        .parent(class)
        .filter(|&p| ast.kind(p) == K::ExportStatement);
    [Some(class), export].into_iter().flatten().any(|node| {
        ast.children(node).any(|part| {
            if ast.kind(part) == K::Decorator
                && let Some(call) = ast.first(part)
                && ast.kind(call) == K::Call
                && let Some(name) = ast.callee(call)
            {
                matches!(
                    ast.property_name(name).unwrap_or_else(|| ast.text(name)),
                    "Component" | "Directive"
                )
            } else {
                false
            }
        })
    })
}

fn private_members<'a>(ast: &Ast<'a>, body: Id, template: bool) -> HashMap<&'a str, PrivateMember> {
    let mut members: HashMap<&str, PrivateMember> = HashMap::new();
    for member in ast
        .children(body)
        .filter(|&member| ast.is(member, &[K::Method, K::Field]))
    {
        let Some(name) = ast.field(member, F::Name) else {
            continue;
        };
        if template && ast.kind(name) != K::PrivateId {
            continue;
        }
        if is_constructor(ast, member) {
            for name in private_parameters(ast, member) {
                members.insert(
                    ast.text(name),
                    PrivateMember {
                        name,
                        is_accessor: false,
                        used: false,
                    },
                );
            }
        } else if ast.kind(name) == K::PrivateId
            || (ast.kind(name) == K::PropId
                && is_ts_private(ast, member)
                && ast.token(member, "declare").is_none()
                && !is_brand(ast, member, name)
                && !is_json_hook(ast, member, name)
                && !ast.children(member).any(|id| ast.kind(id) == K::Decorator)
                && !ast
                    .previous(member)
                    .is_some_and(|id| ast.kind(id) == K::Decorator))
        {
            let entry = members.entry(ast.text(name)).or_insert(PrivateMember {
                name,
                is_accessor: false,
                used: false,
            });
            entry.is_accessor |= ast.token(member, "set").is_some();
        }
    }
    members
}

fn private_parameters<'a>(ast: &'a Ast, constructor: Id) -> impl Iterator<Item = Id> + 'a {
    ast.field(constructor, F::Parameters)
        .into_iter()
        .flat_map(|params| ast.children(params))
        .filter(|&param| is_ts_private(ast, param))
        .filter_map(|param| ast.field(param, F::Pattern))
        .filter(|&name| ast.kind(name) == K::Ident)
}

fn is_json_hook(ast: &Ast, member: Id, name: Id) -> bool {
    ast.text(name) == "toJSON"
        && ast.token(member, "static").is_none()
        && (ast.kind(member) == K::Method
            || ast
                .field(member, F::Value)
                .is_some_and(|value| ast.is_function(value)))
}

fn is_brand(ast: &Ast, member: Id, name: Id) -> bool {
    if ast.kind(member) != K::Field {
        return false;
    }
    let named_brand = matches!(ast.text(name), "brand" | "_brand" | "__brand");
    if let Some(value) = ast.field(member, F::Value) {
        return named_brand && ast.text(value) == "undefined";
    }
    let Some(ty) = ast
        .field(member, F::Type)
        .and_then(|annotation| ast.first(annotation))
    else {
        return false;
    };
    ast.text(ty) == "never"
        || (named_brand
            && (matches!(ast.text(ty), "undefined" | "void")
                || (ast.kind(ty) == K::FunctionType && ast.token(member, "!").is_some())))
}

/// Whether the class can read its members, unlike one in a declaration file.
pub fn has_code(ast: &Ast, class: Id) -> bool {
    ast.subtree(class)
        .any(|id| ast.is_function(id) || ast.kind(id) == K::StaticBlock)
}

fn is_only_written(ast: &Ast, member: Id) -> bool {
    let Some(parent) = ast.parent(member) else {
        return false;
    };
    match ast.kind(parent) {
        K::Assign => ast.field_of(member) == F::Left,
        K::AugAssign => {
            ast.field_of(member) == F::Left
                && !matches!(ast.operator(parent), "??=" | "||=" | "&&=")
                && super::unused::is_value_unused(ast, parent)
        }
        K::Update => super::unused::is_value_unused(ast, parent),
        _ => false,
    }
}

fn constructor(ctx: &mut Ctx, class: Id, method: Id) {
    let ast = ctx.ast;
    let (Some(name), Some(body)) = (ast.field(method, F::Name), ast.field(method, F::Body)) else {
        return;
    };
    let superclass = superclass_expression(ast, class);
    let is_super_call = |id: Id| {
        ast.kind(id) == K::Call
            && ast
                .callee(id)
                .is_some_and(|callee| ast.kind(callee) == K::Super)
    };
    // Arrow functions share `super` and `this`, but they may run later.
    let calls: Vec<Id> = nodes_outside(ast, method, |id| {
        ast.is_function(id) && ast.kind(id) != K::Arrow
    })
    .filter(|&id| is_super_call(id))
    .collect();
    let Some(_) = superclass
        .map(|id| ast.peel(id))
        .filter(|&id| ast.kind(id) != K::Null)
    else {
        for call in calls
            .into_iter()
            .filter(|&call| belongs_to(ast, call, method))
        {
            ctx.report(
                "constructor-super",
                call,
                "`super()` needs a superclass; add `extends` or remove the call",
            );
        }
        return;
    };
    let Some(&first) = calls.first() else {
        let returns_object =
            own_nodes(ast, body).any(|id| ast.kind(id) == K::Return && ast.first(id).is_some());
        if ctx.flow.completes(body) && !returns_object {
            ctx.report(
                "constructor-super",
                name,
                "The constructor of a derived class has to call `super()`",
            );
        }
        return;
    };
    let early = own_nodes(ast, body).find(|&id| {
        id < ast.last(first)
            && ast.is(id, &[K::This, K::Super])
            && ast.parent(id) != Some(first)
            && belongs_to(ast, id, method)
    });
    if let Some(early) = early.filter(|_| belongs_to(ast, first, method)) {
        let text = ast.text(early);
        ctx.report(
            "no-this-before-super",
            early,
            format!("`{text}` is not available before `super()`; call `super()` first"),
        );
    }
}

/// Whether the nearest function around `id` is `method`.
fn belongs_to(ast: &Ast, id: Id, method: Id) -> bool {
    ast.near_ancestors(id)
        .find(|&outer| ast.is_function(outer) || ast.is(outer, &[K::Field, K::StaticBlock]))
        == Some(method)
}
