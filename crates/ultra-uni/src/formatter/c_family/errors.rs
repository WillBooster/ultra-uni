//! Finds code that is a syntax error, which must not be laid out as if it were complete.
//!
//! The parser accepts anything whose brackets match, so a statement without its semicolon would
//! share a line with the next one. Macros can look the same, and the grammar finds errors in valid
//! code with macros, so neither decides alone: what is suspected here is an error if the grammar
//! finds one at the same place that goes away with the missing token.

use std::ops::Range;

use super::{lexer::Kind, names, view::View};

/// A place where the code looks incomplete.
pub struct Suspicion {
    /// From the token before that place to the second one after it, because the grammar can still
    /// accept the first.
    place: Range<usize>,
    /// Where the missing separator would be, and which one, or `None` for a missing operand.
    missing: Option<(usize, &'static str)>,
}

/// Whether the grammar, whose errors `errors_of` finds, confirms one of the suspicions.
pub fn confirms(
    source: &str,
    suspicions: &[Suspicion],
    errors_of: impl Fn(&str) -> Vec<Range<usize>>,
) -> bool {
    // The tree of a larger file does not fit in the memory of a Worker.
    const LARGEST_FILE: usize = 2 << 20;
    // Each suspicion beside an error of the grammar takes another parse.
    const MOST_BYTES: usize = 8 << 20;
    if suspicions.is_empty() || source.len() > LARGEST_FILE {
        return false;
    }
    let errors = errors_of(source);
    let is_near = |suspicion: &&Suspicion| {
        let place = &suspicion.place;
        let next = errors.partition_point(|error| error.end < place.start);
        errors
            .get(next)
            .is_some_and(|error| error.start <= place.end)
    };
    suspicions
        .iter()
        .filter(is_near)
        .take(1 + MOST_BYTES / (source.len() + 1))
        .any(|suspicion| {
            suspicion.missing.is_none_or(|(at, separator)| {
                let completed = [&source[..at], separator, &source[at..]].concat();
                errors_of(&completed).len() < errors.len()
            })
        })
}

pub fn suspicions(view: &View, found: &mut Vec<Suspicion>) {
    // For the code outside brackets and inside each open one.
    let mut scopes = vec![Scope::new(Content::Declarations, 0)];
    let mut index = 0;
    // The end of code that is not checked, which nothing after it can complete.
    let mut resumed = 0;
    while index < view.len() {
        if let Some(end) = view.foreign_end(index) {
            index = end;
            resumed = end;
            let scope = scopes.last_mut().expect("the file has a scope");
            *scope = Scope::new(scope.content, index);
            continue;
        }
        // The grammar reports errors beside many directives inside valid statements.
        let follows_directive = view
            .trivia(index)
            .any(|position| !view.seen_token(position).is_comment());
        let scope = *scopes.last().expect("the file has a scope");
        if index > resumed && !follows_directive && lacks_something(view, index, scope) {
            // The error can be in the head of the statement that follows.
            let next = (view.mate_or(index) + 1).min(view.len() - 1);
            let after = view.token(view.mate_or(next));
            let before = view.token(index - 1);
            let missing = match (view.text(index), scope.content) {
                (";" | ")", _) => None,
                (_, Content::List | Content::Enumerators | Content::Values) => Some(","),
                _ => Some(";"),
            };
            found.push(Suspicion {
                place: before.start as usize..after.end as usize,
                missing: missing.map(|separator| (before.end as usize, separator)),
            });
        }
        match view.text(index) {
            // No statement starts in template arguments, but unknown qualifiers are common there.
            "<" if let Some(close) = view.template_end(index, view.len()) => index = close,
            "(" => scopes.push(Scope::new(Content::Values, index + 1)),
            "[" => scopes.push(Scope::new(Content::Values, index + 1)),
            "{" => scopes.push(Scope::new(content(view, index, scope), index + 1)),
            ")" | "]" | "}" => {
                if scopes.len() > 1 {
                    scopes.pop();
                }
                let outer = scopes.last_mut().expect("the file has a scope");
                outer.close(view, index, scope.content);
            }
            text => scopes
                .last_mut()
                .expect("the file has a scope")
                .read(view, text, index),
        }
        index += 1;
    }
    if index > 1 && lacks_operand(view, index) {
        let last = view.token(index - 1);
        found.push(Suspicion {
            place: last.start as usize..last.end as usize,
            missing: None,
        });
    }
}

/// What brackets hold.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Content {
    /// The declarations of a file or of a namespace, whose brace ends it.
    Declarations,
    /// The declarations of a type.
    Members,
    Statements,
    Enumerators,
    /// A list in braces.
    List,
    /// The content of parentheses or brackets, which can be anything if a macro takes it.
    Values,
}

