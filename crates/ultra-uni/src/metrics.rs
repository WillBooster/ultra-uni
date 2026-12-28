//! Finds what a syntax tree scores for complexity and size, node by node.

use std::collections::HashMap;
use std::ops::Range;

use tree_sitter::{Node, Tree, TreeCursor};

use crate::cases::Labels;
use crate::clones;
use crate::functions::{self, Function};
use crate::language::{Category, Profile, TopLevel};
use crate::merge::{Complexity, Merged, Totals};
use crate::ncss;
use crate::tree::{KindCache, first_code_child, walk_cursor};

mod levels;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Full,
    Detailed,
    Summary,
}

pub enum ScanMode {
    Single(Detail),
    Configuration(Detail),
    /// A summary that also lists the statements.
    Statements,
}

/// The written code that causes an increment, by its byte offsets, which every view of a file
/// shares with the file.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    /// When merging views, `ordinal` distinguishes nodes of one kind that start together,
    /// counting from the outermost. It stays zero for a single scan.
    Node {
        start: usize,
        kind: u16,
        ordinal: u32,
    },
    /// A conditional directive or a logical sequence, by the position of its header or operator.
    Directive(usize),
    Logical(usize),
    /// An `#include` or `#define`, by where it starts.
    DirectiveLine(usize),
    /// The code that runs outside every declaration.
    TopLevel,
}

/// What one piece of code scores, and where it stands.
#[derive(Clone, Copy)]
pub struct Increment {
    pub origin: Origin,
    pub place: Nesting,
    pub score: Score,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Score {
    pub cyclomatic: u32,
    /// Cognitive points that do not depend on nesting.
    pub flat: u32,
    /// Control structures, each worth one cognitive point plus one per level around it.
    pub nested: u32,
    pub ncss: u32,
}

/// An `&&` or `||` sequence that an operator belongs to, by the parts that the operator touches.
pub struct Operator {
    /// The operator token comes first so a merged sequence can identify where it scores.
    pub parts: Vec<SequencePart>,
    pub place: Nesting,
}

/// Where a logical operator token or one of its operands starts, with the operator. An operand
/// that only some configurations show changes a sequence's other parts, and in a binary tree an
/// operand that is an expression of the same operator starts where its first operand does.
pub type SequencePart = (&'static str, usize);

#[derive(Default)]
pub struct Scan {
    /// A single view can total scores during traversal. Multiple views need
    /// individual origins to avoid counting shared code twice.
    pub running: Option<Totals>,
    pub increments: Vec<Increment>,
    pub functions: Vec<Function>,
    pub operators: Vec<Operator>,
    /// For each token that `scan` was given, the syntactic nesting of the code that starts
    /// there: what the level owner of the outermost node starting at the token gives its children.
    pub levels: Vec<Nesting>,
    /// What `clones` compares, in preorder.
    pub statements: Option<Vec<clones::Statement>>,
}

#[derive(Clone, Copy, Default)]
pub struct Nesting {
    /// Nesting level for cognitive complexity, which nested functions and classes also increase.
    pub cognitive: u32,
    /// Depth of control structures.
    pub control: u32,
    /// The innermost function around the code, by its index among the functions of the scan.
    pub function: Option<usize>,
    /// Whether the code belongs to a class inside that function instead of to the function's own
    /// paths.
    pub in_class: bool,
    /// Whether the code is directly in the body of such a class, which already nests its methods.
    pub is_member: bool,
}

impl Nesting {
    /// The nesting inside `arms` more levels, such as conditional arms that nest like control
    /// structures.
    pub fn deeper(mut self, arms: u32) -> Self {
        self.cognitive += arms;
        self.control += arms;
        self
    }
}

/// A node being visited or one of its ancestors, with what its children need to know about it.
pub struct Step<'t> {
    pub node: Node<'t>,
    pub kind: &'t str,
    pub category: Category,
    pub extra: bool,
    named: bool,
    /// The kind of the nearest node, from this one outward, that does not only group statements.
    pub holder: &'t str,
    /// The syntactic nesting the node gives its children.
    inner: Nesting,
    /// Whether the node is the `if` of an `else if`.
    continues_chain: bool,
    /// The child last visited that is not an extra such as a comment.
    previous: Option<Node<'t>>,
    /// The named sibling before the node that is not an extra. Asking the tree for it takes time in
    /// proportion to all that comes before.
    before: Option<Node<'t>>,
    /// The named child last visited that is not an extra.
    previous_named: Option<Node<'t>>,
    /// Whether text that the parser could not read comes after `previous`.
    pub follows_error: bool,
    /// The logical operator last visited, until its right operand is.
    pending: Option<LogicalOperator<'t>>,
    /// The connective that last joined children of the node, with where it starts.
    joined: Option<SequencePart>,
    /// The cases last visited whose statements are those of the next case.
    labels: Labels,
    /// The function that the last child was an equation of, with where its name is written and
    /// whether it is a further equation.
    equation: Option<(Range<usize>, usize, bool)>,
}

/// A logical operator token whose left operand is `left`.
struct LogicalOperator<'t> {
    token: Node<'t>,
    text: &'static str,
    left: Node<'t>,
    /// Whether the grammar marks the token as the operator of an expression.
    is_marked: bool,
    place: Nesting,
}

