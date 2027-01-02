use tree_sitter::{Language, Node};

use crate::syntax::{SyntaxTree, css, graphql, json, markdown, yaml};

/// Identifiers follow Exercode's judge language IDs, plus `graphql`, `less`, `markdown`, `scss`, `tsx`, `vue`, `yaml`, and the JSON family.
pub const LANGUAGE_IDS: &[&str] = &[
    "c",
    "cpp",
    "csharp",
    "css",
    "dart",
    "dunlin",
    "go",
    "graphql",
    "haskell",
    "html",
    "java",
    "javascript",
    "json",
    "json5",
    "jsonc",
    "jsp",
    "kotlin",
    "less",
    "markdown",
    "php",
    "python",
    "ruby",
    "rust",
    "scss",
    "text",
    "tsx",
    "typescript",
    "vue",
    "yaml",
    "zig",
];

/// Node kinds that drive the metrics; each list names kinds of the language's grammar.
pub struct Profile {
    pub functions: &'static [&'static str],
    /// Function kinds that only declare a signature when they lack a body (a `body` field, a
    /// `function_body` or `block` child, or C#'s expression body), such as abstract methods,
    /// auto-properties, and Kotlin constructors that only delegate.
    pub optional_body_functions: &'static [&'static str],
    /// Blocks that run on their own when a class, an object, or a container is initialized.
    pub initializers: &'static [&'static str],
    pub top_level: TopLevel,
    /// Conditionals, loops, and handlers: they add a path and nest the code inside them.
    pub branches: &'static [&'static str],
    /// Branches that continue a chain (e.g., `elif`) or guard another branch (e.g., a `case` guard),
    /// and therefore do not nest.
    pub chained_branches: &'static [&'static str],
    /// Kinds that add a path only when they have an `alternative` field, such as Rust's let-else;
    /// their `else` scores the cognitive point.
    pub alternative_branches: &'static [&'static str],
    /// Multi-way branches, whose paths are counted by their `cases` instead.
    pub switches: &'static [&'static str],
    pub cases: &'static [&'static str],
    /// Whether a case without statements runs those of the next one.
    pub stacks_labels: bool,
    /// Case kinds whose label is a pattern, where `_` (or Haskell's `otherwise` guard) matches
    /// anything; elsewhere a `_` label is an ordinary name.
    pub pattern_cases: &'static [&'static str],
    /// Operators that evaluate their right operand only for some values of the left one.
    pub logical_operators: &'static [&'static str],
    /// Logical operators that share a named token kind with other operators.
    pub named_operators: &'static [(&'static str, &'static str)],
    /// Declarations, statements, and clauses, except `else`.
    pub statements: &'static [&'static str],
    /// Kinds whose children are statements, for grammars without a kind for each statement.
    pub statement_lists: &'static [&'static str],
    /// Kinds whose `consequence`, `alternative`, or `body` can be a single statement of no
    /// statement kind.
    pub bare_bodies: &'static [&'static str],
    /// Children of `statement_lists` that are not statements.
    pub uncounted: &'static [&'static str],
    /// Functions that load the module which their argument names.
    pub loaders: &'static [&'static str],
    /// Interchangeable string quote rules for clone normalization.
    pub string_quotes: Option<StringQuotes>,
    /// Whether a semicolon after a block's final expression discards its value.
    pub tail_semicolon_discards_value: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StringQuotes {
    /// `'...'`, `"..."`, and untagged single-line `` `...` `` (`\'`, `\"`, `` \` ``).
    JavaScript,
    /// `'...'` and `"..."` where both unescape `\'` and `\"`.
    Standard,
    /// `'...'` only escapes `\'` and `\\`; `"..."` unescapes `\'` and `\"`.
    Ruby,
    /// `'...'` only escapes `\'` and `\\`; `"..."` unescapes `\"` and `\$` (not `\'`).
    Php,
}

#[derive(Clone, Copy)]
pub struct Category {
    pub statement: bool,
    pub branch: bool,
    pub chained: bool,
    pub switch: bool,
    pub case: bool,
    pub function: bool,
}