#[derive(Clone, Copy)]
struct Scope {
    content: Content,
    /// The first token of the current statement.
    start: usize,
    /// Whether the statement has a value: something after a `=`, a `?`, or a `return`.
    has_value: bool,
}

impl Scope {
    fn new(content: Content, start: usize) -> Self {
        Self {
            content,
            start,
            has_value: false,
        }
    }

    fn has_declarations(self) -> bool {
        matches!(self.content, Content::Declarations | Content::Members)
    }

    /// Goes past a token other than a bracket.
    fn read(&mut self, view: &View, text: &str, index: usize) {
        match text {
            _ if index > 0 && view.text(index - 1) == "operator" => {}
            ";" | "else" | "do" => *self = Self::new(self.content, index + 1),
            // A label.
            ":" if index == self.start + 1
                || matches!(
                    view.text(self.start),
                    "case" | "public" | "private" | "protected"
                ) =>
            {
                *self = Self::new(self.content, index + 1);
            }
            "," => self.has_value = false,
            "return" | "co_return" | "?" => self.has_value = true,
            _ => self.has_value |= text.ends_with('=') && !is_comparison(text),
        }
    }

    /// Goes past the bracket that closes `content` in this scope.
    fn close(&mut self, view: &View, close: usize, content: Content) {
        let open = view.mate(close);
        let name = open.wrapping_sub(1);
        let ends_statement = match view.text(close) {
            // The head of a statement, or a macro that is one or controls the next.
            ")" => {
                let is_macro =
                    view.names.is_macro(view.text(name)) && !names::is_asm(view.text(self.start));
                let follows_macros =
                    (self.start..name).all(|index| view.names.is_macro(view.text(index)));
                // `if constexpr (a)`
                is_head(view.text(self.start)) && name <= self.start + 1
                    || is_head(view.text(name))
                    || follows_macros
                        && (is_macro
                            || self.has_declarations()
                            || view.names.is_control(view.text(name)))
                    || is_macro && self.has_declarations() && !self.has_value
            }
            "}" => {
                content == Content::Declarations
                    || content == Content::Statements && !is_lambda(view, open)
            }
            _ => false,
        };
        if ends_statement {
            *self = Self::new(self.content, close + 1);
        }
    }
}

fn is_comparison(text: &str) -> bool {
    matches!(text, "==" | "!=" | "<=" | ">=")
}

fn is_head(text: &str) -> bool {
    matches!(text, "if" | "for" | "while" | "switch" | "catch")
}

/// What the brace at `open` in `scope` starts.
fn content(view: &View, open: usize, scope: Scope) -> Content {
    const LONGEST: usize = 1000;
    let introduction = || {
        (scope.start..open)
            .take(LONGEST)
            .map(|index| view.text(index))
    };
    let first = view.text(scope.start);
    match before(view, open, 1) {
        // `namespace std VISIBILITY(default) {`
        ")" if first == "namespace"
            || first == "inline" && view.text(scope.start + 1) == "namespace" =>
        {
            Content::Declarations
        }
        ")" => {
            let name = before(view, view.mate(open - 1), 1);
            let is_name = view.is_word(view.mate(open - 1).wrapping_sub(1));
            // `int count GUARDED_BY(lock){0};` is a value.
            let is_body = is_name
                && !matches!(name, "return" | "sizeof")
                && view.text(view.mate(open) + 1) != ";";
            if is_head(name) || is_body || is_lambda(view, open) || view.has_statements(open) {
                Content::Statements
            } else {
                Content::List
            }
        }
        "else" | "do" | "try" | "const" | "noexcept" | "override" => Content::Statements,
        "" | ";" | "{" | "}" | ":" if scope.start == open => match scope.content {
            Content::Declarations | Content::Members | Content::Statements => Content::Statements,
            _ => Content::List,
        },
        _ if scope.has_value || matches!(scope.content, Content::List | Content::Enumerators) => {
            Content::List
        }
        _ if introduction().any(|text| text == "enum") => Content::Enumerators,
        _ if introduction().any(|text| matches!(text, "struct" | "class" | "union")) => {
            Content::Members
        }
        _ if introduction().any(|text| matches!(text, "namespace" | "extern")) => {
            Content::Declarations
        }
        // `auto f() -> int {`
        _ if view.has_statements(open)
            || view.text(open + 1) == "return"
            || scope.has_declarations() && introduction().any(|text| text == ")") =>
        {
            Content::Statements
        }
        _ => Content::List,
    }
}

