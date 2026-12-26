//! Names that nothing uses.

use std::collections::{HashMap, HashSet};

use super::super::ast::{Ast, F, Id, K, Node};
use super::super::scope::{Access, MAX_DECLARATIONS, Ref, Symbol, SymbolId, flag};
use super::super::{Ctx, Fix, whole_line};
use super::bindings::is_exported;

// code-gauge-allow functionCognitiveComplexity -- the exemptions apply in order to one binding
// code-gauge-allow functionNcss -- the exemptions apply in order to one binding
pub fn check(ctx: &mut Ctx) {
    let ast = ctx.ast;
    let scopes = ctx.scopes;
    let prefixed: HashSet<&str> = scopes
        .symbols
        .iter()
        .filter_map(|symbol| symbol.name.strip_prefix('_'))
        .collect();
    let factories = jsx_factories(ctx);
    let used: Vec<bool> = scopes
        .symbols
        .iter()
        .enumerate()
        .map(|(id, symbol)| scopes.refs_of(symbol).any(|r| is_use(ctx, id, symbol, r)))
        .collect();
    // The last parameter of each list that something needs. A caller has to pass the ones before it.
    let mut last_used: HashMap<Id, Id> = HashMap::new();
    for (symbol, used) in scopes
        .symbols
        .iter()
        .zip(&used)
        .filter(|(symbol, _)| symbol.flags & flag::PARAM != 0)
    {
        for decl in &symbol.decls {
            if let Some(list) = ast
                .parent(decl.node)
                .filter(|_| *used || ast.is_parameter_property(decl.node))
            {
                let last = last_used.entry(list).or_default();
                *last = decl.node.max(*last);
            }
        }
    }
    let mut effects: HashMap<Id, bool> = HashMap::new();
    let export_lists = export_lists(ast);
    let only_declares = ctx.typescript && only_declares(ast);
    for (symbol, used) in scopes.symbols.iter().zip(&used) {
        let Some(decl) = symbol.decls.first() else {
            continue;
        };
        if *used
            || symbol.name.starts_with('_')
            || symbol.flags & (flag::SELF_NAME | flag::ENUM_MEMBER) != 0
            || symbol.scope == 0 && (ctx.is_script || factories.contains(symbol.name))
            || is_exempt(ctx, symbol, &last_used)
            || symbol.decls.iter().any(|decl| is_exported(ast, decl.node))
            || ast.nodes[decl.node].ambient
            || symbol
                .decls
                .iter()
                .all(|decl| is_implicit_export(ast, decl.node, only_declares, &export_lists))
        {
            continue;
        }
        let name = symbol.name;
        let message = if symbol.flags & flag::PARAM != 0 {
            let advice = if is_documented(ast, decl.node) {
                "start its name with `_` here and in its `@param` tag, or remove both and the arguments that callers pass"
            } else {
                "remove it or start its name with `_`"
            };
            format!("The parameter `{name}` is never used; {advice}")
        } else if ast.field(decl.node, F::Parameter) == Some(decl.name)
            && ast.kind(decl.node) == K::Catch
        {
            format!(
                "The caught `{name}` is never used; write `catch {{` without it or start its name with `_`"
            )
        } else if symbol.flags & flag::IMPORT != 0 {
            format!("The import `{name}` is never used; remove it")
        } else if symbol.written {
            format!("`{name}` is assigned but its value is never read; remove it")
        } else if ast.kind(decl.node) == K::Declarator
            && ast.field(decl.node, F::Value).is_some_and(|value| {
                *effects
                    .entry(value)
                    .or_insert_with(|| ast.has_effects(value))
            })
        {
            format!("`{name}` is never used; remove it, but keep its value if that has an effect")
        } else {
            format!("`{name}` is never used; remove it")
        };
        ctx.report_fix(
            "no-unused-vars",
            decl.name,
            message,
            removal(ctx, symbol, &prefixed),
        );
    }
}

