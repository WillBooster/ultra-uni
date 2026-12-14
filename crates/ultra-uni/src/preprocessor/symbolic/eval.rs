use super::super::condition::{Environment, Resolver, Value};
use super::super::dependencies::defined_operand;
use super::super::location::{self, Site};
use super::super::macros::{Definition, Definitions};
use super::super::spelling::Part;
use super::super::{Directive, Directives, Header, tokens};
use super::state::{MAX_MACRO_CASES, MacroBinding, MacroCase, MacroState, SymArm};
use smtlite::{Bv, Solution};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

const MAX_SYMBOLIC_DEPTH: usize = 64;

pub(super) struct BuiltComponent {
    pub(super) feasible: Vec<Bv>,
    pub(super) arm_active: BTreeMap<usize, Bv>,
    pub(super) fall_through: BTreeMap<usize, Bv>,
}

pub(super) fn build_component(
    directives: &Directives<'_>,
    owners: &[usize],
    component: usize,
    env: &mut Environment,
) -> Result<Option<BuiltComponent>, String> {
    let mut builder = Builder {
        cpp: directives.language == "cpp",
        csharp: directives.language == "csharp",
        errors_rule_out: directives.errors_rule_out.get(),
        budget: &directives.budget,
        active: Bv::val(1, 1),
        feasible: Vec::new(),
        stack: Vec::new(),
        eval_scope: Vec::new(),
        arm_active: BTreeMap::new(),
        fall_through: BTreeMap::new(),
        macros: BTreeMap::new(),
        value_cache: BTreeMap::new(),
        fallback: false,
    };
    for (i, (header, &owner)) in directives.headers.iter().zip(owners).enumerate() {
        if owner != component {
            continue;
        }
        if matches!(header.directive, Directive::Line(_)) {
            return Ok(None);
        }
        builder.step(i, header, env)?;
        if builder.fallback {
            return Ok(None);
        }
    }
    Ok(Some(BuiltComponent {
        feasible: builder.feasible,
        arm_active: builder.arm_active,
        fall_through: builder.fall_through,
    }))
}

struct CachedValue<'a> {
    value: Value,
    deps: Vec<(&'a str, u64)>,
    required_scope: Vec<Bv>,
}

struct EvalContext<'a> {
    header: &'a Header,
    hiding: BTreeSet<&'a str>,
    deps: Vec<(&'a str, u64)>,
    depth: usize,
}

struct Builder<'a> {
    cpp: bool,
    csharp: bool,
    errors_rule_out: bool,
    budget: &'a Cell<usize>,
    active: Bv,
    feasible: Vec<Bv>,
    stack: Vec<SymArm<'a>>,
    eval_scope: Vec<Bv>,
    arm_active: BTreeMap<usize, Bv>,
    fall_through: BTreeMap<usize, Bv>,
    macros: BTreeMap<&'a str, MacroState<'a>>,
    value_cache: BTreeMap<&'a str, CachedValue<'a>>,
    fallback: bool,
}

impl<'a> Builder<'a> {
    fn step(
        &mut self,
        index: usize,
        header: &'a Header,
        env: &mut Environment,
    ) -> Result<(), String> {
        match &header.directive {
            Directive::If(expr) => self.start_group(expr, header, env)?,
            Directive::Elif(expr) => self.next_branch(expr, header, env)?,
            Directive::Else => self.else_branch(),
            Directive::End => self.end_group(index),
            Directive::Define(def) => {
                self.write_macro(def.name.as_str(), MacroBinding::Defined(def));
            }
            Directive::Undef(name) => self.write_macro(name.as_str(), MacroBinding::Undef),
            Directive::Error if self.errors_rule_out => {
                let constraint = self.active.not();
                if constraint.as_const() != Some(1) {
                    self.feasible.push(constraint);
                }
            }
            _ => {}
        }
        self.arm_active.insert(index, self.active.clone());
        Ok(())
    }

    fn start_group(
        &mut self,
        expr: &[String],
        header: &'a Header,
        env: &mut Environment,
    ) -> Result<(), String> {
        let parent = self.active.clone();
        let selected = self.eval_branch(expr, header, &parent, &parent, false, env)?;
        self.stack.push(SymArm {
            parent,
            active: selected.clone(),
            taken: selected.clone(),
            has_else: false,
            pre_macros: BTreeMap::new(),
            arm_writes: vec![(selected.clone(), BTreeMap::new())],
        });
        self.active = selected;
        Ok(())
    }

