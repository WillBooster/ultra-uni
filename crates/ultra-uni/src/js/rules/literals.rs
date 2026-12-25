use std::iter::Peekable;
use std::str::Chars;

use super::super::Ctx;
use super::super::ast::{Ast, Id, K};

/// The value of a string, or of a template without substitutions.
// code-gauge-allow functionCognitiveComplexity -- the escapes advance one character stream
// code-gauge-allow functionNcss -- the escapes advance one character stream
pub fn string_value(ast: &Ast, id: Id) -> Option<String> {
    if !ast.is(id, &[K::Str, K::Template])
        || ast
            .children(id)
            .any(|part| ast.kind(part) == K::TemplateSub)
    {
        return None;
    }
    let text = ast.text(id);
    let text = text.get(1..text.len().checked_sub(1)?)?;
    if ast.parent_kind(id) == K::JsxAttribute {
        return (!text.contains('&')).then(|| text.to_owned());
    }
    let mut value = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    // A string may spell a character outside the basic plane as two escapes.
    let mut high: Option<u32> = None;
    while let Some(c) = chars.next() {
        let c = if c != '\\' {
            c
        } else {
            match chars.next()? {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'b' => '\u{8}',
                'v' => '\u{b}',
                'f' => '\u{c}',
                '\n' | '\u{2028}' | '\u{2029}' => continue,
                '\r' => {
                    chars.next_if_eq(&'\n');
                    continue;
                }
                kind @ ('x' | 'u') => {
                    let mut code = hexadecimal(&mut chars, kind)?;
                    if (0xD800..0xDC00).contains(&code) && high.is_none() {
                        high = Some(code);
                        continue;
                    }
                    if let Some(high) = high.take() {
                        code = 0x10000 + ((high - 0xD800) << 10) + code.checked_sub(0xDC00)?;
                    }
                    char::from_u32(code)?
                }
                digit @ '0'..='7' => octal(&mut chars, digit)?,
                other => other,
            }
        };
        if high.is_some() {
            // A lone surrogate has no Rust representation.
            return None;
        }
        value.push(c);
    }
    high.is_none().then_some(value)
}

/// The code of `\x41`, `\u0041`, or `\u{41}` after its letter.
fn hexadecimal(chars: &mut Peekable<Chars>, kind: char) -> Option<u32> {
    let digits: String = if kind == 'u' && chars.next_if_eq(&'{').is_some() {
        chars.take_while(|&c| c != '}').collect()
    } else {
        chars.take(if kind == 'x' { 2 } else { 4 }).collect()
    };
    u32::from_str_radix(&digits, 16).ok()
}

fn octal(chars: &mut Peekable<Chars>, first: char) -> Option<char> {
    let mut code = first.to_digit(8)?;
    while let Some(next) = chars.next_if(|next| next.is_digit(8) && code < 32) {
        code = code * 8 + next.to_digit(8)?;
    }
    char::from_u32(code)
}

pub fn string(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let template = ast.kind(id) == K::Template;
    if template && ast.parent_kind(id) == K::Call || ast.parent_kind(id) == K::JsxAttribute {
        return;
    }
    for escape in ast.children(id).filter(|&part| ast.kind(part) == K::Escape) {
        let range = ast.range(escape);
        let Some(c) = ast.text(escape).chars().nth(1) else {
            continue;
        };
        if matches!(c, '8' | '9') {
            let fix = ctx.replace(false, range.start..range.start + 1, "");
            ctx.report_fix(
                "no-nonoctal-decimal-escape",
                escape,
                format!("`\\{c}` is not an escape; write `{c}` or `\\\\{c}`"),
                fix,
            );
            continue;
        }
        let needed = match c {
            '\\' | 'n' | 'r' | 't' | 'b' | 'v' | 'f' | 'u' | 'x' | '0'..='7' => true,
            '\n' | '\r' | '\u{2028}' | '\u{2029}' => true,
            // An escaped quote survives a change of the quote style, and `<\/script>` is needed in HTML.
            '"' | '\'' | '`' | '/' => true,
            '$' | '{' => template,
            _ => false,
        };
        if !needed {
            useless_escape(ctx, range, c, "string");
        }
    }
}

