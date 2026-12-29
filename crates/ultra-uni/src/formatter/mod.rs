//! Formatters that lay code out by line width.
// code-gauge-allow-file fileNcss -- the syntax and comment operations share the formatter's node and document caches
//!
//! # Writing a formatter
//!
//! Start at [`format`] to see how each language reaches its formatter. [`resolve`] registers
//! implementations of [`LanguageFormatter`]. `json.rs` is a complete small example, and
//! `python.rs` shows a language with statements and operators. C, C++ and Go have separate
//! paths through [`format_tokens`] and [`format_prepared`].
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
//! 6. Keep one default layout. Compatibility profiles group choices that a project uses together.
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
//! - `layouts.rs` has the shapes that languages share, such as argument lists, chains of calls, and
//!   assignments. Use them, so that the same idea looks the same.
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
//! ## Go
//!
//! `go/` has a printer of its own, because the layout of Go depends on the line breaks of the source
//! and aligns columns. Its module documentation explains how it works.
//!
//! ## Code inside files of other languages
//!
//! [`format_fragment`] formats JavaScript or TypeScript, such as that of a `<script>` element or an
//! attribute, at an indentation. Statements are printed without a line break at the end, and an
//! expression without the parentheses that it could need as a statement.
//!
//! ## C and C++
//!
//! `c_family/` reads tokens instead of a tree, because no grammar can read what macros and
//! directives do to statements. Its module documentation explains how it works.
//!
//! ## C#
//!
//! Each preprocessor directive acts as a comment while the layouts of the active configurations
//! are built. A segment that would have different layouts in different configurations stays
//! as written. If the width-based layout fails validation, `format_configurations` in `lib.rs`
//! checks whitespace edits against all configurations.

mod c_family;
mod comments;
mod csharp;
mod css;
mod directives;
mod doc;
mod go;
mod graphql;
mod java;
mod javascript;
mod json;
mod layouts;
mod markdown;
mod markup;
mod nodes;
mod php;
mod printer;
mod python;
mod quotes;
mod regions;
mod ruby;
mod rust;
mod verify;
mod yaml;

use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    ops::{Deref, Range},
};

use tree_sitter::Tree;

use self::comments::{Attached, Comments};
pub use self::comments::{CommentContext, Placement, default_placement};
pub use self::doc::{Doc, Docs, GroupId, Indent};
use self::printer::Printed;
pub use self::quotes::{normalize_quotes, requote};
use self::regions::Region;
use crate::{
    parse,
    preprocessor::{self, Recovery},
    syntax::{Node, SyntaxTree, css::parse_declarations},
};

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    #[default]
    Default,
    Oxfmt,
}

impl Profile {
    fn line_width(self) -> usize {
        self.select(LINE_WIDTH, 120)
    }

    fn quote(self) -> char {
        self.select('"', '\'')
    }

    fn select<T>(self, default: T, oxfmt: T) -> T {
        match self {
            Self::Default => default,
            Self::Oxfmt => oxfmt,
        }
    }
}

fn resolve(language: &str, profile: Profile) -> Option<&'static dyn LanguageFormatter> {
    Some(match language {
        "css" | "less" => profile.select(
            &css::CSS,
            &css::Css {
                profile: Profile::Oxfmt,
                ..css::CSS
            },
        ),
        "scss" => profile.select(
            &css::SCSS,
            &css::Css {
                profile: Profile::Oxfmt,
                ..css::SCSS
            },
        ),
        "json" | "jsonc" => profile.select(
            &json::JSON,
            &json::Json {
                profile: Profile::Oxfmt,
                ..json::JSON
            },
        ),
        "json5" => profile.select(
            &json::JSON5,
            &json::Json {
                profile: Profile::Oxfmt,
                ..json::JSON5
            },
        ),
        "graphql" => profile.select(
            &graphql::Graphql(Profile::Default),
            &graphql::Graphql(Profile::Oxfmt),
        ),
        "java" => &java::Java,
        "csharp" => &csharp::CSharp { has_arms: false },
        "javascript" | "typescript" | "tsx" => javascript::standalone(language == "tsx", profile),
        "php" => &php::Php,
        "python" => &python::Python,
        "ruby" => &ruby::Ruby,
        _ => return None,
    })
}

/// The line width of languages without a convention of their own.
pub const LINE_WIDTH: usize = 100;

/// How deep [`Formatter::node`] can nest. The WebAssembly stack limits it.
pub const MAX_DEPTH: u32 = 500;

/// How often the output is formatted again, at most, if that changes it. A comment that moves can
/// end up where another rule places it.
const MAX_REPEATS: u32 = 4;

/// Stands for no document in less memory than an `Option`.
const UNPRINTED: Doc = Doc(u32::MAX);

const IGNORE_MARKERS: [&str; 3] = ["ultra-uni-ignore", "oxfmt-ignore", "prettier-ignore"];

pub trait LanguageFormatter: Sync {
    fn profile(&self) -> Profile {
        Profile::Default
    }

    fn line_width(&self) -> usize {
        self.profile().line_width()
    }

