use std::collections::{HashMap, HashSet};

use super::super::super::ast::{Ast, F, Id, K};
use super::super::super::scope::{Access, Ref, flag};
use super::super::super::{Ctx, Fix};
use super::TYPE_IMPORTS;
use super::shape::parameter_pattern;

pub fn type_imports(ctx: &mut Ctx) {
    let ast = ctx.ast;
    if !ctx.typescript {
        return;
    }
    let metadata = decorator_metadata_types(ast);
    let mut types: HashMap<Id, Vec<Id>> = HashMap::new();
    for symbol in &ctx.scopes.symbols {
        let Some(decl) = symbol.decls.first() else {
            continue;
        };
        let is_type_only = symbol.flags & flag::IMPORT != 0
            && !symbol.refs.is_empty()
            && ctx
                .scopes
                .refs_of(symbol)
                .all(|reference| !metadata.contains(&reference.id) && is_type_use(ast, reference));
        // The JSX transform can need `React`.
        let is_react = symbol.name == "React" && ast.kind(decl.node) != K::ImportSpecifier;
        let is_marked =
            ast.kind(decl.node) == K::ImportSpecifier && ast.token(decl.node, "type").is_some();
        // An import in a `declare module` block is part of the types already.
        let statement = ast.ancestors(decl.name).take(4).find(|&outer| {
            ast.kind(outer) == K::ImportStatement && ast.parent_kind(outer) == K::Program
        });
        if let Some(statement) = statement.filter(|_| is_type_only && !is_react && !is_marked) {
            types.entry(statement).or_default().push(decl.node);
        }
    }
    let mut types: Vec<_> = types.into_iter().collect();
    types.sort_unstable();
    for (statement, specifiers) in types {
        report_type_import(ctx, statement, &specifiers);
    }
}

fn decorator_metadata_types(ast: &Ast) -> HashSet<Id> {
    let mut annotations = Vec::new();
    let decorated = |node| {
        ast.children(node)
            .any(|part| ast.kind(part) == K::Decorator)
    };
    for body in (0..ast.nodes.len()).filter(|&id| ast.kind(id) == K::ClassBody) {
        let class_decorated = ast.parent(body).is_some_and(|class| {
            decorated(class)
                || ast
                    .parent(class)
                    .is_some_and(|owner| ast.kind(owner) == K::ExportStatement && decorated(owner))
        });
        for member in ast.children(body) {
            let parameters = || {
                ast.field(member, F::Parameters)
                    .into_iter()
                    .flat_map(|list| ast.children(list))
            };
            let has_decorator = decorated(member)
                || ast
                    .previous(member)
                    .is_some_and(|id| ast.kind(id) == K::Decorator)
                || parameters().any(decorated)
                || class_decorated && super::super::classes::is_constructor(ast, member);
            if has_decorator {
                let declarations = std::iter::once(member)
                    .chain(parameters())
                    .flat_map(|declaration| ast.children(declaration))
                    .filter(|&id| ast.kind(id) == K::TypeAnnotation)
                    .filter_map(|id| metadata_type(ast, id));
                annotations.extend(declarations);
            }
        }
    }
    metadata_names(ast, annotations)
}

fn metadata_type(ast: &Ast, annotation: Id) -> Option<Id> {
    let ty = ast.first(annotation)?;
    let declaration = ast.parent(annotation)?;
    if ast.kind(parameter_pattern(ast, declaration)) != K::Rest {
        return Some(ty);
    }
    match ast.kind(ty) {
        K::ArrayType => ast.first(ty),
        K::GenericType => {
            let args = ast.children(ty).find(|&id| ast.kind(id) == K::TypeArgs)?;
            let mut types = ast.children(args);
            let item = types.next()?;
            types.next().is_none().then_some(item)
        }
        _ => None,
    }
}

fn metadata_names(ast: &Ast, mut pending: Vec<Id>) -> HashSet<Id> {
    let mut names = HashSet::new();
    while let Some(ty) = pending.pop() {
        match ast.kind(ty) {
            K::Ident | K::TypeId => {
                names.insert(ty);
            }
            K::GenericType | K::ParenthesizedType | K::NestedTypeId | K::NestedId => {
                pending.extend(ast.first(ty));
            }
            K::UnionType | K::IntersectionType => pending.extend(ast.children(ty)),
            K::ConditionalType => {
                pending.extend(ast.field(ty, F::Consequence));
                pending.extend(ast.field(ty, F::Alternative));
            }
            _ => {}
        }
    }
    names
}

