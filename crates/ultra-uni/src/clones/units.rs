//! The statements of a file and their tokens, normalized for comparison.

use std::collections::HashMap;
use std::ops::Range;

use tree_sitter::Node;

use crate::language::Profile;
use crate::lint::{LineIndex, Position};
use crate::metrics::{self, Detail, Scan, ScanMode, Step};
use crate::parse;
use crate::tree::{KindCache, code_children, first_code_child, walk, wrapped_value};

/// What `find_clones` needs of a file. It is independent of the source text and of other files,
/// so files can be read in parallel.
#[derive(Default)]
pub struct CloneSource {
    pub(super) units: Vec<Unit>,
    pub(super) tokens: Vec<Token>,
}

/// A statement, or a JSX element. Its tokens exclude those of the units it holds.
pub(super) struct Unit {
    pub start: Position,
    pub end: Position,
    /// Identifies the list of statements it is in among those of the file.
    pub list: u32,
    /// The index after the last unit it holds.
    pub subtree_end: u32,
    pub tokens: Range<u32>,
    /// Identifies the tokens apart from names and literals.
    pub shape: u64,
    /// Identifies the tokens apart from literals.
    pub text: u64,
}

/// A statement as a scan of the syntax tree finds it.
pub struct Statement {
    range: Range<usize>,
    /// The node that lists it with its siblings.
    list: usize,
}

impl Statement {
    /// `previous` is the statement found before.
    pub fn read(node: Node, path: &[Step], previous: Option<&Self>) -> Self {
        /// Real code wraps a statement in a few nodes at most, and every statement looks.
        const MAX_WRAPPERS: usize = 8;
        let range = node.byte_range();
        // `export` and decorators wrap a statement that is still a sibling of those around them.
        let wraps_only_this = |step: &Step| {
            let outer = step.node.byte_range();
            is_wrapper(step.kind)
                && outer.end == range.end
                && previous.is_none_or(|earlier| {
                    let earlier = &earlier.range;
                    let contains = earlier.start <= outer.start && outer.end <= earlier.end;
                    contains || earlier.start < outer.start
                })
        };
        // Ruby lists the clauses of a block after its statements.
        let list = if matches!(node.kind(), "rescue" | "ensure" | "else") {
            node
        } else {
            (path.iter().rev())
                .take(MAX_WRAPPERS)
                .find(|step| !wraps_only_this(step))
                .or(path.first())
                .map_or(node, |step| step.node)
        };
        let list = list.id();
        Self { range, list }
    }
}

/// Whether a node of `kind` can hold a statement without being a block, unlike an `else`.
fn is_wrapper(kind: &str) -> bool {
    kind.ends_with("_declaration")
        || matches!(
            kind,
            "class_member"
                | "decorated_definition"
                | "export_statement"
                | "global_statement"
                | "labeled_statement"
        )
}

pub(super) struct Token {
    pub class: Class,
    pub jsx_text: bool,
    /// Identifies the spelling.
    pub text: u64,
    pub lines: (u32, u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    /// A keyword, an operator, or punctuation.
    Fixed,
    Name,
    Literal,
}

impl CloneSource {
    /// A file in a language without statements has nothing to compare.
    pub fn read(language: &str, source: &str) -> Result<Self, String> {
        let spec = parse::spec(language)?;
        let Some(profile) = spec.profile else {
            return Ok(Self::default());
        };
        let (_, tree) = parse::parse(language, source)?;
        Ok(tree.map_or_else(Self::default, |tree| {
            Self::from_tree(source, tree.root_node(), profile)
        }))
    }

    pub(crate) fn from_tree(source: &str, root: Node, profile: &Profile) -> Self {
        Self::scan(source, root, profile, Detail::Summary).0
    }

