//! Regular expressions.

use std::ops::Range;

use super::super::Ctx;
use super::super::ast::{F, Id, K};
use super::super::regex::{Look, Regex, Tok, parse};
use super::literals::{string_value, useless_escape};

/// Checks `RegExp("...")` and `new RegExp("...")`.
pub fn constructor(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    if !ast
        .callee(id)
        .is_some_and(|callee| ctx.global(callee, "RegExp"))
    {
        return;
    }
    let args = ast.args(id);
    let Some(&pattern) = args.first() else {
        return;
    };
    let flags = match args.get(1) {
        None => Some(String::new()),
        Some(&flags) => string_value(ast, flags),
    };
    let Some(source) = string_value(ast, pattern) else {
        if let Some(Err(error)) = flags.map(|flags| parse("", &flags)) {
            ctx.report(
                "no-invalid-regexp",
                id,
                format!("`RegExp` throws a SyntaxError here: {error}"),
            );
        }
        return;
    };
    // Whether the pattern needs the `u` flag is unknown when the flags are.
    match parse(&source, flags.as_deref().unwrap_or_default()) {
        Err(error) if flags.is_some() => {
            ctx.report(
                "no-invalid-regexp",
                id,
                format!("`RegExp` throws a SyntaxError here: {error}"),
            );
        }
        Ok(regex) => backreferences(ctx, &regex, |_| ast.range(pattern)),
        Err(_) => {}
    }
}

// code-gauge-allow functionNcss -- the checks share one parsed pattern
pub fn literal(ctx: &mut Ctx, id: Id) {
    let ast = ctx.ast;
    let text = ast.text(id);
    let Some(end) = text.rfind('/').filter(|&end| end > 0) else {
        return;
    };
    let (pattern, flags) = (&text[1..end], &text[end + 1..]);
    let regex = match parse(pattern, flags) {
        Ok(regex) => regex,
        Err(error) => {
            ctx.report(
                "no-invalid-regexp",
                id,
                format!("This regular expression is a syntax error: {error}"),
            );
            return;
        }
    };
    let offset = ast.range(id).start + 1;
    let located = |range: &Range<usize>| offset + range.start..offset + range.end;
    backreferences(ctx, &regex, located);
    let unicode = flags.contains(['u', 'v']);
    let mut in_class = false;
    for (index, token) in regex.tokens.iter().enumerate() {
        match token.tok {
            Tok::ClassOpen { negated } => {
                in_class = true;
                let next = &regex.tokens[index + 1];
                if !negated && next.tok == Tok::ClassClose {
                    ctx.report_range(
                        "no-empty-character-class",
                        located(&(token.range.start..next.range.end)),
                        "`[]` matches nothing; list the characters, or escape the bracket",
                        None,
                    );
                }
            }
            Tok::ClassClose => in_class = false,
            Tok::Char {
                code,
                escaped: false,
            } if code < 0x20 => {
                ctx.report_range(
                    "no-control-regex",
                    located(&token.range),
                    format!("An invisible control character is in the pattern; write it as `\\x{code:02x}`"),
                    ctx.replace(true, located(&token.range), format!("\\x{code:02x}")),
                );
            }
            Tok::Char { escaped: true, .. } if !unicode => {
                let c = pattern[token.range.start + 1..]
                    .chars()
                    .next()
                    .unwrap_or_default();
                // Escaping punctuation is a common precaution, but a letter often had to mean something.
                let harmless =
                    !c.is_ascii_alphabetic() || "bcfnrtuvxk".contains(c) || c == 'B' && !in_class;
                if !harmless {
                    useless_escape(ctx, located(&token.range), c, "regular expression");
                }
            }
            _ => {}
        }
    }
    misleading_class(ctx, id, &regex, pattern, flags, offset);
}

/// Reports a visible character that a class splits into parts.
// code-gauge-allow functionCognitiveComplexity -- each check looks at the previous characters of the same class
// code-gauge-allow functionNcss -- each check looks at the previous characters of the same class
fn misleading_class(
    ctx: &mut Ctx,
    id: Id,
    regex: &Regex,
    pattern: &str,
    flags: &str,
    offset: usize,
) {
    let unicode = flags.contains(['u', 'v']);
    let mut in_class = false;
    let mut previous: Option<u32> = None;
    let mut before_joiner: Option<u32> = None;
    for token in &regex.tokens {
        let code = match token.tok {
            Tok::ClassOpen { .. } => {
                (in_class, previous) = (true, None);
                continue;
            }
            Tok::ClassClose => {
                in_class = false;
                continue;
            }
            // Separate escapes are a deliberate list of code points.
            Tok::Char {
                code,
                escaped: false,
            } if in_class => code,
            _ => {
                previous = None;
                continue;
            }
        };
        let joins = previous.is_some_and(|previous| {
            let combining = matches!(code, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F);
            let flags = 0x1F1E6..=0x1F1FF;
            previous != '-' as u32
                && (combining
                    || (0x1F3FB..=0x1F3FF).contains(&code) && previous > 0xFFFF
                    || previous == 0x200D && before_joiner.is_some_and(|before| before > 0x200D)
                    || flags.contains(&code) && flags.contains(&previous))
        });
        before_joiner = previous;
        previous = Some(code);
        let splits = code > 0xFFFF && !unicode;
        if joins || splits {
            let fix = if !joins && parse(pattern, &format!("{flags}u")).is_ok() {
                let end = ctx.ast.range(id).end;
                ctx.replace(false, end..end, "u")
            } else {
                None
            };
            let message = if joins {
                "The class matches the parts of a combined character one by one; write the character as an alternative, as in `(?:a|b)`"
            } else {
                "Without the `u` flag, the class matches the two halves of this character one by one; add the flag"
            };
            let range = offset + token.range.start..offset + token.range.end;
            ctx.report_range("no-misleading-character-class", range, message, fix);
            return;
        }
    }
}

