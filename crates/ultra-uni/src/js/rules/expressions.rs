use super::super::Ctx;
use super::super::ast::{Ast, F, Id, K};

/// Keeps a long list of string statements from taking quadratic time.
const MAX_DIRECTIVES: usize = 32;

/// Reports an expression statement that has no effect. Short circuits and ternaries that call
/// something are statements in another form.
// code-gauge-allow functionCognitiveComplexity -- one flat match states which expression kinds have an effect
// code-gauge-allow functionNcss -- one flat match states which expression kinds have an effect
pub fn statement(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let Some(value) = ast.first(id) else {
        return;
    };
    if is_unfinished_assertion(ast, value) {
        ctx.report(
            "no-unused-expressions",
            id,
            "This assertion checks nothing; finish it, for example with `.to.equal(value)`",
        );
        return;
    }
    let directive = ast.kind(value) == K::Str
        && ast.parent(id).is_some_and(|list| {
            let function_body = ast
                .parent(list)
                .is_some_and(|function| ast.is_function(function));
            (ast.kind(list) == K::Program
                || function_body
                || ast.kind(list) == K::Block && ast.parent_kind(list) == K::Module)
                && ast
                    .children(list)
                    .filter(|&child| ast.kind(child) != K::HashBang)
                    .take(MAX_DIRECTIVES)
                    .take_while(|&child| child != id)
                    .all(|earlier| {
                        ast.kind(earlier) == K::ExpressionStatement
                            && ast
                                .first(earlier)
                                .is_some_and(|value| ast.kind(value) == K::Str)
                    })
        });
    if directive || is_type_check(ast, value) {
        return;
    }
    let mut pending = vec![value];
    let mut acts = true;
    while let Some(expression) = pending.pop() {
        let expression = ast.peel_types(expression);
        match ast.kind(expression) {
            K::Binary if matches!(ast.operator(expression), "&&" | "||" | "??") => {
                pending.extend(ast.field(expression, F::Right));
            }
            K::Ternary => {
                // One side may only complete the syntax, as in `a ? b() : null`.
                let sides =
                    [F::Consequence, F::Alternative].map(|side| ast.field(expression, side));
                let acting = sides
                    .into_iter()
                    .flatten()
                    .find(|&side| !ctx.is_constant(side));
                pending.extend(acting.or(sides[0]));
            }
            K::Sequence => pending.extend(ast.children(expression)),
            kind => {
                acts &= match kind {
                    K::Call
                    | K::New
                    | K::Assign
                    | K::AugAssign
                    | K::Update
                    | K::Await
                    | K::Yield => true,
                    // The read may run a getter or subscribe to a value, or a comment on it declares the property.
                    K::Ident | K::Member | K::Subscript => true,
                    K::Unary => {
                        // `!function () {}()` calls the function at once.
                        let calls_function = ast
                            .field(expression, F::Argument)
                            .and_then(|call| ast.callee(call))
                            .is_some_and(|callee| ast.kind(callee) == K::Function);
                        calls_function || matches!(ast.operator(expression), "delete" | "void")
                    }
                    _ => false,
                }
            }
        }
    }
    if !acts {
        ctx.report(
            "no-unused-expressions",
            id,
            "This expression has no effect; use its value, call it, or remove it",
        );
    }
}

/// Whether the statement only makes the compiler check a type, as in `kind satisfies never`.
fn is_type_check(ast: &Ast, value: Id) -> bool {
    let value = ast.peel(value);
    match ast.kind(value) {
        K::Satisfies => true,
        K::AsExpr | K::TypeAssertion => ast
            .children(value)
            .any(|part| matches!(ast.text(part), "never" | "<never>")),
        _ => false,
    }
}

/// Whether an assertion ends in a word that only connects it to a check, as in `expect(x).not`.
fn is_unfinished_assertion(ast: &Ast, value: Id) -> bool {
    let connects = ast.property_name(value).is_some_and(|name| {
        matches!(
            name,
            "be" | "been"
                | "deep"
                | "has"
                | "have"
                | "is"
                | "not"
                | "that"
                | "to"
                | "which"
                | "with"
        )
    });
    connects && is_assertion(ast, value)
}

/// Whether the value is a chain such as `expect(x).to.be`.
fn is_assertion(ast: &Ast, value: Id) -> bool {
    let mut value = ast.peel_types(value);
    loop {
        if ast.property_name(value) == Some("should") {
            return true;
        }
        let inner = ast
            .field(value, F::Object)
            .or_else(|| ast.field(value, F::Function));
        match inner {
            Some(inner) => value = ast.peel_types(inner),
            None => {
                return ast.is(value, &[K::Ident])
                    && matches!(
                        ast.text(value),
                        "expect" | "should" | "assert" | "expectTypeOf"
                    )
                    && ast.parent_kind(value) == K::Call;
            }
        }
    }
}

pub fn unary(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let target = ast.field(id, F::Argument).map(|target| ast.peel(target));
    if ast.operator(id) == "delete" && target.is_some_and(|target| ast.kind(target) == K::Ident) {
        ctx.report(
            "no-delete-var",
            id,
            "`delete` does not remove variables, and modules reject it; assign `undefined` instead",
        );
    }
}

