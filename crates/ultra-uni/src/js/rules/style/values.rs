//! Which values code uses and how it checks them.

use super::super::super::ast::{Ast, F, Id, K};
use super::super::super::scope::flag;
use super::super::super::{Ctx, Fix};
use super::shape::{
    arrow_expression, is_call, is_in_chain, is_number, method_call, outer_parent,
    parameter_default, parameters,
};
use super::{
    AWAIT_MEMBER, GLOBAL_THIS, INDEX_CHECK, LENGTH, NULL, OBJECT_DEFAULT, Selection, UNDEFINED,
};

impl Selection {
    pub(super) fn value(&self, ctx: &mut Ctx, id: Id) {
        let kind = ctx.ast.kind(id);
        match kind {
            K::Null if self.null => null(ctx, id),
            K::Member if self.length => length(ctx, id),
            K::Await if self.await_member => await_member(ctx, id),
            K::Binary if self.index_check => index_check(ctx, id),
            K::Ident if self.undefined && ctx.is_undefined(id) => undefined(ctx, id),
            _ if self.object_default && ctx.ast.is_function(id) => object_default(ctx, id),
            _ => {}
        }
        if self.global_this && matches!(kind, K::Ident | K::ShorthandProp) {
            global_this(ctx, id);
        }
    }
}

fn null(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let outer = ast.unpeel(id);
    let Some(parent) = ast.parent(outer) else {
        return;
    };
    let is_needed = match ast.kind(parent) {
        K::LiteralType => true,
        K::Binary => matches!(ast.operator(parent), "===" | "!=="),
        K::Args => ast
            .parent(parent)
            .is_some_and(|call| takes_null(ast, call, outer)),
        _ => false,
    };
    if !is_needed {
        ctx.report(NULL, id, "Use `undefined` instead of `null`");
    }
}

/// Whether the function that gets `null` has no other way to say the same.
fn takes_null(ast: &Ast, call: Id, null: Id) -> bool {
    if !is_call(ast, call) || ast.field(call, F::OptionalChain).is_some() {
        return false;
    }
    let args = ast.args(call);
    if ast
        .field(call, F::Function)
        .is_some_and(|callee| ast.is_ident(callee, "useRef"))
    {
        return args.len() == 1;
    }
    let Some(method) = method_call(ast, call) else {
        return false;
    };
    let is_plain = ast.kind(method.member) == K::Member;
    let on = |name| ast.is_ident(ast.peel_types(method.object), name);
    match method.name {
        "create" => is_plain && on("Object") && args.len() <= 2 && args[0] == null,
        "useRef" => on("React") && args.len() == 1,
        "insertBefore" => {
            is_plain && args.len() == 2 && args[1] == null && ast.kind(args[0]) != K::Spread
        }
        _ => false,
    }
}

fn length(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(name), Some(object)) = (ast.property_name(id), ast.field(id, F::Object)) else {
        return;
    };
    if !matches!(name, "length" | "size") || ast.kind(object) == K::This || is_in_chain(ast, id) {
        return;
    }
    let compared = ast
        .parent(id)
        .and_then(|parent| Some((parent, zero_check(ast, parent)?)));
    let (start, checks_zero) = compared.unwrap_or((id, false));
    let (check, negated) = boolean_ancestor(ast, start);
    let checks_zero = checks_zero != negated;
    let is_boolean = compared.is_some() || is_boolean(ast, check);
    if !is_boolean && !guards_value(ast, id) {
        return;
    }
    let expected = if checks_zero { "=== 0" } else { "> 0" };
    let operator = expected.trim_end_matches(" 0");
    let is_explicit = ast.kind(check) == K::Binary
        && ast.operator(check) == operator
        && ast
            .field(check, F::Right)
            .is_some_and(|right| is_number(ast, right, 0.0));
    if is_explicit {
        return;
    }
    let fix = is_boolean
        .then(|| compare(ctx, check, id, expected))
        .flatten();
    ctx.report_fix(
        LENGTH,
        check,
        format!("Compare the {name} explicitly with `.{name} {expected}`"),
        fix,
    );
}

/// Replaces a check with a comparison of the length in it.
fn compare(ctx: &Ctx, check: Id, length: Id, expected: &str) -> Option<Fix> {
    let ast = ctx.ast;
    let is_operand =
        ast.kind(check) == K::Unary && matches!(ast.parent_kind(check), K::Unary | K::Await);
    let (open, close) = if is_operand { ("(", ")") } else { ("", "") };
    let range = ast.range(check);
    let follows_word = ast.src[..range.start].ends_with(|c: char| c.is_ascii_alphanumeric());
    let space = if follows_word { " " } else { "" };
    // The property may be no number, such as the size "large".
    ctx.surround(
        false,
        range,
        ast.range(length),
        format!("{space}{open}"),
        format!(" {expected}{close}"),
    )
}

