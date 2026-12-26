//! What an expression is known to evaluate to, whatever the variables hold.

use super::Ctx;
use super::ast::{F, Id, K};

/// Recursion over nested operators stops here, because the WASM stack is small.
const MAX_DEPTH: u32 = 64;

impl Ctx<'_, '_> {
    /// Whether the expression is always truthy (`Some(true)`) or always falsy (`Some(false)`).
    pub fn truthiness(&self, id: Id) -> Option<bool> {
        self.truth(id, MAX_DEPTH)
    }

    /// Whether the expression is always `null` or `undefined` (`Some(true)`) or never (`Some(false)`).
    pub fn nullishness(&self, id: Id) -> Option<bool> {
        self.nullish(id, MAX_DEPTH)
    }

    /// Whether the expression evaluates to the same value every time.
    pub fn is_constant(&self, id: Id) -> bool {
        self.constant(id, MAX_DEPTH)
    }

    /// Whether the string is a placeholder such as `"_DEV_"`, which a build replaces.
    pub fn is_placeholder(&self, string: Id) -> bool {
        let name = self.ast.text(string).trim_matches(['"', '\'']);
        name.len() > 2
            && name.starts_with('_')
            && name.ends_with('_')
            && name
                .bytes()
                .all(|b| b == b'_' || b.is_ascii_uppercase() || b.is_ascii_digit())
    }

    /// Whether the expression creates an object that nothing else can be equal to.
    pub fn is_new_object(&self, id: Id) -> bool {
        let id = self.ast.peel_types(id);
        match self.ast.kind(id) {
            K::Object | K::Array | K::Arrow | K::Function | K::Generator | K::Class | K::Regex => {
                true
            }
            // A constructor may return an existing object, but the built-in ones do not.
            K::New => self.ast.callee(id).is_some_and(|callee| {
                self.scopes.is_unresolved(callee)
                    && matches!(
                        self.ast.text(callee),
                        "Array"
                            | "Boolean"
                            | "Date"
                            | "Error"
                            | "Map"
                            | "Number"
                            | "Promise"
                            | "RegExp"
                            | "Set"
                            | "String"
                            | "WeakMap"
                            | "WeakSet"
                    )
            }),
            _ => false,
        }
    }

    // code-gauge-allow functionNcss -- one flat match states the truthiness of each expression kind
    fn truth(&self, id: Id, depth: u32) -> Option<bool> {
        let ast = self.ast;
        let depth = depth.checked_sub(1)?;
        if self.is_widened(id) {
            return None;
        }
        let id = ast.peel_types(id);
        let side = |field| {
            ast.field(id, field)
                .and_then(|side| self.truth(side, depth))
        };
        match ast.kind(id) {
            K::True
            | K::Regex
            | K::Object
            | K::Array
            | K::Function
            | K::Generator
            | K::Arrow
            | K::Class
            | K::New
            | K::JsxElement
            | K::JsxSelfClosing => Some(true),
            K::False | K::Null => Some(false),
            K::Ident if self.is_undefined(id) || self.global(id, "NaN") => Some(false),
            K::Number => Some(
                ast.text(id).bytes().any(|b| matches!(b, b'1'..=b'9'))
                    || is_radix_nonzero(ast.text(id)),
            ),
            K::Str if self.is_placeholder(id) => None,
            K::Str => Some(ast.text(id).len() > 2),
            K::Template => {
                let is_text = |part| ast.kind(part) != K::TemplateSub;
                if ast.children(id).all(is_text) {
                    Some(ast.text(id).len() > 2)
                } else {
                    ast.children(id).any(is_text).then_some(true)
                }
            }
            K::Unary => match ast.operator(id) {
                "!" => side(F::Argument).map(|truth| !truth),
                "void" => Some(false),
                "typeof" => Some(true),
                "-" | "+" => ast
                    .field(id, F::Argument)
                    .filter(|&argument| ast.kind(argument) == K::Number)
                    .and_then(|argument| self.truth(argument, depth)),
                _ => None,
            },
            K::Sequence => ast
                .children(id)
                .last()
                .and_then(|last| self.truth(last, depth)),
            K::Assign => side(F::Right),
            K::Binary => logical(ast.operator(id), side(F::Left), side(F::Right)),
            K::Ternary => {
                let consequence = side(F::Consequence)?;
                (side(F::Alternative)? == consequence).then_some(consequence)
            }
            K::Call
                if ast
                    .callee(id)
                    .is_some_and(|callee| self.global(callee, "Boolean")) =>
            {
                match ast.args(id).first() {
                    Some(&argument) => self.truth(argument, depth),
                    None => Some(false),
                }
            }
            _ => None,
        }
    }

