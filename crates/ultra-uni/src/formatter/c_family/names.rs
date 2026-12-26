//! What the names in a file stand for, as far as the file shows it.

use std::collections::HashSet;

use super::lexer::{Dialect, Kind, Token, lex};

/// The names of types and of macros that start a loop or a condition.
#[derive(Default)]
pub struct Names<'a> {
    types: HashSet<&'a str>,
    templates: HashSet<&'a str>,
    controls: HashSet<&'a str>,
    macros: HashSet<&'a str>,
    pragmas: HashSet<&'a str>,
}

impl<'a> Names<'a> {
    // code-gauge-allow functionCognitiveComplexity -- one pass over the tokens for every kind of name
    // code-gauge-allow functionNcss -- one pass over the tokens for every kind of name
    pub fn collect(tokens: &[Token], source: &'a str) -> Self {
        let mut names = Self::default();
        let code: Vec<Token> = tokens
            .iter()
            .copied()
            .filter(|token| !token.is_comment())
            .collect();
        for (index, &token) in code.iter().enumerate() {
            let text = |offset: usize| {
                code.get(index + offset)
                    .filter(|token| token.is_code())
                    .map_or("", |token| token.text(source))
            };
            let is_word = |offset: usize| {
                code.get(index + offset)
                    .is_some_and(|token| token.kind == Kind::Word)
            };
            match token.kind {
                Kind::Directive => names.read_macro(token.text(source)),
                Kind::Word => match text(0) {
                    "struct" | "class" | "enum" | "union" | "typename" if is_word(1) => {
                        let named = if is_word(2) { text(2) } else { text(1) };
                        names.add_type(text(1));
                        names.add_type(named);
                    }
                    "template" if text(1) == "<" => names.add_template(&code[index + 1..], source),
                    "using" if text(2) == "=" => names.add_type(text(1)),
                    name if is_word(1)
                        && !is_reserved(text(1))
                        && matches!(text(2), ";" | "=" | "," | ")" | "(" | "[" | "{") =>
                    {
                        names.add_type(name);
                    }
                    _ => {}
                },
                Kind::Punctuation if text(0) == "}" && is_word(1) && text(2) == ";" => {
                    names.add_type(text(1));
                }
                _ => {}
            }
        }
        names.add_indented_controls(&code, source);
        names
    }

    /// Adds the macros that every use shows to control the statement on the next line, which is
    /// indented more. Nothing else tells what a macro of another file does.
    // code-gauge-allow functionNcss -- one scan over the calls at the start of a statement
    fn add_indented_controls(&mut self, code: &[Token], source: &'a str) {
        const LONGEST: usize = 200;
        let text = |index: usize| {
            code.get(index)
                .filter(|token| token.is_code())
                .map_or("", |token| token.text(source))
        };
        let mut nested = HashSet::new();
        let mut others = HashSet::new();
        let mut depth = 0_usize;
        for index in 1..code.len() {
            match text(index - 1) {
                "{" => depth += 1,
                "}" => depth = depth.saturating_sub(1),
                ";" | ":" => {}
                _ => continue,
            }
            let name = text(index);
            let is_call = depth > 0
                && code[index].kind == Kind::Word
                && !is_reserved(name)
                && text(index + 1) == "(";
            if !is_call {
                continue;
            }
            let mut open = 0;
            let close = (index + 1..code.len()).take(LONGEST).find(|&at| {
                match text(at) {
                    "(" => open += 1,
                    ")" => open -= 1,
                    _ => {}
                }
                open == 0
            });
            let Some(next) = close.map(|close| close + 1) else {
                continue;
            };
            let follows = code.get(next).is_some_and(|token| {
                // A comment can start or end code that stays as written.
                let between = &source[code[next - 1].end as usize..token.start as usize];
                token.kind == Kind::Word
                    && between.trim().is_empty()
                    && between.contains('\n')
                    && !follows_parameters(text(next))
            });
            if follows && is_nested_line(source, code[next], code[index]) {
                nested.insert(name);
            } else if follows || text(next) == ";" {
                others.insert(name);
            }
        }
        self.controls.extend(nested.difference(&others));
    }

    fn add_type(&mut self, name: &'a str) {
        if !is_reserved(name) {
            self.types.insert(name);
        }
    }

    /// Adds the name that a template declares. `code` starts at the `<` of its parameters.
    fn add_template(&mut self, code: &[Token], source: &'a str) {
        const LONGEST: usize = 200;
        let mut depth = 0;
        let mut name = None;
        for token in code.iter().take(LONGEST) {
            let text = token.text(source);
            match text {
                "<" | "(" if depth == 0 && name.is_some() => break,
                "<" | "(" => depth += 1,
                ">" | ")" => depth -= 1,
                ";" | "{" | "=" | ":" if depth == 0 => break,
                _ if depth == 0 && token.kind == Kind::Word && !is_reserved(text) => {
                    name = Some(text);
                }
                _ => {}
            }
        }
        self.templates.extend(name);
    }

