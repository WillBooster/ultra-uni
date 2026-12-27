//! Strings, symbols, and arrays of words.

use super::{heredocs, is_suite, suites};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

// code-gauge-allow functionNcss -- one arm per kind of literal
pub fn literal<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "string" | "delimited_symbol" | "regex" | "subshell" if has_code(node) => {
            let mut parts = Vec::new();
            let mut end = node.start();
            let interpolations = node
                .children()
                .filter(|child| child.kind() == "interpolation");
            for interpolation in interpolations {
                let Some(statement) = interpolation.code_children().next() else {
                    continue;
                };
                parts.push(f.docs.source(end..interpolation.start(), false));
                parts.extend([f.text("#{"), f.flat(f.node(statement)), f.text("}")]);
                end = interpolation.end();
            }
            parts.push(f.docs.source(end..node.end(), false));
            f.concat(parts)
        }
        "string" | "delimited_symbol" if is_in_string(node) => {
            source_or(f, node, node.text().to_owned())
        }
        "string" | "delimited_symbol" => source_or(f, node, quoted(node)),
        "regex" | "subshell" | "character" => source_or(f, node, node.text().to_owned()),
        "heredoc_beginning" => heredocs::heredoc(f, node),
        "chained_string" => {
            let separator = f.concat([f.if_break(f.text(" \\"), f.empty()), f.line()]);
            let mut strings = node.code_children().map(|string| f.node(string));
            let first = strings.next()?;
            let rest = strings.flat_map(|string| [separator, string]);
            f.group(f.concat([first, f.indent(f.concat_iter(rest))]))
        }
        "string_array" | "symbol_array" => words(f, node),
        _ => return None,
    })
}

/// Whether the code in `#{…}` in `node` can be formatted on its line.
pub fn has_code(node: Node) -> bool {
    let is_simple = |interpolation: Node| {
        let mut statements = interpolation.children().filter(|child| child.is_named());
        let (Some(statement), None) = (statements.next(), statements.next()) else {
            return false;
        };
        let code = interpolation.text().strip_prefix("#{");
        code.is_some_and(|code| !code.contains(['\n', '#', '\\', ';']) && !code.contains("<<"))
            && !suites::has_statement_lines(statement)
    };
    let mut interpolations = node
        .children()
        .filter(|child| child.kind() == "interpolation")
        .peekable();
    interpolations.peek().is_some() && interpolations.all(is_simple)
}

/// Whether `node` is in the code of another string, where other quotes would be harder to read.
fn is_in_string(node: Node) -> bool {
    std::iter::successors(node.parent(), |node| node.parent())
        .take_while(|node| !is_suite(node.kind()))
        .any(|node| node.kind() == "interpolation")
}

/// `text`, which stands for `node`. Its line breaks do not break the code around it.
fn source_or<'a>(f: &Formatter<'a>, node: Node<'a>, text: String) -> Doc {
    if text != node.text() {
        return f.hugged_literal(text);
    }
    let source = f.docs.source(node.range(), false);
    if text.contains("<<") {
        f.concat([source, heredocs::bodies_after(f, node)])
    } else {
        source
    }
}

/// A string or a symbol in double quotes, or in single quotes if they take fewer escapes, unless
/// the change of quotes would need other escapes.
fn quoted(node: Node) -> String {
    let text = node.text();
    let (prefix, literal) = text.split_at(usize::from(text.starts_with(':')));
    let Some(quote) = literal.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
        return text.to_owned();
    };
    let content = literal.get(1..literal.len() - 1).unwrap_or_default();
    // The character after each backslash.
    let mut escaped = Vec::new();
    let mut chars = content.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            escaped.extend(chars.next());
        }
    }
    if quote == '\'' {
        let is_plain = !content.contains('"')
            && escaped.iter().all(|c| matches!(c, '\\' | '\''))
            && !["#{", "#@", "#$"]
                .iter()
                .any(|start| content.contains(start));
        return if is_plain {
            format!("{prefix}\"{}\"", content.replace("\\'", "'"))
        } else {
            text.to_owned()
        };
    }
    let is_plain = escaped.contains(&'"')
        && escaped.iter().all(|&c| c == '"')
        && !content.contains('\'')
        && node.children().all(|child| child.kind() != "interpolation");
    if is_plain {
        format!("{prefix}'{}'", content.replace("\\\"", "\""))
    } else {
        text.to_owned()
    }
}

/// The same text for literals that differ only in their quotes.
pub fn value(node: Node) -> String {
    let text = node.text();
    let (prefix, literal) = text.split_at(usize::from(text.starts_with(':')));
    let mut chars = literal.chars();
    let Some(quote) = chars.next().filter(|c| matches!(c, '"' | '\'')) else {
        return text.to_owned();
    };
    let mut value = format!("{prefix}\"");
    let mut chars = literal
        .get(1..literal.len() - 1)
        .unwrap_or_default()
        .chars()
        .peekable();
    while let Some(c) = chars.next() {
        match (c, quote) {
            ('\\', '\'') => match chars.next_if(|c| matches!(c, '\'' | '\\')) {
                Some('\'') => value.push('\''),
                _ => value.push_str("\\\\"),
            },
            ('\\', _) => {
                value.push('\\');
                value.extend(chars.next());
            }
            ('"', _) => value.push_str("\\\""),
            ('#', '\'') if chars.peek().is_some_and(|c| matches!(c, '{' | '@' | '$')) => {
                value.push_str("\\#");
            }
            _ => value.push(c),
        }
    }
    value
}

/// `%w[…]` and `%i[…]`, whose words fill each line, because they are written this way to be short.
fn words<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some((open, close)) = delimiters(node) else {
        return source_or(f, node, node.text().to_owned());
    };
    let words = node.code_children().map(|word| f.text(word.text()));
    let words: Vec<Doc> = words.collect();
    if words.is_empty() {
        return f.text(format!("{open}{close}"));
    }
    let count = words.len();
    let with_separators = words.into_iter().enumerate().flat_map(|(index, word)| {
        let separator = (index + 1 < count).then(|| f.line());
        [Some(word), separator].into_iter().flatten()
    });
    let content = f.fill(with_separators.collect::<Vec<_>>());
    f.group(f.concat([
        f.text(open),
        f.indent(f.concat([f.soft_line(), content])),
        f.soft_line(),
        f.text(close),
    ]))
}

/// The brackets of an array of words, or `None` if its text has to stay as written.
fn delimiters<'a>(node: Node<'a>) -> Option<(String, &'a str)> {
    let open = node.first_child()?.text().trim_end();
    let close = node.children().last()?.text();
    let is_kept = |word: Node| {
        let text = word.text();
        text.contains(['\\', '\n']) || word.children().any(|part| part.kind() != "string_content")
    };
    if node.code_children().any(is_kept) {
        return None;
    }
    let kind = open.get(..2)?;
    let has_bracket = |word: Node| word.text().contains(['[', ']']);
    if node.code_children().any(has_bracket) {
        return Some((open.to_owned(), close));
    }
    Some((format!("{kind}["), "]"))
}

/// The same text for arrays of the same words.
pub fn array_value(node: Node) -> String {
    if delimiters(node).is_none() {
        return node.text().to_owned();
    }
    let mut value = node.text().get(..2).unwrap_or_default().to_owned();
    for word in node.code_children() {
        value.push(' ');
        value.push_str(word.text());
    }
    value
}
