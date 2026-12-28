//! Calls of built-in functions that have a better replacement.

use super::super::super::Ctx;
use super::super::super::ast::{Ast, F, Id, K};
use super::super::super::regex::{Tok, parse};
use super::super::super::scope::MAX_DECLARATIONS;
use super::at;
use super::shape::{
    MethodCall, arrow_expression, is_call, is_in_chain, is_logical, is_number, is_optional_link,
    method_call, parameter_pattern, parameters,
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

    pub(super) fn invocation(&self, ctx: &mut Ctx, id: Id) {
        let ast = ctx.ast;
        if !is_call(ast, id) {
            return;
        }
        if self.new {
            called_builtin(ctx, id);
        }
        if self.clone {
            clone(ctx, id);
        }
        let Some(call) = method_call(ast, id) else {
            return;
        };
        if self.query {
            query(ctx, id, &call);
        }
        if self.spread {
            spread(ctx, id, &call);
        }
        if self.replace_all && ast.kind(call.member) == K::Member {
            replace_all(ctx, id, &call);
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
        || !matches!(ast.args(id)[..], [node] if ast.kind(node) != K::Spread)
    {
        return;
    }
    // `append` does not return the node.
    let is_unused = ast.parent_kind(id) == K::ExpressionStatement;
    let fix = is_unused
        .then(|| ctx.replace(false, ast.range(call.property), "append"))
        .flatten();
    ctx.report_fix(
        APPEND,
        call.property,
        "Use `append` instead of `appendChild`",
        fix,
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

/// The name of a built-in class, written alone or as a member of the global object.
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
    let message = if name == "Date" {
        "`Date()` returns a string; write `String(new Date())`".to_owned()
    } else {
        format!("Write `new {name}()` to create an object")
    };
    ctx.report(NEW, id, message);
}

fn new_builtin(ctx: &mut Ctx, id: Id) {
    let name = ctx
        .ast
        .field(id, F::Constructor)
        .and_then(|callee| builtin(ctx, callee));
    if let Some(name @ ("BigInt" | "Boolean" | "Number" | "Symbol" | "String")) = name {
        ctx.report(NEW, id, format!("Write `{name}()` without `new`"));
    }
}

fn param_names(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let is_promise = ast
        .field(id, F::Constructor)
        .is_some_and(|callee| ast.is_ident(callee, "Promise"));
    let args = ast.args(id);
    let [executor] = args[..] else {
        return;
    };
    if !is_promise || !ast.is(executor, &[K::Arrow, K::Function, K::Generator]) {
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

fn clone(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let args = ast.args(id);
    let [arg] = args[..] else {
        return;
    };
    if is_optional_link(ast, id) {
        return;
    }
    let is_json = |call: Id, name: &str| {
        method_call(ast, call).is_some_and(|method| {
            method.name == name && ast.is_ident(ast.peel_types(method.object), "JSON")
        })
    };
    let is_clone = if is_json(id, "parse") {
        let inner = ast.peel(arg);
        is_json(inner, "stringify")
            && !is_optional_link(ast, inner)
            && matches!(ast.args(inner)[..], [value] if ast.kind(value) != K::Spread)
    } else {
        ast.kind(arg) != K::Spread && calls_clone_deep(ast, id)
    };
    if is_clone {
        ctx.report(CLONE, id, "Use `structuredClone` to create a deep clone");
    }
}

fn calls_clone_deep(ast: &Ast, id: Id) -> bool {
    if ast
        .field(id, F::Function)
        .is_some_and(|callee| ast.is_ident(callee, "cloneDeep"))
    {
        return true;
    }
    method_call(ast, id).is_some_and(|method| {
        let object = ast.peel_types(method.object);
        method.name == "cloneDeep"
            || ast.is_ident(object, "cloneDeep")
            || method.name == "clone" && ast.is_ident(object, "utils")
    })
}

fn query(ctx: &mut Ctx, id: Id, call: &MethodCall) {
    let ast = ctx.ast;
    let (method, prefix) = match call.name {
        "getElementById" => ("querySelector", "#"),
        "getElementsByClassName" => ("querySelectorAll", "."),
        "getElementsByTagName" => ("querySelectorAll", ""),
        "getElementsByName" => ("querySelectorAll", "[name="),
        _ => return,
    };
    let args = ast.args(id);
    let [arg] = args[..] else {
        return;
    };
    let is_dom_query = ast.kind(call.member) == K::Member
        && !is_optional_link(ast, call.member)
        && !is_optional_link(ast, id)
        && ast.kind(arg) != K::Spread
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
    if !is_dom_query {
        return;
    }
    // A selector reads other characters differently, and only `getElementById` returns no live list.
    let name = ast.plain_string(arg).filter(|name| {
        call.name == "getElementById"
            && name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    });
    let fix = name.and_then(|_| {
        let quote = ast.range(arg).start + 1;
        ctx.surround(
            false,
            ast.range(call.property).start..ast.range(arg).end,
            ast.range(call.property).end..quote,
            method,
            format!("{prefix}{}", &ast.src[quote..ast.range(arg).end]),
        )
    });
    ctx.report_fix(
        QUERY,
        call.property,
        format!("Use `{method}` instead of `{}`", call.name),
        fix,
    );
}

fn spread(ctx: &mut Ctx, id: Id, call: &MethodCall) {
    let ast = ctx.ast;
    if ast.peel(ast.field(id, F::Function).unwrap_or(id)) != call.member {
        return;
    }
    let object = ast.peel(call.object);
    if ast.kind(object) == K::Super {
        return;
    }
    let args = ast.args(id);
    let copied = match call.name {
        "from" => {
            let [arg] = args[..] else {
                return;
            };
            if ast.kind(call.member) != K::Member
                || !ast.is_ident(object, "Array")
                || ast.is(ast.peel(arg), &[K::Object, K::Spread])
            {
                return;
            }
            Some(arg)
        }
        "concat" if can_be_array(ctx, call.object) => None,
        "slice" if copies_all(ctx, call, object, &args) => Some(object),
        "toSpliced" if args.is_empty() && ast.kind(object) != K::Array => Some(object),
        _ => return,
    };
    let starts_statement = ast
        .near_ancestors(id)
        .take_while(|&outer| ast.range(outer).start == ast.range(id).start)
        .any(|outer| ast.kind(outer) == K::ExpressionStatement);
    // A string or an object with a `length` can have the same method. `[` after a statement
    // without a semicolon would continue it.
    let fix = copied
        .filter(|&copied| {
            !starts_statement
                && !is_optional_link(ast, id)
                && !is_optional_link(ast, call.member)
                && !(ast.kind(copied) == K::Call && is_in_chain(ast, copied))
        })
        .and_then(|copied| ctx.surround(false, ast.range(id), ast.range(copied), "[...", "]"));
    ctx.report_fix(
        SPREAD,
        id,
        format!("Use a spread (`...`) instead of `{}`", call.name),
        fix,
    );
}

/// Whether `slice` starts at the first element of what may be an array.
fn copies_all(ctx: &Ctx, call: &MethodCall, object: Id, args: &[Id]) -> bool {
    let ast = ctx.ast;
    let from_start = match args {
        [] => true,
        [start] => is_number(ast, ast.peel(*start), 0.0),
        _ => false,
    };
    let is_buffer = ast.kind(object) == K::New
        && ast
            .field(object, F::Constructor)
            .is_some_and(|callee| is_buffer_class(ast.text(callee)));
    let named_buffer = ast.kind(object) == K::Ident
        && matches!(ast.text(object), "arrayBuffer" | "blob" | "buffer" | "file");
    from_start
        && !is_buffer
        && !named_buffer
        && !ast.is(object, &[K::Array, K::This])
        && can_be_array(ctx, call.object)
}

fn is_buffer_class(name: &str) -> bool {
    matches!(name, "ArrayBuffer" | "SharedArrayBuffer")
        || is_enforced_builtin(name) && name.len() > "Array".len() && name.ends_with("Array")
}

fn can_be_array(ctx: &Ctx, value: Id) -> bool {
    let ast = ctx.ast;
    let mut value = value;
    for _ in 0..MAX_DECLARATIONS {
        let peeled = ast.peel(value);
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
                || ast.args(value).len() > 1;
        }
        let name = if ast.kind(peeled) == K::Ident {
            let initializer = ctx.scopes.resolve(peeled).and_then(|symbol| {
                let decl = ctx.scopes.symbols[symbol].decls.first()?;
                (ast.kind(decl.node) == K::Declarator)
                    .then(|| ast.field(decl.node, F::Value))
                    .flatten()
            });
            if let Some(initializer) = initializer {
                value = initializer;
                continue;
            }
            Some(ast.text(peeled))
        } else {
            ast.property_name(peeled)
        };
        // A capitalized name is a class, and one in upper case is a constant.
        return !name.is_some_and(|name| {
            name.starts_with(|c: char| c.is_ascii_uppercase())
                && name.contains(|c: char| c.is_ascii_lowercase())
        });
    }
    false
}

fn replace_all(ctx: &mut Ctx, id: Id, call: &MethodCall) {
    let ast = ctx.ast;
    if !matches!(call.name, "replace" | "replaceAll") {
        return;
    }
    let args = ast.args(id);
    let [pattern, _] = args[..] else {
        return;
    };
    let literal = plain_pattern(ast, pattern);
    let quoted = literal.as_ref().map(|text| ctx.quoted(text));
    let at = ast.range(pattern);
    if call.name == "replaceAll" {
        if let Some(quoted) = quoted {
            let message = format!("Use the string `{quoted}` instead of this pattern");
            let fix = ctx.replace(false, at, quoted);
            ctx.report_fix(REPLACE_ALL, pattern, message, fix);
        }
    } else if is_global_pattern(ctx, pattern) {
        // An object other than a string can have a method called `replace`.
        let mut fix = ctx.replace(false, ast.range(call.property), "replaceAll");
        if let (Some(fix), Some(quoted)) = (&mut fix, quoted) {
            fix.edits.push((at, quoted));
        }
        let message = "Use `replaceAll` to replace every match";
        ctx.report_fix(REPLACE_ALL, call.property, message, fix);
    }
}

/// The text that a regular expression with only the `g` flag matches if it is always the same.
fn plain_pattern(ast: &Ast, id: Id) -> Option<String> {
    let (pattern, flags) = regex_parts(ast, id)?;
    if !flags.contains('g') || flags.contains(['i', 'm', 's', 'd', 'y']) {
        return None;
    }
    let tokens = parse(pattern, flags).ok()?.tokens;
    tokens
        .iter()
        .map(|token| match token.tok {
            Tok::Char { code, .. } => char::from_u32(code),
            _ => None,
        })
        .collect()
}

fn regex_parts<'a>(ast: &Ast<'a>, id: Id) -> Option<(&'a str, &'a str)> {
    if ast.kind(id) != K::Regex {
        return None;
    }
    ast.text(id).strip_prefix('/')?.rsplit_once('/')
}

/// Whether the value is a regular expression with the `g` flag, also through constant variables.
fn is_global_pattern(ctx: &Ctx, pattern: Id) -> bool {
    let ast = ctx.ast;
    let mut value = ast.peel_types(pattern);
    for _ in 0..MAX_DECLARATIONS {
        match ast.kind(value) {
            K::Regex => return regex_parts(ast, value).is_some_and(|(_, f)| f.contains('g')),
            K::New => {
                let is_regex = ast
                    .field(value, F::Constructor)
                    .and_then(|callee| builtin(ctx, callee))
                    == Some("RegExp");
                let args = ast.args(value);
                return is_regex
                    && ast.kind(args.first().copied().unwrap_or(value)) != K::Spread
                    && args
                        .get(1)
                        .and_then(|&flags| ast.plain_string(flags))
                        .is_some_and(|flags| flags.contains('g'));
            }
            K::Ident if !changes_member(ctx, value) => {
                let Some(initial) = ctx.scopes.constant_value(ast, value) else {
                    return false;
                };
                value = ast.peel_types(initial);
            }
            _ => return false,
        }
    }
    false
}

/// Whether code assigns to a member of the variable, such as `lastIndex`.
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
    let args = ast.args(id);
    let is_reduce = |name: &str| matches!(name, "reduce" | "reduceRight");
    let reported = if is_reduce(call.name) {
        matches!(args.len(), 1 | 2)
            && ast.kind(args[0]) != K::Spread
            && !is_simple_operation(ast, args[0])
    } else {
        matches!(call.name, "call" | "apply")
            && !is_optional_link(ast, call.member)
            && ast.kind(call.object) == K::Member
            && !is_optional_link(ast, call.object)
            && ast.property_name(call.object).is_some_and(is_reduce)
            && is_array_prototype(ast, call.object)
    };
    if reported {
        ctx.report(REDUCE, call.property, "Prefer a loop to `reduce`");
    }
}

/// Whether the method belongs to `Array.prototype` or `[]`.
fn is_array_prototype(ast: &Ast, method: Id) -> bool {
    let Some(object) = ast.field(method, F::Object) else {
        return false;
    };
    super::member_of(ast, object, "Array", "prototype")
        || ast.kind(object) == K::Array && ast.first(object).is_none()
}

/// Whether the callback only combines its arguments with an operator, as a sum does.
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
    let args = ast.args(id);
    let is_static = matches!(call.name, "from" | "fromAsync")
        && ast.is_ident(ast.peel_types(call.object), "Array");
    let (callback, this) = match args[..] {
        [callback, this] if takes_this_argument(call.name) && !is_helper(ast, call) => {
            (callback, this)
        }
        [items, callback, this]
            if is_static && ast.kind(items) != K::Spread && !is_optional_link(ast, call.member) =>
        {
            (callback, this)
        }
        _ => return,
    };
    if ast.kind(this) == K::Spread || !can_be_function(ctx, callback) {
        return;
    }
    let reported = if is_static { this } else { callback };
    ctx.report(
        THIS_ARGUMENT,
        reported,
        "Use an arrow function instead of the argument that sets `this`",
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

/// Whether the method belongs to a library and takes the list as its first argument.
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
