//! A flat copy of the syntax tree of a JavaScript, TypeScript, or TSX file. Nodes are stored in
//! preorder, so a subtree is an index range and a reverse scan visits children before parents, which
//! allows walks without recursion; the WASM stack is small.

use std::collections::HashSet;
use std::ops::Range;

use tree_sitter::{Node as TsNode, TreeCursor};

use crate::paged::Paged;
use crate::rules;
use crate::tree::KindCache;

pub type Id = usize;

macro_rules! names {
    ($(#[$meta:meta])* $name:ident { $($variant:ident $text:literal,)* } else $other:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum $name { $($variant,)* $other }

        impl $name {
            fn from_name(name: &str) -> Self {
                match name { $($text => Self::$variant,)* _ => Self::$other }
            }
        }
    };
}

names! {
    K {
        Program "program",
        ExportStatement "export_statement",
        ExportSpecifier "export_specifier",
        NamespaceExport "namespace_export",
        ImportStatement "import_statement",
        ImportType "import_type",
        ImportClause "import_clause",
        ImportSpecifier "import_specifier",
        NamespaceImport "namespace_import",
        ImportRequire "import_require_clause",
        ImportAlias "import_alias",
        ExpressionStatement "expression_statement",
        VarDecl "variable_declaration",
        LexicalDecl "lexical_declaration",
        UsingDecl "using_declaration",
        Declarator "variable_declarator",
        Block "statement_block",
        If "if_statement",
        Else "else_clause",
        Switch "switch_statement",
        SwitchBody "switch_body",
        Case "switch_case",
        Default "switch_default",
        For "for_statement",
        ForIn "for_in_statement",
        ForClause "for_clause",
        ForInClause "for_in_clause",
        While "while_statement",
        Do "do_statement",
        Try "try_statement",
        Catch "catch_clause",
        Finally "finally_clause",
        With "with_statement",
        Break "break_statement",
        Continue "continue_statement",
        Debugger "debugger_statement",
        Return "return_statement",
        Throw "throw_statement",
        Empty "empty_statement",
        Labeled "labeled_statement",
        Paren "parenthesized_expression",
        Sequence "sequence_expression",
        Assign "assignment_expression",
        AugAssign "augmented_assignment_expression",
        Await "await_expression",
        Unary "unary_expression",
        Binary "binary_expression",
        Ternary "ternary_expression",
        Update "update_expression",
        Yield "yield_expression",
        Member "member_expression",
        Subscript "subscript_expression",
        Call "call_expression",
        New "new_expression",
        Args "arguments",
        Object "object",
        Pair "pair",
        Spread "spread_element",
        Array "array",
        ObjectPattern "object_pattern",
        ArrayPattern "array_pattern",
        PairPattern "pair_pattern",
        AssignPattern "assignment_pattern",
        ObjectAssignPattern "object_assignment_pattern",
        Rest "rest_pattern",
        Ident "identifier",
        Undefined "undefined",
        ShorthandProp "shorthand_property_identifier",
        ShorthandPattern "shorthand_property_identifier_pattern",
        PropId "property_identifier",
        PrivateId "private_property_identifier",
        Computed "computed_property_name",
        This "this",
        Super "super",
        Number "number",
        Str "string",
        StrFragment "string_fragment",
        Escape "escape_sequence",
        Template "template_string",
        TemplateSub "template_substitution",
        TemplateLiteralType "template_literal_type",
        Regex "regex",
        True "true",
        False "false",
        Null "null",
        MetaProperty "meta_property",
        Function "function_expression",
        Generator "generator_function",
        FunctionDecl "function_declaration",
        GeneratorDecl "generator_function_declaration",
        FunctionSig "function_signature",
        Arrow "arrow_function",
        Params "formal_parameters",
        RequiredParam "required_parameter",
        OptionalParam "optional_parameter",
        Method "method_definition",
        MethodSig "method_signature",
        AbstractMethodSig "abstract_method_signature",
        Class "class",
        ClassDecl "class_declaration",
        AbstractClassDecl "abstract_class_declaration",
        ClassHeritage "class_heritage",
        ExtendsClause "extends_clause",
        ExtendsType "extends_type_clause",
        ImplementsClause "implements_clause",
        ClassBody "class_body",
        Field "field_definition",
        StaticBlock "class_static_block",
        Decorator "decorator",
        JsxElement "jsx_element",
        JsxOpening "jsx_opening_element",
        JsxClosing "jsx_closing_element",
        JsxSelfClosing "jsx_self_closing_element",
        JsxAttribute "jsx_attribute",
        JsxText "jsx_text",
        JsxExpression "jsx_expression",
        JsxNamespaceName "jsx_namespace_name",
        AsExpr "as_expression",
        Satisfies "satisfies_expression",
        TypeAssertion "type_assertion",
        NonNull "non_null_expression",
        Instantiation "instantiation_expression",
        Ambient "ambient_declaration",
        Module "module",
        Namespace "internal_module",
        TypeAlias "type_alias_declaration",
        Interface "interface_declaration",
        Enum "enum_declaration",
        EnumBody "enum_body",
        EnumAssign "enum_assignment",
        TypeId "type_identifier",
        NestedTypeId "nested_type_identifier",
        NestedId "nested_identifier",
        TypeAnnotation "type_annotation",
        TypePredicate "type_predicate",
        PredicateAnnotation "type_predicate_annotation",
        Asserts "asserts",
        AssertsAnnotation "asserts_annotation",
        Primitive "predefined_type",
        ParenthesizedType "parenthesized_type",
        GenericType "generic_type",
        ArrayType "array_type",
        UnionType "union_type",
        IntersectionType "intersection_type",
        ObjectType "object_type",
        InterfaceBody "interface_body",
        PropertySignature "property_signature",
        TypeParams "type_parameters",
        TypeParam "type_parameter",
        Constraint "constraint",
        TypeArgs "type_arguments",
        LiteralType "literal_type",
        TupleType "tuple_type",
        OptionalType "optional_type",
        RestType "rest_type",
        FunctionType "function_type",
        ConstructorType "constructor_type",
        CallSig "call_signature",
        ConstructSig "construct_signature",
        IndexSig "index_signature",
        LookupType "lookup_type",
        MappedClause "mapped_type_clause",
        ConditionalType "conditional_type",
        ExportClause "export_clause",
        InferType "infer_type",
        TypeQuery "type_query",
        AccessModifier "accessibility_modifier",
        OverrideModifier "override_modifier",
        HashBang "hash_bang_line",
    } else Other
}

names! {
    /// The field of its parent that a node fills.
    F {
        Name "name",
        Value "value",
        Left "left",
        Right "right",
        Operator "operator",
        Argument "argument",
        Object "object",
        Property "property",
        Index "index",
        Function "function",
        Constructor "constructor",
        Arguments "arguments",
        OptionalChain "optional_chain",
        Body "body",
        Parameters "parameters",
        Parameter "parameter",
        Pattern "pattern",
        Condition "condition",
        Consequence "consequence",
        Alternative "alternative",
        Initializer "initializer",
        Increment "increment",
        Handler "handler",
        Finalizer "finalizer",
        Key "key",
        Kind "kind",
        Label "label",
        Alias "alias",
        Source "source",
        Type "type",
        Flags "flags",
    } else None
}

pub struct Node {
    pub kind: K,
    pub field: F,
    pub named: bool,
    /// Whether the node is part of a `declare` statement.
    pub ambient: bool,
    /// One bit for each field that a child fills.
    fields: u32,
    pub start: u32,
    pub end: u32,
    parent: u32,
    /// The last node of the subtree.
    last: u32,
}

pub struct Ast<'a> {
    pub src: &'a str,
    pub nodes: Paged<Node>,
    pub comments: Vec<Range<usize>>,
    /// Where the code after each JSDoc comment with `@type` starts.
    typed: HashSet<usize>,
    /// Where the code after each JSDoc comment with `@param` starts.
    documented: HashSet<usize>,
}

