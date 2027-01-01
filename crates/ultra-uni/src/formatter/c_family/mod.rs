//! Lays out C and C++.
//!
//! It works on tokens instead of a syntax tree, unlike the other formatters: no grammar can read
//! code whose macros or conditional directives leave out or repeat parts of a statement, and such
//! code is common. The parser accepts anything whose brackets match, prints every token once and
//! in order, and only chooses the whitespace between them.
//!
//! Each pass over the file lays out the code that it sees (`conditionals.rs`), and records the
//! whitespace before each token. The first pass that sees a token decides. The output is written
//! from those records, so directives and the tokens around them cannot mix.

mod conditionals;
mod control;
mod directives;
mod errors;
mod expressions;
mod lexer;
mod lists;
mod names;
mod output;
mod parser;
mod view;

use std::{borrow::Cow, ops::Range};

pub use self::errors::syntax_error_ranges;
use self::{
    lexer::{Dialect, Kind, Token},
    names::Names,
    output::{Gap, record},
    parser::Parser,
    view::View,
};
use super::{Indent, LINE_WIDTH, Rejection, doc::Docs, printer};

/// Two spaces, as in the most used styles of clang-format.
const INDENT: Indent = Indent::Spaces(2);
const WIDTH: usize = LINE_WIDTH;

/// The text that each of a set of configurations hides, together showing every arm that any
/// configuration can activate.
pub type Configurations = Vec<Vec<std::ops::Range<usize>>>;

/// Formats the whole file `source`. `configurations` finds those of a text, and is called only
/// for a file whose conditional directives depend on each other for the brackets to match.
/// `errors_of` finds the syntax errors of the grammar, and is called only for code that looks broken.
pub fn format(
    source: &str,
    cpp: bool,
    configurations: impl FnOnce(&str) -> Option<Configurations>,
    errors_of: impl Fn(&str) -> Vec<Range<usize>>,
) -> Result<String, Rejection> {
    let (mark, text) = match source.strip_prefix('\u{feff}') {
        Some(text) => ("\u{feff}", text),
        None => ("", source),
    };
    let normalized = text.replace("\r\n", "\n");
    let tokens = read(&normalized, cpp)?;
    let formatted =
        layout(&normalized, &tokens, cpp, configurations, errors_of).map_err(|rejection| {
            match rejection {
                Rejection::IncompleteStatement((range, message)) => {
                    let original = |offset| mark.len() + before_normalization(text, offset);
                    let range = original(range.start)..original(range.end);
                    Rejection::IncompleteStatement((range, message))
                }
                rejection => rejection,
            }
        })?;
    if !same_code(&normalized, &tokens, &formatted, cpp)? {
        return Err(Rejection::CodeChanged);
    }
    if !has_carriage_returns_in_text(text, &normalized, &tokens) {
        return Ok(format!("{mark}{formatted}"));
    }
    if text.matches('\n').count() > text.matches("\r\n").count() {
        return Err(Rejection::MixedLineEndings);
    }
    Ok(format!("{mark}{}", formatted.replace('\n', "\r\n")))
}

/// The place in `text` of an offset of the text with LF instead of CRLF.
fn before_normalization(text: &str, offset: usize) -> usize {
    let endings = text.match_indices("\r\n").enumerate();
    offset
        + endings
            .take_while(|(removed, (at, _))| at - removed < offset)
            .count()
}

/// Whether a string literal spans lines that end with CRLF, which some compilers keep in it.
fn has_carriage_returns_in_text(text: &str, normalized: &str, tokens: &[Token]) -> bool {
    if !text.contains("\r\n") {
        return false;
    }
    let endings: Vec<bool> = text.split('\n').map(|line| line.ends_with('\r')).collect();
    let (mut line, mut position) = (0, 0);
    tokens
        .iter()
        .filter(|token| token.kind == Kind::Text && token.text(normalized).contains('\n'))
        .any(|token| {
            let start = token.start as usize;
            line += normalized[position..start].matches('\n').count();
            position = start;
            let breaks = token.text(normalized).matches('\n').count();
            endings[line..line + breaks].contains(&true)
        })
}

fn read(source: &str, cpp: bool) -> Result<Vec<Token>, Rejection> {
    let dialect = Dialect {
        cpp,
        in_directive: false,
    };
    let mut tokens = lexer::lex(source, dialect).ok_or(Rejection::SyntaxError)?;
    conditionals::keep_prose(&mut tokens, source)?;
    move_comments_after_operators(&mut tokens, source);
    Ok(tokens)
}

