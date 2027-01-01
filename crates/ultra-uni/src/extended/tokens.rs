use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use super::Tokens;
use super::positions::{self, Positions, Rule};
use crate::clones::units::{Class, Hash, Kind, is_identifier, is_zig_layout};
use crate::lint::{LineIndex, Position};
use crate::tree::{KindCache, walk_cursor};

pub(super) struct Token {
    pub start: Position,
    pub symbol: i32,
    pub term: Option<Term>,
    pub role: Role,
}

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
pub(super) enum Term {
    Operator(u32),
    Operand(u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    JsxTag,
    ClosingTag,
    RustPattern,
    Other,
    Read,
    Write,
    Update,
}

#[derive(Clone, Copy)]
struct Context<'a> {
    kind: &'a str,
    role: Role,
    literal_type: Option<Node<'a>>,
    bound: bool,
    has_receiver: bool,
}

pub(super) const COMPOUND: &[&str] = &[
    "+=", "-=", "*=", "/=", "%=", "**=", "//=", "@=", "??=", "&&=", "||=", "&=", "|=", "^=", "&^=",
    "<<=", ">>=", ">>>=", ".=", "+%=", "-%=", "*%=", "~/=", "+|=", "-|=", "*|=", "<<|=", "and_eq",
    "or_eq", "xor_eq",
];

pub(super) const PUNCTUATION: &[&str] = &[
    "*", "/", "%", "**", "//", "++", "--", "+%", "-%", "*%", "=", ":=", "&", "|", "^", "~", "!",
    "&^", "<<", ">>", ">>>", "==", "!=", "===", "!==", "<", ">", "<=", ">=", "<=>", "=~", "!~",
    "&&", "||", "??", ".", "..", "...", "..=", ".?", "?.", "?:", "!!", "&.", "::", ".*", "->*",
    "->", "=>", "<-", "~/", "?..", "?->", "<>", "|>", "..<", "+|", "-|", "*|", "<<|",
];

const KEYWORDS: &[&str] = &[
    "and",
    "or",
    "not",
    "xor",
    "compl",
    "bitand",
    "bitor",
    "not_eq",
    "in",
    "not in",
    "!in",
    "is",
    "is not",
    "!is",
    "as",
    "as?",
    "instanceof",
    "orelse",
    "sizeof",
    "alignof",
    "typeof",
    "new",
    "delete",
    "return",
    "throw",
    "raise",
    "yield",
    "break",
    "continue",
    "await",
    "co_await",
    "co_yield",
    "co_return",
    "return@",
    "break@",
    "continue@",
    "defined?",
];

#[derive(Default)]
struct Accessors<'a> {
    parameters: HashSet<&'a str>,
    indexer_end: usize,
    start: usize,
    end: usize,
    takes_value: bool,
}

pub(super) fn collect<'a>(
    language: &str,
    source: &'a str,
    root: Node,
    terms: &mut HashMap<&'a str, u32>,
) -> Tokens {
    let rules = positions::for_language(language);
    let mut position = Position::in_source_order(source);
    let mut kinds = KindCache::new();
    let mut path: Vec<Context> = Vec::new();
    let mut tokens = Tokens {
        scoped_reads: (language == "haskell")
            .then(|| super::haskell::reads(root, source, &LineIndex::new(source))),
        ..Tokens::default()
    };
    let mut accessors = Accessors::default();
    walk_cursor(root, |cursor, depth| {
        path.truncate(depth);
        let node = cursor.node();
        let kind = node.kind();
        let category = kinds.get(node.kind_id(), || Kind::of(kind));
        if node.is_named() && category == Kind::Comment || node.byte_range().is_empty() {
            return false;
        }
        let field = cursor.field_name();
        let role = path.last_mut().map_or(Role::Other, |parent| {
            parent.child_role(rules, field.unwrap_or_default(), kind)
        });
        let Some(text) = token_text(node, category, source) else {
            accessors.enter(node, source, tokens.items.len());
            path.push(Context::new(node, role, path.last(), field));
            return true;
        };
        let parent = path.last().map_or("", |context| context.kind);
        let kind = token_kind(node, text, parent, field);
        let class = classify(node, category, kind, text);
        let (symbol, term) = identity(kind, class, text, parent, terms, tokens.items.last_mut());
        if class == Class::Name {
            accessors.record_binding(node.start_byte(), text, symbol, &mut tokens);
        }
        tokens.items.push(Token {
            start: position(node.start_byte()),
            symbol,
            term,
            role: variable_role(kind, class, role, text),
        });
        false
    });
    tokens
}

