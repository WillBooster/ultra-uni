//! Formatters that lay code out by line width.
//!
//! # Writing a formatter
//!
//! Add a file here with a type that implements [`LanguageFormatter`], and return it from
//! [`resolve`]. `json.rs` is a complete small example, and `python.rs` one of a language with
//! statements and operators. A language that `resolve` does not know keeps the
//! whitespace cleanup of `format.rs` and `layout.rs`.
//!
//! ## What the output should look like
//!
//! We decide what is best for the reader. The established formatter of the language is a
//! yardstick that finds our bugs and blind spots, not a specification. In this order:
//!
//! 1. Never change the meaning of the code or lose a comment.
//! 2. The reader understands the structure at a glance.
//! 3. Editing the code gives small, stable diffs.
//! 4. The output is canonical: it depends as little as possible on how the input was laid out.
//!    Blank lines between statements and entries stay (at most one, unless the language's
//!    convention says otherwise), because they group code.
//! 5. The same idea looks the same in every language, unless a strong convention of the language
//!    says otherwise.
//! 6. There are no style options.
//!
//! Read real examples of every frequent difference from the yardstick. Fix ours where it is
//! worse. Keep ours where it is better, and record the choice and its reason in the README. Where
//! neither is better, follow the convention of the language's community. "Different by design"
//! needs a reason about the reader, never about the effort to implement it.
//!
//! ## Printing
//!
//! [`LanguageFormatter::format_node`] turns a node into a [`Doc`] with the builders of [`Docs`],
//! which [`Formatter`] derefs to. Print each child with [`Formatter::node`], never by calling
//! `format_node`: it adds the child's comments, keeps ignored code as written, and stops
//! recursion that is too deep. It remembers its result except for leading comments, which it builds
//! again, so keep the returned `Doc` when you need it twice.
//!
//! - Recursion must go through [`Formatter::node`]. Past [`MAX_DEPTH`] the file is not
//!   formatted, so flatten in a loop what real code nests deeply: chains of binary operators,
//!   method calls, and `else if`.
//! - Copy text from the source with `f.text(node.text())`, and use [`Docs::literal`] for tokens
//!   that can hold line breaks.
//! - Text must not hold whitespace that is there for alignment. Use lines and indentation.
//! - `Node::field` and `Node::children` visit the children one by one, so calling them once per
//!   child or comment of a long list takes quadratic time.
//! - Join statements with [`Formatter::join_lines`], which keeps blank lines.
//!
//! ## Comments
//!
//! Each comment is attached to one node before printing. Override
//! [`LanguageFormatter::place_comment`] where the default placement reads badly, or where it
//! would attach differently after formatting, which breaks idempotency. A node that can be empty
//! prints its [`Formatter::dangling_comments`].
//!
//! ## Safety
//!
//! [`format`] reparses the output and rejects it unless the code and the comments are the same.
//! [`LanguageFormatter::normalize`] declares the differences that the formatter makes on purpose,
//! such as added commas or changed quotes. Declare each one as narrowly as possible: this check is
//! what keeps a bug from corrupting code. Users see an error only for a file with syntax errors.
//! Any other rejection falls back to the whitespace cleanup in silence, so look for them by
//! running `examples/format_directory.rs` on real files. It also formats each result a second time,
//! and its output directory can be compared with what the yardstick makes of the same files.
//!
//! ## Languages with a preprocessor (C, C++, C#)
//!
//! `format` in `lib.rs` uses a registered formatter for a file without conditional directives.
//! A file with them still goes through `format_configurations`: it formats a covering set of
//! configurations, and `whitespace::agree` keeps each whitespace change that every configuration
//! showing that whitespace makes. No registered formatter takes part in that yet. One that does,
//! called from `format_code`, has to meet these conditions:
//!
//! - It prints from the original source. Each tree comes from a view that masks hidden text
//!   (directive lines and inactive arms) with spaces.
//! - It prints each hidden range byte for byte, with its line endings and starting column, and
//!   once. [`Docs::source`] copies the bytes, but the formatter itself has to end up in that
//!   column and to print each range once: no check notices. An attached comment is no substitute,
//!   because it is trimmed and indented.
//! - It checks the output against the same configuration of the output, which the `reparse`
//!   callback of `format_configurations` parses. [`format`] parses the text of all arms at once.
//! - It changes only whitespace. If one configuration changes more, `agree` keeps all whitespace
//!   that it shows as written, whatever the others do. Make other changes, such as adding braces,
//!   only in files without conditional directives.

