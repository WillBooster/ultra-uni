//! The complexity of a C, C++, or C# file as written: the code of every arm that some
//! configuration activates counts, and conditional groups inside function bodies count like the
//! control flow they express.

use std::collections::BTreeMap;
use std::ops::Range;

use tree_sitter::{Node, SourceView, Tree};

use crate::language::Profile;
use crate::metrics::{self, Complexity, Increment, Nesting, Origin, SequencePart};
use crate::preprocessor::{Conditional, Coverage, Directives, Selection, Space};

/// One configuration of the file, parsed. Each view is dropped before the next is parsed, so a
/// call holds one tree at a time.
struct View<'a> {
    source: SourceView<'a>,
    tree: Tree,
}

/// A conditional group inside a function body with at least two arms that configurations
/// activate, counting the empty arm of a group without `#else`, so that the reader faces a branch.
struct Group {
    arms: Vec<Arm>,
}

struct Arm {
    header: usize,
    directive: Range<usize>,
    code: Range<usize>,
    role: Role,
    /// The cyclomatic and cognitive complexity of the logical operators in the condition.
    condition: (u32, u64),
}

/// The control flow that an arm's directive expresses. Arms that no configuration activates are
/// left out, so the first arm left is the `if` even when its directive is an `#elif`.
enum Role {
    If,
    Elif,
    Else,
}

/// How many arms of branching groups enclose each offset.
struct ArmDepth {
    starts: Vec<usize>,
    ends: Vec<usize>,
}

/// Merges the increments of the configurations of a covering set, each identified by its
/// position in the original file, so that code that several configurations show counts once.
pub fn complexity(
    language: &str,
    source: &str,
    directives: &Directives,
    profile: &Profile,
) -> Result<Complexity, String> {
    let searched = directives.arms_with_code();
    let Coverage {
        mut selections,
        mut space,
    } = directives.coverage_of(&searched)?;
    let parse = |selection: &Selection| View::parse(language, source, directives, selection);
    let groups = groups_in_function_bodies(
        directives,
        &searched,
        &mut selections,
        &mut space,
        &parse,
        profile,
    )?;
    let groups = branching_groups(groups, &selections, &mut space, language, profile)?;
    let arms = ArmDepth::new(&groups);
    let arm_depth = |offset: usize| arms.at(offset);
    let mut merged = Merged::default();
    for selection in &selections {
        let view = parse(selection)?;
        let scan = metrics::scan(view.code(), &view.tree, profile, &arm_depth, true);
        merged.depth(scan.max_nesting_depth);
        scan.increments.into_iter().for_each(|i| merged.record(i));
        merged.sequences(scan.operators);
        let opened = (groups.iter()).filter(|group| selection.active(group.arms[0].header));
        for group in opened {
            let nesting = view.nesting_of(&group.arms[0], profile, &arm_depth);
            merged.depth(nesting.control + 1);
            group
                .arms
                .iter()
                .for_each(|arm| merged.record(arm.increment(nesting)));
        }
    }
    Ok(merged.complexity())
}

/// The increments of every configuration, one per origin. Configurations can nest one piece of
/// code differently, so the deepest reading counts.
#[derive(Default)]
struct Merged {
    increments: BTreeMap<Origin, Increment>,
    /// Functions, joined wherever two share a name position or an end.
    functions: Joined<(bool, u16, u32, usize)>,
    /// Sequences of one logical operator, joined wherever two share a part.
    sequences: Joined<SequencePart>,
    max_nesting_depth: u32,
}

impl Merged {
    fn record(&mut self, increment: Increment) {
        if let Origin::Function {
            kind,
            depth,
            name,
            end,
        } = increment.origin
        {
            self.functions
                .record([(false, kind, depth, name), (true, kind, depth, end)]);
            return;
        }
        let kept = self
            .increments
            .entry(increment.origin)
            .or_insert(Increment {
                functions: 0,
                cyclomatic: 0,
                cognitive: 0,
                ..increment
            });
        kept.functions = kept.functions.max(increment.functions);
        kept.cyclomatic = kept.cyclomatic.max(increment.cyclomatic);
        kept.cognitive = kept.cognitive.max(increment.cognitive);
    }

    fn sequences(&mut self, operators: Vec<Vec<SequencePart>>) {
        operators
            .into_iter()
            .for_each(|parts| self.sequences.record(parts));
    }

    fn depth(&mut self, depth: u32) {
        self.max_nesting_depth = self.max_nesting_depth.max(depth);
    }

    fn complexity(&self) -> Complexity {
        let mut complexity = Complexity {
            function_count: 0,
            cyclomatic: 1,
            cognitive: 0,
            max_nesting_depth: self.max_nesting_depth,
        };
        for increment in self.increments.values() {
            complexity.add(increment);
        }
        let functions = self.functions.count();
        complexity.function_count += functions;
        complexity.cyclomatic += functions;
        complexity.cognitive += u64::from(self.sequences.count());
        complexity
    }
}

/// Items of every configuration, each identified by several keys, joined wherever two share a
/// key.
struct Joined<K> {
    /// The item each key belongs to.
    keys: BTreeMap<K, usize>,
    parents: Vec<usize>,
}

