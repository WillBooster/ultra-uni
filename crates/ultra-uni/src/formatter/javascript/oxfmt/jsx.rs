//! The children of JSX elements.

use super::super::{
    child,
    jsx::{Item, attribute_count, contents, edge, has_fixed_break, is_element, is_space},
};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

pub fn is_text_space(node: Node) -> bool {
    let is_plain = is_space(node)
        && node.children().count() == 3
        && node.code_children().all(|value| value.text().len() == 3);
    if !is_plain {
        return false;
    }
    let source = node.source();
    let before = source[..node.start()].trim_end();
    let after = source[node.end()..].trim_start();
    let gaps = [
        &source[before.len()..node.start()],
        &source[node.end()..source.len() - after.len()],
    ];
    let touches_space = gaps
        .iter()
        .any(|gap| !gap.is_empty() && !gap.contains('\n'))
        || node
            .previous_sibling()
            .is_some_and(|previous| is_space(previous) && previous.end() == before.len())
        || node
            .next_sibling()
            .is_some_and(|next| is_space(next) && next.start() == source.len() - after.len());
    !touches_space && node.parent().is_some_and(can_split_spaces)
}

fn can_split_spaces(element: Node) -> bool {
    element.cached_answer("can_split_spaces", can_change_space_boundaries)
}

/// Components can read the index of each child, including an explicit space expression.
fn can_change_space_boundaries(element: Node) -> bool {
    let name = child(element, "open_tag").and_then(|tag| child(tag, "name"));
    if !name.is_some_and(|name| {
        name.kind() == "identifier" && name.text().starts_with(|c: char| c.is_ascii_lowercase())
    }) {
        return false;
    }
    element.code_children().any(|child| {
        is_element(child)
            || child.kind() == "jsx_expression"
                && !is_space(child)
                && child.code_children().next().is_some()
    })
}

/// How the children go on after one of them.
enum Gap {
    /// Between two words.
    Words,
    /// A space beside a tag or an expression, which needs `{' '}` at the end of a line.
    Space,
    SoftBreak,
    Break,
    BlankLine,
    /// No line break.
    Glue,
}

/// `node`, an element with `open` and `close` around its children.
pub fn element<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    open: Doc,
    close: Doc,
    items: &[Item<'a>],
) -> Doc {
    let docs = contents(f, items);
    let shown = visible_indices(items);
    let (Some(&first), Some(&last)) = (shown.first(), shown.last()) else {
        return f.concat([open, f.concat(docs), close]);
    };
    let can_split = can_split_spaces(node);
    let mut children = Children {
        f,
        lines: Vec::new(),
        piece: Vec::new(),
        flat: Vec::new(),
        is_multiline: attribute_count(node) > 1 || f.forces_break(open) || has_several_parts(items),
    };
    children.append(items, &docs, &shown, can_split);
    let (before, after) = (
        gap_between(&items[..first]).space,
        gap_between(&items[last + 1..]).space,
    );
    let is_split = |space: Option<&str>| can_split && space == Some(" ");
    let mut start = edge(f, items.first(), has_fixed_break(None, items.first()));
    if is_split(before) {
        start = f.concat([f.hard_line(), f.text("{' '}"), f.hard_line()]);
    }
    let mut end = edge(f, items.last(), has_fixed_break(items.last(), None));
    if is_split(after) {
        children.piece.push(f.text("{' '}"));
        end = f.hard_line();
    }
    let is_multiline = children.is_multiline;
    children.lines.push(f.concat(children.piece));
    let lines = f.concat([
        open,
        f.indent(f.concat([start, f.fill(children.lines)])),
        end,
        close,
    ]);
    if is_multiline {
        return lines;
    }
    let text = |space: Option<&'a str>| f.text(space.unwrap_or_default());
    let flat = f.concat([
        open,
        text(before),
        f.concat(children.flat),
        text(after),
        close,
    ]);
    f.conditional_group([f.group(flat), lines])
}

fn visible_indices(items: &[Item]) -> Vec<usize> {
    (0..items.len())
        .filter(|&index| match items[index] {
            Item::Gap { .. } => false,
            Item::Word(_) => true,
            Item::Node(node) => !is_text_space(node),
        })
        .collect()
}

fn has_several_parts(items: &[Item]) -> bool {
    let mut expression_count = 0;
    items.iter().any(|item| {
        let Item::Node(node) = item else {
            return false;
        };
        expression_count += usize::from(!is_space(*node));
        is_element(*node) || expression_count > 1
    })
}

struct Children<'f, 'a> {
    f: &'f Formatter<'a>,
    /// Contents and the separators between them, for a fill.
    lines: Vec<Doc>,
    /// The content after the last separator.
    piece: Vec<Doc>,
    /// Everything on one line.
    flat: Vec<Doc>,
    is_multiline: bool,
}

