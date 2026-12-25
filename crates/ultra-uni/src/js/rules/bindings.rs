//! Rules about what a name refers to and what assigns to it.

use super::super::Ctx;
use super::super::ast::{Ast, F, Id, K};
use super::super::scope::{Access, Symbol, flag};

/// Globals of the language that a program must not replace.
const GLOBALS: &[&str] = &[
    "AggregateError",
    "Array",
    "ArrayBuffer",
    "Atomics",
    "BigInt",
    "BigInt64Array",
    "BigUint64Array",
    "Boolean",
    "DataView",
    "Date",
    "Error",
    "EvalError",
    "FinalizationRegistry",
    "Float32Array",
    "Float64Array",
    "Function",
    "Infinity",
    "Int16Array",
    "Int32Array",
    "Int8Array",
    "Intl",
    "Iterator",
    "JSON",
    "Map",
    "Math",
    "NaN",
    "Number",
    "Object",
    "Promise",
    "Proxy",
    "RangeError",
    "ReferenceError",
    "Reflect",
    "RegExp",
    "Set",
    "SharedArrayBuffer",
    "String",
    "Symbol",
    "SyntaxError",
    "TypeError",
    "URIError",
    "Uint16Array",
    "Uint32Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "WeakMap",
    "WeakRef",
    "WeakSet",
    "decodeURI",
    "decodeURIComponent",
    "encodeURI",
    "encodeURIComponent",
    "escape",
    "eval",
    "globalThis",
    "isFinite",
    "isNaN",
    "parseFloat",
    "parseInt",
    "undefined",
    "unescape",
];

pub fn check(ctx: &mut Ctx) {
    let scopes = ctx.scopes;
    for symbol in &scopes.symbols {
        for reference in scopes.refs_of(symbol) {
            match reference.access {
                Access::Write | Access::ReadWrite => write(ctx, symbol, reference.id),
                Access::Read if symbol.flags & flag::IMPORT != 0 => {
                    namespace_write(ctx, symbol, reference.id);
                }
                _ => {}
            }
        }
        unassigned(ctx, symbol);
        restricted(ctx, symbol);
        merging(ctx, symbol);
        this_alias(ctx, symbol);
    }
    for reference in &scopes.refs {
        if reference.symbol.is_none()
            && matches!(reference.access, Access::Write | Access::ReadWrite)
            && GLOBALS.contains(&ctx.ast.text(reference.id))
        {
            let name = ctx.ast.text(reference.id);
            ctx.report(
                "no-global-assign",
                reference.id,
                format!("Assignment replaces the built-in global `{name}`; use another variable"),
            );
        }
    }
}

fn write(ctx: &mut Ctx, symbol: &Symbol, id: Id) {
    // `declare class X` beside `function X` only describes the function.
    if symbol.decls.len() > 1
        && symbol
            .decls
            .iter()
            .any(|decl| ctx.ast.nodes[decl.node].ambient)
    {
        return;
    }
    let name = symbol.name;
    let (rule, message) = if symbol.flags & flag::CONST != 0 {
        (
            "no-const-assign",
            format!("`{name}` is a constant, so this assignment throws; declare it with `let`"),
        )
    } else if symbol.flags & flag::IMPORT != 0 {
        (
            "no-import-assign",
            format!("`{name}` is imported and read-only; assign to a local variable instead"),
        )
    } else if symbol.flags & flag::CLASS != 0 {
        (
            "no-class-assign",
            format!("Assignment replaces the class `{name}`; use another variable"),
        )
    } else if symbol.flags & flag::FUNCTION != 0
        && symbol.flags & (flag::VARIABLE | flag::PARAM) == 0
    {
        // A function that replaces itself does its set-up only once.
        let at = ctx.ast.range(id).start;
        if symbol
            .decls
            .iter()
            .any(|decl| ctx.ast.range(decl.node).contains(&at))
        {
            return;
        }
        (
            "no-func-assign",
            format!("Assignment replaces the function `{name}`; use another variable"),
        )
    } else {
        return;
    };
    ctx.report(rule, id, message);
}

/// Reports a write to a member of a namespace import, which is read-only.
fn namespace_write(ctx: &mut Ctx, symbol: &Symbol, id: Id) {
    let ast = ctx.ast;
    let imported = |kind| symbol.decls.iter().any(|decl| ast.kind(decl.node) == kind);
    if !imported(K::NamespaceImport) {
        return;
    }
    let Some(member) = ast.parent(id).filter(|&member| {
        ast.is(member, &[K::Member, K::Subscript]) && ast.field_of(id) == F::Object
    }) else {
        return;
    };
    let Some(parent) = ast.parent(member) else {
        return;
    };
    let written = match ast.kind(parent) {
        K::Assign | K::AugAssign => ast.field_of(member) == F::Left,
        K::Update => true,
        K::Unary => ast.operator(parent) == "delete",
        _ => false,
    };
    if written {
        let name = symbol.name;
        ctx.report(
            "no-import-assign",
            member,
            format!("The members of the namespace import `{name}` are read-only"),
        );
    }
}