/// Puts a comment that ends a line after the comma, operator, or brace that starts the next one,
/// where the layout has that token.
fn move_comments_after_operators(tokens: &mut [Token], source: &str) {
    for index in 1..tokens.len().saturating_sub(1) {
        let [before, comment, operator] = [index - 1, index, index + 1].map(|at| tokens.get(at));
        let (Some(before), Some(comment), Some(operator)) = (before, comment, operator) else {
            continue;
        };
        let after = tokens.get(index + 2);
        let moves = before.is_code()
            && !matches!(before.text(source), "," | "(" | "{" | "[" | "}" | ";" | ":")
            && comment.kind == Kind::LineComment
            && comment.newlines == 0
            && match operator.text(source) {
                "," | "&&" | "||" | "|" | "+" | "==" => {
                    after.is_none_or(|after| after.newlines == 0 && after.is_code())
                }
                "{" => after.is_some_and(|after| after.newlines > 0 || after.is_code()),
                _ => false,
            };
        if moves {
            tokens.swap(index, index + 1);
        }
    }
}

fn layout(
    source: &str,
    tokens: &[Token],
    cpp: bool,
    configurations: impl FnOnce(&str) -> Option<Configurations>,
    errors_of: impl Fn(&str) -> Vec<Range<usize>>,
) -> Result<String, Rejection> {
    let mut groups = conditionals::read(tokens, source)?;
    let passes = conditionals::plan(&mut groups, tokens, source);
    let names = Names::collect(tokens, source);
    let mut gaps = vec![Gap::default(); tokens.len()];
    let mut suspicions = Vec::new();
    let mut lay_out = |visible: Vec<bool>| {
        let seen: Vec<u32> = (0..tokens.len() as u32)
            .filter(|&index| visible[index as usize])
            .collect();
        let Some(view) = View::new(source, tokens, &names, cpp, seen) else {
            return false;
        };
        errors::operands(&view, &mut suspicions);
        lay_out_view(&view, &mut gaps, &mut suspicions);
        true
    };
    let mut is_laid_out = false;
    let mut is_complete = true;
    for pass in 0..passes {
        let matches = lay_out(conditionals::visible(&groups, tokens, pass));
        is_laid_out |= matches;
        is_complete &= matches;
    }
    if !is_complete {
        for hidden in configurations(source).unwrap_or_default() {
            is_laid_out |= lay_out(conditionals::outside(tokens, &hidden));
        }
    }
    if !is_laid_out {
        return Err(Rejection::SyntaxError);
    }
    if let Some(problem) = errors::confirmed(source, &suspicions, errors_of) {
        return Err(Rejection::IncompleteStatement(problem));
    }
    output::keep_covered_lines(source, tokens, &mut gaps);
    output::keep_disabled(source, tokens, &mut gaps);
    let tokens = restore_kept_comments(tokens, &mut gaps);
    Ok(output::write(source, &tokens, &gaps, &groups, &names, cpp))
}

/// Puts comments back before the operators of code that stays as written.
fn restore_kept_comments<'a>(tokens: &'a [Token], gaps: &mut [Gap]) -> Cow<'a, [Token]> {
    let mut restored = Cow::Borrowed(tokens);
    for index in 1..tokens.len() {
        let is_moved = tokens[index].start < tokens[index - 1].start;
        if is_moved && gaps[index - 1..=index].contains(&Gap::Written) {
            restored.to_mut().swap(index - 1, index);
            gaps[index - 1..=index].fill(Gap::Written);
        }
    }
    restored
}

/// Lays out the statements of a view one by one, which keeps the documents small. Those of a
/// namespace are apart too, so that one that cannot be laid out does not affect the others.
fn lay_out_view(view: &View, gaps: &mut [Gap], suspicions: &mut Vec<errors::Suspicion>) {
    let (mut index, mut state) = (0, None);
    // The braces that close of the namespaces around the statement.
    let mut closers = Vec::new();
    loop {
        let docs = Docs::new();
        let mut parser = Parser::new(view, &docs);
        let start = view.trailing_end(index);
        let limit = closers.last().copied().unwrap_or(view.len());
        let Some(top) = parser.top(index, limit, state) else {
            break;
        };
        suspicions.append(&mut parser.notes.suspicions);
        let is_last = closers.is_empty() && top.next == index;
        let end = if is_last {
            view.seen.len()
        } else {
            view.trailing_end(top.next)
        };
        let is_done = !parser.failed && !view.has_deep(index..top.next) && {
            let text = printer::print(&docs, top.doc, "", &[], WIDTH, INDENT).text;
            record(view, start..end, &text, &parser.notes, gaps)
        };
        if !is_done {
            output::keep(view, start..end, gaps);
        }
        if is_last {
            break;
        }
        (index, state) = (top.next, Some(top.state));
        if let Some(open) = top.entered {
            closers.push(view.mate(open));
            state = None;
        } else if index > limit {
            closers.pop();
        }
    }
}

