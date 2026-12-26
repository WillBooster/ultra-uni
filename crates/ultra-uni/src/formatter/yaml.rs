//! YAML layout follows collection depth. Flow collections can be broken at
//! separators, while block layout must preserve the parser's entry boundaries.

use super::{LINE_WIDTH, Rejection};
use crate::syntax::{Node, SyntaxTree, yaml};
use unicode_width::UnicodeWidthStr;

const STEP: usize = 2;
const MAX_INDENT: usize = 2 * LINE_WIDTH;

pub(super) fn format(source: &str) -> Result<String, Rejection> {
    let tree = yaml::parse(source);
    if !tree.is_formattable() {
        return Err(Rejection::SyntaxError);
    }
    let Some(output) = render(&tree) else {
        if !crate::worker::has_room(0) {
            return Err(Rejection::TooLarge);
        }
        return Ok(source.to_owned());
    };
    drop(tree);
    let output = if output.contains("\r\n") {
        output.replace("\r\n", "\n")
    } else {
        output
    };
    if source == output || yaml::equivalent(source, &output) {
        Ok(output)
    } else {
        Ok(source.to_owned())
    }
}

fn render(tree: &SyntaxTree) -> Option<String> {
    if !crate::worker::has_room(tree.len().saturating_mul(std::mem::size_of::<usize>())) {
        return None;
    }
    let mut writer = Writer::new(tree);
    let widths = flow_widths(tree);
    for node in tree.nodes() {
        while writer.blocks.last().is_some_and(|b| b.end <= node.index()) {
            writer.blocks.pop();
        }
        if matches!(node.kind(), "block_mapping" | "block_sequence") {
            writer.blocks.push(Block::new(node, tree.source));
        } else if node.first_child().is_none() && !node.text().is_empty() && node.kind() != "stream"
        {
            writer.token(node, widths[node.index()])?;
        }
    }
    if !writer.out.is_empty() && !writer.out.ends_with('\n') && writer.last != "block_scalar" {
        writer.out.push('\n');
    }
    Some(writer.out)
}

struct Block {
    end: usize,
    column: usize,
}

impl Block {
    fn new(node: Node, source: &str) -> Self {
        let first = node
            .children()
            .find(|child| !matches!(child.kind(), "comment" | "anchor" | "tag"));
        let start = first.map_or(node.start(), Node::start);
        Self {
            end: node.subtree_end(),
            column: column(source, start),
        }
    }
}

struct Writer<'t> {
    tree: &'t SyntaxTree<'t>,
    next_entry: usize,
    source: &'t str,
    out: String,
    through: usize,
    column: usize,
    last: &'t str,
    previous_code: &'t str,
    blocks: Vec<Block>,
    flow: Vec<bool>,
    broken: usize,
}

impl<'t> Writer<'t> {
    fn new(tree: &'t SyntaxTree<'t>) -> Self {
        let source = tree.source;
        let prefix = if source.starts_with('\u{feff}') {
            "\u{feff}"
        } else {
            ""
        };
        Self {
            tree,
            next_entry: 0,
            source,
            out: prefix.to_owned(),
            through: prefix.len(),
            column: 0,
            last: "",
            previous_code: "",
            blocks: Vec::new(),
            flow: Vec::new(),
            broken: 0,
        }
    }

    fn token(&mut self, node: Node<'t>, width: usize) -> Option<()> {
        if crate::worker::enabled() && !self.can_append(node.text()) {
            return None;
        }
        let kind = node.kind();
        let closing = matches!(kind, "]" | "}");
        let closing_break = closing && self.flow.pop()?;
        if closing_break {
            self.broken -= 1;
        }
        let indent = (self.blocks.len().saturating_sub(1) + self.broken) * STEP;
        if indent > MAX_INDENT {
            return None;
        }
        self.separate(node, indent, closing_break)?;
        if matches!(kind, "[" | "{") {
            let split = self.column + width > LINE_WIDTH;
            self.flow.push(split);
            self.broken += usize::from(split);
        }
        self.text(node);
        self.through = node.end();
        self.last = kind;
        if !node.is_extra() {
            self.previous_code = kind;
        }
        Some(())
    }

    fn can_append(&self, text: &str) -> bool {
        let extra_indent = text
            .matches('\n')
            .count()
            .saturating_mul(self.blocks.len() * STEP);
        let required = self
            .out
            .len()
            .saturating_add(text.len())
            .saturating_add(extra_indent)
            .saturating_add(MAX_INDENT + 3);
        let capacity = self.out.capacity();
        // The current allocation can remain live while a longer string grows.
        required <= capacity || crate::worker::has_room(required.max(capacity.saturating_mul(2)))
    }