// code-gauge-allow-file fileNcss -- keep the shared formatter API and its checked entry points together
mod comments;
mod css;
mod doc;
mod json;
mod printer;
mod python;
mod quotes;
mod ruby;
mod verify;

use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    ops::{Deref, Range},
};

use tree_sitter::Tree;

use self::comments::{Attached, Comments};
pub use self::comments::{CommentContext, Placement};
pub use self::doc::{Doc, Docs, GroupId, Indent};
use self::printer::Printed;
pub use self::quotes::normalize_quotes;
use crate::{
    parse,
    syntax::{Node, SyntaxTree, css::parse_declarations},
};

/// The formatter of `language`, if it has one that lays code out by width.
pub fn resolve(language: &str) -> Option<&'static dyn LanguageFormatter> {
    Some(match language {
        "css" | "less" => &css::CSS,
        "scss" => &css::SCSS,
        // JSON with comments has the same layout: a trailing comma would break its parsers that
        // accept only comments.
        "json" | "jsonc" => &json::Json { json5: false },
        "json5" => &json::Json { json5: true },
        "python" => &python::Python,
        "ruby" => &ruby::Ruby,
        _ => return None,
    })
}

/// The line width of languages without a convention of their own.
pub const LINE_WIDTH: usize = 100;

/// How deep [`Formatter::node`] can nest. The WebAssembly stack limits it.
pub const MAX_DEPTH: u32 = 500;

/// Stands for no document in less memory than an `Option`.
const UNPRINTED: Doc = Doc(u32::MAX);

const IGNORE_MARKERS: [&str; 3] = ["ultra-uni-ignore", "oxfmt-ignore", "prettier-ignore"];

pub trait LanguageFormatter: Sync {
    fn line_width(&self) -> usize {
        LINE_WIDTH
    }

    fn indent(&self) -> Indent;

    /// Prints `node` without its comments.
    fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc;

    fn is_comment(&self, node: Node) -> bool {
        node.is_extra() && node.kind().contains("comment")
    }

    /// Whether comments can be attached to `node`. It must then be printed with
    /// [`Formatter::node`].
    fn is_attachable(&self, node: Node) -> bool {
        node.is_named() && !node.is_extra()
    }

    /// Where to print a comment, or `None` for the default.
    fn place_comment<'a>(&self, _context: &CommentContext<'a>) -> Option<Placement<'a>> {
        None
    }

    /// Whether code can follow a comment with this text on the same line.
    fn is_block_comment(&self, text: &str) -> bool {
        text.starts_with("/*")
    }

    /// What separates a comment from the code before it on its line.
    fn comment_gap(&self) -> &'static str {
        " "
    }

    /// How to print the text of a comment on one line.
    fn comment_text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        Cow::Borrowed(text)
    }

    /// Whether a comment must start in the first column.
    fn starts_at_margin(&self, _text: &str) -> bool {
        false
    }

    /// The end of the marker line and the data that the program reads verbatim below it.
    fn data<'a>(&self, _tree: &'a SyntaxTree<'a>) -> Option<&'a str> {
        None
    }

    /// Whether the code after a comment always goes on the next line, even if a block comment is on
    /// the same line in the source.
    fn ends_line(&self, _context: &CommentContext) -> bool {
        false
    }

    /// Whether a comment before a node keeps the node as written.
    fn is_ignore_comment(&self, text: &str) -> bool {
        IGNORE_MARKERS.contains(&text.trim_matches(|c: char| "/*#<!->".contains(c) || c == ' '))
    }

    /// Whether `tree` has syntax that the newest version of the language no longer has.
    fn is_old(&self, _tree: &SyntaxTree) -> bool {
        false
    }

    /// Whether the language has the structure of `tree`, which can come from a grammar that
    /// accepts more.
    fn is_sound(&self, _tree: &SyntaxTree, _is_output: bool) -> bool {
        true
    }

    /// How to compare `node` before and after formatting.
    fn normalize<'a>(&self, _node: Node<'a>) -> Normalized<'a> {
        Normalized::Keep
    }

    /// The part of a comment that formatting must keep.
    fn normalize_comment(&self, text: &str) -> String {
        let text = self.comment_text(text.trim_end());
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        lines.join("\n")
    }

    /// Whether a CR before a LF in a literal belongs to its value. Formatters always see and
    /// print LF.
    fn keeps_crlf_in_literals(&self) -> bool {
        false
    }
}

