//! Functions that need nothing of the function that they are declared in.

use std::collections::{HashMap, HashSet};

use super::super::super::Ctx;
use super::super::super::ast::{Ast, F, Id, K};
use super::super::super::scope::{MAX_DECLARATIONS, SymbolId, flag};
use super::SCOPING;

/// How deep in other functions a function is checked, because each level looks at its content.
const MAX_DEPTH: u32 = 100;

pub fn check(ctx: &mut Ctx) {
    let ast = ctx.ast;
    let places = Places::new(ast);
    let mut uses = Uses::new(ctx, &places);
    for id in 0..ast.nodes.len() {
        let Some((name, reported)) = candidate(ast, &places, id) else {
            continue;
        };
        if !uses.captures(ctx, id) {
            let name = ctx.ast.text(name);
            ctx.report(
                SCOPING,
                reported,
                format!("`{name}` uses nothing of the function around it; move it out"),
            );
        }
    }
}

/// The name of a function that a caller could declare further out, and the node to report.
fn candidate(ast: &Ast, places: &Places, id: Id) -> Option<(Id, Id)> {
    if !ast.is(
        id,
        &[
            K::Arrow,
            K::Function,
            K::Generator,
            K::FunctionDecl,
            K::GeneratorDecl,
        ],
    ) {
        return None;
    }
    if places.depths[id] > MAX_DEPTH {
        return None;
    }
    let outer = ast
        .ancestors(id)
        .find(|&outer| ast.kind(outer) != K::Paren)?;
    let declarator = Some(outer).filter(|&outer| ast.kind(outer) == K::Declarator);
    let variable = declarator
        .and_then(|declarator| ast.field(declarator, F::Name))
        .filter(|&name| ast.kind(name) == K::Ident);
    let own = ast.field(id, F::Name);
    let name = variable.or(own)?;
    let is_hoisted = variable.is_some() && ast.parent_kind(outer) == K::VarDecl;
    let own_scope = places.scope_of(id);
    let scope = if is_hoisted {
        let is_outer = |&outer: &Id| ast.is_function(outer) || is_file_scope(ast, outer);
        ast.near_ancestors(id).find(is_outer)?
    } else {
        own_scope
    };
    // A caller gets a function in a `return` or an argument, so it stays at its place.
    let is_passed = ast.kind(outer) == K::Return || ast.parent_kind(id) == K::Args;
    if is_file_scope(ast, scope)
        || is_file_scope(ast, own_scope) && ast.kind(id) != K::Arrow
        || is_passed
        || is_in_called_function(ast, id)
        || is_in_hook(ast, own_scope)
    {
        return None;
    }
    let keyword = ast.token(id, "function");
    let reported = if ast.kind(id) == K::Arrow {
        name
    } else {
        own.or(keyword)?
    };
    Some((name, reported))
}

fn is_file_scope(ast: &Ast, scope: Id) -> bool {
    ast.is(scope, &[K::Program, K::Module, K::Namespace])
}

/// The scope around each node and the number of functions around it.
struct Places {
    scopes: Vec<Id>,
    depths: Vec<u32>,
}

impl Places {
    fn new(ast: &Ast) -> Self {
        let count = ast.nodes.len();
        let (mut scopes, mut depths) = (Vec::with_capacity(count), Vec::with_capacity(count));
        for id in 0..count {
            let (scope, depth) = match ast.parent(id) {
                Some(parent) => (
                    if is_scope(ast, parent) {
                        parent
                    } else {
                        scopes[parent]
                    },
                    depths[parent] + u32::from(ast.is_function(parent)),
                ),
                None => (id, 0),
            };
            scopes.push(scope);
            depths.push(depth);
        }
        Self { scopes, depths }
    }

    /// The nearest node around `id` that declares names of its own, or the root for the root.
    fn scope_of(&self, id: Id) -> Id {
        self.scopes[id]
    }
}