/// The blocks that contain `export { a }`, `export default a`, or `export = a`.
fn export_lists(ast: &Ast) -> HashSet<Id> {
    ast.children(0)
        .chain((0..ast.nodes.len()).filter(|&id| ast.kind(id) == K::ExportClause))
        .filter_map(|id| match ast.kind(id) {
            K::ExportClause => ast.parent(ast.parent(id)?),
            K::ExportStatement
                if ast.field(id, F::Value).is_some() || ast.token(id, "=").is_some() =>
            {
                ast.parent(id)
            }
            _ => None,
        })
        .collect()
}

/// Whether the file has only types and declarations, so that it may be a declaration file.
fn only_declares(ast: &Ast) -> bool {
    (0..ast.nodes.len()).all(|id| match ast.kind(id) {
        K::ExpressionStatement => ast
            .first(id)
            .is_some_and(|value| ast.kind(value) == K::Namespace),
        K::Declarator => ast.nodes[id].ambient || ast.field(id, F::Value).is_none(),
        // A declaration file needs `declare` or `export` before a class.
        K::ClassDecl => {
            let is_exported = ast
                .parent(id)
                .is_some_and(|parent| ast.kind(parent) == K::ExportStatement);
            (is_exported || ast.nodes[id].ambient) && !super::classes::has_code(ast, id)
        }
        K::FunctionDecl | K::GeneratorDecl => false,
        _ => true,
    })
}

/// Whether a declaration file exports the declaration although it has no `export`.
/// Such a file looks like any other, so this accepts every declaration without code, and nested
/// namespaces whatever they contain.
fn is_implicit_export(
    ast: &Ast,
    node: Id,
    only_declares: bool,
    export_lists: &HashSet<Id>,
) -> bool {
    let (statement, has_code) = match ast.kind(node) {
        K::Interface | K::TypeAlias | K::FunctionSig | K::Enum | K::Module => (node, false),
        // The grammar reads some of these as an expression.
        K::Namespace => {
            let parent = ast.parent(node);
            let statement = parent.filter(|&id| ast.kind(id) == K::ExpressionStatement);
            (statement.unwrap_or(node), false)
        }
        K::ClassDecl | K::AbstractClassDecl => (node, super::classes::has_code(ast, node)),
        K::Declarator => (
            ast.parent(node).unwrap_or(node),
            ast.field(node, F::Value).is_some(),
        ),
        _ => return false,
    };
    !has_code
        && ast.parent(statement).is_some_and(|block| {
            let is_exporting = match ast.parent(block) {
                Some(namespace) => ast.is(namespace, &[K::Namespace, K::Module]),
                None => only_declares,
            };
            is_exporting && !export_lists.contains(&block)
        })
}

/// The module-level names that compiled JSX refers to although the source does not.
fn jsx_factories<'a>(ctx: &Ctx<'a, '_>) -> HashSet<&'a str> {
    let ast = ctx.ast;
    let is_jsx = |node: &Node| matches!(node.kind, K::JsxOpening | K::JsxSelfClosing);
    if !ast.nodes.iter().any(is_jsx) {
        return HashSet::new();
    }
    // `h` and `Fragment` are the names that Preact and similar libraries document.
    let mut factories = HashSet::from(["React", "h"]);
    if ctx
        .scopes
        .symbols
        .iter()
        .any(|symbol| symbol.scope == 0 && symbol.name == "h")
    {
        factories.insert("Fragment");
    }
    for comment in &ast.comments {
        let mut words = ast.src[comment.clone()].split_whitespace();
        while let Some(word) = words.next() {
            if matches!(word, "@jsx" | "@jsxFrag")
                && let Some(name) = words.next()
            {
                factories.extend(name.split('.').next());
            }
        }
    }
    factories
}

