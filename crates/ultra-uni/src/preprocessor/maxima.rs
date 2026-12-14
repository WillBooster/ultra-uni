// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/preprocessor/mod.rs and factor.rs), licensed under Apache-2.0. Modified: the search
// reports maxima of ultra-uni's metrics, and a component of complete statements splits by
// condition inputs as factor/statements.rs splits it but sums the gains of its pieces instead of
// measuring combined witnesses; code-gauge's other splits of one component (scoped.rs and
// factor/shared.rs) are not ported.

use super::components::components;
use super::structure::Structure;
use super::{Component, Directives, Search, Selection, dependencies};
use crate::language::Profile;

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
        let models = vec![&baseline; self.headers.len()];
        let owners = if structure.complete {
            components(
                &self.headers,
                &structure.scopes,
                &fixed,
                self.language,
                &search.live,
            )
        } else {
            vec![0; self.headers.len()]
        };
        let root = Component {
            owners: &owners,
            index: owners[0],
            baseline: &models,
            fixed: &fixed,
        };
        let mut base = Scores::default();
        search
            .explore(root, true, |projection| {
                base = measure(projection)?;
                Ok(true)
            })?
            .ok_or("No feasible preprocessor configuration")?;
        let mut total = base;
        let indices: std::collections::BTreeSet<_> = owners
            .iter()
            .zip(&structure.relevant)
            .filter(|(_, relevant)| **relevant)
            .map(|(&owner, _)| owner)
            .collect();
        for index in indices {
            let split = statement_pieces(&structure, &search, &owners, index, &fixed);
            let (pieces, owners) = split.unwrap_or_else(|| (vec![index], owners.clone()));
            for piece in pieces {
                let component = Component {
                    owners: &owners,
                    index: piece,
                    ..root
                };
                let mut best = base;
                search.explore(component, true, |projection| {
                    best = best.max(measure(projection)?);
                    Ok(false)
                })?;
                total.add_gain(best, base);
            }
        }
        Ok(total)
    }
}

/// Splits a component whose groups all hold complete statements of one block, which contribute
/// to the metrics independently of each other, into the pieces that share no condition input.
/// Returns the pieces and the owner of each header, or `None` when the component stays whole.
fn statement_pieces(
    structure: &Structure,
    search: &Search,
    owners: &[usize],
    index: usize,
    fixed: &[Option<bool>],
) -> Option<(Vec<usize>, Vec<usize>)> {
    if !structure.complete {
        return None;
    }
    let mut openers = Vec::new();
    for group in &structure.groups {
        let opener = group.tests[0];
        if search.live[opener] && owners[opener] == index {
            group.statements.as_ref()?;
            openers.push(opener);
        }
    }
    let mut split = components(search.headers, &[], fixed, search.language, &search.live);
    for (owner, &original) in split.iter_mut().zip(owners) {
        if original != index {
            *owner = usize::MAX;
        }
    }
    let pieces: std::collections::BTreeSet<_> = openers.iter().map(|&i| split[i]).collect();
    (pieces.len() > 1).then(|| (pieces.into_iter().collect(), split))
}
