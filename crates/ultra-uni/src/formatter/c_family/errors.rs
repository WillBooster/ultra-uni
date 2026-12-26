//! Finds code that looks like a syntax error, which must not be laid out as if it were complete.
//!
//! The parser accepts anything whose brackets match, so a statement without its semicolon would
//! share a line with the next one. Macros can look the same, so the caller asks the grammar whether
//! it finds an error at the same place.

use std::ops::Range;

use super::{lexer::Kind, names, view::View};

/// Where a semicolon or an operand seems to be missing: from the token before that place to the second one
/// after it, because the grammar can still accept the first.
// code-gauge-allow functionCognitiveComplexity -- one check per statement form, which share the scan
pub fn suspicions(view: &View, found: &mut Vec<Range<usize>>) {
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
            let after = view.token((index + 1).min(view.len() - 1));
            found.push(view.token(index - 1).start as usize..after.end as usize);
        }
        match view.text(index) {
            // No statement starts in template arguments, but unknown qualifiers are common there.
            "<" if let Some(close) = view.template_end(index, view.len()) => index = close,
            text @ ("(" | "[" | "{") => {
                let before = if index > 0 { view.text(index - 1) } else { "" };
                scopes.push(Scope {
                    in_parentheses: text == "(",
                    is_block: text == "{"
                        && matches!(before, ")" | "else" | "do" | "try" | "const"),
                    ..Scope::default()
                });
            }
            text @ (")" | "]" | "}") => {
                scopes.pop();
                if let Some(scope) = scopes.last_mut().filter(|_| view.text(index + 1) != ";") {
                    // A block ends a statement, and so may the braces of a value.
                    scope.has_value &= text != "}";
                    scope.has_type &= text != "}";
                }
            }
            text @ (";" | "," | "=" | ">") => {
                if let Some(scope) = scopes.last_mut() {
                    scope.has_value = text == "=";
                    scope.has_type &= text != ";";
                }
            }
            text => {
                if let Some(scope) = scopes.last_mut() {
                    scope.has_type |= starts_type(text);
                }
            }
        }
        index += 1;
    }
    if index > 1 && lacks_operand(view, index) {
        let last = view.token(index - 1);
        found.push(last.start as usize..last.end as usize);
    }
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
    /// Whether a type that is a keyword precedes in the statement.
    has_type: bool,
    in_parentheses: bool,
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
fn lacks_semicolon(view: &View, index: usize, scope: Scope) -> bool {
    let text = view.text(index);
    let starts_line = view.token(index).newlines > 0;
    match before(view, index, 1) {
        "}" if starts_declaration(view, index, index - 1) => true,
        "break" | "continue" => !scope.in_parentheses,
        _ if view.names.is_macro(text)
            || names::follows_parameters(text)
            || names::operator_word(text).is_some() =>
        {
            false
        }
        "}" => starts_line && view.is_name(index) && ends_value(view, index - 1),
        _ if view.kind(index - 1) == Kind::Number => true,
        _ if scope.is_block => {
            (starts_line || names::starts_statement(text)) && ends_statement(view, index)
        }
        _ => (starts_line || view.is_name(index - 1)) && follows_declaration(view, index, scope),
    }
}

/// Whether the code before the word at `index` in a block can only be a whole statement.
fn ends_statement(view: &View, index: usize) -> bool {
    let last = index - 1;
    match view.text(last) {
        ")" => {
            let name = view.mate(last).wrapping_sub(1);
            if view.is_name(name) {
                !view.names.is_macro(view.text(name)) && !view.names.is_control(view.text(name))
            } else {
                !names::starts_statement(view.text(name)) && follows_value(view, index)
            }
        }
        "]" => view.text(last - 1) != "]" && view.text(last - 1) != "[",
        "++" | "--" => ends_operand(view, last - 1),
        _ => {
            view.kind(last) == Kind::Text
                || view.is_name(last)
                    && !view.names.is_macro(view.text(last))
                    && !follows_lone_name(view, index)
        }
    }
}

/// Whether the word at `index` outside blocks, where unknown macros precede many declarations,
/// starts another declaration.
fn follows_declaration(view: &View, index: usize, scope: Scope) -> bool {
    let last = index - 1;
    let text = view.text(index);
    let is_statement = !scope.in_parentheses && names::starts_statement(text);
    let is_assigned = scope.has_value && view.text(index + 1) == "=";
    let is_specifier = names::is_specifier(text) && !matches!(text, "const" | "volatile");
    if view.kind(last) == Kind::Text {
        return before(view, index, 2) != "extern"
            && (is_statement || is_specifier || follows_value(view, index));
    }
    if view.text(last) == ")" {
        return scope.has_value && (is_statement || is_assigned);
    }
    if view.text(last) == "]" {
        return view.text(last - 1) != "]" && (scope.has_type || scope.has_value) && is_specifier;
    }
    if !view.is_name(last) || view.names.is_macro(view.text(last)) {
        return false;
    }
    if before(view, index, 2) == "}" {
        // The name of a type or a variable after the members.
        return view.token(last).newlines == 0
            && view.token(index).newlines > 0
            && is_definition(view, view.mate(index - 2));
    }
    !follows_lone_name(view, index)
        && (is_statement
            || scope.has_value && (is_specifier || is_assigned)
            || scope.has_type && !scope.in_parentheses && starts_type(text))
}

/// Whether the word is a type of its own, which cannot follow another one and a name.
fn starts_type(word: &str) -> bool {
    names::is_type_keyword(word) || matches!(word, "struct" | "union" | "enum")
}

/// Whether the statement before the token is only a name, which can only be a macro.
fn follows_lone_name(view: &View, index: usize) -> bool {
    view.is_word(index - 1)
        && match before(view, index, 2) {
            // The head of a statement, and not a cast.
            ")" => view.is_word(view.mate(index - 2).wrapping_sub(1)),
            "}" => !is_definition(view, view.mate(index - 2)),
            text => matches!(text, ";" | "{" | ":"),
        }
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

/// Whether the brace at `close` ends the value of an assignment or a lambda.
fn ends_value(view: &View, close: usize) -> bool {
    let open = view.mate(close);
    if before(view, open, 1) == "=" {
        return true;
    }
    let parameters = open.checked_sub(1).filter(|&end| view.text(end) == ")");
    let captures = parameters.and_then(|end| view.mate(end).checked_sub(1));
    captures
        .is_some_and(|end| view.text(end) == "]" && before(view, view.mate(end), 1) != "operator")
}

/// Whether the braces hold the body of a function, of a control statement, or of a namespace.
fn is_body(view: &View, open: usize) -> bool {
    if before(view, open, 1) == ")" {
        let name = before(view, view.mate(open - 1), 1);
        // `int count GUARDED_BY(lock){0};` is a value.
        return matches!(name, "if" | "for" | "while" | "switch" | "catch")
            || view.mate(open - 1) > 0
                && view.is_name(view.mate(open - 1) - 1)
                && view.text(view.mate(open) + 1) != ";";
    }
    matches!(before(view, open, 1), "do" | "else")
        || (1..=2).any(|offset| before(view, open, offset) == "namespace")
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