fn is_use(ctx: &Ctx, id: SymbolId, symbol: &Symbol, reference: &Ref) -> bool {
    let ast = ctx.ast;
    let at = reference.id;
    if reference.access == Access::Write {
        return ast
            .ancestors(at)
            .take(2)
            .any(|each| ast.kind(each) == K::ForIn && returns_at_once(ast, each));
    }
    // A function, class, or type that only refers to itself is not used.
    let inside = symbol
        .decls
        .iter()
        .take(MAX_DECLARATIONS)
        .any(|decl| match ast.kind(decl.node) {
            K::Declarator => ast.field(decl.node, F::Value).is_some_and(|value| {
                let value = ast.peel_types(value);
                ast.is(value, &[K::Function, K::Generator, K::Arrow, K::Class])
                    && ast.contains(value, at)
            }),
            K::FunctionDecl
            | K::GeneratorDecl
            | K::ClassDecl
            | K::AbstractClassDecl
            | K::Interface
            | K::TypeAlias
            | K::Enum
            | K::Namespace => ast.contains(decl.node, at) && decl.name != at,
            _ => false,
        });
    if inside {
        return false;
    }
    match reference.access {
        Access::ReadWrite => ast
            .ancestors(at)
            .find(|&outer| ast.is(outer, &[K::AugAssign, K::Update]))
            .is_none_or(|update| {
                // The value decides whether `done ||= start()` runs the right side.
                matches!(ast.operator(update), "&&=" | "||=" | "??=")
                    || !is_value_unused(ast, update)
            }),
        Access::Read => !is_read_for_itself(ctx, id, at),
        _ => true,
    }
}

/// Whether the read only computes the next value of the same variable, as in `x = x + 1`.
fn is_read_for_itself(ctx: &Ctx, id: SymbolId, at: Id) -> bool {
    let ast = ctx.ast;
    let mut child = at;
    for outer in ast.near_ancestors(at) {
        match ast.kind(outer) {
            K::Assign if ast.field_of(child) == F::Right => {
                let target = ast.field(outer, F::Left);
                if target.is_some_and(|target| ctx.scopes.resolve(target) == Some(id)) {
                    return is_value_unused(ast, outer);
                }
            }
            // `tail = tail.next = item` changes the object that the variable holds.
            K::Assign | K::AugAssign | K::Update if ast.field_of(child) != F::Right => {
                return false;
            }
            // The code that receives the value may do more with it than compute the next one.
            K::Call | K::New | K::Await | K::Yield => return false,
            K::Block | K::ExpressionStatement | K::ClassBody => return false,
            _ if ast.is_function(outer) => return false,
            _ => {}
        }
        child = outer;
    }
    false
}

pub fn is_value_unused(ast: &Ast, expression: Id) -> bool {
    let mut id = ast.unpeel(expression);
    while let Some(parent) = ast.parent(id) {
        match ast.kind(parent) {
            K::ExpressionStatement => return true,
            K::For => return matches!(ast.field_of(id), F::Initializer | F::Increment),
            K::Sequence if ast.next(id).is_some() => return true,
            K::Sequence => id = ast.unpeel(parent),
            _ => return false,
        }
    }
    false
}

fn is_exempt(ctx: &Ctx, symbol: &Symbol, last_used: &HashMap<Id, Id>) -> bool {
    let ast = ctx.ast;
    symbol.decls.iter().any(|decl| match ast.kind(decl.node) {
        // A resource is declared for its disposal.
        K::Declarator => {
            ast.parent_kind(decl.node) == K::UsingDecl || omits_property(ast, decl.name)
        }
        K::ForIn => {
            let kind = ast
                .field(decl.node, F::Kind)
                .map_or("", |kind| ast.text(kind));
            matches!(kind, "using" | "await") || returns_at_once(ast, decl.node)
        }
        K::MappedClause => true,
        _ if symbol.flags & flag::PARAM != 0 => {
            is_exempt_parameter(ast, decl.node, decl.name, last_used)
        }
        _ => false,
    })
}

/// Whether the name only leaves its property out of the rest, as in `const { a, ...rest } = b`.
fn omits_property(ast: &Ast, name: Id) -> bool {
    let mut id = name;
    while let Some(parent) = ast.parent(id) {
        match ast.kind(parent) {
            K::ObjectPattern => {
                // The rest is the last part and holds only a name, which precedes the `}`.
                let last = ast.parent(ast.last(parent) - 1);
                return ast.kind(id) != K::Rest
                    && last.is_some_and(|last| {
                        ast.kind(last) == K::Rest && ast.parent(last) == Some(parent)
                    });
            }
            K::PairPattern | K::ObjectAssignPattern | K::AssignPattern => id = parent,
            _ => return false,
        }
    }
    false
}

