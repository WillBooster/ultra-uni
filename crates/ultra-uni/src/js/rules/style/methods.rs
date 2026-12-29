use std::ops::ControlFlow::{Break, Continue};

use super::super::super::Ctx;
use super::super::super::ast::{Ast, F, Id, K};
use super::super::super::regex::{Regex, Tok};
use super::super::super::scope::MAX_DECLARATIONS;
use super::super::patterns::literal_parts;
use super::at;
use super::shape::{
    ExpressionDistances, MethodCall, arrow_expression, exact_arguments, is_call, is_in_chain,
    is_logical, is_number, is_optional_link, method_call, parameter_pattern, parameters,
};
use super::{
    APPEND, CLONE, NEW, PARAM_NAMES, QUERY, REDUCE, REPLACE_ALL, SPREAD, Selection, THIS_ARGUMENT,
};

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
        if self.query {
            query(ctx, id, &call);
        }
        if self.spread {
            spread(ctx, id, &call, &mut self.array_distances);
        }
        if self.replace_all && ast.kind(call.member) == K::Member && call.name == "replace" {
            replace_all(ctx, id, &call, &mut self.pattern_distances);
        }
        if self.at && ast.kind(call.member) == K::Member {
            at::at_call(ctx, id, &call);
        }
        if self.this_argument {
            this_argument(ctx, id, &call);
        }
        if self.reduce {
            reduce(ctx, id, &call);
        }
        if self.append {
            append(ctx, id, &call);
        }
    }

    pub fn regex_literal(&self, ctx: &mut Ctx, id: Id, regex: &Regex, flags: &str) {
        let ast = ctx.ast;
        if self.replace_all
            && flags.contains('g')
            && !flags.contains(['i', 'm', 's', 'd', 'y'])
            && let Some(call) = ast.ancestors(id).nth(1)
            // Resolving a computed method name for every literal would rescan the same key.
            && exact_arguments(ast, call).is_some_and(|[pattern, _]| pattern == id)
            && method_call(ast, call).is_some_and(|method| {
                ast.kind(method.member) == K::Member && method.name == "replaceAll"
            })
            && regex.tokens.iter().all(|token| {
                matches!(token.tok, Tok::Char { code, .. } if char::from_u32(code).is_some())
            })
        {
            ctx.report(
                REPLACE_ALL,
                id,
                "This global regular expression matches literal text",
            );
        }
    }

    pub(super) fn member(&self, ctx: &mut Ctx, id: Id) {
        if self.at && ctx.ast.kind(id) == K::Subscript {
            at::at_index(ctx, id);
        }
        if self.code_point && ctx.ast.kind(id) == K::Member {
            at::code_point(ctx, id);
        }
    }
}