    pub(crate) fn scan(
        source: &str,
        root: Node,
        profile: &Profile,
        detail: Detail,
    ) -> (Self, Scan) {
        let mode = ScanMode::Statements(detail);
        let mut scan = metrics::scan(source, root, profile, &|_| 0, &[], mode);
        let statements = scan.statements.take().unwrap_or_default();
        let owned = owned_tokens(source, root, &statements, profile);
        let lines = LineIndex::new(source);
        let mut builder = Builder::default();
        builder.source.units.reserve(statements.len());
        builder
            .source
            .tokens
            .reserve(owned.iter().map(Vec::len).sum());
        for (Statement { range, list }, tokens) in statements.into_iter().zip(owned) {
            let offset = builder.source.tokens.len();
            builder.source.tokens.extend(tokens);
            builder.add(
                lines.position(range.start),
                lines.position(range.end),
                list,
                offset,
            );
        }
        (builder.finish(), scan)
    }
}

#[derive(Default)]
pub(super) struct Builder {
    pub source: CloneSource,
    open: Vec<u32>,
    lists: HashMap<(Option<u32>, usize), u32>,
}

impl Builder {
    pub fn add(&mut self, start: Position, end: Position, list: usize, offset: usize) {
        let index = self.source.units.len() as u32;
        while let Some(&last) = self.open.last()
            && self.source.units[last as usize].end <= start
        {
            self.source.units[last as usize].subtree_end = index;
            self.open.pop();
        }
        let count = self.lists.len() as u32;
        let key = (self.open.last().copied(), list);
        let list = *self.lists.entry(key).or_insert(count);
        let (shape, text) = fingerprints(&self.source.tokens[offset..]);
        self.source.units.push(Unit {
            start,
            end,
            list,
            subtree_end: index + 1,
            tokens: offset as u32..self.source.tokens.len() as u32,
            shape,
            text,
        });
        self.open.push(index);
    }

