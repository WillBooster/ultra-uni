// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/preprocessor/scoped/choices.rs), licensed under Apache-2.0. Modified for ultra-uni's
// module paths and lints.

use super::{Component, Environment, Model, Search, enumerate, layout::Regions};
use std::collections::BTreeMap;

type SharedChoices = BTreeMap<Vec<Option<bool>>, Model>;

pub(super) fn shared(
    search: &mut Search,
    component: Component,
    regions: &Regions,
) -> Result<Option<SharedChoices>, String> {
    let mut env = Environment::new(search.language, &search.held)?;
    let pinned: Vec<_> = regions.owners.iter().map(|o| o.map(|_| false)).collect();
    let mut choices = BTreeMap::new();
    let complete = enumerate(search, &mut env, component, &pinned, |view, _, model| {
        let mut fixed = component.fixed.to_vec();
        // A test's region is active exactly when its condition was evaluated as true.
        for &i in &regions.shared {
            fixed[i] = Some(view.regions[i]);
        }
        choices.entry(fixed).or_insert(model);
    })?;
    Ok(complete.then_some(choices))
}