/// The lines of code that is a part of a directive, or `None` if it cannot be laid out.
/// `is_condition` tells whether it is an expression.
fn fragment(source: &str, names: &Names, cpp: bool, is_condition: bool) -> Option<Vec<String>> {
    let dialect = Dialect {
        cpp,
        in_directive: true,
    };
    let tokens = lexer::lex(source, dialect)?;
    if tokens.iter().any(|token| {
        matches!(token.kind, Kind::LineComment | Kind::Broken) || names::is_asm(token.text(source))
    }) {
        return None;
    }
    let seen = (0..tokens.len() as u32).collect();
    let view = View::new(source, &tokens, names, cpp, seen)?;
    if !view.deep.is_empty() {
        return None;
    }
    let docs = Docs::new();
    let mut parser = Parser::new(&view, &docs);
    let doc = if is_condition || parser.is_value() {
        parser.range(0, view.len(), parser::Mode::Expression)
    } else {
        parser.body()
    };
    if parser.failed {
        return None;
    }
    // Leaves room for the indentation, a space, and a backslash.
    let text = printer::print(&docs, doc, "", &[], WIDTH - 4, INDENT).text;
    let mut gaps = vec![Gap::default(); tokens.len()];
    if !record(&view, 0..tokens.len(), &text, &parser.notes, &mut gaps) {
        return None;
    }
    let text = output::write(source, &tokens, &gaps, &[], names, cpp);
    Some(text.trim_end().lines().map(str::to_owned).collect())
}

/// Whether `after` has the tokens of the source in the same order.
fn same_code(source: &str, before: &[Token], after: &str, cpp: bool) -> Result<bool, Rejection> {
    let printed = read(after, cpp)?;
    Ok(before.len() == printed.len()
        && before
            .iter()
            .zip(&printed)
            .enumerate()
            .all(|(index, (a, b))| {
                let (left, right) = (a.text(source), b.text(after));
                let touches = |tokens: &[Token], token: &Token| {
                    tokens
                        .get(index + 1)
                        .is_some_and(|next| next.start == token.end)
                };
                // A line never ends inside an operator, so these close template argument lists.
                let ends_line = |token: &Token| after[token.end as usize..].starts_with('\n');
                a.kind == b.kind
                    && match a.kind {
                        Kind::Directive => same_directive(left, right, cpp),
                        Kind::LineComment | Kind::BlockComment | Kind::Raw => {
                            same_lines(left, right)
                        }
                        // Several `>` are one operator or several, depending on the space between.
                        _ if matches!(left, ">" | "->") => {
                            let next = before.get(index + 1).map_or("", |next| next.text(source));
                            left == right
                                && (!matches!(next, ">" | "=" | "==")
                                    || touches(before, a) == touches(&printed, b)
                                    || touches(before, a) && ends_line(b))
                        }
                        _ => left == right,
                    }
            }))
}

/// Whether two texts differ only in the whitespace at the ends of their lines.
fn same_lines(a: &str, b: &str) -> bool {
    a.lines().map(str::trim).eq(b.lines().map(str::trim))
}

fn same_directive(a: &str, b: &str, cpp: bool) -> bool {
    let dialect = Dialect {
        cpp,
        in_directive: true,
    };
    let [a, b] = [a, b].map(|text| directives::without_last_splice(text, cpp));
    let read = |text| lexer::lex(text, dialect);
    let (Some(left), Some(right)) = (read(a), read(b)) else {
        let content = |text: &str| text.trim_start_matches(['#', ' ', '\t']).to_owned();
        return same_lines(&content(a), &content(b));
    };
    // `#define A (x)` is another macro than `#define A(x)`.
    let has_parameters = |text: &str, tokens: &[Token]| {
        matches!(tokens, [_, _, name, open, ..]
            if name.end == open.start && open.text(text) == "(")
    };
    left.len() == right.len()
        && left.iter().zip(&right).all(|(left, right)| {
            let (before, after) = (left.text(a), right.text(b));
            before == after || left.is_comment() && same_lines(before, after)
        })
        && (lexer::directive_name(a) != "define"
            || has_parameters(a, &left) == has_parameters(b, &right))
}
