//! Statements that only name a variable or function of the file, such as `count;` and `app.start;`.

use super::super::Ctx;
use super::super::ast::{F, Id, K};
use super::super::scope::Symbol;

/// How many members of a class or object to search for a name.
const MAX_MEMBERS: usize = 200;

/// Describes a statement whose value only names something, or returns nothing for other values.
/// The caller accepts other reads, which may run a getter or subscribe to a value.
pub fn describe(ctx: &Ctx, statement: Id, value: Id) -> Option<String> {
    let ast = ctx.ast;
    let mut value = ast.peel(value);
    while ast.kind(value) == K::Binary && matches!(ast.operator(value), "&&" | "||" | "??") {
        value = ast.peel(ast.field(value, F::Right)?);
    }
    let text = ast.text(value);
    let is_function = match ast.kind(value) {
        K::Ident => {
            let symbol = &ctx.scopes.symbols[ctx.scopes.resolve(value)?];
            if is_rune(ctx, symbol) || is_exhaustiveness_check(ctx, symbol) {
                return None;
            }
            symbol.decls.iter().take(1).any(|decl| {
                let named = ast.is(decl.node, &[K::FunctionDecl, K::GeneratorDecl]);
                named || !symbol.written && is_function_value(ctx, decl.node)
            })
        }
        K::Member if !ast.is_after_type_comment(statement) => {
            method_named(ctx, value)?;
            true
        }
        _ => return None,
    };
    Some(if is_function {
        format!("`{text}` only names the function; write `{text}()` to call it, or remove it")
    } else {
        format!(
            "`{text}` does nothing on its own; use its value, remove it, or write `void {text}` to mark it as used"
        )
    })
}

/// Whether reading the variable of a Svelte file subscribes to it, as after `let a = $state(0)`.
fn is_rune(ctx: &Ctx, symbol: &Symbol) -> bool {
    let ast = ctx.ast;
    symbol.decls.iter().take(1).any(|decl| {
        let call = Some(decl.node)
            .filter(|&node| ast.kind(node) == K::Declarator)
            .and_then(|node| ast.field(node, F::Value))
            .and_then(|value| ast.callee(ast.peel_types(value)));
        call.map(|callee| ast.field(callee, F::Object).unwrap_or(callee))
            .is_some_and(|rune| {
                ctx.scopes.is_unresolved(rune)
                    && matches!(
                        ast.text(rune),
                        "$state" | "$derived" | "$props" | "$bindable"
                    )
            })
    })
}

/// Whether the variable makes the compiler check that no case is left, as in `const rest: never = kind`.
fn is_exhaustiveness_check(ctx: &Ctx, symbol: &Symbol) -> bool {
    let ast = ctx.ast;
    symbol.decls.iter().take(1).any(|decl| {
        ast.kind(decl.node) == K::Declarator
            && ast
                .field(decl.node, F::Type)
                .and_then(|annotation| ast.first(annotation))
                .is_some_and(|kind| ast.text(kind) == "never")
    })
}

/// The method in the file that a member such as `this.start` names.
// code-gauge-allow functionNcss -- finding the owner and finding its member are two steps of one lookup
fn method_named(ctx: &Ctx, member: Id) -> Option<Id> {
    let ast = ctx.ast;
    let name = ast.property_name(member)?;
    let object = ast.peel(ast.field(member, F::Object)?);
    let owner = match ast.kind(object) {
        K::This => {
            let method = ast
                .near_ancestors(member)
                .find(|&outer| ast.is_function(outer) && ast.kind(outer) != K::Arrow)?;
            ast.parent(method).filter(|_| ast.kind(method) == K::Method)
        }
        K::Ident => {
            let class = |name| {
                let symbol = &ctx.scopes.symbols[ctx.scopes.resolve(name)?];
                let node = symbol.decls.first()?.node;
                ast.field(node, F::Body)
                    .filter(|_| ast.kind(node) == K::ClassDecl && !symbol.written)
            };
            match ctx.scopes.constant_value(ast, object) {
                Some(value) if ast.kind(value) == K::New => ast.callee(value).and_then(class),
                Some(value) => Some(value),
                None => class(object),
            }
        }
        _ => None,
    }?;
    if !ast.is(owner, &[K::Object, K::ClassBody]) {
        return None;
    }
    let mut members = ast.children(owner).take(MAX_MEMBERS).filter(|&part| {
        let key = if ast.kind(part) == K::Pair {
            F::Key
        } else {
            F::Name
        };
        ast.field(part, key)
            .is_some_and(|key| ast.text(key) == name)
    });
    let part = members.next().filter(|_| members.next().is_none())?;
    let is_method = match ast.kind(part) {
        K::Method => ["get", "set"]
            .iter()
            .all(|word| ast.token(part, word).is_none()),
        K::Pair | K::Field => is_function_value(ctx, part),
        _ => false,
    };
    is_method.then_some(part)
}

fn is_function_value(ctx: &Ctx, node: Id) -> bool {
    let ast = ctx.ast;
    ast.is(node, &[K::Declarator, K::Pair, K::Field])
        && ast
            .field(node, F::Value)
            .is_some_and(|value| ast.is(ast.peel(value), &[K::Function, K::Generator, K::Arrow]))
}