/// The complexity of `tree`, parsed from `source`.
pub fn complexity(source: &str, tree: Tree, profile: &Profile, detail: Detail) -> Complexity {
    let scan = scan(
        source,
        tree.root_node(),
        profile,
        &|_| 0,
        &[],
        ScanMode::Single(detail),
    );
    drop(tree);
    Merged::single(scan, source, detail)
}

/// Scans the code of `root` in `source`. `arm_depth` gives how many conditional arms
/// that nest like control structures enclose a byte offset. A node nests as deep as the syntax
/// around it plus the arms around its start, so a block opened in an arm does not carry that
/// arm's level to code written after the `#endif`.
pub fn scan(
    source: &str,
    root: Node,
    profile: &Profile,
    arm_depth: &dyn Fn(usize) -> u32,
    tokens: &[Range<usize>],
    mode: ScanMode,
) -> Scan {
    let mut scanner = Scanner::new(source, profile, arm_depth, mode);
    let mut levels = levels::TokenLevels::new(tokens);
    let mut path: Vec<Step> = Vec::new();
    let mut categories = KindCache::new();
    walk_cursor(root, |cursor, depth| {
        path.truncate(depth);
        if is_directive_condition(cursor, &path) {
            return false;
        }
        let node = cursor.node();
        let (kind, category) = categories.get(node.kind_id(), || {
            let kind = node.kind();
            (kind, profile.classify(kind))
        });
        let holder =
            (path.last().filter(|_| ncss::is_transparent(kind))).map_or(kind, |p| p.holder);
        let mut current = Step {
            node,
            kind,
            category,
            extra: node.is_extra(),
            named: node.is_named(),
            holder,
            inner: Nesting::default(),
            continues_chain: false,
            previous: None,
            before: path.last().and_then(|parent| parent.previous_named),
            previous_named: None,
            follows_error: false,
            pending: None,
            joined: None,
            labels: Labels::default(),
            equation: None,
        };
        scanner.visit(&mut current, cursor, &mut path);
        if let Some(parent) = path.last_mut() {
            parent.observe_child(&current);
        }
        path.push(current);
        if !tokens.is_empty() {
            levels.observe(node, &path);
        }
        true
    });
    scanner.found.levels = levels.found;
    scanner.found
}

/// What is before the child that leads to the node being visited, of the node at `index` of its
/// ancestors `path`, like [`Step::before`].
pub fn before_child<'t>(path: &[Step<'t>], index: usize) -> Option<Node<'t>> {
    match path.get(index + 1) {
        Some(child) => child.before,
        None => path[index].previous_named,
    }
}

impl<'t> Step<'t> {
    fn observe_child(&mut self, child: &Step<'t>) {
        if child.named && !child.extra {
            self.previous_named = Some(child.node);
        }
        if child.node.is_error() {
            self.follows_error = true;
        } else if !child.extra {
            self.previous = Some(child.node);
            self.follows_error = false;
        }
    }
}

