use super::super::super::Ctx;
use super::super::super::ast::{Ast, F, Id, K};
use super::shape::{
    MethodCall, exact_arguments, is_call, is_in_chain, is_logical, is_optional_link, method_call,
    parameter_pattern, parameters,
};
use super::{CLONE, CODE_POINT, NEW, PARAM_NAMES, Selection, THIS_ARGUMENT};

impl Selection {
    pub(super) fn construction(&self, ctx: &mut Ctx, id: Id) {
        if self.new {
            new_builtin(ctx, id);
        }
        if self.param_names {
            param_names(ctx, id);
        }
    }

    pub(super) fn invocation(&mut self, ctx: &mut Ctx, id: Id) {
        let ast = ctx.ast;
        if !is_call(ast, id) {
            return;
        }
        if self.new {
            called_builtin(ctx, id);
        }
        let call = method_call(ast, id);
        if self.clone {
            clone(ctx, id, call.as_ref());
        }
        let Some(call) = call else {
            return;
        };
        if self.this_argument {
            this_argument(ctx, id, &call);
        }
    }
}

fn is_enforced_builtin(name: &str) -> bool {
    matches!(
        name,
        "Array"
            | "ArrayBuffer"
            | "BigInt64Array"
            | "BigUint64Array"
            | "DataView"
            | "Date"
            | "Error"
            | "FinalizationRegistry"
            | "Float16Array"
            | "Float32Array"
            | "Float64Array"
            | "Function"
            | "Int16Array"
            | "Int32Array"
            | "Int8Array"
            | "Map"
            | "Object"
            | "Promise"
            | "Proxy"
            | "RegExp"
            | "Set"
            | "SharedArrayBuffer"
            | "Uint16Array"
            | "Uint32Array"
            | "Uint8Array"
            | "Uint8ClampedArray"
            | "WeakMap"
            | "WeakRef"
            | "WeakSet"
    )
}

fn builtin<'a>(ctx: &Ctx<'a, '_>, callee: Id) -> Option<&'a str> {
    let ast = ctx.ast;
    let callee = ast.peel(callee);
    if ast.kind(callee) == K::Ident {
        return ctx.scopes.is_unresolved(callee).then(|| ast.text(callee));
    }
    let object = ast.peel(ast.field(callee, F::Object)?);
    let is_global = ast.kind(object) == K::Ident
        && matches!(
            ast.text(object),
            "global" | "globalThis" | "self" | "window"
        );
    ast.property_name(callee).filter(|_| is_global)
}

fn called_builtin(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let name = ast
        .field(id, F::Function)
        .and_then(|callee| builtin(ctx, callee));
    let Some(name) = name.filter(|name| is_enforced_builtin(name) && !is_in_chain(ast, id)) else {
        return;
    };
    // `Object(value) === value` tells objects from primitive values.
    let is_object_check = name == "Object"
        && ast.parent(id).is_some_and(|parent| {
            ast.kind(parent) == K::Binary && matches!(ast.operator(parent), "===" | "!==")
        });
    if is_object_check {
        return;
    }
    ctx.report(NEW, id, format!("`{name}` is called without `new`"));
}

fn new_builtin(ctx: &mut Ctx, id: Id) {
    let name = ctx
        .ast
        .field(id, F::Constructor)
        .and_then(|callee| builtin(ctx, callee));
    if let Some(name @ ("BigInt" | "Boolean" | "Number" | "Symbol" | "String")) = name {
        ctx.report(NEW, id, format!("`{name}` is invoked with `new`"));
    }
}

fn param_names(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let is_promise = ast
        .field(id, F::Constructor)
        .is_some_and(|callee| ast.is_ident(callee, "Promise"));
    if !is_promise {
        return;
    }
    let Some([executor]) = exact_arguments(ast, id) else {
        return;
    };
    if !ast.is(executor, &[K::Arrow, K::Function, K::Generator]) {
        return;
    }
    let roles = [("resolve", "reject"), ("reject", "resolve")];
    for (parameter, (role, other)) in parameters(ast, executor).zip(roles) {
        let name = parameter_pattern(ast, parameter);
        let text = ast.text(name);
        if ast.kind(name) == K::Ident && text.strip_prefix('_').unwrap_or(text) == other {
            ctx.report(
                PARAM_NAMES,
                name,
                format!("The `Promise` constructor passes `{role}` here, not `{other}`"),
            );
        }
    }
}