fn is_type_use(ast: &Ast, reference: &Ref) -> bool {
    let id = reference.id;
    match reference.access {
        Access::Type | Access::TypeOf => true,
        Access::Namespace => ast
            .ancestors(id)
            .find(|&outer| ast.kind(outer) != K::NestedId)
            .is_some_and(|outer| ast.kind(outer) == K::NestedTypeId),
        Access::Any => {
            let export = ast.ancestors(id).nth(2);
            ast.parent_kind(id) == K::ExportSpecifier
                && ast
                    .parent(id)
                    .into_iter()
                    .chain(export)
                    .any(|part| ast.token(part, "type").is_some())
        }
        // The key of a member such as `[Symbol.iterator](): T` is part of the type.
        Access::Read => {
            let key = ast
                .ancestors(id)
                .find(|&outer| ast.kind(outer) != K::Member);
            ast.nodes[id].ambient && ast.parent_kind(id) != K::ImportAlias
                || key.is_some_and(|key| {
                    ast.kind(key) == K::Computed
                        && matches!(ast.parent_kind(key), K::PropertySignature | K::MethodSig)
                })
        }
        _ => false,
    }
}

fn report_type_import(ctx: &mut Ctx, statement: Id, types: &[Id]) {
    let ast = ctx.ast;
    let clause = ast
        .children(statement)
        .find(|&child| ast.kind(child) == K::ImportClause);
    let Some(clause) = clause.filter(|_| ast.token(statement, "type").is_none()) else {
        return;
    };
    let is_default = |part: Id| ast.kind(part) == K::Ident;
    let named = ast
        .children(clause)
        .find(|&part| !is_default(part) && ast.kind(part) != K::NamespaceImport);
    let named_count = named.map_or(0, |list| ast.children(list).count());
    let others = ast
        .children(clause)
        .filter(|&part| Some(part) != named)
        .count();
    let has_attributes = ast
        .children(statement)
        .any(|child| child != clause && ast.field_of(child) != F::Source);
    let only_types = types.len() == named_count + others;
    if only_types && has_attributes {
        return;
    }
    let message = if only_types {
        "Only types use this import; write `import type`".to_owned()
    } else {
        let names = first_names(ast, types);
        format!("Only types use {names}; import them with `import type`")
    };
    let fix = if has_attributes {
        None
    } else if only_types {
        // One `import type` cannot have both a default and named imports.
        let after = ast.range(statement).start + "import".len();
        (types.len() == 1 || others == 0).then(|| Fix {
            // A type-only import skips module side effects.
            safe: false,
            edits: vec![(after..after, " type".to_owned())],
        })
    } else {
        named.and_then(|list| split_import(ctx, statement, list, types))
    };
    ctx.report_fix(TYPE_IMPORTS, statement, message, fix);
}

fn first_names(ast: &Ast, specifiers: &[Id]) -> String {
    let names: Vec<_> = specifiers
        .iter()
        .take(3)
        .map(|&specifier| local_name(ast, specifier))
        .collect();
    let rest = if specifiers.len() > names.len() {
        ", …"
    } else {
        ""
    };
    names.join(", ") + rest
}

fn local_name(ast: &Ast, specifier: Id) -> String {
    let name = ast
        .field(specifier, F::Alias)
        .or_else(|| ast.field(specifier, F::Name))
        .or_else(|| ast.first(specifier));
    format!("`{}`", name.map_or("", |name| ast.text(name)))
}

fn split_import(ctx: &Ctx, statement: Id, list: Id, types: &[Id]) -> Option<Fix> {
    let ast = ctx.ast;
    let source = ast.field(statement, F::Source)?;
    let range = ast.range(statement);
    let is_named = |&specifier: &Id| ast.kind(specifier) == K::ImportSpecifier;
    if !types.iter().all(is_named) || ast.has_comment(range.clone()) {
        return None;
    }
    let type_ids: HashSet<_> = types.iter().copied().collect();
    let kept: Vec<_> = ast
        .children(list)
        .filter(|specifier| !type_ids.contains(specifier))
        .map(|id| ast.text(id))
        .collect();
    let removed = if kept.is_empty() {
        let comma = ast.previous(list).filter(|&comma| ast.text(comma) == ",")?;
        (ast.range(comma).start..ast.range(list).end, String::new())
    } else {
        (ast.range(list), format!("{{ {} }}", kept.join(", ")))
    };
    let end = if ast.text(statement).ends_with(';') {
        ";"
    } else {
        ""
    };
    let imported: Vec<_> = types.iter().map(|&id| ast.text(id)).collect();
    let line = format!(
        "import type {{ {} }} from {}{end}\n",
        imported.join(", "),
        ast.text(source)
    );
    Some(Fix {
        safe: false,
        edits: vec![(range.start..range.start, line), removed],
    })
}
