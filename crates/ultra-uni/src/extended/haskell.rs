use std::collections::{BinaryHeap, HashMap};

use tree_sitter::Node;

use crate::lint::{LineIndex, Position};
use crate::tree::walk_cursor;

#[derive(Clone, Copy)]
struct Scope {
    owner: usize,
    start: Start,
    end: usize,
    result: Option<(usize, usize)>,
}

#[derive(Clone, Copy)]
enum Start {
    At(usize),
    Binder,
    Pattern { end: usize, resume: usize },
}

#[derive(Clone, Copy)]
enum Role {
    Ignore,
    Read,
    Bind(Scope),
}

struct Frame<'tree> {
    node: Node<'tree>,
    role: Role,
}

struct Event<'a> {
    at: usize,
    name: &'a str,
    binding: Option<(usize, usize)>,
}

pub(super) fn reads(root: Node, source: &str, lines: &LineIndex) -> Vec<Position> {
    let mut events = Vec::new();
    let mut path = Vec::new();
    walk_cursor(root, |cursor, depth| {
        path.truncate(depth);
        let node = cursor.node();
        let field = cursor.field_name().unwrap_or_default();
        if !node.is_named() || node.is_missing() || skip(node, field) {
            return false;
        }
        let role = child_role(&path, field);
        if matches!(node.kind(), "variable" | "implicit_variable" | "operator") {
            let name = &source[node.byte_range()];
            record(&mut events, name, node.start_byte(), role);
            return false;
        }
        path.push(Frame { node, role });
        true
    });
    resolve(events, lines)
}

fn skip(node: Node, field: &str) -> bool {
    matches!(field, "type" | "kind" | "multiplicity")
        || node.kind() == "qualified" && field != "field"
        || matches!(
            node.kind(),
            "projection_selector" | "field_path" | "type_application" | "type_binder"
        )
        || node.kind() == "function" && node.child_by_field_name("result").is_some()
}

fn child_role(path: &[Frame], field: &str) -> Role {
    let Some((parent, ancestors)) = path.split_last() else {
        return Role::Ignore;
    };
    let node = parent.node;
    match (node.kind(), field) {
        ("match", _) | ("lambda" | "view_pattern" | "splice" | "bind", "expression") => Role::Read,
        ("lambda" | "function" | "alternative" | "proc", "patterns" | "pattern" | "head") => {
            Role::Bind(Scope {
                start: Start::Binder,
                ..Scope::whole(node)
            })
        }
        ("infix", "operator") => ancestors.last().map_or(Role::Ignore, |f| f.role),
        ("where_clause", "binds") => ancestors
            .last()
            .map_or(Role::Ignore, |f| Role::Bind(Scope::whole(f.node))),
        ("let_in", "binds") => Role::Bind(Scope::whole(node)),
        ("let", "binds") | ("generator" | "pattern_guard", "pattern") => sequence(node, ancestors),
        ("bind", "pattern") if node.child_by_field_name("expression").is_some() => {
            sequence(node, ancestors)
        }
        ("signature", "name" | "names") | ("projection", "field") => Role::Ignore,
        ("field_pattern", "field") if node.child_by_field_name("pattern").is_some() => Role::Ignore,
        ("field_update", "field") if node.child_by_field_name("expression").is_some() => {
            Role::Ignore
        }
        _ => parent.role,
    }
}

impl Scope {
    fn whole(node: Node) -> Self {
        Self {
            owner: node.start_byte(),
            start: Start::At(node.start_byte()),
            end: node.end_byte(),
            result: None,
        }
    }
}

fn sequence(statement: Node, ancestors: &[Frame]) -> Role {
    let Some((group, outer)) = ancestors.split_last() else {
        return Role::Ignore;
    };
    let mut scope = Scope::whole(group.node);
    match (group.node.kind(), outer.last()) {
        ("guards", Some(m)) => scope = Scope::whole(m.node),
        ("qualifiers", Some(list)) => {
            scope.owner = list.node.start_byte();
            scope.result = list
                .node
                .child_by_field_name("expression")
                .map(|n| (n.start_byte(), n.end_byte()));
        }
        ("rec", Some(block)) => {
            scope.end = block.node.end_byte();
            return Role::Bind(scope);
        }
        ("do", _) if group.node.child(0).is_some_and(|n| n.kind() == "mdo") => {
            return Role::Bind(scope);
        }
        _ => {}
    }
    scope.start = match statement.child_by_field_name("pattern") {
        Some(pattern) => Start::Pattern {
            end: pattern.end_byte(),
            resume: statement.end_byte(),
        },
        None => Start::At(statement.start_byte()),
    };
    Role::Bind(scope)
}

fn record<'a>(events: &mut Vec<Event<'a>>, name: &'a str, at: usize, role: Role) {
    match role {
        Role::Ignore => {}
        Role::Read => events.push(Event {
            at,
            name,
            binding: None,
        }),
        Role::Bind(scope) => {
            let mut bind = |(at, end)| {
                events.push(Event {
                    at,
                    name,
                    binding: Some((scope.owner, end)),
                })
            };
            let start = match scope.start {
                Start::At(start) => start,
                Start::Binder => at,
                Start::Pattern { end, resume } => {
                    bind((at, end));
                    resume
                }
            };
            bind((start, scope.end));
            if let Some(result) = scope.result {
                bind(result);
            }
        }
    }
}

fn resolve(mut events: Vec<Event>, lines: &LineIndex) -> Vec<Position> {
    events.sort_unstable_by_key(|event| (event.at, event.binding.is_none()));
    let mut active = HashMap::<_, BinaryHeap<_>>::new();
    let mut reads = Vec::new();
    for event in events {
        if let Some(binding) = event.binding {
            active.entry(event.name).or_default().push(binding);
        } else if let Some(scopes) = active.get_mut(event.name) {
            while scopes.peek().is_some_and(|&(_, end)| end <= event.at) {
                scopes.pop();
            }
            if let Some(&(owner, _)) = scopes.peek() {
                reads.push(lines.position(owner));
            }
        }
    }
    reads.sort_unstable();
    reads
}
