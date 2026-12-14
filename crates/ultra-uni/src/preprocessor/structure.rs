// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/preprocessor/structure.rs and structure/statements.rs), licensed under Apache-2.0.
// Modified: scopes follow ultra-uni's metric definitions and views come from `SourceView`.

mod statements;

use super::{Directive, Header, lexical::Source};
use crate::language::Profile;
use std::ops::Range;
use tree_sitter::{Node, SourceView};

pub(super) struct Group {
    pub tests: Vec<usize>,
    pub end: usize,
    pub parent: Option<usize>,
    arms: Vec<Arm>,
    width: usize,
    /// The block whose complete statements every arm holds in every view, if any.
    pub statements: Option<Range<usize>>,
    /// Whether no arm holds code or changes the macro environment.
    pub neutral: bool,
    /// Whether an arm defines, undefines, or errors, or sets the line.
    pub changes_environment: bool,
    splittable: bool,
}

#[derive(Default)]
struct Arm {
    width: usize,
}

pub(super) struct Structure {
    /// Code whose metrics depend on its context: a group inside or across one joins the others.
    pub scopes: Vec<Range<usize>>,
    /// Whether the code of each `#if` group can change a metric.
    pub relevant: Vec<bool>,
    pub groups: Vec<Group>,
    /// Groups that no scope crosses, which a split may decide before the groups inside them.
    pub gates: Vec<usize>,
    /// Whether every view parsed into separable scopes; otherwise all groups form one component.
    pub complete: bool,
}

impl Structure {
    /// The groups alone, for following the dependencies of conditions.
    pub fn groups(headers: &[Header]) -> Self {
        Self {
            scopes: Vec::new(),
            relevant: vec![true; headers.len()],
            groups: branches(headers).0,
            gates: Vec::new(),
            complete: true,
        }
    }

    pub fn read(
        source: &Source,
        layout: &str,
        headers: &[Header],
        language: &str,
        profile: &Profile,
    ) -> Result<Self, String> {
        let (groups, starts, width) = branches(headers);
        let mut result = Self {
            scopes: Vec::new(),
            relevant: vec![true; headers.len()],
            groups,
            gates: Vec::new(),
            complete: false,
        };
        if layout.len().saturating_mul(width) > 128 * 1024 * 1024 {
            return Ok(result);
        }
        let mut effects = Vec::new();
        for view in 0..width {
            let excluded = result.excluded(source, headers, &starts, view);
            let view = SourceView::selected(source.code, excluded)
                .map_err(|index| format!("Invalid exclusion at index {index}"))?;
            let (_, tree) = crate::parse(language, view.code())
                .map_err(|_| "Could not parse a preprocessor configuration")?;
            let tree = tree.ok_or("Could not parse a preprocessor configuration")?;
            statements::record(
                &mut result.groups,
                headers,
                tree.root_node(),
                view.code(),
                profile,
            );
            if !result.record(
                tree.root_node(),
                view.code(),
                profile,
                headers,
                &mut effects,
            ) {
                return Ok(result);
            }
        }
        merge_ranges(&mut result.scopes);
        merge_ranges(&mut effects);
        result.relevant = affected(headers, layout.len(), &effects);
        let effects = group_effects(layout, headers);
        for (id, group) in result.groups.iter_mut().enumerate() {
            let span = headers[group.tests[0]].range.start..headers[group.end].range.end;
            let (before, after) = (effects[group.tests[0]], effects[group.end]);
            group.changes_environment = before.0 != after.0;
            group.neutral = !group.changes_environment && before.1 == after.1;
            if !crosses(&result.scopes, span) {
                result.gates.push(id);
            }
        }
        result.complete = true;
        Ok(result)
    }

    /// Hides every directive line and the arms that `view` does not choose, without evaluating
    /// any condition.
    fn excluded(
        &self,
        source: &Source,
        headers: &[Header],
        starts: &[usize],
        view: usize,
    ) -> Vec<Range<usize>> {
        let mut ranges: Vec<Range<usize>> = source
            .directives()
            .iter()
            .map(|directive| directive.range.clone())
            .collect();
        let mut choices = Vec::new();
        let mut active = true;
        let mut selection = view;
        let mut end = 0;
        for (i, h) in headers.iter().enumerate() {
            if !active {
                ranges.push(end..h.range.start);
            }
            end = h.range.end;
            match h.directive {
                Directive::If(_) => {
                    let group = &self.groups[starts[i]];
                    let (chosen, local) = group.choice(selection);
                    choices.push((active, selection, chosen, 0));
                    selection = local;
                    active = active && chosen == 0;
                }
                Directive::Else | Directive::Elif(_) => {
                    let (parent, _, chosen, arm) = choices.last_mut().unwrap();
                    *arm += 1;
                    active = *parent && *arm == *chosen;
                }
                Directive::End => {
                    let (parent, outer, _, _) = choices.pop().unwrap();
                    active = parent;
                    selection = outer;
                }
                _ => {}
            }
        }
        ranges.sort_unstable_by_key(|range| range.start);
        super::join(ranges)
    }

    fn record(
        &mut self,
        root: Node<'_>,
        code: &str,
        profile: &Profile,
        headers: &[Header],
        effects: &mut Vec<Range<usize>>,
    ) -> bool {
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            let span = node.byte_range();
            if crate::metrics::is_function_definition(node, profile)
                || node.kind() == "global_statement"
            {
                self.scopes.push(span.clone());
                effects.push(span);
                continue;
            }
            if node.kind() == "compound_statement"
                && node.parent().is_some_and(|parent| {
                    matches!(parent.kind(), "translation_unit" | "declaration_list")
                })
            {
                return false;
            }
            if let Some(range) = uncertain_or_measured(node, profile, headers) {
                effects.push(range.clone());
                self.scopes.push(range);
            }
            pending.extend(node.named_children(&mut node.walk()));
            if node
                .child_by_field_name("operator")
                .is_some_and(|op| profile.logical_operators.contains(&&code[op.byte_range()]))
            {
                effects.push(node.byte_range());
            }
        }
        true
    }
}