/// A directive's condition is scored with its conditional group, or not at all where the groups of
/// a file cannot be analyzed.
fn is_directive_condition(cursor: &TreeCursor, path: &[Step]) -> bool {
    path.last()
        .is_some_and(|parent| parent.kind.starts_with("preproc_"))
        && cursor.field_name() == Some("condition")
}

struct Scanner<'a> {
    source: &'a str,
    profile: &'a Profile,
    arm_depth: &'a dyn Fn(usize) -> u32,
    recorded_top_level: bool,
    detailed: bool,
    found: Scan,
    /// How many functions of a kind end at an offset.
    orders: Option<HashMap<(usize, u16), u32>>,
}

impl<'a> Scanner<'a> {
    fn new(
        source: &'a str,
        profile: &'a Profile,
        arm_depth: &'a dyn Fn(usize) -> u32,
        mode: ScanMode,
    ) -> Self {
        let (detail, running) = match mode {
            ScanMode::Single(detail) => (detail, Some(Totals::new(detail, 0))),
            ScanMode::Configuration(detail) => (detail, None),
            ScanMode::Statements => (Detail::Summary, Some(Totals::new(Detail::Summary, 0))),
        };
        let mut scanner = Self {
            source,
            profile,
            arm_depth,
            recorded_top_level: false,
            detailed: detail == Detail::Detailed,
            orders: running.is_none().then(HashMap::new),
            found: Scan {
                running,
                statements: matches!(mode, ScanMode::Statements).then(Vec::new),
                ..Scan::default()
            },
        };
        if matches!(profile.top_level, TopLevel::Runs) {
            scanner.record_top_level();
        }
        scanner
    }

    /// Scores the node of `current` and sets the nesting it gives its children.
    fn visit<'t>(
        &mut self,
        current: &mut Step<'t>,
        cursor: &TreeCursor<'t>,
        path: &mut [Step<'t>],
    ) {
        let outer = path
            .last()
            .map_or_else(Nesting::default, |parent| parent.inner);
        let arms = (self.arm_depth)(current.node.start_byte());
        let mut place = outer.deeper(arms);
        current.inner = place;
        current.inner.is_member = false;
        let mut score = Score::default();
        if let Some(parent) = path.last_mut()
            && !current.extra
        {
            if let Some(operator) = parent.pending.take() {
                self.score_operator(operator, current.node, parent);
            }
            parent.pending = self.logical_operator(current, cursor, parent, place);
        }
        if current.named {
            (score, place) = self.visit_named(current, cursor, path, outer.is_member);
        } else if current.kind == "else" {
            score = score_else(path);
        }
        if is_guard(current, cursor, path) {
            score.cyclomatic += 1;
            score.flat += 1;
        }
        current.inner.cognitive -= arms;
        current.inner.control -= arms;
        self.record(current.node, place, score, current.category.function);
    }

    /// Returns the score and where it counts, which is inside a function for the function itself.
    fn visit_named(
        &mut self,
        current: &mut Step,
        cursor: &TreeCursor,
        path: &mut [Step],
        is_member: bool,
    ) -> (Score, Nesting) {
        let node = current.node;
        let kind = current.kind;
        let profile = self.profile;
        let mut score = Score {
            ncss: ncss::count(current, cursor, path, self.source, profile),
            ..Score::default()
        };
        if let Some(statements) = &mut self.found.statements
            && clones::is_unit(node, score.ncss > 0, self.source)
        {
            statements.push(clones::Statement::read(node, path, statements.last()));
        }
        let parent_kind = path.last().map(|parent| parent.kind);
        if is_at_top(path) && !current.extra && profile.top_level.runs(node, path[0].node) {
            self.record_top_level();
        }
        if current.category.function && functions::is_definition(node, kind, parent_kind, profile) {
            self.visit_function(current, path, is_member, &mut score);
        } else if let Some(parent) = path.last_mut()
            && !current.extra
        {
            parent.equation = None;
        }
        let place = current.inner;
        if current.inner.function.is_some()
            && (kind == "class_body"
                || kind == "declaration_list" && parent_kind == Some("anonymous_class"))
        {
            current.inner.cognitive += 1;
            current.inner.in_class = true;
            current.inner.is_member = true;
        } else if kind == "property_declaration" {
            // Kotlin's accessors hang off their property, and are members of the class like it.
            current.inner.is_member = is_member;
        }
        if is_initializer(kind, parent_kind, profile) {
            score.cyclomatic += 1;
        }
        self.visit_control(current, cursor, path, &mut score);
        self.visit_case(current, path, &mut score);
        if is_jump(node, kind) {
            score.flat += 1;
        }
        (score, place)
    }

