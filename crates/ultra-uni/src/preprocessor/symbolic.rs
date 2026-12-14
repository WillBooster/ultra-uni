mod eval;
mod state;

use super::condition::Environment;
use super::{Directives, SOLVER_UNKNOWN_ERROR, solve_all_with_budget};
use smtlite::{Bv, Model, Solution};
use std::cell::Cell;
use std::collections::BTreeMap;

pub(super) struct SymbolicComponent {
    env: Environment,
    feasible: Vec<Bv>,
    arm_active: BTreeMap<usize, Bv>,
    fall_through: BTreeMap<usize, Bv>,
}

pub(super) enum QueryResult<T> {
    Found(Model, T),
    Unsat,
    Fallback,
}

impl SymbolicComponent {
    pub(super) fn build(
        directives: &Directives<'_>,
        owners: &[usize],
        component: usize,
    ) -> Result<Option<Self>, String> {
        let mut env = Environment::new_symbolic(directives.language)?;
        let Some(built) = eval::build_component(directives, owners, component, &mut env)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            env,
            feasible: built.feasible,
            arm_active: built.arm_active,
            fall_through: built.fall_through,
        }))
    }

    pub(super) fn baseline(
        &self,
        budget: &Cell<usize>,
        verify: impl FnMut(&Model) -> Result<Option<()>, String>,
    ) -> Result<QueryResult<()>, String> {
        self.query_with(&[], budget, verify)
    }

    pub(super) fn activate<T>(
        &self,
        header: usize,
        budget: &Cell<usize>,
        verify: impl FnMut(&Model) -> Result<Option<T>, String>,
    ) -> Result<QueryResult<T>, String> {
        let Some(cond) = self.arm_active.get(&header) else {
            return Ok(QueryResult::Unsat);
        };
        if cond.as_const() == Some(0) {
            return Ok(QueryResult::Unsat);
        }
        self.query_with(std::slice::from_ref(cond), budget, verify)
    }

    pub(super) fn fall_through<T>(
        &self,
        end: usize,
        budget: &Cell<usize>,
        verify: impl FnMut(&Model) -> Result<Option<T>, String>,
    ) -> Result<QueryResult<T>, String> {
        let Some(cond) = self.fall_through.get(&end) else {
            return Ok(QueryResult::Unsat);
        };
        if cond.as_const() == Some(0) {
            return Ok(QueryResult::Unsat);
        }
        self.query_with(std::slice::from_ref(cond), budget, verify)
    }

    fn query_with<T>(
        &self,
        assumptions: &[Bv],
        budget: &Cell<usize>,
        mut verify: impl FnMut(&Model) -> Result<Option<T>, String>,
    ) -> Result<QueryResult<T>, String> {
        let mut base: Vec<Bv> = self.feasible.clone();
        base.extend(assumptions.iter().cloned());
        let relevant = self.env.relevant_side_indices(&base);
        if !relevant.is_empty() {
            for zero_rem in [true, false] {
                let mut fast = base.clone();
                fast.extend(self.env.small_nonneg_assumptions(&base, zero_rem));
                if let QueryResult::Found(model, verified) =
                    self.solve_cegar(fast, &relevant, budget, true, &mut verify)?
                {
                    return Ok(QueryResult::Found(model, verified));
                }
            }
        }
        self.solve_cegar(base, &relevant, budget, false, &mut verify)
    }

    fn solve_cegar<T>(
        &self,
        mut constraints: Vec<Bv>,
        relevant: &[usize],
        budget: &Cell<usize>,
        fast_only: bool,
        verify: &mut impl FnMut(&Model) -> Result<Option<T>, String>,
    ) -> Result<QueryResult<T>, String> {
        let mut included = vec![false; self.env.side_constraints_count()];
        loop {
            let answer = self.solve_step(&constraints, budget, fast_only)?;
            match answer {
                Solution::Unsat => return Ok(QueryResult::Unsat),
                Solution::Unknown if fast_only => return Ok(QueryResult::Fallback),
                Solution::Unknown => return Err(SOLVER_UNKNOWN_ERROR.into()),
                Solution::Sat(model) => {
                    if let Some(verified) = verify(&model)? {
                        return Ok(QueryResult::Found(model, verified));
                    }
                    let added = self
                        .env
                        .refine_side_constraints(relevant, &mut included, &model);
                    if added.is_empty() {
                        return Ok(QueryResult::Fallback);
                    }
                    constraints.extend(added);
                }
            }
        }
    }

    fn solve_step(
        &self,
        constraints: &[Bv],
        budget: &Cell<usize>,
        fast_only: bool,
    ) -> Result<Solution, String> {
        if !fast_only {
            return solve_all_with_budget(&self.env.solver, constraints, budget);
        }
        let mut answer = Solution::Unknown;
        for tier in [1_000u64, 10_000] {
            let cost = (tier as usize).saturating_mul(super::SOLVER_DECISION_COST);
            let remaining = budget
                .get()
                .checked_sub(cost)
                .ok_or(super::WORK_LIMIT_ERROR)?;
            budget.set(remaining);
            answer = self.env.solver.check_all_with_budget(constraints, tier);
            if !matches!(answer, Solution::Unknown) {
                break;
            }
        }
        Ok(answer)
    }
}
