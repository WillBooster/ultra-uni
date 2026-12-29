//! The complexity of a C, C++, or C# file as written: the code of every arm that some
//! configuration activates counts, and conditional groups inside function bodies count like the
//! control flow they express.

use std::ops::Range;

use tree_sitter::{Node, SourceView, Tree};

use crate::format::merge;
use crate::functions::{function_body, is_definition};
use crate::language::Profile;
use crate::merge::{Complexity, Merged};
use crate::metrics::{self, Detail, Increment, Nesting, Origin, ScanMode, Score};
use crate::ncss;
use crate::preprocessor::{ArmDirective, Conditional, Coverage, Directives, Selection, Space};
use crate::tree::walk;

/// One configuration of the file, parsed.
struct View<'a> {
    source: SourceView<'a>,
    tree: Tree,
}

/// Parses the configurations of one file. The trees that the search for groups parsed are kept, by
/// the position of their configurations, to scan without parsing them again. The text of a view is as
/// long as the file however few nodes it has, but quick to make again.
struct Views<'a> {
    language: &'a str,
    source: &'a str,
    directives: &'a Directives<'a>,
    kept: Vec<Option<Tree>>,
    /// How many more nodes the kept trees may have.
    room: usize,
}

/// How many nodes the kept trees of a file may have in total.
const KEPT_NODES: usize = 2 * 1024 * 1024;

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
    condition: (u32, u32),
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
/// `written` is the tree of the file as written.
pub fn complexity(
    source: &str,
    written: Node,
    directives: &Directives,
    profile: &Profile,
    detail: Detail,
    extended: Option<&mut crate::extended::Tokens>,
) -> Result<Complexity, String> {
    let language = directives.language;
    let searched = directives.arms_with_code();
    let Coverage {
        mut selections,
        mut space,
    } = directives.coverage_of(&searched)?;
    let mut views = Views::new(language, source, directives);
    let groups =
        groups_in_function_bodies(&mut views, &searched, &mut selections, &mut space, profile)?;
    let groups = branching_groups(groups, &selections, &mut space, language, profile)?;
    let arms = ArmDepth::new(&groups);
    let arm_depth = |offset: usize| arms.at(offset);
    let mut merged = Merged::new(detail);
    let mut configurations = extended
        .as_ref()
        .map(|_| crate::extended::Configurations::default());
    for (i, selection) in selections.iter().enumerate() {
        let view = views.take(i, selection)?;
        if let Some(configurations) = &mut configurations {
            configurations.add(language, source, view.tree.root_node());
        }
        let opened: Vec<_> = (groups.iter())
            .filter(|group| selection.active(group.arms[0].header))
            .collect();
        let tokens: Vec<_> = (opened.iter())
            .map(|group| view.first_code_token(group.arms[0].code.start))
            .collect();
        let scan = metrics::scan(
            view.code(),
            view.tree.root_node(),
            profile,
            &arm_depth,
            &tokens,
            ScanMode::Configuration(detail),
        );
        for (group, level) in opened.into_iter().zip(merged.add(scan)) {
            let nesting = level.deeper(arm_depth(group.arms[0].directive.start));
            group
                .arms
                .iter()
                .for_each(|arm| merged.record(arm.increment(nesting)));
        }
    }
    if let (Some(extended), Some(configurations)) = (extended, configurations) {
        *extended = configurations.finish();
    }
    let dead = dead_arms(directives, &searched, &selections);
    record_directive_lines(&mut merged, source, directives, written, &dead, profile);
    Ok(merged.complexity(source, detail))
}

