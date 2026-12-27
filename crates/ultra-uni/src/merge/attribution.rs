use super::{Function, LineIndex, Merged, Origin, Total};
use crate::functions::Contribution;

impl Merged {
    pub(super) fn attribute(&mut self, lines: &LineIndex, roots: &[usize], totals: &[Total]) {
        for increment in &self.increments {
            let Some(owner) = increment.place.function else {
                continue;
            };
            let (start, kind) = match increment.origin {
                Origin::Node { start, .. } => (start, "syntax"),
                Origin::Logical(start) => (start, "logical"),
                Origin::Directive(start) => (start, "directive"),
                Origin::DirectiveLine(_) | Origin::TopLevel => continue,
            };
            let function = &mut self.functions[roots[owner]];
            let points = function.cognitive(
                increment.score.cognitive(&increment.place),
                u64::from(increment.score.nested),
            );
            function.contribute(lines, start, points, kind);
        }
        for (index, &root) in roots.iter().enumerate().rev() {
            if root != index {
                continue;
            }
            let function = &mut self.functions[index];
            let total = &totals[index];
            function.finish_contributions(lines, total);
            if let Some(parent) = function.parent {
                // Copying each nested point to all enclosing functions would make
                // the output quadratic even for a single deeply nested statement.
                let start = function.range.start;
                let outer = &mut self.functions[roots[parent]];
                let points = outer.cognitive(total.cognitive, total.nested);
                outer.contribute(lines, start, points, "nested-function");
            }
        }
    }
}

impl Function {
    fn contribute(&mut self, lines: &LineIndex, start: usize, points: u64, kind: &'static str) {
        if points > 0 {
            self.details
                .as_mut()
                .unwrap()
                .cognitive_contributions
                .push(Contribution {
                    start: lines.position(start),
                    points,
                    kind,
                });
        }
    }

    fn finish_contributions(&mut self, lines: &LineIndex, total: &Total) {
        let expected = self.cognitive(total.cognitive, total.nested);
        let contributions = &mut self.details.as_mut().unwrap().cognitive_contributions;
        if contributions.iter().map(|item| item.points).sum::<u64>() == expected {
            contributions.sort_by_key(|item| item.start);
        } else {
            // Merged headers can put a shared function at different depths.
            // Its one outer-depth discount may then apply only to the aggregate.
            contributions.clear();
            self.contribute(lines, self.range.start, expected, "function");
        }
    }
}
