//! Calls of built-in functions that cannot do what they are meant to.

use super::super::ast::{Ast, F, Id, K};
use super::super::{Ctx, Fix};
use super::comparisons::is_nan;
use super::objects::{property_key, static_key};
use super::patterns::anchored_text;

const PROMISE_COMBINATORS: &[&str] = &["all", "allSettled", "any", "race"];

// code-gauge-allow functionNcss -- one flat table selects the checks for each callee
pub fn call(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(callee) = ast.callee(id) else {
        return;
    };
    object_call(ctx, id, callee);
    let is_eval = match ast.kind(callee) {
        K::Sequence => ast
            .children(callee)
            .last()
            .is_some_and(|last| ctx.global(last, "eval")),
        _ => {
            ["window", "globalThis", "global", "self"]
                .iter()
                .any(|object| ctx.global_member(callee, object, "eval"))
                || ctx.global(callee, "eval")
        }
    };
    if is_eval {
        ctx.report("no-eval", callee, "`eval` runs any code that reaches it and defeats optimization; parse the data or call a function");
    }
    let args = ast.args(id);
    if ctx.global(callee, "fetch") {
        fetch_options(ctx, &args);
    }
    if ctx.global(callee, "removeEventListener") {
        remove_listener(ctx, callee, &args);
    }
    let Some((object, name)) = ast.method_call(id) else {
        return;
    };
    match name {
        "removeEventListener" => remove_listener(ctx, callee, &args),
        "matchAll" | "replaceAll" => global_flag(ctx, name, &args),
        "min" | "max" => min_max(ctx, id, name),
        "toString" | "toFixed" | "toPrecision" | "toExponential" => number_format(ctx, name, &args),
        "indexOf" | "lastIndexOf" if args.first().is_some_and(|&value| is_nan(ctx, value)) => {
            ctx.report(
                "use-isnan",
                id,
                format!(
                    "`{name}` never finds NaN; use `includes(NaN)` or `findIndex(Number.isNaN)`"
                ),
            );
        }
        "test" if args.len() == 1 => anchored_test(ctx, id, object, args[0]),
        _ if PROMISE_COMBINATORS.contains(&name) && ctx.global(object, "Promise") => {
            promise_list(ctx, id, name, &args);
        }
        _ => {}
    }
    array_callback(ctx, id, object, name, &args);
    if ctx.global(object, "arguments")
        && matches!(
            name,
            "concat"
                | "copyWithin"
                | "entries"
                | "every"
                | "fill"
                | "filter"
                | "find"
                | "findIndex"
                | "findLast"
                | "findLastIndex"
                | "flat"
                | "flatMap"
                | "forEach"
                | "includes"
                | "indexOf"
                | "join"
                | "keys"
                | "lastIndexOf"
                | "map"
                | "pop"
                | "push"
                | "reduce"
                | "reduceRight"
                | "reverse"
                | "shift"
                | "slice"
                | "some"
                | "sort"
                | "splice"
                | "unshift"
                | "values"
        )
    {
        ctx.report(
            "oxc/bad-array-method-on-arguments",
            callee,
            format!("`arguments` is not an array and has no `{name}`; use a rest parameter such as `...args`"),
        );
    }
}

pub fn new(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(callee) = ast.callee(id) else {
        return;
    };
    object_call(ctx, id, callee);
    let args = ast.args(id);
    if ctx.global(callee, "Symbol") || ctx.global(callee, "BigInt") {
        let name = ast.text(callee);
        ctx.report(
            "no-new-native-nonconstructor",
            id,
            format!("`{name}` is not a constructor, so this throws; call it without `new`"),
        );
    }
    if ctx.global(callee, "Request") {
        fetch_options(ctx, &args);
    }
    if ctx.global(callee, "Promise")
        && let Some(&executor) = args.first()
        && let Some(keyword) = ast.token(ast.peel(executor), "async")
    {
        ctx.report(
            "no-async-promise-executor",
            keyword,
            "An error in an async executor is lost instead of rejecting the promise; make the executor synchronous",
        );
    }
}