impl Profile {
    pub fn classify(&self, kind: &str) -> Category {
        Category {
            statement: self.statements.contains(&kind),
            branch: self.branches.contains(&kind),
            chained: self.chained_branches.contains(&kind),
            switch: self.switches.contains(&kind),
            case: self.cases.contains(&kind),
            function: self.functions.contains(&kind),
        }
    }
}

/// Whether a file has code that runs outside every declaration.
pub enum TopLevel {
    /// In every file: even a declaration takes effect when the code runs.
    Runs,
    Never,
    /// In a file with one of these kinds at the top.
    With(&'static [&'static str]),
    /// In a file with anything but these declarations at the top.
    WithoutOnly(&'static [&'static str]),
}

impl TopLevel {
    /// Whether `node`, a child of `root`, is code that runs.
    pub fn runs(&self, node: Node, root: Node) -> bool {
        match self {
            Self::Runs | Self::Never => false,
            Self::With(kinds) => kinds.contains(&node.kind()),
            // A syntax error can break a declaration into parts that look like statements.
            Self::WithoutOnly(kinds) => !kinds.contains(&node.kind()) && !root.has_error(),
        }
    }
}

/// What the profiles below leave out.
const BASE: Profile = Profile {
    functions: &[],
    optional_body_functions: &[],
    initializers: &[],
    top_level: TopLevel::Never,
    branches: &[],
    chained_branches: &[],
    alternative_branches: &[],
    switches: &[],
    cases: &[],
    stacks_labels: false,
    pattern_cases: &[],
    logical_operators: &["&&", "||"],
    named_operators: &[],
    statements: &[],
    statement_lists: &[],
    bare_bodies: &[],
    uncounted: &[],
    loaders: &[],
    string_quotes: None,
    tail_semicolon_discards_value: false,
};

pub type SyntaxParser = for<'s> fn(&'s str) -> SyntaxTree<'s>;

pub struct LanguageSpec {
    pub grammar: Option<Language>,
    /// A parser that builds our syntax tree without Tree-sitter.
    pub parser: Option<SyntaxParser>,
    /// `None` for languages without functions or control flow, such as markup and style sheets.
    pub profile: Option<&'static Profile>,
}

// code-gauge-allow functionNcss -- one arm per language.
pub fn resolve(id: &str) -> Option<LanguageSpec> {
    let (grammar, profile): (Option<Language>, Option<&'static Profile>) = match id {
        "c" => (Some(tree_sitter_c::LANGUAGE.into()), Some(&C)),
        "cpp" => (Some(tree_sitter_cpp::LANGUAGE.into()), Some(&CPP)),
        "csharp" => (Some(tree_sitter_c_sharp::LANGUAGE.into()), Some(&CSHARP)),
        "dart" => (Some(tree_sitter_dart::LANGUAGE.into()), Some(&DART)),
        "dunlin" => (Some(tree_sitter_dunlin::LANGUAGE.into()), Some(&DUNLIN)),
        "go" => (Some(tree_sitter_go::LANGUAGE.into()), Some(&GO)),
        "haskell" => (Some(tree_sitter_haskell::LANGUAGE.into()), Some(&HASKELL)),
        "html" | "vue" => (Some(tree_sitter_html::LANGUAGE.into()), None),
        "java" => (Some(tree_sitter_java::LANGUAGE.into()), Some(&JAVA)),
        "javascript" => (
            Some(tree_sitter_javascript::LANGUAGE.into()),
            Some(&JAVASCRIPT),
        ),
        // JSP scriptlets share ERB's `<% %>` delimiters, so the embedded-template grammar splits
        // them from the surrounding markup.
        "jsp" => (Some(tree_sitter_embedded_template::LANGUAGE.into()), None),
        "kotlin" => (Some(tree_sitter_kotlin::LANGUAGE.into()), Some(&KOTLIN)),
        "php" => (Some(tree_sitter_php::LANGUAGE_PHP.into()), Some(&PHP)),
        "python" => (Some(tree_sitter_python::LANGUAGE.into()), Some(&PYTHON)),
        "ruby" => (Some(tree_sitter_ruby::LANGUAGE.into()), Some(&RUBY)),
        "rust" => (Some(tree_sitter_rust::LANGUAGE.into()), Some(&RUST)),
        "css" | "graphql" | "json" | "json5" | "jsonc" | "less" | "markdown" | "scss" | "text"
        | "yaml" => (None, None),
        "tsx" => (
            Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
            Some(&JAVASCRIPT),
        ),
        "typescript" => (
            Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
            Some(&JAVASCRIPT),
        ),
        "zig" => (Some(tree_sitter_zig::LANGUAGE.into()), Some(&ZIG)),
        _ => return None,
    };
    Some(LanguageSpec {
        grammar,
        parser: syntax_parser(id),
        profile,
    })
}