/// `for (const key in object) return false` tests whether there is a key.
fn returns_at_once(ast: &Ast, each: Id) -> bool {
    let first = ast
        .field(each, F::Body)
        .and_then(|body| match ast.kind(body) {
            K::Block => ast.first(body),
            _ => Some(body),
        });
    ast.field(each, F::Operator)
        .is_some_and(|operator| ast.text(operator) == "in")
        && first.is_some_and(|first| ast.kind(first) == K::Return)
}

fn is_exempt_parameter(ast: &Ast, parameter: Id, name: Id, last_used: &HashMap<Id, Id>) -> bool {
    let Some(list) = ast.parent(parameter) else {
        return true;
    };
    let function = if ast.kind(list) == K::Params {
        ast.parent(list)
    } else {
        Some(list)
    };
    let Some(function) = function.filter(|&function| ast.is_function(function)) else {
        return true;
    };
    if ast.kind(list) != K::Params {
        return false;
    }
    // The overridden method or the interface decides the parameters.
    if ast
        .children(function)
        .any(|part| ast.kind(part) == K::OverrideModifier)
        || may_implement_interface(ast, function)
    {
        return true;
    }
    let parameters: Vec<Id> = ast.children(list).take(5).collect();
    // Express recognizes an error handler by its four parameters.
    let error = if ast.is(parameters[0], &[K::RequiredParam, K::OptionalParam]) {
        ast.field(parameters[0], F::Pattern)
    } else {
        Some(parameters[0])
    };
    let error_handler = parameters.len() == 4
        && error.is_some_and(|error| {
            let names = ["err", "error", "_err", "_error", "e", "_"];
            names.contains(&ast.text(error))
        });
    ast.is_parameter_property(parameter)
        || ast.token(function, "set").is_some()
        || error_handler
        || omits_property(ast, name)
        || last_used.get(&list).is_some_and(|&last| parameter < last)
}

fn may_implement_interface(ast: &Ast, function: Id) -> bool {
    let is_public_method = ast.kind(function) == K::Method
        && ast.token(function, "static").is_none()
        && ast
            .field(function, F::Name)
            .is_some_and(|name| ast.kind(name) != K::PrivateId && ast.text(name) != "constructor")
        && !ast
            .children(function)
            .any(|part| ast.kind(part) == K::AccessModifier && ast.text(part) != "public");
    let class = ast
        .parent(function)
        .filter(|&body| ast.kind(body) == K::ClassBody)
        .and_then(|body| ast.parent(body));
    is_public_method
        && class.is_some_and(|class| {
            ast.children(class)
                .filter(|&part| ast.kind(part) == K::ClassHeritage)
                .flat_map(|heritage| ast.children(heritage))
                .any(|part| ast.kind(part) == K::ImplementsClause)
        })
}

// code-gauge-allow functionCognitiveComplexity -- one flat match states what each kind of declaration leaves behind
// code-gauge-allow functionNcss -- one flat match states what each kind of declaration leaves behind
fn removal(ctx: &Ctx, symbol: &Symbol, prefixed: &HashSet<&str>) -> Option<Fix> {
    let ast = ctx.ast;
    let [decl] = symbol.decls.as_slice() else {
        return None;
    };
    if symbol.written {
        return None;
    }
    let node = decl.node;
    match ast.kind(node) {
        K::ImportSpecifier => {
            if let Some(fix) = remove_item(ctx, node) {
                return Some(fix);
            }
            let list = ast.parent(node)?;
            if ast.children(list).nth(1).is_some() {
                return None;
            }
            let clause = ast.parent(list)?;
            if ast.children(clause).count() > 1 {
                // The default import and its comma stay before the list.
                let default = ast.first(clause)?;
                return ctx.replace(false, ast.range(default).end..ast.range(list).end, "");
            }
            ctx.delete_statement(false, ast.parent(clause)?)
        }
        K::ImportClause if ast.children(node).count() == 1 => {
            ctx.delete_statement(false, ast.parent(node)?)
        }
        K::ImportClause => {
            let rest = ast.children(node).nth(1)?;
            ctx.replace(false, ast.range(node).start..ast.range(rest).start, "")
        }
        K::NamespaceImport => {
            let clause = ast.parent(node)?;
            (ast.children(clause).count() == 1)
                .then(|| ctx.delete_statement(false, ast.parent(clause)?))
                .flatten()
        }
        K::ImportRequire => ctx.delete_statement(false, ast.parent(node)?),
        K::Declarator => {
            let list = ast.parent(node)?;
            let kept = ast.kind(ast.field(node, F::Name)?) != K::Ident
                || ast
                    .field(node, F::Value)
                    .is_some_and(|value| ast.has_effects(value) || reads_member(ast, value));
            if kept {
                return None;
            }
            if ast
                .children(list)
                .filter(|&child| ast.kind(child) == K::Declarator)
                .nth(1)
                .is_some()
            {
                remove_item(ctx, node)
            } else {
                ctx.delete_statement(false, list)
            }
        }
        K::FunctionDecl | K::GeneratorDecl | K::TypeAlias | K::Interface | K::Enum => {
            ctx.delete_statement(false, node)
        }
        K::Catch if ast.field(node, F::Parameter) == Some(decl.name) => {
            let keyword = ast.token(node, "catch")?;
            let close = ast.token(node, ")")?;
            ctx.replace(false, ast.range(keyword).end..ast.range(close).end, "")
        }
        _ if symbol.flags & flag::PARAM != 0 && ast.kind(decl.name) == K::Ident => {
            let start = ast.range(decl.name).start;
            (!prefixed.contains(symbol.name) && !is_documented(ast, node)).then(|| Fix {
                safe: false,
                edits: vec![(start..start, "_".to_owned())],
            })
        }
        _ => None,
    }
}

