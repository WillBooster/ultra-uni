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
    index > 1 && lacks_operand(view, index)
}

/// Whether the token before `index` is an operator without its last operand, and not a part of a
/// name such as `operator>>=`.
fn lacks_operand(view: &View, index: usize) -> bool {
    let is_punctuation = |at: usize| view.kind(at) == Kind::Punctuation;
    let start = (0..index).rev().find(|&at| !is_punctuation(at));
    is_binary(view.text(index - 1)) && start.is_none_or(|at| view.text(at) != "operator")
}

/// Whether an operator always needs an operand after it.
fn is_binary(text: &str) -> bool {
    matches!(
        text,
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

#[derive(Clone, Copy, Default)]
struct Scope {
    /// Whether a `=` precedes in the statement.
    has_value: bool,
    /// Whether it is the body of a function or of a statement.
    is_block: bool,
}

/// Whether something is missing before the token at `index`.
fn lacks_something(view: &View, index: usize, scope: Scope) -> bool {
    match view.text(index) {
        ";" => lacks_operand(view, index),
        ")" => {
            // A macro can take an operator, or code that ends with one, as its argument.
            let open = view.mate(index);
            let is_argument =
                open > 0 && view.is_word(open - 1) && !names::starts_statement(view.text(open - 1));
            !is_argument
                && !matches!(before(view, index, 2), "(" | "...")
                && lacks_operand(view, index)
        }
        "}" => {
            let open = view.mate(index);
            let is_block =
                view.has_statements(open) || view.text(open + 1) == "return" || is_body(view, open);
            matches!(before(view, index, 1), "return" | "break" | "continue")
                || is_block && !follows_lone_name(view, index) && ends_operand(view, index - 1)
        }
        _ => view.is_word(index) && lacks_semicolon(view, index, scope),
    }
}

/// Whether the word at `index` starts a statement although the one before it has no end.
// code-gauge-allow functionCognitiveComplexity -- one arm per kind of token before the word
fn lacks_semicolon(view: &View, index: usize, scope: Scope) -> bool {
    let text = view.text(index);
    let starts_line = view.token(index).newlines > 0;
    match before(view, index, 1) {
        "}" => {
            starts_declaration(view, index, index - 1)
                || follows_value(view, index) && ends_lambda(view, index - 1)
        }
        "break" | "continue" => true,
        _ if view.names.is_macro(text) || names::follows_parameters(text) => false,
        // `i++`
        "++" | "--" => ends_operand(view, index - 2) && starts_line,
        // `a[1]`
        "]" => {
            !matches!(before(view, index, 2), "[" | "]")
                && (scope.has_value || scope.is_block)
                && follows_value(view, index)
        }
        // `x = f(a)` before `y = 2`.
        ")" if scope.has_value => {
            starts_line && (view.text(index + 1) == "=" || names::starts_statement(text))
        }
        ")" => scope.is_block && follows_call(view, index),
        _ => match view.kind(index - 1) {
            Kind::Number => names::operator_word(text).is_none(),
            Kind::Text => {
                before(view, index, 2) != "extern"
                    && (names::is_specifier(text)
                        || names::starts_statement(text)
                        || follows_value(view, index))
            }
            _ => follows_name(view, index, scope),
        },
    }
}

/// Whether the word at `index` cannot follow the name before it.
fn follows_name(view: &View, index: usize, scope: Scope) -> bool {
    let name = index - 1;
    if !view.is_name(name) || view.names.is_macro(view.text(name)) {
        return false;
    }
    let text = view.text(index);
    if before(view, index, 2) == "}" {
        // The name of a type or a variable after the members.
        return view.token(name).newlines == 0
            && view.token(index).newlines > 0
            && is_definition(view, view.mate(index - 2));
    }
    let is_specifier = names::is_specifier(text) && !matches!(text, "const" | "volatile");
    !follows_lone_name(view, index)
        && (names::starts_statement(text)
            || scope.has_value && (is_specifier || view.text(index + 1) == "="))
}

/// Whether the statement before the token is only a name, which can only be a macro.
fn follows_lone_name(view: &View, index: usize) -> bool {
    view.is_word(index - 1) && matches!(before(view, index, 2), ";" | "{" | "}" | ":" | ")")
}

/// The token `offset` tokens before `index`.
fn before<'a>(view: &View<'a>, index: usize, offset: usize) -> &'a str {
    index.checked_sub(offset).map_or("", |at| view.text(at))
}

/// Whether the token starts a line with an assignment, a call, or another statement, so that it
/// does not go on with the value before it.
fn follows_value(view: &View, index: usize) -> bool {
    view.token(index).newlines > 0
        && view.is_name(index)
        && matches!(
            view.text(index + 1),
            "=" | "." | "->" | "[" | "(" | "++" | "--" | "+=" | "-="
        )
}

fn ends_lambda(view: &View, close: usize) -> bool {
    let open = view.mate(close);
    let parameters = open.checked_sub(1).filter(|&end| view.text(end) == ")");
    let captures = parameters.and_then(|end| view.mate(end).checked_sub(1));
    captures.is_some_and(|end| view.text(end) == "]")
}

/// Whether the braces hold the body of a function or of a namespace.
fn is_body(view: &View, open: usize) -> bool {
    if before(view, open, 1) == ")" {
        let parameters = view.mate(open - 1);
        // `int count GUARDED_BY(lock){0};` is a value.
        return parameters > 0
            && view.is_name(parameters - 1)
            && view.text(view.mate(open) + 1) != ";";
    }
    (1..=2).any(|offset| before(view, open, offset) == "namespace")
}

/// Whether a statement starts at `index` after a call that is a statement without a semicolon.
fn follows_call(view: &View, index: usize) -> bool {
    let open = view.mate(index - 1);
    open > 1
        && matches!(view.text(open - 2), ";" | "{" | "}")
        && (view.token(index).newlines > 0 || names::starts_statement(view.text(index)))
        && view.is_name(open - 1)
        && !view.names.is_macro(view.text(open - 1))
        && !view.names.is_control(view.text(open - 1))
}

/// Whether a declaration starts at `index`, on a new line after the definition that ends at `close`.
fn starts_declaration(view: &View, index: usize, close: usize) -> bool {
    let text = view.text(index);
    view.token(index).newlines > 0
        && !matches!(text, "const" | "volatile")
        && names::is_specifier(text)
        && is_definition(view, view.mate(close))
}

/// Whether the braces at `open` hold the members of a type or a value, so that a semicolon ends the
/// statement after them.
fn is_definition(view: &View, open: usize) -> bool {
    if open == 0 || view.text(open - 1) == "=" {
        return open > 0;
    }
    let mut start = open;
    while start > 0 && (view.is_word(start - 1) || matches!(view.text(start - 1), "::" | ":" | ","))
    {
        start -= 1;
    }
    (start..open).any(|at| matches!(view.text(at), "struct" | "class" | "union" | "enum"))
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
