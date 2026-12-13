use std::{borrow::Cow, collections::HashSet, ops::Range};

use tree_sitter::Node;

use crate::tree::walk;

struct Layout<'a> {
    language: &'a str,
    source: &'a str,
    indent: usize,
    directive_lines: DirectiveLines,
    ambiguous_css_values: Vec<Range<usize>>,
    /// Text that the selected build hides, which edits must not touch.
    hidden: &'a [Range<usize>],
    edits: Vec<(Range<usize>, String)>,
}

#[derive(Default)]
struct DirectiveLines {
    rows: HashSet<usize>,
    typescript: Vec<Range<usize>>,
}

impl DirectiveLines {
    fn protects(&self, left: Node, right: Node, gap: &str) -> bool {
        if !gap.contains('\n') && self.rows.contains(&left.end_position().row) {
            return true;
        }
        let index = self
            .typescript
            .partition_point(|line| line.end <= left.end_byte());
        self.typescript
            .get(index)
            .is_some_and(|line| line.start <= left.end_byte() && right.start_byte() < line.end)
    }
}

#[derive(Clone, Copy, Default)]
struct Indentation {
    level: usize,
    switch_labels: usize,
}

impl Indentation {
    fn inside(mut self, kind: &str) -> Self {
        self.level = if kind == "switch_section" {
            self.switch_labels
        } else {
            self.level
        } + 1;
        if kind == "switch_body" {
            self.switch_labels = self.level;
        }
        self
    }
}

struct BlockIndentation {
    depth: usize,
    body_start: usize,
    outer: Indentation,
    inner: Indentation,
}

impl BlockIndentation {
    fn new(language: &str, node: Node, depth: usize, outer: Indentation) -> Self {
        let body_start = if is_block(node.kind()) || inline_arm_list(language, node.kind()) {
            node.children(&mut node.walk())
                .find(|child| child.kind() == "{")
                .map_or(node.start_byte(), |brace| brace.end_byte())
        } else {
            node.start_byte()
        };
        Self {
            depth,
            body_start,
            outer,
            inner: outer.inside(node.kind()),
        }
    }

    fn at(&self, byte: usize) -> Indentation {
        if byte < self.body_start {
            self.outer
        } else {
            self.inner
        }
    }
}

pub fn format_layout<'a>(
    language: &'a str,
    source: &'a str,
    root: Node,
    hidden: &'a [Range<usize>],
) -> Option<String> {
    let indent = match language {
        "javascript" | "typescript" | "tsx" | "dart" | "css" => 2,
        "java" | "csharp" | "rust" | "php" | "zig" => 4,
        "python" | "kotlin" => 0,
        _ => return None,
    };
    let mut layout = Layout {
        language,
        source,
        indent,
        directive_lines: directive_lines(language, root, source),
        ambiguous_css_values: if language == "css" {
            crate::format::ambiguous_css_values(root, source)
        } else {
            Vec::new()
        },
        hidden,
        edits: Vec::new(),
    };
    layout.collect_blocks(root);
    // No gap precedes the first token, but hidden text can.
    if let Some(first) = root.child(0)
        && let Some(end) = layout.hidden_end(&(0..first.start_byte()))
    {
        layout.indent_after_hidden(end, first, 0);
    }
    layout.apply()
}

fn directive_lines(language: &str, root: Node, source: &str) -> DirectiveLines {
    let mut lines = DirectiveLines::default();
    let mut ts_directives = Vec::new();
    walk(root, |node, _| {
        if !node.kind().contains("comment") {
            return true;
        }
        let comment = &source[node.byte_range()];
        if matches!(language, "javascript" | "typescript" | "tsx") && ts_directive(comment) {
            ts_directives.push(node.byte_range());
        }
        let following_rows = if comment.lines().any(suppression_directive) {
            Some(1)
        } else if language == "css" {
            stylelint_following_rows(comment)
        } else if language == "php" {
            php_directive_following_rows(comment)
        } else {
            None
        };
        if let Some(count) = following_rows {
            lines.rows.insert(node.start_position().row);
            let end = node.end_position().row;
            lines.rows.extend(end..=end + count);
        }
        false
    });
    if !ts_directives.is_empty() {
        lines.typescript = ts_target_lines(source, &ts_directives);
    }
    lines
}

