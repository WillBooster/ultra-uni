use super::{Directive, Directives, Selection};
use crate::{
    brackets::{Located, Search},
    lint::{self, Diagnostic},
    parse::parse,
    view,
};
use std::{collections::HashMap, ops::Range};
use tree_sitter::Node;

// Each solver projection visits every header. Reordering the search paid
// off at nine parse nodes per header (OpenCV cvdef.h), but cost more at
// five (libc++ __config). A long comment does not add work to the solver.
const MIN_NODES_PER_HEADER: usize = 8;

impl Directives<'_> {
    pub fn diagnose(
        &self,
        nodes: usize,
        options: &lint::Options,
        brackets: &mut Search,
    ) -> Result<Vec<Diagnostic>, String> {
        let source = self.source.code;
        let problems = self.problems.iter();
        let mut diagnostics = lint::syntax_errors(
            source,
            problems.map(|problem| (problem.range.clone(), problem.message.clone())),
        );
        // All directive lines, even those hidden in every view, get this whitespace check.
        let outside = self.outside_directive_lines();
        diagnostics.extend(lint::lint(
            self.language,
            source,
            source,
            &outside,
            None,
            options,
        ));
        let mut verified = HashMap::new();
        let selections = self.lint_selections(nodes, &mut verified, options, brackets)?;
        for selection in selections {
            if let Some(checked) = verified.remove(&selection) {
                diagnostics.extend(checked);
            } else {
                diagnostics.extend(
                    self.check_view(&selection, &[], options, brackets)?
                        .expect("an individual view needs no validation"),
                );
            }
        }
        Ok(lint::sorted(diagnostics))
    }

    fn lint_selections(
        &self,
        nodes: usize,
        verified: &mut HashMap<Selection, Vec<Diagnostic>>,
        options: &lint::Options,
        brackets: &mut Search,
    ) -> Result<Vec<Selection>, String> {
        // C binds macro names for later declarations. The C++ grammar binds
        // enclosing class names only.
        if self.language != "cpp" || nodes / MIN_NODES_PER_HEADER < self.headers.len() {
            return Ok(self.coverage()?.selections);
        }
        let mut searched = vec![true; self.headers.len()];
        self.group_definitions(&mut searched);
        let (mut coverage, mut answers) = self.cover_with_answers(&searched)?;
        let missing = self
            .arm_indices()
            .any(|i| !searched[i] && !coverage.selections.iter().any(|s| s.active(i)));
        if !missing {
            return Ok(coverage.selections);
        }
        let together = self.grouped_definitions(&searched);
        self.remove_redundant(&mut coverage.selections, &searched);
        for selection in &coverage.selections {
            let Some(checked) = self.check_view(selection, &together, options, brackets)? else {
                // Pack all arms in source order. Appending separate selections
                // changes which independent arms appear in the same parse.
                searched.fill(true);
                self.pack_arms(&mut coverage, &searched, &mut answers)?;
                break;
            };
            verified.insert(selection.clone(), checked);
        }
        Ok(coverage.selections)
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

    fn check_view(
        &self,
        selection: &Selection,
        together: &[(usize, Range<usize>)],
        options: &lint::Options,
        brackets: &mut Search,
    ) -> Result<Option<Vec<Diagnostic>>, String> {
        let source = self.source.code;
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
        let corrected = brackets.correct(input.code());
        let text = corrected.as_ref().map_or(input.code(), |it| &it.text);
        let (_, tree) = parse(self.language, text)?;
        if !together.is_empty()
            && !tree
                .as_ref()
                .is_some_and(|t| standalone(t.root_node(), together, corrected.as_ref()))
        {
            return Ok(None);
        }
        let hidden = self.hidden(selection);
        let view = lint::View {
            source,
            code: input.code(),
            hidden: &hidden,
            tree,
            corrected,
        };
        let diagnostics = lint::lint_configuration(self.language, view, options, brackets);
        Ok(Some(diagnostics))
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
fn standalone(root: Node, together: &[(usize, Range<usize>)], corrected: Option<&Located>) -> bool {
    let original = |node: Node| {
        let range = node.byte_range();
        corrected.map_or_else(|| range.clone(), |it| it.original(&range))
    };
    let mut cursor = root.walk();
    let mut nodes = root.children(&mut cursor);
    for (_, range) in together {
        let Some(node) = nodes.find(|&n| original(n).end > range.start) else {
            return false;
        };
        if original(node) != *range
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