const NONE: u32 = u32::MAX;
pub(super) const MAX_ANCESTORS: usize = 1_000;

/// How many nested parentheses and assertions to look through. Rules do so for each use of a
/// variable, so without a limit the time is quadratic for generated code.
const MAX_WRAPPERS: usize = 100;

fn kind_of(node: TsNode, named: bool, kinds: &mut KindCache<K>) -> K {
    if !named {
        return K::Other;
    }
    // `undefined` is an ordinary name, and the two grammars disagree on its kind.
    match kinds.get(node.kind_id(), || K::from_name(node.kind())) {
        K::Undefined => K::Ident,
        kind => kind,
    }
}

impl<'a> Ast<'a> {
    // code-gauge-allow functionCognitiveComplexity -- the cursor walk and the stack of open ancestors advance together
    pub fn new(src: &'a str, root: TsNode, mut report: Option<&mut rules::Report>) -> Self {
        let mut ast = Self {
            src,
            nodes: Paged::default(),
            comments: Vec::new(),
            typed: HashSet::new(),
            documented: HashSet::new(),
        };
        let mut kinds = KindCache::new();
        let mut fields = KindCache::new();
        let mut cursor = root.walk();
        let mut parent = None;
        let mut flattened: Vec<bool> = Vec::new();
        loop {
            let node = cursor.node();
            let named = node.is_named();
            let kind = kind_of(node, named, &mut kinds);
            check_common(kind, node, src, report.as_deref_mut());
            let comment = node.is_extra();
            // The JavaScript grammar wraps loop headers in nodes that the TypeScript one lacks.
            let flatten = matches!(kind, K::ForClause | K::ForInClause);
            if comment {
                ast.push_comment(node.byte_range());
            } else if !flatten {
                ast.push(
                    node,
                    named,
                    kind,
                    cursor_field(&cursor, &mut fields),
                    parent,
                );
            }
            if !comment && cursor.goto_first_child() {
                flattened.push(flatten);
                if !flatten {
                    parent = Some(ast.nodes.len() - 1);
                }
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return ast;
                }
                if flattened.pop() == Some(false)
                    && let Some(id) = parent
                {
                    ast.nodes[id].last = ast.nodes.len() as u32 - 1;
                    parent = ast.parent(id);
                }
            }
        }
    }

    fn push(&mut self, node: TsNode, named: bool, kind: K, field: F, parent: Option<Id>) {
        let id = self.nodes.len() as u32;
        let mut new = Node {
            kind,
            field,
            named,
            ambient: kind == K::Ambient,
            fields: 0,
            start: node.start_byte() as u32,
            end: node.end_byte() as u32,
            parent: NONE,
            last: id,
        };
        if let Some(parent) = parent {
            new.parent = parent as u32;
            new.ambient |= self.nodes[parent].ambient;
            self.nodes[parent].fields |= 1 << new.field as u32;
        }
        self.nodes.push(new);
    }

    fn push_comment(&mut self, range: Range<usize>) {
        let text = &self.src[range.clone()];
        if text.starts_with("/**") {
            let after = self.src.len() - self.src[range.end..].trim_start().len();
            if text.contains("@type ") {
                self.typed.insert(after);
            }
            if text.contains("@param") {
                self.documented.insert(after);
            }
        }
        self.comments.push(range);
    }

    /// Whether a JSDoc comment before the node gives it a type.
    pub fn is_after_type_comment(&self, id: Id) -> bool {
        self.typed.contains(&self.range(id).start)
    }

    /// Whether a JSDoc comment before the node describes parameters.
    pub fn is_after_param_comment(&self, id: Id) -> bool {
        self.documented.contains(&self.range(id).start)
    }

    pub fn kind(&self, id: Id) -> K {
        self.nodes[id].kind
    }

    pub fn is(&self, id: Id, kinds: &[K]) -> bool {
        kinds.contains(&self.nodes[id].kind)
    }

    pub fn field_of(&self, id: Id) -> F {
        self.nodes[id].field
    }

    pub fn range(&self, id: Id) -> Range<usize> {
        self.nodes[id].start as usize..self.nodes[id].end as usize
    }

    pub fn text(&self, id: Id) -> &'a str {
        &self.src[self.range(id)]
    }

    /// The value of a decimal literal such as `-1.5`.
    pub fn signed_number(&self, id: Id) -> Option<f64> {
        let (sign, literal) = match self.kind(id) {
            K::Unary if self.operator(id) == "-" => (-1.0, self.field(id, F::Argument)?),
            K::Unary if self.operator(id) == "+" => (1.0, self.field(id, F::Argument)?),
            _ => (1.0, id),
        };
        let value: f64 = (self.kind(literal) == K::Number)
            .then(|| self.text(literal).parse().ok())
            .flatten()?;
        Some(sign * value)
    }

    /// The start of the text, for messages about code that other findings may quote as well:
    /// the full text of nested nodes would take quadratic memory.
    pub fn excerpt(&self, id: Id) -> String {
        let text = self.text(id);
        match text.char_indices().nth(40) {
            Some((end, _)) => format!("{}…", &text[..end]),
            None => text.to_owned(),
        }
    }

    pub fn parent(&self, id: Id) -> Option<Id> {
        let parent = self.nodes[id].parent;
        (parent != NONE).then_some(parent as Id)
    }

    /// The kind of the parent, or `K::Other` for the root.
    pub fn parent_kind(&self, id: Id) -> K {
        self.parent(id).map_or(K::Other, |parent| self.kind(parent))
    }

    pub fn ancestors(&self, id: Id) -> impl Iterator<Item = Id> {
        std::iter::successors(self.parent(id), |&id| self.parent(id))
    }

    /// The nearest ancestors, for questions asked for each name of a long `a + b + ...`, whose nodes
    /// are nested as deeply as it is long.
    pub fn near_ancestors(&self, id: Id) -> impl Iterator<Item = Id> {
        self.ancestors(id).take(MAX_ANCESTORS)
    }

    /// The last node of the subtree of `id`.
    pub fn last(&self, id: Id) -> Id {
        self.nodes[id].last as Id
    }

    pub fn contains(&self, outer: Id, inner: Id) -> bool {
        (outer..=self.last(outer)).contains(&inner)
    }

    /// The subtree of `id`, itself included, in preorder.
    pub fn subtree(&self, id: Id) -> std::ops::RangeInclusive<Id> {
        id..=self.last(id)
    }

    /// Every child, including the unnamed tokens.
    pub fn tokens(&self, id: Id) -> impl Iterator<Item = Id> {
        let first = (self.last(id) > id).then_some(id + 1);
        std::iter::successors(first, |&id| self.next(id))
    }

    pub fn children(&self, id: Id) -> impl Iterator<Item = Id> {
        self.tokens(id).filter(|&child| self.nodes[child].named)
    }

    pub fn next(&self, id: Id) -> Option<Id> {
        let next = self.last(id) + 1;
        (next <= self.last(self.parent(id)?)).then_some(next)
    }

    pub fn previous(&self, id: Id) -> Option<Id> {
        let parent = self.parent(id)?;
        let before = id.checked_sub(1).filter(|&before| before != parent)?;
        std::iter::successors(Some(before), |&id| self.parent(id))
            .find(|&id| self.parent(id) == Some(parent))
    }

    pub fn first(&self, id: Id) -> Option<Id> {
        self.children(id).next()
    }

    pub fn field(&self, id: Id, field: F) -> Option<Id> {
        // Rules ask for fields that a node with thousands of children does not have.
        if self.nodes[id].fields & 1 << field as u32 == 0 {
            return None;
        }
        self.tokens(id)
            .find(|&child| self.nodes[child].field == field)
    }

    pub fn extends_clause(&self, heritage: Id) -> Option<Id> {
        if self.kind(heritage) != K::ClassHeritage {
            return None;
        }
        self.children(heritage)
            .find(|&id| self.kind(id) == K::ExtendsClause)
    }

    pub fn token(&self, id: Id, text: &str) -> Option<Id> {
        self.tokens(id)
            .find(|&child| !self.nodes[child].named && self.text(child) == text)
    }

    /// The operator of a unary, binary, update, or compound assignment expression.
    pub fn operator(&self, id: Id) -> &'a str {
        self.field(id, F::Operator).map_or("", |id| self.text(id))
    }

    /// The expression inside parentheses.
    pub fn peel(&self, id: Id) -> Id {
        self.unwrapped(id, |&id| match self.kind(id) {
            K::Paren => self.first(id),
            _ => None,
        })
    }

    /// The expression inside parentheses and TypeScript assertions, which do not exist at run time.
    pub fn peel_types(&self, id: Id) -> Id {
        self.unwrapped(id, |&id| match self.kind(id) {
            K::Paren | K::AsExpr | K::Satisfies | K::NonNull | K::Instantiation => self.first(id),
            K::TypeAssertion => self.children(id).last(),
            _ => None,
        })
    }

    /// The outermost expression that only wraps `id` in parentheses or TypeScript assertions.
    pub fn unpeel(&self, id: Id) -> Id {
        let wrappers = [
            K::Paren,
            K::AsExpr,
            K::Satisfies,
            K::NonNull,
            K::TypeAssertion,
            K::Instantiation,
        ];
        self.unwrapped(id, |&id| {
            self.parent(id).filter(|&parent| self.is(parent, &wrappers))
        })
    }

    fn unwrapped(&self, id: Id, next: impl Fn(&Id) -> Option<Id>) -> Id {
        std::iter::successors(Some(id), next)
            .take(MAX_WRAPPERS)
            .last()
            .unwrap_or(id)
    }

    pub fn args(&self, call: Id) -> Vec<Id> {
        self.arguments(call).collect()
    }

    pub fn arguments(&self, call: Id) -> impl Iterator<Item = Id> {
        self.field(call, F::Arguments)
            .filter(|&args| self.kind(args) == K::Args)
            .into_iter()
            .flat_map(|args| self.children(args))
    }

    /// The callee of a call or `new` without parentheses.
    pub fn callee(&self, call: Id) -> Option<Id> {
        self.field(call, F::Function)
            .or_else(|| self.field(call, F::Constructor))
            .map(|callee| self.peel(callee))
    }

    /// The static name of `a.b` or `a["b"]`.
    pub fn property_name(&self, member: Id) -> Option<&'a str> {
        match self.kind(member) {
            K::Member => self.field(member, F::Property).map(|id| self.text(id)),
            K::Subscript => self
                .field(member, F::Index)
                .and_then(|index| self.plain_string(index)),
            _ => None,
        }
    }

    /// The method name of `object.name(...)` and its object.
    pub fn method_call(&self, call: Id) -> Option<(Id, &'a str)> {
        if self.kind(call) != K::Call {
            return None;
        }
        let callee = self.callee(call)?;
        Some((self.field(callee, F::Object)?, self.property_name(callee)?))
    }

    pub fn is_ident(&self, id: Id, name: &str) -> bool {
        self.kind(id) == K::Ident && self.text(id) == name
    }

    /// The value of a string or a template without substitutions that has no escapes.
    pub fn plain_string(&self, id: Id) -> Option<&'a str> {
        // A template may contain other templates, so look at its parts before reading its text.
        let fragments_only = self.is(id, &[K::Str, K::Template])
            && self
                .children(id)
                .all(|part| self.kind(part) == K::StrFragment);
        if !fragments_only {
            return None;
        }
        let text = self.text(id);
        let quote = text.chars().next()?;
        // A string without its closing quote ends with its content.
        let inner = text.strip_prefix(quote)?.strip_suffix(quote)?;
        (!inner.contains('\\')).then_some(inner)
    }

    /// Whether both subtrees consist of the same tokens, whatever their whitespace and comments.
    pub fn same(&self, a: Id, b: Id) -> bool {
        // A string without a fragment node has only its quotes as leaves, so compare whole texts first.
        self.text(a) == self.text(b)
            // The first leaf of a long `a || b || ...` is deep, so finding it for each operator is quadratic.
            || self.last(a) - a == self.last(b) - b
                && self.leaf_texts(a).eq(self.leaf_texts(b))
    }

    pub(super) fn leaf_texts(&self, id: Id) -> impl Iterator<Item = &'a str> {
        self.subtree(id)
            .filter(|&leaf| {
                self.last(leaf) == leaf && self.nodes[leaf].end > self.nodes[leaf].start
            })
            .map(|leaf| self.text(leaf))
    }

    /// The quotation mark of the first string.
    pub fn quote(&self) -> char {
        (0..self.nodes.len())
            .find(|&id| self.kind(id) == K::Str && self.parent_kind(id) != K::JsxAttribute)
            .and_then(|id| self.text(id).chars().next())
            .unwrap_or('"')
    }

    /// Whether evaluating the expression can have an effect.
    pub fn has_effects(&self, id: Id) -> bool {
        let mut at = id;
        while at <= self.last(id) {
            match self.kind(at) {
                K::Call
                | K::New
                | K::Assign
                | K::AugAssign
                | K::Update
                | K::Await
                | K::Yield
                | K::Template
                    if self.kind(at) != K::Template || self.parent_kind(at) == K::Call =>
                {
                    return true;
                }
                K::Unary if self.operator(at) == "delete" => return true,
                K::JsxElement | K::JsxSelfClosing => return true,
                K::Function | K::Generator | K::Arrow | K::Method => at = self.last(at),
                _ => {}
            }
            at += 1;
        }
        false
    }

    pub fn is_function(&self, id: Id) -> bool {
        matches!(
            self.kind(id),
            K::Function | K::Generator | K::FunctionDecl | K::GeneratorDecl | K::Arrow | K::Method
        )
    }

    /// Whether the parameter also declares a member, as in `constructor(private name: string)`.
    pub fn is_parameter_property(&self, parameter: Id) -> bool {
        // Only these kinds have modifiers, and a pattern can have thousands of children.
        self.is(parameter, &[K::RequiredParam, K::OptionalParam])
            && (self
                .children(parameter)
                .any(|part| self.is(part, &[K::AccessModifier, K::OverrideModifier]))
                || self.token(parameter, "readonly").is_some())
    }

    pub fn is_loop(&self, id: Id) -> bool {
        matches!(self.kind(id), K::For | K::ForIn | K::While | K::Do)
    }

    /// Whether the comments of the file touch `range`, so an edit there would lose them.
    pub fn has_comment(&self, range: Range<usize>) -> bool {
        let index = self
            .comments
            .partition_point(|comment| comment.end <= range.start);
        self.comments
            .get(index)
            .is_some_and(|comment| comment.start < range.end)
    }
}

fn check_common(kind: K, node: TsNode, source: &str, report: Option<&mut rules::Report>) {
    let Some(report) = report else { return };
    match kind {
        K::If => rules::check_conditional(node, source, report),
        K::JsxOpening | K::JsxSelfClosing => rules::check_jsx_attributes(node, source, report),
        _ => {}
    }
}

fn cursor_field(cursor: &TreeCursor, fields: &mut KindCache<F>) -> F {
    cursor.field_id().map_or(F::None, |id| {
        fields.get(id.get(), || F::from_name(cursor.field_name().unwrap()))
    })
}
