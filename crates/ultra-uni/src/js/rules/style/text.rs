//! How literals are spelled.

use std::ops::Range;

use super::super::super::Ctx;
use super::super::super::ast::{Ast, F, Id, K};
use super::super::literals::string_value;
use super::{ENCODING, ESCAPES, HEX, RAW, SEPARATORS, Selection};

impl Selection {
    pub(super) fn text(&self, ctx: &mut Ctx, id: Id) {
        let kind = ctx.ast.kind(id);
        if self.separators && kind == K::Number {
            separators(ctx, id);
        }
        if self.encoding && matches!(kind, K::Str | K::JsxText) {
            encoding(ctx, id);
        }
        if self.raw && kind == K::Str {
            raw_string(ctx, id);
        }
        if (self.escapes || self.hex) && matches!(kind, K::Str | K::Template | K::Regex) {
            self.escape_sequences(ctx, id);
        }
    }

    // code-gauge-allow functionNcss -- both rules share the escapes found in each part
    fn escape_sequences(&self, ctx: &mut Ctx, id: Id) {
        let ast = ctx.ast;
        if !ast.text(id).contains('\\') || is_raw_template(ast, id) {
            return;
        }
        let is_regex = ast.kind(id) == K::Regex;
        // A tag can read the text of the template as it is written.
        let safe = ast.parent_kind(id) != K::Call || ast.kind(id) != K::Template;
        for range in literal_parts(ast, id) {
            let escapes = escapes(&ast.src[range.clone()], is_regex);
            let at = |inner: &Range<usize>| range.start + inner.start..range.start + inner.end;
            let edits = |digits: &dyn Fn(&Escape) -> Option<(Range<usize>, String)>| {
                let edits: Vec<_> = escapes.iter().filter_map(digits).collect();
                (!edits.is_empty()).then_some(super::super::super::Fix { safe, edits })
            };
            let upper = edits(&|escape| {
                let digits = at(&escape.digits);
                let text = &ast.src[digits.clone()];
                text.contains(|c: char| c.is_ascii_lowercase())
                    .then(|| (digits, text.to_ascii_uppercase()))
            });
            if self.escapes && upper.is_some() {
                let message = "Write the digits of an escape sequence in upper case";
                ctx.report_range(ESCAPES, range.clone(), message, upper);
            }
            if !self.hex {
                continue;
            }
            let message = "Use a Unicode escape such as `\\u001B` instead of a hexadecimal one";
            let unicode = |escape: &Escape| {
                (escape.kind == 'x').then(|| {
                    let digits = at(&escape.digits);
                    (digits.start - 1..digits.start, "u00".to_owned())
                })
            };
            if is_regex {
                for escape in escapes.iter().filter(|escape| escape.kind == 'x') {
                    let digits = at(&escape.digits);
                    let fix =
                        edits(&|other| unicode(other).filter(|_| std::ptr::eq(other, escape)));
                    ctx.report_range(HEX, digits.start - 2..digits.end, message, fix);
                }
            } else if let Some(fix) = edits(&unicode) {
                ctx.report_range(HEX, range.clone(), message, Some(fix));
            }
        }
    }
}

fn is_raw_template(ast: &Ast, id: Id) -> bool {
    ast.kind(id) == K::Template
        && ast
            .parent(id)
            .filter(|&tagged| ast.kind(tagged) == K::Call)
            .and_then(|tagged| ast.field(tagged, F::Function))
            .is_some_and(|tag| super::member_of(ast, tag, "String", "raw"))
}

/// The range of a string or regular expression, or those between the substitutions of a template.
fn literal_parts(ast: &Ast, id: Id) -> Vec<Range<usize>> {
    let range = ast.range(id);
    if ast.kind(id) != K::Template {
        return vec![range];
    }
    let mut parts = Vec::new();
    let mut start = range.start + 1;
    for part in ast.children(id) {
        if ast.kind(part) == K::TemplateSub {
            parts.push(start..ast.range(part).start);
            start = ast.range(part).end;
        }
    }
    parts.push(start..range.end - 1);
    parts
}