fn object_call(ctx: &mut Ctx, id: Id, callee: Id) {
    let name = ["Atomics", "Intl", "JSON", "Math", "Reflect"]
        .into_iter()
        .find(|name| {
            ctx.global(callee, name)
                || ["globalThis", "window", "self", "global"]
                    .iter()
                    .any(|object| ctx.global_member(callee, object, name))
        });
    if let Some(name) = name {
        ctx.report(
            "no-obj-calls",
            id,
            format!(
                "`{name}` is an object, not a function, so this throws; call one of its members"
            ),
        );
    }
}

// code-gauge-allow functionNcss -- each property of the options changes one of the two values that the check compares
fn fetch_options(ctx: &mut Ctx, args: &[Id]) {
    let ast = ctx.ast;
    let Some(options) = args
        .get(1)
        .copied()
        .filter(|&options| ast.kind(options) == K::Object)
    else {
        return;
    };
    let mut body = None;
    // A `Request` as the first argument brings its own method.
    let is_url = args.first().is_some_and(|&url| {
        let url = ast.peel_types(url);
        let url = ctx.scopes.constant_value(ast, url).unwrap_or(url);
        ast.is(url, &[K::Str, K::Template])
            || ast.kind(url) == K::New
                && ast
                    .callee(url)
                    .is_some_and(|callee| ctx.global(callee, "URL"))
    });
    let mut method = is_url.then(|| "GET".to_owned());
    for property in ast.children(options) {
        let key = match ast.kind(property) {
            K::Pair => ast.field(property, F::Key),
            K::ShorthandProp => Some(property),
            // A spread may set the method.
            _ => return,
        };
        let Some(key) = key else {
            return;
        };
        let value = ast.field(property, F::Value);
        match super::objects::static_key(ast, key).as_deref() {
            Some("body") => {
                body = (!value.is_some_and(|value| ctx.nullishness(value) == Some(true)))
                    .then_some(key);
            }
            Some("method") => {
                method = value
                    .and_then(|value| super::literals::string_value(ast, ast.peel_types(value)))
                    .map(|method| method.to_ascii_uppercase());
            }
            None => return,
            _ => {}
        }
    }
    if let (Some(body), Some(method @ ("GET" | "HEAD"))) = (body, method.as_deref()) {
        ctx.report(
            "unicorn/no-invalid-fetch-options",
            body,
            format!("A {method} request cannot have a body, so this throws; set `method` to \"POST\" or remove `body`"),
        );
    }
}

fn remove_listener(ctx: &mut Ctx, callee: Id, args: &[Id]) {
    let ast = ctx.ast;
    let Some(&listener) = args.get(1) else {
        return;
    };
    let value = ast.peel_types(listener);
    let fresh = ast.is(value, &[K::Arrow, K::Function])
        || ast
            .method_call(value)
            .is_some_and(|(_, name)| name == "bind");
    if fresh
        && !args[..2]
            .iter()
            .any(|&argument| ast.kind(argument) == K::Spread)
    {
        ctx.report(
            "unicorn/no-invalid-remove-event-listener",
            callee,
            "This listener is a new function, so nothing is removed; keep the function that was added and pass it here",
        );
    }
}