/// Whether a comparison tells zero from other lengths, and if so whether it holds for zero.
// code-gauge-allow functionNcss -- one arm per comparison operator
fn zero_check(ast: &Ast, comparison: Id) -> Option<bool> {
    if ast.kind(comparison) != K::Binary {
        return None;
    }
    let right = ast.field(comparison, F::Right)?;
    let left = ast.field(comparison, F::Left)?;
    let (number, operator) = if ast.kind(right) == K::Number {
        (right, ast.operator(comparison))
    } else {
        let mirrored = match ast.operator(comparison) {
            ">" => "<",
            ">=" => "<=",
            "<" => ">",
            "<=" => ">=",
            other => other,
        };
        (left, mirrored)
    };
    let value = |value| is_number(ast, number, value);
    match operator {
        "===" | "==" | "<=" if value(0.0) => Some(true),
        "<" if value(1.0) => Some(true),
        "!==" | "!=" | ">" if value(0.0) => Some(false),
        ">=" if value(1.0) => Some(false),
        _ => None,
    }
}

/// The outermost `!` and `Boolean()` around an expression, and whether they negate it.
fn boolean_ancestor(ast: &Ast, id: Id) -> (Id, bool) {
    let mut outer = id;
    let mut negated = false;
    while let Some(parent) = outer_parent(ast, outer) {
        if is_not(ast, parent) {
            negated = !negated;
        } else if !is_boolean_call(ast, parent) {
            break;
        }
        outer = parent;
    }
    (outer, negated)
}

fn is_not(ast: &Ast, id: Id) -> bool {
    ast.kind(id) == K::Unary && ast.operator(id) == "!"
}

fn is_boolean_call(ast: &Ast, id: Id) -> bool {
    is_call(ast, id)
        && ast
            .field(id, F::Function)
            .is_some_and(|callee| ast.is_ident(callee, "Boolean"))
        && ast.args(id).len() == 1
}

/// How many logical operators around an expression to look at, because each operand looks.
const MAX_OPERANDS: usize = 1_000;

/// Whether only the truth of the expression matters.
fn is_boolean(ast: &Ast, id: Id) -> bool {
    let mut id = id;
    for _ in 0..MAX_OPERANDS {
        if is_not(ast, id) || is_boolean_call(ast, id) {
            return true;
        }
        let Some(parent) = outer_parent(ast, id) else {
            return false;
        };
        if is_not(ast, parent) || is_boolean_call(ast, parent) {
            return true;
        }
        match ast.kind(parent) {
            K::If | K::While | K::Do | K::For => return true,
            K::Ternary => {
                return ast
                    .field(parent, F::Condition)
                    .is_some_and(|test| ast.peel_types(test) == id);
            }
            K::Binary if matches!(ast.operator(parent), "&&" | "||") => id = parent,
            _ => return false,
        }
    }
    false
}

/// Whether the length decides if another operand becomes the value, as in `items.length && items`.
fn guards_value(ast: &Ast, id: Id) -> bool {
    ast.parent(id)
        .filter(|&parent| ast.kind(parent) == K::Binary)
        .is_some_and(|parent| match ast.operator(parent) {
            "&&" => true,
            "||" => ast
                .field(parent, F::Right)
                .is_some_and(|right| ast.kind(right) != K::Number),
            _ => false,
        })
}

fn await_member(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let member = ast
        .parent(id)
        .filter(|&paren| ast.kind(paren) == K::Paren && ast.field_of(paren) == F::Object)
        .and_then(|paren| ast.parent(paren));
    if let Some(member) = member {
        ctx.report(
            AWAIT_MEMBER,
            member,
            "Put the awaited value in a variable before you access a member",
        );
    }
}

fn index_check(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let (Some(left), Some(right)) = (ast.field(id, F::Left), ast.field(id, F::Right)) else {
        return;
    };
    let value = ast.peel_types(right);
    let expected = match ast.operator(id) {
        "<" if is_number(ast, value, 0.0) => "===",
        ">=" if is_number(ast, value, 0.0) => "!==",
        ">" if ast.signed_number(value) == Some(-1.0) => "!==",
        _ => return,
    };
    let Some(symbol) = ctx.scopes.resolve(ast.peel_types(left)) else {
        return;
    };
    let symbol = &ctx.scopes.symbols[symbol];
    let method = symbol
        .decls
        .first()
        .filter(|_| symbol.flags & flag::CONST != 0)
        .and_then(|decl| ast.field(decl.node, F::Value))
        .filter(|&call| ast.kind(call) == K::Call && !is_in_chain(ast, call))
        .and_then(|call| method_call(ast, call));
    if !method.is_some_and(|method| {
        matches!(
            method.name,
            "indexOf" | "lastIndexOf" | "findIndex" | "findLastIndex"
        )
    }) {
        return;
    }
    let fix = ctx.replace(
        true,
        ast.range(left).end..ast.range(right).end,
        format!(" {expected} -1"),
    );
    ctx.report_fix(
        INDEX_CHECK,
        id,
        format!("Compare the index with `{expected} -1`"),
        fix,
    );
}

