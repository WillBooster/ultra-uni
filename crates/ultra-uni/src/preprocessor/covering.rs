// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/preprocessor/mod.rs), licensed under Apache-2.0. Modified: the search, which
// code-gauge uses to maximize metrics, chooses a covering set of configurations instead, and
// decides whether a group can be reached without activating any of its arms.

use super::components::components;
use super::structure::{self, Group};
use super::symbolic::{QueryResult, SymbolicComponent};
use super::{
    Component, Conditional, Directive, Directives, NO_FEASIBLE_ERROR, Search, Selection,
    dependencies,
};
use smtlite::{Model, Solution};
use std::collections::{BTreeMap, btree_map::Entry};

// An infeasible arm is an answer too. Retrying that search would charge
// the same solver work twice when a grouped parse needs individual views.
pub(super) type Answers = BTreeMap<usize, Option<(Model, Selection)>>;

/// Feasible configurations in which every arm that any feasible configuration activates is active
/// at least once, among the arms searched, with the space they were chosen in. Each independent
/// group of conditions contributes at most one configuration per arm, and the groups share
/// configurations.
pub struct Coverage<'a> {
    pub selections: Vec<Selection>,
    pub space: Space<'a>,
}

impl<'a> Directives<'a> {
    // Repeating the search for the whitespace fallback would charge the same work twice.
    pub fn format_selections(&'a self) -> Result<&'a [Selection], String> {
        self.format_selections
            .get_or_init(|| self.coverage().map(|coverage| coverage.selections))
            .as_deref()
            .map_err(Clone::clone)
    }

    /// The coverage of every arm.
    pub fn coverage(&'a self) -> Result<Coverage<'a>, String> {
        self.coverage_of(&vec![true; self.headers.len()])
    }

    /// The coverage of the arms whose opening header `searched` marks; another arm is active in
    /// a configuration only when the search for a marked arm makes it so.
    pub fn coverage_of(&'a self, searched: &[bool]) -> Result<Coverage<'a>, String> {
        self.cover_with_answers(searched)
            .map(|(coverage, _)| coverage)
    }

    pub(super) fn cover_with_answers(
        &'a self,
        searched: &[bool],
    ) -> Result<(Coverage<'a>, Answers), String> {
        self.feasible(|| {
            let mut space = Space::new(self)?;
            let base = space.base_selection()?;
            let mut coverage = Coverage {
                selections: vec![base],
                space,
            };
            let mut answers = Answers::new();
            self.pack_arms(&mut coverage, searched, &mut answers)?;
            Ok((coverage, answers))
        })
    }

    pub(super) fn pack_arms(
        &self,
        coverage: &mut Coverage,
        searched: &[bool],
        answers: &mut Answers,
    ) -> Result<(), String> {
        let count = self.headers.len();
        let Coverage { selections, space } = coverage;
        selections.truncate(1);
        let mut covered = selections[0].regions.clone();
        let mut chosen: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for arm in self.arm_indices() {
            if covered[arm]
                || !searched[arm]
                || self.errors_rule_out.get() && self.reaches_error(arm)
            {
                continue;
            }
            let answer = match answers.entry(arm) {
                Entry::Occupied(found) => found.into_mut(),
                Entry::Vacant(vacant) => {
                    let mut fixed = vec![None; count];
                    fixed[arm] = Some(true);
                    vacant.insert(space.configuration(Query::Arm(arm), &fixed)?)
                }
            };
            if let Some((_, selection)) = answer {
                record(&mut covered, selection);
                chosen.entry(space.owners[arm]).or_default().push(arm);
            }
        }
        combine_selections(space, chosen, answers, selections)
    }

    pub(super) fn arm_indices(&self) -> impl Iterator<Item = usize> {
        self.headers.iter().enumerate().filter_map(|(i, h)| {
            matches!(
                h.directive,
                Directive::If(_) | Directive::Elif(_) | Directive::Else
            )
            .then_some(i)
        })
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

fn record(covered: &mut [bool], selection: &Selection) {
    for (flag, &active) in covered.iter_mut().zip(&selection.regions) {
        *flag |= active;
    }
}

fn combine_selections(
    space: &mut Space<'_>,
    chosen: BTreeMap<usize, Vec<usize>>,
    answers: &Answers,
    selections: &mut Vec<Selection>,
) -> Result<(), String> {
    let witness = |arm: usize| answers[&arm].as_ref().expect("a chosen arm has a witness");
    if chosen.len() == 1 {
        for arm in chosen.into_values().flatten() {
            let (_, selection) = witness(arm);
            if !selections.contains(selection) {
                selections.push(selection.clone());
            }
        }
        return Ok(());
    }
    let rounds = chosen.values().map(Vec::len).max().unwrap_or(0);
    for round in 0..rounds {
        let combined: Vec<&Model> = space
            .owners
            .iter()
            .map(|&owner| {
                chosen
                    .get(&owner)
                    .and_then(|arms| arms.get(round))
                    .map_or(&space.baselines[owner], |&arm| &witness(arm).0)
            })
            .collect();
        let selection = space
            .search
            .project_with(&combined, &space.owners)?
            .ok_or("Independent preprocessor conditions could not be combined")?;
        if !selections.contains(&selection) {
            selections.push(selection);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Query {
    Arm(usize),
    FallThrough(usize),
}

impl Query {
    fn header(self) -> usize {
        match self {
            Self::Arm(header) | Self::FallThrough(header) => header,
        }
    }
}

/// The configurations of a file's directives, divided into independent components, with a
/// baseline configuration for each component that a search leaves undecided.
pub struct Space<'a> {
    search: Search<'a>,
    owners: Vec<usize>,
    groups: Vec<Group>,
    baselines: Vec<Model>,
    symbolic: Vec<Option<SymbolicComponent>>,
}

impl<'a> Space<'a> {
    fn new(directives: &'a Directives) -> Result<Self, String> {
        let mut search = directives.search(vec![true; directives.headers.len()]);
        let owners = components(&directives.headers, directives.language);
        let component_count = owners.iter().copied().max().map_or(0, |m| m + 1);
        let mut baselines = Vec::with_capacity(component_count);
        let mut symbolic = Vec::with_capacity(component_count);
        for component in 0..component_count {
            let sym = SymbolicComponent::build(directives, &owners, component)?;
            let model = if sym
                .as_ref()
                .is_some_and(SymbolicComponent::is_unconstrained)
            {
                empty_model()
            } else {
                component_baseline(
                    sym.as_ref(),
                    &mut search,
                    &owners,
                    component,
                    &directives.budget,
                )?
            };
            baselines.push(model);
            symbolic.push(sym);
        }
        Ok(Self {
            search,
            owners,
            groups: structure::groups(&directives.headers),
            baselines,
            symbolic,
        })
    }

    fn base_selection(&mut self) -> Result<Selection, String> {
        let models: Vec<&Model> = self.owners.iter().map(|&o| &self.baselines[o]).collect();
        if let Some(base) = self.search.project_with(&models, &self.owners)? {
            return Ok(base);
        }
        let budget = self.search.budget;
        for (component, sym) in self.symbolic.iter().enumerate() {
            if sym
                .as_ref()
                .is_some_and(SymbolicComponent::is_unconstrained)
            {
                self.baselines[component] = component_baseline(
                    sym.as_ref(),
                    &mut self.search,
                    &self.owners,
                    component,
                    budget,
                )?;
            }
        }
        let models: Vec<&Model> = self.owners.iter().map(|&o| &self.baselines[o]).collect();
        self.search
            .project_with(&models, &self.owners)?
            .ok_or_else(|| NO_FEASIBLE_ERROR.into())
    }

    /// Whether some feasible configuration reaches each group without activating any of its
    /// arms, which covers the empty arm of a group without `#else`.
    pub fn fall_through(&mut self, groups: &[Conditional]) -> Result<Vec<bool>, String> {
        groups
            .iter()
            .map(|group| {
                let mut fixed = vec![None; self.owners.len()];
                for arm in &group.arms {
                    fixed[arm.header] = Some(false);
                }
                fixed[group.end] = Some(true);
                Ok(self
                    .configuration(Query::FallThrough(group.end), &fixed)?
                    .is_some())
            })
            .collect()
    }

    /// A feasible configuration that activates the arm that header `arm` opens, if any.
    pub fn activate(&mut self, arm: usize) -> Result<Option<Selection>, String> {
        let mut fixed = vec![None; self.owners.len()];
        fixed[arm] = Some(true);
        Ok(self
            .configuration(Query::Arm(arm), &fixed)?
            .map(|(_, selection)| selection))
    }

    /// A feasible configuration that makes the decisions `fixed` about the regions of the
    /// component of `query`, with the other components at their baseline.
    fn configuration(
        &mut self,
        query: Query,
        fixed: &[Option<bool>],
    ) -> Result<Option<(Model, Selection)>, String> {
        if let Query::Arm(arm) = query
            && matches!(
                &self.search.headers[arm].directive,
                Directive::If(tokens) | Directive::Elif(tokens) if tokens.as_slice() == ["0"]
            )
        {
            return Ok(None);
        }
        let index = self.owners[query.header()];
        let models: Vec<&Model> = self
            .owners
            .iter()
            .map(|&owner| &self.baselines[owner])
            .collect();
        let pinned = Pinned {
            fixed,
            index,
            owners: &self.owners,
            baseline: &models,
        };
        if let Some(ref sym) = self.symbolic[index] {
            let budget = self.search.budget;
            let mut verify = |model: &Model| pinned.project(&mut self.search, model);
            let result = match query {
                Query::Arm(arm) => sym.activate(arm, budget, &mut verify)?,
                Query::FallThrough(end) => sym.fall_through(end, budget, &mut verify)?,
            };
            match result {
                QueryResult::Found(model, selection) => return Ok(Some((model, selection))),
                QueryResult::Unsat => return Ok(None),
                QueryResult::Fallback => {}
            }
        }
        pinned.configuration(&mut self.search, &self.groups)
    }
}

fn empty_model() -> Model {
    let Solution::Sat(empty) = smtlite::Solver::new().check() else {
        unreachable!()
    };
    empty
}

fn component_baseline(
    sym: Option<&SymbolicComponent>,
    search: &mut Search<'_>,
    owners: &[usize],
    component: usize,
    budget: &std::cell::Cell<usize>,
) -> Result<Model, String> {
    let Some(sym) = sym else {
        return search.baseline_for(owners, component);
    };
    let Solution::Sat(empty) = smtlite::Solver::new().check() else {
        unreachable!()
    };
    let all = std::mem::replace(
        &mut search.live,
        owners.iter().map(|&owner| owner == component).collect(),
    );
    let result = sym.baseline(budget, |candidate| {
        let models: Vec<&Model> = owners
            .iter()
            .map(|&owner| {
                if owner == component {
                    candidate
                } else {
                    &empty
                }
            })
            .collect();
        Ok(search.project_with(&models, owners)?.map(|_| ()))
    });
    search.live = all;
    match result? {
        QueryResult::Found(model, ()) => Ok(model),
        QueryResult::Unsat => Err(NO_FEASIBLE_ERROR.into()),
        QueryResult::Fallback => search.baseline_for(owners, component),
    }
}

fn matches(selection: &Selection, fixed: &[Option<bool>]) -> bool {
    fixed
        .iter()
        .zip(&selection.regions)
        .all(|(fixed, &active)| fixed.is_none_or(|fixed| fixed == active))
}

/// Decisions about the regions of one component to make, with the other components at their
/// baseline.
struct Pinned<'a> {
    fixed: &'a [Option<bool>],
    /// The component.
    index: usize,
    owners: &'a [usize],
    baseline: &'a [&'a Model],
}

impl Pinned<'_> {
    /// A feasible configuration of the component that makes the decisions, or `None` if none
    /// does. The search first decides only the conditions that the decisions depend on, as
    /// code-gauge's `feasible_assignment` does, so that decisions that no configuration makes
    /// are not proven so by enumerating unrelated conditions.
    fn configuration(
        &self,
        search: &mut Search,
        groups: &[Group],
    ) -> Result<Option<(Model, Selection)>, String> {
        let component = Component {
            owners: self.owners,
            index: self.index,
            baseline: self.baseline,
            fixed: self.fixed,
        };
        let all = std::mem::replace(
            &mut search.live,
            dependencies::required(search.headers, groups, |i| self.fixed[i].is_some()),
        );
        let seed = search.explore(component);
        search.live = all;
        let Some(model) = seed? else {
            return Ok(None);
        };
        if let Some(selection) = self.project(search, &model)? {
            return Ok(Some((model, selection)));
        }
        let Some(model) = search.explore(component)? else {
            return Ok(None);
        };
        Ok(self
            .project(search, &model)?
            .map(|selection| (model, selection)))
    }

    /// Projects every condition with `model` for the component, if that makes the decisions.
    fn project(&self, search: &mut Search, model: &Model) -> Result<Option<Selection>, String> {
        let models: Vec<&Model> = self
            .owners
            .iter()
            .zip(self.baseline)
            .map(|(&owner, &baseline)| if owner == self.index { model } else { baseline })
            .collect();
        let selection = search.project_with(&models, self.owners)?;
        Ok(selection.filter(|selection| matches(selection, self.fixed)))
    }
}
