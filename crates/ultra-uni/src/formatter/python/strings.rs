//! String literals: quotes, prefixes, implicit concatenation, replacement fields, and docstrings.

use super::{
    expressions::{self, Lines},
    parentheses,
};
use crate::{
    formatter::{Doc, Formatter, GroupId, Normalized, normalize_quotes},
    syntax::Node,
};

/// The parts of a string literal, or of the backticks of Python 2, which hold an expression.
struct Literal<'a> {
    node: Node<'a>,
    /// Lowercase, except for `R`, which some highlighters read as "not a regular expression", and
    /// `U`, which means something else than `u` to `ast`. The `r` is first, but Python 2 accepts
    /// it only after `b` and `u`.
    prefix: String,
    quote: &'a str,
    content: &'a str,
}

impl<'a> Literal<'a> {
    fn new(node: Node<'a>) -> Self {
        let text = node.text();
        let prefix_end = text.find(['"', '\'', '`']).unwrap_or(0);
        let (prefix, quoted) = text.split_at(prefix_end);
        let width = if ["\"\"\"", "'''"]
            .iter()
            .any(|quote| quoted.starts_with(quote))
            && quoted.len() >= 6
        {
            3
        } else {
            1
        };
        let lower = |c| {
            if matches!(c, 'R' | 'U') {
                c
            } else {
                c.to_ascii_lowercase()
            }
        };
        let mut prefix: Vec<char> = prefix.chars().map(lower).collect();
        prefix.sort_by_key(|c| match c.to_ascii_lowercase() {
            'b' | 'u' => 0,
            'r' => 1,
            _ => 2,
        });
        Self {
            node,
            prefix: prefix.into_iter().collect(),
            quote: &quoted[..width],
            content: &quoted[width..quoted.len() - width],
        }
    }

    fn has(&self, letter: char) -> bool {
        self.prefix.chars().any(|c| c.eq_ignore_ascii_case(&letter))
    }

    fn is_raw(&self) -> bool {
        self.has('r')
    }

    fn is_expression(&self) -> bool {
        self.quote == "`"
    }

    fn is_triple(&self) -> bool {
        self.quote.len() == 3
    }

    fn interpolations(&self) -> impl Iterator<Item = Node<'a>> {
        self.node
            .children()
            .filter(|child| child.kind() == "interpolation")
    }

    /// The content between the replacement fields, with the field that follows each.
    fn segments(&self) -> Vec<(&'a str, Option<Node<'a>>)> {
        let source = self.node.source();
        let mut start = self.content_start();
        let end = start + self.content.len();
        let mut segments = Vec::new();
        for field in self.interpolations() {
            segments.push((&source[start..field.start()], Some(field)));
            start = field.end();
        }
        segments.push((&source[start..end], None));
        segments
    }

    fn content_start(&self) -> usize {
        self.node.start() + self.prefix.len() + self.quote.len()
    }

    /// The quotes and the content with double quotes, or with single quotes if they take fewer
    /// escapes. A replacement field that could conflict keeps the quotes.
    // code-gauge-allow functionNcss -- one rule per kind of string
    // code-gauge-allow functionCognitiveComplexity -- one rule per kind of string
    fn with_preferred_quotes(&self) -> (&'static str, Vec<String>) {
        if self.is_expression() {
            return ("`", vec![self.content.to_owned()]);
        }
        let segments = self.segments();
        let written = match self.quote {
            "\"" => "\"",
            "'" => "'",
            "\"\"\"" => "\"\"\"",
            _ => "'''",
        };
        let spelled = |text: &str| {
            if self.is_raw() {
                text.to_owned()
            } else {
                with_lowercase_escapes(text, self.has('b'))
            }
        };
        let texts = || segments.iter().map(|(text, _)| spelled(text)).collect();
        let in_fields = |text: &str| {
            self.interpolations()
                .any(|field| field.text().contains(text))
        };
        if self.is_triple() {
            let converts = written == "'''"
                && !self.content.contains("\"\"\"")
                && !self.content.ends_with('"')
                && !in_fields("\"");
            return (if converts { "\"\"\"" } else { written }, texts());
        }
        if in_fields("\"") || in_fields("'") || in_fields("\\") {
            return (written, texts());
        }
        if self.is_raw() {
            let converts = written == "'" && !self.content.contains('"');
            return (if converts { "\"" } else { written }, texts());
        }
        // NUL stands for a replacement field, because Python source cannot hold it.
        let joined: Vec<&str> = segments.iter().map(|(text, _)| *text).collect();
        let normalized = normalize_quotes(&format!("\"{}\"", joined.join("\0")));
        let quote = if normalized.starts_with('"') {
            "\""
        } else {
            "'"
        };
        let content = &normalized[1..normalized.len() - 1];
        (quote, content.split('\0').map(spelled).collect())
    }

    fn doc(&self, f: &Formatter<'a>) -> Doc {
        let (quote, texts) = self.with_preferred_quotes();
        let content = self.content_doc(f, &texts);
        f.concat([
            f.text(self.prefix.clone()),
            f.text(quote),
            content,
            f.text(quote),
        ])
    }

    fn content_doc(&self, f: &Formatter<'a>, texts: &[String]) -> Doc {
        let mut parts = Vec::new();
        for (text, (_, field)) in texts.iter().zip(self.segments()) {
            if !text.is_empty() {
                parts.push(f.literal(text.clone()));
            }
            parts.extend(field.map(|field| replacement_field(f, field)));
        }
        f.concat(parts)
    }
}