    fn separate(&mut self, node: Node, indent: usize, closing_break: bool) -> Option<()> {
        let kind = node.kind();
        let gap = self.source.get(self.through..node.start())?;
        if gap.contains(['\u{feff}', '\u{85}', '\u{2028}', '\u{2029}']) {
            return None;
        }
        let breaks =
            gap.matches('\n').count() + gap.matches('\r').count() - gap.matches("\r\n").count();
        let inline = kind == "comment" && breaks == 0 && !self.out.ends_with('\n');
        let new_line = self.break_before(kind, breaks, inline, closing_break);
        if !self.last.is_empty() {
            if new_line {
                let target = self.line_indent(node, indent);
                self.line_break(breaks, target);
            } else if needs_space(self.last, kind) {
                self.out.push(' ');
                self.column += 1;
            }
        }
        Some(())
    }

    fn text(&mut self, node: Node) {
        let kind = node.kind();
        let text = node.text();
        if kind == "block_scalar"
            || text.contains('\n') && matches!(kind, "quoted_scalar" | "plain_scalar")
        {
            let original = self.blocks.last().map_or(0, |b| b.column);
            let block_indent = self.blocks.len().saturating_sub(1) * STEP;
            self.multiline(text, block_indent as isize - original as isize);
        } else {
            self.out.push_str(text);
        }
        self.column = match text.rsplit_once('\n') {
            Some((_, last)) => last.width(),
            None => self.column + text.width(),
        };
    }

    fn break_before(&self, kind: &str, breaks: usize, inline: bool, closing_break: bool) -> bool {
        if self.last == "comment" || self.out.ends_with('\n') {
            return true;
        }
        if kind == "comment" {
            return !inline;
        }
        if matches!(kind, "]" | "}") {
            return closing_break;
        }
        if let Some(&split) = self.flow.last() {
            return split && matches!(self.last, "{" | "[" | ",");
        }
        breaks > 0 && !(self.last == "-" && breaks == 1)
    }

    fn line_indent(&mut self, node: Node, indent: usize) -> usize {
        if !self.flow.is_empty() {
            return indent;
        }
        if !node.is_extra() {
            if matches!(self.previous_code, ":" | "anchor" | "tag")
                && let Some(block) = self.blocks.last()
                && column(self.source, node.start()) > block.column
            {
                return indent + STEP;
            }
            return indent;
        }
        let original = column(self.source, node.start());
        if let Some(entry) = self.following_entry(node)
            && column(self.source, entry.start()) == original
        {
            let depth = std::iter::successors(entry.parent(), |n| n.parent())
                .filter(|n| matches!(n.kind(), "block_mapping" | "block_sequence"))
                .count();
            return depth.saturating_sub(1) * STEP;
        }
        self.blocks
            .iter()
            .enumerate()
            .rev()
            .find(|(_, block)| block.column <= original)
            .map_or(original, |(depth, block)| {
                depth * STEP + original - block.column
            })
    }

    fn following_entry(&mut self, comment: Node) -> Option<Node<'t>> {
        // A sequence can stay open through comments that introduce the
        // following key. Share the lookahead across the whole comment group.
        self.next_entry = self.next_entry.max(comment.index() + 1);
        while self.next_entry < self.tree.len() {
            let next = self.tree.node(self.next_entry);
            if !next.is_extra() && next.first_child().is_none() {
                return Some(next);
            }
            self.next_entry += 1;
        }
        None
    }

    fn line_break(&mut self, breaks: usize, indent: usize) {
        if !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        if breaks > 1 && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
        self.out.extend(std::iter::repeat_n(' ', indent));
        self.column = indent;
    }

    fn multiline(&mut self, text: &str, delta: isize) {
        let mut lines = text.split_inclusive('\n');
        self.out.push_str(lines.next().unwrap_or_default());
        for line in lines {
            let content = line.trim_start_matches(' ');
            let prefix = line.len() - content.len();
            if !content.trim_end_matches(['\r', '\n']).is_empty() || prefix != 0 {
                self.out.extend(std::iter::repeat_n(
                    ' ',
                    prefix.saturating_add_signed(delta),
                ));
            }
            self.out.push_str(content);
        }
    }
}

fn column(source: &str, start: usize) -> usize {
    source[..start]
        .rsplit(['\r', '\n'])
        .next()
        .unwrap_or_default()
        .len()
}

fn needs_space(previous: &str, kind: &str) -> bool {
    if matches!(kind, "," | ":" | "]") {
        return false;
    }
    if previous == "[" {
        return false;
    }
    !(previous == "{" && kind == "}")
}

fn flow_widths(tree: &SyntaxTree) -> Vec<usize> {
    let mut widths = vec![0; tree.len()];
    let mut start = Vec::new();
    let mut used = 0;
    let mut last = "";
    for node in tree.nodes().filter(|n| n.first_child().is_none()) {
        let kind = node.kind();
        used += usize::from(needs_space(last, kind));
        if matches!(kind, "{" | "[") {
            start.push((node.index(), used));
        }
        let text = node.text();
        used += if kind == "comment" || text.contains('\n') {
            LINE_WIDTH + 1
        } else {
            text.width()
        };
        if matches!(kind, "}" | "]")
            && let Some((index, offset)) = start.pop()
        {
            widths[index] = used - offset;
        }
        last = kind;
    }
    widths
}