struct Escape {
    /// The letter after the backslash.
    kind: char,
    digits: Range<usize>,
}

/// The `\xAB`, `\uABCD`, `\u{ABCDE}`, and in regular expressions `\cA` in a text.
fn escapes(text: &str, is_regex: bool) -> Vec<Escape> {
    let mut found = Vec::new();
    let mut chars = text.char_indices();
    while let Some((_, c)) = chars.next() {
        if c != '\\' {
            continue;
        }
        let Some((at, kind)) = chars.next() else {
            break;
        };
        let rest = &text[at + kind.len_utf8()..];
        let hex = |rest: &str| rest.bytes().take_while(u8::is_ascii_hexdigit).count();
        let digits = match kind {
            'x' if hex(rest) >= 2 => at + 1..at + 3,
            'u' if rest.starts_with('{') => {
                let count = hex(&rest[1..]);
                if !rest[1 + count..].starts_with('}') {
                    continue;
                }
                at + 2..at + 2 + count
            }
            'u' if hex(rest) >= 4 => at + 1..at + 5,
            'c' if is_regex && rest.starts_with(|c: char| c.is_ascii_alphabetic()) => {
                at + 1..at + 2
            }
            _ => continue,
        };
        found.push(Escape { kind, digits });
    }
    found
}

fn separators(ctx: &mut Ctx, id: Id) {
    let text = ctx.ast.text(id);
    let formatted = separated(text);
    if formatted != text {
        let fix = ctx.replace(true, ctx.ast.range(id), formatted);
        ctx.report_fix(
            SEPARATORS,
            id,
            "Group the digits of this number with `_`",
            fix,
        );
    }
}

fn separated(text: &str) -> String {
    let (digits, suffix) = match text.strip_suffix('n') {
        Some(digits) => (digits, "n"),
        None => (text, ""),
    };
    let group_length = match digits.get(..2) {
        Some("0x" | "0X") => Some(2),
        Some("0b" | "0B" | "0o" | "0O") => Some(4),
        _ => None,
    };
    if let Some(length) = group_length {
        let grouped = grouped(&digits[2..].replace('_', ""), length);
        return format!("{}{grouped}{suffix}", &digits[..2]);
    }
    // Octal numbers without `o` cannot have separators.
    if digits.len() > 1
        && digits.starts_with('0')
        && digits.bytes().all(|b| matches!(b, b'0'..=b'7'))
    {
        return text.to_owned();
    }
    let end = digits.find(['.', 'e', 'E']).unwrap_or(digits.len());
    let integer = digits[..end].replace('_', "");
    let integer = if integer.len() < 5 {
        integer
    } else {
        grouped(&integer, 3)
    };
    format!("{integer}{}{suffix}", digits[end..].replace('_', ""))
}

fn grouped(digits: &str, length: usize) -> String {
    let mut output = String::with_capacity(digits.len() * 3 / 2);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(length) {
            output.push('_');
        }
        output.push(digit);
    }
    output
}

fn encoding(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let text = ast.text(id);
    if text.len() > "'utf-8'".len() {
        return;
    }
    let name = if ast.kind(id) == K::Str {
        text.get(1..text.len() - 1).unwrap_or(text)
    } else {
        text
    };
    let expected = match name.to_ascii_lowercase().as_str() {
        "utf8" | "utf-8" if needs_dash(ast, id) => "utf-8",
        "utf8" | "utf-8" => "utf8",
        "ascii" => "ascii",
        _ => return,
    };
    if name == expected {
        return;
    }
    let start = ast.range(id).start + usize::from(ast.kind(id) == K::Str);
    // The string may name something else, or go to code that compares it.
    let fix = ctx.replace(false, start..start + name.len(), expected);
    ctx.report_fix(
        ENCODING,
        id,
        format!("Write this encoding as `{expected}`"),
        fix,
    );
}

