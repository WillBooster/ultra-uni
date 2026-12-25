use std::collections::HashMap;

use super::super::Ctx;
use super::super::ast::{Ast, F, Id, K};
use super::expressions::is_optional;
use super::literals::string_value;

pub fn check(ctx: &mut Ctx, id: Id) {
    match ctx.ast.kind(id) {
        K::NonNull => non_null(ctx, id),
        K::Enum => enum_values(ctx, id),
        K::Interface => interface(ctx, id),
        K::ExportStatement => empty_export(ctx, id),
        K::TypeId => wrapper_type(ctx, id),
        K::AsExpr | K::TypeAssertion => literal_assertion(ctx, id),
        K::Module => namespace_keyword(ctx, id),
        _ => {}
    }
}

fn non_null(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(value) = ast.first(id) else {
        return;
    };
    let mark = ast.range(id).end - 1..ast.range(id).end;
    let mut outer = id;
    while let Some(parent) = ast
        .parent(outer)
        .filter(|&parent| ast.kind(parent) == K::Paren)
    {
        outer = parent;
    }
    let repeated = ast
        .parent(outer)
        .is_some_and(|parent| match ast.kind(parent) {
            K::NonNull => true,
            K::Member | K::Subscript | K::Call => {
                ast.field(parent, F::OptionalChain).is_some()
                    && matches!(ast.field_of(outer), F::Object | F::Function)
            }
            _ => false,
        });
    if repeated {
        let fix = ctx.replace(true, mark, "");
        ctx.report_fix(
            "typescript/no-extra-non-null-assertion",
            id,
            "The `!` has no effect before another `!` or `?.`; remove it",
            fix,
        );
    } else if !continues_chain(ast, id, value)
        && ast.is(ast.peel(value), &[K::Member, K::Subscript, K::Call])
        && is_optional(ctx, ast.peel(value))
    {
        let fix = ctx.replace(false, mark, "");
        ctx.report_fix(
            "typescript/no-non-null-asserted-optional-chain",
            id,
            "`?.` allows `undefined` here, but `!` denies it; handle `undefined`, or use `.` if it cannot occur",
            fix,
        );
    }
}

/// Whether the optional chain goes on after the `!`, as in `a?.b!.c`, which then stops with it.
fn continues_chain(ast: &Ast, id: Id, value: Id) -> bool {
    ast.kind(value) != K::Paren
        && ast.is(
            ast.parent(id).unwrap_or(id),
            &[K::Member, K::Subscript, K::Call],
        )
        && matches!(ast.field_of(id), F::Object | F::Function)
}

fn enum_values(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let mut seen: HashMap<String, &str> = HashMap::new();
    let Some(body) = ast.field(id, F::Body) else {
        return;
    };
    for member in ast
        .children(body)
        .filter(|&member| ast.kind(member) == K::EnumAssign)
    {
        let (Some(name), Some(value)) = (ast.field(member, F::Name), ast.field(member, F::Value))
        else {
            continue;
        };
        let text: String = ast.text(value).split_whitespace().collect();
        let key = match string_value(ast, value) {
            Some(text) => format!("\"{text}"),
            None => match text.parse::<f64>() {
                Ok(number) => number.to_string(),
                Err(_) => continue,
            },
        };
        if let Some(earlier) = seen.get(&key) {
            ctx.report(
                "typescript/no-duplicate-enum-values",
                value,
                format!("`{}` has the same value as `{earlier}`, so they cannot be told apart; change one", ast.text(name)),
            );
        } else {
            seen.insert(key, ast.text(name));
        }
    }
}

fn interface(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(name), Some(body)) = (ast.field(id, F::Name), ast.field(id, F::Body)) else {
        return;
    };
    for member in ast.children(body) {
        let mistaken = match ast.kind(member) {
            K::MethodSig => ast
                .field(member, F::Name)
                .is_some_and(|name| ast.text(name) == "constructor"),
            K::ConstructSig => ast
                .field(member, F::Type)
                .and_then(|annotation| ast.first(annotation))
                .is_some_and(|returned| type_name(ast, returned) == ast.text(name)),
            _ => false,
        };
        if mistaken {
            ctx.report(
                "typescript/no-misused-new",
                member,
                "An interface cannot describe its own constructor; declare a class, or a separate constructor type",
            );
        }
    }
}

/// The name of a type without its type arguments.
fn type_name<'a>(ast: &Ast<'a>, id: Id) -> &'a str {
    match ast.kind(id) {
        K::GenericType => ast.field(id, F::Name).map_or("", |name| ast.text(name)),
        _ => ast.text(id),
    }
}

fn empty_export(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let is_empty = |id: Id| {
        ast.kind(id) == K::ExportStatement
            && ast.field(id, F::Source).is_none()
            && ast
                .text(id)
                .trim_end_matches(';')
                .split_whitespace()
                .collect::<String>()
                == "export{}"
    };
    if !ctx.typescript || ast.parent_kind(id) != K::Program || !is_empty(id) {
        return;
    }
    let is_module = ast.children(0).any(|statement| {
        // Type-only statements disappear, so the empty export may be what keeps the file a module.
        ast.is(statement, &[K::ImportStatement, K::ExportStatement])
            && ast.token(statement, "type").is_none()
            && !is_empty(statement)
    });
    if is_module {
        let fix = ctx.delete_statement(true, id);
        ctx.report_fix(
            "typescript/no-useless-empty-export",
            id,
            "The file is a module without this empty export; remove it",
            fix,
        );
    }
}

