use super::{Directive, Directives, Selection};
use crate::{
    lint::{self, Diagnostic},
    parse::parse,
    view,
};
use std::ops::Range;
use tree_sitter::Node;

impl Directives<'_> {
    pub fn diagnose(&self) -> Result<Vec<Diagnostic>, String> {
        let source = self.source.code;
        let problems = self.problems.iter();
        let mut diagnostics = lint::syntax_errors(
            source,
            problems.map(|problem| (problem.range.clone(), problem.message.clone())),
        );
        // All directive lines, even those hidden in every view, get this whitespace check.
        let outside = self.outside_directive_lines();
        diagnostics.extend(lint::lint(self.language, source, source, &outside, None));
        let mut searched = vec![true; self.headers.len()];
        // C binds macro names for later declarations. The C++ grammar binds
        // enclosing class names only.
        if self.language == "cpp" {
            self.group_definitions(&mut searched);
        }
        let mut coverage = self.coverage_of(&searched)?;
        let missing = self
            .arm_indices()
            .any(|i| !searched[i] && !coverage.selections.iter().any(|s| s.active(i)));
        let mut checked = 0;
        if missing {
            let together = self.grouped_definitions(&searched);
            self.remove_redundant(&mut coverage.selections, &searched);
            checked = self.check_views(&coverage.selections, &together, &mut diagnostics)?;
            if checked == coverage.selections.len() {
                return Ok(lint::sorted(diagnostics));
            }
            // A definition inside a statement needs the individual views. Search
            // only the remaining arms, using the same solver and work budget.
            for arm in &mut searched {
                *arm = !*arm;
            }
            self.extend_coverage(&mut coverage, &searched)?;
        }
        let selections = coverage.selections;
        drop(coverage.space);
        // Coverage extension only appends. Earlier views already established
        // that every added definition in their own parse stands alone.
        self.check_views(&selections[checked..], &[], &mut diagnostics)?;
        Ok(lint::sorted(diagnostics))
    }

    fn grouped_definitions(&self, searched: &[bool]) -> Vec<(usize, Range<usize>)> {
        self.headers
            .iter()
            .enumerate()
            .filter(|(i, h)| {
                !searched[*i] && matches!(h.directive, Directive::Define(_) | Directive::Undef(_))
            })
            .map(|(i, h)| (i, h.range.clone()))
            .collect()
    }

    // The parser can see all the lines of a group holding only definitions at
    // once. The solver still evaluates each definition in its own arm, because
    // it can change which code is feasible elsewhere.
    fn group_definitions(&self, searched: &mut [bool]) {
        let mut open = Vec::new();
        let mut ends = vec![0; self.headers.len()];
        let mut earliest = 0;
        let mut definition = 0;
        for (i, header) in self.headers.iter().enumerate() {
            match header.directive {
                Directive::If(_) => open.push(i),
                Directive::End => {
                    let start = open.pop().unwrap();
                    if start >= earliest && definition > start {
                        ends[start] = i + 1;
                    }
                }
                Directive::Define(_) | Directive::Undef(_) => definition = i,
                Directive::Elif(_) | Directive::Else => {}
                Directive::Error | Directive::Line(_) => earliest = i + 1,
            }
            if let Some(next) = self.headers.get(i + 1) {
                let gap = &self.source.code[header.range.end..next.range.start];
                if !gap
                    .trim_start_matches(['\r', '\n'])
                    .bytes()
                    .all(|b| matches!(b, b' ' | b'\t'))
                {
                    earliest = i + 1;
                }
            }
        }
        let mut through = 0;
        for (i, end) in ends.into_iter().enumerate() {
            through = through.max(end);
            searched[i] = i >= through;
        }
    }

    fn check_views(
        &self,
        selections: &[Selection],
        together: &[(usize, Range<usize>)],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<usize, String> {
        let source = self.source.code;
        for (index, selection) in selections.iter().enumerate() {
            let mut union;
            let selection = if together.is_empty() {
                selection
            } else {
                union = selection.clone();
                for (i, _) in together {
                    union.kept[*i] = true;
                }
                &union
            };
            let input = view(source, self.excluded(selection))?;
            let (_, tree) = parse(self.language, input.code())?;
            if !together.is_empty()
                && !tree
                    .as_ref()
                    .is_some_and(|t| standalone(t.root_node(), together))
            {
                return Ok(index);
            }
            let hidden = self.hidden(selection);
            diagnostics.extend(lint::lint(
                self.language,
                source,
                input.code(),
                &hidden,
                tree.as_ref(),
            ));
        }
        Ok(selections.len())
    }

    fn remove_redundant(&self, selections: &mut Vec<Selection>, searched: &[bool]) {
        let arms: Vec<_> = self.arm_indices().filter(|&i| searched[i]).collect();
        let mut counts = vec![0; self.headers.len()];
        for s in selections.iter() {
            for &i in &arms {
                counts[i] += usize::from(s.active(i));
            }
        }
        let mut base = true;
        selections.retain(|s| {
            if std::mem::take(&mut base) || arms.iter().any(|&i| counts[i] == 1 && s.active(i)) {
                return true;
            }
            for &i in &arms {
                counts[i] -= usize::from(s.active(i));
            }
            false
        });
    }
}

// C++ macros do not expand in the grammar. A definition that the parser
// puts inside a statement or that needs error recovery is not independent.
fn standalone(root: Node, together: &[(usize, Range<usize>)]) -> bool {
    let mut cursor = root.walk();
    let mut nodes = root.children(&mut cursor);
    for (_, range) in together {
        let Some(node) = nodes.find(|n| n.end_byte() > range.start) else {
            return false;
        };
        if node.byte_range() != *range
            || node.has_error()
            || !matches!(
                node.kind(),
                "preproc_def" | "preproc_function_def" | "preproc_call"
            )
        {
            return false;
        }
    }
    true
}