impl<K> Default for Joined<K> {
    fn default() -> Self {
        Self {
            keys: BTreeMap::new(),
            parents: Vec::new(),
        }
    }
}

impl<K: Ord> Joined<K> {
    fn record(&mut self, keys: impl IntoIterator<Item = K>) {
        let item = self.parents.len();
        self.parents.push(item);
        for key in keys {
            if let Some(&other) = self.keys.get(&key) {
                let (a, b) = (self.root(item), self.root(other));
                self.parents[a] = b;
            } else {
                self.keys.insert(key, item);
            }
        }
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.parents[i] != i {
            self.parents[i] = self.parents[self.parents[i]];
            i = self.parents[i];
        }
        i
    }

    fn count(&self) -> u32 {
        let roots = (0..self.parents.len()).filter(|&i| self.parents[i] == i);
        u32::try_from(roots.count()).unwrap_or(u32::MAX)
    }
}

impl<'a> View<'a> {
    fn parse(
        language: &str,
        source: &'a str,
        directives: &Directives,
        selection: &Selection,
    ) -> Result<Self, String> {
        let source = crate::view(source, directives.excluded_with_directive_lines(selection))?;
        let (_, tree) = crate::parse(language, source.code()).map_err(|_| crate::PARSE_FAILED)?;
        Ok(Self {
            source,
            tree: tree.ok_or(crate::PARSE_FAILED)?,
        })
    }

    fn code(&self) -> &str {
        self.source.code()
    }

    /// The smallest node around the masked directive at `directive`.
    fn around(&self, directive: &Range<usize>) -> Node<'_> {
        self.tree
            .root_node()
            .descendant_for_byte_range(directive.start, directive.end)
            .unwrap_or_else(|| self.tree.root_node())
    }

    /// The nesting of the group whose first arm is `opener`, which this view activates: the
    /// level of the outermost node that starts where the code of the arm does.
    fn nesting_of(
        &self,
        opener: &Arm,
        profile: &Profile,
        arm_depth: &dyn Fn(usize) -> u32,
    ) -> Nesting {
        let root = self.tree.root_node();
        let mut node = first_code_token(root, opener.code.start).unwrap_or(root);
        while let Some(parent) = node
            .parent()
            .filter(|p| p.start_byte() == node.start_byte())
        {
            node = parent;
        }
        let owner = metrics::level_owner(node, profile);
        metrics::nesting_within(self.code(), owner, profile, arm_depth)
            .deeper(arm_depth(opener.directive.start))
    }

    /// Marks the groups that `selection`, which this view shows, reaches inside a function body.
    fn mark_inside(
        &self,
        groups: &[Conditional],
        inside: &mut [bool],
        selection: &Selection,
        profile: &Profile,
    ) {
        for (group, inside) in groups.iter().zip(inside) {
            let opener = (group.arms.iter())
                .find(|arm| selection.active(arm.header))
                .unwrap_or(&group.arms[0]);
            *inside = *inside
                || selection.active(group.end)
                    && self.inside_function_body(&opener.directive, profile);
        }
    }

    fn inside_function_body(&self, directive: &Range<usize>, profile: &Profile) -> bool {
        std::iter::successors(Some(self.around(directive)), Node::parent).any(|node| {
            metrics::is_function_definition(node, profile)
                && metrics::function_body(node).is_some_and(|body| {
                    body.start_byte() <= directive.start && directive.end <= body.end_byte()
                })
        })
    }
}

/// The first token at or after `offset` that is not an extra such as a comment.
fn first_code_token(root: Node, offset: usize) -> Option<Node> {
    let mut cursor = root.walk();
    cursor.goto_first_child_for_byte(offset)?;
    loop {
        let node = cursor.node();
        let is_leaf = node.child_count() == 0;
        if node.end_byte() <= offset || node.is_extra() || is_leaf && node.start_byte() < offset {
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return None;
                }
            }
        } else if is_leaf {
            return Some(node);
        } else {
            cursor.goto_first_child();
        }
    }
}

/// The groups inside function bodies that may branch. The arms of those groups outside
/// `searched` are searched for here, and the configurations that activate them join `selections`.
fn groups_in_function_bodies<'s>(
    directives: &Directives,
    searched: &[bool],
    selections: &mut Vec<Selection>,
    space: &mut Space,
    parse: &dyn Fn(&Selection) -> Result<View<'s>, String>,
    profile: &Profile,
) -> Result<Vec<Conditional>, String> {
    let unsearched = |group: &Conditional| group.arms.iter().any(|arm| !searched[arm.header]);
    let mut groups: Vec<_> = (directives.conditionals().into_iter())
        .filter(|group| unsearched(group) || Candidate::read(group.clone(), selections).is_some())
        .collect();
    let mut inside = vec![false; groups.len()];
    let mut tried = vec![false; searched.len()];
    let mut parsed = 0;
    while parsed < selections.len() {
        for selection in &selections[parsed..] {
            if inside.iter().all(|&inside| inside) {
                break;
            }
            parse(selection)?.mark_inside(&groups, &mut inside, selection, profile);
        }
        parsed = selections.len();
        let arms = (groups.iter().zip(&inside))
            .filter(|(_, inside)| **inside)
            .flat_map(|(group, _)| &group.arms);
        for arm in arms {
            if !searched[arm.header]
                && !std::mem::replace(&mut tried[arm.header], true)
                && !selections
                    .iter()
                    .any(|selection| selection.active(arm.header))
            {
                selections.extend(space.activate(arm.header)?);
            }
        }
    }
    let mut inside = inside.into_iter();
    groups.retain(|_| inside.next().unwrap_or(false));
    Ok(groups)
}

