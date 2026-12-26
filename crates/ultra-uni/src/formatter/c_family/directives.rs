//! Lays out directives. A directive stays on lines of its own, and its tokens stay the same.

use unicode_width::UnicodeWidthStr;

use super::{
    conditionals::Group,
    fragment,
    lexer::{Dialect, Kind, Token, directive_name, lex},
    names::Names,
    same_directive,
};

/// A directive as printed, without the comment that ends its line.
pub struct Printed {
    pub text: String,
    pub comment: Option<String>,
}

/// The spaces after the `#` of the directives of a file.
pub struct Hashes {
    depths: Vec<usize>,
    indents: bool,
}

impl Hashes {
    /// Directives in groups are indented by their depth if the source does that anywhere.
    /// `directives` holds the text of each directive, and `guard` tells whether the first group is
    /// an include guard, which adds no depth.
    pub fn new(directives: &[&str], guard: bool) -> Self {
        let mut depth = 0_usize;
        let depths: Vec<usize> = directives
            .iter()
            .map(|text| match directive_name(text) {
                "if" | "ifdef" | "ifndef" => {
                    depth += 1;
                    depth - 1
                }
                "endif" => {
                    depth = depth.saturating_sub(1);
                    depth
                }
                "elif" | "elifdef" | "elifndef" | "else" => depth.saturating_sub(1),
                _ => depth,
            })
            .map(|depth| depth.saturating_sub(usize::from(guard)))
            .collect();
        let has_space = |text: &str| text[1..].starts_with([' ', '\t']);
        let indents = directives
            .iter()
            .zip(&depths)
            .any(|(text, &depth)| depth > 0 && has_space(text))
            && !directives
                .iter()
                .zip(&depths)
                .any(|(text, &depth)| depth == 0 && has_space(text));
        Self { depths, indents }
    }

    fn spaces(&self, position: usize) -> usize {
        if self.indents {
            2 * self.depths[position]
        } else {
            0
        }
    }
}

/// Whether the file is inside `#ifndef NAME` and `#define NAME`.
pub fn is_guarded(groups: &[Group], directives: &[&str]) -> bool {
    let name = |text: &str, keyword: &str| -> Option<String> {
        let rest = text[1..].trim_start().strip_prefix(keyword)?;
        rest.split_whitespace().next().map(str::to_owned)
    };
    let [first, second, ..] = directives else {
        return false;
    };
    let guard = name(first, "ifndef");
    guard.is_some()
        && guard == name(second, "define")
        && groups.first().is_some_and(|group| group.arms.len() == 1)
        && directives
            .last()
            .is_some_and(|last| directive_name(last) == "endif")
        && groups.iter().filter(|group| group.is_outermost()).count() == 1
}

/// Prints the directive at `position` among those of the file.
pub fn print(source: &str, position: usize, hashes: &Hashes, names: &Names, cpp: bool) -> Printed {
    let source = without_last_splice(source, cpp);
    let name = directive_name(source);
    let hash = format!("#{}", " ".repeat(hashes.spaces(position)));
    let after = source[1..].trim_start_matches([' ', '\t']);
    let rest = &after[name.len()..];
    let written = Printed {
        text: trim_lines(&format!("{hash}{after}")),
        comment: None,
    };
    if name.is_empty()
        || matches!(
            name,
            "error" | "warning" | "pragma" | "region" | "endregion"
        )
    {
        return written;
    }
    let (content, comment) = split_comment(rest, cpp);
    if comment.is_some() && content.trim_end().ends_with('\\') {
        return written;
    }
    let head = format!("{hash}{name}");
    let text = match name {
        "define" => define(&head, content, names, cpp),
        "if" | "elif" => condition(&head, content, names, cpp),
        _ => None,
    };
    let text = text.unwrap_or_else(|| {
        let content = content.trim();
        let separator = if content.is_empty() { "" } else { " " };
        trim_lines(&format!("{head}{separator}{content}"))
    });
    let code = &source[..source.len() - (rest.len() - content.len())];
    if !same_directive(code, &text, cpp) {
        return written;
    }
    Printed {
        text,
        comment: comment.map(str::to_owned),
    }
}

/// The directive without a splice at its end, which would join the next line of code to it. The
/// source has an empty line there, which the layout can remove.
pub fn without_last_splice(directive: &str, cpp: bool) -> &str {
    let dialect = Dialect {
        cpp,
        in_directive: true,
    };
    let ends_with_comment = || {
        lex(directive, dialect)
            .is_none_or(|tokens| tokens.last().is_some_and(|last| last.is_comment()))
    };
    if !directive.ends_with('\\') || ends_with_comment() {
        return directive;
    }
    directive.trim_end_matches(|c: char| c == '\\' || c.is_whitespace())
}