    fn next_branch(
        &mut self,
        expr: &[String],
        header: &'a Header,
        env: &mut Environment,
    ) -> Result<(), String> {
        let (parent, taken) = {
            let group = self.stack.last().unwrap();
            (group.parent.clone(), group.taken.clone())
        };
        let enabled = parent.and(&taken.not());
        let selected = self.eval_branch(expr, header, &parent, &enabled, true, env)?;
        self.active = selected.clone();
        let group = self.stack.last_mut().unwrap();
        group.active = selected.clone();
        group.taken = group.taken.or(&selected);
        group.arm_writes.push((selected, BTreeMap::new()));
        Ok(())
    }

    fn else_branch(&mut self) {
        let group = self.stack.last_mut().unwrap();
        self.active = group.parent.and(&group.taken.not());
        group.active = self.active.clone();
        group.taken = Bv::val(1, 1);
        group.has_else = true;
        group
            .arm_writes
            .push((self.active.clone(), BTreeMap::new()));
    }

    fn end_group(&mut self, index: usize) {
        let group = self.stack.pop().unwrap();
        let ft = group.parent.and(&group.taken.not());
        self.fall_through.insert(index, ft);
        if group.has_else {
            self.collapse_group_macros(&group);
        }
        self.active = group.parent;
    }

    fn collapse_group_macros(&mut self, group: &SymArm<'a>) {
        for (&name, pre) in &group.pre_macros {
            if !group
                .arm_writes
                .iter()
                .all(|(_, writes)| writes.contains_key(name))
            {
                continue;
            }
            let arms: Vec<_> = group
                .arm_writes
                .iter()
                .map(|(guard, writes)| (guard.clone(), writes[name]))
                .collect();
            let version = self.macros.get(name).map_or(0, |s| s.version);
            let collapsed =
                MacroState::collapse_exhaustive(pre.clone(), &group.parent, &arms, version);
            if collapsed.cases.len() > MAX_MACRO_CASES {
                self.fallback = true;
            } else {
                self.macros.insert(name, collapsed);
            }
        }
    }

    fn write_macro(&mut self, name: &'a str, binding: MacroBinding<'a>) {
        if let Some((last, ancestors)) = self.stack.split_last_mut() {
            for ancestor in ancestors {
                ancestor.pre_macros.remove(name);
            }
            last.pre_macros.entry(name).or_insert_with(|| {
                self.macros
                    .get(name)
                    .cloned()
                    .unwrap_or_else(MacroState::external)
            });
            if let Some((_, writes)) = last.arm_writes.last_mut() {
                writes.insert(name, binding);
            }
        }
        let origin_parent = self.stack.last().map(|g| g.parent.clone());
        let ok = self
            .macros
            .entry(name)
            .or_insert_with(MacroState::external)
            .update(&self.active, origin_parent.as_ref(), binding);
        if !ok {
            self.fallback = true;
        }
    }

    fn eval_branch(
        &mut self,
        expr: &[String],
        header: &'a Header,
        parent: &Bv,
        enabled: &Bv,
        is_elif: bool,
        env: &mut Environment,
    ) -> Result<Bv, String> {
        if enabled.as_const() == Some(0) {
            return Ok(Bv::val(0, 1));
        }
        self.eval_scope = self.current_scope(is_elif);
        let mut ctx = EvalContext {
            header,
            hiding: BTreeSet::new(),
            deps: Vec::new(),
            depth: 0,
        };
        let val = self.eval_tokens(expr, None, &mut ctx, env)?;
        self.eval_scope.clear();
        if self.fallback {
            return Ok(Bv::val(0, 1));
        }
        let valid = val.expanded.and(&val.valid);
        if valid.as_const() != Some(1) {
            self.record_feasibility(parent, enabled, &valid, env)?;
        }
        let truth = val.bits.ne(&Bv::val(0, 64));
        Ok(enabled.and(&truth))
    }

    fn record_feasibility(
        &mut self,
        parent: &Bv,
        enabled: &Bv,
        valid: &Bv,
        env: &Environment,
    ) -> Result<(), String> {
        let not_valid = valid.not();
        let parent_neg = parent.and(&not_valid);
        let mut is_tautology =
            parent_neg.as_const() == Some(0) || self.quick_unsat(env, &parent_neg)?;
        if !is_tautology && !parent.ptr_eq(enabled) {
            let enabled_neg = enabled.and(&not_valid);
            is_tautology =
                enabled_neg.as_const() == Some(0) || self.quick_unsat(env, &enabled_neg)?;
        }
        if !is_tautology {
            self.feasible.push(enabled.implies(valid));
        }
        Ok(())
    }

    fn case_dead_in_scope(&self, case: &MacroCase<'a>) -> bool {
        case.excluded_parents
            .iter()
            .any(|excl| self.eval_scope.iter().any(|active| active.ptr_eq(excl)))
    }