pub fn negation(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let operator = ast.operator(id);
    let Some(left) = ast
        .field(id, F::Left)
        .filter(|&left| ast.kind(left) == K::Unary && ast.operator(left) == "!")
    else {
        return;
    };
    if matches!(operator, "in" | "instanceof") {
        let inner = ast.range(id).start + 1;
        let fix = (!ast.has_comment(ast.range(id))).then(|| super::super::Fix {
            safe: false,
            edits: vec![
                (inner..inner, "(".to_owned()),
                (ast.range(id).end..ast.range(id).end, ")".to_owned()),
            ],
        });
        ctx.report_fix(
            "no-unsafe-negation",
            left,
            format!("`!` applies to the left side only, not to the result of `{operator}`; write `!(a {operator} b)`"),
            fix,
        );
    }
}

pub fn member(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(object), Some(name)) = (ast.field(id, F::Object), ast.property_name(id)) else {
        return;
    };
    if matches!(name, "callee" | "caller") && ctx.global(object, "arguments") {
        ctx.report(
            "no-caller",
            id,
            format!("Strict mode forbids `arguments.{name}`; name the function and use its name"),
        );
    }
    if name == "length"
        && let Some(set) = copied_set(ctx, ast.peel(object))
    {
        let (kept, open, close) = ctx.operand(object, set);
        let fix = ctx.surround(true, ast.range(id), kept, open, format!("{close}.size"));
        ctx.report_fix(
            "unicorn/prefer-set-size",
            id,
            "Copying a `Set` to count it is unnecessary; use its `size`",
            fix,
        );
    }
}

/// The set that `[...set]` or `Array.from(set)` copies.
fn copied_set(ctx: &Ctx, array: Id) -> Option<Id> {
    let ast = ctx.ast;
    let set = match ast.kind(array) {
        K::Array => {
            let mut items = ast.children(array);
            let item = items.next().filter(|&item| ast.kind(item) == K::Spread)?;
            items.next().is_none().then(|| ast.first(item))?
        }
        K::Call if ctx.global_member(ast.callee(array)?, "Array", "from") => {
            match ast.args(array).as_slice() {
                &[set] => Some(set),
                _ => None,
            }
        }
        _ => None,
    }?;
    let value = ctx.scopes.constant_value(ast, set).unwrap_or(set);
    let value = ast.peel_types(value);
    (ast.kind(value) == K::New
        && ast
            .callee(value)
            .is_some_and(|callee| ctx.global(callee, "Set")))
    .then_some(set)
}

pub fn assignment(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    if ast.kind(id) == K::AugAssign && !matches!(ast.operator(id), "&&=" | "||=" | "??=") {
        return;
    }
    let mut pending: Vec<(Id, Id)> = ast
        .field(id, F::Left)
        .zip(ast.field(id, F::Right))
        .into_iter()
        .collect();
    while let Some((left, right)) = pending.pop() {
        // `x = x as T` and `x = /** @type {T} */ (x)` narrow the type of the variable.
        if ast.kind(right) == K::Paren && is_after_type_comment(ast, right) {
            continue;
        }
        let (left, right) = (ast.peel_types(left), ast.peel(right));
        match (ast.kind(left), ast.kind(right)) {
            (K::ArrayPattern, K::Array) => {
                let items = |id| -> Option<Vec<Id>> {
                    let items: Vec<Id> = ast.children(id).collect();
                    let commas = ast
                        .tokens(id)
                        .filter(|&token| ast.text(token) == ",")
                        .count();
                    (commas < items.len().max(1)).then_some(items)
                };
                if let (Some(targets), Some(values)) = (items(left), items(right)) {
                    pending.extend(targets.into_iter().zip(values));
                }
            }
            (K::Ident, K::Ident) | (K::Member | K::Subscript, K::Member | K::Subscript)
                if ast.same(left, right) && !ast.has_effects(left) && !has_setter(ast, left) =>
            {
                let text = ast.text(left);
                ctx.report(
                    "no-self-assign",
                    right,
                    format!("This assigns `{text}` to itself; correct one side or remove it"),
                );
            }
            _ => {}
        }
    }
}

/// Whether a JSDoc comment before the node gives it a type.
pub fn is_after_type_comment(ast: &Ast, id: Id) -> bool {
    let start = ast.range(id).start;
    let index = ast
        .comments
        .partition_point(|comment| comment.start < start);
    index.checked_sub(1).is_some_and(|index| {
        let comment = ast.comments[index].clone();
        ast.src[comment.end..start].trim().is_empty()
            && ast.src[comment.clone()].starts_with("/**")
            && ast.src[comment].contains("@type ")
    })
}

/// Whether assigning the same value to the property is known to act, such as reloading the page.
fn has_setter(ast: &Ast, member: Id) -> bool {
    matches!(
        ast.property_name(member),
        Some(
            "currentTime"
                | "hash"
                | "href"
                | "innerHTML"
                | "location"
                | "outerHTML"
                | "scrollLeft"
                | "scrollTop"
                | "selectedIndex"
                | "src"
                | "value"
        )
    )
}

