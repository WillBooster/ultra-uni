use super::super::macros::{Definition, Definitions};
use smtlite::Bv;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MAX_MACRO_CASES: usize = 32;

pub(super) struct SymArm<'a> {
    pub(super) parent: Bv,
    pub(super) active: Bv,
    pub(super) taken: Bv,
    pub(super) has_else: bool,
    pub(super) pre_macros: BTreeMap<&'a str, MacroState<'a>>,
    pub(super) arm_writes: Vec<(Bv, BTreeMap<&'a str, MacroBinding<'a>>)>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum MacroBinding<'a> {
    External,
    Undef,
    Defined(&'a Definition),
}

#[derive(Clone)]
pub(super) struct MacroCase<'a> {
    pub(super) guard: Bv,
    pub(super) origin_parent: Option<Bv>,
    pub(super) excluded_parents: Vec<Bv>,
    pub(super) binding: MacroBinding<'a>,
}

#[derive(Clone)]
pub(super) struct MacroState<'a> {
    pub(super) version: u64,
    pub(super) cases: Vec<MacroCase<'a>>,
}

impl<'a> MacroState<'a> {
    pub(super) fn external() -> Self {
        Self {
            version: 0,
            cases: vec![MacroCase {
                guard: Bv::val(1, 1),
                origin_parent: None,
                excluded_parents: Vec::new(),
                binding: MacroBinding::External,
            }],
        }
    }

    pub(super) fn update(
        &mut self,
        guard: &Bv,
        origin_parent: Option<&Bv>,
        binding: MacroBinding<'a>,
    ) -> bool {
        if guard.as_const() == Some(0) {
            return true;
        }
        self.version += 1;
        if guard.as_const() == Some(1) {
            self.cases = vec![MacroCase {
                guard: Bv::val(1, 1),
                origin_parent: None,
                excluded_parents: Vec::new(),
                binding,
            }];
            return true;
        }
        exclude_guard(&mut self.cases, guard);
        merge_case(&mut self.cases, guard, origin_parent, binding);
        self.cases.len() <= MAX_MACRO_CASES
    }

    pub(super) fn collapse_exhaustive(
        mut pre: Self,
        parent: &Bv,
        arms: &[(Bv, MacroBinding<'a>)],
        version: u64,
    ) -> Self {
        pre.version = version + 1;
        if parent.as_const() == Some(1) {
            pre.cases.clear();
        } else {
            exclude_guard(&mut pre.cases, parent);
        }
        for (guard, binding) in arms {
            if guard.as_const() != Some(0) {
                merge_case(&mut pre.cases, guard, Some(parent), *binding);
            }
        }
        pre
    }

    pub(super) fn is_conditional(&self) -> bool {
        self.cases.len() > 1
    }

    pub(super) fn single_binding(&self) -> Option<MacroBinding<'a>> {
        (self.cases.len() == 1).then(|| self.cases[0].binding)
    }
}

fn exclude_guard(cases: &mut Vec<MacroCase<'_>>, guard: &Bv) {
    let not_g = guard.not();
    for case in cases.iter_mut() {
        if case
            .origin_parent
            .as_ref()
            .is_some_and(|origin| origin.ptr_eq(guard))
        {
            case.guard = Bv::val(0, 1);
            continue;
        }
        case.guard = case.guard.and(&not_g);
        if !case.excluded_parents.iter().any(|p| p.ptr_eq(guard)) {
            case.excluded_parents.push(guard.clone());
        }
    }
    cases.retain(|c| c.guard.as_const() != Some(0));
}

fn merge_case<'a>(
    cases: &mut Vec<MacroCase<'a>>,
    guard: &Bv,
    origin_parent: Option<&Bv>,
    binding: MacroBinding<'a>,
) {
    if let Some(existing) = cases.iter_mut().find(|c| c.binding == binding) {
        existing.guard = existing.guard.or(guard);
        existing.excluded_parents.clear();
        let same_origin = existing
            .origin_parent
            .as_ref()
            .zip(origin_parent)
            .is_some_and(|(a, b)| a.ptr_eq(b));
        if !same_origin {
            existing.origin_parent = None;
        }
        return;
    }
    cases.push(MacroCase {
        guard: guard.clone(),
        origin_parent: origin_parent.cloned(),
        excluded_parents: Vec::new(),
        binding,
    });
}

pub(super) fn is_external_call_start(
    input: &[String],
    i: usize,
    local: &Definitions<'_>,
    opaque: &BTreeSet<&str>,
) -> bool {
    let name = input[i].as_str();
    i + 1 < input.len()
        && input[i + 1] == "("
        && !local.contains_key(name)
        && !opaque.contains(name)
        && name != "defined"
        && !matches!(
            name,
            "__has_include" | "__has_include_next" | "__has_c_attribute" | "__has_cpp_attribute"
        )
        && super::super::lexical::identifier(name)
}

pub(super) fn balanced_paren_end(tokens: &[String], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, token) in tokens.iter().enumerate().skip(open) {
        match token.as_str() {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}
