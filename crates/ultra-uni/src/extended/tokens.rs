use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use super::Tokens;
use crate::clones::units::{Class, Hash, Kind, is_plain};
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
    Other,
    Read,
    Write,
    Update,
}

#[derive(Clone, Copy)]
struct Context<'a> {
    kind: &'a str,
    role: Role,
    bound: bool,
    has_receiver: bool,
}

const COMPOUND: &[&str] = &[
    "+=", "-=", "*=", "/=", "%=", "**=", "//=", "@=", "??=", "&&=", "||=", "&=", "|=", "^=", "&^=",
    "<<=", ">>=", ">>>=", ".=", "+%=", "-%=", "*%=", "and_eq", "or_eq", "xor_eq",
];

const PUNCTUATION: &[&str] = &[
    "*", "/", "%", "**", "//", "++", "--", "+%", "-%", "*%", "=", ":=", "&", "|", "^", "~", "!",
    "&^", "<<", ">>", ">>>", "==", "!=", "===", "!==", "<", ">", "<=", ">=", "<=>", "=~", "!~",
    "&&", "||", "??", ".", "..", "...", "..=", ".?", "?.", "?:", "!!", "&.", "::", ".*", "->*",
    "->", "=>", "<-",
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
    "!in",
    "is",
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

pub(super) fn collect(source: &str, root: Node) -> Tokens {
    let lines = LineIndex::new(source);
    let mut kinds = KindCache::new();
    let mut path: Vec<Context> = Vec::new();
    let mut terms = HashMap::new();
    let mut tokens = Tokens::default();
    let mut accessors = Accessors::default();
    walk_cursor(root, |cursor, depth| {
        path.truncate(depth);
        let node = cursor.node();
        let kind = node.kind();
        let category = kinds.get(node.kind_id(), || Kind::of(kind));
        if node.is_named() && category == Kind::Comment || node.byte_range().is_empty() {
            return false;
        }
        let role = path.last_mut().map_or(Role::Other, |parent| {
            parent.child_role(cursor.field_name(), kind)
        });
        if !atomic(node, category) {
            accessors.enter(node, source, tokens.items.len());
            path.push(Context::new(node, role));
            return true;
        }
        let text = &source[node.byte_range()];
        let class = classify(node, category, text);
        let parent = path.last().map_or("", |context| context.kind);
        let (symbol, term) = identity(
            kind,
            class,
            text,
            parent,
            &mut terms,
            tokens.items.last_mut(),
        );
        if class == Class::Name && accessors.binds(node.start_byte(), text) {
            tokens
                .implicit
                .entry(accessors.start)
                .or_default()
                .insert(symbol);
        }
        tokens.items.push(Token {
            start: lines.position(node.start_byte()),
            symbol,
            term,
            role: variable_role(kind, parent, class, role),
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

    fn binds(&self, at: usize, name: &str) -> bool {
        at < self.end
            && (self.takes_value && name == "value"
                || at < self.indexer_end && self.parameters.contains(name))
    }
}

fn variable_role(kind: &str, parent: &str, class: Class, role: Role) -> Role {
    match kind {
        "self" if matches!(parent, "self_parameter" | "parameter") => Role::Write,
        "self" if !parent.starts_with("scoped_") && !parent.contains("use_") => Role::Read,
        _ if class == Class::Name && is_variable(kind) => role,
        _ => Role::Other,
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

fn atomic(node: Node, category: Kind) -> bool {
    node.child_count() == 0
        || category == Kind::Text && is_plain(node)
        || is_builtin(node.kind())
        || node.kind() == "variable_name"
            && node.named_child_count() == 1
            && node.named_child(0).is_some_and(|n| n.kind() == "name")
}

fn classify(node: Node, category: Kind, text: &str) -> Class {
    if is_builtin(node.kind()) || node.kind() == "operator" || node.kind().ends_with("_operator") {
        Class::Fixed
    } else if is_variable(node.kind()) || node.kind().ends_with("_identifier") {
        Class::Name
    } else {
        category.class(node, text)
    }
}

fn is_builtin(kind: &str) -> bool {
    matches!(
        kind,
        "primitive_type"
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

fn is_variable(kind: &str) -> bool {
    matches!(
        kind,
        "identifier"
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
    fn new(node: Node<'a>, inherited: Role) -> Self {
        let kind = match node.kind() {
            "for_element" => "for_statement",
            kind => kind,
        };
        let role = match kind {
            "for_statement" if node.child_by_field_name("value").is_some() => Role::Write,
            "value_argument" if node.children(&mut node.walk()).any(|n| n.kind() == "=") => {
                Role::Other
            }
            "field_update" if node.child_by_field_name("expression").is_some() => Role::Other,
            "composite_literal"
                if node.child_by_field_name("type").is_some_and(|ty| {
                    !matches!(
                        ty.kind(),
                        "array_type" | "implicit_length_array_type" | "slice_type" | "map_type"
                    )
                }) =>
            {
                Role::Other
            }
            _ => inherited,
        };
        Self {
            kind,
            role,
            bound: false,
            has_receiver: false,
        }
    }

    fn child_role(&mut self, field: Option<&str>, kind: &str) -> Role {
        match (self.kind, field) {
            ("field_update", Some("field")) => self.role,
            (_, Some("type" | "return_type" | "property" | "attribute" | "field" | "member"))
            | ("type" | "user_type" | "type_annotation" | "label", _) => Role::Other,
            ("value_argument", None) if kind == "=" => {
                self.role = Role::Read;
                Role::Other
            }
            ("value_argument" | "field_name" | "for_statement", None)
            | ("composite_literal", Some("body"))
            | ("keyed_element", Some("key")) => self.role,
            ("literal_value", None) if kind == "keyed_element" => self.role,
            ("literal_element", None) if kind == "identifier" => self.role,
            ("navigation_expression" | "method_reference", None) if self.has_receiver => {
                Role::Other
            }
            ("call", Some("method")) if self.has_receiver => Role::Other,
            ("navigation_expression" | "method_reference", None) | ("call", Some("receiver")) => {
                self.has_receiver = true;
                Role::Read
            }
            _ => self.binding_role(field, kind),
        }
    }

    // code-gauge-allow functionNcss -- Specific binding fields must precede pattern propagation and the parameter and name fallbacks.
    fn binding_role(&mut self, field: Option<&str>, kind: &str) -> Role {
        match (self.kind, field) {
            ("foreach_statement", None) if kind == "as" => {
                self.bound = true;
                Role::Other
            }
            ("foreach_statement", None) if self.bound => Role::Write,
            (
                "aliased_import" | "as_pattern" | "except_clause" | "type_switch_statement",
                Some("alias"),
            ) => Role::Write,
            ("with_item", Some("target")) => Role::Write,
            ("catch_clause", Some("exception" | "stack_trace")) => Role::Write,
            ("exception_variable" | "payload", None) => Role::Write,
            (
                "augmented_assignment"
                | "augmented_assignment_expression"
                | "compound_assignment_expr"
                | "update_expression",
                Some("left" | "argument"),
            ) => Role::Update,
            (
                "assignment"
                | "assignment_expression"
                | "assignment_statement"
                | "short_var_declaration"
                | "range_clause"
                | "for_in_clause"
                | "for_in_statement"
                | "foreach_statement"
                | "for_statement"
                | "object_assignment_pattern"
                | "assignment_pattern",
                Some("left"),
            ) => Role::Write,
            (
                "variable_declarator"
                | "resource"
                | "tuple_pattern"
                | "named_expression"
                | "initialized_variable_definition"
                | "var_spec"
                | "const_spec"
                | "bind"
                | "enhanced_for_statement"
                | "for_statement"
                | "instanceof_expression"
                | "static_variable_declaration"
                | "variable_pattern"
                | "catch_clause"
                | "catch_declaration"
                | "declaration_expression"
                | "from_clause"
                | "declaration_pattern",
                Some("name"),
            ) => Role::Write,
            ("init_declarator" | "declaration" | "for_range_loop", Some("declarator")) => {
                Role::Write
            }
            (
                "let_declaration" | "let_condition" | "match_arm" | "for_expression" | "for"
                | "bind",
                Some("pattern"),
            ) => Role::Write,
            ("arrow_function" | "catch_clause", Some("parameter")) => Role::Write,
            ("lambda_expression", Some("parameters")) => Role::Write,
            ("qualified_identifier", Some("name"))
                if matches!(kind, "pointer_declarator" | "qualified_identifier") =>
            {
                self.role
            }
            ("variable_declaration" | "catch_block", None) if is_variable(kind) && !self.bound => {
                self.bound = true;
                Role::Write
            }
            ("pair_pattern", Some("value")) => self.role,
            ("parens" | "strict" | "irrefutable", Some("pattern"))
            | ("tuple" | "list", Some("element"))
            | ("apply", Some("function" | "argument")) => self.role,
            ("field_pattern", Some("name" | "pattern")) => self.role,
            (
                "pair"
                | "by_ref"
                | "list_literal"
                | "list_splat_pattern"
                | "dictionary_splat_pattern"
                | "expression_list"
                | "left_assignment_list"
                | "pattern_list"
                | "tuple"
                | "list"
                | "parenthesized_expression"
                | "pointer_declarator"
                | "reference_declarator"
                | "function_declarator"
                | "parenthesized_declarator"
                | "array_declarator"
                | "structured_binding_declarator"
                | "rest_pattern"
                | "rest_parameter"
                | "array_pattern"
                | "object_pattern"
                | "record_pattern"
                | "list_pattern"
                | "tuple_pattern"
                | "tuple_struct_pattern"
                | "struct_pattern"
                | "slice_pattern"
                | "match_pattern"
                | "or_pattern"
                | "captured_pattern"
                | "reference_pattern"
                | "mut_pattern"
                | "ref_pattern",
                None | Some("declarator"),
            ) => self.role,
            (parent, None | Some("name" | "pattern" | "declarator")) if is_parameter(parent) => {
                Role::Write
            }
            (_, Some("name")) => Role::Other,
            _ => Role::Read,
        }
    }
}

fn is_parameter(kind: &str) -> bool {
    matches!(kind, "parameter" | "parameter_declaration" | "patterns")
        || kind.ends_with("_parameter")
        || kind.ends_with("_parameter_declaration")
        || kind.ends_with("_parameters")
        || kind == "parameters"
}
