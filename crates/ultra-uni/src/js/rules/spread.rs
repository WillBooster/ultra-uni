use super::super::Ctx;
use super::super::ast::{F, Id, K};

pub fn check(ctx: &mut Ctx, id: Id) {
    if ctx.ast.kind(id) == K::Spread {
        fallback(ctx, id);
        literal(ctx, id);
        copy(ctx, id);
    }
}

/// Reports `{ ...(a || {}) }`, because spreading `undefined` into an object adds nothing.
fn fallback(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(value) = ast.first(id).filter(|_| ast.parent_kind(id) == K::Object) else {
        return;
    };
    let test = ast.peel(value);
    if ast.kind(test) != K::Binary || !matches!(ast.operator(test), "||" | "??") {
        return;
    }
    let (Some(left), Some(right)) = (ast.field(test, F::Left), ast.field(test, F::Right)) else {
        return;
    };
    if ast.kind(right) == K::Object && ast.first(right).is_none() {
        let fix = ctx.unwrap(true, value, left);
        ctx.report_fix(
            "unicorn/no-useless-fallback-in-spread",
            test,
            "Spreading `null` or `undefined` into an object adds nothing, so the empty fallback is unnecessary; remove it",
            fix,
        );
    }
}

/// Reports `[...[a, b]]`, `{ ...{ a } }`, and `f(...[a, b])`.
fn literal(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(value) = ast.first(id).map(|value| ast.peel(value)) else {
        return;
    };
    let nested = match (ast.parent_kind(id), ast.kind(value)) {
        (K::Array | K::Args, K::Array) | (K::Object, K::Object) => true,
        _ => return,
    };
    debug_assert!(nested);
    let first = ast.first(value);
    let last = ast.children(value).last();
    // A slot without an element would become an argument or an empty slot.
    let holes = ast.kind(value) == K::Array
        && ast
            .tokens(value)
            .filter(|&token| ast.text(token) == ",")
            .count()
            >= ast.children(value).count()
        && ast.first(value).is_some()
        && !ast
            .text(value)
            .trim_end_matches(']')
            .trim_end()
            .ends_with(',');
    let fix = first
        .zip(last)
        .filter(|_| !holes)
        .and_then(|(first, last)| {
            let text = &ast.src[ast.range(first).start..ast.range(last).end];
            ctx.replace(true, ast.range(id), text)
        });
    ctx.report_fix(
        "unicorn/no-useless-spread",
        id,
        "Spreading a literal into another one is unnecessary; write its items in place",
        fix,
    );
}

/// Reports `[...x]` where the copy serves nothing.
fn copy(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(array) = ast
        .parent(id)
        .filter(|&array| ast.kind(array) == K::Array && ast.children(array).count() == 1)
    else {
        return;
    };
    let Some(value) = ast.first(id) else {
        return;
    };
    if ast.kind(ast.peel(value)) == K::Array {
        return;
    }
    let (safe, message) = if let Some(consumer) = iterable_consumer(ctx, array) {
        (
            true,
            format!(
                "`{consumer}` accepts any iterable; pass the value without copying it into an array"
            ),
        )
    } else if let Some(certain) = is_fresh_array(ctx, value) {
        (
            certain,
            "The value is already a new array, so copying it is unnecessary; use it directly"
                .to_owned(),
        )
    } else {
        return;
    };
    let fix = ctx.unwrap(safe, array, value);
    ctx.report_fix("unicorn/no-useless-spread", array, message, fix);
}

/// The function that takes `array` as its first argument and accepts any iterable there.
fn iterable_consumer(ctx: &Ctx, array: Id) -> Option<String> {
    let ast = ctx.ast;
    let args = ast
        .parent(array)
        .filter(|&args| ast.kind(args) == K::Args && ast.first(args) == Some(array))?;
    let call = ast.parent(args)?;
    let callee = ast.callee(call)?;
    let known = match ast.kind(call) {
        K::New => ["Map", "Set", "WeakMap", "WeakSet"]
            .iter()
            .any(|name| ctx.global(callee, name)),
        _ => [
            ("Array", "from"),
            ("Object", "fromEntries"),
            ("Promise", "all"),
            ("Promise", "allSettled"),
            ("Promise", "any"),
            ("Promise", "race"),
        ]
        .iter()
        .any(|&(object, name)| {
            ctx.global_member(callee, object, name) && ast.children(args).count() == 1
        }),
    };
    known.then(|| ast.text(callee).to_owned())
}

/// Whether a call that returns a new array surely does, or `None` for other values.
fn is_fresh_array(ctx: &Ctx, value: Id) -> Option<bool> {
    let ast = ctx.ast;
    let mut value = ast.peel_types(value);
    if ast.kind(value) == K::Await {
        value = ast
            .first(value)
            .map_or(value, |inner| ast.peel_types(inner));
        let callee = ast.callee(value)?;
        return ["all", "allSettled"]
            .iter()
            .any(|name| ctx.global_member(callee, "Promise", name))
            .then_some(true);
    }
    let (object, name) = ast.method_call(value)?;
    let is_static =
        |object_name, names: &[&str]| ctx.global(object, object_name) && names.contains(&name);
    if is_static(
        "Object",
        &[
            "entries",
            "getOwnPropertyNames",
            "getOwnPropertySymbols",
            "keys",
            "values",
        ],
    ) || is_static("Array", &["from", "of"])
    {
        return Some(true);
    }
    if ast
        .callee(value)
        .is_some_and(|callee| ast.field(callee, F::OptionalChain).is_some())
    {
        return None;
    }
    // Iterators have some of these methods too, and strings have `slice` and `concat`.
    let source = ast.peel(object);
    let iterator = ast.method_call(source).is_some_and(|(_, name)| {
        matches!(
            name,
            "values"
                | "keys"
                | "entries"
                | "matchAll"
                | "from"
                | "map"
                | "filter"
                | "flatMap"
                | "take"
                | "drop"
        ) && !(ctx.global(
            ast.method_call(source).map_or(source, |(object, _)| object),
            "Object",
        ) || ctx.global(
            ast.method_call(source).map_or(source, |(object, _)| object),
            "Array",
        ))
    });
    // An object of another class may have a method of the same name.
    match name {
        "split" | "toReversed" | "toSorted" | "toSpliced" | "flat" => Some(false),
        "filter" | "flatMap" | "map" => (!iterator).then_some(false),
        _ => None,
    }
}