fn syntax_parser(id: &str) -> Option<SyntaxParser> {
    match id {
        "css" => Some(css::parse_css),
        "graphql" => Some(graphql::parse),
        "json" => Some(json::parse_json),
        "json5" => Some(json::parse_json5),
        "jsonc" => Some(json::parse_jsonc),
        "less" => Some(css::parse_less),
        "markdown" => Some(markdown::parse),
        "scss" => Some(css::parse_scss),
        "yaml" => Some(yaml::parse),
        _ => None,
    }
}

const C: Profile = Profile {
    functions: &["function_definition"],
    branches: &[
        "if_statement",
        "for_statement",
        "while_statement",
        "do_statement",
        "conditional_expression",
        "seh_except_clause",
    ],
    switches: &["switch_statement"],
    cases: &["case_statement"],
    stacks_labels: true,
    statements: &[
        "preproc_include",
        "preproc_def",
        "preproc_function_def",
        "declaration",
        "type_definition",
        "field_declaration",
        "function_definition",
        "struct_specifier",
        "enum_specifier",
        "union_specifier",
        "expression_statement",
        "macro_block_statement",
        "if_statement",
        "switch_statement",
        "case_statement",
        "for_statement",
        "while_statement",
        "do_statement",
        "return_statement",
        "break_statement",
        "continue_statement",
        "goto_statement",
        "labeled_statement",
        "seh_except_clause",
        "seh_finally_clause",
        "seh_leave_statement",
    ],
    ..BASE
};

const CPP: Profile = Profile {
    functions: &["function_definition", "lambda_expression"],
    optional_body_functions: &["function_definition"],
    branches: &[
        "if_statement",
        "for_statement",
        "for_range_loop",
        "while_statement",
        "do_statement",
        "conditional_expression",
        "catch_clause",
        "seh_except_clause",
    ],
    switches: &["switch_statement"],
    cases: &["case_statement"],
    logical_operators: &["&&", "||", "and", "or"],
    stacks_labels: true,
    statements: &[
        "preproc_include",
        "preproc_def",
        "preproc_function_def",
        "declaration",
        "type_definition",
        "field_declaration",
        "function_definition",
        "struct_specifier",
        "enum_specifier",
        "union_specifier",
        "expression_statement",
        "if_statement",
        "switch_statement",
        "case_statement",
        "for_statement",
        "while_statement",
        "do_statement",
        "return_statement",
        "break_statement",
        "continue_statement",
        "goto_statement",
        "labeled_statement",
        "seh_except_clause",
        "seh_finally_clause",
        "seh_leave_statement",
        "class_specifier",
        "module_declaration",
        "import_declaration",
        "namespace_definition",
        "using_declaration",
        "alias_declaration",
        "template_instantiation",
        "namespace_alias_definition",
        "concept_definition",
        "static_assert_declaration",
        "for_range_loop",
        "catch_clause",
        "throw_statement",
        "co_return_statement",
    ],
    ..BASE
};