/// Counts the `#include` and `#define` lines outside `dead` arms, which are statements of the file
/// as written although every view hides them.
fn record_directive_lines(
    merged: &mut Merged,
    source: &str,
    directives: &Directives,
    written: Node,
    dead: &[Range<usize>],
    profile: &Profile,
) {
    let definitions: Vec<_> = directives.definitions().collect();
    let mut starts = Vec::new();
    walk(written, |node, _| {
        let start = node.start_byte();
        if let Some(arm) = arm_around(dead, start) {
            return node.end_byte() > arm.end;
        }
        // C#'s grammar keeps an arm that it takes for inactive as text.
        if node.kind() == "preproc_inactive" {
            let first = definitions.partition_point(|&definition| definition < start);
            starts.extend(
                (definitions[first..].iter().copied())
                    .take_while(|&definition| definition < node.end_byte())
                    .filter(|&definition| arm_around(dead, definition).is_none()),
            );
        } else if ncss::is_directive_statement(node, node.kind(), source, profile) {
            starts.push(start);
        }
        true
    });
    for (&start, function) in starts.iter().zip(merged.functions_at(&starts)) {
        merged.record(Increment {
            origin: Origin::DirectiveLine(start),
            place: Nesting {
                function,
                ..Nesting::default()
            },
            score: Score {
                ncss: 1,
                ..Score::default()
            },
        });
    }
}

fn arm_around(arms: &[Range<usize>], offset: usize) -> Option<&Range<usize>> {
    arms.get(arms.partition_point(|arm| arm.end <= offset))
        .filter(|arm| arm.start <= offset)
}

/// The code of the arms that no configuration activates, in document order and disjoint. Whether
/// an arm without code of its own can be active is not searched, unless its condition says so.
fn dead_arms(
    directives: &Directives,
    searched: &[bool],
    selections: &[Selection],
) -> Vec<Range<usize>> {
    let is_dead = |arm: &ArmDirective| {
        arm.condition.as_deref().map(str::trim) == Some("0")
            || searched[arm.header] && !selections.iter().any(|s| s.active(arm.header))
    };
    let groups = directives.conditionals();
    let arms = groups.iter().flat_map(|group| &group.arms);
    merge(
        arms.filter(|arm| is_dead(arm))
            .map(|arm| arm.code.clone())
            .collect(),
    )
}

impl<'a> Views<'a> {
    fn new(language: &'a str, source: &'a str, directives: &'a Directives<'a>) -> Self {
        Self {
            language,
            source,
            directives,
            kept: Vec::new(),
            // A Worker never gives back memory that it once used, so that later calls would have
            // less.
            room: if crate::worker::has_budget() {
                0
            } else {
                KEPT_NODES
            },
        }
    }

    fn take(&mut self, configuration: usize, selection: &Selection) -> Result<View<'a>, String> {
        match self.kept.get_mut(configuration).and_then(Option::take) {
            Some(tree) => Ok(View {
                source: self.text(selection)?,
                tree,
            }),
            None => self.parse(selection),
        }
    }

    fn keep(&mut self, configuration: usize, tree: Tree) {
        if let Some(room) = self.room.checked_sub(tree.root_node().descendant_count()) {
            self.room = room;
            self.kept.resize_with(configuration, || None);
            self.kept.push(Some(tree));
        }
    }

    fn parse(&self, selection: &Selection) -> Result<View<'a>, String> {
        let source = self.text(selection)?;
        let (_, tree) =
            crate::parse(self.language, source.code()).map_err(|_| crate::PARSE_FAILED)?;
        Ok(View {
            source,
            tree: tree.ok_or(crate::PARSE_FAILED)?,
        })
    }

    fn text(&self, selection: &Selection) -> Result<SourceView<'a>, String> {
        crate::view(
            self.source,
            self.directives.excluded_with_directive_lines(selection),
        )
    }
}

