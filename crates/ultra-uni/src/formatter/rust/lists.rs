//! Lists of items with separators and comments.

use super::{
    Layout, comments,
    shape::Shape,
    text::{first_line, is_multi_line, last_line, width},
};
use crate::{formatter::LINE_WIDTH, syntax::Node};

/// What is between two separators of a list in the source.
#[derive(Default)]
pub struct Item<'t> {
    /// Attributes, a visibility, and then the item itself.
    pub nodes: Vec<Node<'t>>,
    /// The comments between the item before it and this one.
    before: Vec<Node<'t>>,
    /// The comments between this one and the line break after it.
    pub after: Vec<Node<'t>>,
    has_blank_after: bool,
}

impl<'t> Item<'t> {
    pub fn new(node: Node<'t>) -> Self {
        Self {
            nodes: vec![node],
            ..Self::default()
        }
    }

    pub fn node(&self) -> Node<'t> {
        *self.nodes.last().expect("an item has a node")
    }

    pub fn has_comments(&self) -> bool {
        !self.before.is_empty() || !self.after.is_empty()
    }
}

#[derive(Default)]
pub struct ItemList<'t> {
    pub items: Vec<Item<'t>>,
    /// The comments on their own lines after the last item.
    pub rest: Vec<Node<'t>>,
    pub has_trailing_separator: bool,
}

impl ItemList<'_> {
    pub fn has_comments(&self) -> bool {
        !self.rest.is_empty() || self.items.iter().any(Item::has_comments)
    }

    pub fn parameter_comma(&self) -> Trailing {
        if self
            .items
            .last()
            .is_some_and(|item| item.node().kind() == "variadic_parameter")
        {
            Trailing::Never
        } else {
            Trailing::Vertical
        }
    }
}

/// A formatted item.
#[derive(Default)]
pub struct Entry {
    pub text: Option<String>,
    before: Option<Remark>,
    after: Option<Remark>,
    pub has_blank_after: bool,
}

struct Remark {
    text: String,
    is_line_comment: bool,
    /// Whether a line break is between the comment and its item.
    is_apart: bool,
}

impl Entry {
    pub fn text(&self) -> &str {
        self.text.as_deref().unwrap_or_default()
    }

    pub fn has_comment(&self) -> bool {
        self.before.is_some() || self.after.is_some()
    }

    fn has_line_comment(&self) -> bool {
        let remarks = [&self.before, &self.after];
        remarks
            .into_iter()
            .flatten()
            .any(|remark| remark.is_line_comment)
    }

    pub fn is_multi_line(&self) -> bool {
        let remarks = [&self.before, &self.after];
        is_multi_line(self.text())
            || remarks
                .into_iter()
                .flatten()
                .any(|remark| is_multi_line(&remark.text))
    }

