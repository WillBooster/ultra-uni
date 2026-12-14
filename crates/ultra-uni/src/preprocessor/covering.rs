// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/preprocessor/mod.rs), licensed under Apache-2.0. Modified: the search, which
// code-gauge uses to maximize metrics, chooses a covering set of configurations instead.

use super::components::components;
use super::structure::Structure;
use super::{Component, Directive, Directives, NO_FEASIBLE_ERROR, Search, Selection, dependencies};
use smtlite::Model;
use std::collections::BTreeMap;

impl Directives<'_> {
    /// Feasible configurations in which every arm that any feasible configuration activates is
    /// active at least once. Each independent group of conditions contributes at most one
    /// configuration per arm, and the groups share configurations.
    pub fn covering(&self) -> Result<Vec<Selection>, String> {
        self.feasible(|| self.cover())
    }

    fn cover(&self) -> Result<Vec<Selection>, String> {
        let count = self.headers.len();
        let mut search = self.search(vec![true; count]);
        let none = vec![None; count];
        let owners = components(
            &self.headers,
            &[],
            &none,
            self.language,
            &search.live,
            &search.held,
        );
        let groups = Structure::groups(&self.headers);
        let baseline = search.baseline()?;
        let models = vec![&baseline; count];
        let base = search
            .project_with(&models, &owners)?
            .ok_or(NO_FEASIBLE_ERROR)?;
        let mut covered = base.regions.clone();
        let mut chosen: BTreeMap<usize, Vec<Model>> = BTreeMap::new();
        for (arm, header) in self.headers.iter().enumerate() {
            let opens = matches!(
                header.directive,
                Directive::If(_) | Directive::Elif(_) | Directive::Else
            );
            if covered[arm] || !opens || self.errors_rule_out.get() && self.reaches_error(arm) {
                continue;
            }
            let pinned = Pinned {
                arm,
                owners: &owners,
                baseline: &models,
            };
            let Some((model, selection)) = pinned.configuration(&mut search, &groups)? else {
                continue;
            };
            for (flag, &active) in covered.iter_mut().zip(&selection.regions) {
                *flag |= active;
            }
            chosen.entry(owners[arm]).or_default().push(model);
        }
        let rounds = chosen.values().map(Vec::len).max().unwrap_or(0);
        let mut selections = vec![base];
        for round in 0..rounds {
            let combined: Vec<&Model> = owners
                .iter()
                .map(|owner| {
                    chosen
                        .get(owner)
                        .and_then(|models| models.get(round))
                        .unwrap_or(&baseline)
                })
                .collect();
            let selection = search
                .project_with(&combined, &owners)?
                .ok_or("Independent preprocessor conditions could not be combined")?;
            if !selections.contains(&selection) {
                selections.push(selection);
            }
        }
        Ok(selections)
    }

    /// Whether the arm opened by header `arm` holds an `#error` outside its nested groups, so
    /// that every configuration activating the arm is infeasible while `#error` rules
    /// configurations out.
    fn reaches_error(&self, arm: usize) -> bool {
        let mut depth = 0usize;
        for header in &self.headers[arm + 1..] {
            match header.directive {
                Directive::If(_) => depth += 1,
                Directive::End if depth == 0 => return false,
                Directive::End => depth -= 1,
                Directive::Elif(_) | Directive::Else if depth == 0 => return false,
                Directive::Error if depth == 0 => return true,
                _ => {}
            }
        }
        false
    }
}

/// An arm to activate, with the other components at their baseline.
struct Pinned<'a> {
    arm: usize,
    owners: &'a [usize],
    baseline: &'a [&'a Model],
}

impl Pinned<'_> {
    /// A feasible configuration of the arm's component that activates the arm, or `None` if none
    /// does. The search first decides only the conditions that the arm depends on, as
    /// code-gauge's `feasible_assignment` does, so that an arm that no configuration activates is
    /// not proven so by enumerating unrelated conditions.
    fn configuration(
        &self,
        search: &mut Search,
        groups: &Structure,
    ) -> Result<Option<(Model, Selection)>, String> {
        let mut fixed = vec![None; self.owners.len()];
        fixed[self.arm] = Some(true);
        let component = Component {
            owners: self.owners,
            index: self.owners[self.arm],
            baseline: self.baseline,
            fixed: &fixed,
        };
        let all = std::mem::replace(
            &mut search.live,
            dependencies::required(search.headers, groups, |i| i == self.arm),
        );
        let seed = search.explore(component, false, |_| Ok(true));
        search.live = all;
        let Some((_, model)) = seed? else {
            return Ok(None);
        };
        if let Some(selection) = self.project(search, &model)? {
            return Ok(Some((model, selection)));
        }
        let Some((_, model)) = search.explore(component, false, |_| Ok(true))? else {
            return Ok(None);
        };
        Ok(self
            .project(search, &model)?
            .map(|selection| (model, selection)))
    }

    /// Projects every condition with `model` for the arm's component, if that activates the arm.
    fn project(&self, search: &mut Search, model: &Model) -> Result<Option<Selection>, String> {
        let index = self.owners[self.arm];
        let models: Vec<&Model> = self
            .owners
            .iter()
            .zip(self.baseline)
            .map(|(&owner, &baseline)| if owner == index { model } else { baseline })
            .collect();
        let selection = search.project_with(&models, self.owners)?;
        Ok(selection.filter(|selection| selection.regions[self.arm]))
    }
}