/// A replacement field with its expression formatted, unless its exact text matters.
fn replacement_field<'a>(f: &Formatter<'a>, field: Node<'a>) -> Doc {
    let text = field.text();
    let is_debug = field.children().any(|child| child.kind() == "=");
    let expression = field.field("expression");
    let Some(expression) =
        expression.filter(|_| !is_debug && !text.contains(['\n', '"', '\'', '\\', '#']))
    else {
        return f.verbatim(field.range());
    };
    let is_tuple = matches!(expression.kind(), "expression_list" | "yield");
    let content = if is_tuple {
        f.text(expression.text())
    } else {
        f.flat(expressions::bare(f, expression, Lines::Fixed))
    };
    // Two braces would be an escaped one.
    let has_brace = expression
        .text()
        .trim_start_matches(['(', ' '])
        .starts_with('{');
    let rest = f.source()[expression.end()..field.end()].trim_start();
    f.concat([
        f.text(if has_brace { "{ " } else { "{" }),
        content,
        f.text(
            if has_brace
                && rest == "}"
                && expression
                    .text()
                    .trim_end_matches([')', ' '])
                    .ends_with('}')
            {
                " "
            } else {
                ""
            },
        ),
        f.text(rest),
    ])
}

pub fn string<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if is_docstring(node)
        && let Some(lines) = docstring_lines(node)
    {
        return docstring(f, node, &lines);
    }
    Literal::new(node).doc(f)
}

/// Strings side by side: joined if they fit on one line, and otherwise each on its own.
pub fn concatenation<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> Doc {
    concatenation_group(f, node, lines).0
}

/// The same with the group that breaks if the strings are on lines of their own.
pub fn concatenation_group<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> (Doc, GroupId) {
    let id = f.group_id();
    let (parts, joined) = layouts(f, node);
    if lines != Lines::Break {
        return (joined, id);
    }
    (f.group_with_id(id, f.if_break(parts, joined)), id)
}

/// The same in parentheses if the strings are on lines of their own.
pub fn enclosed_concatenation<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (parts, joined) = layouts(f, node);
    f.group(f.if_break(parentheses::if_broken(f, parts), joined))
}