    /// The width with its comments.
    pub fn width(&self) -> usize {
        let remarks = [&self.before, &self.after];
        let remarks = remarks.into_iter().flatten();
        width(self.text()) + remarks.map(|remark| width(&remark.text) + 1).sum::<usize>()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tactic {
    /// All on one line.
    Horizontal,
    /// Each on a line of its own.
    Vertical,
    /// As many on each line as fit.
    Mixed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Trailing {
    /// Where the closing bracket is on a line of its own.
    Vertical,
    Always,
    Never,
}

pub struct ListFormat<'a> {
    pub tactic: Tactic,
    pub separator: &'a str,
    /// Whether separators start lines instead of ending them.
    pub is_leading: bool,
    pub trailing: Trailing,
    pub shape: Shape,
    pub keeps_blanks: bool,
    /// Whether the comments after items start at the same column.
    pub aligns_comments: bool,
    /// Whether an item with a path, such as `a::{b, c}`, has a line of its own among mixed items.
    pub splits_paths: bool,
}

impl<'a> ListFormat<'a> {
    pub fn commas(tactic: Tactic, trailing: Trailing, shape: Shape) -> Self {
        Self {
            tactic,
            separator: ",",
            is_leading: false,
            trailing,
            shape,
            keeps_blanks: false,
            aligns_comments: true,
            splits_paths: false,
        }
    }

    pub fn keep_blanks(self) -> Self {
        Self {
            keeps_blanks: true,
            ..self
        }
    }
}

/// [`Tactic::Horizontal`] if the entries fit within `limit`, and [`Tactic::Vertical`] otherwise.
pub fn tactic_within(entries: &[Entry], separator: &str, limit: usize) -> Tactic {
    if entries.iter().any(Entry::has_line_comment) || entries.iter().any(Entry::is_multi_line) {
        return Tactic::Vertical;
    }
    let separators = (separator.len() + 1) * entries.len().saturating_sub(1);
    let total = entries.iter().map(Entry::width).sum::<usize>() + separators;
    if total <= limit {
        Tactic::Horizontal
    } else {
        Tactic::Vertical
    }
}

/// The entries with their separators. `None` if one of them has no layout.
pub fn write(entries: &[Entry], format: &ListFormat) -> Option<String> {
    let line_break = format.shape.line_break();
    let is_horizontal = format.tactic == Tactic::Horizontal;
    let paddings = paddings_before_comments(entries, format);
    let mut result = String::new();
    let mut used = 0;
    for (index, entry) in entries.iter().enumerate() {
        let text = entry.text.as_deref()?;
        let is_last = index + 1 == entries.len();
        if index > 0 {
            if format.breaks_between(&entries[index - 1], entry, used, is_last) {
                result.push_str(&line_break);
                used = 0;
            } else {
                result.push(' ');
                used += 1;
            }
        }
        used += entry.write_prefix(&mut result, format, &line_break);
        if format.is_leading && index > 0 {
            result.push_str(format.separator);
            result.push(' ');
            used += format.separator.len() + 1;
        }
        result.push_str(text);
        let separator = format.suffix(is_last);
        entry.write_suffix(&mut result, separator, is_horizontal, paddings[index]);
        used += separator.len();
        if format.keeps_blanks && entry.has_blank_after && !is_last && !is_horizontal {
            result.push('\n');
        }
    }
    Some(result)
}

impl ListFormat<'_> {
    fn suffix(&self, is_last: bool) -> &str {
        let trailing = match self.trailing {
            Trailing::Vertical => self.tactic != Tactic::Horizontal,
            Trailing::Always => true,
            Trailing::Never => false,
        };
        if !self.is_leading && (!is_last || trailing) {
            self.separator
        } else {
            ""
        }
    }

    fn breaks_between(&self, previous: &Entry, next: &Entry, used: usize, is_last: bool) -> bool {
        match self.tactic {
            Tactic::Horizontal => return false,
            Tactic::Vertical => return true,
            Tactic::Mixed => {}
        }
        if previous.after.as_ref().is_some_and(|c| c.is_line_comment)
            || next.before.as_ref().is_some_and(|c| c.is_line_comment)
        {
            return true;
        }
        if self.splits_paths && (next.text().contains("::") || previous.text().contains("::")) {
            return true;
        }
        let separator = if self.is_leading {
            self.separator.len() + 1
        } else if is_last {
            0
        } else {
            self.separator.len()
        };
        used + 1 + next.width() + separator > self.shape.width
    }
}

impl Entry {
    fn write_prefix(&self, result: &mut String, format: &ListFormat, line_break: &str) -> usize {
        if let Some(before) = &self.before {
            result.push_str(&before.text);
            if before.is_line_comment {
                result.push_str(line_break);
                return width(self.text());
            }
            let fits = width(last_line(&before.text)) + width(first_line(self.text())) + 2
                <= format.shape.width;
            if format.tactic != Tactic::Horizontal && (before.is_apart || !fits) {
                result.push_str(line_break);
            } else {
                result.push(' ');
            }
        }
        self.width()
    }