    fn read_macro(&mut self, directive: &'a str) {
        let Some(definition) = macro_definition(directive) else {
            return;
        };
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let length = definition.find(|c| !is_word(c)).unwrap_or(definition.len());
        self.macros.insert(&definition[..length]);
        let body = definition[length..].trim_start_matches([' ', '\t', '\\', '\r', '\n']);
        if body.starts_with("_Pragma") || body.starts_with("__pragma") {
            self.pragmas.insert(&definition[..length]);
        }
        let Some((name, rest)) = definition.split_once('(') else {
            return;
        };
        let Some((_, body)) = rest.split_once(')') else {
            return;
        };
        if name.contains(char::is_whitespace) || !starts_control(body) {
            return;
        }
        let dialect = Dialect {
            cpp: true,
            in_directive: true,
        };
        let Some(tokens) = lex(body, dialect) else {
            return;
        };
        let mut depth = 0;
        // The body has to end with a header whose statement follows the macro.
        for (index, token) in tokens.iter().enumerate() {
            match token.text(body) {
                "(" => depth += 1,
                ")" => {
                    depth -= 1;
                    if depth == 0 && index + 1 == tokens.len() {
                        self.controls.insert(name);
                    }
                }
                "{" | "do" => return,
                _ => {}
            }
        }
    }

    /// Whether the file defines the name as a macro, or the name looks like one.
    pub fn is_macro(&self, name: &str) -> bool {
        self.macros.contains(name)
            || is_macro_name(name)
            || name.len() == 1 && name.starts_with(char::is_uppercase)
            || name.starts_with("__") && !is_asm(name) && !name.starts_with("__builtin_")
            || name
                .split('_')
                .any(|part| part.len() >= 3 && is_uppercase_name(part))
    }

    /// Whether a macro without arguments that is alone on its line is complete, as those are that
    /// switch warnings.
    pub fn is_pragma(&self, name: &str) -> bool {
        self.pragmas.contains(name)
            || is_macro_name(name) && (name.ends_with("_PUSH") || name.ends_with("_POP"))
    }

    pub fn is_type(&self, name: &str) -> bool {
        self.types.contains(name)
            || is_type_keyword(name)
            || name.ends_with("_t")
            || matches!(
                name,
                "string" | "vector" | "FILE" | "HANDLE" | "DWORD" | "va_list"
            )
    }

    /// Whether a `<` after the name starts template arguments whatever they are.
    pub fn is_template(&self, name: &str) -> bool {
        self.templates.contains(name)
            || ["_if", "_if_t", "_same_v", "_of_v", "conditional_t"]
                .iter()
                .any(|end| name.ends_with(end))
    }

    /// Whether a macro of this name is followed by the statement that it repeats or guards.
    pub fn is_control(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        self.controls.contains(name)
            || lower.contains("foreach")
            || lower.contains("for_each") && !lower.starts_with("std")
            || matches!(
                lower.as_str(),
                "each" | "trav" | "rep" | "rrep" | "per" | "forn" | "forr" | "fore" | "rep1"
            )
            || name == "FOR"
    }
}

fn starts_control(body: &str) -> bool {
    let body = body.trim_start_matches([' ', '\t', '\\', '\r', '\n']);
    ["for", "while", "if"].iter().any(|keyword| {
        body.strip_prefix(keyword)
            .is_some_and(|rest| rest.trim_start().starts_with('('))
    })
}

/// Words that name or qualify a type and nothing else.
pub fn is_type_keyword(word: &str) -> bool {
    is_builtin_type(word)
        || matches!(
            word,
            "const"
                | "volatile"
                | "restrict"
                | "__restrict"
                | "__restrict__"
                | "auto"
                | "struct"
                | "class"
                | "union"
                | "enum"
                | "typename"
        )
}

fn is_builtin_type(word: &str) -> bool {
    matches!(
        word,
        "void"
            | "bool"
            | "_Bool"
            | "char"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "wchar_t"
            | "short"
            | "int"
            | "long"
            | "float"
            | "double"
            | "signed"
            | "unsigned"
            | "__int64"
            | "__int128"
    )
}

/// Words that name the type in the parentheses after them.
pub fn takes_type(word: &str) -> bool {
    matches!(
        word,
        "decltype" | "typeof" | "typeof_unqual" | "__typeof" | "__typeof__" | "_Atomic"
    )
}

/// Words that start a declaration.
pub fn is_specifier(word: &str) -> bool {
    is_type_keyword(word)
        || matches!(
            word,
            "static"
                | "extern"
                | "register"
                | "inline"
                | "__inline"
                | "__inline__"
                | "constexpr"
                | "consteval"
                | "constinit"
                | "thread_local"
                | "_Thread_local"
                | "mutable"
                | "typedef"
                | "virtual"
                | "explicit"
                | "friend"
                | "using"
                | "public"
                | "private"
                | "protected"
        )
}