/// Each group and reference keeps its enclosing groups, so deep nesting would exhaust the memory.
const MAX_NESTING: usize = 100;

/// Reports references to groups that cannot have matched yet.
// code-gauge-allow functionCognitiveComplexity -- one walk tracks the groups that are open or closed at each reference
// code-gauge-allow functionNcss -- one walk tracks the groups that are open or closed at each reference
fn backreferences(ctx: &mut Ctx, regex: &Regex, located: impl Fn(&Range<usize>) -> Range<usize>) {
    if !regex
        .tokens
        .iter()
        .any(|token| matches!(token.tok, Tok::BackReference { .. }))
    {
        return;
    }
    // The groups around each token: the opening token, the lookaround, and the current alternative.
    let mut path: Vec<(usize, Look, usize)> = vec![(usize::MAX, Look::None, 0)];
    let mut groups = std::collections::HashMap::new();
    let mut references = Vec::new();
    for (index, token) in regex.tokens.iter().enumerate() {
        match token.tok {
            Tok::Open { capture, look } => {
                if let Some(capture) = capture {
                    groups.insert(capture, (index, path.clone()));
                }
                path.push((index, look, 0));
                if path.len() > MAX_NESTING {
                    return;
                }
            }
            Tok::Close => {
                path.pop();
            }
            Tok::Alternative => {
                if let Some(last) = path.last_mut() {
                    last.2 += 1;
                }
            }
            Tok::BackReference { group } => references.push((index, group, path.clone())),
            _ => {}
        }
    }
    for (index, group, path) in references {
        let Some((opening, outer)) = groups.get(&group) else {
            continue;
        };
        let shared = path.iter().zip(outer).take_while(|(a, b)| a == b).count();
        let backward = path[..shared]
            .iter()
            .rev()
            .find(|(_, look, _)| *look != Look::None);
        let backward = backward.is_some_and(|(_, look, _)| matches!(look, Look::Behind { .. }));
        let negative = |look: &Look| {
            matches!(
                look,
                Look::Ahead { negative: true } | Look::Behind { negative: true }
            )
        };
        let reason = if path.iter().any(|(open, _, _)| open == opening) {
            "is inside that group"
        } else if path
            .get(shared)
            .zip(outer.get(shared))
            .is_some_and(|(a, b)| a.0 == b.0)
        {
            "is in another alternative than the group"
        } else if (index < *opening) != backward {
            "comes before the group matches"
        } else if outer[shared..].iter().any(|(_, look, _)| negative(look)) {
            "is outside the negative lookaround of the group"
        } else {
            continue;
        };
        ctx.report_range(
            "no-useless-backreference",
            located(&regex.tokens[index].range),
            format!("This reference to group {group} always matches the empty string because it {reason}; move or remove it"),
            None,
        );
    }
}

/// The fixed text that `/^text/` or `/text$/` tests for, and whether it is at the start.
pub fn anchored_text(ctx: &Ctx, regex: Id) -> Option<(String, bool)> {
    let ast = ctx.ast;
    if ast.kind(regex) != K::Regex {
        return None;
    }
    let flags = ast
        .field(regex, F::Flags)
        .map_or("", |flags| ast.text(flags));
    let pattern = ast.text(regex).strip_prefix('/')?.rsplit_once('/')?.0;
    if !matches!(flags, "" | "u") {
        return None;
    }
    let tokens = parse(pattern, flags).ok()?.tokens;
    let is_anchor = |index: usize, text: &str| {
        tokens
            .get(index)
            .is_some_and(|token| &pattern[token.range.clone()] == text)
    };
    let last = tokens.len().checked_sub(1)?;
    let (text, start) = match (is_anchor(0, "^"), is_anchor(last, "$")) {
        (true, false) => (&tokens[1..], true),
        (false, true) => (&tokens[..last], false),
        _ => return None,
    };
    let text: Option<String> = text
        .iter()
        .map(|token| match token.tok {
            Tok::Char { code, .. } => char::from_u32(code),
            _ => None,
        })
        .collect();
    text.filter(|text| !text.is_empty())
        .map(|text| (text, start))
}