/// The strings on lines of their own and on one line.
fn layouts<'a>(f: &Formatter<'a>, node: Node<'a>) -> (Doc, Doc) {
    let strings: Vec<Node> = node.code_children().collect();
    let has_comments = !f.comments_in(node.range()).is_empty();
    let joined = if has_comments {
        None
    } else {
        joined(f, &strings)
    };
    let parts: Vec<Doc> = strings.iter().map(|&string| f.node(string)).collect();
    let on_line = joined.unwrap_or_else(|| f.join(f.space(), parts.iter().copied()));
    (f.join(f.line(), parts), on_line)
}

/// One literal with the value of all of `strings`, if they allow it.
// code-gauge-allow functionNcss -- one pass that checks and joins the parts
// code-gauge-allow functionCognitiveComplexity -- one pass that checks and joins the parts
fn joined<'a>(f: &Formatter<'a>, strings: &[Node<'a>]) -> Option<Doc> {
    let literals: Vec<Literal> = strings.iter().map(|&string| Literal::new(string)).collect();
    let is_joinable = |literal: &Literal| {
        !literal.is_triple()
            && !literal.is_expression()
            && !literal.has('u')
            && !literal.content.contains('\n')
    };
    let agree = |letter| {
        let mut letters = literals.iter().map(|literal| literal.has(letter));
        let first = letters.next();
        letters.all(|has| Some(has) == first)
    };
    let is_formatted = |literal: &Literal| literal.has('f') || literal.has('t');
    if !literals.iter().all(is_joinable) || !agree('r') || !agree('b') {
        return None;
    }
    let prefix = &literals
        .iter()
        .find(|literal| is_formatted(literal))
        .unwrap_or(&literals[0])
        .prefix;
    let has_fields = literals.iter().any(is_formatted);
    let has_template = literals.iter().any(|literal| literal.has('t'));
    if has_template && !agree('t') {
        return None;
    }
    let mut quote = None;
    let mut contents = Vec::new();
    for (index, literal) in literals.iter().enumerate() {
        let (preferred, mut texts) = literal.with_preferred_quotes();
        if *quote.get_or_insert(preferred) != preferred {
            return None;
        }
        if index > 0 && must_stay_apart(&literals[index - 1], literal) {
            return None;
        }
        if has_fields && !is_formatted(literal) {
            if literal.content.contains("\\N{") {
                return None;
            }
            for text in &mut texts {
                *text = text.replace('{', "{{").replace('}', "}}");
            }
        }
        contents.push(literal.content_doc(f, &texts));
    }
    let quote = f.text(quote?);
    Some(f.concat([f.text(prefix.clone()), quote, f.concat(contents), quote]))
}

/// Whether an octal escape at the end of `left` would take in digits of `right`.
fn must_stay_apart(left: &Literal, right: &Literal) -> bool {
    let without_digits = left
        .content
        .trim_end_matches(|c: char| ('0'..='7').contains(&c));
    let digits = left.content.len() - without_digits.len();
    (1..3).contains(&digits)
        && !left.is_raw()
        && without_digits.ends_with('\\')
        && right
            .content
            .starts_with(|c: char| ('0'..='7').contains(&c))
}