fn append(ctx: &mut Ctx, id: Id, call: &MethodCall) {
    let ast = ctx.ast;
    if call.name != "appendChild"
        || ast.kind(call.member) != K::Member
        || is_optional_link(ast, id)
        || !exact_arguments(ast, id).is_some_and(|[node]| ast.kind(node) != K::Spread)
    {
        return;
    }
    ctx.report(
        APPEND,
        call.property,
        "This call appends a child with `appendChild`",
    );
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
    for (parameter, expected) in parameters(ast, executor).zip(["resolve", "reject"]) {
        let name = parameter_pattern(ast, parameter);
        let text = ast.text(name);
        if ast.kind(name) == K::Ident && text.strip_prefix('_').unwrap_or(text) != expected {
            ctx.report(
                PARAM_NAMES,
                name,
                format!("Name this parameter of the `Promise` constructor `{expected}`"),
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

fn query(ctx: &mut Ctx, id: Id, call: &MethodCall) {
    let ast = ctx.ast;
    if !matches!(
        call.name,
        "getElementById" | "getElementsByClassName" | "getElementsByTagName" | "getElementsByName"
    ) {
        return;
    }
    let is_dom_query = ast.kind(call.member) == K::Member
        && !is_optional_link(ast, call.member)
        && !is_optional_link(ast, id)
        && !ast.is(
            call.object,
            &[
                K::Array,
                K::Arrow,
                K::Class,
                K::Function,
                K::Generator,
                K::Object,
                K::Template,
                K::Str,
            ],
        );
    if is_dom_query && exact_arguments(ast, id).is_some_and(|[arg]| ast.kind(arg) != K::Spread) {
        ctx.report(
            QUERY,
            call.property,
            format!("Element lookup uses `{}`", call.name),
        );
    }
}

fn spread(ctx: &mut Ctx, id: Id, call: &MethodCall, arrays: &mut ExpressionDistances) {
    let ast = ctx.ast;
    if ast.peel(ast.field(id, F::Function).unwrap_or(id)) != call.member {
        return;
    }
    let object = ast.peel(call.object);
    if ast.kind(object) == K::Super {
        return;
    }
    let message = match call.name {
        "from"
            if ast.kind(call.member) == K::Member
                && ast.is_ident(object, "Array")
                && exact_arguments(ast, id)
                    .is_some_and(|[arg]| !ast.is(ast.peel(arg), &[K::Object, K::Spread])) =>
        {
            "This call uses `Array.from` without a mapping function"
        }
        "concat" if can_be_array(ctx, call.object, arrays) => {
            "This call combines values with `concat`"
        }
        "slice" if copies_all(ast, object, id) && can_be_array(ctx, call.object, arrays) => {
            "This call slices the full range"
        }
        "toSpliced" if ast.kind(object) != K::Array && ast.arguments(id).next().is_none() => {
            "This call uses `toSpliced` without arguments"
        }
        _ => return,
    };
    ctx.report(SPREAD, id, message);
}

fn copies_all(ast: &Ast, object: Id, call: Id) -> bool {
    let is_buffer = ast.kind(object) == K::New
        && ast
            .field(object, F::Constructor)
            .is_some_and(|callee| is_buffer_class(ast.text(callee)));
    let named_buffer = ast.kind(object) == K::Ident
        && matches!(ast.text(object), "arrayBuffer" | "blob" | "buffer" | "file");
    if is_buffer || named_buffer || ast.is(object, &[K::Array, K::This]) {
        return false;
    }
    let mut args = ast.arguments(call);
    args.next()
        .is_none_or(|start| is_number(ast, ast.peel(start), 0.0) && args.next().is_none())
}

fn is_buffer_class(name: &str) -> bool {
    matches!(name, "ArrayBuffer" | "SharedArrayBuffer")
        || is_enforced_builtin(name) && name.len() > "Array".len() && name.ends_with("Array")
}

fn can_be_array(ctx: &Ctx, object: Id, distances: &mut ExpressionDistances) -> bool {
    let ast = ctx.ast;
    distances.matches_within(object, MAX_DECLARATIONS, |value| {
        let peeled = ast.peel(value);
        if ast.kind(peeled) == K::Ident
            && let Some(initializer) = ctx.scopes.resolve(peeled).and_then(|symbol| {
                let decl = ctx.scopes.symbols[symbol].decls.first()?;
                (ast.kind(decl.node) == K::Declarator)
                    .then(|| ast.field(decl.node, F::Value))
                    .flatten()
            })
        {
            return Continue(initializer);
        }
        Break(array_candidate(ast, value, peeled))
    })
}

fn array_candidate(ast: &Ast, value: Id, peeled: Id) -> bool {
    if ast.is(
        peeled,
        &[
            K::Str,
            K::Number,
            K::Regex,
            K::True,
            K::False,
            K::Null,
            K::Template,
        ],
    ) || ast.kind(peeled) == K::Binary && !is_logical(ast, peeled)
    {
        return false;
    }
    if ast.kind(value) == K::Call {
        return !ast
            .callee(value)
            .is_some_and(|callee| ast.property_name(callee) == Some("join"))
            || ast.arguments(value).nth(1).is_some();
    }
    let name = if ast.kind(peeled) == K::Ident {
        Some(ast.text(peeled))
    } else {
        ast.property_name(peeled)
    };
    !name.is_some_and(|name| {
        name.starts_with(|c: char| c.is_ascii_uppercase())
            && name.contains(|c: char| c.is_ascii_lowercase())
    })
}

fn replace_all(ctx: &mut Ctx, id: Id, call: &MethodCall, patterns: &mut ExpressionDistances) {
    if let Some([pattern, _]) = exact_arguments(ctx.ast, id)
        && is_global_pattern(ctx, pattern, patterns)
    {
        ctx.report(
            REPLACE_ALL,
            call.property,
            "This call uses `replace` with a global regular expression",
        );
    }
}

fn is_global_pattern(ctx: &Ctx, pattern: Id, distances: &mut ExpressionDistances) -> bool {
    let ast = ctx.ast;
    distances.matches_within(pattern, MAX_DECLARATIONS, |value| {
        let value = ast.peel_types(value);
        match ast.kind(value) {
            K::Regex => Break(literal_parts(ast.text(value)).is_some_and(|(_, f)| f.contains('g'))),
            K::New => {
                let is_regex = ast
                    .field(value, F::Constructor)
                    .and_then(|callee| builtin(ctx, callee))
                    == Some("RegExp");
                let mut args = ast.arguments(value);
                Break(
                    is_regex
                        && args.next().is_some_and(|arg| ast.kind(arg) != K::Spread)
                        && args
                            .next()
                            .and_then(|flags| ast.plain_string(flags))
                            .is_some_and(|flags| flags.contains('g')),
                )
            }
            K::Ident if !changes_member(ctx, value) => ctx
                .scopes
                .constant_value(ast, value)
                .map_or(Break(false), Continue),
            _ => Break(false),
        }
    })
}

fn changes_member(ctx: &Ctx, id: Id) -> bool {
    let ast = ctx.ast;
    let Some(symbol) = ctx.scopes.resolve(id) else {
        return true;
    };
    let symbol = &ctx.scopes.symbols[symbol];
    symbol.refs.len() > MAX_DECLARATIONS
        || ctx.scopes.refs_of(symbol).any(|reference| {
            let member = ast
                .parent(ast.unpeel(reference.id))
                .filter(|&member| ast.field(member, F::Object).is_some());
            member.is_some_and(|member| {
                matches!(ast.parent_kind(member), K::Update)
                    || ast.is(
                        ast.parent(member).unwrap_or(member),
                        &[K::Assign, K::AugAssign],
                    ) && ast.field_of(member) == F::Left
            })
        })
}

fn reduce(ctx: &mut Ctx, id: Id, call: &MethodCall) {
    let ast = ctx.ast;
    if ast.kind(call.member) != K::Member || is_optional_link(ast, id) {
        return;
    }
    let is_reduce = |name: &str| matches!(name, "reduce" | "reduceRight");
    let reported = if is_reduce(call.name) {
        let mut args = ast.arguments(id);
        args.next().is_some_and(|callback| {
            args.nth(1).is_none()
                && ast.kind(callback) != K::Spread
                && !is_simple_operation(ast, callback)
        })
    } else {
        matches!(call.name, "call" | "apply")
            && !is_optional_link(ast, call.member)
            && ast.kind(call.object) == K::Member
            && !is_optional_link(ast, call.object)
            && ast.property_name(call.object).is_some_and(is_reduce)
            && is_array_prototype(ast, call.object)
    };
    if reported {
        ctx.report(REDUCE, call.property, "This call uses a reduction callback");
    }
}

fn is_array_prototype(ast: &Ast, method: Id) -> bool {
    let Some(object) = ast.field(method, F::Object) else {
        return false;
    };
    super::member_of(ast, object, "Array", "prototype")
        || ast.kind(object) == K::Array && ast.first(object).is_none()
}

fn is_simple_operation(ast: &Ast, callback: Id) -> bool {
    if !ast.is(callback, &[K::Arrow, K::Function]) {
        return false;
    }
    let is_operation = |id: Id| ast.kind(id) == K::Binary && !is_logical(ast, id);
    if let Some(value) = arrow_expression(ast, callback) {
        return is_operation(value);
    }
    let sole = |block: Id| {
        let mut statements = ast.children(block);
        statements.next().filter(|_| statements.next().is_none())
    };
    let statement = ast.field(callback, F::Body).and_then(sole);
    let statement = statement.and_then(|statement| match ast.kind(statement) {
        K::Block => sole(statement).filter(|&inner| ast.kind(inner) == K::Return),
        K::Return | K::ExpressionStatement => Some(statement),
        _ => None,
    });
    statement
        .and_then(|statement| ast.first(statement))
        .is_some_and(is_operation)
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