fn uncertain_or_measured(
    node: Node<'_>,
    profile: &Profile,
    headers: &[Header],
) -> Option<Range<usize>> {
    let node = if node.is_missing() {
        node.parent()?
    } else {
        node
    };
    let kind = node.kind();
    (node.has_error()
        && (node.is_error()
            || node
                .children(&mut node.walk())
                .any(|child| child.is_missing()))
        || crosses_declaration(node, headers)
        || profile.branches.contains(&kind)
        || profile.chained_branches.contains(&kind)
        || profile.alternative_branches.contains(&kind)
        || profile.switches.contains(&kind)
        || profile.cases.contains(&kind))
    .then(|| node.byte_range())
}

fn crosses_declaration(node: Node<'_>, headers: &[Header]) -> bool {
    if !matches!(
        node.kind(),
        "declaration" | "field_declaration" | "method_declaration"
    ) {
        return false;
    }
    let next = headers.partition_point(|h| h.range.start <= node.start_byte());
    headers
        .get(next)
        .is_some_and(|h| h.range.end < node.end_byte())
}

impl Group {
    fn choice(&self, selection: usize) -> (usize, usize) {
        let mut local = selection % self.width;
        for (i, arm) in self.arms.iter().enumerate() {
            if local < arm.width {
                return (i, local);
            }
            local -= arm.width;
        }
        unreachable!()
    }

    fn finish(&mut self, end: usize) -> usize {
        self.end = end;
        if self.tests.len() == self.arms.len() {
            self.arms.push(Arm { width: 1 });
        }
        self.width = self.arms.iter().map(|arm| arm.width).sum();
        self.width
    }

    fn new(parent: Option<usize>, opener: usize) -> Self {
        Self {
            parent,
            tests: vec![opener],
            end: opener,
            arms: vec![Arm { width: 1 }],
            width: 0,
            statements: None,
            neutral: false,
            changes_environment: false,
            splittable: true,
        }
    }
}

fn branches(headers: &[Header]) -> (Vec<Group>, Vec<usize>, usize) {
    let mut groups = Vec::<Group>::new();
    let mut open = Vec::new();
    let mut starts = vec![0; headers.len()];
    let mut width = 1;
    for (i, h) in headers.iter().enumerate() {
        match h.directive {
            Directive::If(_) => {
                let id = groups.len();
                starts[i] = id;
                groups.push(Group::new(open.last().copied(), i));
                open.push(id);
            }
            Directive::Elif(_) | Directive::Else => {
                let group = &mut groups[*open.last().unwrap()];
                group.arms.push(Arm { width: 1 });
                if matches!(h.directive, Directive::Elif(_)) {
                    group.tests.push(i);
                }
            }
            Directive::End => {
                let group = &mut groups[open.pop().unwrap()];
                let w = group.finish(i);
                if let Some(&parent) = open.last() {
                    let arm = groups[parent].arms.last_mut().unwrap();
                    arm.width = arm.width.max(w);
                } else {
                    width = width.max(w);
                }
            }
            _ => {}
        }
    }
    (groups, starts, width)
}

/// For each header, how many environment changes and code gaps precede it.
fn group_effects(code: &str, headers: &[Header]) -> Vec<(usize, usize)> {
    let mut environment = 0;
    let mut content = 0;
    headers
        .iter()
        .enumerate()
        .map(|(i, header)| {
            let before = (environment, content);
            if matches!(
                header.directive,
                Directive::Define(_) | Directive::Undef(_) | Directive::Line(_) | Directive::Error
            ) {
                environment += 1;
            }
            if let Some(next) = headers.get(i + 1)
                && !code[header.range.end..next.range.start].trim().is_empty()
            {
                content += 1;
            }
            before
        })
        .collect()
}

fn crosses(scopes: &[Range<usize>], span: Range<usize>) -> bool {
    let start = scopes.partition_point(|scope| scope.end <= span.start);
    scopes[start..]
        .iter()
        .take_while(|scope| scope.start < span.end)
        .any(|scope| scope.start < span.start || scope.end > span.end)
}

fn merge_ranges(spans: &mut Vec<Range<usize>>) {
    spans.sort_unstable_by_key(|r| (r.start, r.end));
    let mut merged = Vec::<Range<usize>>::new();
    for r in spans.drain(..) {
        if let Some(last) = merged.last_mut().filter(|last| last.end > r.start) {
            last.end = last.end.max(r.end);
        } else {
            merged.push(r);
        }
    }
    *spans = merged;
}

fn affected(headers: &[Header], end: usize, effects: &[Range<usize>]) -> Vec<bool> {
    let mut flags = vec![false; headers.len()];
    let mut enclosing = Vec::new();
    for (i, h) in headers.iter().enumerate() {
        match h.directive {
            Directive::If(_) => enclosing.push(i),
            Directive::End => {
                enclosing.pop();
            }
            _ => {}
        }
        if let Some(&opener) = enclosing.last() {
            let next = headers.get(i + 1).map_or(end, |h| h.range.start);
            let first = effects.partition_point(|r| r.end <= h.range.end);
            flags[opener] |= effects.get(first).is_some_and(|r| r.start < next);
        }
    }
    flags
}
