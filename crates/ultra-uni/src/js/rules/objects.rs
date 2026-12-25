use std::collections::HashMap;

use super::super::Ctx;
use super::super::ast::{Ast, F, Id, K};
use super::literals::string_value;

#[derive(Clone, Copy, PartialEq)]
enum Property {
    Value,
    Getter,
    Setter,
    Accessors,
}

/// The members of an object or a class by name.
#[derive(Default)]
pub struct Members {
    seen: HashMap<(bool, String), Property>,
}

impl Members {
    /// Records a member. Returns whether it leaves the earlier ones in place, as a setter does with
    /// the getter of the same name.
    pub fn add(&mut self, ast: &Ast, member: Id, is_static: bool, key: &str) -> bool {
        let property = match ast.kind(member) {
            K::Method if ast.token(member, "get").is_some() => Property::Getter,
            K::Method if ast.token(member, "set").is_some() => Property::Setter,
            _ => Property::Value,
        };
        let slot = (is_static, key.to_owned());
        match (self.seen.get(&slot), property) {
            (None, _) => self.seen.insert(slot, property),
            (Some(Property::Getter), Property::Setter)
            | (Some(Property::Setter), Property::Getter) => {
                self.seen.insert(slot, Property::Accessors)
            }
            _ => return false,
        };
        true
    }
}

/// The name of a property that does not depend on run-time values.
pub fn static_key(ast: &Ast, key: Id) -> Option<String> {
    match ast.kind(key) {
        K::PropId | K::ShorthandProp | K::PrivateId => {
            let text = ast.text(key);
            (!text.contains('\\')).then(|| text.to_owned())
        }
        K::Str | K::Template => string_value(ast, key),
        K::Number => ast
            .text(key)
            .parse::<f64>()
            .ok()
            .map(|number| number.to_string()),
        K::Computed => static_key(
            ast,
            ast.first(key)
                .filter(|&key| ast.is(key, &[K::Str, K::Number]))?,
        ),
        _ => None,
    }
}

pub fn object(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let mut seen = Members::default();
    for property in ast.children(id) {
        let name = match ast.kind(property) {
            K::Pair => ast.field(property, F::Key),
            K::Method => ast.field(property, F::Name),
            K::ShorthandProp => Some(property),
            _ => None,
        };
        let Some((name, key)) = name.and_then(|name| Some((name, static_key(ast, name)?))) else {
            continue;
        };
        // The colon form sets the prototype instead of defining a property.
        if key == "__proto__" && ast.kind(property) == K::Pair {
            continue;
        }
        if key == "then" {
            thenable(ctx, property, name);
        }
        if !seen.add(ast, property, false, &key) {
            ctx.report(
                "no-dupe-keys",
                name,
                format!(
                    "`{key}` overwrites an earlier property of the same name; rename or remove one"
                ),
            );
        }
    }
}

/// Reports a `then` method that does not implement the promise protocol, so `await` never settles.
fn thenable(ctx: &mut Ctx, property: Id, name: Id) {
    let ast = ctx.ast;
    let function = match ast.kind(property) {
        K::Method => Some(property),
        K::Pair => ast
            .field(property, F::Value)
            .filter(|&value| ast.is(value, &[K::Arrow, K::Function])),
        _ => None,
    };
    let ignores_callbacks = function.is_some_and(|function| {
        ast.field(function, F::Parameters)
            .is_some_and(|list| ast.first(list).is_none())
            && ast.token(function, "get").is_none()
            && !ast
                .subtree(function)
                .any(|id| ast.is_ident(id, "arguments"))
    });
    if ignores_callbacks {
        ctx.report(
            "unicorn/no-thenable",
            name,
            "`await` calls a `then` method with callbacks and waits forever if it ignores them; rename the method",
        );
    }
}

pub fn array(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let mut expects_element = true;
    for token in ast.tokens(id) {
        let is_comma = !ast.nodes[token].named && ast.text(token) == ",";
        if is_comma && expects_element {
            ctx.report(
                "no-sparse-arrays",
                token,
                "The array has an empty slot here; remove the comma or write `undefined`",
            );
        }
        expects_element = is_comma || !ast.nodes[token].named && ast.text(token) == "[";
    }
}

pub fn pattern(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let empty = ast
        .tokens(id)
        .all(|token| !ast.nodes[token].named && ast.text(token) != ",");
    // `function ({}, used)` skips a parameter.
    let skips = ast.is(
        ast.parent(id).unwrap_or(id),
        &[K::Params, K::RequiredParam, K::OptionalParam],
    );
    if empty && !skips {
        ctx.report(
            "no-empty-pattern",
            id,
            "This pattern binds nothing; name what to take out, or give a default with `=`",
        );
    }
}

/// Reports `{ a: a }` in patterns and `a as a` in imports and exports.
pub fn rename(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (from, to) = match ast.kind(id) {
        K::PairPattern => (ast.field(id, F::Key), ast.field(id, F::Value)),
        K::ImportSpecifier | K::ExportSpecifier => {
            (ast.field(id, F::Name), ast.field(id, F::Alias))
        }
        _ => return,
    };
    let (Some(from), Some(to)) = (from, to) else {
        return;
    };
    let name = if ast.kind(to) == K::AssignPattern {
        ast.field(to, F::Left).unwrap_or(to)
    } else {
        to
    };
    let same = ast.kind(name) == K::Ident
        && ast.is(from, &[K::PropId, K::Str, K::Ident])
        && static_key(ast, from).as_deref().or(Some(ast.text(from))) == Some(ast.text(name));
    if same {
        let fix = ctx.replace(true, ast.range(from).start..ast.range(to).end, ast.text(to));
        let text = ast.text(name);
        ctx.report_fix(
            "no-useless-rename",
            id,
            format!("This renames `{text}` to itself; write `{text}` once"),
            fix,
        );
    }
}
