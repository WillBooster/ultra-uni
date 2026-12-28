use super::{BTreeMap, F, Issue, K, Project, Range, Site, Type};
use crate::layout::{TsDirective, ts_directive, ts_directive_lines};

impl Project<'_> {
    pub(super) fn apply_directives(&self, file: usize, issues: &mut Vec<Issue>) {
        let ast = &self.files[file].ast;
        let mut expected = BTreeMap::new();
        let directives = ast.comments.iter().filter(|r| {
            let kind = ts_directive(&ast.src[(*r).clone()]);
            if self.options.report_unused_expect_error && kind == Some(TsDirective::ExpectError) {
                expected.insert(r.start, (*r).clone());
            }
            kind.is_some()
        });
        let targets: BTreeMap<_, _> = ts_directive_lines(ast.src, directives)
            .filter_map(|line| {
                line.target
                    .map(|start| (line.bytes.start, (line.bytes.end, start)))
            })
            .collect();
        issues.retain(|issue| {
            let Some((_, &(end, comment))) = targets.range(..=issue.range.start).next_back() else {
                return true;
            };
            if issue.range.start >= end {
                return true;
            }
            expected.remove(&comment);
            false
        });
        for (start, (end, comment)) in targets {
            if expected.contains_key(&comment) && !self.checked_line(file, start..end) {
                expected.remove(&comment);
            }
        }
        issues.extend(expected.into_values().map(|range| Issue {
            code: 2578,
            range,
            message: "Unused '@ts-expect-error' directive.".into(),
            missing_declaration: false,
        }));
    }

    fn checked_line(&self, file: usize, line: Range<usize>) -> bool {
        let ast = &self.files[file].ast;
        let first = ast
            .nodes
            .partition_point(|node| (node.start as usize) < line.start);
        let mut next = first.max(1);
        let mut checked = false;
        while next < ast.nodes.len() && line.contains(&ast.range(next).start) {
            let id = next;
            if ast.range(id).end > line.end || !self.checked_statement(Site { file, id }) {
                return false;
            }
            checked = true;
            next = ast.last(id) + 1;
        }
        checked
    }

    fn checked_statement(&self, site: Site) -> bool {
        let ast = self.ast(site);
        let id = if ast.kind(site.id) == K::ExportStatement {
            let Some(statement) = ast.first(site.id) else {
                return false;
            };
            statement
        } else {
            site.id
        };
        if ast.kind(id) == K::FunctionDecl {
            let Some(body) = ast.field(id, F::Body) else {
                return false;
            };
            let Some(ret) = ast.first(body) else {
                return false;
            };
            return ast.kind(ret) == K::Return
                && ast.children(body).count() == 1
                && ast
                    .first(ret)
                    .is_some_and(|value| self.checked_value(site.at(value)))
                && ast
                    .field(id, F::Parameters)
                    .is_some_and(|params| ast.first(params).is_none())
                && self.annotation(site.at(id)).is_none();
        }
        ast.is(id, &[K::LexicalDecl, K::VarDecl])
            && ast.first(id).is_some()
            && ast.children(id).all(|item| {
                ast.field(item, F::Name)
                    .is_some_and(|name| ast.kind(name) == K::Ident)
                    && ast
                        .field(item, F::Type)
                        .is_none_or(|ty| self.scalar(site.at(ty)))
                    && ast
                        .field(item, F::Value)
                        .is_some_and(|value| self.checked_value(site.at(value)))
            })
    }

    fn checked_value(&self, value: Site) -> bool {
        self.ast(value)
            .is(value.id, &[K::Str, K::True, K::False, K::Number, K::Ident])
            && self.scalar(value)
    }

    fn scalar(&self, site: Site) -> bool {
        matches!(
            self.infer(site),
            Type::Atom("number" | "string" | "boolean" | "bigint") | Type::Literal(..)
        )
    }
}