pub enum Normalized<'a> {
    /// Compare its kind, its text, and its children.
    Keep,
    /// Ignore it and its children, as for an optional comma.
    Skip,
    /// Compare only its children, as for redundant parentheses.
    Unwrap,
    /// Compare this kind and its children, as for a tuple with or without parentheses.
    As(&'static str),
    /// Compare this kind and these descendants in this order, as for a condition that can come
    /// before or after what depends on it.
    Parts(&'static str, Vec<Node<'a>>),
    /// Compare only this text, not its kind or its children.
    Text(Cow<'a, str>),
}

/// Why a file was not formatted.
#[derive(Debug, PartialEq, Eq)]
pub enum Rejection {
    ParseFailed(String),
    SyntaxError,
    TooDeep,
    /// Mixed line endings, some of which are in literals that keep them.
    MixedLineEndings,
    /// The formatter would drop, repeat, or reorder comments.
    CommentsChanged,
    /// The language reads the source or the output differently than the grammar.
    Unsound,
    /// The output would not parse to the same code.
    CodeChanged,
}

/// Formats `source`, or returns `None` if `language` has no formatter of this kind. `tree` is the
/// tree of `source` if it is already known.
pub fn format(
    language: &str,
    source: &str,
    tree: Option<&Tree>,
) -> Option<Result<String, Rejection>> {
    let rules = resolve(language)?;
    let (mark, text) = match source.strip_prefix('\u{feff}') {
        Some(text) => ("\u{feff}", text),
        None => ("", source),
    };
    let result = match tree {
        Some(tree) if mark.is_empty() && !text.contains("\r\n") => format_tree(
            rules,
            language,
            &SyntaxTree::from_tree_sitter(text, tree),
            text,
        ),
        _ => {
            let normalized = text.replace("\r\n", "\n");
            with_syntax(language, &normalized, |tree| {
                format_tree(rules, language, tree, text)
            })
        }
    };
    Some(result.map(|formatted| {
        if mark.is_empty() {
            formatted
        } else {
            format!("{mark}{formatted}")
        }
    }))
}

/// Formats a file that is a part of another one, such as the content of a `<style>` element, as
/// [`format`] does. Its lines are indented by `levels` and leave room for that, except that the
/// first one has no indentation and the last one no line break.
pub fn format_embedded(
    language: &str,
    source: &str,
    levels: usize,
) -> Option<Result<String, Rejection>> {
    let rules = resolve(language)?;
    let normalized = source.replace("\r\n", "\n");
    Some(with_syntax(language, &normalized, |tree| {
        let reparse = |text: &str, check: &mut dyn FnMut(&SyntaxTree) -> Result<(), Rejection>| {
            with_syntax(language, text, check)
        };
        let printed = format_part(rules, tree, levels, reparse)?;
        Ok(printed.text.trim().to_owned())
    }))
}

/// Formats the declarations of a `style` attribute: `on_one_line`, or each on lines of its own as
/// [`format_embedded`] does. A result of the first kind can still have a line break, for which the
/// second kind is better. Quotes stay as written, because the attribute has quotes too.
pub fn format_declarations(
    source: &str,
    levels: usize,
    on_one_line: bool,
) -> Result<String, Rejection> {
    let rules = css::Css {
        in_attribute: true,
        on_one_line,
        ..css::CSS
    };
    let normalized = source.replace("\r\n", "\n");
    let tree = parse_declarations(&normalized);
    let printed = format_part(&rules, &tree, levels, |text, check| {
        check(&parse_declarations(text))
    })?;
    Ok(printed.text.trim().to_owned())
}

fn with_syntax<R>(
    language: &str,
    source: &str,
    run: impl FnOnce(&SyntaxTree) -> Result<R, Rejection>,
) -> Result<R, Rejection> {
    parse::with_syntax(language, source, |tree| match tree {
        Some(tree) => run(tree),
        None => Err(Rejection::ParseFailed("No syntax tree".to_owned())),
    })
    .map_err(Rejection::ParseFailed)?
}

fn format_tree(
    rules: &dyn LanguageFormatter,
    language: &str,
    tree: &SyntaxTree,
    original: &str,
) -> Result<String, Rejection> {
    let mut printed = format_part(rules, tree, 0, |text, check| {
        with_syntax(language, text, check)
    })?;
    if !printed.has_multiline_literal || tree.source.len() == original.len() {
        return Ok(printed.text);
    }
    if let Some((_, data)) = rules.data(tree).and_then(|data| data.split_once('\n')) {
        // Formatting can move the marker, but the data below it has the same line count.
        let (start, _) = original
            .rmatch_indices('\n')
            .nth(data.matches('\n').count())
            .ok_or(Rejection::CodeChanged)?;
        let code = printed
            .text
            .strip_suffix(data)
            .ok_or(Rejection::CodeChanged)?;
        printed.text.truncate(code.len());
        printed.text.push_str(&original[start + 1..]);
    } else if rules.keeps_crlf_in_literals() {
        if original.matches("\r\n").count() < original.matches('\n').count() {
            return Err(Rejection::MixedLineEndings);
        }
        return Ok(printed.text.replace('\n', "\r\n"));
    }
    Ok(printed.text)
}

/// Prints `tree` with its lines after the first one indented by `levels`, and checks the result
/// with `reparse`, which runs a check on the tree of a text.
fn format_part(
    rules: &dyn LanguageFormatter,
    tree: &SyntaxTree,
    levels: usize,
    reparse: impl FnOnce(
        &str,
        &mut dyn FnMut(&SyntaxTree) -> Result<(), Rejection>,
    ) -> Result<(), Rejection>,
) -> Result<Printed, Rejection> {
    if !tree.is_formattable() {
        return Err(Rejection::SyntaxError);
    }
    if !rules.is_sound(tree, false) {
        return Err(Rejection::Unsound);
    }
    // The document is gone before the output is parsed, because large files take much memory.
    let printed = print_tree(rules, tree, levels)?;
    reparse(&printed.text, &mut |after| {
        if !rules.is_sound(after, true) {
            return Err(Rejection::Unsound);
        }
        if !verify::same_code(rules, tree, after) {
            return Err(Rejection::CodeChanged);
        }
        if !verify::same_comments(rules, tree, after) {
            return Err(Rejection::CommentsChanged);
        }
        Ok(())
    })?;
    Ok(printed)
}

fn print_tree(
    rules: &dyn LanguageFormatter,
    tree: &SyntaxTree,
    levels: usize,
) -> Result<Printed, Rejection> {
    let formatter = Formatter {
        docs: Docs::new(),
        comments: Comments::new(rules, tree),
        tree,
        rules,
        depth: Cell::new(0),
        too_deep: Cell::new(false),
        is_old: rules.is_old(tree),
        printed: RefCell::new(vec![UNPRINTED; tree.len()]),
    };
    let mut root = formatter.node(tree.root());
    if levels > 0 {
        // The first line starts after a line break, so that it leaves room for its indentation.
        root = formatter.concat([formatter.hard_line(), root]);
        root = (0..levels).fold(root, |content, _| formatter.indent(content));
    }
    if formatter.too_deep.get() {
        return Err(Rejection::TooDeep);
    }
    let comments = &formatter.comments;
    let mut printed = printer::print(
        &formatter.docs,
        root,
        tree.source,
        &comments.starts,
        rules.line_width(),
        rules.indent(),
    );
    if !printed.comments.iter().copied().eq(0..comments.nodes.len()) {
        return Err(Rejection::CommentsChanged);
    }
    if !printed.text.is_empty() && !printed.text.ends_with('\n') && rules.data(tree).is_none() {
        printed.text.push('\n');
    }
    Ok(printed)
}

/// The state of formatting one file. It derefs to [`Docs`] for the document builders.
pub struct Formatter<'a> {
    docs: Docs<'a>,
    tree: &'a SyntaxTree<'a>,
    comments: Comments<'a>,
    rules: &'a dyn LanguageFormatter,
    depth: Cell<u32>,
    too_deep: Cell<bool>,
    is_old: bool,
    /// The documents of the nodes printed so far.
    printed: RefCell<Vec<Doc>>,
}

