use std::collections::HashSet;

use serde::Serialize;
use tree_sitter::Node;

use super::{Function, Step};

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Halstead {
    pub distinct_operators: usize,
    pub distinct_operands: usize,
    pub total_operators: usize,
    pub total_operands: usize,
    pub vocabulary: usize,
    pub length: usize,
    pub volume: f64,
    pub difficulty: f64,
    pub effort: f64,
}

#[derive(Default)]
struct Vocabulary<'a> {
    words: HashSet<(bool, &'a str)>,
    distinct_operators: usize,
    operators: usize,
    operands: usize,
}

#[derive(Default)]
pub(super) struct Collector<'a> {
    file: Vocabulary<'a>,
    functions: Vec<Vocabulary<'a>>,
    covered_until: usize,
}

#[derive(Clone, Copy)]
pub(super) enum Role {
    Ignore,
    Operand,
    Operator,
    Template,
}

impl<'a> Collector<'a> {
    pub fn observe(&mut self, source: &'a str, role: Role, current: &Step, path: &[Step]) {
        let node = current.node;
        if matches!(role, Role::Ignore) || node.start_byte() < self.covered_until {
            return;
        }
        let operator = match role {
            Role::Operand => false,
            Role::Template => {
                if path.last().is_some_and(|parent| {
                    parent.kind == "call_expression"
                        && parent.node.child_by_field_name("arguments") == Some(node)
                }) {
                    self.scope(current.inner.function).add(true, "(");
                }
                if !plain_template(node) {
                    return;
                }
                false
            }
            Role::Operator if is_operation(current.kind, path.last().map_or("", |p| p.kind)) => {
                true
            }
            _ => return,
        };
        let range = node.byte_range();
        if !range.is_empty() {
            self.covered_until = range.end;
            self.scope(current.inner.function)
                .add(operator, &source[range]);
        }
    }

    pub fn finish(mut self, functions: &mut [Function]) -> Halstead {
        self.functions
            .resize_with(functions.len(), Vocabulary::default);
        for function in functions.iter_mut().rev() {
            let scope = self.functions.pop().unwrap();
            function.details.as_mut().unwrap().halstead = Some(scope.metrics());
            self.scope(function.parent).include(scope);
        }
        self.file.metrics()
    }

    fn scope(&mut self, id: Option<usize>) -> &mut Vocabulary<'a> {
        let Some(id) = id else { return &mut self.file };
        if id >= self.functions.len() {
            self.functions.resize_with(id + 1, Vocabulary::default);
        }
        &mut self.functions[id]
    }
}

impl Role {
    pub fn of(kind: &str) -> Self {
        match kind {
            "identifier"
            | "type_identifier"
            | "property_identifier"
            | "private_property_identifier"
            | "shorthand_property_identifier"
            | "shorthand_property_identifier_pattern"
            | "statement_identifier"
            | "this"
            | "super"
            | "predefined_type"
            | "number"
            | "true"
            | "false"
            | "null"
            | "undefined"
            | "string"
            | "regex"
            | "string_fragment"
            | "escape_sequence" => Self::Operand,
            "template_string" => Self::Template,
            _ if OPERATORS.contains(&kind) => Self::Operator,
            _ => Self::Ignore,
        }
    }
}

fn plain_template(node: Node) -> bool {
    node.named_children(&mut node.walk())
        .all(|child| child.kind() != "template_substitution")
}

fn is_operation(kind: &str, parent: &str) -> bool {
    match kind {
        "(" => parent == "arguments",
        "[" => parent == "subscript_expression",
        "?" => matches!(parent, "ternary_expression" | "conditional_type"),
        "<" | ">" | "*" => parent == "binary_expression",
        "!" => matches!(parent, "unary_expression" | "non_null_expression"),
        "void" => parent == "unary_expression",
        "satisfies" => parent == "satisfies_expression",
        "default" => parent == "switch_default",
        "=>" => parent == "arrow_function",
        _ => true,
    }
}

const OPERATORS: &[&str] = &[
    "(",
    "[",
    "+",
    "-",
    "*",
    "/",
    "%",
    "**",
    "=",
    "+=",
    "-=",
    "*=",
    "/=",
    "%=",
    "**=",
    "==",
    "!=",
    "===",
    "!==",
    "<",
    "<=",
    ">",
    ">=",
    "!",
    "~",
    "&",
    "|",
    "^",
    "++",
    "--",
    "<<",
    ">>",
    ">>>",
    "<<=",
    ">>=",
    ">>>=",
    "&=",
    "|=",
    "^=",
    "&&",
    "||",
    "&&=",
    "||=",
    "??",
    "??=",
    "?",
    "optional_chain",
    "?.",
    "=>",
    "...",
    ".",
    "in",
    "of",
    "instanceof",
    "typeof",
    "void",
    "satisfies",
    "new",
    "delete",
    "as",
    "if",
    "else",
    "for",
    "while",
    "do",
    "try",
    "catch",
    "finally",
    "switch",
    "case",
    "default",
    "return",
    "throw",
    "yield",
    "await",
    "break",
    "continue",
];

impl<'a> Vocabulary<'a> {
    fn add(&mut self, operator: bool, word: &'a str) {
        self.operators += usize::from(operator);
        self.operands += usize::from(!operator);
        self.register(operator, word);
    }

    fn include(&mut self, mut other: Self) {
        // Moving the larger vocabulary at every level would be quadratic on nested functions.
        if self.words.len() < other.words.len() {
            std::mem::swap(self, &mut other);
        }
        self.operators += other.operators;
        self.operands += other.operands;
        for (operator, word) in other.words {
            self.register(operator, word);
        }
    }

    fn register(&mut self, operator: bool, word: &'a str) {
        if self.words.insert((operator, word)) && operator {
            self.distinct_operators += 1;
        }
    }

    fn metrics(&self) -> Halstead {
        let vocabulary = self.words.len();
        let length = self.operators + self.operands;
        let distinct_operands = vocabulary - self.distinct_operators;
        let volume = length as f64 * (vocabulary.max(1) as f64).log2();
        let difficulty = self.distinct_operators as f64 / 2.0 * self.operands as f64
            / distinct_operands.max(1) as f64;
        Halstead {
            distinct_operators: self.distinct_operators,
            distinct_operands,
            total_operators: self.operators,
            total_operands: self.operands,
            vocabulary,
            length,
            volume,
            difficulty,
            effort: volume * difficulty,
        }
    }
}