impl<'a> Children<'_, 'a> {
    fn append(&mut self, items: &[Item<'a>], docs: &[Doc], shown: &[usize], can_split: bool) {
        let has_text = items.iter().any(|item| match item {
            Item::Gap { spaces, .. } => !spaces.is_empty(),
            Item::Word(_) => true,
            Item::Node(node) => is_space(*node),
        });
        for (at, &index) in shown.iter().enumerate() {
            if at > 0 {
                let start = shown[at - 1];
                let next = shown.get(at + 1).filter(|&&after| {
                    matches!(items[after], Item::Word(_))
                        || gap_between(&items[index + 1..after]).space.is_none()
                });
                let between = gap_between(&items[start + 1..index]);
                let next = next.map(|&after| &items[after]);
                let gap = gap(&items[start], &items[index], next, &between, can_split);
                let gap = match gap {
                    Gap::BlankLine if has_text => Gap::Break,
                    gap => gap,
                };
                self.separate(&gap, between.space);
            }
            self.is_multiline |= self.f.forces_break(docs[index]);
            self.piece.push(docs[index]);
            self.flat.push(docs[index]);
        }
    }

    fn separate(&mut self, gap: &Gap, space: Option<&'a str>) {
        let f = self.f;
        let (separator, flat) = match gap {
            Gap::Words => (f.line(), f.space()),
            Gap::Space => {
                let broken = f.concat([f.text("{' '}"), f.soft_line()]);
                (f.if_break(broken, f.space()), f.space())
            }
            Gap::SoftBreak => (f.soft_line(), f.empty()),
            Gap::Break => (f.hard_line(), f.empty()),
            Gap::BlankLine => (f.concat([f.hard_line(), f.hard_line()]), f.empty()),
            Gap::Glue => {
                let text = f.text(space.unwrap_or_default());
                self.piece.push(text);
                self.flat.push(text);
                return;
            }
        };
        self.is_multiline |= matches!(gap, Gap::Break | Gap::BlankLine);
        let piece = std::mem::take(&mut self.piece);
        self.lines.extend([f.concat(piece), separator]);
        self.flat.push(flat);
    }
}

/// The whitespace between two children.
struct Whitespace<'a> {
    space: Option<&'a str>,
    line_breaks: usize,
}

fn gap_between<'a>(items: &[Item<'a>]) -> Whitespace<'a> {
    let mut whitespace = Whitespace {
        space: None,
        line_breaks: 0,
    };
    for item in items {
        match item {
            Item::Gap {
                spaces,
                line_breaks,
            } => {
                whitespace.line_breaks = whitespace.line_breaks.max(*line_breaks);
                if !spaces.is_empty() {
                    whitespace.space = Some(spaces);
                }
            }
            _ => whitespace.space = Some(" "),
        }
    }
    whitespace
}

/// What is between `previous` and `item`, which are `between` apart. `after` follows `item` without
/// a space, unless both are words.
fn gap(
    previous: &Item,
    item: &Item,
    after: Option<&Item>,
    between: &Whitespace,
    can_split: bool,
) -> Gap {
    if has_fixed_break(Some(previous), Some(item)) {
        return if between.line_breaks > 0 {
            Gap::Break
        } else {
            Gap::Glue
        };
    }
    if matches!(item, Item::Node(node) if is_space(*node)) {
        return Gap::Glue;
    }
    match between.space {
        Some(_) if matches!((previous, item), (Item::Word(_), Item::Word(_))) => Gap::Words,
        Some(" ") if can_split => Gap::Space,
        Some(_) => Gap::Glue,
        None => gap_without_space(previous, item, after, between.line_breaks),
    }
}

fn gap_without_space(
    previous: &Item,
    item: &Item,
    after: Option<&Item>,
    line_breaks: usize,
) -> Gap {
    let is_character = |item: &Item| matches!(item, Item::Word(word) if word.chars().count() == 1);
    let is_closed =
        |item: &Item| matches!(item, Item::Node(it) if it.kind() == "jsx_self_closing_element");
    let break_unless = |is_soft: bool| if is_soft { Gap::SoftBreak } else { Gap::Break };
    match (previous, item) {
        (Item::Word(_), _) if line_breaks > 0 => {
            break_unless(is_character(previous) && !is_closed(item))
        }
        (_, Item::Word(word)) if line_breaks > 0 => {
            // A letter alone starts a sentence, while a sign belongs to what is before it.
            let starts_text =
                word.chars().all(char::is_alphabetic) && matches!(after, Some(Item::Word(_)));
            let is_before_closed = after.is_some_and(is_closed);
            break_unless(is_character(item) && !starts_text && !is_before_closed)
        }
        (Item::Word(_), _) => break_unless(is_character(previous) || !is_closed(item)),
        (_, Item::Word(_)) => break_unless(is_character(item) || !is_closed(previous)),
        _ if line_breaks > 1 => Gap::BlankLine,
        _ => Gap::Break,
    }
}
