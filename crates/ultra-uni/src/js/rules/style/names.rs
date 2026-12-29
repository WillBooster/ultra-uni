use std::collections::{HashMap, HashSet};

use super::super::super::ast::{Ast, F, Id, K};
use super::super::super::scope::{
    Access, Decl, MAX_DECLARATIONS, Ref, Symbol, flag, pattern_names,
};
use super::super::super::{Ctx, Fix};
use super::shape::{parameter_pattern, parameters};
use super::{CATCH_NAME, OPTIONAL_CATCH, TYPE_IMPORTS};

const ERROR: &str = "error";

pub fn caught_errors(ctx: &mut Ctx) {
    let ast = ctx.ast;
    let scopes = ctx.scopes;
    let mut taken: Option<Taken> = None;
    for symbol in &scopes.symbols {
        let is_allowed = symbol
            .name
            .trim_end_matches('_')
            .to_lowercase()
            .ends_with(ERROR);
        if symbol.flags & (flag::CATCH | flag::PARAM) == 0 || is_allowed {
            continue;
        }
        let is_unused = symbol.refs.is_empty();
        let Some(decl) = symbol
            .decls
            .first()
            .filter(|_| symbol.name != "_" || !is_unused)
        else {
            continue;
        };
        let Some(owner) = error_handler(ast, decl) else {
            continue;
        };
        let taken = taken.get_or_insert_with(|| Taken::new(ctx));
        let fix = (symbol.decls.len() == 1 && !taken.conflicts(ast, owner)).then(|| Fix {
            safe: true,
            edits: rename(ast, decl.name, scopes.refs_of(symbol)),
        });
        ctx.report_fix(
            CATCH_NAME,
            decl.name,
            format!(
                "Choose a parameter name ending in `{ERROR}` that does not shadow another binding"
            ),
            fix,
        );
    }
}

fn error_handler(ast: &Ast, decl: &Decl) -> Option<Id> {
    if ast.kind(decl.node) == K::Catch {
        return (ast.field(decl.node, F::Parameter) == Some(decl.name)).then_some(decl.node);
    }
    let parent = ast.parent(decl.node)?;
    let function = if ast.kind(parent) == K::Params {
        ast.parent(parent)?
    } else {
        parent
    };
    if !ast.is(function, &[K::Arrow, K::Function, K::Generator])
        || parameter_pattern(ast, decl.node) != decl.name
        || parameters(ast, function).next() != Some(decl.node)
    {
        return None;
    }
    let wrapped = |&id: &Id| ast.parent(id).filter(|&outer| ast.kind(outer) == K::Paren);
    let argument = std::iter::successors(Some(function), wrapped).last()?;
    let args = ast.parent(argument).filter(|&id| ast.kind(id) == K::Args)?;
    let call = ast.parent(args)?;
    let position = match ast.property_name(ast.field(call, F::Function)?)? {
        "catch" => 0,
        "then" => 1,
        _ => return None,
    };
    (ast.children(args).nth(position) == Some(argument)).then_some(function)
}

struct Taken<'a> {
    declared: Vec<(Id, Id)>,
    undeclared: Vec<Id>,
    variables: Variables<'a>,
}

impl<'a> Taken<'a> {
    fn new(ctx: &Ctx<'a, '_>) -> Self {
        let ast = ctx.ast;
        let named = |symbol: &&Symbol| symbol.name == ERROR;
        let declared = ctx.scopes.symbols.iter().filter(named).flat_map(|symbol| {
            let hoists = symbol.flags & flag::VAR != 0;
            symbol.decls.iter().map(move |decl| {
                let start = if ast.kind(decl.node) == K::Catch {
                    decl.name
                } else {
                    decl.node
                };
                let scope = ast.near_ancestors(start).find(|&outer| {
                    ast.is_function(outer)
                        || ast.is(
                            outer,
                            &[K::Catch, K::For, K::ForIn, K::SwitchBody, K::Block],
                        ) && !hoists
                });
                (decl.name, scope.unwrap_or(0))
            })
        });
        let undeclared = ctx
            .scopes
            .refs
            .iter()
            .filter(|reference| reference.symbol.is_none() && ast.text(reference.id) == ERROR);
        Self {
            declared: declared.collect(),
            undeclared: undeclared.map(|reference| reference.id).collect(),
            variables: Variables::new(ast),
        }
    }