    fn current_scope(&self, is_elif: bool) -> Vec<Bv> {
        let len = if is_elif {
            self.stack.len().saturating_sub(1)
        } else {
            self.stack.len()
        };
        self.stack[..len].iter().map(|a| a.active.clone()).collect()
    }

    fn quick_unsat(&self, env: &Environment, cond: &Bv) -> Result<bool, String> {
        let cost = 100usize.saturating_mul(super::super::SOLVER_DECISION_COST);
        let remaining = self
            .budget
            .get()
            .checked_sub(cost)
            .ok_or(super::super::WORK_LIMIT_ERROR)?;
        self.budget.set(remaining);
        Ok(matches!(
            env.solver
                .check_all_with_budget(std::slice::from_ref(cond), 100),
            Solution::Unsat
        ))
    }

    fn eval_tokens(
        &mut self,
        input: &[String],
        override_macro: Option<(&'a str, Option<&'a Definition>)>,
        ctx: &mut EvalContext<'a>,
        env: &mut Environment,
    ) -> Result<Value, String> {
        if self.fallback || ctx.depth > MAX_SYMBOLIC_DEPTH {
            self.fallback = true;
            return Ok(Value::invalid());
        }
        let (local, opaque) = self.build_local(override_macro, &ctx.hiding);
        if self.has_conditional_in_external_call(input, &local, &opaque) {
            self.fallback = true;
            return Ok(Value::invalid());
        }
        let expanded = self.expand_unconditional(input, ctx.header, &local, &opaque)?;
        if self.fallback {
            return Ok(Value::invalid());
        }
        let (cleaned, placeholders) = self.resolve_conditional_calls(&expanded, ctx, env)?;
        if self.fallback {
            return Ok(Value::invalid());
        }
        let text = cleaned.join(" ");
        let Ok(expr) = env.parse_expression(&text) else {
            self.fallback = true;
            return Ok(Value::invalid());
        };
        ctx.depth += 1;
        let mut resolver = SymbolicResolver {
            builder: self,
            placeholders: &placeholders,
            ctx,
        };
        let result = expr.eval_with(env, None, &mut resolver);
        ctx.depth -= 1;
        result
    }

    fn build_local(
        &self,
        override_macro: Option<(&'a str, Option<&'a Definition>)>,
        hiding: &BTreeSet<&'a str>,
    ) -> (Definitions<'a>, BTreeSet<&'a str>) {
        let mut local = Definitions::new();
        let mut opaque = BTreeSet::new();
        for (&name, state) in &self.macros {
            if hiding.contains(name) {
                local.insert(name, None);
                continue;
            }
            match state.single_binding() {
                Some(MacroBinding::Defined(def)) => {
                    local.insert(name, Some(def));
                }
                Some(MacroBinding::Undef) => {
                    local.insert(name, None);
                }
                Some(MacroBinding::External) => {}
                None => {
                    opaque.insert(name);
                }
            }
        }
        if let Some((name, binding)) = override_macro {
            opaque.remove(name);
            match binding {
                Some(def) => {
                    local.insert(name, Some(def));
                }
                None => {
                    local.remove(name);
                }
            }
        }
        (local, opaque)
    }

    fn has_conditional_in_external_call(
        &self,
        input: &[String],
        local: &Definitions<'a>,
        opaque: &BTreeSet<&'a str>,
    ) -> bool {
        let mut i = 0;
        while i < input.len() {
            if is_external_call_start(input, i, local, opaque)
                && let Some(end) = balanced_paren_end(input, i + 1)
            {
                if input[i + 2..end].iter().any(|t| {
                    self.macros
                        .get(t.as_str())
                        .is_some_and(MacroState::is_conditional)
                }) {
                    return true;
                }
                i = end + 1;
                continue;
            }
            i += 1;
        }
        false
    }

    fn expand_unconditional(
        &mut self,
        input: &[String],
        header: &'a Header,
        local: &Definitions<'a>,
        opaque: &BTreeSet<&'a str>,
    ) -> Result<Vec<String>, String> {
        let mapping = location::Mapping::default();
        let lookup = |parts: &[Part]| -> Result<String, String> {
            let mut out = String::new();
            for part in parts {
                match part {
                    Part::Text(text) => out.push_str(text),
                    Part::Decimal(_) => return Err("symbolic decimal part".into()),
                }
            }
            Ok(out)
        };
        let site = Site {
            cpp: self.cpp,
            mapping: &mapping,
            header,
            lookup: &lookup,
        };
        match tokens::condition_tokens(
            input,
            local,
            Some(opaque),
            self.cpp,
            self.csharp,
            (!self.csharp).then_some(&site),
        ) {
            Ok(expanded) => Ok(expanded),
            Err(_) => {
                self.fallback = true;
                Ok(Vec::new())
            }
        }
    }

