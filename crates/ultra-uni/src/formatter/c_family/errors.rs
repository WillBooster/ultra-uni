//! Finds code that looks like a syntax error, which must not be laid out as if it were complete.
//!
//! The parser accepts anything whose brackets match, so a statement without its semicolon would
//! share a line with the next one. Macros can look the same, so the caller asks the grammar too.

use super::{lexer::Kind, names, view::View};

/// Whether a semicolon or an operand seems to be missing.
// code-gauge-allow functionCognitiveComplexity -- one check per statement form, which share the scan
pub fn looks_broken(view: &View) -> bool {
    // For the code outside brackets and inside each open one.
    let mut scopes = vec![Scope::default()];
    let mut index = 0;
    while index < view.len() {
        if let Some(end) = view.asm_end(index) {
            index = end;
            continue;
        }
        let follows_directive = view
            .trivia(index)
            .any(|position| !view.seen_token(position).is_comment());
        let scope = scopes.last().copied().unwrap_or_default();
        if index > 0 && !follows_directive && lacks_something(view, index, scope) {
            return true;
        }
        match view.text(index) {
            text @ ("(" | "[" | "{") => {
                let before = if index > 0 { view.text(index - 1) } else { "" };
                scopes.push(Scope {
                    has_value: false,
                    is_block: text == "{"
                        && matches!(before, ")" | "else" | "do" | "try" | "const"),
                });
            }
            text @ (")" | "]" | "}") => {
                scopes.pop();
                if let Some(scope) = scopes.last_mut().filter(|_| view.text(index + 1) != ";") {
                    // A block ends a statement, and so may the braces of a value.
                    scope.has_value &= text != "}";
                }
            }
            text @ (";" | "," | "=" | ">") => {
                if let Some(scope) = scopes.last_mut() {
                    scope.has_value = text == "=";
                }
            }
            _ => {}
        }
        index += 1;
    }
    false
}

#[derive(Clone, Copy, Default)]
struct Scope {
    /// Whether a `=` precedes in the statement.
    has_value: bool,
    /// Whether it is the body of a function or of a statement.
    is_block: bool,
}

/// Whether something is missing before the token at `index`.
// code-gauge-allow functionCognitiveComplexity -- one arm per kind of neighboring tokens
// code-gauge-allow functionNcss -- one arm per kind of neighboring tokens
fn lacks_something(view: &View, index: usize, scope: Scope) -> bool {
    let (before, text) = (view.text(index - 1), view.text(index));
    let earlier = if index > 1 { view.text(index - 2) } else { "" };
    // A statement that is only a name can only be a macro.
    let is_alone = view.is_word(index - 1) && matches!(earlier, ";" | "{" | "}" | ":" | ")");
    match text {
        ";" => {
            earlier != "operator"
                && matches!(
                    before,
                    "=" | "+="
                        | "-="
                        | "*="
                        | "/="
                        | "%="
                        | "=="
                        | "!="
                        | "<="
                        | "||"
                        | "+"
                        | "-"
                        | "/"
                        | "%"
                        | "|"
                        | "^"
                        | "<<"
                        | "?"
                )
        }
        "}" => {
            let open = view.mate(index);
            let is_block = view.has_statements(open) || view.text(open + 1) == "return";
            is_block && !is_alone && ends_operand(view, index - 1)
        }
        _ if !view.is_word(index) => false,
        _ if matches!(before, "break" | "continue") => true,
        _ if view.names.is_macro(text) || names::follows_parameters(text) => false,
        _ if view.kind(index - 1) == Kind::Number => names::operator_word(text).is_none(),
        _ if view.kind(index - 1) == Kind::Text => {
            earlier != "extern" && (names::is_specifier(text) || names::starts_statement(text))
        }
        _ if before == ")" => {
            let open = view.mate(index - 1);
            open > 1
                && scope.is_block
                && matches!(view.text(open - 2), ";" | "{" | "}")
                && (view.token(index).newlines > 0 || names::starts_statement(text))
                // A macro that controls the statement on the next line.
                && !view.is_nested_line(index, open - 1)
                && view.is_name(open - 1)
                && !view.names.is_macro(view.text(open - 1))
                && !view.names.is_control(view.text(open - 1))
        }
        _ if view.is_name(index - 1) && !is_alone && !view.names.is_macro(before) => {
            names::starts_statement(text)
                || scope.has_value
                    && (names::is_specifier(text) && !matches!(text, "const" | "volatile")
                        || view.text(index + 1) == "=")
        }
        _ => false,
    }
}

/// Whether the token ends a value that needs a semicolon after it.
fn ends_operand(view: &View, index: usize) -> bool {
    match view.kind(index) {
        Kind::Number | Kind::Text => true,
        Kind::Word => {
            matches!(view.text(index), "break" | "continue" | "return")
                || view.is_name(index) && !view.names.is_macro(view.text(index))
        }
        _ if view.text(index) == ")" => {
            let name = view.mate(index).wrapping_sub(1);
            view.is_name(name) && !view.names.is_macro(view.text(name))
        }
        _ => matches!(view.text(index), "]" | "++" | "--"),
    }
}