    /// Scores conditionals, loops, handlers, and switches, and nests what they hold.
    fn visit_control(
        &self,
        current: &mut Step,
        cursor: &TreeCursor,
        path: &[Step],
        score: &mut Score,
    ) {
        let (kind, profile) = (current.kind, self.profile);
        if current.category.chained {
            score.cyclomatic += 1;
            score.flat += 1;
        } else if is_fallback(current.node, kind) {
            score.cyclomatic += 1;
        } else if current.category.branch
            || path
                .last()
                .is_some_and(|parent| ncss::is_dart_handler(cursor, parent))
        {
            score.cyclomatic += 1;
            current.continues_chain = continues_chain(kind, path);
            // `else if` is scored by its `else` and continues the chain at the same level.
            if !current.continues_chain {
                enter_control(&mut current.inner, score);
            }
        } else if adds_else_scored_path(current.node, kind, profile) {
            score.cyclomatic += 1;
        } else if current.category.switch {
            enter_control(&mut current.inner, score);
        }
    }

    fn visit_case(&self, current: &mut Step, path: &mut [Step], score: &mut Score) {
        let node = current.node;
        let Some(parent) = path.last_mut().filter(|_| !current.extra) else {
            return;
        };
        if !current.category.case {
            // A label is a child of its case, whose own labels it does not end.
            if !parent.category.case {
                parent.labels = Labels::default();
            }
            return;
        }
        if parent.labels.add(node, self.source, self.profile) {
            score.cyclomatic += 1;
            // Haskell's guards read like an `if` and its `else if`s.
            score.flat += u32::from(current.kind == "guards");
        }
        // The labels of a C switch without braces nest.
        current.labels = parent.labels;
    }

    fn visit_function(
        &mut self,
        current: &mut Step,
        path: &mut [Step],
        is_member: bool,
        score: &mut Score,
    ) {
        let node = current.node;
        let parent = current.inner.function;
        if parent.is_some() && !is_member {
            current.inner.cognitive += 1;
        }
        current.inner.in_class = false;
        // Haskell writes one function as several equations, which choose among themselves like the
        // cases of a switch.
        let name = (self.detailed || self.orders.is_some() || current.kind == "function")
            .then(|| functions::declared_name(node))
            .flatten();
        let order = self.next_order(node);
        let equation = name.filter(|_| current.kind == "function");
        if let (Some(name), Some(holder)) = (equation, path.last_mut())
            && let Some((previous, index, is_further)) = &mut holder.equation
            && self.source[previous.clone()] == self.source[name.byte_range()]
        {
            score.cyclomatic += 1;
            score.flat += u32::from(!std::mem::replace(is_further, true));
            if let Some(function) = self.found.functions.get_mut(*index) {
                function.range.end = node.end_byte();
                function.order = order;
            }
            current.inner.function = Some(*index);
            return;
        }
        let is_statement = score.ncss > 0;
        score.ncss = score.ncss.saturating_sub(1);
        let summarized = self
            .found
            .running
            .as_mut()
            .and_then(|running| running.begin_function(is_statement));
        let index = summarized.unwrap_or(self.found.functions.len());
        if let (Some(name), Some(holder)) = (equation, path.last_mut()) {
            holder.equation = Some((name.byte_range(), index, false));
        }
        current.inner.function = Some(index);
        if summarized.is_some() {
            return;
        }
        self.found.functions.push(Function {
            kind: node.kind_id(),
            order,
            name_start: name.unwrap_or(node).start_byte(),
            details: self.detailed.then(|| {
                Box::new(functions::FunctionDetails::read(
                    node,
                    name,
                    path,
                    self.source,
                ))
            }),
            range: node.byte_range(),
            is_statement,
            place: levels::function_place(current, self.arm_depth),
            parent,
        });
    }