/// Whether HTML or `TextDecoder` reads the name of the encoding.
fn needs_dash(ast: &Ast, id: Id) -> bool {
    let Some(parent) = ast.parent(id) else {
        return false;
    };
    match ast.kind(parent) {
        K::Args => {
            ast.first(parent) == Some(id) && {
                let created = ast
                    .parent(parent)
                    .filter(|&outer| ast.kind(outer) == K::New);
                created
                    .and_then(|created| ast.callee(created))
                    .is_some_and(|callee| ast.is_ident(callee, "TextDecoder"))
            }
        }
        K::JsxAttribute => {
            let attribute = ast.first(parent).map_or("", |name| ast.text(name));
            let element = ast
                .parent(parent)
                .and_then(|element| ast.field(element, F::Name));
            let element = element.map_or("", |name| ast.text(name));
            element.eq_ignore_ascii_case("meta") && attribute.eq_ignore_ascii_case("charset")
                || element.eq_ignore_ascii_case("form")
                    && (attribute.eq_ignore_ascii_case("acceptcharset")
                        || attribute.eq_ignore_ascii_case("accept-charset"))
        }
        _ => false,
    }
}

fn raw_string(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let text = ast.text(id);
    if !text.contains(r"\\") || !can_be_template(ast, id) {
        return;
    }
    let Some(value) = string_value(ast, id) else {
        return;
    };
    let trailing = value.len() - value.trim_end_matches('\\').len();
    if trailing % 2 == 1 || value.contains('`') || value.contains("${") {
        return;
    }
    // Escapes other than of a backslash or the quote have no raw spelling.
    if unescaped(text) != value {
        return;
    }
    let range = ast.range(id);
    let space = if ast.src[..range.start].ends_with(|c: char| c.is_ascii_alphanumeric()) {
        " "
    } else {
        ""
    };
    let fix = ctx.replace(true, range, format!("{space}String.raw`{value}`"));
    ctx.report_fix(
        RAW,
        id,
        "Use `String.raw` to write backslashes without escapes",
        fix,
    );
}

fn unescaped(literal: &str) -> String {
    let quote = literal.chars().next();
    let inner = &literal[1..literal.len() - 1];
    let mut output = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        let escaped = (c == '\\')
            .then(|| chars.next_if(|&next| next == '\\' || Some(next) == quote))
            .flatten();
        output.push(escaped.unwrap_or(c));
    }
    output
}

/// Whether the grammar allows a template in the place of the string.
fn can_be_template(ast: &Ast, id: Id) -> bool {
    let Some(parent) = ast.parent(id) else {
        return false;
    };
    match ast.kind(parent) {
        K::LiteralType | K::ImportStatement | K::ImportType | K::JsxAttribute | K::EnumBody => {
            false
        }
        K::ExportStatement => ast.field_of(id) != F::Source,
        K::ExpressionStatement => !super::branches::is_directive(ast, parent),
        K::Pair => ast.field_of(id) != F::Key,
        K::Method | K::PropertySignature | K::MethodSig | K::Field => ast.field_of(id) != F::Name,
        // oxlint reports the value of a member only if the name is a string as well.
        K::EnumAssign => {
            ast.field_of(id) != F::Name
                && ast
                    .field(parent, F::Name)
                    .is_some_and(|name| ast.kind(name) == K::Str)
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn groups_digits_by_base() {
        for (text, expected) in [
            ("1234", "1234"),
            ("12345", "12_345"),
            ("1_2345.678_9", "12_345.6789"),
            ("0xABCDEFn", "0xAB_CD_EFn"),
            ("0b10101", "0b1_0101"),
            ("012345", "012345"),
            ("10000e10", "10_000e10"),
        ] {
            assert_eq!(super::separated(text), expected);
        }
    }
}