impl<'a> Accessors<'a> {
    fn enter(&mut self, node: Node, source: &'a str, start: usize) {
        match node.kind() {
            "indexer_declaration" => {
                self.parameters.clear();
                self.indexer_end = node.end_byte();
                if let Some(list) = node.child_by_field_name("parameters") {
                    for parameter in list.named_children(&mut list.walk()) {
                        if let Some(name) = parameter.child_by_field_name("name") {
                            self.parameters.insert(&source[name.byte_range()]);
                        }
                    }
                }
            }
            "accessor_declaration" => {
                self.start = start;
                self.end = node.end_byte();
                self.takes_value = node.child_by_field_name("name").is_some_and(|name| {
                    matches!(
                        &source[name.byte_range()],
                        "set" | "init" | "add" | "remove"
                    )
                });
            }
            _ => {}
        }
    }

    fn record_binding(&self, at: usize, name: &str, symbol: i32, tokens: &mut Tokens) {
        if at < self.end
            && (self.takes_value && name == "value"
                || at < self.indexer_end && self.parameters.contains(name))
        {
            tokens
                .implicit
                .entry(self.start)
                .or_default()
                .insert(symbol);
        }
    }
}

fn variable_role(kind: &str, class: Class, role: Role, text: &str) -> Role {
    if kind != "self" && !(class == Class::Name && is_variable(kind)) {
        return Role::Other;
    }
    match role {
        Role::JsxTag if text.starts_with(char::is_uppercase) => Role::Read,
        Role::JsxTag | Role::ClosingTag => Role::Other,
        Role::RustPattern if kind == "identifier" && text.starts_with(char::is_uppercase) => {
            Role::Other
        }
        Role::RustPattern => Role::Write,
        _ => role,
    }
}

fn identity<'a>(
    kind: &str,
    class: Class,
    text: &'a str,
    parent: &str,
    terms: &mut HashMap<&'a str, u32>,
    previous: Option<&mut Token>,
) -> (i32, Option<Term>) {
    let mut intern = || {
        let ordinal = terms.len() as u32;
        *terms.entry(text).or_insert(ordinal)
    };
    match class {
        Class::Name => {
            let id = intern();
            (!(id as i32), Some(Term::Operand(id)))
        }
        Class::Literal => (symbol(kind, true), Some(Term::Operand(intern()))),
        Class::Fixed => {
            let compound = COMPOUND.contains(&text);
            if compound && let Some(previous) = previous.filter(|p| p.role != Role::Other) {
                previous.role = Role::Update;
            }
            let term = if compound || is_operator(kind, text, parent) {
                Some(Term::Operator(intern()))
            } else if is_builtin(kind) || matches!(text, "self" | "this" | "super" | "base") {
                Some(Term::Operand(intern()))
            } else {
                None
            };
            (symbol(text, false), term)
        }
    }
}

fn is_operator(kind: &str, text: &str, parent: &str) -> bool {
    match text {
        "void" => parent == "unary_expression",
        "satisfies" => parent == "satisfies_expression",
        "@" => parent == "binary_operator",
        "default" => parent == "default_expression",
        "+" | "-" => !matches!(
            parent,
            "adding_type_annotation" | "omitting_type_annotation"
        ),
        "?" => {
            parent.starts_with("conditional")
                || matches!(parent, "try_expression" | "ternary_expression")
        }
        _ => kind == "operator" || PUNCTUATION.contains(&text) || KEYWORDS.contains(&text),
    }
}

fn token_text<'a>(node: Node, category: Kind, source: &'a str) -> Option<&'a str> {
    match node.kind() {
        "not in" => return Some("not in"),
        "is not" => return Some("is not"),
        "preproc_inactive" => return None,
        _ => {}
    }
    (category.is_token(node)
        || is_builtin(node.kind())
        || node.kind() == "variable_name"
            && node.named_child_count() == 1
            && node.named_child(0).is_some_and(|n| n.kind() == "name"))
    .then(|| &source[node.byte_range()])
}

fn token_kind<'a>(node: Node<'a>, text: &str, parent: &str, field: Option<&str>) -> &'a str {
    match (node.kind(), text, parent, field) {
        ("identifier", "nameof", "invocation_expression", Some("function")) => "operator",
        ("hash_key_symbol", _, "keyword_pattern" | "pair", Some("key"))
            if node
                .parent()
                .is_some_and(|p| p.child_by_field_name("value").is_none()) =>
        {
            "identifier"
        }
        (kind, ..) => kind,
    }
}

fn classify(node: Node, category: Kind, kind: &str, text: &str) -> Class {
    if is_builtin(kind)
        || kind == "operator"
        || kind.ends_with("_operator")
        || is_zig_layout(node, text)
    {
        Class::Fixed
    } else if is_variable(kind) || is_identifier(kind) {
        Class::Name
    } else {
        category.class(node, text)
    }
}

fn is_builtin(kind: &str) -> bool {
    matches!(
        kind,
        "primitive_type"
            | "sized_type_specifier"
            | "auto"
            | "predefined_type"
            | "integral_type"
            | "floating_point_type"
            | "boolean_type"
            | "void_type"
    )
}