    fn resolve_conditional_calls(
        &mut self,
        expanded: &[String],
        ctx: &mut EvalContext<'a>,
        env: &mut Environment,
    ) -> Result<(Vec<String>, BTreeMap<String, Value>), String> {
        let mut cleaned = Vec::with_capacity(expanded.len());
        let mut placeholders = BTreeMap::new();
        let mut i = 0;
        while i < expanded.len() {
            let name = expanded[i].as_str();
            if i + 1 < expanded.len()
                && expanded[i + 1] == "("
                && !defined_operand(expanded, i)
                && let Some((&key, state)) = self.macros.get_key_value(name)
                && (state.is_conditional()
                    || matches!(state.single_binding(), Some(MacroBinding::Undef)))
                && let Some(end) = balanced_paren_end(expanded, i + 1)
            {
                let call_tokens = &expanded[i..=end];
                ctx.depth += 1;
                let val = self.eval_conditional_call(key, call_tokens, ctx, env)?;
                ctx.depth -= 1;
                if self.fallback {
                    return Ok((Vec::new(), BTreeMap::new()));
                }
                let placeholder = format!("__ultra_uni_sym_call_{}", placeholders.len());
                placeholders.insert(placeholder.clone(), val);
                cleaned.push(placeholder);
                i = end + 1;
                continue;
            }
            cleaned.push(expanded[i].clone());
            i += 1;
        }
        Ok((cleaned, placeholders))
    }

    fn eval_conditional_call(
        &mut self,
        name: &'a str,
        call_tokens: &[String],
        ctx: &mut EvalContext<'a>,
        env: &mut Environment,
    ) -> Result<Value, String> {
        let (version, cases) = {
            let state = &self.macros[name];
            (state.version, state.cases.clone())
        };
        ctx.deps.push((name, version));
        let mut acc: Option<Value> = None;
        for case in cases.iter().rev() {
            if self.case_dead_in_scope(case) {
                continue;
            }
            let mut case_val = match case.binding {
                MacroBinding::Undef => Value::invalid(),
                MacroBinding::Defined(def) => {
                    self.eval_tokens(call_tokens, Some((name, Some(def))), ctx, env)?
                }
                MacroBinding::External => {
                    self.eval_tokens(call_tokens, Some((name, None)), ctx, env)?
                }
            };
            if self.fallback {
                return Ok(Value::invalid());
            }
            self.simplify_under_guard(env, &case.guard, &mut case_val)?;
            acc = Some(match acc {
                None => case_val,
                Some(prev) => Value::ite(&case.guard, &case_val, &prev),
            });
        }
        Ok(acc.unwrap_or_else(Value::invalid))
    }

    fn simplify_under_guard(
        &self,
        env: &Environment,
        guard: &Bv,
        val: &mut Value,
    ) -> Result<(), String> {
        if val.expanded.as_const() != Some(1) {
            let neg = guard.and(&val.expanded.not());
            if neg.as_const() == Some(0) || self.quick_unsat(env, &neg)? {
                val.expanded = Bv::val(1, 1);
            }
        }
        if val.valid.as_const() != Some(1) {
            let neg = guard.and(&val.valid.not());
            if neg.as_const() == Some(0) || self.quick_unsat(env, &neg)? {
                val.valid = Bv::val(1, 1);
            }
        }
        Ok(())
    }

    fn eval_symbol(
        &mut self,
        name: &str,
        ctx: &mut EvalContext<'a>,
        env: &mut Environment,
    ) -> Result<Value, String> {
        if self.fallback {
            return Ok(Value::invalid());
        }
        let Some((&key, state)) = self.macros.get_key_value(name) else {
            return env.identifier(name, None);
        };
        ctx.deps.push((key, state.version));
        if ctx.hiding.contains(key) {
            return Ok(Value::new(Bv::val(0, 64), false));
        }
        if let Some(cached) = self.cached_symbol(key, &ctx.hiding) {
            ctx.deps.extend_from_slice(&cached.deps);
            return Ok(cached.value);
        }
        let cases = state.cases.clone();
        let mut sub_ctx = EvalContext {
            header: ctx.header,
            hiding: ctx.hiding.clone(),
            deps: Vec::new(),
            depth: ctx.depth,
        };
        let result = self.eval_macro_cases(key, &cases, &mut sub_ctx, env)?;
        if self.fallback {
            return Ok(Value::invalid());
        }
        ctx.deps.extend_from_slice(&sub_ctx.deps);
        if ctx.hiding.is_empty() {
            let mut cache_deps = sub_ctx.deps;
            cache_deps.push((key, self.macros[key].version));
            self.value_cache.insert(
                key,
                CachedValue {
                    value: result.clone(),
                    deps: cache_deps,
                    required_scope: self.eval_scope.clone(),
                },
            );
        }
        Ok(result)
    }