    fn next_order(&mut self, node: Node) -> u32 {
        let Some(orders) = &mut self.orders else {
            return 0;
        };
        let next = orders.entry((node.end_byte(), node.kind_id())).or_default();
        *next += 1;
        *next - 1
    }

    fn record(&mut self, node: Node, place: Nesting, score: Score, function_kind: bool) {
        if score == Score::default() {
            return;
        }
        // The merge also checks for declarations of the same kind as a function.
        if let Some(running) = &mut self.found.running
            && !function_kind
            && !(self.detailed && (score.flat > 0 || score.nested > 0) && place.function.is_some())
        {
            running.add(&place, &score);
            return;
        }
        // C#'s `=>` can be shared by conditional bodies, each of which is a statement.
        let written = (node.kind() == "arrow_expression_clause")
            .then(|| first_code_child(node))
            .flatten()
            .unwrap_or(node);
        let (start, kind) = (written.start_byte(), node.kind_id());
        self.found.increments.push(Increment {
            origin: Origin::Node {
                start,
                kind,
                ordinal: 0,
            },
            place,
            score,
        });
    }

    fn record_top_level(&mut self) {
        if self.recorded_top_level {
            return;
        }
        self.recorded_top_level = true;
        self.found.increments.push(Increment {
            origin: Origin::TopLevel,
            place: Nesting::default(),
            score: Score {
                cyclomatic: 1,
                ..Score::default()
            },
        });
    }