    // code-gauge-allow functionNcss -- one flat match states the nullishness of each expression kind
    fn nullish(&self, id: Id, depth: u32) -> Option<bool> {
        let ast = self.ast;
        let depth = depth.checked_sub(1)?;
        let id = ast.peel_types(id);
        let side = |field| {
            ast.field(id, field)
                .and_then(|side| self.nullish(side, depth))
        };
        match ast.kind(id) {
            K::Null => Some(true),
            K::Ident if self.is_undefined(id) => Some(true),
            K::True
            | K::False
            | K::Number
            | K::Str
            | K::Regex
            | K::Object
            | K::Array
            | K::Function
            | K::Generator
            | K::Arrow
            | K::Class
            | K::New
            | K::Update
            | K::JsxElement
            | K::JsxSelfClosing => Some(false),
            K::Template => Some(false),
            K::Unary => Some(ast.operator(id) == "void"),
            K::Sequence => ast
                .children(id)
                .last()
                .and_then(|last| self.nullish(last, depth)),
            K::Assign => side(F::Right),
            K::AugAssign => (!matches!(ast.operator(id), "||=" | "&&=" | "??=")).then_some(false),
            K::Binary => match ast.operator(id) {
                // A falsy left side may be nullish, but then the result is the right side.
                "||" | "??" => (side(F::Right) == Some(false)).then_some(false),
                "&&" => {
                    (side(F::Left) == Some(false) && side(F::Right) == Some(false)).then_some(false)
                }
                _ => Some(false),
            },
            K::Ternary => {
                let consequence = side(F::Consequence)?;
                (side(F::Alternative)? == consequence).then_some(consequence)
            }
            K::Call => {
                let callee = ast.callee(id)?;
                ["Boolean", "Number", "String"]
                    .iter()
                    .any(|name| self.global(callee, name))
                    .then_some(false)
            }
            _ => None,
        }
    }

    /// Whether an assertion such as `false as boolean` states that the value may be another one.
    fn is_widened(&self, id: Id) -> bool {
        let ast = self.ast;
        let id = ast.peel(id);
        let kept = match ast.kind(id) {
            K::AsExpr => ast.children(id).last(),
            K::TypeAssertion => ast.first(id),
            _ => None,
        };
        kept.is_some_and(|kept| {
            let text = ast.text(kept).trim_matches(['<', '>']);
            matches!(text, "boolean" | "number" | "string" | "any" | "unknown")
        })
    }

    fn constant(&self, id: Id, depth: u32) -> bool {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else {
            return false;
        };
        if self.is_widened(id) {
            return false;
        }
        let id = ast.peel_types(id);
        let side = |field| {
            ast.field(id, field)
                .is_some_and(|side| self.constant(side, depth))
        };
        match ast.kind(id) {
            K::Str => !self.is_placeholder(id),
            K::True | K::False | K::Null | K::Number => true,
            K::Ident => self.is_undefined(id),
            K::Template => ast
                .children(id)
                .filter(|&part| ast.kind(part) == K::TemplateSub)
                .all(|part| {
                    ast.first(part)
                        .is_some_and(|part| self.constant(part, depth))
                }),
            K::Unary => {
                ast.operator(id) == "void" || ast.operator(id) != "delete" && side(F::Argument)
            }
            K::Binary => {
                !matches!(ast.operator(id), "in" | "instanceof") && side(F::Left) && side(F::Right)
            }
            _ => false,
        }
    }
}

fn is_radix_nonzero(text: &str) -> bool {
    let hexadecimal = text.starts_with("0x") || text.starts_with("0X");
    hexadecimal
        && text[2..]
            .bytes()
            .any(|b| b.is_ascii_hexdigit() && b != b'0')
}

fn logical(operator: &str, left: Option<bool>, right: Option<bool>) -> Option<bool> {
    // The value of one side that decides the result.
    let decisive = match operator {
        "||" => true,
        "&&" => false,
        _ => return None,
    };
    if left == Some(decisive) || right == Some(decisive) {
        Some(decisive)
    } else {
        left.and(right)
    }
}
