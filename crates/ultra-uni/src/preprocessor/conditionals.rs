use super::{Directive, Directives};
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