    /// Returns the token under `cursor` if it is the operator of a binary logical expression as far
    /// as the code up to it tells, excluding the same token used otherwise, such as C++'s rvalue
    /// reference `T&&`, Haskell's operator section `(&&)`, and the `||` that joins patterns in
    /// Dart, which reads as one test like `1 | 2` in other languages.
    fn logical_operator<'t>(
        &self,
        current: &Step<'t>,
        cursor: &TreeCursor<'t>,
        parent: &Step<'t>,
        place: Nesting,
    ) -> Option<LogicalOperator<'t>> {
        let token = current.node;
        let text = self.operator_of(token, current.kind, current.named)?;
        let left = parent.previous?;
        // An operand can be an anonymous keyword such as Zig's `unreachable`, so the parent's
        // `operator` field decides where the grammar provides one.
        let is_marked = cursor.field_name() == Some("operator")
            && parent.node.child_by_field_name("left").is_some()
            && parent.node.child_by_field_name("right").is_some();
        // The tokens of a Rust macro call are not parsed, so nothing else in them scores either.
        let joins_no_conditions = parent.kind == "token_tree"
            || parent.kind.ends_with("pattern")
            || parent.category.case
            || parent.category.branch
            || parent.category.switch;
        (is_marked || !joins_no_conditions && is_operand(left)).then_some(LogicalOperator {
            token,
            text,
            left,
            is_marked,
            place,
        })
    }

    /// Scores `operator`, a child of `parent`, now that its right operand is known.
    fn score_operator(&mut self, operator: LogicalOperator, right: Node, parent: &mut Step) {
        let LogicalOperator { token, place, .. } = operator;
        if !operator.is_marked && !is_operand(right) {
            return;
        }
        let path = Score {
            cyclomatic: 1,
            ..Score::default()
        };
        self.record(token, place, path, false);
        // An operator that supplies a missing value is shorthand that spares the reader an `if`.
        let Some(connective) = connective(operator.text) else {
            return;
        };
        let (left_start, before) = self.operand_edge(operator.left, true);
        let (right_start, after) = self.operand_edge(right, false);
        let own = (connective, token.start_byte());
        let neighbors = [before.or(parent.joined), after];
        // Operators share the operand between them, which joins those in different arms.
        let parts = [own, (connective, left_start), (connective, right_start)]
            .into_iter()
            .chain(neighbors.into_iter().flatten())
            .filter(|part| part.0 == connective)
            .collect();
        self.found.operators.push(Operator { parts, place });
        parent.joined = Some(own);
    }

    fn operator_of(&self, node: Node, kind: &str, named: bool) -> Option<&'static str> {
        if named {
            return self.profile.named_operators.iter().find_map(|&(name, op)| {
                (kind == name && &self.source[node.byte_range()] == op).then_some(op)
            });
        }
        self.profile
            .logical_operators
            .iter()
            .copied()
            .find(|&operator| operator == kind)
    }

    /// Where the innermost operand next to a logical operator starts, and the connective beyond
    /// it, as in `a && (b || c)`, whose first operator is next to `b` and `||`. `operand` is what
    /// the grammar gives the operator, which it follows if `is_left`.
    fn operand_edge(&self, operand: Node, is_left: bool) -> (usize, Option<SequencePart>) {
        let mut edge = operand;
        let mut neighbor = None;
        loop {
            let mut inner = edge;
            while matches!(
                inner.kind(),
                "parenthesized_expression" | "parenthesized_statements" | "parens"
            ) && let Some(child) = first_code_child(inner)
            {
                inner = child;
            }
            let mut cursor = inner.walk();
            let mut children: Vec<_> = (inner.children(&mut cursor))
                .filter(|child| !child.is_extra())
                .collect();
            if is_left {
                children.reverse();
            }
            let part = |child: &Node| {
                let connective =
                    connective(self.operator_of(*child, child.kind(), child.is_named())?)?;
                Some((connective, child.start_byte()))
            };
            let found = (children.iter().enumerate().skip(1))
                .find_map(|(position, child)| Some((position, part(child)?)));
            let Some((position, part)) = found else {
                return (edge.start_byte(), neighbor);
            };
            neighbor = Some(part);
            edge = children[0];
            // Haskell's grammar lists `a == b && c` in one node.
            if position > 1 {
                return (edge.start_byte(), neighbor);
            }
        }
    }
}

/// Whether a child of the last node in `path` is at the top of the file. So is what the body of
/// PHP's `namespace A { }` holds.
fn is_at_top(path: &[Step]) -> bool {
    match path {
        [_] => true,
        [_, holder, body] => {
            holder.kind == "namespace_definition" && body.kind == "compound_statement"
        }
        _ => false,
    }
}

/// Whether the node can be an operand of a logical operator.
fn is_operand(node: Node) -> bool {
    node.is_named() && !node.kind().ends_with("pattern")
}

/// The spelling that `operator` shares with the other operators of its meaning, or `None` when it
/// does not combine conditions.
fn connective(operator: &str) -> Option<&'static str> {
    match operator {
        "&&" | "and" => Some("&&"),
        "||" | "or" => Some("||"),
        _ => None,
    }
}

fn enter_control(inner: &mut Nesting, score: &mut Score) {
    score.nested += 1;
    inner.cognitive += 1;
    inner.control += 1;
}

/// PHP's and GNU C's `a ?: b`, which reads like `??`.
fn is_fallback(node: Node, kind: &str) -> bool {
    kind == "conditional_expression"
        && node.child_by_field_name("alternative").is_some()
        && node.child_by_field_name("body").is_none()
        && node.child_by_field_name("consequence").is_none()
}

/// Blocks that run on their own when a class, an object, or a container is initialized.
fn is_initializer(kind: &str, parent: Option<&str>, profile: &Profile) -> bool {
    profile.initializers.contains(&kind)
        && (kind != "block" || matches!(parent, Some("class_body" | "enum_body_declarations")))
}

