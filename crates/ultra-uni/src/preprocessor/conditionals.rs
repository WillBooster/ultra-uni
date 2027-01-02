use super::{
    Directive, Directives, Header, Problem, Recovery, Repairs,
    lexical::{self, DirectiveLine, Source},
    macros::{self, Definition},
};
use std::iter::Peekable;
use std::ops::Range;

// code-gauge-allow functionNcss -- the directive match validates nesting while preserving source offsets
// code-gauge-allow functionCognitiveComplexity -- the directive match validates nesting while preserving source offsets
pub(super) fn headers(
    source: &Source<'_>,
    language: &str,
    repairs: &mut Repairs,
) -> Result<Option<Vec<Header>>, String> {
    let mut headers = Vec::new();
    let mut open = Vec::new();
    let mut conditional = false;
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.code.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    for line in source.directives() {
        let name = line.name.as_str();
        let original = line.argument.trim();
        let normalized = macros::normalize_source(original);
        let argument = normalized.as_ref();
        let directive = match name {
            "if" | "ifdef" | "ifndef" => {
                open.push((line.range.clone(), false));
                conditional = true;
                Directive::If(condition_tokens(source, line, argument, repairs)?)
            }
            "elif" | "elifdef" | "elifndef" | "else" | "endif" if open.is_empty() => {
                repairs.skip(line, format!("Unexpected #{name} without #if"))?;
                continue;
            }
            "elif" | "elifdef" | "elifndef" | "else" if open.last().is_some_and(|(_, e)| *e) => {
                repairs.skip(line, format!("Unexpected #{name} after #else"))?;
                continue;
            }
            "elif" | "elifdef" | "elifndef" => {
                Directive::Elif(condition_tokens(source, line, argument, repairs)?)
            }
            "else" => {
                if let Some((_, after_else)) = open.last_mut() {
                    *after_else = true;
                }
                Directive::Else
            }
            "endif" => {
                open.pop();
                Directive::End
            }
            "define" => Directive::Define(Definition::parse(argument, language == "csharp")?),
            "undef" => Directive::Undef(directive_identifier(argument)?.into()),
            "error" => Directive::Error,
            "line" if language != "csharp" => Directive::Line(macros::tokens(argument)),
            n if language != "csharp" && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
                let mut tokens = vec![n.to_owned()];
                tokens.extend(macros::tokens(argument));
                Directive::Line(tokens)
            }
            _ => continue,
        };
        headers.push(Header {
            line_start: line.line_start,
            ..Header::new(
                source,
                line.range.clone(),
                (name, original),
                language,
                &starts,
                directive,
            )
        });
    }
    if !open.is_empty() && repairs.recovery == Recovery::Fail {
        return Err("Missing #endif".into());
    }
    let end = source.code.len();
    for (range, _) in open.into_iter().rev() {
        repairs.problems.push(Problem {
            range,
            message: "Missing #endif".into(),
        });
        let header = Header::new(
            source,
            end..end,
            ("endif", ""),
            language,
            &starts,
            Directive::End,
        );
        headers.push(header);
    }
    repairs.problems.sort_by_key(|problem| problem.range.start);
    if !conditional && repairs.problems.is_empty() {
        return Ok(None);
    }
    Ok(Some(headers))
}

fn condition_tokens(
    source: &Source<'_>,
    line: &DirectiveLine,
    argument: &str,
    repairs: &mut Repairs,
) -> Result<Vec<String>, String> {
    let name = line.name.as_str();
    if matches!(name, "if" | "elif") {
        return Ok(macros::tokens(argument));
    }
    let identifier = match directive_identifier(argument) {
        Ok(identifier) => identifier.to_owned(),
        Err(error) => {
            if repairs.recovery == Recovery::Fail {
                return Err(error);
            }
            let (range, message) = match source.directive_argument_range(&line.range) {
                Some(range) => {
                    let alt = if name.starts_with("el") { "elif" } else { "if" };
                    (
                        range,
                        format!(
                            "Expected an identifier after #{name}; use #{alt} for an expression"
                        ),
                    )
                }
                None => (
                    line.range.clone(),
                    format!("Missing identifier after #{name}"),
                ),
            };
            let placeholder = format!("__ultra_uni_unknown_{}", repairs.problems.len());
            repairs.problems.push(Problem { range, message });
            placeholder
        }
    };
    let mut tokens = vec!["defined".into(), "(".into(), identifier, ")".into()];
    if matches!(name, "ifndef" | "elifndef") {
        tokens.insert(0, "!".into());
    }
    Ok(tokens)
}

fn directive_identifier(argument: &str) -> Result<&str, String> {
    let first = lexical::Tokens::new(argument)
        .next()
        .map(|(_, t)| t)
        .unwrap_or("");
    if lexical::identifier(first) {
        Ok(first)
    } else {
        Err("missing preprocessor identifier".into())
    }
}