fn is_scope(ast: &Ast, id: Id) -> bool {
    match ast.kind(id) {
        K::Block => !ast.parent(id).is_some_and(|owner| {
            ast.is_function(owner) || ast.is(owner, &[K::Module, K::Namespace])
        }),
        K::Program
        | K::Module
        | K::Namespace
        | K::For
        | K::ForIn
        | K::Switch
        | K::Catch
        | K::Class
        | K::ClassDecl
        | K::AbstractClassDecl
        | K::StaticBlock
        | K::Interface
        | K::TypeAlias
        | K::FunctionType
        | K::ConstructorType
        | K::FunctionSig
        | K::MethodSig
        | K::CallSig
        | K::ConstructSig
        | K::ConditionalType => true,
        _ => ast.is_function(id),
    }
}

/// Whether the function is a statement of a function that runs at once.
fn is_in_called_function(ast: &Ast, id: Id) -> bool {
    let owner = ast
        .parent(id)
        .filter(|&body| ast.kind(body) == K::Block)
        .and_then(|body| ast.parent(body))
        .filter(|&owner| ast.is_function(owner));
    let mut outer = owner;
    while let Some(paren) = outer
        .and_then(|outer| ast.parent(outer))
        .filter(|&paren| ast.kind(paren) == K::Paren)
    {
        outer = Some(paren);
    }
    outer.is_some_and(|outer| {
        ast.field_of(outer) == F::Function && ast.parent_kind(outer) == K::Call
    })
}

fn is_in_hook(ast: &Ast, scope: Id) -> bool {
    let is_hook_name = |name: &str| {
        name.strip_prefix("use").is_some_and(|rest| {
            rest.chars()
                .next()
                .is_none_or(|c| c.is_uppercase() || c.is_ascii_digit())
        })
    };
    let callee = ast
        .parent(scope)
        .filter(|&args| ast.is_function(scope) && ast.kind(args) == K::Args)
        .and_then(|args| ast.parent(args))
        .and_then(|call| ast.field(call, F::Function));
    callee.is_some_and(|callee| match ast.kind(callee) {
        K::Ident => is_hook_name(ast.text(callee)),
        K::Member => {
            ast.property_name(callee).is_some_and(is_hook_name)
                && ast.field(callee, F::Object).is_some_and(|object| {
                    ast.kind(object) == K::Ident
                        && ast
                            .text(object)
                            .starts_with(|c: char| c.is_ascii_uppercase())
                })
        }
        _ => false,
    })
}

/// What functions use of the code around them, collected once for all functions of the file.
struct Uses<'a, 'p> {
    places: &'p Places,
    /// The arrow functions with the `this`, `super`, or `new.target` of the code around them.
    this: HashSet<Id>,
    evals: Vec<Id>,
    /// The scopes that directly use a symbol.
    scopes: HashMap<SymbolId, HashSet<Id>>,
    /// The private names that a class declares.
    private_names: HashMap<Id, HashSet<&'a str>>,
}

impl<'a, 'p> Uses<'a, 'p> {
    fn new(ctx: &Ctx<'a, '_>, places: &'p Places) -> Self {
        let is_eval = |id: &Id| {
            ctx.ast.field_of(*id) == F::Function
                && ctx.ast.parent_kind(*id) == K::Call
                && ctx.global(*id, "eval")
        };
        Self {
            places,
            this: uses_of_this(ctx.ast),
            evals: (0..ctx.ast.nodes.len()).filter(is_eval).collect(),
            scopes: HashMap::new(),
            private_names: HashMap::new(),
        }
    }

    /// Whether the function needs something that is out of reach further out.
    fn captures(&mut self, ctx: &Ctx<'a, '_>, id: Id) -> bool {
        let ast = ctx.ast;
        let scope = self.places.scope_of(id);
        if self.this.contains(&id) || self.uses_private_name(ast, id, scope) {
            return true;
        }
        let mut seen = HashSet::new();
        let refs = &ctx.scopes.refs;
        let first = refs.partition_point(|reference| reference.id <= id);
        refs[first..]
            .iter()
            .take_while(|reference| reference.id <= ast.last(id))
            .filter(|reference| !is_ignored(ast, id, reference.id))
            .filter_map(|reference| reference.symbol)
            .any(|symbol| seen.insert(symbol) && self.captures_symbol(ctx, id, scope, symbol))
    }