impl<'a> Deref for Formatter<'a> {
    type Target = Docs<'a>;

    fn deref(&self) -> &Docs<'a> {
        &self.docs
    }
}

impl<'a> Formatter<'a> {
    pub fn source(&self) -> &'a str {
        self.tree.source
    }

    /// `node` with its leading and trailing comments.
    pub fn node(&self, node: Node<'a>) -> Doc {
        let content = self.node_without_leading_comments(node);
        if self.has_leading_comments(node) {
            self.concat([self.leading_comments(node), content])
        } else {
            content
        }
    }

    /// For callers that print [`Formatter::leading_comments`] elsewhere, such as outside a fill.
    pub fn node_without_leading_comments(&self, node: Node<'a>) -> Doc {
        let printed = self.printed.borrow()[node.index()];
        if printed != UNPRINTED {
            return printed;
        }
        let content = self.nested(|| {
            if self.is_ignored(node) {
                self.verbatim(node.range())
            } else {
                self.rules.format_node(self, node)
            }
        });
        let doc = if self.has_trailing_comments(node) {
            self.concat([content, self.trailing_comments(node)])
        } else {
            content
        };
        self.printed.borrow_mut()[node.index()] = doc;
        doc
    }

    /// Runs `print` one level deeper, for recursion that does not go through
    /// [`Formatter::node`].
    pub fn nested(&self, print: impl FnOnce() -> Doc) -> Doc {
        if self.depth.get() >= MAX_DEPTH {
            self.too_deep.set(true);
            return self.empty();
        }
        self.depth.set(self.depth.get() + 1);
        let doc = print();
        self.depth.set(self.depth.get() - 1);
        doc
    }

    /// The source text of `range` as written, including its comments, as for a region that a
    /// comment excludes from formatting.
    pub fn verbatim(&self, range: Range<usize>) -> Doc {
        let breaks = self.tree.source[range.clone()].contains('\n');
        self.docs.source(range, breaks)
    }

    /// The source text of `range`, which starts with `first`, moved to the current indentation.
    /// Lines that start in a node for which `is_literal` holds stay where they are.
    pub fn moved(
        &self,
        first: Node<'a>,
        range: Range<usize>,
        is_literal: impl Fn(Node<'a>) -> bool,
    ) -> Doc {
        let source = self.source();
        let line_start = source[..first.start()].rfind('\n').map_or(0, |at| at + 1);
        let line = &source[line_start..first.start()];
        let indentation = &line[..line.len() - line.trim_start().len()];
        let mut parts = Vec::new();
        let mut start = range.start;
        let mut literals = self
            .nodes_from(range.start)
            .take_while(|node| node.start() < range.end)
            .filter(|&node| node.text().contains('\n') && is_literal(node))
            .peekable();
        for (at, _) in source[range.clone()].match_indices('\n') {
            let at = range.start + at;
            while literals.next_if(|literal| literal.end() <= at).is_some() {}
            if literals.peek().is_some_and(|literal| literal.start() <= at) {
                continue;
            }
            let next = &source[at + 1..range.end];
            let line = next.split('\n').next().unwrap_or_default();
            let removed = if line.trim().is_empty() {
                line.len()
            } else if next.starts_with(indentation) {
                indentation.len()
            } else {
                continue;
            };
            if start < at {
                parts.push(self.docs.source(start..at, true));
            }
            parts.push(self.hard_line());
            start = at + 1 + removed;
        }
        if start < range.end {
            parts.push(self.docs.source(start..range.end, true));
        }
        self.concat(parts)
    }

    /// The nodes that start at `offset` or later.
    fn nodes_from(&self, offset: usize) -> impl Iterator<Item = Node<'a>> {
        let tree = self.tree;
        let (mut low, mut high) = (0, tree.len());
        while low < high {
            let middle = low.midpoint(high);
            if tree.node(middle).start() < offset {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        (low..tree.len()).map(|index| tree.node(index))
    }

    /// Whether a comment asks to keep `node` as written.
    pub fn is_ignored(&self, node: Node<'a>) -> bool {
        self.attached(node, |attached| &attached.leading)
            .iter()
            .any(|&index| {
                self.rules
                    .is_ignore_comment(self.comments.nodes[index].text())
            })
    }

    pub fn has_leading_comments(&self, node: Node<'a>) -> bool {
        !self.attached(node, |attached| &attached.leading).is_empty()
    }

    /// Whether the leading comments of `node` put it on a line of its own.
    pub fn has_comment_line_before(&self, node: Node<'a>) -> bool {
        self.attached(node, |attached| &attached.leading)
            .iter()
            .any(|&index| self.comments.lines[index].ends)
    }

    pub fn has_trailing_comments(&self, node: Node<'a>) -> bool {
        !self
            .attached(node, |attached| &attached.trailing)
            .is_empty()
    }

    pub fn has_dangling_comments(&self, node: Node<'a>) -> bool {
        !self
            .attached(node, |attached| &attached.dangling)
            .is_empty()
    }

    /// The comments attached to `node` as dangling, with their printed forms.
    pub fn dangling(&self, node: Node<'a>) -> Vec<(Node<'a>, Doc)> {
        self.attached(node, |attached| &attached.dangling)
            .iter()
            .map(|&index| (self.comments.nodes[index], self.comment(index)))
            .collect()
    }

    /// The comments that trail `node`, with their printed forms.
    pub fn trailing(&self, node: Node<'a>) -> Vec<(Node<'a>, Doc)> {
        self.attached(node, |attached| &attached.trailing)
            .iter()
            .map(|&index| (self.comments.nodes[index], self.comment(index)))
            .collect()
    }

    /// The comments in `range`, whichever nodes they are attached to.
    pub fn comments_in(&self, range: Range<usize>) -> &[Node<'a>] {
        let starts = &self.comments.starts;
        let first = starts.partition_point(|&start| start < range.start);
        let last = starts.partition_point(|&start| start < range.end);
        &self.comments.nodes[first..last]
    }

    /// The comments that `node` has to print itself, each on its own line, without a line break
    /// at either end.
    pub fn dangling_comments(&self, node: Node<'a>) -> Doc {
        let indices = self.attached(node, |attached| &attached.dangling);
        self.comment_lines(
            indices
                .iter()
                .map(|&i| (self.comments.nodes[i], self.comment(i))),
        )
    }

    fn comment_lines(&self, comments: impl IntoIterator<Item = (Node<'a>, Doc)>) -> Doc {
        let mut parts = Vec::new();
        for (comment, doc) in comments {
            if !parts.is_empty() {
                parts.push(self.hard_line());
                if self.newlines_before(comment.start()) > 1 {
                    parts.push(self.hard_line());
                }
            }
            parts.push(doc);
            if !self.rules.is_block_comment(comment.text()) {
                parts.push(self.break_parent());
            }
        }
        self.concat(parts)
    }

    /// `nodes` on lines of their own, keeping at most one blank line between them.
    pub fn join_lines(&self, nodes: impl IntoIterator<Item = Node<'a>>) -> Doc {
        let mut parts = Vec::new();
        for node in nodes {
            if !parts.is_empty() {
                parts.push(self.hard_line());
                if self.blank_lines_before(node) > 0 {
                    parts.push(self.hard_line());
                }
            }
            parts.push(self.node(node));
        }
        self.concat(parts)
    }

    /// The blank lines in the source before `node` and its leading comments.
    pub fn blank_lines_before(&self, node: Node<'a>) -> usize {
        let start = self
            .attached(node, |attached| &attached.leading)
            .first()
            .map_or(node.start(), |&index| self.comments.starts[index]);
        self.newlines_before(start.min(node.start()))
            .saturating_sub(1)
    }

    fn attached(&self, node: Node<'a>, select: impl FnOnce(&Attached) -> &Vec<usize>) -> &[usize] {
        self.comments
            .attached
            .get(&node.index())
            .map_or(&[], |attached| select(attached))
    }

    /// The leading comments of `node` with the space or line break after each.
    pub fn leading_comments(&self, node: Node<'a>) -> Doc {
        let mut parts = Vec::new();
        for &index in self.attached(node, |attached| &attached.leading) {
            let comment = self.comments.nodes[index];
            parts.push(self.comment(index));
            if !self.comments.lines[index].ends {
                parts.push(self.space());
                continue;
            }
            parts.push(self.hard_line());
            let end = comment.start() + comment.text().trim_end().len();
            if self.newlines_after(end) > 1 {
                parts.push(self.hard_line());
            }
        }
        self.concat(parts)
    }

    /// The trailing comments of `node`, for callers that print its parts without
    /// [`Formatter::node`].
    pub fn trailing_comments(&self, node: Node<'a>) -> Doc {
        self.comments_after(&self.trailing(node))
    }

    /// The same for some of the comments that [`Self::trailing`] returns.
    pub fn comments_after(&self, comments: &[(Node<'a>, Doc)]) -> Doc {
        let mut parts = Vec::new();
        // After a comment that waits for the line break, the later ones have to wait too, and
        // after one that reaches it, they need a line of their own.
        let mut waiting = false;
        let mut line_ended = false;
        for &(comment, doc) in comments {
            let text = comment.text();
            let breaks = self
                .newlines_before(comment.start())
                .max(usize::from(line_ended));
            let separator = match breaks {
                0 => self.text(self.rules.comment_gap()),
                1 => self.hard_line(),
                _ => self.concat([self.hard_line(), self.hard_line()]),
            };
            let separated = self.concat([separator, doc]);
            let index = self.comments.starts.binary_search(&comment.start());
            let ends_line = breaks > 0
                || index.is_ok_and(|index| self.comments.lines[index].only_comments_follow)
                || text.contains('\n');
            line_ended = !self.rules.is_block_comment(text);
            if ends_line {
                parts.push(self.break_parent());
            }
            waiting |= ends_line;
            parts.push(if waiting {
                self.line_suffix(separated)
            } else {
                separated
            });
        }
        self.concat(parts)
    }

    fn comment(&self, index: usize) -> Doc {
        let text = self.comments.nodes[index].text().trim_end();
        let mut lines = text.lines().map(str::trim);
        let first = lines.next().unwrap_or_default();
        // The lines of a comment with a column of asterisks follow its indentation.
        let content = if text.contains('\n') && lines.clone().all(|line| line.starts_with('*')) {
            let rest = lines.map(|line| self.concat([self.space(), self.text(line)]));
            self.join(
                self.hard_line(),
                std::iter::once(self.text(first)).chain(rest),
            )
        } else {
            self.literal(self.rules.comment_text(text))
        };
        let content = if self.rules.starts_at_margin(text) {
            self.concat([self.margin(), content])
        } else {
            content
        };
        let content = if self.rules.is_block_comment(text) {
            content
        } else {
            self.concat([content, self.line_comment_end()])
        };
        self.comment_mark(index, content)
    }

    fn newlines_before(&self, offset: usize) -> usize {
        let before = &self.tree.source[..offset];
        count_newlines(before.chars().rev())
    }

    fn newlines_after(&self, offset: usize) -> usize {
        count_newlines(self.tree.source[offset..].chars())
    }
}

/// The line breaks in the whitespace that `text` starts with.
fn count_newlines(text: impl Iterator<Item = char>) -> usize {
    text.take_while(|c| c.is_whitespace())
        .filter(|&c| c == '\n')
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_end_of_an_attribute_list_readable_by_rdoc() {
        let source = include_str!("../../../../test/fixtures/oss/bundler-definition.rb");
        let output = format("ruby", source, None).unwrap().unwrap();
        assert!(output.contains(":gemfiles,\n      :sources\n    )"));
    }

    #[test]
    fn keeps_rdoc_attribute_paragraphs_separate_in_a_comment_only_class() {
        let source = include_str!("../../../../test/fixtures/oss/nokogiri-notation.rb");
        let output = format("ruby", source, None).unwrap().unwrap();
        assert!(output.contains("# The name for the element.\n\n      # :attr: public_id"));
        assert!(output.contains(
            "# The URI corresponding to the public identifier\n\n      # :attr: system_id"
        ));
    }

    #[test]
    fn keeps_a_comprehension_in_a_single_line_f_string_on_one_physical_line() {
        let source = include_str!("../../../../test/fixtures/oss/pytest-approx.py");
        let output = format("python", source, None).unwrap().unwrap();
        assert!(output.contains(r#"return f"approx({ ({k: self._approx_scalar(v) for k, v in self.expected.items()})!r})""#));
    }

    /// A formatter of JavaScript arrays with the bugs that `format_tree` has to catch.
    struct Arrays {
        drops_comments: bool,
        drops_elements: bool,
    }

    impl LanguageFormatter for Arrays {
        fn indent(&self) -> Indent {
            Indent::Spaces(2)
        }

        fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
            match node.kind() {
                "program" => f.join_lines(node.code_children()),
                "expression_statement" => {
                    let value = f.node(node.code_children().next().expect("it has a value"));
                    f.concat([value, f.text(";")])
                }
                "array" => {
                    let mut elements: Vec<Node> = node.code_children().collect();
                    if self.drops_elements {
                        elements.pop();
                    }
                    let separator = f.concat([f.text(","), f.line()]);
                    let elements = f.join(separator, elements.into_iter().map(|e| f.node(e)));
                    let body = f.indent(f.concat([f.soft_line(), elements]));
                    f.group(f.concat([f.text("["), body, f.soft_line(), f.text("]")]))
                }
                _ => f.text(node.text()),
            }
        }

        fn is_attachable(&self, node: Node) -> bool {
            node.is_named() && !node.is_extra() && !self.drops_comments
        }

        fn normalize<'a>(&self, node: Node<'a>) -> Normalized<'a> {
            match node.kind() {
                ";" => Normalized::Skip,
                _ => Normalized::Keep,
            }
        }
    }

    fn format_arrays(rules: &Arrays, source: &str) -> Result<String, Rejection> {
        with_syntax("javascript", source, |tree| {
            format_tree(rules, "javascript", tree, source)
        })
    }

    #[test]
    fn formats_a_grammar_tree_and_rejects_lost_comments_and_code() {
        let source = "// a\n[1,/* b */2];\n\n\n[ 3, // c\n4 ]; // d\n// e\n";
        let correct = Arrays {
            drops_comments: false,
            drops_elements: false,
        };
        let expected = "// a\n[1, /* b */ 2];\n\n[\n  3, // c\n  4\n]; // d\n// e\n";
        assert_eq!(format_arrays(&correct, source).as_deref(), Ok(expected));
        assert_eq!(format_arrays(&correct, expected).as_deref(), Ok(expected));

        let drops_comments = Arrays {
            drops_comments: true,
            ..correct
        };
        assert_eq!(
            format_arrays(&drops_comments, source),
            Err(Rejection::CommentsChanged)
        );
        let drops_elements = Arrays {
            drops_elements: true,
            ..correct
        };
        assert_eq!(
            format_arrays(&drops_elements, "[1, 2]\n"),
            Err(Rejection::CodeChanged)
        );
    }

    #[test]
    fn formats_styles_for_the_indentation_of_a_page() {
        let source = "\n.a{color:red;content:'x'}\n/* b */ .b{margin:0}\n";
        let expected = ".a {\n      color: red;\n      content: \"x\";\n    }\n    \
                        /* b */\n    .b {\n      margin: 0;\n    }";
        assert_eq!(
            format_embedded("css", source, 2).unwrap().as_deref(),
            Ok(expected)
        );

        let call = |length: usize| format!(".a {{\n  b: c(d, {});\n}}", "e".repeat(length));
        let widest = call(LINE_WIDTH - "  b: c(d, );".len());
        let is_whole = |levels| {
            let formatted = format_embedded("css", &widest, levels).unwrap().unwrap();
            formatted.contains("c(d, e")
        };
        assert!(is_whole(0));
        assert!(!is_whole(1));

        let style = "color:red;transition:a 1s,b 2s;font-family:'A B',c";
        assert_eq!(
            format_declarations(style, 0, true).as_deref(),
            Ok("color: red; transition: a 1s, b 2s; font-family: 'A B', c")
        );
        assert_eq!(
            format_declarations(style, 1, false).as_deref(),
            Ok("color: red;\n  transition:\n    a 1s,\n    b 2s;\n  font-family: 'A B', c;")
        );
        assert_eq!(
            format_declarations("color red", 0, true),
            Err(Rejection::SyntaxError)
        );
    }
}
