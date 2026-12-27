use std::collections::HashMap;
use std::ops::Range;

use tree_sitter::Node;

use super::{Nesting, Step};

pub(super) struct TokenLevels<'a> {
    tokens: &'a [Range<usize>],
    waiting: HashMap<usize, Vec<usize>>,
    pub found: Vec<Nesting>,
}

impl<'a> TokenLevels<'a> {
    pub fn new(tokens: &'a [Range<usize>]) -> Self {
        let mut waiting: HashMap<usize, Vec<usize>> = HashMap::new();
        for (index, token) in tokens.iter().enumerate() {
            waiting.entry(token.start).or_default().push(index);
        }
        Self {
            tokens,
            waiting,
            found: vec![Nesting::default(); tokens.len()],
        }
    }

    pub fn observe(&mut self, node: Node, path: &[Step]) {
        let Some(indices) = self.waiting.get_mut(&node.start_byte()) else {
            return;
        };
        // The first node visited that starts at a token and covers it is the outermost.
        indices.retain(|&i| {
            if node.end_byte() < self.tokens[i].end {
                return true;
            }
            self.found[i] = path[level_owner(path)].inner;
            false
        });
    }
}

fn level_owner(path: &[Step]) -> usize {
    let node = path.len() - 1;
    // An else-if chain shares the level of its first branch.
    let mut first = if matches!(path[node].kind, "else" | "else_clause") {
        node.saturating_sub(1)
    } else if path[node].continues_chain {
        node
    } else {
        return node.saturating_sub(1);
    };
    while path[first].continues_chain {
        let kind = path[first].kind;
        let Some(owner) = path[..first].iter().rposition(|step| step.kind == kind) else {
            break;
        };
        first = owner;
    }
    first.saturating_sub(1)
}

pub(super) fn function_place(current: &Step, arm_depth: &dyn Fn(usize) -> u32) -> Nesting {
    // A function whose ends lie in different arms is not inside either.
    let start = arm_depth(current.node.start_byte());
    let end = arm_depth(current.node.end_byte().saturating_sub(1));
    let excess = start.saturating_sub(end);
    let mut place = current.inner;
    place.cognitive -= excess;
    place.control -= excess;
    place
}