// code-gauge-allow functionNcss -- the table of wrappers and its one exception belong together
fn wrapper_type(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let name = ast.text(id);
    let primitive = match name {
        "BigInt" => "bigint",
        "Boolean" => "boolean",
        "Number" => "number",
        "String" => "string",
        "Symbol" => "symbol",
        "Object" => "object",
        _ => return,
    };
    // A class can implement and an interface can extend only the object type.
    let is_supertype = match ast.parent_kind(id) {
        K::ImplementsClause => true,
        K::Other => ast.field_of(id) == F::Type,
        _ => false,
    };
    if is_supertype || !ctx.scopes.is_unresolved(id) {
        return;
    }
    let (message, fix) = if name == "Object" {
        (
            "`Object` also accepts primitive values such as strings; use `object` to exclude them, or `unknown` for any value"
                .to_owned(),
            None,
        )
    } else {
        (
            format!(
                "`{name}` is the type of the wrapper object, not of the primitive; use `{primitive}`"
            ),
            ctx.replace(true, ast.range(id), primitive),
        )
    };
    ctx.report_fix("typescript/no-wrapper-object-types", id, message, fix);
}

fn literal_assertion(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let mut parts = ast.children(id);
    let (Some(first), Some(second)) = (parts.next(), parts.next()) else {
        return;
    };
    let (value, target) = if ast.kind(id) == K::AsExpr {
        (first, second)
    } else {
        (second, first)
    };
    let target = if ast.kind(target) == K::TypeArgs {
        ast.first(target).unwrap_or(target)
    } else {
        target
    };
    let is_literal = ast.is(value, &[K::Str, K::Number, K::True, K::False])
        && ast.kind(target) == K::LiteralType;
    let same = ast.text(value) == ast.text(target)
        || string_value(ast, value).is_some_and(|value| {
            ast.first(target)
                .and_then(|target| string_value(ast, target))
                == Some(value)
        });
    if is_literal && same {
        let fix = ctx.replace(true, ast.range(target), "const");
        ctx.report_fix(
            "typescript/prefer-as-const",
            target,
            "The type repeats the value; write `as const`",
            fix,
        );
    }
}

fn namespace_keyword(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let named = ast
        .field(id, F::Name)
        .is_some_and(|name| ast.is(name, &[K::Ident, K::NestedId]));
    if let Some(keyword) = ast.token(id, "module").filter(|_| named) {
        let fix = ctx.replace(true, ast.range(keyword), "namespace");
        ctx.report_fix(
            "typescript/prefer-namespace-keyword",
            keyword,
            "TypeScript deprecates `module` for namespaces; write `namespace`",
            fix,
        );
    }
}

/// How much code before an assignment to search for another one.
const MAX_EARLIER_NODES: usize = 1000;

/// Reports `this.x = x` where the parameter property `x` already assigns it.
pub fn parameter_property(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    if !ctx.typescript
        || !matches!(ast.kind(id), K::Assign)
        || ast.parent_kind(id) != K::ExpressionStatement
    {
        return;
    }
    let (Some(target), Some(value)) = (ast.field(id, F::Left), ast.field(id, F::Right)) else {
        return;
    };
    let value = ast.peel_types(value);
    let assigns_member = ast.kind(value) == K::Ident
        && ast.property_name(target) == Some(ast.text(value))
        && ast
            .field(target, F::Object)
            .is_some_and(|object| ast.kind(object) == K::This);
    if !assigns_member {
        return;
    }
    let Some(symbol) = ctx
        .scopes
        .resolve(value)
        .map(|symbol| &ctx.scopes.symbols[symbol])
    else {
        return;
    };
    // Code in a nested block or function may run after the member changed.
    let function = ast.ancestors(id).nth(2);
    let declares_property = symbol.decls.iter().any(|decl| {
        ast.is(decl.node, &[K::RequiredParam, K::OptionalParam])
            && ast.ancestors(decl.node).nth(1) == function
            && (ast
                .children(decl.node)
                .any(|part| ast.kind(part) == K::AccessModifier)
                || ast.token(decl.node, "readonly").is_some())
    });
    if !declares_property {
        return;
    }
    let unchanged = !symbol.written;
    // Another assignment to the member before this one would make it matter.
    let first = ast.parent(id).and_then(|statement| {
        let block = ast.parent(statement)?;
        let earlier = ast.children(block).take_while(|&other| other != statement);
        let mut nodes = earlier.flat_map(|other| ast.subtree(other));
        let assigned = nodes.by_ref().take(MAX_EARLIER_NODES).any(|other| {
            ast.property_name(other) == ast.property_name(target) && ast.field_of(other) == F::Left
        });
        Some(!assigned && nodes.next().is_none())
    });
    if unchanged && first == Some(true) {
        let fix = ast
            .parent(id)
            .and_then(|statement| ctx.delete_statement(false, statement));
        let name = ast.text(value);
        ctx.report_fix(
            "typescript/no-unnecessary-parameter-property-assignment",
            id,
            format!("The parameter property `{name}` already does this assignment; remove it"),
            fix,
        );
    }
}
