// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/preprocessor/search.rs), licensed under Apache-2.0. Modified for ultra-uni's module
// paths and lints.

use smtlite::Bv;

#[derive(Default)]
pub(super) struct Paths {
    pub(super) assumptions: Vec<Bv>,
    alternatives: Vec<bool>,
}

impl Paths {
    pub(super) fn advance(&mut self, path: Vec<Bv>) -> bool {
        let fixed = self.assumptions.len();
        for term in path.into_iter().skip(fixed) {
            self.assumptions.push(term);
            self.alternatives.push(true);
        }
        while let Some(alternative) = self.alternatives.pop() {
            let term = self.assumptions.pop().unwrap();
            if alternative {
                self.assumptions.push(term.not());
                self.alternatives.push(false);
                return true;
            }
        }
        false
    }
}