    fn captures_symbol(&mut self, ctx: &Ctx, id: Id, scope: Id, symbol: SymbolId) -> bool {
        let ast = ctx.ast;
        let declared = &ctx.scopes.symbols[symbol];
        let Some(decl) = declared.decls.first() else {
            return false;
        };
        if declared.flags & flag::IMPORT != 0 || ast.contains(id, decl.name) {
            return false;
        }
        let first_eval = self.evals.partition_point(|&eval| eval < scope);
        if !ast.is_function(scope)
            || is_class(ast, decl.node) && self.places.scope_of(scope) == decl.node
            || declared
                .decls
                .iter()
                .take(MAX_DECLARATIONS)
                .any(|decl| ast.contains(scope, decl.name))
            || self
                .evals
                .get(first_eval)
                .is_some_and(|&eval| ast.contains(scope, eval))
        {
            return true;
        }
        // Moving the function out must not leave behind the last use of what the outer one shares.
        let places = self.places;
        self.scopes
            .entry(symbol)
            .or_insert_with(|| {
                let refs = ctx.scopes.refs_of(declared);
                refs.map(|reference| places.scope_of(reference.id))
                    .collect()
            })
            .contains(&scope)
    }

    /// Whether the function uses a private name that only the class around `scope` can use.
    fn uses_private_name(&mut self, ast: &Ast<'a>, id: Id, scope: Id) -> bool {
        if !ast.text(id).contains('#') {
            return false;
        }
        let mut destination = self.places.scope_of(scope);
        while is_class(ast, destination) {
            destination = self.places.scope_of(destination);
        }
        ast.subtree(id)
            .filter(|&name| ast.kind(name) == K::PrivateId)
            .any(|name| {
                let class = ast.near_ancestors(name).find(|&class| {
                    is_class(ast, class) && self.declares(ast, class, ast.text(name))
                });
                class.is_some_and(|class| {
                    !ast.contains(id, class) && !ast.contains(class, destination)
                })
            })
    }

    fn declares(&mut self, ast: &Ast<'a>, class: Id, name: &str) -> bool {
        let names = self.private_names.entry(class).or_insert_with(|| {
            let members = ast.field(class, F::Body).into_iter();
            members
                .flat_map(|body| ast.children(body))
                .filter_map(|member| ast.field(member, F::Name))
                .filter(|&name| ast.kind(name) == K::PrivateId)
                .map(|name| ast.text(name))
                .collect()
        });
        names.contains(name)
    }
}

fn is_class(ast: &Ast, id: Id) -> bool {
    ast.is(id, &[K::Class, K::ClassDecl, K::AbstractClassDecl])
}

/// The arrow functions that use the `this`, `super`, or `new.target` of the code around them.
fn uses_of_this(ast: &Ast) -> HashSet<Id> {
    let mut seen = HashSet::new();
    for id in 0..ast.nodes.len() {
        let is_use = match ast.kind(id) {
            // `this: T` declares the type of `this` for a function type.
            K::This => ast.field_of(id) != F::Pattern,
            K::Super => true,
            K::MetaProperty => ast.text(id).starts_with("new"),
            _ => false,
        };
        if !is_use {
            continue;
        }
        let mut at = id;
        while let Some(outer) = ast.parent(at) {
            let has_own = ast.is_function(outer) && ast.kind(outer) != K::Arrow
                || ast.kind(outer) == K::StaticBlock
                || ast.kind(outer) == K::Field && ast.field_of(at) == F::Value;
            if has_own || !seen.insert(outer) {
                break;
            }
            at = outer;
        }
    }
    seen.retain(|&id| ast.kind(id) == K::Arrow);
    seen
}

/// Whether a use says nothing about what the function needs: the types around its body, and the
/// names of JSX elements.
fn is_ignored(ast: &Ast, function: Id, id: Id) -> bool {
    let part = [F::Parameters, F::Parameter, F::Body]
        .into_iter()
        .filter_map(|field| ast.field(function, field))
        .find(|&part| ast.contains(part, id));
    let mut name = id;
    while ast.parent_kind(name) == K::Member {
        name = ast.parent(name).unwrap_or(0);
    }
    part.is_none()
        || ast.field_of(name) == F::Name
            && matches!(ast.parent_kind(name), K::JsxOpening | K::JsxSelfClosing)
}