// code-gauge-allow functionNcss -- both sources of the flags end in the same check
// code-gauge-allow functionCognitiveComplexity -- both sources of the flags end in the same check
fn global_flag(ctx: &mut Ctx, name: &str, args: &[Id]) {
    let ast = ctx.ast;
    let expected = if name == "matchAll" { 1 } else { 2 };
    let Some(&argument) = args.first().filter(|_| args.len() == expected) else {
        return;
    };
    let value = ast.peel_types(argument);
    let value = match ctx.scopes.constant_value(ast, value) {
        Some(constant) if is_only_matched(ctx, value) => constant,
        Some(_) => return,
        None => value,
    };
    let flags = match ast.kind(value) {
        K::Regex => ast
            .field(value, F::Flags)
            .map_or(String::new(), |flags| ast.text(flags).to_owned()),
        K::New | K::Call
            if ast
                .callee(value)
                .is_some_and(|callee| ctx.global(callee, "RegExp")) =>
        {
            match ast.args(value).as_slice() {
                // A regular expression as the pattern passes on its own flags.
                [pattern] if ast.is(*pattern, &[K::Str, K::Template]) => String::new(),
                [_, flags] => match super::literals::string_value(ast, *flags) {
                    Some(flags) => flags,
                    None => return,
                },
                _ => return,
            }
        }
        _ => return,
    };
    if !flags.contains('g') {
        let rule = if name == "matchAll" {
            "oxc/bad-match-all-arg"
        } else {
            "oxc/bad-replace-all-arg"
        };
        ctx.report(
            rule,
            argument,
            format!("`{name}` throws for a regular expression without the `g` flag; add the flag"),
        );
    }
}

/// How many uses of a variable to check.
const MAX_USES: usize = 100;

/// Whether the code only matches with the regular expression that a variable holds. Other code could
/// set `Symbol.match`, after which the methods accept it without the `g` flag.
fn is_only_matched(ctx: &Ctx, variable: Id) -> bool {
    let ast = ctx.ast;
    let Some(symbol) = ctx.scopes.resolve(variable) else {
        return false;
    };
    let symbol = &ctx.scopes.symbols[symbol];
    symbol.refs.len() <= MAX_USES
        && ctx.scopes.refs_of(symbol).all(|r| {
            let Some(call) = ast.ancestors(r.id).nth(1) else {
                return false;
            };
            ast.method_call(call).is_some_and(|(object, name)| {
                matches!(
                    name,
                    "exec"
                        | "match"
                        | "matchAll"
                        | "replace"
                        | "replaceAll"
                        | "search"
                        | "split"
                        | "test"
                ) && (object == r.id || ast.parent_kind(r.id) == K::Args)
            })
        })
}

/// Reports `Math.min(Math.max(100, x), 0)`, whose bounds are in the wrong order.
fn min_max(ctx: &mut Ctx, id: Id, name: &str) {
    let ast = ctx.ast;
    let limits = |id: Id, name: &str| -> Option<(f64, Option<Id>)> {
        let callee = ast.callee(id).filter(|_| ast.kind(id) == K::Call)?;
        let args = ast.args(id);
        if !ctx.global_member(callee, "Math", name) || args.len() != 2 {
            return None;
        }
        match (ast.signed_number(args[0]), ast.signed_number(args[1])) {
            (Some(limit), None) => Some((limit, Some(args[1]))),
            (None, Some(limit)) => Some((limit, Some(args[0]))),
            _ => None,
        }
    };
    let inner_name = if name == "min" { "max" } else { "min" };
    let Some((outer, Some(rest))) = limits(id, name) else {
        return;
    };
    let Some((inner, _)) = limits(ast.peel(rest), inner_name) else {
        return;
    };
    let fixed = if name == "min" {
        inner >= outer
    } else {
        inner <= outer
    };
    if fixed {
        ctx.report(
            "oxc/bad-min-max-func",
            id,
            format!("This always gives {outer}; swap the two bounds"),
        );
    }
}

fn number_format(ctx: &mut Ctx, name: &str, args: &[Id]) {
    let ast = ctx.ast;
    let &[argument] = args else {
        return;
    };
    let Some(value) = ast.signed_number(argument) else {
        return;
    };
    let (low, high) = match name {
        "toString" => (2, 36),
        "toPrecision" => (1, 100),
        _ => (0, 100),
    };
    if !(f64::from(low)..=f64::from(high)).contains(&value.trunc()) {
        ctx.report(
            "oxc/number-arg-out-of-range",
            argument,
            format!(
                "`{name}` throws a RangeError outside {low} to {high}; pass a number in that range"
            ),
        );
    }
}