fn unassigned(ctx: &mut Ctx, symbol: &Symbol) {
    let ast = ctx.ast;
    let [decl] = symbol.decls.as_slice() else {
        return;
    };
    let declared_only = symbol.flags & (flag::LET | flag::VAR) != 0
        && ast.kind(decl.node) == K::Declarator
        && ast.field(decl.node, F::Value).is_none();
    // `let x!: T` states that something else assigns the variable.
    let is_definite = ast.token(decl.node, "!").is_some();
    // `var undefined;` guards against a redefined global.
    let is_guard = ast.text(decl.name) == "undefined";
    if !declared_only
        || is_definite
        || is_guard
        || ctx.is_script && symbol.scope == 0
        || ast.nodes[decl.node].ambient
        || is_exported(ast, decl.node)
    {
        return;
    }
    let mut read = false;
    for reference in ctx.scopes.refs_of(symbol) {
        match reference.access {
            Access::Write | Access::ReadWrite | Access::Any => return,
            // Solid assigns the element to the variable in `ref={x}`.
            Access::Read if is_jsx_ref(ast, reference.id) => return,
            Access::Read => read = true,
            Access::Type | Access::Namespace => {}
        }
        // `x!` and other assertions as an assignment target are writes as well.
        let outer = ast.unpeel(reference.id);
        if outer != reference.id
            && ast.field_of(outer) == F::Left
            && ast.parent_kind(outer) == K::Assign
        {
            return;
        }
    }
    if read {
        let name = symbol.name;
        ctx.report(
            "no-unassigned-vars",
            decl.name,
            format!("`{name}` is always `undefined` because nothing assigns to it; assign a value or remove it"),
        );
    }
}

fn is_jsx_ref(ast: &Ast, id: Id) -> bool {
    ast.parent_kind(id) == K::JsxExpression
        && ast.ancestors(id).nth(1).is_some_and(|attribute| {
            ast.kind(attribute) == K::JsxAttribute
                && ast
                    .first(attribute)
                    .is_some_and(|name| ast.text(name) == "ref")
        })
}

fn restricted(ctx: &mut Ctx, symbol: &Symbol) {
    let ast = ctx.ast;
    let types = flag::INTERFACE | flag::TYPE_ALIAS | flag::TYPE_PARAM | flag::ENUM_MEMBER;
    if symbol.flags & !types == 0
        || !matches!(
            symbol.name,
            "undefined" | "NaN" | "Infinity" | "eval" | "arguments"
        )
    {
        return;
    }
    let written = ctx.scopes.refs_of(symbol).any(|r| r.access != Access::Read);
    for decl in &symbol.decls {
        // `var undefined;` without a value still holds `undefined`.
        let harmless = symbol.name == "undefined"
            && !written
            && ast.kind(decl.node) == K::Declarator
            && ast.field(decl.node, F::Value).is_none();
        // `function (undefined) {}` is an old way to obtain `undefined`, which callers never pass.
        let parameter = symbol.name == "undefined" && !written && symbol.flags & flag::PARAM != 0;
        // The parameter names of a type or signature only document it.
        let documents = ast
            .ancestors(decl.node)
            .find(|&outer| ast.field(outer, F::Parameters).is_some())
            .is_some_and(|outer| {
                symbol.flags & flag::PARAM != 0 && ast.field(outer, F::Body).is_none()
            });
        if !harmless && !parameter && !documents && !ast.nodes[decl.node].ambient {
            let name = symbol.name;
            ctx.report(
                "no-shadow-restricted-names",
                decl.name,
                format!("`{name}` hides the built-in name; choose another name"),
            );
        }
    }
}

fn merging(ctx: &mut Ctx, symbol: &Symbol) {
    if symbol.flags & flag::CLASS == 0 || symbol.flags & flag::INTERFACE == 0 {
        return;
    }
    let name = symbol.name;
    for decl in &symbol.decls {
        if ctx.ast.kind(decl.node) == K::Interface {
            ctx.report(
                "typescript/no-unsafe-declaration-merging",
                decl.name,
                format!(
                    "This interface merges into the class `{name}`, but nothing checks that the class \
                     initializes its members; declare them in the class or rename the interface"
                ),
            );
        }
    }
}

/// Reports `const self = this` when `this` is available wherever the alias is used.
fn this_alias(ctx: &mut Ctx, symbol: &Symbol) {
    let ast = ctx.ast;
    let [decl] = symbol.decls.as_slice() else {
        return;
    };
    // `const self = this as Writable<this>` gives `this` another type.
    let aliases_this = ast.kind(decl.node) == K::Declarator
        && ast.field(decl.node, F::Name) == Some(decl.name)
        && ast.field(decl.node, F::Type).is_none()
        && ast
            .field(decl.node, F::Value)
            .is_some_and(|value| ast.kind(ast.peel(value)) == K::This);
    // The function whose `this` applies; arrow functions have none of their own.
    let owner = |id: Id| {
        ast.ancestors(id).find(|&outer| {
            ast.is_function(outer) && ast.kind(outer) != K::Arrow
                || ast.is(outer, &[K::Field, K::StaticBlock])
        })
    };
    let home = owner(decl.name).filter(|_| aliases_this);
    if home.is_none() || symbol.refs.is_empty() {
        return;
    }
    if ctx
        .scopes
        .refs_of(symbol)
        .all(|r| r.access == Access::Read && owner(r.id) == home)
    {
        let name = symbol.name;
        ctx.report(
            "typescript/no-this-alias",
            decl.name,
            format!("Every use of `{name}` can be `this` itself, because arrow functions keep `this`; remove the alias"),
        );
    }
}

/// Whether `export` precedes the declaration that contains the declared node.
pub fn is_exported(ast: &Ast, node: Id) -> bool {
    let mut id = node;
    while let Some(parent) = ast.parent(id) {
        match ast.kind(parent) {
            K::ExportStatement => return true,
            K::VarDecl | K::LexicalDecl | K::UsingDecl | K::Declarator | K::Ambient => id = parent,
            _ => return false,
        }
    }
    false
}