fn stylelint_following_rows(comment: &str) -> Option<usize> {
    let command = comment
        .strip_prefix("/*")?
        .strip_suffix("*/")?
        .split_whitespace()
        .next()?;
    match command {
        "stylelint-disable-line" | "stylelint-disable" | "stylelint-enable" => Some(0),
        "stylelint-disable-next-line" => Some(1),
        _ => None,
    }
}

fn php_directive_following_rows(comment: &str) -> Option<usize> {
    // PHPStan searches the whole comment for this tag, including text following a rationale.
    if comment.contains("@phpstan-ignore") {
        return Some(1);
    }
    comment
        .lines()
        .filter_map(|line| {
            let text = line.trim_start_matches([' ', '\t', '/', '*', '#']);
            let text = text.strip_prefix('@').unwrap_or(text);
            let (tool, directive) = text.split_once(':')?;
            if !tool.eq_ignore_ascii_case("phpcs") {
                return None;
            }
            let name = directive
                .split(|c: char| !c.is_ascii_alphabetic())
                .next()?
                .to_ascii_lowercase();
            match name.as_str() {
                "ignorefile" => None,
                name if name.starts_with("ignore") => Some(1),
                name if ["disable", "enable", "set"]
                    .iter()
                    .any(|command| name.starts_with(command)) =>
                {
                    Some(0)
                }
                _ => None,
            }
        })
        .max()
}

fn ts_target_lines(source: &str, directives: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut directives = directives.iter().peekable();
    let mut start = 0;
    let mut pending = false;
    for line in source.split_inclusive(['\n', '\r', '\u{2028}', '\u{2029}']) {
        let end = start + line.len();
        let text = line.trim_matches(js_whitespace);
        let target = pending && !text.is_empty() && !text.starts_with("//");
        if target
            || directives
                .peek()
                .is_some_and(|directive| directive.start < end)
        {
            lines.push(start..end);
        }
        pending &= !target;
        while directives
            .next_if(|directive| directive.end <= end)
            .is_some()
        {
            pending = true;
        }
        start = end;
    }
    lines
}

fn ts_directive(comment: &str) -> bool {
    let line = if let Some(text) = comment.strip_prefix("//") {
        text.strip_prefix('/').unwrap_or(text)
    } else {
        comment
            .rsplit(['\n', '\r', '\u{2028}', '\u{2029}'])
            .next()
            .unwrap_or("")
            .trim_start_matches(js_whitespace)
            .trim_start_matches(['/', '*'])
    };
    let text = line.trim_start_matches(js_whitespace);
    text.starts_with("@ts-ignore") || text.starts_with("@ts-expect-error")
}

fn js_whitespace(c: char) -> bool {
    c == '\u{feff}' || c != '\u{85}' && c.is_whitespace()
}

fn suppression_directive(line: &str) -> bool {
    let content =
        line.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '/' | '*' | '#'));
    let directive = content
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '@' | '_' | '-')))
        .next()
        .unwrap_or("");
    matches!(
        directive,
        "eslint-disable-line"
            | "eslint-disable-next-line"
            | "oxlint-disable-line"
            | "oxlint-disable-next-line"
            | "@psalm-suppress"
            | "biome-ignore"
            | "deno-lint-ignore"
            | "noinspection"
            | "NOLINT"
            | "NOLINTNEXTLINE"
            | "noqa"
    )
}

fn embeds_javascript(language: &str, kind: &str) -> bool {
    matches!(language, "javascript" | "typescript" | "tsx")
        && (kind.starts_with("jsx_") || kind == "template_string")
}

fn opaque(language: &str, source: &str, parent: Node) -> bool {
    let kind = parent.kind();
    parent.is_extra()
        || kind.contains("string")
        || kind.contains("regex")
        || kind.contains("heredoc")
        || kind.contains("nowdoc")
        || matches!(
            kind,
            "macro_definition"
                | "macro_invocation"
                | "token_tree"
                | "attribute_item"
                | "inner_attribute_item"
                | "text_interpolation"
                | "raw_text"
        )
        || language == "css"
            && !matches!(
                kind,
                "stylesheet"
                    | "rule_set"
                    | "block"
                    | "selectors"
                    | "declaration"
                    | "media_statement"
                    | "supports_statement"
                    | "keyframes_statement"
                    | "layer_statement"
                    | "container_statement"
                    | "scope_statement"
                    | "at_rule"
                    | "keyframe_block_list"
                    | "keyframe_block"
            )
        || language == "css" && crate::format::custom_property(parent, source)
}

