use std::collections::HashSet;
use std::ops::Range;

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

pub struct Token {
    pub range: Range<usize>,
    pub owner: Option<usize>,
    symbol: Symbol,
}

enum Symbol {
    Operand,
    Operator,
    ImplicitCall,
    NullAwareAccess,
}

#[derive(Default)]
struct Vocabulary<'a> {
    words: HashSet<(bool, &'a str)>,
    distinct_operators: usize,
    operators: usize,
    operands: usize,
}

pub fn measure(
    source: &str,
    tokens: Vec<Token>,
    functions: &mut [Function],
    roots: &[usize],
) -> Halstead {
    let mut file = Vocabulary::default();
    let mut scopes: Vec<_> = functions.iter().map(|_| Vocabulary::default()).collect();
    for token in tokens {
        let scope = match token.owner {
            Some(owner) => &mut scopes[roots[owner]],
            None => &mut file,
        };
        match token.symbol {
            Symbol::Operand => scope.add(false, &source[token.range]),
            Symbol::Operator => scope.add(true, &source[token.range]),
            Symbol::ImplicitCall => scope.add(true, "("),
            Symbol::NullAwareAccess => scope.add(true, "?."),
        }
    }
    for (index, function) in functions.iter_mut().enumerate().rev() {
        if roots[index] != index {
            continue;
        }
        let scope = std::mem::take(&mut scopes[index]);
        function.details.as_mut().unwrap().halstead = scope.metrics();
        match function.parent {
            Some(parent) => scopes[roots[parent]].include(scope),
            None => file.include(scope),
        }
    }
    file.metrics()
}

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

#[derive(Default)]
pub(super) struct Tokenizer {
    covered_until: usize,
}

#[derive(Clone, Copy)]
pub(super) enum Role {
    Ignore,
    Skip,
    Operand,
    LeafOperand,
    Literal,
    String,
    Operator,
    Call,
    NullAwareAccess,
}

impl Tokenizer {
    pub fn read(&mut self, role: Role, current: &Step, path: &[Step]) -> Option<Token> {
        let node = current.node;
        if matches!(role, Role::Ignore)
            || node.start_byte() < self.covered_until
            || node.start_byte() == node.end_byte()
        {
            return None;
        }
        let symbol = match role {
            Role::Skip => {
                self.covered_until = node.end_byte();
                return None;
            }
            Role::Operand => Symbol::Operand,
            Role::LeafOperand if node.child_count() == 0 => Symbol::Operand,
            Role::Literal if node.named_child_count() == 0 => Symbol::Operand,
            Role::String if plain_string(node) => Symbol::Operand,
            Role::NullAwareAccess => Symbol::NullAwareAccess,
            Role::Call if implicit_call(current, path) => Symbol::ImplicitCall,
            Role::Operator
                if node.child_count() == 0
                    && is_operation(current.kind, path.last().map_or("", |step| step.kind)) =>
            {
                Symbol::Operator
            }
            _ => return None,
        };
        if matches!(symbol, Symbol::Operand | Symbol::Operator) {
            self.covered_until = node.end_byte();
        }
        Some(Token {
            range: node.byte_range(),
            owner: current.inner.function,
            symbol,
        })
    }
}

impl Role {
    pub fn of(kind: &str) -> Self {
        match kind {
            "call" | "apply" | "annotated_lambda" => Self::Call,
            // Dart's external scanner hides the ?. token from the tree.
            "null_aware_member_expression" => Self::NullAwareAccess,
            "haddock" | "preproc_include" | "preproc_def" | "preproc_function_def" => Self::Skip,
            _ if kind.contains("comment") => Self::Skip,
            "string"
            | "heredoc"
            | "string_literal"
            | "template_string"
            | "encapsed_string"
            | "regex"
            | "multiline_string_literal"
            | "interpolated_string_expression" => Self::String,
            "identifier"
            | "identifier_dollar_escaped"
            | "implicit_variable"
            | "variable"
            | "name"
            | "type_variable"
            | "constructor"
            | "constant"
            | "instance_variable"
            | "class_variable"
            | "global_variable"
            | "simple_symbol"
            | "self"
            | "this"
            | "super"
            | "base"
            | "primitive_type"
            | "predefined_type"
            | "boolean_type"
            | "void_type"
            | "integral_type"
            | "floating_point_type"
            | "integer"
            | "float"
            | "number"
            | "true"
            | "false"
            | "null"
            | "undefined"
            | "nil"
            | "none"
            | "character"
            | "char_literal"
            | "character_literal"
            | "boolean_literal"
            | "integer_literal"
            | "float_literal"
            | "raw_string_literal"
            | "nowdoc"
            | "interpreted_string_literal"
            | "shorthand_property_identifier_pattern"
            | "string_fragment"
            | "string_content"
            | "escape_sequence" => Self::Operand,
            "boolean" | "char" => Self::Literal,
            "implicit_parameter" => Self::LeafOperand,
            _ if kind.ends_with("_identifier") || kind.ends_with("_literal") => Self::LeafOperand,
            _ if kind.ends_with("_operator") || OPERATORS.contains(&kind) => Self::Operator,
            _ => Self::Ignore,
        }
    }
}

