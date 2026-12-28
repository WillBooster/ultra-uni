//! The statements of a file and their tokens, normalized for comparison.

use std::ops::Range;

use tree_sitter::Node;

use crate::language::Profile;
use crate::lint::{LineIndex, Position};
use crate::metrics::{self, ScanMode};
use crate::parse;
use crate::tree::{KindCache, walk};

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
    /// The unit around it in the same file.
    pub parent: Option<u32>,
    /// The index after the last unit it holds.
    pub subtree_end: u32,
    pub tokens: Range<u32>,
    /// Identifies the tokens apart from names and literals.
    pub shape: u64,
    /// Identifies the tokens apart from literals.
    pub text: u64,
}

pub(super) struct Token {
    pub class: Class,
    /// Identifies the spelling.
    pub text: u64,
    pub lines: (u32, u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Class {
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

    fn from_tree(source: &str, root: Node, profile: &Profile) -> Self {
        let scan = metrics::scan(source, root, profile, &|_| 0, &[], ScanMode::Statements);
        let statements = scan.statements.unwrap_or_default();
        let owned = owned_tokens(source, root, &statements);
        let lines = LineIndex::new(source);
        let mut open: Vec<u32> = Vec::new();
        let mut read = Self::default();
        for (range, tokens) in statements.into_iter().zip(owned) {
            let index = read.units.len() as u32;
            let end = lines.position(range.end);
            while let Some(&last) = open.last()
                && read.units[last as usize].end <= lines.position(range.start)
            {
                read.units[last as usize].subtree_end = index;
                open.pop();
            }
            let start = read.tokens.len() as u32;
            let (shape, text) = fingerprints(&tokens);
            read.tokens.extend(tokens);
            read.units.push(Unit {
                start: lines.position(range.start),
                end,
                parent: open.last().copied(),
                subtree_end: index + 1,
                tokens: start..read.tokens.len() as u32,
                shape,
                text,
            });
            open.push(index);
        }
        let count = read.units.len() as u32;
        for last in open {
            read.units[last as usize].subtree_end = count;
        }
        read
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

/// Whether a node of `kind` is compared on its own. A JSX element can be a whole page written as
/// one statement. Every module has to spell out its own dependencies, so those are not compared.
pub fn is_unit(kind: &str, is_statement: bool) -> bool {
    matches!(kind, "jsx_element" | "jsx_self_closing_element")
        || is_statement && !names_dependency(kind)
}

fn names_dependency(kind: &str) -> bool {
    ["import", "include", "package"]
        .iter()
        .any(|word| kind.contains(word))
        || matches!(
            kind,
            "use_declaration"
                | "extern_crate_declaration"
                | "using_directive"
                | "extern_alias_directive"
                | "namespace_use_declaration"
        )
}

/// The tokens of each statement outside the statements it holds.
fn owned_tokens(source: &str, root: Node, statements: &[Range<usize>]) -> Vec<Vec<Token>> {
    let mut owned: Vec<Vec<Token>> = statements.iter().map(|_| Vec::new()).collect();
    let mut open: Vec<usize> = Vec::new();
    let mut next = 0;
    let mut kinds = KindCache::new();
    walk(root, |node, _| {
        let kind = kinds.get(node.kind_id(), || Kind::of(node.kind()));
        if node.is_extra() && kind == Kind::Comment {
            return false;
        }
        if node.child_count() > 0 && !(kind == Kind::Text && is_plain(node)) {
            return true;
        }
        let range = node.byte_range();
        let close = |open: &mut Vec<usize>, start: usize| {
            while open
                .last()
                .is_some_and(|&last| statements[last].end <= start)
            {
                open.pop();
            }
        };
        while let Some(statement) = statements
            .get(next)
            .filter(|statement| statement.start <= range.start)
        {
            close(&mut open, statement.start);
            open.push(next);
            next += 1;
        }
        close(&mut open, range.start);
        if let Some(&owner) = open.last()
            && !range.is_empty()
        {
            let text = &source[range];
            owned[owner].push(Token {
                class: kind.class(node, text),
                text: Hash::of(text),
                lines: (
                    node.start_position().row as u32 + 1,
                    node.end_position().row as u32 + 1,
                ),
            });
        }
        false
    });
    owned
}

/// Whether a string holds no code, so that all of it is one literal.
fn is_plain(node: Node) -> bool {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .all(|child| child.child_count() == 0 && Kind::of(child.kind()) == Kind::Text)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Comment,
    /// A string, a character, or a part of one.
    Text,
    Other,
}

impl Kind {
    fn of(kind: &str) -> Self {
        let is_text = [
            "string", "char", "heredoc", "regex", "escape", "content", "fragment", "jsx_text",
        ]
        .iter()
        .any(|word| kind.contains(word));
        if kind.contains("comment") || kind == "haddock" {
            Self::Comment
        } else if is_text {
            Self::Text
        } else {
            Self::Other
        }
    }

    fn class(self, node: Node, text: &str) -> Class {
        if !node.is_named() {
            return Class::Fixed;
        }
        let digits = text.trim_start_matches(['-', '+', '.']);
        if self == Self::Text || digits.starts_with(|first: char| first.is_ascii_digit()) {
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

/// FNV-1a over words. Runs of statements are compared token by token after their hashes meet, so
/// a collision costs time and not correctness.
#[derive(Clone, Copy)]
pub(super) struct Hash(pub u64);

impl Default for Hash {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hash {
    pub fn add(&mut self, word: u64) {
        self.0 = (self.0 ^ word)
            .wrapping_mul(0x0000_0100_0000_01b3)
            .rotate_left(23);
    }

    fn of(text: &str) -> u64 {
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