    fn write_suffix(&self, result: &mut String, separator: &str, horizontal: bool, padding: usize) {
        match &self.after {
            None => result.push_str(separator),
            Some(after) if horizontal => {
                result.push(' ');
                result.push_str(&after.text);
                result.push_str(separator);
            }
            Some(after) => {
                result.push_str(separator);
                result.extend(std::iter::repeat_n(' ', padding + 1));
                result.push_str(&after.text);
            }
        }
    }
}

/// How many spaces align the comment after each item with those of its neighbors.
fn paddings_before_comments(entries: &[Entry], format: &ListFormat) -> Vec<usize> {
    let mut paddings = vec![0; entries.len()];
    if format.tactic == Tactic::Horizontal || !format.aligns_comments {
        return paddings;
    }
    let is_member = |entry: &Entry| {
        let after = entry.after.as_ref();
        after.is_some_and(|after| !is_multi_line(&after.text)) && !is_multi_line(entry.text())
    };
    let mut start = 0;
    while start < entries.len() {
        let mut end = start + 1;
        while end < entries.len()
            && is_member(&entries[end - 1])
            && is_member(&entries[end])
            && entries[end].before.is_none()
            && !(format.keeps_blanks && entries[end - 1].has_blank_after)
        {
            end += 1;
        }
        let group = &entries[start..end];
        let widest = group.iter().map(|entry| width(entry.text())).max();
        let widest = widest.unwrap_or_default();
        let fits = group.iter().all(|entry| {
            let after = entry.after.as_ref();
            let comment = after.map_or(0, |after| width(&after.text));
            format.shape.indentation() + widest + 2 + comment <= LINE_WIDTH
        });
        if fits {
            for (padding, entry) in paddings[start..end].iter_mut().zip(group) {
                *padding = widest - width(entry.text());
            }
        }
        start = end;
    }
    paddings
}

impl<'t> Layout<'t> {
    /// The items of `list`, whose first and last tokens are brackets. `None` if a comment is where
    /// the layout has no place for it.
    pub fn items(&self, list: Node<'t>) -> Option<ItemList<'t>> {
        let mut children: Vec<Node<'t>> = list.children().collect();
        children.pop();
        self.items_of(&children[1..])
    }

    pub fn items_of(&self, children: &[Node<'t>]) -> Option<ItemList<'t>> {
        let mut result = ItemList::default();
        let mut item = Item::default();
        for (index, &child) in children.iter().enumerate() {
            if child.is_extra() {
                self.place_comment(&mut result, &mut item, &children[index..]);
            } else if child.kind() == "," {
                if item.nodes.is_empty() {
                    return None;
                }
                result.items.push(std::mem::take(&mut item));
            } else {
                if !item.after.is_empty() {
                    return None;
                }
                item.nodes.push(child);
            }
        }
        self.finish_list(&mut result, item);
        self.find_blanks(&mut result);
        Some(result)
    }

    fn finish_list(&self, result: &mut ItemList<'t>, mut item: Item<'t>) {
        result.has_trailing_separator = item.nodes.is_empty() && !result.items.is_empty();
        if item.nodes.is_empty() {
            result.rest = item.before;
        } else {
            // A comment on a line of its own is not about the last item.
            let end = item.node().end();
            let own_line = item
                .after
                .iter()
                .position(|comment| self.breaks_between(end, comment.start()) > 0);
            if let Some(own_line) = own_line {
                result.rest = item.after.split_off(own_line);
            }
            result.items.push(item);
        }
    }

    fn place_comment(
        &self,
        result: &mut ItemList<'t>,
        item: &mut Item<'t>,
        remaining: &[Node<'t>],
    ) {
        let child = remaining[0];
        if item.nodes.is_empty() {
            if self.ends_line_of_last(result, remaining) {
                let last = result.items.last_mut().expect("a comment follows an item");
                last.after.push(child);
            } else {
                item.before.push(child);
            }
        } else if item
            .nodes
            .iter()
            .all(|node| node.is_extra() || is_attribute(*node))
        {
            item.nodes.push(child);
        } else {
            item.after.push(child);
        }
    }

    /// Items that each are one node of `children`.
    pub fn items_without_separators(&self, children: &[Node<'t>]) -> ItemList<'t> {
        let mut result = ItemList::default();
        let mut item = Item::default();
        for (index, &child) in children.iter().enumerate() {
            if !child.is_extra() {
                item.nodes.push(child);
                result.items.push(std::mem::take(&mut item));
            } else if item.before.is_empty() && self.ends_line_of_last(&result, &children[index..])
            {
                let last = result.items.last_mut().expect("a comment follows an item");
                last.after.push(child);
            } else {
                item.before.push(child);
            }
        }
        result.rest = item.before;
        self.find_blanks(&mut result);
        result
    }

    fn find_blanks(&self, list: &mut ItemList<'t>) {
        for index in 1..list.items.len() {
            let last = &list.items[index - 1];
            let end = self.end(*last.after.last().unwrap_or(&last.node()));
            let next = &list.items[index];
            let start = next.before.first().unwrap_or(&next.nodes[0]).start();
            list.items[index - 1].has_blank_after = self.has_blank_between(end, start);
        }
    }

    /// Whether the comment at the start of `rest` is about the item before it: they are on one line,
    /// and no code follows it there.
    fn ends_line_of_last(&self, list: &ItemList<'t>, rest: &[Node<'t>]) -> bool {
        let Some(last) = list.items.last() else {
            return false;
        };
        let comment = rest[0];
        let latest = last.after.last().map_or(last.node(), |after| *after);
        let is_after = self.breaks_between(self.end(latest), comment.start()) == 0
            && !self.is_line_comment(latest);
        let next = rest.iter().find(|node| !node.is_extra());
        is_after
            && next.is_none_or(|next| self.source[comment.start()..next.start()].contains('\n'))
    }

    pub fn entries(
        &self,
        items: &[Item<'t>],
        shape: Shape,
        mut format: impl FnMut(&Item<'t>) -> Option<String>,
    ) -> Vec<Entry> {
        items
            .iter()
            .map(|item| Entry {
                text: format(item),
                ..self.entry_with_comments(item, shape)
            })
            .collect()
    }

    fn entry_with_comments(&self, item: &Item<'t>, shape: Shape) -> Entry {
        let remark = |comments: &[Node<'t>], is_apart: bool| {
            let last = comments.last()?;
            Some(Remark {
                text: self.comments(comments, shape.indentation()),
                is_line_comment: self.is_line_comment(*last),
                is_apart,
            })
        };
        let is_apart = item
            .before
            .last()
            .is_some_and(|last| self.breaks_between(self.end(*last), item.nodes[0].start()) > 0);
        Entry {
            before: remark(&item.before, is_apart),
            after: remark(&item.after, false),
            has_blank_after: item.has_blank_after,
            text: None,
        }
    }

    /// Adds the comments at the end of a list, each on lines of their own.
    pub fn add_rest(&self, text: &mut String, rest: &[Node<'t>], shape: Shape) {
        if let Some(first) = rest.first() {
            if !text.is_empty() {
                let before = &self.source[..first.start()];
                if comments::ends_with_blank_line(before) {
                    text.push('\n');
                }
                text.push_str(&shape.line_break());
            }
            text.push_str(&self.comments(rest, shape.indentation()));
        }
    }
}

fn is_attribute(node: Node) -> bool {
    node.kind().ends_with("attribute_item")
}
