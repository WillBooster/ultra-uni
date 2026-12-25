use super::super::Ctx;
use super::super::ast::{F, K};
use super::super::scope::{Access, flag};

/// Reports parameters that a function only passes on to itself. Methods are left out, because an
/// override may use the parameter.
// code-gauge-allow functionNcss -- the parameter and its recursive arguments are matched together
pub fn check(ctx: &mut Ctx) {
    let ast = ctx.ast;
    let scopes = ctx.scopes;
    for symbol in scopes
        .symbols
        .iter()
        .filter(|symbol| symbol.flags & flag::PARAM != 0)
    {
        let [decl] = symbol.decls.as_slice() else {
            continue;
        };
        let parameter = decl.node;
        let is_plain = ast.unpeel(decl.name) == parameter
            || ast.is(parameter, &[K::RequiredParam, K::OptionalParam])
                && ast.parent(decl.name) == Some(parameter);
        let Some(list) = ast
            .parent(parameter)
            .filter(|_| is_plain && !symbol.name.starts_with('_'))
        else {
            continue;
        };
        let (function, index) = if ast.kind(list) == K::Params {
            (
                ast.parent(list),
                ast.children(list).position(|child| child == parameter),
            )
        } else {
            (Some(list), Some(0))
        };
        let (Some(function), Some(index)) = (function, index) else {
            continue;
        };
        let owner = match ast.kind(function) {
            K::FunctionDecl => Some(function),
            K::Arrow | K::Function => ast
                .parent(function)
                .filter(|&outer| ast.kind(outer) == K::Declarator),
            _ => None,
        };
        let Some(name) = owner.and_then(|owner| ast.field(owner, F::Name)) else {
            continue;
        };
        let is_self_argument = |id| {
            let Some(args) = ast.parent(id).filter(|&args| ast.kind(args) == K::Args) else {
                return false;
            };
            let callee = ast.parent(args).and_then(|call| ast.callee(call));
            ast.children(args).position(|argument| argument == id) == Some(index)
                && callee
                    .and_then(|callee| scopes.resolve(callee))
                    .is_some_and(|callee| {
                        scopes.symbols[callee]
                            .decls
                            .iter()
                            .any(|decl| decl.name == name)
                    })
        };
        let mut refs = scopes.refs_of(symbol).peekable();
        if refs.peek().is_some() && refs.all(|r| r.access == Access::Read && is_self_argument(r.id))
        {
            let name = symbol.name;
            ctx.report(
                "oxc/only-used-in-recursion",
                decl.name,
                format!("The function only passes `{name}` on to itself, so it has no effect; remove the parameter"),
            );
        }
    }
}