/// Whether the brace at `open` starts the body of a lambda with parameters.
fn is_lambda(view: &View, open: usize) -> bool {
    let parameters = open.checked_sub(1).filter(|&end| view.text(end) == ")");
    let captures = parameters.and_then(|end| view.mate(end).checked_sub(1));
    captures
        .is_some_and(|end| view.text(end) == "]" && before(view, view.mate(end), 1) != "operator")
}

/// The token `offset` tokens before `index`.
fn before<'a>(view: &View<'a>, index: usize, offset: usize) -> &'a str {
    index.checked_sub(offset).map_or("", |at| view.text(at))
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
        "}" => match scope.content {
            Content::Statements | Content::Declarations | Content::Members => {
                matches!(before(view, index, 1), "return" | "break" | "continue")
                    || index > scope.start && ends_statement(view, index, scope)
            }
            _ => false,
        },
        "++" | "--" => {
            view.token(index).newlines > 0
                && scope.content == Content::Statements
                && index > scope.start
                && ends_statement(view, index, scope)
        }
        // `(void)x;` and `[[maybe_unused]] int y;`
        "(" | "["
            if view.token(index).newlines > 0
                && (view.text(index + 1) == "void" && view.text(index + 2) == ")"
                    || view.text(index + 1) == "[") =>
        {
            scope.content == Content::Statements
                && index > scope.start
                && ends_statement(view, index, scope)
        }
        _ if view.is_word(index) => starts_another(view, index, scope),
        _ => {
            view.kind(index) == Kind::Number
                && view.token(index).newlines > 0
                && index > scope.start
                && matches!(view.kind(index - 1), Kind::Number | Kind::Text)
        }
    }
}