    pub fn finish(mut self) -> CloneSource {
        let count = self.source.units.len() as u32;
        for last in self.open {
            self.source.units[last as usize].subtree_end = count;
        }
        self.source
    }
}

/// The `shape` and the `text` of a unit with `tokens`.
fn fingerprints(tokens: &[Token]) -> (u64, u64) {
    let (mut shape, mut text) = (Hash::default(), Hash::default());
    for token in tokens {
        let (in_shape, in_text) = match token.class {
            Class::Fixed => (token.text, token.text),
            Class::Name => (1, token.text),
            Class::Literal => (2, 2),
        };
        shape.add(in_shape);
        text.add(in_text);
    }
    (shape.0, text.0)
}

/// Whether a node is compared on its own. A JSX element can be a whole page written as one
/// statement.
pub fn is_unit(node: Node, is_statement: bool, source: &str, profile: &Profile) -> bool {
    matches!(node.kind(), "jsx_element" | "jsx_self_closing_element")
        || is_statement && !names_dependency(node, source, profile)
}

/// Whether the node only makes other modules available. Every module has to spell out its own
/// dependencies, so those are not compared.
fn names_dependency(node: Node, source: &str, profile: &Profile) -> bool {
    match Dependency::of(node.kind()) {
        Dependency::No => false,
        // Some grammars name the keyword of a declaration or of a dynamic import like this.
        Dependency::Always => node.child_count() > 0,
        Dependency::IfRequired => requires(node, source, profile),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dependency {
    No,
    Always,
    /// If it calls a function like CommonJS's `require`, exports from another module, or names the
    /// module in another file, and does nothing else.
    IfRequired,
}

impl Dependency {
    fn of(kind: &str) -> Self {
        let is_named = ["import", "include", "package"]
            .iter()
            .any(|word| kind.contains(word));
        match kind {
            "use_declaration"
            | "extern_crate_declaration"
            | "using_directive"
            | "extern_alias_directive"
            | "library_export"
            | "part_directive"
            | "part_of_directive"
            | "namespace_use_declaration" => Self::Always,
            // PHP's have a value, which `$config = require 'config.php';` uses.
            "include_expression"
            | "include_once_expression"
            | "require_expression"
            | "require_once_expression" => Self::No,
            "lexical_declaration"
            | "variable_declaration"
            | "expression_statement"
            | "call"
            | "mod_item"
            | "export_statement" => Self::IfRequired,
            _ if is_named => Self::Always,
            _ => Self::No,
        }
    }
}

/// Whether the statement or expression only loads modules, as in `const { a } = require('a').b`.
fn requires(mut node: Node, source: &str, profile: &Profile) -> bool {
    // Generated chains can be too deep to recurse into.
    while let Some(inner) = source_of_value(node) {
        node = inner;
    }
    match node.kind() {
        "lexical_declaration" | "variable_declaration" => {
            let parts = code_children(node);
            // Zig has no declarator between the declaration and its value.
            parts
                .last()
                .is_some_and(|&value| requires(value, source, profile))
                || !parts.is_empty()
                    && parts.iter().all(|part| {
                        part.child_by_field_name("value")
                            .is_some_and(|value| requires(value, source, profile))
                    })
        }
        "expression_statement" => {
            first_code_child(node).is_some_and(|expression| requires(expression, source, profile))
        }
        "export_statement" => node.child_by_field_name("source").is_some(),
        "mod_item" => node.child_by_field_name("body").is_none(),
        "include_expression"
        | "include_once_expression"
        | "require_expression"
        | "require_once_expression" => true,
        "builtin_function" => first_code_child(node)
            .is_some_and(|name| matches!(&source[name.byte_range()], "@import" | "@cImport")),
        "call_expression" | "call" => is_require_call(node, source, profile),
        _ => false,
    }
}

/// The module in an expression that only selects from it.
fn source_of_value(node: Node) -> Option<Node> {
    match node.kind() {
        "member_expression" | "field_expression" => node.child_by_field_name("object"),
        "assignment_expression" => node.child_by_field_name("right"),
        // PHP's `@include 'a.php'`.
        "error_suppression_expression" | "await_expression" => first_code_child(node),
        _ => wrapped_value(node),
    }
}

fn is_require_call(node: Node, source: &str, profile: &Profile) -> bool {
    let function = (node.child_by_field_name("function"))
        .or_else(|| node.child_by_field_name("method"))
        .map(|function| &source[function.byte_range()])
        .filter(|function| profile.loaders.contains(function));
    let is_loaded = |args: Node| match (function, &code_children(args)[..]) {
        // The second argument of `import()` only tells how to load the module.
        (Some("import"), _) | (Some("require" | "require_relative"), [_]) => true,
        // Ruby's `autoload :A, 'a'`. Active Support derives the path that is left out.
        (Some("autoload"), [name, path @ ..]) => {
            matches!(name.kind(), "simple_symbol" | "string") && path.len() <= 1
        }
        _ => false,
    };
    node.child_by_field_name("receiver").is_none()
        && node.child_by_field_name("arguments").is_some_and(is_loaded)
}

/// The tokens of each statement outside the statements it holds.
fn owned_tokens(
    source: &str,
    root: Node,
    statements: &[Statement],
    profile: &Profile,
) -> Vec<Vec<Token>> {
    let mut owned: Vec<Vec<Token>> = statements.iter().map(|_| Vec::new()).collect();
    let mut open: Vec<usize> = Vec::new();
    let mut next = 0;
    let mut kinds = KindCache::new();
    walk(root, |node, _| {
        let (kind, dependency) = kinds.get(node.kind_id(), || {
            (Kind::of(node.kind()), Dependency::of(node.kind()))
        });
        let is_dependency = dependency != Dependency::No && names_dependency(node, source, profile);
        if node.is_named() && kind == Kind::Comment || is_dependency {
            return false;
        }
        if !kind.is_token(node) {
            return true;
        }
        let range = node.byte_range();
        let close = |open: &mut Vec<usize>, start: usize| {
            let count = (open.iter()).rposition(|&unit| statements[unit].range.end > start);
            open.truncate(count.map_or(0, |last| last + 1));
        };
        while let Some(statement) = statements
            .get(next)
            .filter(|statement| statement.range.start <= range.start)
        {
            close(&mut open, statement.range.start);
            open.push(next);
            next += 1;
        }
        close(&mut open, range.start);
        if let Some(&owner) = open.last()
            && !range.is_empty()
        {
            push_token(
                &mut owned[owner],
                node,
                kind,
                &source[range],
                source,
                profile,
            );
        }
        false
    });
    owned
}

fn push_token(
    tokens: &mut Vec<Token>,
    node: Node,
    kind: Kind,
    text: &str,
    source: &str,
    profile: &Profile,
) {
    if is_optional_punctuation(node, text, source, profile) {
        return;
    }
    let class = kind.class(node, text);
    let normalized = (class == Class::Literal)
        .then(|| normalize_plain_string(node, text, profile.raw_single_quotes))
        .flatten();
    let hashed = normalized.as_deref().unwrap_or(text);
    tokens.push(Token {
        class,
        jsx_text: node.kind() == "jsx_text",
        text: Hash::token(class, hashed),
        lines: (
            node.start_position().row as u32 + 1,
            node.end_position().row as u32 + 1,
        ),
    });
}

fn is_optional_punctuation(node: Node, text: &str, source: &str, profile: &Profile) -> bool {
    if node.is_named() {
        return false;
    }
    match text {
        ";" => is_statement_semicolon(node, profile),
        "," => is_trailing_comma(node, source),
        _ => false,
    }
}

fn is_statement_semicolon(node: Node, profile: &Profile) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    if in_for_header(node, parent) {
        return false;
    }
    next_code_sibling(node).is_none() || is_statement_container(parent.kind(), profile)
}

fn in_for_header(node: Node, parent: Node) -> bool {
    if parent.kind().contains("for") && next_code_sibling(node).is_some() {
        return true;
    }
    parent.parent().is_some_and(|outer| {
        outer.kind().contains("for") && outer.child_by_field_name("body") != Some(parent)
    })
}

fn is_statement_container(kind: &str, profile: &Profile) -> bool {
    profile.statement_lists.contains(&kind)
        || matches!(
            kind,
            "program"
                | "module"
                | "source_file"
                | "translation_unit"
                | "block"
                | "statement_block"
                | "statement_list"
                | "compound_statement"
                | "declaration_list"
                | "class_body"
                | "interface_body"
                | "object_type"
        )
}

fn is_trailing_comma(node: Node, source: &str) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    let allow_angle = parent.kind().contains("type_");
    let is_before_close = next_following_token(node).is_some_and(|next| {
        !next.is_named()
            && match &source[next.byte_range()] {
                ")" | "]" | "}" => true,
                ">" => allow_angle,
                _ => false,
            }
    });
    if !is_before_close {
        return false;
    }
    if prev_code_sibling(node).is_none_or(|prev| {
        !prev.is_named() && matches!(&source[prev.byte_range()], "[" | "(" | "{" | "<" | ",")
    }) {
        return false;
    }
    if parent.kind().contains("tuple") {
        let mut cursor = parent.walk();
        return parent
            .named_children(&mut cursor)
            .filter(|child| !child.is_extra())
            .nth(1)
            .is_some();
    }
    true
}

fn next_following_token(mut node: Node) -> Option<Node> {
    for _ in 0..4 {
        if let Some(mut next) = next_code_sibling(node) {
            while next.child_count() > 0 {
                let mut cursor = next.walk();
                next = next.children(&mut cursor).find(|child| !child.is_extra())?;
            }
            return Some(next);
        }
        node = node.parent()?;
    }
    None
}

fn next_code_sibling(node: Node) -> Option<Node> {
    std::iter::successors(node.next_sibling(), |n| n.next_sibling()).find(|n| !n.is_extra())
}

fn prev_code_sibling(node: Node) -> Option<Node> {
    std::iter::successors(node.prev_sibling(), |n| n.prev_sibling()).find(|n| !n.is_extra())
}

fn normalize_plain_string(node: Node, text: &str, raw_single_quotes: bool) -> Option<String> {
    if !node.kind().contains("string") {
        return None;
    }
    let bytes = text.as_bytes();
    if bytes.len() < 2 {
        return None;
    }
    let quote = bytes[0];
    let valid_quote = matches!(quote, b'\'' | b'"')
        || quote == b'`' && node.kind() == "template_string" && !text.contains('\n');
    if !valid_quote || bytes[bytes.len() - 1] != quote {
        return None;
    }
    let inner = &text[1..text.len() - 1];
    if bytes.len() >= 6
        && inner.as_bytes().starts_with(&[quote, quote])
        && inner.as_bytes().ends_with(&[quote, quote])
    {
        return None;
    }
    if quote == b'"' && !inner.contains('\\') {
        return None;
    }
    Some(unescape_plain_string(
        inner,
        raw_single_quotes && quote == b'\'',
    ))
}

fn unescape_plain_string(inner: &str, raw_single: bool) -> String {
    let mut out = String::with_capacity(inner.len() + 4);
    out.push('"');
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some(escaped @ ('\'' | '"' | '`')) if !raw_single || escaped == '\'' => {
                out.push(escaped);
            }
            Some('\\') => out.push_str("\\\\"),
            Some(other) => {
                out.push_str(if raw_single { "\\\\" } else { "\\" });
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out.push('"');
    out
}

pub(crate) fn is_identifier(kind: &str) -> bool {
    matches!(kind, "identifier" | "shorthand_property_identifier_pattern")
        || kind.ends_with("_identifier")
}

/// Whether the node is Zig's `bitpack` before a container. The grammar parses this keyword as an
/// identifier, unlike `packed`, because it also serves as a name elsewhere.
pub(crate) fn is_zig_layout(node: Node, text: &str) -> bool {
    text == "bitpack"
        && (node.parent())
            .and_then(|parent| parent.child_by_field_name("layout"))
            .is_some_and(|layout| layout == node)
}

/// Whether a string holds no code, so that all of it is one literal.
fn is_plain(node: Node) -> bool {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .all(|child| child.child_count() == 0 && Kind::of(child.kind()) == Kind::Text)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Comment,
    UserDefinedLiteral,
    /// A string, a character, a symbol, or a part of one.
    Text,
    Other,
}

impl Kind {
    pub(crate) fn of(kind: &str) -> Self {
        let is_text = [
            "string",
            "char",
            "heredoc",
            "regex",
            "escape",
            "content",
            "fragment",
            "jsx_text",
            "simple_symbol",
            "rune",
        ]
        .iter()
        .any(|word| kind.contains(word));
        if kind.contains("comment") || kind == "haddock" {
            Self::Comment
        } else if kind == "user_defined_literal" {
            Self::UserDefinedLiteral
        } else if is_text {
            Self::Text
        } else {
            Self::Other
        }
    }

    pub(crate) fn is_token(self, node: Node) -> bool {
        node.child_count() == 0
            || self == Self::UserDefinedLiteral
            || self == Self::Text && is_plain(node)
            || node.named_child_count() == 0 && is_identifier(node.kind())
    }

    pub(crate) fn class(self, node: Node, text: &str) -> Class {
        // Grammars variously parse these as keywords, literals, and identifiers.
        if matches!(
            text,
            "true"
                | "false"
                | "True"
                | "False"
                | "TRUE"
                | "FALSE"
                | "null"
                | "NULL"
                | "nullptr"
                | "nil"
                | "None"
                | "undefined"
        ) {
            return Class::Literal;
        }
        if !node.is_named() || is_zig_layout(node, text) {
            return Class::Fixed;
        }
        let digits = text.trim_start_matches(['-', '+', '.']);
        if matches!(self, Self::Text | Self::UserDefinedLiteral)
            || digits.starts_with(|first: char| first.is_ascii_digit())
        {
            return Class::Literal;
        }
        // Grammars name some keywords, such as JavaScript's `this`.
        let is_name = text.starts_with(|first: char| {
            first.is_alphabetic() || matches!(first, '_' | '$' | '@' | '#')
        });
        if is_name && node.kind() != text {
            Class::Name
        } else {
            Class::Fixed
        }
    }
}

/// FNV-1a over words. The spelling of a token is known only by its hash, so a collision makes two
/// names equal. One in 64 bits is too rare to matter for a report.
#[derive(Clone, Copy)]
pub(crate) struct Hash(pub u64);

impl Default for Hash {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hash {
    fn token(class: Class, text: &str) -> u64 {
        if class != Class::Literal || !text.contains('\n') {
            return Self::of(text);
        }
        let mut hash = Self::default();
        for line in text.split('\n') {
            hash.add(Self::of(line.trim_ascii()));
        }
        hash.0
    }

    pub fn add(&mut self, word: u64) {
        self.0 = (self.0 ^ word)
            .wrapping_mul(0x0000_0100_0000_01b3)
            .rotate_left(23);
    }

    pub(crate) fn of(text: &str) -> u64 {
        let mut hash = Self::default();
        for chunk in text.as_bytes().chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            hash.add(u64::from_le_bytes(word));
        }
        hash.add(text.len() as u64);
        hash.0
    }
}