/// The groups among `groups` that have at least two arms that configurations activate.
fn branching_groups(
    groups: Vec<Conditional>,
    selections: &[Selection],
    space: &mut Space,
    language: &str,
    profile: &Profile,
) -> Result<Vec<Group>, String> {
    let candidates: Vec<_> = (groups.into_iter())
        .filter_map(|group| Candidate::read(group, selections))
        .collect();
    let undecided: Vec<_> = (candidates.iter())
        .filter(|candidate| candidate.undecided)
        .map(|candidate| candidate.group.clone())
        .collect();
    let mut falls_through = space.fall_through(&undecided)?.into_iter();
    let mut groups = Vec::new();
    for candidate in candidates {
        if candidate.undecided && !falls_through.next().unwrap_or(false) {
            continue;
        }
        groups.push(candidate.into_group(language, profile));
    }
    Ok(groups)
}

/// A group that may branch, with the arms that configurations activate.
struct Candidate {
    group: Conditional,
    live: Vec<usize>,
    /// Whether the group branches only if some configuration reaches it without activating its
    /// one active arm, which no configuration of the covering set does.
    undecided: bool,
}

impl Candidate {
    fn read(group: Conditional, selections: &[Selection]) -> Option<Self> {
        let reached: Vec<_> = (selections.iter())
            .filter(|selection| selection.active(group.end))
            .collect();
        let active = |header: usize| reached.iter().any(|selection| selection.active(header));
        let live: Vec<_> = (0..group.arms.len())
            .filter(|&i| active(group.arms[i].header))
            .collect();
        live.first()?;
        // A group with `#else` always activates an arm.
        let falls_through = !group.has_else
            && reached
                .iter()
                .any(|selection| (group.arms.iter()).all(|arm| !selection.active(arm.header)));
        let undecided = live.len() == 1 && !group.has_else && !falls_through;
        (live.len() + usize::from(falls_through) >= 2 || undecided).then_some(Self {
            group,
            live,
            undecided,
        })
    }

    fn into_group(self, language: &str, profile: &Profile) -> Group {
        let arms = (self.live.iter().enumerate())
            .map(|(i, &written)| {
                let arm = &self.group.arms[written];
                let role = match (i, arm.is_else) {
                    (0, _) => Role::If,
                    (_, true) => Role::Else,
                    (_, false) => Role::Elif,
                };
                Arm {
                    header: arm.header,
                    directive: arm.directive.clone(),
                    code: arm.code.clone(),
                    role,
                    condition: arm.condition.as_ref().map_or((0, 0), |condition| {
                        condition_complexity(language, profile, condition)
                    }),
                }
            })
            .collect();
        Group { arms }
    }
}

impl Arm {
    fn increment(&self, nesting: Nesting) -> Increment {
        let (cyclomatic, cognitive) = match self.role {
            Role::If => (1, 1 + u64::from(nesting.cognitive)),
            Role::Elif => (1, 1),
            Role::Else => (0, 1),
        };
        Increment {
            origin: Origin::Directive(self.header),
            functions: 0,
            cyclomatic: cyclomatic + self.condition.0,
            cognitive: cognitive + self.condition.1,
        }
    }
}

/// The complexity of the logical operators in a directive's condition, counted as in the
/// condition of an `if`.
fn condition_complexity(language: &str, profile: &Profile, condition: &str) -> (u32, u64) {
    let snippet = format!("#if {condition}\n#endif\n");
    match crate::parse(language, &snippet) {
        Ok((_, Some(tree))) => {
            let complexity = metrics::complexity(&snippet, &tree, profile);
            (complexity.cyclomatic - 1, complexity.cognitive)
        }
        _ => (0, 0),
    }
}

impl ArmDepth {
    fn new(groups: &[Group]) -> Self {
        let arms = groups.iter().flat_map(|group| &group.arms);
        let mut starts: Vec<_> = arms.clone().map(|arm| arm.code.start).collect();
        let mut ends: Vec<_> = arms.map(|arm| arm.code.end).collect();
        starts.sort_unstable();
        ends.sort_unstable();
        Self { starts, ends }
    }

    /// Arms nest or are disjoint, so the arms that start at or before `offset` and have not
    /// ended there enclose it.
    fn at(&self, offset: usize) -> u32 {
        let started = self.starts.partition_point(|&start| start <= offset);
        let ended = self.ends.partition_point(|&end| end <= offset);
        u32::try_from(started - ended).unwrap_or(u32::MAX)
    }
}