pub fn useless_escape(ctx: &mut Ctx, range: std::ops::Range<usize>, c: char, place: &str) {
    let fix = ctx.replace(false, range.start..range.start + 1, "");
    ctx.report_range(
        "no-useless-escape",
        range,
        format!("`\\{c}` means the same as `{c}` in a {place}; remove the backslash, or write `\\\\` if you want one"),
        fix,
    );
}

/// Reports integers that a double cannot hold. Digits after the decimal point beyond the precision
/// of a double, as in a long π, are harmless.
pub fn number(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let text = ast.text(id).replace('_', "").to_ascii_lowercase();
    if text.ends_with('n') && !text.starts_with("0x") || ast.text(id).ends_with('n') {
        return;
    }
    let radix = match text.get(..2) {
        Some("0x") => 16,
        Some("0b") => 2,
        Some("0o") => 8,
        _ => 10,
    };
    let lossy = if radix != 10 {
        u128::from_str_radix(&text[2..], radix).is_ok_and(|value| value as f64 as u128 != value)
    } else {
        let Ok(value) = text.parse::<f64>() else {
            return;
        };
        let digits = text.trim_start_matches('0').trim_end_matches('0');
        value.is_infinite()
            || value >= 9_007_199_254_740_992.0
                && !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit())
                && !format!("{value:.*e}", digits.len() - 1)
                    .replace('.', "")
                    .starts_with(&format!("{digits}e"))
    };
    if lossy {
        ctx.report(
            "no-loss-of-precision",
            id,
            "This number is too large to be stored exactly; use a BigInt (`123n`) or a string",
        );
    }
}

/// Reports invisible or unusual whitespace between tokens, where it looks like a normal space.
// code-gauge-allow functionCognitiveComplexity -- one scan skips the literals and comments that may hold such characters
pub fn check_whitespace(ctx: &mut Ctx) {
    let ast = ctx.ast;
    // `/// <reference types="vite/client" />` is all that some files are for.
    let has_directive = ast.comments.iter().any(|comment| {
        ast.src[comment.clone()]
            .strip_prefix("///")
            .is_some_and(|text| text.trim_start().starts_with('<'))
    });
    if !has_directive
        && !ast
            .nodes
            .iter()
            .skip(1)
            .any(|node| node.named && !matches!(node.kind, K::Empty | K::HashBang))
    {
        ctx.report(
            "unicorn/no-empty-file",
            0,
            "The file has no code; add some or delete the file",
        );
    }
    if ast.src.is_ascii() {
        return;
    }
    let irregular = |c: char| {
        matches!(
            c,
            '\u{b}' | '\u{c}' | '\u{85}' | '\u{a0}' | '\u{1680}' | '\u{180e}' | '\u{2000}'
                ..='\u{200b}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202f}'
                    | '\u{205f}'
                    | '\u{3000}'
                    | '\u{feff}'
        )
    };
    let mut leaves = ast
        .nodes
        .iter()
        .enumerate()
        .filter(|&(id, node)| ast.last(id) == id && node.end > node.start);
    let mut leaf = leaves.next();
    let mut comments = ast.comments.iter().peekable();
    for (at, c) in ast
        .src
        .char_indices()
        .filter(|&(at, c)| at > 0 && irregular(c))
    {
        while leaf.is_some_and(|(_, node)| node.end as usize <= at) {
            leaf = leaves.next();
        }
        while comments.next_if(|comment| comment.end <= at).is_some() {}
        let in_token = leaf.is_some_and(|(_, node)| node.start as usize <= at);
        // The fragments of a string or template are not leaves in every grammar.
        let in_text = leaf.is_some_and(|(id, _)| {
            ast.parent(id).is_some_and(|outer| {
                ast.is(outer, &[K::Str, K::Template, K::Regex])
                    && ast.range(outer).contains(&at)
                    && ast.range(outer).start < at
            })
        });
        if !in_token && !in_text && comments.peek().is_none_or(|comment| comment.start > at) {
            let range = at..at + c.len_utf8();
            let fix = ctx.replace(
                true,
                range.clone(),
                if matches!(c, '\u{2028}' | '\u{2029}') {
                    "\n"
                } else {
                    " "
                },
            );
            let code = c as u32;
            ctx.report_range(
                "no-irregular-whitespace",
                range,
                format!("The character U+{code:04X} looks like a space or is invisible; use a normal space"),
                fix,
            );
        }
    }
}
