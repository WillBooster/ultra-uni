//! Which statements let control reach the statement after them.

use std::collections::{HashMap, HashSet};

use super::ast::{Ast, F, Id, K};
use crate::paged::Paged;

pub struct Flow {
    completes: Vec<bool>,
    broken: Vec<bool>,
    around: Paged<Around>,
    used_labels: HashSet<Id>,
}

/// The nearest nodes of each kind around a node, within its function or class.
#[derive(Clone, Copy, Default)]
pub struct Around {
    pub function: Option<Id>,
    pub finalizer: Option<Id>,
    pub looped: Option<Id>,
    /// The nearest loop or `switch`.
    pub breakable: Option<Id>,
}

impl Flow {
    // code-gauge-allow functionCognitiveComplexity -- one walk resolves every jump against the labels and loops still open
    // code-gauge-allow functionNcss -- one walk resolves every jump against the labels and loops still open
    pub fn new(ast: &Ast) -> Self {
        let count = ast.nodes.len();
        let mut around = Paged::default();
        let mut broken = vec![false; count];
        let mut continued = vec![false; count];
        let mut used_labels = HashSet::new();
        // The labeled statements around the current node, by label.
        let mut labels: HashMap<&str, Vec<Id>> = HashMap::new();
        for id in 0..count {
            let Some(parent) = ast.parent(id) else {
                around.push(Around::default());
                continue;
            };
            around.push(around_child(ast, parent, around[parent]));
            if ast.kind(id) == K::Labeled
                && let Some(label) = ast.field(id, F::Label)
            {
                labels.entry(ast.text(label)).or_default().push(id);
            }
            let jumps = match ast.kind(id) {
                K::Break => &mut broken,
                K::Continue => &mut continued,
                _ => continue,
            };
            match jump_label(ast, id) {
                Some(label) => {
                    let open = labels.entry(label).or_default();
                    while open.pop_if(|outer| ast.last(*outer) < id).is_some() {}
                    if let Some(&target) = open.last() {
                        used_labels.insert(target);
                        jumps[target] = true;
                        // `continue label` continues the loop that the label names.
                        for body in ast.children(target).filter(|&body| ast.is_loop(body)) {
                            jumps[body] = true;
                        }
                    }
                }
                None => {
                    let target = match ast.kind(id) {
                        K::Break => around[id].breakable,
                        _ => around[id].looped,
                    };
                    if let Some(target) = target {
                        jumps[target] = true;
                    }
                }
            }
        }
        let mut flow = Self {
            completes: vec![true; count],
            broken,
            around,
            used_labels,
        };
        for id in (0..count).rev() {
            flow.completes[id] = flow.statement(ast, id, flow.broken[id], continued[id]);
        }
        flow
    }

    /// Whether a `break` or `continue` names the label of the labeled statement `id`.
    pub fn is_label_used(&self, id: Id) -> bool {
        self.used_labels.contains(&id)
    }

    /// Whether a `break` ends the loop or `switch`.
    pub fn is_broken(&self, id: Id) -> bool {
        self.broken[id]
    }

    pub fn around(&self, id: Id) -> Around {
        self.around[id]
    }

    /// Whether control can continue after the statement `id`.
    pub fn completes(&self, id: Id) -> bool {
        self.completes[id]
    }

    // code-gauge-allow functionNcss -- one flat match states how each statement kind completes
    fn statement(&self, ast: &Ast, id: Id, broken: bool, continued: bool) -> bool {
        let field = |name| {
            ast.field(id, name)
                .is_none_or(|child| self.completes[child])
        };
        match ast.kind(id) {
            K::Return | K::Throw | K::Break | K::Continue => false,
            K::Program | K::Block | K::Case | K::Default | K::Else | K::Finally => {
                ast.children(id).all(|child| self.completes[child])
            }
            K::If => {
                ast.field(id, F::Alternative).is_none()
                    || field(F::Consequence)
                    || field(F::Alternative)
            }
            K::While | K::Do | K::For => {
                let condition = ast
                    .field(id, F::Condition)
                    .map(|condition| ast.peel(condition));
                let endless = match condition {
                    Some(condition) => {
                        ast.is(condition, &[K::True, K::Empty])
                            || ast.kind(condition) == K::Number && ast.text(condition) == "1"
                    }
                    None => true,
                };
                let ends_in_body = ast.kind(id) == K::Do && !continued && !field(F::Body);
                broken || !endless && !ends_in_body
            }
            K::Labeled => broken || field(F::Body),
            K::With => field(F::Body),
            K::Switch => {
                let Some(body) = ast.field(id, F::Body) else {
                    return true;
                };
                broken
                    || !ast.children(body).any(|case| ast.kind(case) == K::Default)
                    || ast
                        .children(body)
                        .last()
                        .is_none_or(|case| self.completes[case])
            }
            K::Catch => field(F::Body),
            K::Try => {
                let handled = ast.field(id, F::Handler).is_some() && field(F::Handler);
                (field(F::Body) || handled) && field(F::Finalizer)
            }
            _ => true,
        }
    }
}

fn around_child(ast: &Ast, parent: Id, mut around: Around) -> Around {
    match ast.kind(parent) {
        _ if ast.is_function(parent) => {
            around = Around {
                function: Some(parent),
                ..Around::default()
            }
        }
        K::ClassBody | K::StaticBlock => around = Around::default(),
        K::Finally => around.finalizer = Some(parent),
        K::Switch => around.breakable = Some(parent),
        _ if ast.is_loop(parent) => {
            around.looped = Some(parent);
            around.breakable = Some(parent);
        }
        _ => {}
    }
    around
}

pub fn jump_label<'a>(ast: &Ast<'a>, jump: Id) -> Option<&'a str> {
    ast.field(jump, F::Label).map(|label| ast.text(label))
}