    fn conflicts(&self, ast: &Ast, owner: Id) -> bool {
        self.declared.len() + self.undeclared.len() > MAX_DECLARATIONS
            || ast.kind(owner) == K::Catch && self.variables.redeclare(ast, owner)
            || self.undeclared.iter().any(|&id| ast.contains(owner, id))
            || self
                .declared
                .iter()
                .any(|&(name, scope)| ast.contains(owner, name) || ast.contains(scope, owner))
    }
}

fn rename<'r>(
    ast: &Ast,
    name: Id,
    refs: impl Iterator<Item = &'r Ref>,
) -> Vec<(std::ops::Range<usize>, String)> {
    let uses = refs.map(|reference| {
        let id = reference.id;
        let text = if ast.is(id, &[K::ShorthandProp, K::ShorthandPattern]) {
            format!("{}: {ERROR}", ast.text(id))
        } else {
            ERROR.to_owned()
        };
        (ast.range(id), text)
    });
    std::iter::once((ast.range(name), ERROR.to_owned()))
        .chain(uses)
        .collect()
}

pub fn unused_catch_bindings(ctx: &mut Ctx) {
    let ast = ctx.ast;
    let symbols = ctx.scopes.symbols.iter();
    let used: HashSet<Id> = symbols
        .filter(|symbol| symbol.flags & flag::CATCH != 0 && !symbol.refs.is_empty())
        .flat_map(|symbol| symbol.decls.iter().map(|decl| decl.node))
        .collect();
    let variables = Variables::new(ast);
    for id in 0..ast.nodes.len() {
        if ast.kind(id) != K::Catch || used.contains(&id) {
            continue;
        }
        let (Some(parameter), Some(body)) = (ast.field(id, F::Parameter), ast.field(id, F::Body))
        else {
            continue;
        };
        let has_default = ast
            .subtree(parameter)
            .any(|part| ast.is(part, &[K::AssignPattern, K::ObjectAssignPattern]));
        let is_redeclared = variables.redeclare(ast, id);
        if has_default || is_redeclared {
            continue;
        }
        let keyword = ast.range(id).start + "catch".len();
        let fix = ctx.replace(false, keyword..ast.range(body).start, " ");
        ctx.report_fix(
            OPTIONAL_CATCH,
            parameter,
            "Omit the unused parameter if the target supports optional catch bindings",
            fix,
        );
    }
}

struct Variables<'a>(HashMap<&'a str, Vec<Id>>);

impl<'a> Variables<'a> {
    fn new(ast: &Ast<'a>) -> Self {
        let mut names: HashMap<_, Vec<_>> = HashMap::new();
        for id in 0..ast.nodes.len() {
            if ast.kind(id) == K::Declarator && ast.parent_kind(id) == K::VarDecl {
                for name in ast
                    .field(id, F::Name)
                    .into_iter()
                    .flat_map(|name| pattern_names(ast, name))
                {
                    names.entry(ast.text(name)).or_default().push(name);
                }
            }
        }
        Self(names)
    }

    /// Whether a `var` in the `catch` clause has the name of its parameter, which it assigns to.
    fn redeclare(&self, ast: &Ast, clause: Id) -> bool {
        let parameter = ast.field(clause, F::Parameter);
        let names = parameter.map_or(Vec::new(), |parameter| pattern_names(ast, parameter));
        names.into_iter().any(|name| {
            self.0.get(ast.text(name)).is_some_and(|variables| {
                let after = variables.partition_point(|&variable| variable <= name);
                variables
                    .get(after)
                    .is_some_and(|&variable| ast.contains(clause, variable))
            })
        })
    }
}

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
