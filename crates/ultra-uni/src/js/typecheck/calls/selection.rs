use super::{F, Issue, K, Project, Site, Type};
use Type::Opaque;
use std::rc::Rc;

#[derive(Clone)]
pub(in super::super) struct Selection {
    signature: Site,
    pending: Option<Rc<Candidates>>,
}

#[derive(Default)]
struct Candidates {
    matching: Vec<Site>,
    remaining: Option<(Rc<[Site]>, usize)>,
}

#[derive(Default)]
struct Failures {
    arity: Option<Issue>,
    arguments: Option<Issue>,
    viable: usize,
}

impl<'a> Project<'a> {
    pub(super) fn result_signature(&self, site: Site, function: Site) -> Option<Site> {
        let selected = self.resolve_call(site, function);
        if let Some(pending) = &selected.pending
            && self.ambiguous_result(site, pending)
        {
            return None;
        }
        Some(selected.signature)
    }

    pub(in super::super) fn resolved_signature(&self, site: Site, function: Site) -> Site {
        self.resolve_call(site, function).signature
    }

    fn resolve_call(&self, site: Site, function: Site) -> Selection {
        let cache = &self.inferences.call_signatures;
        if let Some((selected, _)) = cache.borrow().get(&site) {
            return selected.clone();
        }
        let (selected, issue) = self.select_signature(site, function);
        cache.borrow_mut().insert(site, (selected.clone(), issue));
        selected
    }

    fn select_signature(&self, site: Site, function: Site) -> (Selection, Option<Issue>) {
        let ast = self.ast(site);
        let args = ast.args(site.id);
        let unchecked = args.iter().any(|&id| ast.kind(id) == K::Spread)
            || ast
                .field(site.id, F::Arguments)
                .is_some_and(|id| ast.kind(id) == K::Template);
        let signatures = self.overloads(function);
        let overloaded = signatures.len() > 1;
        let mut candidates = Candidates::default();
        let mut failures = Failures::default();
        if unchecked {
            candidates.remaining = overloaded.then_some((signatures, 0));
            return (candidates.select(function), None);
        }
        for (index, &candidate) in signatures.iter().enumerate() {
            if let Some(problem) = self.check_arguments(site, candidate, &args) {
                failures.record(problem);
                continue;
            }
            if overloaded {
                candidates.matching.push(candidate);
                if self.breaks_constraint(site, candidate, &args) {
                    continue;
                }
            }
            if index + 1 < signatures.len() {
                candidates.remaining = Some((signatures, index + 1));
            }
            return (candidates.select(candidate), None);
        }
        let issue = if candidates.matching.is_empty() {
            failures.issue(overloaded)
        } else {
            None
        };
        (candidates.select(function), issue)
    }

    fn ambiguous_result(&self, site: Site, candidates: &Candidates) -> bool {
        let args = self.ast(site).args(site.id);
        let unknown = args
            .iter()
            .any(|&arg| self.infer(site.at(arg)).choices().iter().any(Type::unknown));
        let remaining = candidates
            .remaining
            .iter()
            .flat_map(|(signatures, start)| signatures[*start..].iter().copied())
            .filter(|&candidate| self.check_arguments(site, candidate, &args).is_none());
        let mut first = None;
        for candidate in candidates.matching.iter().copied().chain(remaining) {
            if let Some(ambiguous) =
                self.compare_returns(candidate, args.len(), unknown, &mut first)
            {
                return ambiguous;
            }
        }
        false
    }

    fn compare_returns(
        &self,
        candidate: Site,
        count: usize,
        unknown: bool,
        first: &mut Option<Type<'a>>,
    ) -> Option<bool> {
        let uncertain = unknown
            || self
                .parameters(candidate)
                .into_iter()
                .take(count)
                .any(|param| {
                    self.infer(param)
                        .choices()
                        .iter()
                        .any(|part| matches!(part, Opaque))
                });
        if let Some(previous) = first {
            if !self.returns(candidate).same_evidence(previous) {
                return Some(true);
            }
        } else if uncertain {
            *first = Some(self.returns(candidate));
        }
        (!uncertain).then_some(false)
    }
}

impl Candidates {
    fn select(self, signature: Site) -> Selection {
        let pending = (self.remaining.is_some() || self.matching.len() > 1).then(|| Rc::new(self));
        Selection { signature, pending }
    }
}

impl Failures {
    fn record(&mut self, problem: Issue) {
        if problem.code == 2554 {
            self.arity.get_or_insert(problem);
        } else {
            self.viable += 1;
            self.arguments.get_or_insert(problem);
        }
    }

    fn issue(self, overloaded: bool) -> Option<Issue> {
        let mut problem = self.arguments.or(self.arity)?;
        if overloaded && self.viable != 1 {
            problem.code = 2769;
            problem.message = "No overload matches this call.".into();
        }
        Some(problem)
    }
}