/// Reports `(a?.b).c` and the like, which throw when the chain stops early.
// code-gauge-allow functionNcss -- one flat match states which parents fail on `undefined`
pub fn optional_chain(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let operand = match ast.kind(id) {
        K::Member | K::Subscript if ast.field(id, F::OptionalChain).is_none() => ast
            .field(id, F::Object)
            .filter(|&object| ast.kind(object) == K::Paren),
        K::Call if ast.field(id, F::OptionalChain).is_none() => ast
            .field(id, F::Function)
            .filter(|&callee| ast.kind(callee) == K::Paren),
        K::New => ast.field(id, F::Constructor),
        // Spreading `undefined` into an object or JSX attributes adds nothing.
        K::Spread if ast.is(ast.parent(id).unwrap_or(id), &[K::Array, K::Args]) => ast.first(id),
        K::Declarator
            if ast
                .field(id, F::Name)
                .is_some_and(|name| ast.is(name, &[K::ObjectPattern, K::ArrayPattern])) =>
        {
            ast.field(id, F::Value)
        }
        K::Assign
            if ast
                .field(id, F::Left)
                .is_some_and(|left| ast.is(left, &[K::ObjectPattern, K::ArrayPattern])) =>
        {
            ast.field(id, F::Right)
        }
        K::ForIn
            if ast
                .field(id, F::Operator)
                .is_some_and(|operator| ast.text(operator) == "of") =>
        {
            ast.field(id, F::Right)
        }
        K::ClassHeritage => ast
            .children(id)
            .find(|&part| ast.kind(part) != K::ImplementsClause)
            .map(|part| {
                ast.field(part, F::Value)
                    .filter(|_| ast.kind(part) == K::ExtendsClause)
                    .unwrap_or(part)
            }),
        _ => None,
    };
    let Some(operand) = operand else {
        return;
    };
    let mut pending = vec![operand];
    while let Some(expression) = pending.pop() {
        let expression = ast.peel(expression);
        match ast.kind(expression) {
            K::AsExpr | K::Satisfies => pending.extend(ast.first(expression)),
            K::Binary => match ast.operator(expression) {
                "||" | "??" => pending.extend(ast.field(expression, F::Right)),
                "&&" => pending.extend(
                    [F::Left, F::Right]
                        .iter()
                        .filter_map(|&side| ast.field(expression, side)),
                ),
                _ => {}
            },
            K::Ternary => {
                pending.extend(
                    [F::Consequence, F::Alternative]
                        .iter()
                        .filter_map(|&side| ast.field(expression, side)),
                );
            }
            K::Await => pending.extend(ast.first(expression)),
            K::Member | K::Subscript | K::Call if is_optional(ctx, expression) => {
                ctx.report(
                    "no-unsafe-optional-chaining",
                    expression,
                    "This throws when the optional chain gives `undefined`; continue the chain with `?.` or add a fallback with `??`",
                );
            }
            _ => {}
        }
    }
}

/// Whether an optional link may end the evaluation of the chain.
pub fn is_optional(ctx: &Ctx, chain: Id) -> bool {
    let ast = ctx.ast;
    let mut id = chain;
    loop {
        let inner = match ast.kind(id) {
            K::Member | K::Subscript => ast.field(id, F::Object),
            K::Call => ast.field(id, F::Function),
            K::NonNull => ast.first(id),
            _ => None,
        };
        let Some(inner) = inner else {
            return false;
        };
        // The link of `(items || [])?.length` never ends the chain.
        if ast.field(id, F::OptionalChain).is_some()
            && ctx.nullishness(inner) != Some(false)
            && !is_guarded(ctx, inner)
        {
            return true;
        }
        id = inner;
    }
}

/// How many uses of a variable to search for a guard, because generated code can have thousands.
const MAX_GUARD_CANDIDATES: usize = 1_000;

/// Whether an earlier `if (!name) return;` or the like proves that the variable has a value.
fn is_guarded(ctx: &Ctx, name: Id) -> bool {
    let ast = ctx.ast;
    let Some(symbol) = ctx
        .scopes
        .resolve(name)
        .map(|symbol| &ctx.scopes.symbols[symbol])
        .filter(|symbol| !symbol.written)
    else {
        return false;
    };
    let guards = |tested: Id| -> Option<bool> {
        let test = ast.parent(ast.unpeel(tested))?;
        let condition = ast.unpeel(test);
        let statement = ast.parent(condition)?;
        let list = ast.parent(statement)?;
        Some(
            ast.kind(test) == K::Unary
                && ast.operator(test) == "!"
                && ast.kind(statement) == K::If
                && ast.field(statement, F::Condition) == Some(condition)
                && ast.last(statement) < name
                && ast.is(list, &[K::Program, K::Block, K::Case, K::Default])
                && ast.contains(list, name)
                && !ctx.flow.completes(ast.field(statement, F::Consequence)?),
        )
    };
    ctx.scopes
        .refs_of(symbol)
        .take(MAX_GUARD_CANDIDATES)
        .any(|reference| guards(reference.id) == Some(true))
}