fn is_block(kind: &str) -> bool {
    matches!(
        kind,
        "statement_block"
            | "match_block"
            | "class_body"
            | "enum_body"
            | "accessor_list"
            | "block"
            | "constructor_body"
            | "declaration_list"
            | "keyframe_block_list"
            | "switch_body"
            | "switch_block"
            | "compound_statement"
    )
}

fn has_layout_body(language: &str, kind: &str) -> bool {
    is_block(kind) || inline_arm_list(language, kind) || is_switch_clause(language, kind)
}

fn inline_arm_list(language: &str, kind: &str) -> bool {
    kind == "switch_expression" && matches!(language, "zig" | "dart" | "csharp")
}

fn is_switch_clause(language: &str, kind: &str) -> bool {
    language != "zig"
        && matches!(
            kind,
            "switch_case"
                | "switch_default"
                | "switch_section"
                | "switch_block_statement_group"
                | "case_statement"
                | "default_statement"
                | "switch_statement_case"
                | "switch_statement_default"
        )
}

impl Layout<'_> {
    fn collect_blocks(&mut self, root: Node) {
        let mut blocks: Vec<BlockIndentation> = Vec::new();
        let mut embedded_end = 0;
        walk(root, |parent, depth| {
            if parent.child_count() == 0 {
                return false;
            }
            blocks.truncate(blocks.partition_point(|ancestor| ancestor.depth < depth));
            if embeds_javascript(self.language, parent.kind()) {
                embedded_end = embedded_end.max(parent.end_byte());
                return true;
            }
            if opaque(self.language, self.source, parent) {
                return false;
            }
            if parent.start_byte() < embedded_end {
                self.collect_gaps(parent, None, 0);
                return true;
            }
            let indentation = blocks
                .last()
                .map(|ancestor| ancestor.at(parent.start_byte()))
                .unwrap_or_default();
            if self.indent != 0 && has_layout_body(self.language, parent.kind()) {
                let frame = BlockIndentation::new(self.language, parent, depth, indentation);
                self.collect_gaps(parent, Some(frame.inner), frame.body_start);
                blocks.push(frame);
                return true;
            }
            let root_statements = (depth == 0
                || matches!(
                    parent.kind(),
                    "file_scoped_namespace_declaration" | "enum_body_declarations"
                ))
                && self.indent != 0;
            self.collect_gaps(parent, root_statements.then_some(indentation), 0);
            true
        });
    }

    fn collect_gaps(&mut self, parent: Node, indentation: Option<Indentation>, body_start: usize) {
        let mut cursor = parent.walk();
        let children = parent
            .children(&mut cursor)
            .filter(|child| !child.byte_range().is_empty());
        let mut previous = None;
        let clause = is_switch_clause(self.language, parent.kind());
        let mut statements = !clause && parent.kind() != "file_scoped_namespace_declaration";
        for right in children {
            let Some(left) = previous.replace(right) else {
                continue;
            };
            if matches!(left.kind(), "{" | ":" | ";") {
                statements = true;
            }
            let depth = if clause && right.kind() == "switch_label" {
                statements = false;
                indentation.map(|indent| indent.level.saturating_sub(1))
            } else if right.kind() == "switch_section" {
                indentation.map(|indent| indent.switch_labels)
            } else {
                indentation
                    .filter(|_| statements && left.end_byte() >= body_start)
                    .map(|indent| indent.level)
            };
            if self.language == "css" && crate::format::open_custom_property(left, self.source) {
                break;
            }
            let gap = self.gap_start(left)..right.start_byte();
            if let Some(end) = self.hidden_end(&gap) {
                if let Some(depth) = depth {
                    self.indent_after_hidden(end, right, depth);
                }
                continue;
            }
            let old = &self.source[gap.clone()];
            if let Some(replacement) = self.replacement(parent.kind(), left, right, old, depth)
                && old != replacement
            {
                self.edits.push((gap, replacement.into_owned()));
            }
        }
    }

    /// The end of the last hidden range in `gap`, if any.
    fn hidden_end(&self, gap: &Range<usize>) -> Option<usize> {
        let last = self
            .hidden
            .partition_point(|hidden| hidden.start < gap.end)
            .checked_sub(1)?;
        let end = self.hidden[last].end;
        (end > gap.start).then_some(end)
    }

    /// Hidden text ends with its line break, so only the indentation of `right` may change.
    fn indent_after_hidden(&mut self, end: usize, right: Node, depth: usize) {
        let tail = &self.source[end..right.start_byte()];
        let start = end + tail.rfind('\n').map_or(0, |i| i + 1);
        let old = &self.source[start..right.start_byte()];
        let indentation = line_indent(right, depth, self.indent);
        if old.bytes().all(|b| matches!(b, b' ' | b'\t')) && old != indentation {
            self.edits.push((start..right.start_byte(), indentation));
        }
    }

    fn gap_start(&self, left: Node) -> usize {
        let end = left.end_byte();
        if self.language == "csharp" && matches!(left.kind(), "preproc_if" | "preproc_endif") {
            let text = &self.source[left.byte_range()];
            let trailing = &text[text.trim_end_matches(['\r', '\n']).len()..];
            if let Some((_, rest)) = trailing.split_once('\n') {
                return end - rest.len();
            }
        }
        end
    }

    fn replacement(
        &self,
        kind: &str,
        left: Node,
        right: Node,
        old: &str,
        block_depth: Option<usize>,
    ) -> Option<Cow<'static, str>> {
        if self.language == "php"
            && [left.kind(), right.kind()].iter().any(|kind| {
                matches!(
                    *kind,
                    "php_tag" | "php_end_tag" | "text" | "text_interpolation"
                )
            })
        {
            return None;
        }
        if !old
            .bytes()
            .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        {
            return None;
        }
        if self.language == "csharp"
            && matches!(
                right.kind(),
                "preproc_if" | "preproc_inactive" | "preproc_endif"
            )
        {
            let (before, indentation) = old.rsplit_once('\n')?;
            let consumed = usize::from(self.source[..left.end_byte()].ends_with('\n'));
            let keep = 2 - consumed;
            return (before.bytes().filter(|&b| b == b'\n').take(keep).count() == keep)
                .then(|| format!("{}{indentation}", "\n".repeat(keep)).into());
        }
        // Some directive nodes consume their line ending and any subsequent blank lines.
        if self.source[..left.end_byte()].ends_with('\n') {
            let depth = block_depth?;
            return left.kind().starts_with("preproc_").then(|| {
                let newline = if old.contains('\n') { "\n" } else { "" };
                format!("{newline}{}", line_indent(right, depth, self.indent)).into()
            });
        }
        if let Some(depth) = block_depth {
            if self.directive_lines.protects(left, right, old) {
                return None;
            }
            return Some(block_gap(old, left, right, depth, self.indent).into());
        }
        inline_gap(kind, left, right, old).map(Cow::Borrowed)
    }

    fn apply(self) -> Option<String> {
        let Self {
            mut edits, source, ..
        } = self;
        if edits.is_empty() {
            return None;
        }
        edits.retain(|(gap, _)| {
            let index = self
                .ambiguous_css_values
                .partition_point(|value| value.end < gap.start);
            self.ambiguous_css_values
                .get(index)
                .is_none_or(|value| gap.end <= value.start)
        });
        edits.sort_unstable_by_key(|(gap, _)| gap.start);
        let mut formatted = String::with_capacity(source.len());
        let mut start = 0;
        for (gap, replacement) in edits {
            formatted.push_str(&source[start..gap.start]);
            formatted.push_str(&replacement);
            start = gap.end;
        }
        formatted.push_str(&source[start..]);
        Some(formatted)
    }
}

