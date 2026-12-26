use super::{Directive, Directives, lexical};
use std::iter::Peekable;
use std::ops::Range;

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
