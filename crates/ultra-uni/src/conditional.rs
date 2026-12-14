//! The complexity of a C, C++, or C# file as written: the code of every arm that some
//! configuration activates counts, and conditional groups inside function bodies count like the
//! control flow they express.

use std::collections::BTreeMap;
use std::ops::Range;

use tree_sitter::{Node, Tree};

use crate::language::Profile;
use crate::metrics::{self, Complexity, Increment, Nesting, Origin};
use crate::preprocessor::{Conditional, Directives, Selection};

struct View {
    selection: Selection,
    tree: Tree,
    code: String,
}

/// A conditional group inside a function body with at least two arms that configurations
/// activate, counting the empty arm of a group without `#else`, so that the reader faces a branch.
struct Group {
    arms: Vec<Arm>,
    end: usize,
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
    let views = parse_views(language, source, directives)?;
    let groups = branching_groups(directives, &views, (language, source), profile)?;
    let arms = ArmDepth::new(&groups);
    let arm_depth = |offset: usize| arms.at(offset);
    let mut merged = Merged::default();
    for view in &views {
        let scan = metrics::scan(&view.code, &view.tree, profile, &arm_depth);
        merged.depth(scan.max_nesting_depth);
        scan.increments.into_iter().for_each(|i| merged.record(i));
        // A directive's nesting is read only where the configuration reaches its group.
        let reached = groups
            .iter()
            .filter(|group| view.selection.active(group.end));
        for arm in reached.flat_map(|group| &group.arms) {
            let nesting = view.nesting_at(&arm.directive, profile, &arm_depth);
            merged.depth(nesting.control + 1);
            merged.record(arm.increment(nesting));
        }
    }
    Ok(merged.complexity())
}

fn parse_views(language: &str, source: &str, directives: &Directives) -> Result<Vec<View>, String> {
    let selections = directives.covering()?;
    let mut views = Vec::with_capacity(selections.len());
    for selection in selections {
        let view = crate::view(source, directives.excluded(&selection))?;
        let code = view.code().to_owned();
        let (_, tree) = crate::parse(language, &code).map_err(|_| crate::PARSE_FAILED)?;
        views.push(View {
            selection,
            tree: tree.ok_or(crate::PARSE_FAILED)?,
            code,
        });
    }
    Ok(views)
}

/// The increments of every configuration, one per origin. Configurations can nest one piece of
/// code differently, so the deepest reading counts.
#[derive(Default)]
struct Merged {
    increments: BTreeMap<Origin, Increment>,
    max_nesting_depth: u32,
}

impl Merged {
    fn record(&mut self, increment: Increment) {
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
        complexity
    }
}

impl View {
    /// The smallest node around the masked directive at `directive`.
    fn around(&self, directive: &Range<usize>) -> Node<'_> {
        self.tree
            .root_node()
            .descendant_for_byte_range(directive.start, directive.end)
            .unwrap_or_else(|| self.tree.root_node())
    }

    fn nesting_at(
        &self,
        directive: &Range<usize>,
        profile: &Profile,
        arm_depth: &dyn Fn(usize) -> u32,
    ) -> Nesting {
        let node = self.around(directive);
        metrics::nesting_within(&self.code, node, profile, arm_depth)
            .deeper(arm_depth(directive.start), arm_depth(node.start_byte()))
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

/// The groups inside function bodies that have at least two arms that configurations activate.
fn branching_groups(
    directives: &Directives,
    views: &[View],
    written: (&str, &str),
    profile: &Profile,
) -> Result<Vec<Group>, String> {
    let mut candidates = Vec::new();
    let mut undecided = Vec::new();
    for group in directives.conditionals() {
        let Some(candidate) = Candidate::read(group, views, profile) else {
            continue;
        };
        if candidate.undecided {
            undecided.push(candidate.group.clone());
        }
        candidates.push(candidate);
    }
    let mut falls_through = directives.fall_through(&undecided)?.into_iter();
    let mut groups = Vec::new();
    for candidate in candidates {
        if candidate.undecided && !falls_through.next().unwrap_or(false) {
            continue;
        }
        groups.push(candidate.into_group(written, profile));
    }
    Ok(groups)
}

/// A group inside a function body that may branch, with the arms that configurations activate.
struct Candidate {
    group: Conditional,
    live: Vec<usize>,
    /// Whether the group branches only if some configuration reaches it without activating its
    /// one active arm, which no configuration of the covering set does.
    undecided: bool,
}

impl Candidate {
    fn read(group: Conditional, views: &[View], profile: &Profile) -> Option<Self> {
        let reached: Vec<_> = (views.iter())
            .filter(|view| view.selection.active(group.end))
            .collect();
        let active = |header: usize| reached.iter().any(|view| view.selection.active(header));
        let live: Vec<_> = (0..group.arms.len())
            .filter(|&i| active(group.arms[i].header))
            .collect();
        let opener = &group.arms[*live.first()?].directive;
        if !reached
            .iter()
            .any(|view| view.inside_function_body(opener, profile))
        {
            return None;
        }
        // A group with `#else` always activates an arm.
        let falls_through = !group.has_else
            && reached
                .iter()
                .any(|view| (group.arms.iter()).all(|arm| !view.selection.active(arm.header)));
        let undecided = live.len() == 1 && !group.has_else && !falls_through;
        (live.len() + usize::from(falls_through) >= 2 || undecided).then_some(Self {
            group,
            live,
            undecided,
        })
    }

    fn into_group(self, (language, source): (&str, &str), profile: &Profile) -> Group {
        let arms = (self.live.iter().enumerate())
            .map(|(i, &written)| {
                let arm = &self.group.arms[written];
                let role = match (i, arm.is_else) {
                    (0, _) => Role::If,
                    (_, true) => Role::Else,
                    (_, false) => Role::Elif,
                };
                let directive = &source[arm.directive.clone()];
                // An `#elif` is read as the second arm of a group.
                let snippet = if written == 0 {
                    format!("{directive}\n#endif\n")
                } else {
                    format!("#if 0\n{directive}\n#endif\n")
                };
                Arm {
                    header: arm.header,
                    directive: arm.directive.clone(),
                    code: arm.code.clone(),
                    role,
                    condition: if arm.is_else {
                        (0, 0)
                    } else {
                        condition_complexity(language, profile, &snippet)
                    },
                }
            })
            .collect();
        Group {
            arms,
            end: self.group.end,
        }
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

/// The complexity of the logical operators in the condition of the last directive of `snippet`,
/// a conditional group, counted as in the condition of an `if`.
fn condition_complexity(language: &str, profile: &Profile, snippet: &str) -> (u32, u64) {
    match crate::parse(language, snippet) {
        Ok((_, Some(tree))) => {
            let complexity = metrics::complexity(snippet, &tree, profile);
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