fn block_gap(old: &str, left: Node, right: Node, depth: usize, indent: usize) -> String {
    let same_line = !old.contains(['\r', '\n']);
    if same_line
        && (matches!(right.kind(), ";" | "," | "enum_body_declarations")
            || left.kind() == "{" && right.kind() == "}")
    {
        String::new()
    } else if right.is_extra() && same_line {
        " ".to_owned()
    } else {
        let spaces = line_indent(right, depth, indent);
        let newline = if old.bytes().filter(|&b| b == b'\n').take(2).count() == 2 {
            "\n\n"
        } else {
            "\n"
        };
        format!("{newline}{spaces}")
    }
}

fn line_indent(right: Node, depth: usize, indent: usize) -> String {
    let level = depth.saturating_sub(usize::from(matches!(right.kind(), "}" | "endswitch")));
    // Cap indentation so formatting a deeply nested one-line file has linear output size.
    " ".repeat(level.min(32) * indent)
}

fn inline_gap(kind: &str, left: Node, right: Node, old: &str) -> Option<&'static str> {
    if old.contains(['\r', '\n']) || left.is_extra() || right.is_extra() {
        return None;
    }
    if kind == "at_rule" && right.kind() != "block" {
        return None;
    }
    if right.kind() == "switch_block" && right.child(0).is_some_and(|open| open.kind() == ":") {
        return Some("");
    }
    token_spacing(kind, left.kind(), right.kind())
}