/// Reports `/^text/.test(value)`, which `value.startsWith("text")` says more plainly.
fn anchored_test(ctx: &mut Ctx, id: Id, regex: Id, value: Id) {
    let ast = ctx.ast;
    let Some((text, start)) = anchored_text(ctx, ast.peel(regex)) else {
        return;
    };
    let method = if start { "startsWith" } else { "endsWith" };
    let simple = ast.is(
        value,
        &[
            K::Ident,
            K::Member,
            K::Subscript,
            K::Call,
            K::Str,
            K::Template,
            K::This,
        ],
    );
    let (open, close) = if simple { ("", "") } else { ("(", ")") };
    let quoted = ctx.quoted(&text);
    let fix = if ast.kind(value) == K::Spread {
        None
    } else {
        ctx.surround(
            false,
            ast.range(id),
            ast.range(value),
            open,
            format!("{close}.{method}({quoted})"),
        )
    };
    ctx.report_fix(
        "unicorn/prefer-string-starts-ends-with",
        id,
        format!("Use `{method}({quoted})`, which is faster and easier to read than this regular expression"),
        fix,
    );
}

fn promise_list(ctx: &mut Ctx, id: Id, name: &str, args: &[Id]) {
    let ast = ctx.ast;
    let &[list] = args else {
        return;
    };
    if ast.kind(list) != K::Array {
        return;
    }
    let items: Vec<Id> = ast.children(list).collect();
    if let &[item] = items.as_slice()
        && ast.kind(item) != K::Spread
        && name != "allSettled"
    {
        let awaited = ast
            .parent(id)
            .filter(|&parent| ast.kind(parent) == K::Await);
        let fix = awaited
            .filter(|&outer| ast.parent_kind(outer) == K::ExpressionStatement)
            .and_then(|_| ctx.unwrap(false, id, item));
        ctx.report_fix(
            "unicorn/no-single-promise-in-promise-methods",
            list,
            format!("`Promise.{name}` with one promise adds nothing; use the promise directly"),
            fix,
        );
        return;
    }
    for item in items.into_iter().filter(|&item| ast.kind(item) == K::Await) {
        let fix = ast
            .first(item)
            .and_then(|promise| ctx.unwrap(false, item, promise));
        ctx.report_fix(
            "unicorn/no-await-in-promise-methods",
            item,
            format!("`await` finishes this promise before the others start; pass the promise to `Promise.{name}` itself"),
            fix,
        );
    }
}

/// Reports callbacks on `new Array(5)`, whose slots are empty and therefore skipped.
fn array_callback(ctx: &mut Ctx, id: Id, object: Id, name: &str, args: &[Id]) {
    let ast = ctx.ast;
    let skips = matches!(
        name,
        "every" | "filter" | "flatMap" | "forEach" | "map" | "reduce" | "reduceRight" | "some"
    );
    let array = ast.peel(object);
    if !skips || args.is_empty() || !ast.is(array, &[K::New, K::Call]) {
        return;
    }
    let is_array = ast
        .callee(array)
        .is_some_and(|callee| ctx.global(callee, "Array"));
    let &[length] = ast.args(array).as_slice() else {
        return;
    };
    let numeric = ast.is(length, &[K::Number, K::Ident])
        || ast.property_name(length) == Some("length")
        || ast.kind(length) == K::Binary && matches!(ast.operator(length), "-" | "*" | "/" | "%");
    if is_array && numeric {
        ctx.report(
            "oxc/uninvoked-array-callback",
            id,
            format!("The array has only empty slots, so `{name}` never calls its callback; use `Array.from({{ length }}, callback)` or call `fill()` first"),
        );
    }
}

pub fn missing_throw(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(value) = ast.first(id).filter(|&value| ast.kind(value) == K::New) else {
        return;
    };
    let is_error = ast.callee(value).is_some_and(|callee| {
        ast.kind(callee) == K::Ident
            && ast.text(callee).ends_with("Error")
            && ctx.scopes.is_unresolved(callee)
    });
    if is_error {
        let start = ast.range(value).start;
        let fix = Fix {
            safe: false,
            edits: vec![(start..start, "throw ".to_owned())],
        };
        ctx.report_fix(
            "oxc/missing-throw",
            value,
            "This creates an error and drops it; write `throw` before `new`",
            Some(fix),
        );
    }
}