fn object_default(ctx: &mut Ctx, function: Id) {
    let ast = ctx.ast;
    for parameter in parameters(ast, function) {
        let object = parameter_default(ast, parameter)
            .map(|value| ast.peel_types(value))
            .filter(|&value| ast.kind(value) == K::Object && ast.first(value).is_some());
        if let Some(object) = object {
            ctx.report(
                OBJECT_DEFAULT,
                object,
                "An argument replaces all of this default object; give each property its own default",
            );
        }
    }
}

// code-gauge-allow functionNcss -- one arm per place where `undefined` can be omitted
fn undefined(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let outer = ast
        .near_ancestors(id)
        .take_while(|&outer| ast.kind(outer) == K::Paren)
        .last()
        .unwrap_or(id);
    let Some(parent) = ast.parent(outer) else {
        return;
    };
    let range = ast.range(outer);
    let after = |before: Id| ctx.replace(true, ast.range(before).end..range.end, "");
    let fix = match ast.kind(parent) {
        K::Return if !returns_value(ast, parent) => {
            let keyword = ast.range(parent).start + "return".len();
            ctx.replace(true, keyword..range.end, "")
        }
        K::Yield if ast.token(parent, "*").is_none() => {
            ctx.replace(true, ast.range(parent), "yield")
        }
        K::Arrow if arrow_expression(ast, parent) == Some(outer) => {
            if return_type(ast, parent).is_some() {
                return;
            }
            ctx.replace(true, range, "{}")
        }
        K::Declarator => {
            let name = ast.field(parent, F::Name);
            let is_let = ast.parent(parent).is_some_and(|list| {
                ast.field(list, F::Kind)
                    .is_some_and(|kind| ast.text(kind) == "let")
            });
            let Some(name) = name.filter(|&name| is_let && ast.kind(name) == K::Ident) else {
                return;
            };
            after(ast.field(parent, F::Type).unwrap_or(name))
        }
        K::AssignPattern | K::ObjectAssignPattern | K::RequiredParam | K::OptionalParam => {
            if !is_useless_default(ast, parent, outer) {
                return;
            }
            // TypeScript would require the argument, and a function counts it in its `length`.
            None
        }
        K::Args => {
            trailing_undefined(ctx, parent, id);
            return;
        }
        _ => return,
    };
    ctx.report_fix(UNDEFINED, id, USELESS, fix);
}

const USELESS: &str = "Remove this `undefined`; the code does the same without it";

/// Whether the function around a `return` declares that it returns something other than nothing.
fn returns_value(ast: &Ast, id: Id) -> bool {
    let function = ast.near_ancestors(id).find(|&outer| ast.is_function(outer));
    function
        .and_then(|function| return_type(ast, function))
        .is_some_and(|annotation| {
            let declared = ast
                .first(annotation)
                .map_or("", |declared| ast.text(declared));
            !matches!(declared, "void" | "undefined")
        })
}

pub fn return_type(ast: &Ast, function: Id) -> Option<Id> {
    ast.children(function).find(|&part| {
        ast.is(
            part,
            &[
                K::TypeAnnotation,
                K::PredicateAnnotation,
                K::AssertsAnnotation,
            ],
        )
    })
}

fn is_useless_default(ast: &Ast, target: Id, value: Id) -> bool {
    let Some(list) = ast.parent(target) else {
        return false;
    };
    if parameter_default(ast, target).or_else(|| ast.field(target, F::Right)) != Some(value) {
        return false;
    }
    // A required parameter cannot follow an optional one.
    ast.kind(list) != K::Params
        || !ast
            .children(list)
            .take_while(|&other| other != target)
            .any(|other| ast.kind(other) == K::OptionalParam)
}