const CSHARP: Profile = Profile {
    functions: &[
        "method_declaration",
        "constructor_declaration",
        "local_function_statement",
        "lambda_expression",
        "anonymous_method_expression",
        "operator_declaration",
        "conversion_operator_declaration",
        "accessor_declaration",
        "destructor_declaration",
        "property_declaration",
        "indexer_declaration",
    ],
    optional_body_functions: &[
        "method_declaration",
        "constructor_declaration",
        "local_function_statement",
        "operator_declaration",
        "conversion_operator_declaration",
        "accessor_declaration",
        "property_declaration",
        "indexer_declaration",
    ],
    branches: &[
        "if_statement",
        "for_statement",
        "foreach_statement",
        "while_statement",
        "do_statement",
        "conditional_expression",
        "catch_clause",
    ],
    chained_branches: &["when_clause", "catch_filter_clause"],
    switches: &["switch_statement", "switch_expression"],
    cases: &["switch_section", "switch_expression_arm"],
    pattern_cases: &["switch_section", "switch_expression_arm"],
    logical_operators: &["&&", "||", "??"],
    named_operators: &[("assignment_operator", "??=")],
    stacks_labels: true,
    top_level: TopLevel::With(&["global_statement"]),
    statements: &[
        "preproc_define",
        "extern_alias_directive",
        "using_directive",
        "namespace_declaration",
        "file_scoped_namespace_declaration",
        "class_declaration",
        "struct_declaration",
        "interface_declaration",
        "enum_declaration",
        "record_declaration",
        "union_declaration",
        "extension_declaration",
        "delegate_declaration",
        "field_declaration",
        "event_field_declaration",
        "event_declaration",
        "property_declaration",
        "indexer_declaration",
        "method_declaration",
        "constructor_declaration",
        "destructor_declaration",
        "operator_declaration",
        "conversion_operator_declaration",
        "accessor_declaration",
        "arrow_expression_clause",
        "local_function_statement",
        "local_declaration_statement",
        "expression_statement",
        "if_statement",
        "while_statement",
        "do_statement",
        "for_statement",
        "foreach_statement",
        "switch_statement",
        "switch_expression",
        "switch_section",
        "switch_expression_arm",
        "break_statement",
        "continue_statement",
        "return_statement",
        "throw_statement",
        "yield_statement",
        "goto_statement",
        "labeled_statement",
        "lock_statement",
        "using_statement",
        "fixed_statement",
        "checked_statement",
        "unsafe_statement",
        "catch_clause",
        "finally_clause",
    ],
    ..BASE
};

const DART: Profile = Profile {
    functions: &[
        "function_declaration",
        "method_declaration",
        "local_function_declaration",
        "function_expression",
    ],
    optional_body_functions: &["function_declaration"],
    branches: &[
        "if_statement",
        "if_element",
        "for_statement",
        "for_element",
        "while_statement",
        "do_statement",
        "conditional_expression",
    ],
    switches: &["switch_statement", "switch_expression"],
    cases: &[
        "switch_statement_case",
        "switch_statement_default",
        "switch_expression_case",
    ],
    pattern_cases: &["switch_statement_case", "switch_expression_case"],
    logical_operators: &[],
    named_operators: &[
        ("and_operator", "&&"),
        ("or_operator", "||"),
        ("if_null_operator", "??"),
        ("compound_assignment_operator", "??="),
    ],
    stacks_labels: true,
    statements: &[
        "library_import",
        "library_export",
        "library_name",
        "part_directive",
        "part_of_directive",
        "class_declaration",
        "mixin_declaration",
        "mixin_application_class",
        "extension_declaration",
        "extension_type_declaration",
        "enum_declaration",
        "type_alias",
        "declaration",
        "function_declaration",
        "method_declaration",
        "top_level_variable_declaration",
        "local_function_declaration",
        "local_variable_declaration",
        "expression_statement",
        "if_statement",
        "for_statement",
        "while_statement",
        "do_statement",
        "switch_statement",
        "switch_expression",
        "switch_statement_case",
        "switch_statement_default",
        "switch_expression_case",
        "finally_clause",
        "return_statement",
        "break_statement",
        "continue_statement",
        "rethrow_statement",
        "assert_statement",
        "yield_statement",
        "yield_each_statement",
        "labeled_statement",
    ],
    string_quotes: Some(StringQuotes::Standard),
    ..BASE
};

