use std::collections::HashMap;

use super::super::super::Ctx;
use super::super::super::ast::{Ast, F, Id, K};
use super::super::super::scope::flag;
use super::shape::{
    ExpressionParents, arrow_expression, is_call, is_in_chain, is_number, is_optional_link,
    method_call, parameter_default, parameters, same_expression,
};
use super::{
    AWAIT_MEMBER, GLOBAL_THIS, INDEX_CHECK, LENGTH, NULL, OBJECT_DEFAULT, Selection, UNDEFINED,
};

impl Selection {
    pub(super) fn value(&mut self, ctx: &mut Ctx, id: Id) {
        let kind = ctx.ast.kind(id);
        match kind {
            K::Null if self.null => null(ctx, id),
            K::Member if self.length => length(ctx, id, &self.parents),
            K::Await if self.await_member => await_member(ctx, id),
            K::Binary if self.index_check => index_check(ctx, id, &mut self.index_searches),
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
        K::Args => takes_null(ast, parent, outer),
        _ => false,
    };
    if !is_needed {
        ctx.report(
            NULL,
            id,
            "Replace `null` only if the API and its callers accept `undefined`",
        );
    }
}

fn takes_null(ast: &Ast, list: Id, null: Id) -> bool {
    let Some(call) = ast.parent(list) else {
        return false;
    };
    if !is_call(ast, call) || ast.field(call, F::OptionalChain).is_some() {
        return false;
    }
    let mut args = ast.children(list);
    let Some(first) = args.next() else {
        return false;
    };
    let second = args.next();
    if args.next().is_some() {
        return false;
    }
    if ast
        .field(call, F::Function)
        .is_some_and(|callee| ast.is_ident(callee, "useRef"))
    {
        return second.is_none();
    }
    let Some(method) = method_call(ast, call) else {
        return false;
    };
    let is_plain = ast.kind(method.member) == K::Member;
    let on = |name| ast.is_ident(ast.peel_types(method.object), name);
    match method.name {
        "create" => is_plain && on("Object") && first == null,
        "useRef" => on("React") && second.is_none(),
        "insertBefore" => is_plain && second == Some(null) && ast.kind(first) != K::Spread,
        _ => false,
    }
}

fn length(ctx: &mut Ctx, id: Id, parents: &ExpressionParents) {
    let ast = ctx.ast;
    let (Some(name), Some(object)) = (ast.property_name(id), ast.field(id, F::Object)) else {
        return;
    };
    if !matches!(name, "length" | "size")
        || ast.kind(object) == K::This
        || !parents.outer_parent(ast, id).is_some_and(|parent| {
            matches!(
                ast.kind(parent),
                K::Binary | K::If | K::While | K::Do | K::For | K::Ternary
            ) || is_not(ast, parent)
                || is_boolean_call(ast, parent)
        })
        || is_in_chain(ast, id)
    {
        return;
    }
    let compared = ast
        .parent(id)
        .and_then(|parent| Some((parent, zero_check(ast, parent)?)));
    let (start, checks_zero) = compared.unwrap_or((id, false));
    let (check, negated) = boolean_ancestor(ast, start, parents);
    let checks_zero = checks_zero != negated;
    if compared.is_none() && !guards_value(ast, id) && !is_boolean(ast, check, parents) {
        return;
    }
    let operator = if checks_zero { "===" } else { ">" };
    let is_explicit = ast.kind(check) == K::Binary
        && ast.operator(check) == operator
        && ast
            .field(check, F::Right)
            .is_some_and(|right| is_number(ast, right, 0.0));
    if !is_explicit {
        ctx.report(
            LENGTH,
            check,
            format!("This `{name}` check omits an explicit `{operator} 0` comparison"),
        );
    }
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

fn boolean_ancestor(ast: &Ast, id: Id, parents: &ExpressionParents) -> (Id, bool) {
    let mut outer = id;
    let mut negated = false;
    while let Some(parent) = parents.outer_parent(ast, outer) {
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
        && ast.arguments(id).take(2).count() == 1
}

/// How many logical operators around an expression to look at, because each operand looks.
const MAX_OPERANDS: usize = 1_000;

fn is_boolean(ast: &Ast, id: Id, parents: &ExpressionParents) -> bool {
    let mut id = id;
    for _ in 0..MAX_OPERANDS {
        if is_not(ast, id) || is_boolean_call(ast, id) {
            return true;
        }
        let Some(parent) = parents.outer_parent(ast, id) else {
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

fn index_check(ctx: &mut Ctx, id: Id, searches: &mut HashMap<Id, bool>) {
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
    let Some(call) = symbol
        .decls
        .first()
        .filter(|_| symbol.flags & flag::CONST != 0)
        .and_then(|decl| ast.field(decl.node, F::Value))
        .filter(|&call| ast.kind(call) == K::Call)
    else {
        return;
    };
    if !*searches
        .entry(call)
        .or_insert_with(|| is_index_search(ast, call))
    {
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

fn is_index_search(ast: &Ast, call: Id) -> bool {
    !is_in_chain(ast, call)
        && method_call(ast, call).is_some_and(|method| {
            matches!(
                method.name,
                "indexOf" | "lastIndexOf" | "findIndex" | "findLastIndex"
            )
        })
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

const OMIT_UNDEFINED: &str = "Omit `undefined` if the types and behavior stay the same";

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
            ctx.replace(!ctx.typescript, keyword..range.end, "")
        }
        K::Yield if ast.token(parent, "*").is_none() => {
            ctx.replace(true, ast.range(parent), "yield")
        }
        K::Arrow if arrow_expression(ast, parent) == Some(outer) => {
            if return_type(ast, parent).is_some() {
                return;
            }
            ctx.replace(!ctx.typescript, range, "{}")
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
        K::AssignPattern | K::ObjectAssignPattern
            if ast.parent_kind(parent) != K::Params && ast.field_of(outer) == F::Right =>
        {
            None
        }
        K::Args if outer == id => {
            trailing_undefined(ctx, parent, id);
            return;
        }
        K::Ternary if guarded_index(ast, parent, ast.field_of(outer)) == Some(true) => {
            ctx.report(
                UNDEFINED,
                id,
                "This index guard returns `undefined` outside the checked range",
            );
            return;
        }
        _ => return,
    };
    ctx.report_fix(UNDEFINED, id, OMIT_UNDEFINED, fix);
}

fn guarded_index(ast: &Ast, conditional: Id, fallback: F) -> Option<bool> {
    let branch = match fallback {
        F::Consequence => F::Alternative,
        F::Alternative => F::Consequence,
        _ => return None,
    };
    let read = ast.peel_types(ast.field(conditional, branch)?);
    let test = ast.peel_types(ast.field(conditional, F::Condition)?);
    if ast.kind(read) != K::Subscript || is_optional_link(ast, read) || ast.kind(test) != K::Binary
    {
        return None;
    }
    let object = ast.peel_types(ast.field(read, F::Object)?);
    let (index, offset) = index_offset(ast, ast.peel_types(ast.field(read, F::Index)?))?;
    if !is_reference_or_literal(ast, object) || !is_reference_or_literal(ast, index) {
        return None;
    }
    let (low, high, inclusive) = ordered_bounds(ast, test, fallback == F::Consequence)?;
    if same_expression(ast, index, high) {
        return Some(ast.signed_number(low) == Some(if inclusive { offset } else { offset - 1.0 }));
    }
    if offset != 0.0 || !same_expression(ast, index, low) {
        return None;
    }
    let (length, adjustment) = index_offset(ast, high)?;
    Some(
        adjustment == if inclusive { 1.0 } else { 0.0 }
            && ast.kind(length) == K::Member
            && !is_optional_link(ast, length)
            && ast.property_name(length) == Some("length")
            && same_expression(ast, object, ast.field(length, F::Object)?),
    )
}

fn index_offset(ast: &Ast, expression: Id) -> Option<(Id, f64)> {
    if ast.kind(expression) != K::Binary || ast.operator(expression) != "-" {
        return Some((expression, 0.0));
    }
    let offset = ast.signed_number(ast.peel_types(ast.field(expression, F::Right)?))?;
    if offset <= 0.0 || offset > 9_007_199_254_740_991.0 || offset.fract() != 0.0 {
        return None;
    }
    Some((ast.peel_types(ast.field(expression, F::Left)?), offset))
}

fn is_reference_or_literal(ast: &Ast, id: Id) -> bool {
    matches!(
        ast.kind(id),
        K::Ident | K::This | K::Super | K::Number | K::Str | K::True | K::False | K::Null
    )
}

fn ordered_bounds(ast: &Ast, test: Id, invert: bool) -> Option<(Id, Id, bool)> {
    let left = ast.peel_types(ast.field(test, F::Left)?);
    let right = ast.peel_types(ast.field(test, F::Right)?);
    let operator = ast.operator(test);
    let reverse = match operator {
        "<" | "<=" => false,
        ">" | ">=" => true,
        _ => return None,
    };
    let inclusive = matches!(operator, "<=" | ">=") != invert;
    Some(if reverse != invert {
        (right, left, inclusive)
    } else {
        (left, right, inclusive)
    })
}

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

pub(super) fn parameter_defaults(ctx: &mut Ctx, list: Id) {
    let ast = ctx.ast;
    for parameter in ast.children(list) {
        if let Some(value) = parameter_default(ast, parameter).map(|value| ast.peel(value))
            && ctx.is_undefined(value)
        {
            // Removing the default can change the function's arity.
            ctx.report(UNDEFINED, value, OMIT_UNDEFINED);
        }
        // A required parameter cannot follow an optional one.
        if ast.kind(parameter) == K::OptionalParam {
            break;
        }
    }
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
    ctx.report(
        UNDEFINED,
        id,
        "Omit `undefined` only if the argument is optional and omission has the same effect",
    );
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
        format!(
            "This expression references the environment-specific global `{}`",
            ast.text(id)
        ),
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
            ast.arguments(call).next().is_some_and(|event| {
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