fn clone(ctx: &mut Ctx, id: Id, call: Option<&MethodCall>) {
    let ast = ctx.ast;
    if is_optional_link(ast, id) {
        return;
    }
    let is_json = |method: &MethodCall, name: &str| {
        method.name == name && ast.is_ident(ast.peel_types(method.object), "JSON")
    };
    if call.is_some_and(|method| is_json(method, "parse")) {
        let Some([arg]) = exact_arguments(ast, id) else {
            return;
        };
        let inner = ast.peel(arg);
        if method_call(ast, inner).is_some_and(|method| is_json(&method, "stringify"))
            && !is_optional_link(ast, inner)
            && exact_arguments(ast, inner).is_some_and(|[value]| ast.kind(value) != K::Spread)
        {
            ctx.report(
                CLONE,
                id,
                "This expression makes a JSON serialization round trip",
            );
        }
    } else if calls_clone_deep(ast, id, call)
        && exact_arguments(ast, id).is_some_and(|[arg]| ast.kind(arg) != K::Spread)
    {
        ctx.report(CLONE, id, "This call uses a deep clone helper");
    }
}

fn calls_clone_deep(ast: &Ast, id: Id, call: Option<&MethodCall>) -> bool {
    if ast
        .field(id, F::Function)
        .is_some_and(|callee| ast.is_ident(callee, "cloneDeep"))
    {
        return true;
    }
    call.is_some_and(|method| {
        let object = ast.peel_types(method.object);
        method.name == "cloneDeep"
            || ast.is_ident(object, "cloneDeep")
            || method.name == "clone" && ast.is_ident(object, "utils")
    })
}

fn this_argument(ctx: &mut Ctx, id: Id, call: &MethodCall) {
    let ast = ctx.ast;
    if is_optional_link(ast, id) {
        return;
    }
    let is_static = matches!(call.name, "from" | "fromAsync")
        && ast.is_ident(ast.peel_types(call.object), "Array");
    let arguments = if is_static && !is_optional_link(ast, call.member) {
        exact_arguments(ast, id).and_then(|[items, callback, this]| {
            (ast.kind(items) != K::Spread).then_some([callback, this])
        })
    } else if takes_this_argument(call.name) && !is_helper(ast, call) {
        exact_arguments(ast, id)
    } else {
        None
    };
    let Some([callback, this]) = arguments else {
        return;
    };
    if ast.kind(this) == K::Spread || !can_be_function(ctx, callback) {
        return;
    }
    let reported = if is_static { this } else { callback };
    ctx.report(
        THIS_ARGUMENT,
        reported,
        "This call passes an explicit `this` argument for the callback",
    );
}

fn takes_this_argument(method: &str) -> bool {
    matches!(
        method,
        "every"
            | "filter"
            | "find"
            | "findLast"
            | "findIndex"
            | "findLastIndex"
            | "flatMap"
            | "forEach"
            | "map"
            | "some"
    )
}

fn can_be_function(ctx: &Ctx, value: Id) -> bool {
    let ast = ctx.ast;
    match ast.kind(value) {
        K::Array
        | K::Class
        | K::Null
        | K::Regex
        | K::Str
        | K::Number
        | K::Template
        | K::Unary
        | K::Update
        | K::Assign
        | K::AugAssign
        | K::Await
        | K::New
        | K::This
        | K::Spread => false,
        K::Binary => is_logical(ast, value),
        K::Ident => ast.text(value) != "undefined",
        K::Call => {
            is_call(ast, value)
                && method_call(ast, value).is_some_and(|method| method.name == "bind")
        }
        _ => true,
    }
}

fn is_helper(ast: &Ast, call: &MethodCall) -> bool {
    let object = ast.peel_types(call.object);
    let owner = match ast.kind(object) {
        K::Ident => ast.text(object),
        K::Member if super::member_of(ast, object, "React", "Children") => "Children",
        _ => return false,
    };
    match owner {
        "lodash" | "_" => true,
        "underscore" => !matches!(call.name, "flatMap" | "forEach" | "some"),
        "R" => !matches!(call.name, "every" | "flatMap" | "some"),
        "Children" => matches!(call.name, "forEach" | "map"),
        "Vue" => call.name == "filter",
        "jQuery" | "$" => call.name == "map",
        _ => false,
    }
}

pub fn code_point(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(name), Some(property), Some(object)) = (
        ast.property_name(id),
        ast.field(id, F::Property),
        ast.field(id, F::Object),
    ) else {
        return;
    };
    let message = match name {
        "fromCharCode" if ast.is_ident(object, "String") => {
            "`String.fromCharCode` constructs a string from UTF-16 code units"
        }
        "charCodeAt" => {
            let call = ast
                .parent(id)
                .filter(|&call| is_call(ast, call) && !is_optional_link(ast, call));
            if call.is_none() || ast.field_of(id) != F::Function {
                return;
            }
            "This call reads a UTF-16 code unit"
        }
        _ => return,
    };
    ctx.report(CODE_POINT, property, message);
}