const DUNLIN: Profile = Profile {
    functions: &[
        "function_declaration",
        "view_declaration",
        "action_declaration",
        "invariant_declaration",
        "terminal_declaration",
    ],
    branches: &["if_expression"],
    switches: &["match_expression"],
    cases: &["match_arm"],
    pattern_cases: &["match_arm"],
    statement_lists: &["block"],
    statements: &[
        "struct_declaration",
        "enum_declaration",
        "machine_declaration",
        "state_field",
        "function_declaration",
        "view_declaration",
        "action_declaration",
        "invariant_declaration",
        "terminal_declaration",
        "requires_clause",
        "ensures_clause",
        "let_binding",
        "next_block",
        "match_arm",
    ],
    ..BASE
};

const GO: Profile = Profile {
    functions: &["function_declaration", "method_declaration", "func_literal"],
    optional_body_functions: &["function_declaration", "method_declaration"],
    branches: &["if_statement", "for_statement"],
    switches: &[
        "expression_switch_statement",
        "type_switch_statement",
        "select_statement",
    ],
    cases: &[
        "expression_case",
        "type_case",
        "communication_case",
        "default_case",
    ],
    statements: &[
        "package_clause",
        "import_spec",
        "type_spec",
        "type_alias",
        "const_spec",
        "var_spec",
        "function_declaration",
        "method_declaration",
        "short_var_declaration",
        "expression_statement",
        "send_statement",
        "inc_statement",
        "dec_statement",
        "assignment_statement",
        "if_statement",
        "for_statement",
        "expression_switch_statement",
        "type_switch_statement",
        "select_statement",
        "expression_case",
        "type_case",
        "communication_case",
        "default_case",
        "return_statement",
        "break_statement",
        "continue_statement",
        "goto_statement",
        "fallthrough_statement",
        "defer_statement",
        "go_statement",
        "labeled_statement",
    ],
    ..BASE
};

const HASKELL: Profile = Profile {
    functions: &["function", "bind", "lambda", "lambda_case", "lambda_cases"],
    branches: &["conditional"],
    switches: &["case", "multi_way_if", "lambda_case", "lambda_cases"],
    cases: &["alternative", "guards"],
    pattern_cases: &["alternative", "guards"],
    logical_operators: &[],
    named_operators: &[("operator", "&&"), ("operator", "||")],
    statements: &[
        "signature",
        "kind_signature",
        "fixity",
        "role_annotation",
        "default_types",
        "top_splice",
        "pattern_synonym",
        "header",
        "import",
        "data_type",
        "newtype",
        "type_synonym",
        "class",
        "instance",
        "deriving_instance",
        "type_family",
        "data_family",
        "type_instance",
        "data_instance",
        "foreign_import",
        "foreign_export",
        "field",
        "function",
        "bind",
        "exp",
        "alternative",
        "guards",
    ],
    ..BASE
};

const JAVA: Profile = Profile {
    functions: &[
        "method_declaration",
        "constructor_declaration",
        "compact_constructor_declaration",
        "lambda_expression",
    ],
    optional_body_functions: &["method_declaration"],
    branches: &[
        "if_statement",
        "for_statement",
        "enhanced_for_statement",
        "while_statement",
        "do_statement",
        "ternary_expression",
        "catch_clause",
    ],
    chained_branches: &["guard"],
    switches: &["switch_expression"],
    cases: &["switch_block_statement_group", "switch_rule"],
    stacks_labels: true,
    initializers: &["static_initializer", "block"],
    statements: &[
        "package_declaration",
        "import_declaration",
        "module_declaration",
        "module_directive",
        "class_declaration",
        "interface_declaration",
        "enum_declaration",
        "annotation_type_declaration",
        "record_declaration",
        "field_declaration",
        "method_declaration",
        "constructor_declaration",
        "compact_constructor_declaration",
        "static_initializer",
        "explicit_constructor_invocation",
        "local_variable_declaration",
        "expression_statement",
        "if_statement",
        "while_statement",
        "do_statement",
        "for_statement",
        "enhanced_for_statement",
        "switch_expression",
        "switch_label",
        "break_statement",
        "continue_statement",
        "return_statement",
        "throw_statement",
        "assert_statement",
        "synchronized_statement",
        "labeled_statement",
        "yield_statement",
        "resource",
        "catch_clause",
        "finally_clause",
    ],
    ..BASE
};