fn symbol(token: &str, literal: bool) -> i32 {
    let hash = Hash::of(token);
    (((hash ^ (hash >> 32)) as i32 & 0x3fff_ffff) << 1) | i32::from(literal)
}

pub(super) fn is_variable(kind: &str) -> bool {
    matches!(
        kind,
        "identifier"
            | "identifier_dollar_escaped"
            | "variable"
            | "variable_name"
            | "implicit_parameter"
            | "instance_variable"
            | "class_variable"
            | "global_variable"
            | "shorthand_field_identifier"
            | "shorthand_property_identifier"
            | "shorthand_property_identifier_pattern"
    )
}

impl<'a> Context<'a> {
    fn new(node: Node<'a>, inherited: Role, parent: Option<&Self>, field: Option<&str>) -> Self {
        let kind = positions::parent(node.kind());
        let literal_type = match kind {
            "composite_literal" => node.child_by_field_name("type"),
            "literal_value" | "keyed_element" => parent.and_then(|p| p.literal_type),
            "literal_element" => parent.and_then(|p| p.element_type(field)),
            _ => None,
        };
        let role = match kind {
            "for_statement" if node.child_by_field_name("value").is_some() => Role::Write,
            "value_argument" if node.children(&mut node.walk()).any(|n| n.kind() == "=") => {
                Role::Other
            }
            "dotted_name"
                if node.named_child_count() > 1
                    && parent.is_none_or(|p| p.kind != "import_statement") =>
            {
                Role::Other
            }
            "literal_value"
                if literal_type.is_none_or(|ty| {
                    !matches!(
                        ty.kind(),
                        "array_type" | "implicit_length_array_type" | "slice_type" | "map_type"
                    )
                }) =>
            {
                Role::Other
            }
            "literal_value" => Role::Read,
            _ => inherited,
        };
        Self {
            kind,
            role,
            literal_type,
            bound: false,
            has_receiver: false,
        }
    }

    fn element_type(&self, field: Option<&str>) -> Option<Node<'a>> {
        let container = self.literal_type?;
        let ty = match container.kind() {
            "map_type" => container.child_by_field_name(field.unwrap_or("value"))?,
            "slice_type" | "array_type" | "implicit_length_array_type" if field != Some("key") => {
                container.child_by_field_name("element")?
            }
            _ => return None,
        };
        if ty.kind() == "pointer_type" {
            crate::tree::first_code_child(ty)
        } else {
            Some(ty)
        }
    }

    fn child_role(&mut self, rules: &Positions, field: &str, kind: &str) -> Role {
        if self.role == Role::ClosingTag {
            return Role::ClosingTag;
        }
        match rules.get(&(self.kind, field)) {
            Some(Rule::ClosingTag) => Role::ClosingTag,
            Some(Rule::JsxTag) => Role::JsxTag,
            Some(Rule::RustPattern) => Role::RustPattern,
            Some(Rule::Write) => Role::Write,
            Some(Rule::Read) => Role::Read,
            Some(Rule::Other) => Role::Other,
            Some(Rule::Update) => Role::Update,
            Some(Rule::Inherit) => self.role,
            Some(Rule::Context) => self.contextual_role(kind),
            None if is_variable(kind) || kind == "self" || self.kind == "ERROR" => Role::Other,
            None => Role::Read,
        }
    }

    fn contextual_role(&mut self, kind: &str) -> Role {
        match self.kind {
            "dotted_name" => std::mem::replace(&mut self.role, Role::Other),
            "value_argument" => {
                if kind == "=" {
                    self.role = Role::Read;
                }
                self.role
            }
            "literal_value" if kind == "keyed_element" => self.role,
            "literal_element" if kind == "identifier" => self.role,
            "navigation_expression" | "method_reference" if self.has_receiver => Role::Other,
            "navigation_expression" | "method_reference" => {
                self.has_receiver = true;
                Role::Read
            }
            "qualified_identifier" if is_variable(kind) => Role::Other,
            "qualified_identifier" => self.role,
            _ => self.assignment_role(kind),
        }
    }

    fn assignment_role(&mut self, kind: &str) -> Role {
        match self.kind {
            "foreach_statement" if kind == "as" => {
                self.bound = true;
                Role::Other
            }
            "foreach_statement" if self.bound => Role::Write,
            "variable_declaration" if kind == "const" || kind == "var" => {
                self.bound = false;
                Role::Other
            }
            "query_expression" | "join_into_clause" if is_variable(kind) => Role::Write,
            "variable_declaration" | "catch_block" | "join_clause" | "let_clause"
                if is_variable(kind) && !self.bound =>
            {
                self.bound = true;
                Role::Write
            }
            "pattern_assignment" | "pattern_variable_declaration" if kind.ends_with("_pattern") => {
                Role::Write
            }
            _ => Role::Read,
        }
    }
}