/// Constructs whose `else` token already scores their cognitive point: Rust's `else if`
/// (`else_clause` with a `condition`) and `alternative_branches` such as Rust's `let ... else`.
fn adds_else_scored_path(node: Node, kind: &str, profile: &Profile) -> bool {
    (kind == "else_clause" && node.child_by_field_name("condition").is_some())
        || (profile.alternative_branches.contains(&kind)
            && node.child_by_field_name("alternative").is_some())
}

/// Whether the node is a further condition on a case, apart from the kinds in `chained_branches`:
/// the guard of a Python or Kotlin case, of a Rust arm, and the `when` of a Dart case.
fn is_guard(current: &Step, cursor: &TreeCursor, path: &[Step]) -> bool {
    let Some(parent) = path.last() else {
        return false;
    };
    if !current.named {
        return current.kind == "when" && parent.previous.is_some();
    }
    match parent.kind {
        "guards" => false,
        "match_pattern" => cursor.field_name() == Some("condition"),
        _ => {
            parent.category.case
                && !current.category.chained
                && cursor.field_name() == Some("guard")
        }
    }
}

/// Whether the control flow leaves for a place that the reader has to look up. A labeled `break`
/// with a value in Zig is how a block returns that value.
fn is_jump(node: Node, kind: &str) -> bool {
    match kind {
        "goto_statement" => true,
        "break_statement" | "continue_statement" => first_code_child(node).is_some(),
        "break_expression" | "continue_expression" => {
            // The value can be a keyword, such as `true`, which is no named node.
            let mut cursor = node.walk();
            let last = (node.children(&mut cursor))
                .filter(|child| !child.is_extra())
                .last();
            let mut cursor = node.walk();
            let mut children = node.named_children(&mut cursor);
            children.any(|child| match child.kind() {
                "label" | "loop_label" => true,
                "break_label" => kind == "continue_expression" || last == Some(child),
                _ => false,
            }) || node.child_by_field_name("label").is_some()
        }
        _ => false,
    }
}

/// Whether a branch of `kind` under `path` is the `if` of an `else if`: it follows an `else` token
/// and has the kind of the conditional owning that `else`, so a loop used as an unbraced `else`
/// body is not one. Neither is an `if` in Ruby's `else`, which has an `end` of its own.
fn continues_chain(kind: &str, path: &[Step]) -> bool {
    let (holder, follows_else) = match path {
        // C++'s `else [[likely]] if`.
        [outer @ .., last] if last.kind == "attributed_statement" => (
            outer,
            outer.last().is_some_and(|step| step.kind == "else_clause"),
        ),
        _ => (
            path,
            path.last()
                .is_some_and(|step| step.previous.is_some_and(|node| node.kind() == "else")),
        ),
    };
    follows_else
        && is_else_branch(holder)
        && holder.last().is_some_and(|step| step.kind != "else")
        && else_owner(holder).is_some_and(|owner| owner.kind == kind)
}

fn score_else(path: &[Step]) -> Score {
    let is_branch = is_else_branch(path);
    // Ruby's `else` of a `case` is its default case.
    let is_clause = is_branch || path.last().is_some_and(|parent| parent.kind == "else");
    Score {
        flat: u32::from(is_branch),
        ncss: u32::from(is_clause),
        ..Score::default()
    }
}

/// Excludes `else` tokens that do not open a branch of their own: the fallback arm of a switch,
/// the second operand of a conditional expression such as Python's `a if c else b`, and `#else`.
fn is_else_branch(path: &[Step]) -> bool {
    else_owner(path).is_none_or(|owner| {
        !owner.category.case
            && !owner.category.switch
            && owner.kind != "conditional_expression"
            && !owner.kind.starts_with("preproc_")
    })
}

/// The construct that an `else` token under `path` belongs to, looking through the node that wraps
/// the keyword and its body: `else_clause` in C-like grammars and `else` in Ruby.
fn else_owner<'a, 't>(path: &'a [Step<'t>]) -> Option<&'a Step<'t>> {
    path.iter()
        .rev()
        .take(2)
        .enumerate()
        .find(|(i, step)| *i > 0 || !matches!(step.kind, "else_clause" | "else"))
        .map(|(_, step)| step)
}

#[cfg(test)]
mod tests;