/// Shared by JavaScript, TypeScript, and TSX, whose grammars use the same node kinds.
const JAVASCRIPT: Profile = Profile {
    functions: &[
        "function_declaration",
        "function_expression",
        "generator_function",
        "generator_function_declaration",
        "arrow_function",
        "method_definition",
    ],
    branches: &[
        "if_statement",
        "for_statement",
        "for_in_statement",
        "while_statement",
        "do_statement",
        "ternary_expression",
        "catch_clause",
    ],
    switches: &["switch_statement"],
    cases: &["switch_case", "switch_default"],
    logical_operators: &["&&", "||", "??", "&&=", "||=", "??="],
    stacks_labels: true,
    top_level: TopLevel::Runs,
    initializers: &["class_static_block"],
    statements: &[
        "import_alias",
        "import_statement",
        "export_statement",
        "lexical_declaration",
        "variable_declaration",
        "using_declaration",
        "function_declaration",
        "function_signature",
        "generator_function_declaration",
        "class_declaration",
        "abstract_class_declaration",
        "ambient_declaration",
        "module",
        "internal_module",
        "method_definition",
        "class_static_block",
        "field_definition",
        "type_alias_declaration",
        "interface_declaration",
        "enum_declaration",
        "expression_statement",
        "if_statement",
        "switch_statement",
        "switch_case",
        "switch_default",
        "for_statement",
        "for_in_statement",
        "while_statement",
        "do_statement",
        "catch_clause",
        "finally_clause",
        "labeled_statement",
        "return_statement",
        "break_statement",
        "continue_statement",
        "throw_statement",
        "debugger_statement",
        "with_statement",
    ],
    loaders: &["import", "require"],
    string_quotes: Some(StringQuotes::JavaScript),
    ..BASE
};

const KOTLIN: Profile = Profile {
    functions: &[
        "function_declaration",
        "anonymous_function",
        "lambda_literal",
        "secondary_constructor",
        "getter",
        "setter",
    ],
    optional_body_functions: &[
        "function_declaration",
        "getter",
        "setter",
        "secondary_constructor",
    ],
    branches: &[
        "if_expression",
        "for_statement",
        "while_statement",
        "do_while_statement",
        "catch_block",
    ],
    switches: &["when_expression"],
    cases: &["when_entry"],
    logical_operators: &["&&", "||", "?:"],
    initializers: &["anonymous_initializer"],
    top_level: TopLevel::WithoutOnly(&[
        "package_header",
        "import",
        "class_declaration",
        "object_declaration",
        "function_declaration",
        "property_declaration",
        "type_alias",
        "shebang",
        "file_annotation",
    ]),
    statement_lists: &[
        "source_file",
        "block",
        "class_body",
        "enum_class_body",
        "function_body",
        "lambda_literal",
    ],
    bare_bodies: &[
        "if_expression",
        "for_statement",
        "while_statement",
        "do_while_statement",
        "when_entry",
    ],
    uncounted: &[
        "annotation",
        "file_annotation",
        "shebang",
        "enum_entry",
        "lambda_parameters",
        "try_expression",
    ],
    statements: &[
        "when_entry",
        "catch_block",
        "finally_block",
        "getter",
        "setter",
    ],
    ..BASE
};

