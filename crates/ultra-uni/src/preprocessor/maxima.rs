// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/preprocessor/mod.rs, factor.rs, and factor/statements.rs), licensed under
// Apache-2.0. Modified: the search maximizes ultra-uni's file metrics, and a component of complete
// statements sums the gains of the pieces that share no condition input instead of measuring
// combined witnesses per function.

mod scoped;
mod shared;

use super::components::components;
use super::structure::{Group, Structure};
use super::{
    Component, Directive, Directives, Environment, Search, Selection, WORK_LIMIT_ERROR,
    dependencies, project,
};
use crate::language::Profile;
use smtlite::Model;
use std::collections::BTreeSet;

/// Additive metrics sum the contributions of independent code; `nesting` is a maximum.
#[derive(Clone, Copy, Default)]
pub struct Scores {
    pub functions: u64,
    pub cyclomatic: u64,
    pub cognitive: u64,
    pub nesting: u64,
}

impl Scores {
    /// Adds what `best`, a configuration of independent code, gains over `base`.
    fn add_gain(&mut self, best: Self, base: Self) {
        self.functions += best.functions - base.functions;
        self.cyclomatic += best.cyclomatic - base.cyclomatic;
        self.cognitive += best.cognitive - base.cognitive;
        self.nesting = self.nesting.max(best.nesting);
    }

    fn max(self, other: Self) -> Self {
        Self {
            functions: self.functions.max(other.functions),
            cyclomatic: self.cyclomatic.max(other.cyclomatic),
            cognitive: self.cognitive.max(other.cognitive),
            nesting: self.nesting.max(other.nesting),
        }
    }
}

impl Directives<'_> {
    /// The maximum of each metric over the feasible configurations, which `measure` scores. Code
    /// whose directives cannot change the metrics keeps one configuration.
    pub fn maxima(
        &self,
        profile: &Profile,
        mut measure: impl FnMut(&Selection) -> Result<Scores, String>,
    ) -> Result<Scores, String> {
        let layout = self.source.declaration_layout();
        let structure =
            Structure::read(&self.source, &layout, &self.headers, self.language, profile)?;
        let live = dependencies::required(&self.headers, &structure, |i| structure.relevant[i]);
        let mut search = self.search(live);
        let fixed = vec![None; self.headers.len()];
        let baseline = search.baseline()?;
        let models = vec![&baseline; fixed.len()];
        let focus = vec![true; fixed.len()];
        let budget = search.remaining;
        let mut partition = Partition {
            structure: &structure,
            prefer_splits: false,
        };
        let result = partition.maximize(&mut search, &fixed, &models, &focus, &mut measure);
        if result
            .as_ref()
            .is_err_and(|error| error == WORK_LIMIT_ERROR)
            && search.used_regions
        {
            search.remaining = budget;
            search.held.clear();
            partition.prefer_splits = true;
            return partition.maximize(&mut search, &fixed, &models, &focus, &mut measure);
        }
        result
    }
}

/// How a component that cannot be maximized directly is divided.
#[derive(Clone, Copy)]
enum Split<'a> {
    /// Decide the definedness of these names.
    Symbols(&'a [String]),
    /// Decide which arm of the group with these tests is active.
    Arms(&'a [usize]),
    /// Decide which arm of each of these groups is active.
    Residual(&'a [&'a [usize]]),
}

struct Partition<'a> {
    structure: &'a Structure,
    /// Whether to split before trying a scoped maximum, after a scoped maximum reached the limit.
    prefer_splits: bool,
}