/// Whether a JSDoc comment describes the parameters of the function around the parameter, so that
/// renaming one would leave its description and its type behind.
fn is_documented(ast: &Ast, parameter: Id) -> bool {
    let mut in_function = false;
    for outer in ast.near_ancestors(parameter) {
        if in_function && (ast.is_function(outer) || ast.is(outer, &[K::Block, K::ClassBody])) {
            return false;
        }
        in_function |= ast.is_function(outer);
        if in_function && ast.is_after_param_comment(outer) {
            return true;
        }
    }
    false
}

/// Whether evaluating the expression may call a getter.
fn reads_member(ast: &Ast, value: Id) -> bool {
    let mut id = value;
    while id <= ast.last(value) {
        if ast.is_function(id) {
            id = ast.last(id) + 1;
            continue;
        }
        if ast.is(id, &[K::Member, K::Subscript, K::Spread]) {
            return true;
        }
        id += 1;
    }
    false
}

/// Removes an item of a comma-separated list with one comma, or `None` for the only item.
fn remove_item(ctx: &Ctx, item: Id) -> Option<Fix> {
    let ast = ctx.ast;
    let range = ast.range(item);
    let is_comma = |&token: &Id| ast.text(token) == ",";
    let previous = ast.previous(item).filter(is_comma);
    if let Some(comma) = ast.next(item).filter(is_comma)
        && let Some(next) = ast.next(comma)
    {
        if previous.is_none() && !ast.nodes[next].named {
            return None;
        }
        // Keep the closing brace where it is when the item is the last one.
        let end = if ast.nodes[next].named {
            ast.range(next).start
        } else {
            ast.range(comma).end
        };
        let through_comma = range.start..ast.range(comma).end;
        let line = whole_line(ast.src, through_comma.clone());
        return ctx.replace(
            false,
            if line != through_comma {
                line
            } else {
                range.start..end
            },
            "",
        );
    }
    ctx.replace(false, ast.range(previous?).start..range.end, "")
}

pub fn label(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(label), Some(body)) = (ast.field(id, F::Label), ast.field(id, F::Body)) else {
        return;
    };
    let name = ast.text(label);
    if !ctx.flow.is_label_used(id) {
        // `{ a: 1 }` in statement position and `"use strict"` after a label would change meaning.
        let plain = ast.is_loop(body) || ast.is(body, &[K::Block, K::Switch]);
        let fix = if plain {
            ctx.replace(true, ast.range(label).start..ast.range(body).start, "")
        } else {
            None
        };
        ctx.report_fix(
            "no-unused-labels",
            label,
            format!("No `break` or `continue` uses the label `{name}`; remove it"),
            fix,
        );
    }
}