const PHP: Profile = Profile {
    functions: &[
        "function_definition",
        "method_declaration",
        "anonymous_function",
        "arrow_function",
        "property_hook",
    ],
    optional_body_functions: &["method_declaration", "property_hook"],
    branches: &[
        "if_statement",
        "for_statement",
        "foreach_statement",
        "while_statement",
        "do_statement",
        "conditional_expression",
        "catch_clause",
    ],
    chained_branches: &["else_if_clause"],
    switches: &["switch_statement", "match_expression"],
    cases: &[
        "case_statement",
        "default_statement",
        "match_conditional_expression",
        "match_default_expression",
    ],
    logical_operators: &["&&", "||", "and", "or", "??"],
    named_operators: &[("assignment_operator", "??=")],
    stacks_labels: true,
    string_quotes: Some(StringQuotes::Php),
    top_level: TopLevel::WithoutOnly(&[
        "php_tag",
        "text_interpolation",
        "comment",
        "declare_statement",
        "namespace_definition",
        "namespace_use_declaration",
        "const_declaration",
        "function_definition",
        "class_declaration",
        "interface_declaration",
        "trait_declaration",
        "enum_declaration",
    ]),
    statements: &[
        "namespace_definition",
        "namespace_use_declaration",
        "const_declaration",
        "property_declaration",
        "method_declaration",
        "function_definition",
        "class_declaration",
        "interface_declaration",
        "trait_declaration",
        "enum_declaration",
        "use_declaration",
        "property_hook",
        "declare_statement",
        "global_declaration",
        "function_static_declaration",
        "expression_statement",
        "echo_statement",
        "unset_statement",
        "void_cast_statement",
        "if_statement",
        "else_if_clause",
        "switch_statement",
        "case_statement",
        "default_statement",
        "match_expression",
        "match_conditional_expression",
        "match_default_expression",
        "for_statement",
        "foreach_statement",
        "while_statement",
        "do_statement",
        "catch_clause",
        "finally_clause",
        "return_statement",
        "break_statement",
        "continue_statement",
        "goto_statement",
        "named_label_statement",
    ],
    ..BASE
};

const PYTHON: Profile = Profile {
    functions: &["function_definition", "lambda"],
    branches: &[
        "if_statement",
        "for_statement",
        "while_statement",
        "conditional_expression",
        "except_clause",
    ],
    chained_branches: &["elif_clause"],
    switches: &["match_statement"],
    cases: &["case_clause"],
    pattern_cases: &["case_clause"],
    logical_operators: &["and", "or"],
    top_level: TopLevel::Runs,
    statements: &[
        "import_statement",
        "import_from_statement",
        "assert_statement",
        "expression_statement",
        "return_statement",
        "delete_statement",
        "raise_statement",
        "pass_statement",
        "break_statement",
        "continue_statement",
        "global_statement",
        "nonlocal_statement",
        "if_statement",
        "elif_clause",
        "for_statement",
        "while_statement",
        "except_clause",
        "finally_clause",
        "with_statement",
        "match_statement",
        "case_clause",
        "function_definition",
        "class_definition",
        "type_alias_statement",
    ],
    string_quotes: Some(StringQuotes::Standard),
    ..BASE
};

const RUBY: Profile = Profile {
    functions: &["method", "singleton_method", "lambda", "block", "do_block"],
    branches: &[
        "if",
        "unless",
        "while",
        "until",
        "for",
        "conditional",
        "rescue",
        "if_modifier",
        "unless_modifier",
        "while_modifier",
        "until_modifier",
        "rescue_modifier",
    ],
    chained_branches: &["elsif", "if_guard", "unless_guard"],
    switches: &["case", "case_match"],
    cases: &["when", "in_clause"],
    pattern_cases: &["in_clause"],
    logical_operators: &["&&", "||", "and", "or", "&&=", "||="],
    top_level: TopLevel::Runs,
    statement_lists: &[
        "program",
        "body_statement",
        "then",
        "else",
        "do",
        "block_body",
        "begin",
        "ensure",
    ],
    bare_bodies: &[
        "if_modifier",
        "unless_modifier",
        "while_modifier",
        "until_modifier",
    ],
    uncounted: &[
        "uninterpreted",
        "heredoc_body",
        "parenthesized_statements",
        "empty_statement",
    ],
    statements: &["elsif", "when", "in_clause", "ensure"],
    loaders: &["autoload", "require", "require_relative"],
    string_quotes: Some(StringQuotes::Ruby),
    ..BASE
};