    fn wasm_node_limit(&self) -> usize {
        usize::MAX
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

    fn can_continue_after(&self, _comment: Node) -> bool {
        false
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

    /// Whether a comment can move to where another rule places it, so that the output has to be
    /// formatted again until it stays the same.
    fn moves_comments(&self) -> bool {
        false
    }

    /// Whether [`layouts::lines`] prints the parts of `node`.
    fn has_lines(&self, _node: Node) -> bool {
        false
    }

    /// Whether a comment before a node keeps the node as written.
    fn is_ignore_comment(&self, text: &str) -> bool {
        IGNORE_MARKERS.contains(&text.trim_matches(|c: char| "/*#<!->".contains(c) || c == ' '))
    }

    /// Whether a comment stays on the side of a node that `place_comment` chose, whatever other
    /// comments are there.
    fn keeps_place(&self, _comment: &str) -> bool {
        false
    }

    /// Whether the output can have commas after the last items of lists that the source lacks.
    fn adds_commas(&self) -> bool {
        true
    }

    /// Whether the grammar reads `node` as other code than the language does. The file is then not
    /// formatted, because the comparison of the trees cannot find what that breaks.
    fn is_misread(&self, _node: Node) -> bool {
        false
    }

    /// Whether the output has what is in `node` but not `node` itself, such as redundant
    /// parentheses. A layout may depend on them, so such an output is formatted once more.
    fn is_left_out(&self, _node: Node) -> bool {
        false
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

    /// Which nodes to leave as written on a second pass because a directive changed its scope.
    fn changed_coverage(&self, _before: &SyntaxTree, _after: &SyntaxTree) -> Vec<Preserved> {
        Vec::new()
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

    fn preserves_ending(&self, _root: Node) -> bool {
        false
    }

    /// Whether a CR before a LF in a literal belongs to its value. Formatters always see and
    /// print LF.
    fn keeps_crlf_in_literals(&self) -> bool {
        false
    }
}

/// A node that keeps its source text, optionally leaving a body inside it to format.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub struct Preserved {
    node: usize,
    body: Option<usize>,
}

pub enum Normalized<'a> {
    /// Compare its kind, its text, and its children.
    Keep,
    /// Compare its kind, this text instead of its own, and its children.
    KeepWith(Cow<'a, str>),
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
    IncompleteStatement,
    TooDeep,
    /// The output would take too much memory.
    TooLarge,
    /// The grammar reads some of it as other code.
    Misread,
    /// Mixed line endings, some of which are in literals that keep them.
    MixedLineEndings,
    /// The formatter would drop, repeat, or reorder comments.
    CommentsChanged,
    /// The language reads the source or the output differently than the grammar.
    Unsound,
    /// The output would not parse to the same code.
    CodeChanged,
    /// Formatting the output again would change it.
    Unstable,
}

/// Formats `source`, or returns `None` if `language` has no formatter of this kind. `tree` is the
/// tree of `source` if it is already known.
pub fn format(
    language: &str,
    source: &str,
    tree: Option<&Tree>,
) -> Option<Result<String, Rejection>> {
    format_tokens(language, source).or_else(|| format_tree(language, source, tree))
}

/// Like [`format`] for a language whose formatter reads a tree.
pub fn format_tree(
    language: &str,
    source: &str,
    tree: Option<&Tree>,
) -> Option<Result<String, Rejection>> {
    let directives = if let Some(tree) = tree.filter(|_| language == "csharp") {
        match preprocessor::read(source, language, tree.root_node(), Recovery::Fail) {
            Ok(directives) => directives,
            Err(error) => return Some(Err(Rejection::ParseFailed(error))),
        }
    } else {
        None
    };
    format_prepared(
        language,
        source,
        tree,
        directives.as_ref(),
        Profile::Default,
    )
}

pub(super) fn format_prepared(
    language: &str,
    source: &str,
    tree: Option<&Tree>,
    directives: Option<&preprocessor::Directives>,
    profile: Profile,
) -> Option<Result<String, Rejection>> {
    match language {
        "go" => Some(format_go(source, tree)),
        "html" | "vue" => Some(markup::format(language, source, tree, profile)),
        "markdown" => Some(markdown::format(source, profile)),
        "rust" => Some(rust::format(source, tree)),
        "yaml" => Some(yaml::format(source, profile.line_width())),
        _ => format_with_rules(language, source, tree, directives, profile),
    }
}

fn format_with_rules(
    language: &str,
    source: &str,
    tree: Option<&Tree>,
    directives: Option<&preprocessor::Directives>,
    profile: Profile,
) -> Option<Result<String, Rejection>> {
    let rules = resolve(language, profile)?;
    if language == "php"
        && let Some(cleaned) = php::keep_line_offsets(source, tree)
    {
        return Some(Ok(cleaned));
    }
    if tree.is_some_and(|tree| {
        layout_too_large(rules.wasm_node_limit(), tree.root_node().descendant_count())
    }) {
        return Some(Err(Rejection::TooLarge));
    }
    let (mark, text) = source
        .strip_prefix('\u{feff}')
        .map_or(("", source), |text| ("\u{feff}", text));
    let prepared = tree
        .filter(|_| mark.is_empty() && !text.contains("\r\n"))
        .map(|tree| (tree, directives));
    let result = format_text(rules, language, text, prepared);
    let result = result.and_then(|output| {
        if !output.is_draft {
            return Ok(output);
        }
        with_syntax(language, &output.text, |tree| {
            format_syntax(rules, language, tree)
        })
    });
    Some(result.and_then(|output| {
        let Output {
            text: mut formatted,
            has_multiline_literal,
            ..
        } = output;
        if has_multiline_literal && rules.keeps_crlf_in_literals() && text.contains("\r\n") {
            if text.matches("\r\n").count() < text.matches('\n').count() {
                return Err(Rejection::MixedLineEndings);
            }
            formatted = formatted.replace('\n', "\r\n");
        }
        if !mark.is_empty() {
            formatted.insert_str(0, mark);
        }
        Ok(formatted)
    }))
}

/// Removes a leading byte order mark and converts CRLF to LF, as `gofmt` does. Go discards
/// carriage returns in raw strings, but a lone CR in a double-quoted string is part of its value.
fn format_go(source: &str, tree: Option<&Tree>) -> Result<String, Rejection> {
    if tree.is_some_and(|tree| {
        layout_too_large(go::WASM_NODE_LIMIT, tree.root_node().descendant_count())
    }) {
        return Err(Rejection::TooLarge);
    }
    let reparse = |text: &str, check: &mut dyn FnMut(&SyntaxTree) -> Result<(), Rejection>| {
        with_syntax("go", text, check)
    };
    if let Some(tree) = tree
        && !source.starts_with('\u{feff}')
        && !source.contains("\r\n")
    {
        return go::format(&SyntaxTree::from_tree_sitter(source, tree), &reparse);
    }
    let text = source.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    with_syntax("go", &text, |tree| go::format(tree, &reparse))
}

fn format_text(
    rules: &dyn LanguageFormatter,
    language: &str,
    original: &str,
    prepared: Option<(&Tree, Option<&preprocessor::Directives>)>,
) -> Result<Output, Rejection> {
    let normalized;
    let source = if prepared.is_none() && original.contains("\r\n") {
        normalized = original.replace("\r\n", "\n");
        &normalized
    } else {
        original
    };
    let parsed;
    let scanned;
    let (tree, directives) = match prepared {
        Some(prepared) => prepared,
        None if language == "csharp" => {
            parsed = parse::parse(language, source)
                .map_err(Rejection::ParseFailed)?
                .1
                .ok_or(Rejection::SyntaxError)?;
            scanned = preprocessor::read(source, language, parsed.root_node(), Recovery::Fail)
                .map_err(Rejection::ParseFailed)?;
            (&parsed, scanned.as_ref())
        }
        None => {
            return with_syntax(language, source, |tree| {
                let printed = format_syntax(rules, language, tree)?;
                restore_data(rules, tree, original, printed)
            });
        }
    };
    if language == "csharp"
        && let Some(result) = csharp::directives::format(source, tree, directives)
    {
        return result;
    }
    parse::with_tree(language, source, tree, |tree| {
        format_syntax(rules, language, tree)
    })
}

/// Like [`format`] for a language whose formatter reads tokens instead of a tree, or `None` for any
/// other language.
pub fn format_tokens(language: &str, source: &str) -> Option<Result<String, Rejection>> {
    if !matches!(language, "c" | "cpp") {
        return None;
    }
    let errors_of = |text: &str| match parse::parse(language, text) {
        Ok((_, Some(tree))) => c_family::syntax_error_ranges(&tree),
        _ => std::iter::once(0..text.len()).collect(),
    };
    let configurations = |text: &str| configurations(language, text);
    Some(c_family::format(
        source,
        language == "cpp",
        configurations,
        errors_of,
    ))
}

/// What each of a covering set of preprocessor configurations hides in `source`.
fn configurations(language: &str, source: &str) -> Option<Vec<Vec<Range<usize>>>> {
    let (_, tree) = parse::parse(language, source).ok()?;
    let root = tree.as_ref()?.root_node();
    let directives = preprocessor::read(source, language, root, Recovery::Fail).ok()??;
    let selections = directives.coverage().ok()?.selections;
    let hidden = selections
        .iter()
        .map(|selection| directives.excluded(selection));
    Some(hidden.collect())
}

/// Formats a file that is a part of another one, such as the content of a `<style>` element, as
/// [`format`] does. Its lines are indented by `levels` and leave room for that, except that the
/// first one has no indentation and the last one no line break.
pub fn format_embedded(
    language: &str,
    source: &str,
    levels: usize,
    profile: Profile,
) -> Option<Result<String, Rejection>> {
    let rules = resolve(language, profile)?;
    let normalized = source.replace("\r\n", "\n");
    Some(format_twice(&normalized, |source| {
        with_syntax(language, source, |tree| {
            format_part(rules, tree, tree.root(), levels, |text, check| {
                with_syntax(language, text, check)
            })
        })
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
    let output = format_part(&rules, &tree, tree.root(), levels, |text, check| {
        check(&parse_declarations(text))
    })?;
    Ok(output.text.trim().to_owned())
}

/// JavaScript or TypeScript inside a file of another language.
#[derive(Clone, Copy)]
pub struct Fragment {
    pub kind: FragmentKind,
    /// As for [`format_embedded`].
    pub levels: usize,
    /// Whether it is between double quotes, so its strings have single quotes.
    pub in_attribute: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FragmentKind {
    Statements,
    Expression,
}

/// Formats the code of an attribute or of an interpolation, whose lines are as those of
/// [`format_embedded`].
pub fn format_fragment(
    language: &str,
    source: &str,
    fragment: Fragment,
) -> Result<String, Rejection> {
    let rules = javascript::JavaScript {
        tsx: language == "tsx",
        in_attribute: fragment.in_attribute,
        profile: Profile::Default,
    };
    // The line break ends a comment at the end.
    let wrap = |source: &str| match fragment.kind {
        FragmentKind::Statements => source.to_owned(),
        FragmentKind::Expression => format!("switch ({source}\n) {{}}"),
    };
    format_twice(&source.replace("\r\n", "\n"), |source| {
        with_syntax(language, &wrap(source), |tree| {
            if !tree.is_formattable() {
                return Err(Rejection::SyntaxError);
            }
            let root = match fragment.kind {
                FragmentKind::Statements => tree.root(),
                FragmentKind::Expression => {
                    javascript::wrapped_expression(tree.root()).ok_or(Rejection::SyntaxError)?
                }
            };
            format_part(&rules, tree, root, fragment.levels, |text, check| {
                with_syntax(language, &wrap(text), check)
            })
        })
    })
}

/// The trimmed output of `run`, which gets a draft once more.
fn format_twice(
    source: &str,
    run: impl Fn(&str) -> Result<Output, Rejection>,
) -> Result<String, Rejection> {
    let mut output = run(source)?;
    if output.is_draft {
        output = run(output.text.trim())?;
    }
    Ok(output.text.trim().to_owned())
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

struct Output {
    text: String,
    has_multiline_literal: bool,
    /// Whether it has to be formatted once more. See [`LanguageFormatter::is_left_out`].
    is_draft: bool,
}

fn format_syntax(
    rules: &dyn LanguageFormatter,
    language: &str,
    tree: &SyntaxTree,
) -> Result<Output, Rejection> {
    format_part(rules, tree, tree.root(), 0, |text, check| {
        with_syntax(language, text, check)
    })
}

fn restore_data(
    rules: &dyn LanguageFormatter,
    tree: &SyntaxTree,
    original: &str,
    mut printed: Output,
) -> Result<Output, Rejection> {
    if !printed.has_multiline_literal || tree.source.len() == original.len() {
        return Ok(printed);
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
    }
    Ok(printed)
}

/// Prints `root`, which has all comments of `tree` in it, with its lines after the first one
/// indented by `levels`, and checks the result with `reparse`, which runs a check on the tree of a
/// text.
fn format_part<'t>(
    rules: &dyn LanguageFormatter,
    tree: &'t SyntaxTree<'t>,
    root: Node<'t>,
    levels: usize,
    reparse: impl Fn(
        &str,
        &mut dyn FnMut(&SyntaxTree) -> Result<(), Rejection>,
    ) -> Result<(), Rejection>,
) -> Result<Output, Rejection> {
    if !tree.is_formattable() {
        return Err(Rejection::SyntaxError);
    }
    if !rules.is_sound(tree, false) {
        return Err(Rejection::Unsound);
    }
    let print = |keep: &[Preserved]| print_node(rules, tree, root, levels, keep);
    let printed = print(&[])?;
    if root.index() == 0 && printed.text == tree.source {
        return rules
            .is_sound(tree, true)
            .then(|| Output::new(printed, false))
            .ok_or(Rejection::Unsound);
    }
    // The second pass of a draft can read the tree that the safety check needs anyway, but in a
    // Worker a large file leaves no memory for a layout beside two trees.
    let has_omissions = leaves_out(rules, tree, root);
    let checks_draft = has_omissions
        && levels == 0
        && root.index() == 0
        && tree.len() <= rules.wasm_node_limit() / 4;
    let check = |text: &str| {
        let mut next = None;
        let mut moved = Vec::new();
        reparse(text, &mut |after| {
            verify::check(rules, tree, after)?;
            moved = rules.changed_coverage(tree, after);
            if (rules.moves_comments() || checks_draft) && moved.is_empty() {
                next = print_node(rules, after, after.root(), levels, &[]).ok();
            }
            Ok(())
        })?;
        Ok((next, moved))
    };
    let (mut printed, next) = preserve_directives(printed, print, &check)?;
    let stable = checks_draft && next.as_ref().is_some_and(|it| it.text == printed.text);
    if rules.moves_comments() {
        printed = settle_comments(printed, next, check);
    }
    let is_draft = has_omissions && !stable && printed.text != tree.source;
    Ok(Output::new(printed, is_draft))
}

fn preserve_directives(
    printed: Printed,
    print: impl Fn(&[Preserved]) -> Result<Printed, Rejection>,
    check: impl Fn(&str) -> Result<(Option<Printed>, Vec<Preserved>), Rejection>,
) -> Result<(Printed, Option<Printed>), Rejection> {
    let (next, moved) = check(&printed.text)?;
    if moved.is_empty() {
        return Ok((printed, next));
    }
    let retry = print(&moved)?;
    let (next, remaining) = check(&retry.text)?;
    if !remaining.is_empty() {
        return Err(Rejection::CommentsChanged);
    }
    Ok((retry, next))
}

fn settle_comments(
    mut printed: Printed,
    mut next: Option<Printed>,
    check: impl Fn(&str) -> Result<(Option<Printed>, Vec<Preserved>), Rejection>,
) -> Printed {
    for _ in 0..MAX_REPEATS {
        let Some(changed) = next.filter(|next| next.text != printed.text) else {
            break;
        };
        // What the last pass made is right, even if this one is not.
        let Ok((after_changed, remaining)) = check(&changed.text) else {
            break;
        };
        if !remaining.is_empty() {
            break;
        }
        printed = changed;
        next = after_changed;
    }
    printed
}

impl Output {
    fn new(printed: Printed, is_draft: bool) -> Self {
        Self {
            is_draft,
            text: printed.text,
            has_multiline_literal: printed.has_multiline_literal,
        }
    }
}

/// Whether the output lacks a node in `root`. See [`LanguageFormatter::is_left_out`].
fn leaves_out(rules: &dyn LanguageFormatter, tree: &SyntaxTree, root: Node) -> bool {
    tree.nodes()
        .any(|node| node.index() > root.index() && rules.is_left_out(node))
}

fn print_node<'t>(
    rules: &dyn LanguageFormatter,
    tree: &'t SyntaxTree<'t>,
    node: Node<'t>,
    levels: usize,
    keep: &[Preserved],
) -> Result<Printed, Rejection> {
    if layout_too_large(rules.wasm_node_limit(), tree.len()) {
        return Err(Rejection::TooLarge);
    }
    if tree.nodes().any(|node| rules.is_misread(node)) {
        return Err(Rejection::Misread);
    }
    let comments = Comments::new(rules, tree);
    let formatter = Formatter {
        docs: Docs::new(),
        regions: regions::regions(rules, &comments.nodes),
        comments,
        keep,
        tree,
        rules,
        depth: Cell::new(0),
        too_deep: Cell::new(false),
        is_old: rules.is_old(tree),
        printed: RefCell::new(vec![UNPRINTED; tree.len()]),
    };
    let mut root = formatter.node(node);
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
    if !printed.text.is_empty()
        && !printed.text.ends_with('\n')
        && !rules.preserves_ending(node)
        && rules.data(tree).is_none()
    {
        printed.text.push('\n');
    }
    Ok(printed)
}

fn layout_too_large(limit: usize, nodes: usize) -> bool {
    cfg!(target_arch = "wasm32") && nodes > limit
}

/// The state of formatting one file. It derefs to [`Docs`] for the document builders.
pub struct Formatter<'a> {
    docs: Docs<'a>,
    tree: &'a SyntaxTree<'a>,
    comments: Comments<'a>,
    keep: &'a [Preserved],
    regions: Vec<Region<'a>>,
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

    pub fn adds_commas(&self) -> bool {
        self.rules.adds_commas()
    }

    /// `node` with its leading and trailing comments.
    pub fn node(&self, node: Node<'a>) -> Doc {
        if self.is_ignored(node) {
            return self.as_written(node, node);
        }
        let content = self.content(node, false);
        if self.has_leading_comments(node) {
            self.prepend(self.leading_comments(node), content)
        } else {
            content
        }
    }

    /// For callers that print [`Formatter::leading_comments`] elsewhere, such as outside a fill.
    pub fn node_without_leading_comments(&self, node: Node<'a>) -> Doc {
        self.content(node, self.is_ignored(node))
    }

    fn content(&self, node: Node<'a>, ignored: bool) -> Doc {
        let printed = self.printed.borrow()[node.index()];
        if printed != UNPRINTED {
            return printed;
        }
        let content = self.nested(|| {
            if ignored {
                self.verbatim(node.range())
            } else if let Ok(index) = self
                .keep
                .binary_search_by_key(&node.index(), |part| part.node)
            {
                self.preserved(node, &self.keep[index])
            } else {
                self.rules.format_node(self, node)
            }
        });
        let doc = if self.has_trailing_comments(node) {
            self.concat_with_head([content, self.trailing_comments(node)], self.head(content))
        } else {
            content
        };
        self.printed.borrow_mut()[node.index()] = doc;
        doc
    }

    fn preserved(&self, node: Node<'a>, keep: &Preserved) -> Doc {
        // An unterminated statement can include the comment that we print after it.
        let end = self
            .attached(node, |a| &a.trailing)
            .first()
            .map_or(node.end(), |&index| {
                self.comments.nodes[index]
                    .start()
                    .clamp(node.start(), node.end())
            });
        let text = self.source()[node.start()..end].trim_end();
        let end = node.start() + text.len();
        if let Some(index) = keep.body {
            let body = self.tree.node(index);
            // A compact empty body would move its closing brace to the protected line.
            if body.end() <= end
                && !self.has_leading_comments(body)
                && !self.has_trailing_comments(body)
                && self.forces_break(self.node(body))
            {
                let mut parts = vec![self.verbatim(node.start()..body.start()), self.node(body)];
                let mut last = body;
                while let Some(next) = last.next_sibling()
                    && next.end() <= end
                    && next.is_named()
                    && !next.is_extra()
                    && !self.has_leading_comments(next)
                    && !self.has_trailing_comments(next)
                {
                    parts.extend([self.space(), self.node(next)]);
                    last = next;
                }
                parts.push(self.verbatim(last.end()..end));
                return self.concat(parts);
            }
        }
        self.verbatim(node.start()..end)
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
        self.source_range(range, false)
    }

    fn source_range(&self, range: Range<usize>, keep_indent: bool) -> Doc {
        let breaks = self.tree.source[range.clone()].contains('\n');
        self.docs.source_range(range, breaks, keep_indent)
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
            .any(|&index| self.is_ignore_comment(self.comments.nodes[index]))
    }

    pub fn is_ignore_comment(&self, comment: Node) -> bool {
        self.rules.is_ignore_comment(comment.text())
    }

    /// Whether markers exclude a part of `node` that has no block of its own.
    pub fn is_excluded(&self, node: Node<'a>) -> bool {
        self.regions
            .iter()
            .any(|region| region.touches(node) && !region.is_in_block(self.rules, node))
    }

    /// Whether markers exclude the code between two nodes.
    pub fn are_joined(&self, before: Node<'a>, after: Node<'a>) -> bool {
        self.regions
            .iter()
            .any(|region| region.joins(before, after))
    }

    /// The source text from `first` to `last` with the comments around it.
    pub fn as_written(&self, first: Node<'a>, last: Node<'a>) -> Doc {
        let leading = self.attached(first, |attached| &attached.leading);
        // The last statement of a case, for example, can have the comments after the case.
        let last_parts = std::iter::successors(Some(last), |part| part.code_children().last())
            .collect::<Vec<_>>();
        let trailing = last_parts.iter().rev().flat_map(|part| {
            self.attached(*part, |attached| &attached.trailing)
                .iter()
                .map(|&index| (self.comments.nodes[index], self.comment(index)))
        });
        // The text has the other ones.
        let before = leading.partition_point(|&index| self.comments.starts[index] < first.start());
        let after = trailing.filter(|(comment, _)| comment.start() >= last.end());
        let keep_indent = self
            .regions
            .iter()
            .any(|region| region.contains_start(first));
        self.concat([
            self.comments_before(&leading[..before]),
            self.source_range(first.start()..last.end(), keep_indent),
            self.comments_after(&after.collect::<Vec<_>>()),
        ])
    }

    pub fn has_leading_comments(&self, node: Node<'a>) -> bool {
        !self.attached(node, |attached| &attached.leading).is_empty()
    }

    pub fn has_trailing_comments(&self, node: Node<'a>) -> bool {
        !self
            .attached(node, |attached| &attached.trailing)
            .is_empty()
    }

    pub fn last_leading_comment(&self, node: Node<'a>) -> Option<Node<'a>> {
        self.attached(node, |attached| &attached.leading)
            .last()
            .map(|&index| self.comments.nodes[index])
    }

    /// Whether the leading comments of `node` put it on a line of its own.
    pub fn has_comment_line_before(&self, node: Node<'a>) -> bool {
        self.attached(node, |attached| &attached.leading)
            .iter()
            .any(|&index| self.comments.lines[index].ends)
    }

    /// Whether a comment after `node` ends its line.
    pub fn has_comment_line_after(&self, node: Node<'a>) -> bool {
        self.attached(node, |attached| &attached.trailing)
            .iter()
            .any(|&index| self.comments.lines[index].ends)
    }

    pub fn has_dangling_comments(&self, node: Node<'a>) -> bool {
        !self
            .attached(node, |attached| &attached.dangling)
            .is_empty()
    }

    /// The comments attached to `node` as dangling, with their printed forms.
    pub fn dangling(&self, node: Node<'a>) -> Vec<(Node<'a>, Doc)> {
        self.printed_comments(node, |attached| &attached.dangling)
    }

    /// The comments that trail `node`, with their printed forms.
    pub fn trailing(&self, node: Node<'a>) -> Vec<(Node<'a>, Doc)> {
        self.printed_comments(node, |attached| &attached.trailing)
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
        self.comment_lines(self.dangling(node))
    }

    /// The dangling comments of `node` that are on the line of its opening bracket, each after a
    /// space, and the others as [`Formatter::dangling_comments`] prints them, if there are any.
    pub fn bracket_comments(&self, node: Node<'a>) -> (Doc, Option<Doc>) {
        let comments = self.attached(node, |attached| &attached.dangling);
        let mut line_ended = false;
        let count = comments
            .iter()
            .take_while(|&&index| {
                let is_beside =
                    !line_ended && self.newlines_before(self.comments.starts[index]) == 0;
                line_ended = !self
                    .rules
                    .is_block_comment(self.comments.nodes[index].text());
                is_beside
            })
            .count();
        let (beside, below) = comments.split_at(count);
        let beside = beside.iter().flat_map(|&index| {
            let is_block = self
                .rules
                .is_block_comment(self.comments.nodes[index].text());
            let end = if is_block {
                self.empty()
            } else {
                self.break_parent()
            };
            let comment = self.concat([self.space(), self.comment(index)]);
            [self.line_suffix(comment), end]
        });
        let beside = std::iter::once(self.line_suffix_boundary()).chain(beside);
        let beside = self.concat(beside.collect::<Vec<_>>());
        let below = (!below.is_empty()).then(|| {
            self.comment_lines(
                below
                    .iter()
                    .map(|&index| (self.comments.nodes[index], self.comment(index))),
            )
        });
        (beside, below)
    }

    fn comment_lines(&self, comments: impl IntoIterator<Item = (Node<'a>, Doc)>) -> Doc {
        let mut parts = Vec::new();
        for (comment, doc) in comments {
            if !parts.is_empty() {
                parts.push(self.line_gap(self.newlines_before(comment.start()) > 1));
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
        let start = self.start_with_comments(node);
        let before = self.tree.source[..start].trim_end_matches([' ', '\t']);
        // In a style without semicolons, `;(a)` has one at the start of its line.
        let start = match before.strip_suffix(';') {
            Some(line) if line.trim_end_matches([' ', '\t']).ends_with('\n') => line.len(),
            _ => start,
        };
        self.newlines_before(start).saturating_sub(1)
    }

    /// Where `node` or the first of its leading comments starts.
    pub fn start_with_comments(&self, node: Node<'a>) -> usize {
        self.attached(node, |attached| &attached.leading)
            .first()
            .map_or(node.start(), |&index| self.comments.starts[index])
            .min(node.start())
    }

    fn attached(&self, node: Node<'a>, select: impl FnOnce(&Attached) -> &Vec<usize>) -> &[usize] {
        self.comments
            .attached(node.index())
            .map_or(&[], |attached| select(attached))
    }

    fn printed_comments(
        &self,
        node: Node<'a>,
        select: impl FnOnce(&Attached) -> &Vec<usize>,
    ) -> Vec<(Node<'a>, Doc)> {
        self.attached(node, select)
            .iter()
            .map(|&index| (self.comments.nodes[index], self.comment(index)))
            .collect()
    }

    /// The leading comments of `node` with the space or line break after each.
    pub fn leading_comments(&self, node: Node<'a>) -> Doc {
        self.comments_before(self.attached(node, |attached| &attached.leading))
    }

    fn comments_before(&self, leading: &[usize]) -> Doc {
        let mut parts = Vec::new();
        for &index in leading {
            let comment = self.comments.nodes[index];
            if self.rules.keeps_place(comment.text()) {
                parts.push(self.fresh_line());
            }
            parts.push(self.comment(index));
            if !self.comments.lines[index].ends {
                parts.push(self.space());
                continue;
            }
            let end = comment.start() + comment.text().trim_end().len();
            parts.push(self.line_gap(self.newlines_after(end) > 1));
        }
        self.concat(parts)
    }

    /// The leading comments of `node` after what is before it, without a line break at the end.
    pub fn comments_beside(&self, node: Node<'a>) -> Doc {
        self.comments_after(&self.printed_comments(node, |attached| &attached.leading))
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
            if self.rules.keeps_place(text) {
                parts.extend([self.fresh_line(), doc]);
                line_ended = true;
                continue;
            }
            let breaks = self
                .newlines_before(comment.start())
                .max(usize::from(line_ended));
            let separated = self.concat([self.comment_separator(breaks), doc]);
            let index = self.comments.starts.binary_search(&comment.start());
            let line = index.ok().map(|index| &self.comments.lines[index]);
            let ends_line = breaks > 0
                || line.is_some_and(|line| line.only_comments_follow)
                    && !self.rules.can_continue_after(comment)
                || text.contains('\n');
            line_ended = !self.rules.is_block_comment(text);
            // Before a part that the layout can move to the next line, the comment ends its line only
            // if the layout breaks there, so it has to look the same either way.
            let waits = ends_line
                && (breaks > 0
                    || line_ended
                    || !line.is_some_and(|line| line.is_inside_expression));
            if waits {
                parts.push(self.break_parent());
            }
            if waits && !waiting {
                // Two line comments on one line would become one.
                parts.push(self.line_suffix_boundary());
            }
            waiting |= waits;
            parts.push(if waiting {
                self.line_suffix(separated)
            } else {
                separated
            });
        }
        self.concat(parts)
    }

    fn comment_separator(&self, breaks: usize) -> Doc {
        match breaks {
            0 => self.text(self.rules.comment_gap()),
            _ => self.line_gap(breaks > 1),
        }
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

    fn line_gap(&self, has_blank_line: bool) -> Doc {
        if has_blank_line {
            self.concat([self.hard_line(), self.hard_line()])
        } else {
            self.hard_line()
        }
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
    fn reuses_the_tree_for_an_unchanged_layout() {
        let expected = "const data = [1, 2];\n";
        let rules = resolve("typescript", Profile::Default).unwrap();
        let printed = with_syntax("typescript", expected, |tree| {
            format_part(rules, tree, tree.root(), 0, |_, _| {
                panic!("unchanged code was parsed twice")
            })
        })
        .unwrap();
        assert_eq!(printed.text, expected);
        assert!(!printed.is_draft);
    }

    #[test]
    fn wraps_property_access_only_when_it_overflows_the_last_line() {
        let calls = include_str!("../../../../test/fixtures/oss/craft-ghPages.ts");
        let import = include_str!("../../../../test/fixtures/oss/babylon-flowGraphBlockFactory.ts");
        let layout = |source| format("typescript", source, None).unwrap().unwrap();
        let output = layout(calls);
        assert!(output.contains("per_page: 1,\n            })).data;"));
        assert!(output.contains("deployment_id: deploymentId,\n            })).data;"));
        assert!(
            layout(import).contains(
                "flowGraphPlayAnimationBlock\"))\n          .FlowGraphPlayAnimationBlock;"
            )
        );
    }

    #[test]
    fn formats_typescript_constructor_types_and_construct_signatures() {
        let source =
            include_str!("../../../../test/fixtures/oss/definitely-typed-react-index.d.ts");
        let output = format("typescript", source, None).unwrap().unwrap();
        assert!(output.contains("new (props: P, context: any) => Component<any, any>"));
        assert!(output.contains("new (props: any, context: any): Component<any>"));
        assert!(output.contains("abstract new (args: any) => any"));
    }

    #[test]
    fn keeps_the_first_line_of_a_heredoc_after_a_ruby_line_comment() {
        let source = include_str!("../../../../test/fixtures/oss/sinatra-show_exceptions.rb");
        let output = format("ruby", source, None).unwrap().unwrap();
        assert!(output.contains("<<-HTML # :nodoc:\n<!DOCTYPE html>"));
    }

    #[test]
    fn keeps_then_after_an_endless_range_in_an_expanded_when_clause() {
        let source = include_str!("../../../../test/fixtures/oss/rails-enumerable.rb");
        let output = format("ruby", source, None).unwrap().unwrap();
        assert!(output.contains("when 2.. then\n      raise"));
    }

    #[test]
    fn keeps_rdoc_comments_with_their_class_or_method_after_a_superclass_call() {
        for (source, expected) in [
            (
                include_str!("../../../../test/fixtures/oss/rbs-prototype.rb"),
                "Struct.new(:module_function, :singleton, :namespace, :in_def, keyword_init: true)\n        # @implements Context",
            ),
            (
                include_str!("../../../../test/fixtures/oss/net-imap-vanished_data.rb"),
                "Data.define(:uids, :earlier)\n\n      # Returns a new VanishedData object.",
            ),
        ] {
            let output = format("ruby", source, None).unwrap().unwrap();
            assert!(output.contains(expected), "{expected}");
        }
    }

    #[test]
    fn keeps_explicit_empty_parameters_on_endless_methods_for_rdoc() {
        let source = include_str!("../../../../test/fixtures/oss/repl-types.rb");
        let output = format("ruby", source, None).unwrap().unwrap();
        assert!(output.contains("def transform() = yield(self)"));
        assert!(output.contains("def methods() = @module_or_class.methods"));
    }

    #[test]
    fn keeps_rdoc_next_to_a_conditional_method_definition() {
        let source = include_str!("../../../../test/fixtures/oss/securerandom.rb");
        let output = format("ruby", source, None).unwrap().unwrap();
        assert!(output.contains("after dropping to support Ruby 3.2\n    def alphanumeric("));
    }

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
            format_syntax(rules, "javascript", tree)
        })
        .map(|output| output.text)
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
    fn keeps_tuple_operands_in_python_arithmetic_grouped() {
        let source = include_str!("../../../../test/fixtures/oss/django-fields-json.py");
        let output = format("python", source, None).unwrap().unwrap();
        assert!(output.contains("template % ((sql, json_path) * 2)"));
    }

    #[test]
    fn formats_python_type_aliases_with_comments() {
        let source = include_str!("../../../../test/fixtures/oss/numpy-char_codes.py");
        let output = format("python", source, None).unwrap().unwrap();
        assert!(output.contains("_Float16Codes, _Float32Codes, _Float64Codes, _LongDoubleCodes"));
        let protected_alias = source
            .lines()
            .skip(63)
            .take(6)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(output.contains(&protected_alias));
    }

    #[test]
    fn keeps_go_conditions_with_named_composite_literals_parenthesized() {
        let source = include_str!("../../../../test/fixtures/oss/gonum-io.go");
        let output = format("go", source, None).unwrap().unwrap();
        assert!(output.contains("if (header != storage{"));
    }

    #[test]
    fn formats_calls_with_multiple_go_type_arguments() {
        let source = include_str!("../../../../test/fixtures/oss/lazygit-diff_paths.go");
        let output = format("go", source, None).unwrap().unwrap();
        assert!(output.contains("filesInDir[T, PT]("));
    }

    #[test]
    fn formats_fragments_at_an_indentation() {
        let format = |kind, in_attribute, source: &str| {
            let fragment = Fragment {
                kind,
                levels: 4,
                in_attribute,
            };
            format_fragment("javascript", source, fragment)
        };
        assert_eq!(
            format(FragmentKind::Statements, false, "if(a){b(`\n`)}\n\nc()").as_deref(),
            Ok("if (a) {\n          b(`\n`);\n        }\n\n        c();")
        );
        let expression = |source: &str| format(FragmentKind::Expression, true, source);
        assert_eq!(
            expression("{a:'b',\"c-d\":(e)} // f").as_deref(),
            Ok("{ a: 'b', 'c-d': e } // f")
        );
        let assignment = include_str!("../../../../test/fixtures/oss/visibilityjs-index.js");
        assert_eq!(expression(assignment).as_deref(), Ok(assignment.trim()));
        assert_eq!(expression("a), (b"), Err(Rejection::SyntaxError));
        assert_eq!(expression("a) + (b"), Err(Rejection::SyntaxError));
        assert_eq!(expression("a; b"), Err(Rejection::SyntaxError));
    }

    #[test]
    fn formats_styles_for_the_indentation_of_a_page() {
        let source = "\n.a{color:red;content:'x'}\n/* b */ .b{margin:0}\n";
        let expected = ".a {\n      color: red;\n      content: \"x\";\n    }\n    \
                        /* b */\n    .b {\n      margin: 0;\n    }";
        assert_eq!(
            format_embedded("css", source, 2, Profile::Default)
                .unwrap()
                .as_deref(),
            Ok(expected)
        );

        let call = |length: usize| format!(".a {{\n  b: c(d, {});\n}}", "e".repeat(length));
        let widest = call(LINE_WIDTH - "  b: c(d, );".len());
        let is_whole = |levels| {
            let formatted = format_embedded("css", &widest, levels, Profile::Default)
                .unwrap()
                .unwrap();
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