/// What a string or a concatenation of strings means, spelled so that only equal values are
/// equal. Docstrings are equal if `inspect.cleandoc` makes the same lines of them, apart from
/// whitespace at the ends of lines.
// code-gauge-allow functionNcss -- one pass over the parts of a string
// code-gauge-allow functionCognitiveComplexity -- one pass over the parts of a string
pub fn value(node: Node) -> String {
    if is_docstring(node)
        && let Some(lines) = docstring_lines(node)
    {
        let raw = if Literal::new(node).is_raw() {
            "raw "
        } else {
            ""
        };
        return format!("{raw}docstring {}", unescape_quotes(&lines.join("\n")));
    }
    let strings: Vec<Literal> = match node.kind() {
        "string" => vec![Literal::new(node)],
        _ => node.code_children().map(Literal::new).collect(),
    };
    let first = &strings[0];
    // Python records the first of these prefixes. `U` is different to it.
    let mut value = first
        .prefix
        .chars()
        .filter(|c| matches!(c, 'u' | 'U' | 'b'))
        .collect::<String>();
    value.extend(
        strings
            .iter()
            .any(|literal| literal.has('f'))
            .then_some('f'),
    );
    value.extend(
        strings
            .iter()
            .any(|literal| literal.has('t'))
            .then_some('t'),
    );
    let mut is_raw = false;
    for (index, literal) in strings.iter().enumerate() {
        if index > 0 && must_stay_apart(&strings[index - 1], literal) {
            value.push('\0');
        }
        if literal.is_expression() {
            value.push_str("\0`");
            value.push_str(literal.content);
            value.push_str("\0`");
            continue;
        }
        if literal.is_raw() != is_raw {
            is_raw = !is_raw;
            value.push_str("\0r");
        }
        let is_formatted = literal.has('f') || literal.has('t');
        for (text, field) in literal.segments() {
            let text = if is_raw {
                text.to_owned()
            } else {
                with_lowercase_escapes(&unescape_quotes(text), literal.has('b'))
            };
            value.push_str(&if is_formatted {
                text.replace("{{", "{").replace("}}", "}")
            } else {
                text
            });
            if let Some(field) = field {
                value.push_str("\0{");
                add_field(field, &mut value);
                value.push_str("\0}");
            }
        }
    }
    value
}

/// What `field`, a replacement field, computes, and its written text if that is a part of its
/// value.
fn add_field(field: Node, value: &mut String) {
    if field.children().any(|child| child.kind() == "=") {
        value.push_str(field.text());
        return;
    }
    let end = field.subtree_end();
    let mut open: Vec<usize> = Vec::new();
    let mut index = field.index() + 1;
    while index < end {
        let node = field.at_index(index);
        while open.pop_if(|end| *end <= index).is_some() {
            value.push_str("\0)");
        }
        index = node.subtree_end();
        let normalized = if node.is_extra() && node.kind() == "comment" {
            Normalized::Keep
        } else {
            super::normalize(node)
        };
        match normalized {
            Normalized::Skip => {}
            Normalized::Unwrap => index = node.index() + 1,
            Normalized::Text(text) => value.extend(["\0", &text]),
            Normalized::KeepWith(_) => value.extend(["\0", node.text()]),
            Normalized::Keep
                if node.first_child().is_none() || node.kind() == "format_specifier" =>
            {
                value.extend(["\0", node.text()]);
            }
            Normalized::Keep | Normalized::As(_) | Normalized::Parts(..) => {
                value.extend(["\0(", node.kind()]);
                open.push(index);
                index = node.index() + 1;
            }
        }
    }
}

/// `\xff` for `\xFF`.
fn with_lowercase_escapes(text: &str, is_bytes: bool) -> String {
    let mut lowercase = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        lowercase.push(c);
        if c != '\\' {
            continue;
        }
        let Some(kind) = chars.next() else {
            break;
        };
        lowercase.push(kind);
        let digits = match kind {
            'x' => 2,
            'u' if !is_bytes => 4,
            'U' if !is_bytes => 8,
            _ => 0,
        };
        for _ in 0..digits {
            match chars.as_str().chars().next() {
                Some(digit) if digit.is_ascii_hexdigit() => {
                    lowercase.push(digit.to_ascii_lowercase());
                    chars.next();
                }
                _ => break,
            }
        }
    }
    lowercase
}

fn unescape_quotes(text: &str) -> String {
    let mut unescaped = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            unescaped.push(c);
            continue;
        }
        match chars.next() {
            Some(quote @ ('"' | '\'')) => unescaped.push(quote),
            escaped => unescaped.extend(std::iter::once(c).chain(escaped)),
        }
    }
    unescaped
}

/// Whether `node` is the string that documents its module, class, or function.
fn is_docstring(node: Node) -> bool {
    node.kind() == "string"
        && std::iter::successors(node.parent(), |node| node.parent())
            .find(|node| node.kind() != "parenthesized_expression")
            .is_some_and(is_docstring_statement)
        && !Literal::new(node).has('b')
        && !Literal::new(node).has('f')
}