/// Whether the token before `index` is an operator without its last operand, and not a part of a
/// name such as `operator>>=`.
fn lacks_operand(view: &View, index: usize) -> bool {
    const LONGEST_OPERATOR: usize = 3;
    is_binary(view.text(index - 1))
        && !(2..=LONGEST_OPERATOR + 1).any(|offset| before(view, index, offset) == "operator")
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

/// Whether the word at `index` starts another statement or element although the one before it has no
/// end.
fn starts_another(view: &View, index: usize, scope: Scope) -> bool {
    let text = view.text(index);
    let is_statement = names::starts_statement(text);
    if index <= scope.start
        || names::operator_word(text).is_some()
        || names::follows_parameters(text)
            && !(text == "const" && (scope.has_value || before(view, index, 1) != ")"))
        || view.names.is_macro(text)
            && !precedes_declaration(view, index)
            && !(scope.content == Content::Statements && names_type(view, index))
    {
        return false;
    }
    if matches!(before(view, index, 1), "break" | "continue") {
        return scope.content == Content::Statements;
    }
    let starts_line = view.token(index).newlines > 0;
    let is_specifier = names::is_specifier(text) && text != "const";
    match scope.content {
        Content::Values => view.kind(index - 1) == Kind::Number && !view.names.is_macro(text),
        Content::List | Content::Enumerators => {
            starts_line
                && ends_operand(view, index - 1, scope)
                && view.is_name(index)
                && !(view.kind(index - 1) == Kind::Text && view.text(index + 1) == "(")
        }
        _ if !starts_line => {
            view.kind(index - 1) == Kind::Number
                || (is_statement
                    || is_specifier
                        && scope.has_value
                        && !names::is_specifier(view.text(index - 1)))
                    && ends_statement(view, index, scope)
        }
        Content::Statements => ends_statement(view, index, scope),
        Content::Declarations | Content::Members => {
            // The name of a function can be below the type that it returns.
            let is_function =
                !scope.has_value && view.is_name(index - 1) && names_function(view, index);
            !is_function && ends_statement(view, index, scope)
        }
    }
}

/// Whether the word at `index` is a macro between the parameters of a function and another
/// declaration.
fn precedes_declaration(view: &View, index: usize) -> bool {
    let name = view.mate(index - 1).wrapping_sub(1);
    view.text(index - 1) == ")"
        && view.is_word(index + 1)
        && !names::follows_parameters(view.text(index + 1))
        && !view.names.is_macro(view.text(index + 1))
        && !view.names.is_macro(view.text(name))
}

/// Whether a line starts with the type of a variable at `index`, such as `FILE *input;`.
fn names_type(view: &View, index: usize) -> bool {
    let mut name = index + 1;
    while view.text(name) == "*" {
        name += 1;
    }
    view.token(index).newlines > 0
        && view.is_name(name)
        && matches!(view.text(name + 1), ";" | "=" | "," | "[")
}

/// Whether a name that can be qualified and parameters are at `index`.
fn names_function(view: &View, mut index: usize) -> bool {
    if view.text(index) == "operator" {
        return true;
    }
    loop {
        index = match view.text(index + 1) {
            "<" => view.skip(index + 1),
            "::" => index + 2,
            next => return next == "(",
        };
        if view.text(index) == "<" {
            return false;
        }
    }
}

/// Whether the statement can end before `index` and lacks only its semicolon.
fn ends_statement(view: &View, index: usize, scope: Scope) -> bool {
    let last = index - 1;
    if view.kind(last) == Kind::Text && continues_literal(view, index) {
        return false;
    }
    let is_block = scope.content == Content::Statements;
    match view.text(last) {
        ")" => {
            let open = view.mate(last);
            let name = open.wrapping_sub(1);
            if view.is_word(name) && before(view, name, 1) == "}" {
                // `} MACRO_AFTER_TABLE(a)`
                false
            } else if scope.has_value
                && view.text(index) == view.text(name)
                && view.text(index + 1) == "("
            {
                // `char text[] = TEXT("a") TEXT("b");`
                false
            } else if open > scope.start
                && (view.is_word(name) || matches!(view.text(name), ">" | "]"))
            {
                // Outside functions, only a declaration with a type is no macro.
                is_block || scope.has_value || name > scope.start
            } else {
                // A cast can precede the next line.
                starts_assignment(view, index)
                    || names::starts_statement(view.text(index))
                    || is_block && view.text(index) == "}"
            }
        }
        "}" => {
            let open = view.mate(last);
            let is_value = scope.has_value || is_block && view.is_name(open.wrapping_sub(1));
            let starts_declaration =
                names::is_specifier(view.text(index)) && view.text(index) != "const";
            is_value || starts_declaration
        }
        // A lone name is a macro or a label.
        _ if last == scope.start => matches!(view.kind(last), Kind::Number),
        _ => ends_operand(view, last, scope),
    }
}

/// Whether a macro that expands to a string is at `index`, between two literals.
fn continues_literal(view: &View, index: usize) -> bool {
    let end = view.mate_or(index + 1);
    view.is_name(index) && view.text(end) == ")" && view.kind(end + 1) == Kind::Text
}

/// Whether the token ends an operand.
fn ends_operand(view: &View, index: usize, scope: Scope) -> bool {
    let text = view.text(index);
    match view.kind(index) {
        Kind::Number => true,
        Kind::Text => before(view, index, 1) != "extern",
        Kind::Word if scope.has_value => {
            !names::starts_statement(text)
                && names::operator_word(text).is_none()
                && !matches!(text, "sizeof" | "new" | "co_await" | "throw")
        }
        Kind::Word => view.is_name(index) && !view.names.is_macro(text),
        _ => match text {
            "]" => !matches!(before(view, index, 1), "]" | "["),
            "++" | "--" => index > 0 && ends_operand(view, index - 1, scope),
            _ => false,
        },
    }
}

/// Whether the name at `index` starts a line with an assignment or a call, and is no operand of the
/// cast before it.
fn starts_assignment(view: &View, index: usize) -> bool {
    view.token(index).newlines > 0
        && view.is_name(index)
        && matches!(
            view.text(index + 1),
            "=" | "." | "->" | "[" | "(" | "++" | "--" | "+=" | "-="
        )
}