fn token_spacing(parent: &str, left: &str, right: &str) -> Option<&'static str> {
    Some(match (parent, left, right) {
        ("block", ":", "{")
        | ("switch_rule", "->", _)
        | ("switch_rule", _, "->")
        | ("switch_expression", _, "{") => " ",
        ("block", "label", ":")
        | ("keyword_argument" | "default_parameter", "=", _)
        | ("keyword_argument" | "default_parameter", _, "=")
        | (
            _,
            _,
            "," | ";" | "type_annotation" | "arguments" | "argument_list" | "formal_parameters"
            | "parameters",
        )
        | (
            "pair" | "pair_pattern" | "null_aware_pair" | "typed_parameter" | "parameter"
            | "declaration",
            _,
            ":",
        )
        | ("object" | "object_pattern" | "named_imports" | "export_clause", "{", "}") => "",
        ("object" | "object_pattern" | "named_imports" | "export_clause", "{", _)
        | ("object" | "object_pattern" | "named_imports" | "export_clause", _, "}")
        | ("lexical_declaration" | "variable_declaration", "const" | "let" | "var", _)
        | (
            "import_statement" | "export_statement",
            "import" | "export" | "from" | "type" | "typeof" | "default",
            _,
        )
        | ("import_statement" | "export_statement", _, "from" | "import_attribute")
        | (
            "namespace_import" | "namespace_export" | "import_specifier" | "export_specifier",
            _,
            _,
        )
        | ("for_in_clause" | "for_in_statement", "const" | "let" | "var" | "in" | "of", _)
        | ("for_in_clause" | "for_in_statement", _, "in" | "of")
        | ("ternary_expression", "?" | ":", _)
        | ("ternary_expression", _, "?" | ":") => " ",
        (_, ",", ")" | "]" | "}") => "",
        (_, ",", _) => " ",
        (list, "(" | "[", _) | (list, _, ")" | "]") if is_delimited_list(list) => "",
        (
            "pair" | "pair_pattern" | "null_aware_pair" | "type_annotation" | "typed_parameter"
            | "parameter" | "declaration",
            ":",
            _,
        )
        | (_, "=" | "=>" | "else" | "if" | "for" | "while" | "switch" | "catch" | "with", _)
        | (_, _, "=" | "=>" | "else_clause" | "block_expression" | "function_body") => " ",
        (_, _, block) if left != ":" && is_block(block) => " ",
        (expression, _, _) if is_infix_expression(expression) => " ",
        _ => return None,
    })
}

fn is_infix_expression(kind: &str) -> bool {
    matches!(
        kind,
        "binary_expression"
            | "if_null_expression"
            | "binary_operator"
            | "boolean_operator"
            | "comparison_operator"
            | "augmented_assignment"
            | "augmented_assignment_expression"
            | "assignment_expression"
            | "additive_expression"
            | "multiplicative_expression"
            | "relational_expression"
    )
}

fn is_delimited_list(kind: &str) -> bool {
    matches!(
        kind,
        "arguments"
            | "argument_list"
            | "formal_parameters"
            | "parameters"
            | "array"
            | "list"
            | "tuple"
            | "parenthesized_expression"
    )
}