impl Partition<'_> {
    fn maximize(
        &self,
        search: &mut Search<'_>,
        fixed: &[Option<bool>],
        models: &[&Model],
        focus: &[bool],
        measure: &mut impl FnMut(&Selection) -> Result<Scores, String>,
    ) -> Result<Scores, String> {
        let owners = if self.structure.complete {
            components(
                search.headers,
                &self.structure.scopes,
                fixed,
                search.language,
                &search.live,
                &search.held,
            )
        } else {
            vec![0; search.headers.len()]
        };
        let root = Component {
            owners: &owners,
            index: owners[0],
            baseline: models,
            fixed,
        };
        let mut base = Scores::default();
        search
            .explore(root, true, |selection| {
                base = measure(selection)?;
                Ok(true)
            })?
            .ok_or("No feasible preprocessor configuration")?;
        let mut total = base;
        let indices: BTreeSet<_> = owners
            .iter()
            .zip(focus)
            .zip(&self.structure.relevant)
            .filter(|((_, enabled), relevant)| **enabled && **relevant)
            .map(|((&owner, _), _)| owner)
            .collect();
        for index in indices {
            let component = Component {
                owners: &owners,
                index,
                baseline: models,
                fixed,
            };
            let best = self.component_maximum(search, component, base, measure)?;
            total.add_gain(best, base);
        }
        Ok(total)
    }

    // code-gauge-allow functionNcss -- each split of code-gauge's order returns as soon as it decides the component
    // code-gauge-allow functionCognitiveComplexity -- each split of code-gauge's order returns as soon as it decides the component
    fn component_maximum(
        &self,
        search: &mut Search<'_>,
        component: Component<'_>,
        mut best: Scores,
        measure: &mut impl FnMut(&Selection) -> Result<Scores, String>,
    ) -> Result<Scores, String> {
        if let Some(total) = self.statements(search, component, best, measure)? {
            return Ok(total);
        }
        let separator = shared::separator(self.structure, search, component);
        let can_partition = component.fixed.iter().flatten().take(32).count() < 32;
        let gate = can_partition
            .then(|| self.gate(search, component))
            .flatten();
        let residual = can_partition
            .then(|| residual(self.structure, search, component))
            .flatten();
        let candidates = [
            separator.as_deref().map(Split::Symbols),
            gate.map(Split::Arms),
            residual.as_deref().map(Split::Residual),
        ];
        let split = scoped::choose_split(self.structure, search, component, &candidates);
        if !self.prefer_splits || split.is_none() {
            let budget = search.remaining;
            match scoped::maximum(self.structure, search, component, split, measure) {
                Ok(Some(total)) => return Ok(total),
                Ok(None) => {}
                Err(error) if self.prefer_splits && error == WORK_LIMIT_ERROR => {
                    search.remaining = budget;
                }
                Err(error) => return Err(error),
            }
        }
        if let Some(Split::Symbols(symbols)) = split {
            let symbol = &symbols[0];
            for value in [false, true] {
                search.held.insert(symbol.clone(), value);
                best = best.max(
                    self.conditioned(search, component, measure)?
                        .unwrap_or_default(),
                );
            }
            search.held.remove(symbol);
            return Ok(best);
        }
        let tests = match split {
            Some(Split::Residual(groups)) => Some(groups[0]),
            Some(Split::Arms(tests)) => Some(tests),
            _ => None,
        };
        let Some(tests) = tests else {
            search.explore(component, true, |selection| {
                best = best.max(measure(selection)?);
                Ok(false)
            })?;
            return Ok(best);
        };
        for arm in 0..=tests.len() {
            let mut choices = component.fixed.to_vec();
            for (j, &test) in tests.iter().enumerate() {
                choices[test] = Some(j == arm);
            }
            let alternative = Component {
                fixed: &choices,
                ..component
            };
            if let Some(score) = self.conditioned(search, alternative, measure)? {
                best = best.max(score);
            }
        }
        Ok(best)
    }

    /// Splits a component whose groups all hold complete statements of one block, which contribute
    /// to the metrics independently of each other, into the pieces that share no condition input,
    /// and sums the gains of the pieces over `base`. Returns `None` when the component stays whole.
    fn statements(
        &self,
        search: &mut Search<'_>,
        component: Component<'_>,
        base: Scores,
        measure: &mut impl FnMut(&Selection) -> Result<Scores, String>,
    ) -> Result<Option<Scores>, String> {
        if !self.structure.complete {
            return Ok(None);
        }
        let mut tests = Vec::new();
        for group in active_groups(self.structure, search, component) {
            if !group.neutral && group.statements.is_none() {
                return Ok(None);
            }
            tests.extend(group.tests.iter().copied());
        }
        let mut owners = components(
            search.headers,
            &[],
            component.fixed,
            search.language,
            &search.live,
            &search.held,
        );
        for (owner, &original) in owners.iter_mut().zip(component.owners) {
            if original != component.index {
                *owner = usize::MAX;
            }
        }
        let pieces: BTreeSet<_> = tests.iter().map(|&i| owners[i]).collect();
        if pieces.len() < 2 {
            return Ok(None);
        }
        let mut total = base;
        for index in pieces {
            let piece = Component {
                owners: &owners,
                index,
                ..component
            };
            let mut best = base;
            search.explore(piece, true, |selection| {
                best = best.max(measure(selection)?);
                Ok(false)
            })?;
            total.add_gain(best, base);
        }
        Ok(Some(total))
    }

    fn conditioned(
        &self,
        search: &mut Search,
        component: Component,
        measure: &mut impl FnMut(&Selection) -> Result<Scores, String>,
    ) -> Result<Option<Scores>, String> {
        let Some((unchanged, assignment)) = self.feasible_assignment(search, component)? else {
            return Ok(None);
        };
        let members: Vec<_> = component
            .owners
            .iter()
            .map(|&o| o == component.index)
            .collect();
        let selected: Vec<_> = component
            .baseline
            .iter()
            .zip(&members)
            .map(|(&old, &inside)| {
                if inside && !unchanged {
                    &assignment
                } else {
                    old
                }
            })
            .collect();
        self.maximize(search, component.fixed, &selected, &members, measure)
            .map(Some)
    }

    fn feasible_assignment(
        &self,
        search: &mut Search,
        component: Component,
    ) -> Result<Option<(bool, Model)>, String> {
        let needed = dependencies::required(search.headers, self.structure, |i| {
            component.fixed[i].is_some()
        });
        if needed == search.live {
            return search.explore(component, true, |_| Ok(true));
        }
        let all = std::mem::replace(&mut search.live, needed);
        let seed = search.explore(component, true, |_| Ok(true));
        search.live = all;
        let Some((unchanged, model)) = seed? else {
            return Ok(None);
        };
        let mut env = Environment::new(search.language, &search.held)?;
        search.charge_projection()?;
        if project(
            search,
            &mut env,
            (!unchanged).then_some(&model),
            &mut Vec::new(),
            component,
            &[],
        )?
        .is_some()
        {
            return Ok(Some((unchanged, model)));
        }
        search.explore(component, true, |_| Ok(true))
    }

    /// The tests of the outermost group around a gate whose nested groups fall into several
    /// components once the group's arm is decided.
    fn gate(&self, search: &Search<'_>, component: Component<'_>) -> Option<&[usize]> {
        for &id in &self.structure.gates {
            let group = &self.structure.groups[id];
            let opener = group.tests[0];
            if !search.live[opener]
                || component.owners[opener] != component.index
                || component.fixed[opener].is_some()
            {
                continue;
            }
            let ancestors = self.unfixed_ancestors(id, component);
            let Some(&outer) = ancestors.last() else {
                continue;
            };
            let mut fixed = component.fixed.to_vec();
            for a in ancestors {
                fixed[self.structure.groups[a].tests[0]] = Some(true);
            }
            let split = components(
                search.headers,
                &self.structure.scopes,
                &fixed,
                search.language,
                &search.live,
                &search.held,
            );
            let mut children = (opener + 1..group.end)
                .filter(|&i| {
                    search.live[i]
                        && component.owners[i] == component.index
                        && matches!(search.headers[i].directive, Directive::If(_))
                        && component.fixed[i].is_none()
                })
                .map(|i| split[i]);
            if children
                .next()
                .is_some_and(|first| children.any(|owner| owner != first))
            {
                return Some(&self.structure.groups[outer].tests);
            }
        }
        None
    }

    fn unfixed_ancestors(&self, id: usize, component: Component<'_>) -> Vec<usize> {
        let mut ancestors = Vec::new();
        let mut candidate = Some(id);
        while let Some(next) = candidate {
            let g = &self.structure.groups[next];
            if component.fixed[g.tests[0]].is_some() {
                break;
            }
            if self.structure.gates.binary_search(&next).is_err() {
                ancestors.clear();
                break;
            }
            ancestors.push(next);
            candidate = g.parent;
        }
        ancestors
    }
}

/// The tests of the groups without complete statements, when several groups have them.
fn residual<'a>(
    structure: &'a Structure,
    search: &Search,
    component: Component,
) -> Option<Vec<&'a [usize]>> {
    if !structure.complete {
        return None;
    }
    let mut complete = 0;
    let mut residual = Vec::new();
    for group in active_groups(structure, search, component) {
        if group.statements.is_some() {
            complete += 1;
        } else if !group.neutral {
            residual.push(group.tests.as_slice());
        }
    }
    (complete > 1 && !residual.is_empty()).then_some(residual)
}

fn active_groups<'a, 's>(
    structure: &'a Structure,
    search: &'s Search,
    component: Component<'s>,
) -> impl Iterator<Item = &'a Group> + 's
where
    'a: 's,
{
    structure.groups.iter().filter(move |group| {
        let first = group.tests[0];
        search.live[first]
            && component.owners[first] == component.index
            && component.fixed[first].is_none()
    })
}