fn trim_lines(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').map(str::trim_end).collect();
    lines.join("\n")
}

/// Splits off the comment that ends the line, if it is on one line.
fn split_comment(content: &str, cpp: bool) -> (&str, Option<&str>) {
    let dialect = Dialect {
        cpp,
        in_directive: true,
    };
    let comment = lex(content, dialect)
        .and_then(|tokens| tokens.last().copied())
        .filter(|token| token.is_comment())
        .map(|token| token.start as usize);
    match comment {
        Some(start) if !content[start..].contains('\n') => {
            (&content[..start], Some(content[start..].trim_end()))
        }
        _ => (content, None),
    }
}

fn condition(head: &str, content: &str, names: &Names, cpp: bool) -> Option<String> {
    if content.contains("/*") && content.contains('\n') {
        return None;
    }
    let dialect = Dialect {
        cpp,
        in_directive: true,
    };
    if has_header_name(content, &lex(content, dialect)?) {
        return None;
    }
    let lines = fragment(content, names, cpp, true)?;
    Some(format!("{head} {}", lines.join(" \\\n    ")))
}

// code-gauge-allow functionNcss -- the ordered cases of what a macro body can be
fn define(head: &str, content: &str, names: &Names, cpp: bool) -> Option<String> {
    let content = content.trim();
    let dialect = Dialect {
        cpp,
        in_directive: true,
    };
    let tokens = lex(content, dialect)?;
    let name = tokens.first().filter(|token| token.kind == Kind::Word)?;
    let mut head = format!("{head} {}", name.text(content));
    let mut start = name.end as usize;
    let has_parameters = content[start..].starts_with('(');
    if has_parameters {
        let close = tokens.iter().find(|token| token.text(content) == ")")?;
        let parameters = content[start + 1..close.start as usize].split(',');
        let parameters: Vec<&str> = parameters.map(str::trim).collect();
        if parameters.iter().any(|name| name.contains(['\\', '/'])) {
            return None;
        }
        head = format!("{head}({})", parameters.join(", "));
        start = close.end as usize;
    }
    let body = content[start..].trim_start_matches(|c: char| c.is_whitespace() || c == '\\');
    if body.is_empty() {
        return Some(head);
    }
    let tokens = lex(body, dialect)?;
    let is_code = is_code(body, &tokens, has_parameters);
    if let Some(lines) = is_code.then(|| fragment(body, names, cpp, false)).flatten() {
        return Some(match &lines[..] {
            [line] if head.width() + 1 + line.width() <= super::WIDTH => format!("{head} {line}"),
            _ => with_splices(&head, &lines),
        });
    }
    if !body.contains('\n') {
        return Some(if head.width() + 1 + body.width() <= super::WIDTH {
            format!("{head} {body}")
        } else {
            with_splices(&head, &[body.to_owned()])
        });
    }
    None
}

/// Whether an argument is a path such as that of `__has_include(<a/b.h>)`, whose spaces count.
fn has_header_name(content: &str, tokens: &[Token]) -> bool {
    tokens
        .windows(2)
        .any(|pair| matches!(pair[0].text(content), "(" | ",") && pair[1].text(content) == "<")
}

/// Whether the spaces in the body of a macro have no meaning. A program can turn any other body
/// into a string, such as a path or a version.
fn is_code(body: &str, tokens: &[Token], has_parameters: bool) -> bool {
    if tokens.iter().any(|token| {
        matches!(token.kind, Kind::LineComment | Kind::Broken) || token.text(body).contains('\n')
    }) || has_header_name(body, tokens)
    {
        return false;
    }
    let mut depth = 0;
    let mut closes_early = false;
    let mut has_statement = false;
    for (index, token) in tokens.iter().enumerate() {
        match token.text(body) {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                closes_early |= depth == 0 && index + 1 < tokens.len();
            }
            ";" | "{" | "}" => has_statement = true,
            "for" | "while" | "if" | "return" if has_parameters => has_statement = true,
            _ => {}
        }
    }
    has_statement || has_parameters && body.starts_with('(') && !closes_early
}

/// Puts the lines of a macro body under its head, with the backslashes in one column.
fn with_splices(head: &str, lines: &[String]) -> String {
    let mut all = vec![head.to_owned()];
    all.extend(lines.iter().map(|line| {
        if line.is_empty() {
            String::new()
        } else {
            format!("  {line}")
        }
    }));
    let width = |line: &String| line.width();
    let last = all.len() - 1;
    let column = all[..last].iter().map(width).max().unwrap_or(0) + 1;
    let mut text = String::new();
    for (index, line) in all.iter().enumerate() {
        text.push_str(line);
        if index < last {
            text.extend(std::iter::repeat_n(' ', column - width(line)));
            text.push_str("\\\n");
        }
    }
    text
}