/// Reports `a.length === 0 || a.every(f)` and `a.length > 0 && a.some(f)`.
// code-gauge-allow functionNcss -- both sides of the condition are matched against one table of redundant pairs
pub fn length_check(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let operator = ast.operator(id);
    let (method, checks): (&str, &[(&str, &str)]) = match operator {
        "||" => ("every", &[("===", "0")]),
        "&&" => ("some", &[(">", "0"), ("!==", "0")]),
        _ => return,
    };
    let (Some(left), Some(right)) = (ast.field(id, F::Left), ast.field(id, F::Right)) else {
        return;
    };
    let neighbor = if ast.kind(left) == K::Binary && ast.operator(left) == operator {
        ast.field(left, F::Right).unwrap_or(left)
    } else {
        left
    };
    let plain = |member: Id| ast.field(member, F::OptionalChain).is_none();
    let length_of = |test: Id| -> Option<Id> {
        let test = ast.peel(test);
        let length = ast
            .field(test, F::Left)
            .filter(|_| ast.kind(test) == K::Binary)?;
        let limit = ast.text(ast.field(test, F::Right)?);
        (checks.contains(&(ast.operator(test), limit))
            && ast.property_name(length) == Some("length")
            && plain(length))
        .then(|| ast.field(length, F::Object))?
    };
    let array_of = |test: Id| -> Option<Id> {
        let test = ast.peel(test);
        let (object, name) = ast.method_call(test)?;
        (name == method && plain(ast.callee(test)?)).then_some(object)
    };
    let (check, kept) = if let (Some(a), Some(b)) = (length_of(neighbor), array_of(right))
        && ast.same(a, b)
    {
        (neighbor, right)
    } else if let (Some(a), Some(b)) = (length_of(right), array_of(neighbor))
        && ast.same(a, b)
    {
        (right, neighbor)
    } else {
        return;
    };
    let fix = if neighbor == left {
        ctx.unwrap(true, id, kept)
    } else {
        None
    };
    let result = if method == "every" { "true" } else { "false" };
    ctx.report_fix(
        "unicorn/no-useless-length-check",
        check,
        format!("`{method}` already returns {result} for an empty array; remove the length check"),
        fix,
    );
}

pub fn await_expression(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(value) = ast.first(id) else {
        return;
    };
    let kind = ast.peel_types(value);
    // `await null`, `await undefined`, and `await 0;` are ways to wait for one microtask.
    if ast.parent_kind(id) == K::ExpressionStatement
        && ast.is(kind, &[K::Number, K::Str, K::True, K::False])
    {
        return;
    }
    let plain = match ast.kind(kind) {
        K::Object => !may_have_then(ast, kind),
        K::Array
        | K::Arrow
        | K::Function
        | K::Class
        | K::Number
        | K::Str
        | K::Template
        | K::Regex
        | K::True
        | K::False
        | K::JsxElement
        | K::JsxSelfClosing
        | K::Unary
        | K::Update => true,
        K::Binary => !matches!(ast.operator(kind), "&&" | "||" | "??"),
        _ => false,
    };
    if plain && ast.operator(kind) != "void" {
        let fix = ctx.unwrap(false, id, value);
        ctx.report_fix(
            "unicorn/no-unnecessary-await",
            id,
            "This value is not a promise, so `await` only delays the code; remove it",
            fix,
        );
    }
}

/// Whether `await` may call a `then` method of the object.
fn may_have_then(ast: &Ast, object: Id) -> bool {
    ast.children(object)
        .filter(|&property| ast.nodes[property].named)
        .any(|property| {
            property_key(ast, property)
                .and_then(|key| static_key(ast, key))
                .is_none_or(|key| matches!(key.as_str(), "then" | "__proto__"))
        })
}