const RUST: Profile = Profile {
    functions: &["function_item", "closure_expression"],
    branches: &[
        "if_expression",
        "for_expression",
        "while_expression",
        "loop_expression",
    ],
    alternative_branches: &["let_declaration"],
    switches: &["match_expression"],
    cases: &["match_arm"],
    pattern_cases: &["match_arm"],
    statement_lists: &["block"],
    tail_semicolon_discards_value: true,
    uncounted: &[
        "attribute_item",
        "inner_attribute_item",
        "empty_statement",
        "attributed_declaration",
        "label",
    ],
    statements: &[
        "use_declaration",
        "extern_crate_declaration",
        "foreign_mod_item",
        "mod_item",
        "const_item",
        "static_item",
        "struct_item",
        "enum_item",
        "union_item",
        "trait_item",
        "impl_item",
        "function_item",
        "function_signature_item",
        "type_item",
        "associated_type",
        "macro_definition",
        "decl_macro",
        "trait_alias",
        "field_declaration",
        "let_declaration",
        "expression_statement",
        "match_arm",
    ],
    ..BASE
};

const ZIG: Profile = Profile {
    functions: &["function_declaration", "test_declaration"],
    optional_body_functions: &["function_declaration"],
    branches: &[
        "if_statement",
        "if_expression",
        "for_statement",
        "for_expression",
        "while_statement",
        "while_expression",
        "catch_expression",
    ],
    switches: &["switch_expression"],
    cases: &["switch_case"],
    pattern_cases: &["switch_case"],
    logical_operators: &["and", "or", "orelse"],
    initializers: &["comptime_declaration"],
    bare_bodies: &[
        "if_statement",
        "for_statement",
        "while_statement",
        "else_clause",
    ],
    uncounted: &["block"],
    statements: &[
        "variable_declaration",
        "function_declaration",
        "test_declaration",
        "comptime_declaration",
        "comptime_statement",
        "nosuspend_statement",
        "suspend_statement",
        "defer_statement",
        "errdefer_statement",
        "expression_statement",
        "if_statement",
        "for_statement",
        "while_statement",
        "switch_expression",
        "switch_case",
    ],
    ..BASE
};

#[cfg(test)]
mod tests {
    use super::*;

    // A misspelled kind never matches any node, which silently lowers the metrics.
    #[test]
    fn profiles_name_existing_node_kinds() {
        for id in LANGUAGE_IDS {
            let spec = resolve(id).unwrap();
            let (Some(grammar), Some(profile)) = (spec.grammar, spec.profile) else {
                continue;
            };
            let named_kinds = [
                profile.functions,
                profile.optional_body_functions,
                profile.branches,
                profile.chained_branches,
                profile.alternative_branches,
                profile.switches,
                profile.cases,
                profile.pattern_cases,
                profile.initializers,
                profile.statements,
                profile.statement_lists,
                profile.bare_bodies,
                profile.uncounted,
            ];
            let top_level = match profile.top_level {
                TopLevel::With(kinds) | TopLevel::WithoutOnly(kinds) => kinds,
                TopLevel::Runs | TopLevel::Never => &[],
            };
            for kind in named_kinds.concat().iter().chain(top_level) {
                // JavaScript shares the profile of TypeScript, whose grammar adds kinds.
                let exists = is_node_kind(&grammar, kind, true)
                    || id == &"javascript"
                        && is_node_kind(&tree_sitter_typescript::LANGUAGE_TSX.into(), kind, true);
                assert!(exists, "{id}: {kind}");
            }
            for kind in profile.logical_operators {
                assert!(is_node_kind(&grammar, kind, false), "{id}: {kind}");
            }
            for (kind, _) in profile.named_operators {
                assert!(is_node_kind(&grammar, kind, true), "{id}: {kind}");
            }
        }
    }

    /// Supertypes resolve to an id too, yet never appear as a node, so only visible kinds count.
    fn is_node_kind(grammar: &Language, kind: &str, named: bool) -> bool {
        let id = grammar.id_for_node_kind(kind, named);
        id != 0 && grammar.node_kind_is_visible(id)
    }
}