/// A conditional group as written: the directives that open its arms, in order, and its
/// `#endif`.
#[derive(Clone)]
pub struct Conditional {
    pub arms: Vec<ArmDirective>,
    /// The header of the `#endif`, after which the code is active exactly when the code before
    /// the group's `#if` is.
    pub end: usize,
    /// Whether the group has an `#else`, so that some arm is active whenever the group is.
    pub has_else: bool,
}

#[derive(Clone)]
pub struct ArmDirective {
    /// The header that opens the arm, whose region `Selection::active` reports.
    pub header: usize,
    /// The directive, without its line terminator.
    pub directive: Range<usize>,
    /// The code between the directive and the next directive of the group.
    pub code: Range<usize>,
    /// The condition of an `#if` or `#elif`, as written apart from comments.
    pub condition: Option<String>,
    pub is_else: bool,
}

impl Directives<'_> {
    /// Every directive line with its indentation and line terminator.
    pub fn lines(&self) -> impl Iterator<Item = (Range<usize>, &str)> {
        (self.source.directives().iter())
            .map(|line| (line.line_start..line.range.end, line.name.as_str()))
    }

    /// Where each `#define` starts, in order.
    pub fn definitions(&self) -> impl Iterator<Item = usize> {
        (self.headers.iter())
            .filter(|header| matches!(header.directive, Directive::Define(_)))
            .map(|header| header.range.start)
    }

    /// For each header, whether it opens an arm that holds code, directly or in a nested arm
    /// that does. Arms that hold only directives and comments are not.
    pub fn arms_with_code(&self) -> Vec<bool> {
        let code = self.source.code;
        let mut directive_lines = (self.source.directives().iter())
            .map(|line| line.range.clone())
            .peekable();
        let mut holds_code = vec![false; self.headers.len()];
        // The open arms, innermost last, each with whether its group holds code so far.
        let mut open: Vec<(usize, bool)> = Vec::new();
        for (i, header) in self.headers.iter().enumerate() {
            match header.directive {
                Directive::If(_) => open.push((i, false)),
                Directive::Elif(_) | Directive::Else => {
                    if let Some((arm, _)) = open.last_mut() {
                        *arm = i;
                    }
                }
                Directive::End => {
                    if let Some((_, nested)) = open.pop()
                        && nested
                        && let Some((arm, group)) = open.last_mut()
                    {
                        holds_code[*arm] = true;
                        *group = true;
                    }
                }
                _ => {}
            }
            let end = (self.headers.get(i + 1)).map_or(code.len(), |next| next.range.start);
            if has_code(code, header.range.end..end, &mut directive_lines)
                && let Some((arm, group)) = open.last_mut()
            {
                holds_code[*arm] = true;
                *group = true;
            }
        }
        holds_code
    }

    /// The conditional groups, in the order of their `#if`.
    pub fn conditionals(&self) -> Vec<Conditional> {
        let mut groups: Vec<Conditional> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        let code = self.source.code;
        for (i, header) in self.headers.iter().enumerate() {
            let directive = header.range.start
                ..header.range.start
                    + code[header.range.clone()]
                        .trim_end_matches(['\r', '\n'])
                        .len();
            let arm = ArmDirective {
                header: i,
                directive,
                code: header.range.end..header.range.end,
                condition: header.condition.clone(),
                is_else: matches!(header.directive, Directive::Else),
            };
            match header.directive {
                Directive::If(_) => {
                    open.push(groups.len());
                    groups.push(Conditional {
                        arms: vec![arm],
                        end: i,
                        has_else: false,
                    });
                }
                Directive::Elif(_) | Directive::Else | Directive::End => {
                    let group = &mut groups[*open.last().unwrap()];
                    group.arms.last_mut().unwrap().code.end = header.range.start;
                    if matches!(header.directive, Directive::End) {
                        group.end = i;
                        open.pop();
                    } else {
                        group.has_else |= arm.is_else;
                        group.arms.push(arm);
                    }
                }
                _ => {}
            }
        }
        groups
    }
}

/// Whether `range` of `code` holds code outside the directive lines that `directive_lines` yields
/// in order, skipping those that end before `range`.
fn has_code(
    code: &str,
    range: Range<usize>,
    directive_lines: &mut Peekable<impl Iterator<Item = Range<usize>>>,
) -> bool {
    let mut start = range.start;
    while start < range.end {
        while directive_lines.next_if(|line| line.end <= start).is_some() {}
        let stop =
            (directive_lines.peek()).map_or(range.end, |line| line.start.clamp(start, range.end));
        if lexical::has_code(&code[start..stop]) {
            return true;
        }
        start = (directive_lines.peek()).map_or(range.end, |line| line.end.max(stop));
    }
    false
}