pub fn is_docstring_statement(statement: Node) -> bool {
    let Some(suite) = statement
        .parent()
        .filter(|_| statement.kind() == "expression_statement")
    else {
        return false;
    };
    let is_documented = suite.kind() == "module"
        || suite.parent().is_some_and(|parent| {
            matches!(parent.kind(), "function_definition" | "class_definition")
        });
    // From the statement, because every statement asks this, and many comments can be before the
    // first one.
    let is_first = || {
        let mut before = (0..statement.index()).rev();
        before.find(|&index| !statement.at_index(index).is_extra()) == Some(suite.index())
    };
    is_documented
        && is_first()
        && statement
            .first_child()
            .is_some_and(|value| expressions::without_parentheses(value).kind() == "string")
        && statement.children().nth(1).is_none()
}

/// The lines of a docstring in triple quotes without the indentation that they share, or `None`
/// if it has to stay as written, because a backslash joins two of its lines.
// code-gauge-allow functionNcss -- the steps share the lines
fn docstring_lines(node: Node) -> Option<Vec<String>> {
    let literal = Literal::new(node);
    if !literal.is_triple() {
        return None;
    }
    let mut lines = literal.content.split('\n');
    // The width of a tab depends on what is before it, and an escape such as `\n` can start a line
    // that the source does not show.
    let has_tabs = lines.clone().any(|line| line.trim().contains('\t'));
    let has_escapes = !literal.is_raw() && has_whitespace_escape(literal.content);
    if has_tabs || has_escapes && literal.content.contains('\n') {
        return None;
    }
    let joins_next = |line: &str| {
        let line = line.trim_end();
        (line.len() - line.trim_end_matches('\\').len()) % 2 == 1
    };
    if lines.clone().any(joins_next) && literal.content.contains('\n') {
        return None;
    }
    let first = lines.next().unwrap_or_default().trim().to_owned();
    let expanded: Vec<(usize, &str)> = lines
        .map(|line| {
            let text = line.trim_start_matches([' ', '\t']);
            let indentation = &line[..line.len() - text.len()];
            let width = indentation.chars().fold(0, |width, c| {
                if c == '\t' {
                    (width / 8 + 1) * 8
                } else {
                    width + 1
                }
            });
            (width, text.trim_end())
        })
        .collect();
    let shared = expanded
        .iter()
        .filter(|(_, text)| !text.is_empty())
        .map(|&(width, _)| width)
        .min();
    let shared = shared.unwrap_or(0);
    let mut lines = vec![first];
    lines.extend(expanded.iter().map(|&(width, text)| {
        if text.is_empty() {
            String::new()
        } else {
            format!("{}{text}", " ".repeat(width - shared))
        }
    }));
    let end = lines
        .iter()
        .rposition(|line| !line.is_empty())
        .map_or(1, |last| last + 1);
    lines.truncate(end);
    Some(lines)
}

/// Whether an escape in `text` can stand for whitespace.
fn has_whitespace_escape(text: &str) -> bool {
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\'
            && chars
                .next()
                .is_some_and(|c| "ntrfvxuUN01234567".contains(c))
        {
            return true;
        }
    }
    false
}

fn docstring<'a>(f: &Formatter<'a>, node: Node<'a>, lines: &[String]) -> Doc {
    let literal = Literal::new(node);
    let quote = if literal.content.contains("\"\"\"") {
        literal.quote
    } else {
        "\"\"\""
    };
    let mut parts = vec![f.text(literal.prefix.clone()), f.text(quote)];
    if lines[0].starts_with('"') || lines.concat().is_empty() {
        parts.push(f.space());
    }
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            parts.push(f.hard_line());
        }
        parts.push(f.text(line.clone()));
    }
    if lines.len() > 1 {
        parts.push(f.hard_line());
    } else if lines[0].ends_with(['"', '\\']) {
        parts.push(f.space());
    }
    parts.push(f.text(quote));
    f.concat(parts)
}
