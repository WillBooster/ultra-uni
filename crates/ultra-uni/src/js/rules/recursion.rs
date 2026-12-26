use super::super::Ctx;
use super::super::ast::{Ast, F, K};
use super::super::scope::{Access, flag};

/// How many declarations of one function to look at for each call.
const MAX_DECLARATIONS: usize = 100;

/// Reports parameters that a function only passes on to itself. Methods are left out, because an
/// override may use the parameter.
// code-gauge-allow functionNcss -- the parameter and its recursive arguments are matched together
pub fn check(ctx: &mut Ctx) {
    let ast = ctx.ast;
    let scopes = ctx.scopes;
    let indexes = list_indexes(ast);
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
        let index = indexes[parameter];
        let function = if ast.kind(list) == K::Params {
            ast.parent(list)
        } else {
            Some(list)
        };
        let Some(function) = function else {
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
            indexes[id] == index
                && callee
                    .and_then(|callee| scopes.resolve(callee))
                    .map(|callee| &scopes.symbols[callee])
                    .is_some_and(|callee| {
                        let mut decls = callee.decls.iter().take(MAX_DECLARATIONS);
                        !callee.written && decls.any(|decl| decl.name == name)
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

/// The position of each parameter and argument in its list, and 0 for other nodes.
fn list_indexes(ast: &Ast) -> Vec<usize> {
    let mut indexes = vec![0; ast.nodes.len()];
    for list in (0..ast.nodes.len()).filter(|&id| ast.is(id, &[K::Params, K::Args])) {
        for (index, item) in ast.children(list).enumerate() {
            indexes[item] = index;
        }
    }
    indexes
}