impl View<'_> {
    fn code(&self) -> &str {
        self.source.code()
    }

    /// The range of the first code token at or after `offset`, or of the whole tree if none.
    fn first_code_token(&self, offset: usize) -> Range<usize> {
        let root = self.tree.root_node();
        first_code_token(root, offset).unwrap_or(root).byte_range()
    }

    /// Marks the groups that `selection`, which this view shows, reaches inside a function body.
    fn mark_inside(
        &self,
        groups: &[Conditional],
        inside: &mut [bool],
        selection: &Selection,
        profile: &Profile,
    ) {
        let bodies = self.function_bodies(profile);
        let in_body = |directive: &Range<usize>| {
            let body = bodies.partition_point(|body| body.end < directive.end);
            bodies
                .get(body)
                .is_some_and(|body| body.start <= directive.start)
        };
        for (group, inside) in groups.iter().zip(inside) {
            let opener = (group.arms.iter())
                .find(|arm| selection.active(arm.header))
                .unwrap_or(&group.arms[0]);
            *inside = *inside || selection.active(group.end) && in_body(&opener.directive);
        }
    }

    /// The function bodies that no other function body encloses, in order. A function's lambdas
    /// can lie outside its body, as in a member initializer list.
    fn function_bodies(&self, profile: &Profile) -> Vec<Range<usize>> {
        let mut bodies = Vec::new();
        walk(self.tree.root_node(), |node, _| {
            let kind = node.kind();
            if profile.functions.contains(&kind) && is_definition(node, kind, None, profile) {
                bodies.extend(function_body(node).map(|body| body.byte_range()));
            }
            true
        });
        bodies.sort_by_key(|body| (body.start, std::cmp::Reverse(body.end)));
        let mut outermost: Vec<Range<usize>> = Vec::new();
        for body in bodies {
            if outermost.last().is_none_or(|last| last.end <= body.start) {
                outermost.push(body);
            }
        }
        outermost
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
fn groups_in_function_bodies(
    views: &mut Views,
    searched: &[bool],
    selections: &mut Vec<Selection>,
    space: &mut Space,
    profile: &Profile,
) -> Result<Vec<Conditional>, String> {
    let unsearched = |group: &Conditional| group.arms.iter().any(|arm| !searched[arm.header]);
    let mut groups: Vec<_> = (views.directives.conditionals().into_iter())
        .filter(|group| unsearched(group) || Candidate::read(group.clone(), selections).is_some())
        .collect();
    let mut inside = vec![false; groups.len()];
    let mut tried = vec![false; searched.len()];
    let mut parsed = 0;
    while parsed < selections.len() {
        for (i, selection) in selections.iter().enumerate().skip(parsed) {
            if inside.iter().all(|&inside| inside) {
                break;
            }
            let view = views.parse(selection)?;
            view.mark_inside(&groups, &mut inside, selection, profile);
            views.keep(i, view.tree);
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
    fn increment(&self, place: Nesting) -> Increment {
        let (cyclomatic, flat, nested) = match self.role {
            Role::If => (1, 0, 1),
            Role::Elif => (1, 1, 0),
            Role::Else => (0, 1, 0),
        };
        Increment {
            origin: Origin::Directive(self.directive.start),
            place,
            score: Score {
                cyclomatic: cyclomatic + self.condition.0,
                flat: flat + self.condition.1,
                nested,
                ncss: 0,
            },
        }
    }
}

/// The complexity of the logical operators in a directive's condition, counted as in the
/// condition of an `if`.
fn condition_complexity(language: &str, profile: &Profile, condition: &str) -> (u32, u32) {
    let snippet = format!("#if {condition}\n#endif\n");
    let Ok((_, Some(tree))) = crate::parse(language, &snippet) else {
        return (0, 0);
    };
    let directive = tree.root_node().child(0);
    let Some(condition) = directive.and_then(|node| node.child_by_field_name("condition")) else {
        return (0, 0);
    };
    let mut merged = Merged::default();
    merged.add(metrics::scan(
        &snippet,
        condition,
        profile,
        &|_| 0,
        &[],
        ScanMode::Configuration(Detail::Summary),
    ));
    let complexity = merged.complexity(&snippet, Detail::Summary);
    let cognitive = u32::try_from(complexity.cognitive_complexity).unwrap_or(u32::MAX);
    (complexity.cyclomatic_complexity, cognitive)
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