pub(super) fn in_pattern(cursor: &tree_sitter::TreeCursor, kind: &str, path: &[Step]) -> bool {
    match cursor.field_name() {
        Some("expression") => false,
        Some("pattern" | "patterns" | "synonym") => true,
        _ => {
            matches!(kind, "patterns" | "quoted_pattern") || path.last().is_some_and(|p| p.pattern)
        }
    }
}

fn implicit_call(current: &Step, path: &[Step]) -> bool {
    let node = current.node;
    match current.kind {
        "apply" => !current.pattern && applies_value(node),
        "annotated_lambda" => sole_argument(path),
        _ => {
            node.child_by_field_name("method").is_some()
                && node
                    .child_by_field_name("arguments")
                    .and_then(|args| args.child(0))
                    .is_none_or(|first| first.kind() != "(")
        }
    }
}

fn sole_argument(path: &[Step]) -> bool {
    path.last().is_some_and(|parent| {
        parent.kind == "call_expression"
            && parent
                .previous
                .is_some_and(|previous| previous.kind() != "value_arguments")
    })
}

fn applies_value(node: Node) -> bool {
    node.child_by_field_name("function").is_some()
        && node
            .child_by_field_name("argument")
            .is_some_and(|arg| !matches!(arg.kind(), "type_application" | "explicit_type"))
}

fn plain_string(node: Node) -> bool {
    let node = if node.kind() == "heredoc" {
        let Some(body) = node.child_by_field_name("value") else {
            return true;
        };
        body
    } else {
        node
    };
    node.named_children(&mut node.walk()).all(|child| {
        matches!(
            child.kind(),
            "string_start"
                | "string_end"
                | "string_literal_content"
                | "string_fragment"
                | "multiline_string_fragment"
                | "string_content"
                | "escape_sequence"
                | "interpolation_start"
                | "interpolation_quote"
                | "regex_flags"
                | "regex_pattern"
        )
    })
}

fn is_operation(kind: &str, parent: &str) -> bool {
    match kind {
        "for" => !matches!(
            parent,
            "for_lifetimes" | "impl_item" | "higher_ranked_trait_bound"
        ),
        "(" => matches!(parent, "arguments" | "argument_list" | "value_arguments"),
        "[" => matches!(
            parent,
            "subscript"
                | "subscript_expression"
                | "subscript_argument_list"
                | "index_expression"
                | "null_aware_index_expression"
                | "slice_expression"
                | "array_access"
                | "element_reference"
                | "bracketed_argument_list"
        ),
        "?" => matches!(
            parent,
            "conditional"
                | "ternary_expression"
                | "conditional_expression"
                | "conditional_type"
                | "try_expression"
                | "conditional_access_expression"
        ),
        "@" => parent == "binary_operator",
        "|" | "||" => !matches!(
            parent,
            "closure_parameters" | "block_parameters" | "payload"
        ),
        "->" => !matches!(
            parent,
            "function_item"
                | "function_signature_item"
                | "function_type"
                | "closure_expression"
                | "function_definition"
                | "trailing_return_type"
        ),
        "<" | ">" => !matches!(
            parent,
            "type_arguments"
                | "type_parameters"
                | "type_argument_list"
                | "type_parameter_list"
                | "bracketed_type"
                | "for_lifetimes"
                | "template_argument_list"
                | "template_parameter_list"
                | "jsx_opening_element"
                | "jsx_closing_element"
                | "jsx_self_closing_element"
        ),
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
    "//",
    "~/",
    "+%",
    "-%",
    "*%",
    "+|",
    "-|",
    "*|",
    "<<|",
    "=",
    "+=",
    ".=",
    "-=",
    "*=",
    "/=",
    "%=",
    "**=",
    "//=",
    "~/=",
    "+%=",
    "-%=",
    "*%=",
    "+|=",
    "-|=",
    "*|=",
    "<<|=",
    "==",
    "!=",
    "<>",
    "===",
    "!==",
    "<",
    "<=",
    ">",
    ">=",
    "<=>",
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
    "?.",
    "?:",
    "!!",
    "@",
    "@=",
    ":=",
    "<-",
    "=>",
    "->",
    "?->",
    "=~",
    "!~",
    "..",
    "...",
    "..=",
    "&^",
    "&^=",
    "&.",
    ".",
    "::",
    "->*",
    ".*",
    ".?",
    "operator",
    "optional_chain",
    "and",
    "or",
    "not",
    "xor",
    "in",
    "is",
    "!in",
    "!is",
    "instanceof",
    "typeof",
    "sizeof",
    "alignof",
    "new",
    "delete",
    "as",
    "as?",
    "if",
    "else",
    "elif",
    "elseif",
    "elsif",
    "unless",
    "for",
    "foreach",
    "while",
    "loop",
    "until",
    "do",
    "try",
    "catch",
    "except",
    "rescue",
    "ensure",
    "finally",
    "switch",
    "select",
    "defer",
    "errdefer",
    "fallthrough",
    "case",
    "match",
    "when",
    "return",
    "throw",
    "rethrow",
    "raise",
    "yield",
    "await",
    "co_await",
    "co_yield",
    "co_return",
    "break",
    "continue",
    "next",
    "redo",
    "retry",
    "goto",
    "orelse",
];