    fn eval_macro_cases(
        &mut self,
        key: &'a str,
        cases: &[MacroCase<'a>],
        ctx: &mut EvalContext<'a>,
        env: &mut Environment,
    ) -> Result<Value, String> {
        let mut acc: Option<Value> = None;
        for case in cases.iter().rev() {
            if self.case_dead_in_scope(case) {
                continue;
            }
            let case_val = self.eval_macro_binding(key, case.binding, ctx, env)?;
            if self.fallback {
                return Ok(Value::invalid());
            }
            acc = Some(match acc {
                None => case_val,
                Some(prev) => Value::ite(&case.guard, &case_val, &prev),
            });
        }
        Ok(acc.unwrap_or_else(|| Value::new(Bv::val(0, 64), false)))
    }

    fn eval_macro_binding(
        &mut self,
        key: &'a str,
        binding: MacroBinding<'a>,
        ctx: &mut EvalContext<'a>,
        env: &mut Environment,
    ) -> Result<Value, String> {
        match binding {
            MacroBinding::Undef => Ok(Value::new(Bv::val(0, 64), false)),
            MacroBinding::External => env.identifier(key, None),
            MacroBinding::Defined(def) if def.is_function_like() => {
                Ok(Value::new(Bv::val(0, 64), false))
            }
            MacroBinding::Defined(def) if def.replacement.is_empty() => {
                self.fallback = true;
                Ok(Value::invalid())
            }
            MacroBinding::Defined(def) => {
                ctx.hiding.insert(key);
                let val = self.eval_tokens(&def.replacement, None, ctx, env)?;
                ctx.hiding.remove(key);
                Ok(val)
            }
        }
    }

    fn cached_symbol(&self, key: &'a str, hiding: &BTreeSet<&'a str>) -> Option<CachedValue<'a>> {
        if !hiding.is_empty() {
            return None;
        }
        let cached = self.value_cache.get(key)?;
        if !self.deps_valid(&cached.deps) {
            return None;
        }
        let scope_ok = cached
            .required_scope
            .iter()
            .all(|req| self.eval_scope.iter().any(|active| active.ptr_eq(req)));
        scope_ok.then(|| CachedValue {
            value: cached.value.clone(),
            deps: cached.deps.clone(),
            required_scope: Vec::new(),
        })
    }

    fn eval_defined(
        &self,
        name: &str,
        deps: &mut Vec<(&'a str, u64)>,
        env: &mut Environment,
    ) -> Bv {
        let Some((&key, state)) = self.macros.get_key_value(name) else {
            return env.symbol(&format!("defined {name}"), 1, None);
        };
        deps.push((key, state.version));
        let mut defined = Bv::val(0, 1);
        for case in &state.cases {
            if self.case_dead_in_scope(case) {
                continue;
            }
            let term = match case.binding {
                MacroBinding::Defined(_) => case.guard.clone(),
                MacroBinding::Undef => Bv::val(0, 1),
                MacroBinding::External => {
                    let ext = env.symbol(&format!("defined {key}"), 1, None);
                    case.guard.and(&ext)
                }
            };
            defined = defined.or(&term);
        }
        defined
    }

    fn deps_valid(&self, deps: &[(&'a str, u64)]) -> bool {
        deps.iter()
            .all(|&(name, version)| self.macros.get(name).map_or(0, |s| s.version) == version)
    }
}

struct SymbolicResolver<'a, 'b> {
    builder: &'b mut Builder<'a>,
    placeholders: &'b BTreeMap<String, Value>,
    ctx: &'b mut EvalContext<'a>,
}

impl Resolver for SymbolicResolver<'_, '_> {
    fn symbol(&mut self, env: &mut Environment, key: &str) -> Result<Value, String> {
        if let Some(val) = self.placeholders.get(key) {
            return Ok(val.clone());
        }
        self.builder.eval_symbol(key, self.ctx, env)
    }

    fn defined(&mut self, env: &mut Environment, key: &str) -> Result<Bv, String> {
        Ok(self.builder.eval_defined(key, &mut self.ctx.deps, env))
    }
}

fn is_external_call_start(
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

fn balanced_paren_end(tokens: &[String], open: usize) -> Option<usize> {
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