fn trailing_undefined(ctx: &mut Ctx, args: Id, id: Id) {
    let ast = ctx.ast;
    let Some(call) = ast.parent(args).filter(|&call| is_call(ast, call)) else {
        return;
    };
    let before = std::iter::successors(ast.previous(id), |&at| ast.previous(at));
    let mut after = std::iter::successors(ast.next(id), |&at| ast.next(at));
    let is_named = |at: &Id| ast.nodes[*at].named;
    // One finding covers all trailing arguments.
    let is_first = !before
        .into_iter()
        .find(is_named)
        .is_some_and(|before| ctx.is_undefined(before));
    if !is_first || !after.all(|after| !is_named(&after) || ctx.is_undefined(after)) {
        return;
    }
    let Some(callee) = ast.field(call, F::Function) else {
        return;
    };
    let name = match ast.kind(callee) {
        K::Ident => ast.text(callee),
        K::Member => ast.property_name(callee).unwrap_or(""),
        _ => "",
    };
    let is_bind = name == "bind" && ast.kind(callee) == K::Member;
    if name.starts_with("set")
        || needs_undefined(name)
        || is_bind && ast.first(args) != ast.children(args).last()
    {
        return;
    }
    ctx.report(UNDEFINED, id, USELESS);
}

fn needs_undefined(function: &str) -> bool {
    matches!(
        function,
        "add"
            | "createContext"
            | "equal"
            | "has"
            | "include"
            | "includes"
            | "is"
            | "not"
            | "notEqual"
            | "notPropertyVal"
            | "notSame"
            | "notStrictEqual"
            | "property"
            | "propertyVal"
            | "push"
            | "ref"
            | "same"
            | "strictEqual"
            | "strictNotSame"
            | "strictSame"
            | "toBe"
            | "toContain"
            | "toContainEqual"
            | "toEqual"
            | "toHaveBeenCalledWith"
            | "unshift"
            | "useRef"
    )
}

fn global_this(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    if !matches!(ast.text(id), "window" | "self" | "global") || !ctx.scopes.is_unresolved(id) {
        return;
    }
    let Some(parent) = ast.parent(id) else {
        return;
    };
    let is_window_member = ast.kind(parent) == K::Member
        && ast.parent_kind(parent) != K::TypeQuery
        && ast.text(id) == "window"
        && ast
            .property_name(parent)
            .is_some_and(|name| belongs_to_window(ast, parent, name));
    let is_typeof = ast
        .parent(ast.unpeel(id))
        .is_some_and(|outer| ast.kind(outer) == K::Unary && ast.operator(outer) == "typeof");
    let is_indexed = ast.kind(parent) == K::Subscript && ast.field_of(id) == F::Object;
    if is_window_member || is_typeof || is_indexed {
        return;
    }
    ctx.report(
        GLOBAL_THIS,
        id,
        "Use `globalThis`, which exists in every environment",
    );
}

fn belongs_to_window(ast: &Ast, member: Id, name: &str) -> bool {
    if matches!(
        name,
        "addEventListener" | "removeEventListener" | "dispatchEvent"
    ) {
        let call = ast
            .parent(member)
            .filter(|&call| is_call(ast, call) && ast.field_of(member) == F::Function);
        return call.is_none_or(|call| {
            ast.args(call).first().is_some_and(|&event| {
                ast.kind(event) == K::Str && ast.plain_string(event).is_some_and(is_window_event)
            })
        });
    }
    name.strip_prefix("on").is_some_and(is_window_event) || is_window_property(name)
}

fn is_window_event(name: &str) -> bool {
    matches!(
        name,
        "resize"
            | "blur"
            | "focus"
            | "load"
            | "scroll"
            | "scrollend"
            | "wheel"
            | "beforeunload"
            | "message"
            | "messageerror"
            | "pagehide"
            | "pagereveal"
            | "pageshow"
            | "pageswap"
            | "unload"
    )
}

fn is_window_property(name: &str) -> bool {
    matches!(
        name,
        "name"
            | "locationbar"
            | "menubar"
            | "personalbar"
            | "scrollbars"
            | "statusbar"
            | "toolbar"
            | "status"
            | "close"
            | "closed"
            | "stop"
            | "focus"
            | "blur"
            | "frames"
            | "length"
            | "top"
            | "opener"
            | "parent"
            | "frameElement"
            | "open"
            | "originAgentCluster"
            | "postMessage"
            | "event"
            | "screen"
            | "visualViewport"
            | "moveTo"
            | "moveBy"
            | "resizeTo"
            | "resizeBy"
            | "innerWidth"
            | "innerHeight"
            | "outerWidth"
            | "outerHeight"
            | "scrollX"
            | "pageXOffset"
            | "scrollY"
            | "pageYOffset"
            | "scroll"
            | "scrollTo"
            | "scrollBy"
            | "screenX"
            | "screenLeft"
            | "screenY"
            | "screenTop"
            | "screenWidth"
            | "screenHeight"
            | "devicePixelRatio"
    )
}