/// Words that a space separates from the operand after them.
pub fn takes_operand(word: &str, cpp: bool) -> bool {
    let is_cpp = matches!(
        word,
        "co_return" | "co_yield" | "co_await" | "throw" | "delete" | "new" | "not" | "compl"
    );
    cpp && is_cpp || matches!(word, "return" | "goto" | "case" | "else" | "sizeof")
}

/// The operator that a word of C++ stands for.
pub fn operator_word(word: &str) -> Option<&'static str> {
    Some(match word {
        "and" => "&&",
        "or" => "||",
        "bitand" => "&",
        "bitor" => "|",
        "xor" => "^",
        "not_eq" => "!=",
        "and_eq" | "or_eq" | "xor_eq" => "=",
        _ => return None,
    })
}

/// Words that start a statement, so that nothing before them can belong to it.
pub fn starts_statement(word: &str) -> bool {
    matches!(
        word,
        "if" | "for"
            | "while"
            | "do"
            | "switch"
            | "return"
            | "break"
            | "continue"
            | "goto"
            | "case"
            | "else"
            | "co_return"
    )
}

/// Words that can follow the parameters of a function.
pub fn follows_parameters(word: &str) -> bool {
    matches!(
        word,
        "const"
            | "volatile"
            | "noexcept"
            | "override"
            | "final"
            | "throw"
            | "try"
            | "requires"
            | "mutable"
            | "constexpr"
            | "asm"
            | "__asm__"
            | "__attribute__"
            | "and"
            | "or"
            | "xor"
            | "bitand"
            | "bitor"
            | "not_eq"
    )
}

/// Words that are names in C and not in C++.
pub fn is_only_reserved_in_cpp(word: &str) -> bool {
    takes_operand(word, true) && !takes_operand(word, false)
        || operator_word(word).is_some()
        || matches!(
            word,
            "namespace"
                | "template"
                | "operator"
                | "public"
                | "private"
                | "protected"
                | "class"
                | "typename"
                | "virtual"
                | "explicit"
                | "friend"
                | "using"
                | "mutable"
                | "final"
                | "override"
                | "requires"
                | "try"
                | "catch"
                | "concept"
                | "export"
        )
}

/// Words that are not names.
pub fn is_reserved(word: &str) -> bool {
    is_specifier(word)
        || takes_operand(word, true)
        || starts_statement(word)
        || follows_parameters(word)
        || matches!(
            word,
            "namespace"
                | "template"
                | "operator"
                | "public"
                | "private"
                | "protected"
                | "default"
                | "alignas"
                | "decltype"
                | "static_assert"
                | "catch"
                | "concept"
                | "export"
        )
}

/// What a `#define` directive defines.
fn macro_definition(directive: &str) -> Option<&str> {
    let is_space = |c: char| c.is_whitespace() || c == '\\';
    let content = directive.trim_start_matches(|c| c == '#' || is_space(c));
    let definition = content.strip_prefix("define")?;
    definition
        .starts_with(is_space)
        .then(|| definition.trim_start_matches(is_space))
}

/// Whether a name looks like that of a macro, which can start with that of a library as in
/// `Py_BEGIN_ALLOW_THREADS`.
pub fn is_macro_name(name: &str) -> bool {
    const SHORTEST: usize = 5;
    let rest = name.trim_start_matches('_').split_once('_');
    is_uppercase_name(name)
        || rest.is_some_and(|(_, rest)| rest.len() >= SHORTEST && is_uppercase_name(rest))
}

fn is_uppercase_name(name: &str) -> bool {
    name.len() > 1
        && name.chars().any(|c| c.is_ascii_uppercase())
        // A digit can come before the only lowercase letter, as in `SIZE_1x1`.
        && !name
            .chars()
            .zip(std::iter::once(' ').chain(name.chars()))
            .any(|(c, before)| c.is_lowercase() && !(c == 'x' && before.is_ascii_digit()))
}

/// Whether the line of `inner` is indented more than the one of `outer`.
fn is_nested_line(source: &str, inner: Token, outer: Token) -> bool {
    let indentation = |token: Token| {
        let start = source[..token.start as usize]
            .rfind('\n')
            .map_or(0, |end| end + 1);
        let line = &source[start..];
        &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
    };
    let (inner, outer) = (indentation(inner), indentation(outer));
    inner.len() > outer.len() && inner.starts_with(outer)
}

/// Whether a macro without arguments is a statement of its own, judging by its name.
pub fn is_standalone_macro(name: &str) -> bool {
    is_macro_name(name)
        && (name.contains("NAMESPACE")
            || name.starts_with("BEGIN_")
            || name.starts_with("END_")
            || name.ends_with("_BEGIN")
            || name.ends_with("_END")
            || name.contains("_BEGIN_")
            || name.contains("_END_")
            || matches!(name, "Q_OBJECT" | "Q_GADGET"))
}

pub fn is_asm(word: &str) -> bool {
    matches!(word, "asm" | "_asm" | "__asm" | "__asm__")
}
