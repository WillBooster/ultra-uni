use std::borrow::Cow;

mod tokens;
mod words;

use self::tokens::token;
use self::words::{grid_rows, words};
use super::{
    CommentContext, Doc, Formatter, Indent, LanguageFormatter, Normalized, Placement, Profile,
};
use crate::syntax::Node;

pub struct Css {
    pub profile: Profile,
    /// Adds trailing commas to maps, lists, and the arguments of mixins, which only SCSS allows.
    pub scss: bool,
    /// Whether the code is a `style` attribute. Its quotes stay, because others could end the
    /// attribute.
    pub in_attribute: bool,
    /// Puts all declarations of an attribute on one line, without a semicolon at the end.
    pub on_one_line: bool,
}

pub const CSS: Css = Css {
    profile: Profile::Default,
    scss: false,
    in_attribute: false,
    on_one_line: false,
};

pub const SCSS: Css = Css { scss: true, ..CSS };

impl LanguageFormatter for Css {
    fn profile(&self) -> Profile {
        self.profile
    }

    fn indent(&self) -> Indent {
        Indent::Spaces(2)
    }

    fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        match node.kind() {
            "stylesheet" => self.statements(f, node),
            "block" => self.block(f, node),
            "rule" | "call" | "at_rule" | "declaration" => self.statement(f, node),
            "selector_list" => comma_list(f, node, f.hard_line()),
            "selector" | "item" | "guard" => words(f, node),
            "parens" | "list" | "arguments" | "brackets" => self.brackets(f, node),
            "interpolation" => {
                let contents = node.children().filter(|child| !child.is_extra());
                f.concat_iter(contents.map(|child| f.node(child)))
            }
            _ => f.literal(self.token(node)),
        }
    }

    fn is_attachable(&self, node: Node) -> bool {
        is_statement(node) || matches!(node.kind(), "item" | "selector")
    }

    /// A comment after the brace that opens a block stays there, because it can be a directive of
    /// a linter for that line. A comment between a selector and its block goes to the same place.
    /// If several comments are there, they go into the block, where they have lines.
    fn place_comment<'a>(&self, context: &CommentContext<'a>) -> Option<Placement<'a>> {
        let comment = context.comment;
        let is_on_line = !context.starts_line && !comment.text().contains('\n');
        if context.enclosing.kind() == "block" {
            let open = context.enclosing.first_child()?;
            let is_first = open.next_sibling().map(Node::index) == Some(comment.index());
            if !is_first || ends_with_comment(context.enclosing) {
                return None;
            }
            return (is_on_line && context.ends_line).then_some(Placement::Trailing(open));
        }
        let block = following_block(context)?;
        let is_only = context.preceding.is_some_and(|preceding| {
            let start = context.enclosing.start();
            let between = preceding.end() - start..comment.start() - start;
            context.enclosing.text()[between].trim().is_empty()
        });
        let open = block.first_child().filter(|open| open.kind() == "{");
        if let Some(open) = open
            && is_on_line
            && is_only
            && comment.next_sibling().is_none()
            && open.next_sibling().is_none_or(|next| !next.is_extra())
        {
            return Some(Placement::Trailing(open));
        }
        let first = block.children().find(|&child| is_statement(child));
        Some(first.map_or(Placement::Dangling(block), Placement::Leading))
    }

    fn ends_line(&self, context: &CommentContext) -> bool {
        context.following.is_some_and(is_statement) || following_block(context).is_some()
    }

    fn normalize<'a>(&self, node: Node<'a>) -> Normalized<'a> {
        match node.kind() {
            "end" | "trailing_comma" => Normalized::Skip,
            "stylesheet" => Normalized::Unwrap,
            _ if node.first_child().is_none() => Normalized::Text(self.token(node)),
            _ => Normalized::Keep,
        }
    }
}

/// The block after a comment that ends a selector list or the prelude of an at-rule.
fn following_block<'a>(context: &CommentContext<'a>) -> Option<Node<'a>> {
    let is_header = matches!(context.enclosing.kind(), "selector_list" | "prelude");
    if !is_header || context.following.is_some() {
        return None;
    }
    let next = context.enclosing.next_sibling();
    next.filter(|next| next.kind() == "block")
}

/// Whether a comment is between `block` and the selector list or the prelude before it.
fn ends_with_comment(block: Node) -> bool {
    // Another parent, such as a value of LESS, can have any number of blocks and no header.
    let parent = block
        .parent()
        .filter(|parent| matches!(parent.kind(), "rule" | "at_rule"));
    let mut siblings = parent.into_iter().flat_map(Node::children);
    siblings
        .find(|header| matches!(header.kind(), "selector_list" | "prelude"))
        .and_then(|header| header.children().last())
        .is_some_and(Node::is_extra)
}

fn following(node: Node) -> impl Iterator<Item = Node> {
    std::iter::successors(node.next_sibling(), |next| next.next_sibling())
}

fn is_statement(node: Node) -> bool {
    matches!(
        node.kind(),
        "at_rule" | "call" | "cdo" | "declaration" | "front_matter" | "rule" | "semicolon"
    )
}

fn is_else(node: Node) -> bool {
    node.first_child()
        .is_some_and(|name| matches!(name.text(), "@else" | "@elseif"))
}

fn is_block_end(node: Node) -> bool {
    node.kind() == "at_rule" && node.children().any(|child| child.kind() == "block")
}

/// What is between the name of an at-rule and its block.
fn prelude<'a>(f: &Formatter<'a>, rule: Node<'a>, node: Node<'a>) -> Doc {
    match rule.first_child().map_or("", Node::text) {
        "@at-root" | "@nest" => comma_list(f, node, f.hard_line()),
        "@import" | "@media" => f.group(comma_list(f, node, f.indent(f.line()))),
        // Lists of names.
        _ => filled_list(f, node),
    }
}

/// Items or selectors with their commas, or the semicolons that LESS also has.
fn comma_list<'a>(f: &Formatter<'a>, node: Node<'a>, separator: Doc) -> Doc {
    let mut parts = Vec::new();
    for child in node.children().filter(|child| !child.is_extra()) {
        if child.is_named() {
            if !parts.is_empty() {
                parts.push(separator);
            }
            parts.push(f.node(child));
        } else {
            parts.push(f.text(child.text()));
        }
    }
    f.concat(parts)
}

/// Like [`comma_list`], with as many items on each line as fit.
fn filled_list<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts: Vec<Doc> = Vec::new();
    for child in node.children().filter(|child| !child.is_extra()) {
        match parts.last_mut() {
            Some(last) if !child.is_named() => *last = f.concat([*last, f.text(child.text())]),
            None => parts.push(f.node(child)),
            Some(_) => {
                parts.push(f.indent(f.line()));
                parts.push(f.indent(f.node(child)));
            }
        }
    }
    f.fill(parts)
}

impl Css {
    fn token<'a>(&self, node: Node<'a>) -> Cow<'a, str> {
        if self.in_attribute && node.kind() == "string" {
            return Cow::Borrowed(node.text());
        }
        token(node, self.profile.quote())
    }

    /// The statements of a file or a block, each on lines of its own.
    fn statements<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        let mut parts = Vec::new();
        let mut previous: Option<Node> = None;
        for statement in node.children().filter(|&child| is_statement(child)) {
            if let Some(previous) = previous {
                let gap = &f.source()[previous.end()..statement.start()];
                let touches = gap.trim_matches([' ', '\t', '\n', ';']).is_empty();
                let follows_block = touches && is_else(statement) && is_block_end(previous);
                if follows_block || self.on_one_line {
                    parts.push(f.space());
                } else if !(touches && statement.kind() == "semicolon") {
                    parts.push(f.hard_line());
                    if f.blank_lines_before(statement) > 0 {
                        parts.push(f.hard_line());
                    }
                }
            }
            parts.push(f.node(statement));
            previous = Some(statement);
        }
        parts.push(f.dangling_comments(node));
        f.concat(parts)
    }

    fn block<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        if let Some(raw) = node.first_child().filter(|child| child.kind() == "raw") {
            return f.node(raw);
        }
        let open = node.first_child().map_or(f.text("{"), |open| f.node(open));
        let is_empty = !node.children().any(is_statement) && !f.has_dangling_comments(node);
        if is_empty {
            let has_comment = node.children().any(Node::is_extra) || ends_with_comment(node);
            let line = if has_comment {
                f.hard_line()
            } else {
                f.empty()
            };
            return f.concat([open, line, f.text("}")]);
        }
        f.concat([
            open,
            f.indent(f.concat([f.hard_line(), self.statements(f, node)])),
            f.hard_line(),
            f.text("}"),
        ])
    }

    // code-gauge-allow functionCognitiveComplexity -- one branch per part of a statement
    // code-gauge-allow functionNcss -- one branch per part of a statement
    /// A rule, an at-rule, a declaration, or a call: its parts, and a block or a semicolon.
    fn statement<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        let mut parts = Vec::new();
        let mut has_block = false;
        // LESS before 3.5 needs a semicolon after `@name: { ... }`.
        let is_detached = node.kind() == "declaration" && node.text().starts_with('@');
        // Whether the next part starts a line because of a comment.
        let mut line_ended = false;
        let mut previous_kind = "";
        let mut comment_end = None;
        for child in node.children() {
            let kind = child.kind();
            let after_space = std::mem::replace(&mut previous_kind, kind) == "space";
            if kind == "space" && line_ended {
                continue;
            }
            if kind == "end" {
                continue;
            }
            let is_spaced = match kind {
                // The arguments of `@content` are like those of a call.
                "prelude" => {
                    !(node.text().starts_with("@content") && child.text().starts_with('('))
                }
                "block" => !parts.is_empty(),
                _ if node.kind() == "call"
                    && comment_end.is_some_and(|end| end < child.start()) =>
                {
                    kind != "space"
                }
                _ => child.is_extra() && !after_space && !parts.is_empty(),
            };
            comment_end = child.is_extra().then(|| child.end());
            if std::mem::take(&mut line_ended) {
                parts.push(f.hard_line());
            } else if is_spaced {
                parts.push(f.space());
            }
            if child.is_extra() {
                parts.push(f.verbatim(child.range()));
                line_ended = child.text().starts_with("//");
                continue;
            }
            has_block = kind == "block" && !is_detached;
            parts.push(match kind {
                "value" => self.value(f, node, child),
                "prelude" => prelude(f, node, child),
                _ => f.node(child),
            });
            // An empty custom property is valid in more browsers with a space.
            if kind == ":" && child.next_sibling().is_none_or(|next| next.kind() == "end") {
                parts.push(f.space());
            }
        }
        if !has_block {
            if line_ended {
                parts.push(f.hard_line());
            }
            let is_last = || !following(node).any(is_statement);
            if !(self.on_one_line && is_last()) {
                parts.push(f.text(";"));
            }
        }
        f.concat(parts)
    }

    /// The value of `declaration` with the whitespace before it.
    fn value<'a>(&self, f: &Formatter<'a>, declaration: Node<'a>, node: Node<'a>) -> Doc {
        let name = declaration.first_child().map_or("", Node::text);
        let mut items = node.children().filter(|child| child.kind() == "item");
        let Some(first) = items.next() else {
            return f.concat([f.space(), f.dangling_comments(node)]);
        };
        let has_commas = node.children().any(|child| child.kind() == ",");
        if !has_commas {
            let content = f.node(first);
            if f.has_comment_line_before(first) {
                return f.indent(f.concat([f.hard_line(), content]));
            }
            if let Some(rows) = grid_rows(f, name, first) {
                return rows;
            }
            return f.concat([f.space(), content]);
        }
        // Items of several words, such as transitions and shadows, are like the rows of a table. Font
        // names can have several words too, but they are short.
        let is_phrase = |item: Node| {
            item.children().any(|child| {
                let next = child.next_sibling();
                child.kind() == "space" && next.is_some_and(|next| next.kind() != "flag")
            })
        };
        let has_several = items.next().is_some();
        let is_table = has_several
            && !name.contains("font")
            && node
                .children()
                .any(|child| child.kind() == "item" && is_phrase(child));
        let list = comma_list(f, node, f.line());
        if name == "unicode-range" {
            return f.group(f.indent(f.concat([f.line(), filled_list(f, node)])));
        }
        if is_table && !self.on_one_line {
            f.indent(f.concat([f.hard_line(), f.broken_group(list)]))
        } else {
            f.group(f.indent(f.concat([f.line(), list])))
        }
    }

    // code-gauge-allow functionCognitiveComplexity -- each layout of brackets needs the parts that the others use
    // code-gauge-allow functionNcss -- each layout of brackets needs the parts that the others use
    fn brackets<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        let mut children: Vec<Node> = node
            .children()
            .filter(|child| !child.is_extra() && child.kind() != "trailing_comma")
            .collect();
        let (Some(close), open) = (children.pop(), children.remove(0)) else {
            return f.text(node.text());
        };
        let (open, close) = (f.text(open.text()), f.text(close.text()));
        let items: Vec<Node> = children
            .iter()
            .copied()
            .filter(|child| child.is_named())
            .collect();
        let Some(&last) = items.last() else {
            if f.has_dangling_comments(node) {
                let comments = f.indent(f.concat([f.soft_line(), f.dangling_comments(node)]));
                return f.group(f.concat([open, comments, f.soft_line(), close]));
            }
            let separators = children.iter().map(|child| f.text(child.text()));
            return f.concat_iter(std::iter::once(open).chain(separators).chain([close]));
        };
        let list = list(f, &children);
        let has_comma = self.scss
            && !last.text().ends_with("...")
            && (node.kind() == "arguments"
                || node.kind() == "list" && (items.len() > 1 || is_map(node)))
            && children.last().is_some_and(|child| child.is_named());
        let comma = if has_comma {
            f.if_break(f.text(","), f.empty())
        } else {
            f.empty()
        };
        let expanded = f.concat([
            open,
            f.indent(f.concat([f.soft_line(), list, comma])),
            f.soft_line(),
            close,
        ]);
        if is_section(node, &items) || has_rows(node, &items) {
            return f.broken_group(expanded);
        }
        // Breaking the line before a single token would not make room for it.
        if let [item] = items[..]
            && item.children().count() == 1
            && item
                .first_child()
                .is_some_and(|child| child.first_child().is_none())
            && !f.has_leading_comments(item)
        {
            let children = children.iter().map(|child| f.node(*child));
            return f.concat_iter(std::iter::once(open).chain(children).chain([close]));
        }
        let hugs_last = is_bracketed(last)
            && children.last().is_some_and(|child| child.is_named())
            && !items.iter().any(|&item| f.has_leading_comments(item))
            && !items[..items.len() - 1]
                .iter()
                .any(|&item| is_bracketed(item));
        if !hugs_last {
            return f.group(expanded);
        }
        let hugged = f.concat([open, inline(f, &children), close]);
        if items.len() == 1 || f.forces_break(hugged) && holds_block(last) {
            return hugged;
        }
        f.conditional_group([hugged, hugged, expanded])
    }
}

// code-gauge-allow functionCognitiveComplexity -- separators depend on both neighbors
/// The children of brackets, which go on lines of their own if they do not fit on one.
fn list<'a>(f: &Formatter<'a>, children: &[Node<'a>]) -> Doc {
    let items = children.iter().filter(|child| child.is_named());
    let is_numeric = items.clone().count() > 4
        && items.clone().all(|item| {
            let mut words = item.children();
            words.next().is_some_and(|word| word.kind() == "number") && words.next().is_none()
        });
    let mut parts: Vec<Doc> = Vec::new();
    for &child in children {
        match parts.last_mut() {
            Some(last) if !child.is_named() => *last = f.concat([*last, f.text(child.text())]),
            None if !child.is_named() => parts.push(f.text(child.text())),
            last => {
                if last.is_some() {
                    parts.push(if f.blank_lines_before(child) > 0 {
                        f.concat([f.soft_line(), f.line()])
                    } else {
                        f.line()
                    });
                }
                parts.push(f.node(child));
            }
        }
    }
    if is_numeric {
        f.fill(parts)
    } else {
        f.concat(parts)
    }
}

/// The children of brackets on one line, except for what the last one holds.
fn inline<'a>(f: &Formatter<'a>, children: &[Node<'a>]) -> Doc {
    let mut parts = Vec::new();
    for &child in children {
        if child.is_named() && !parts.is_empty() {
            parts.push(f.space());
        }
        parts.push(f.node(child));
    }
    f.concat(parts)
}

/// Whether `item` is nothing but brackets or a block.
fn is_bracketed(item: Node) -> bool {
    let mut children = item.children();
    children.next().is_some_and(|child| {
        matches!(child.kind(), "list" | "parens" | "block")
            && child.code_children().next().is_some()
    }) && children.next().is_none()
}

fn holds_block(item: Node) -> bool {
    item.first_child()
        .is_some_and(|child| child.kind() == "block")
}

/// Whether `node` has keys, as a SCSS map does.
fn is_map(node: Node) -> bool {
    node.kind() == "list"
        && node
            .children()
            .find(|child| child.kind() == "item")
            .is_some_and(|item| item.children().any(|child| child.kind() == ":"))
}

/// Whether `node` is a map that is a whole value, that is in another map, or that has a map in
/// it. Such maps grow, so they always have a line per entry. Any other map is an argument or like
/// the row of a table.
fn is_section(node: Node, items: &[Node]) -> bool {
    is_map(node) && (is_in_value(node) || items.iter().any(|item| item.children().any(is_map)))
}

/// Whether `node` has several lists, each of which is like the row of a table.
fn has_rows(node: Node, items: &[Node]) -> bool {
    let rows = items.iter().filter(|&&item| is_bracketed(item));
    node.kind() == "list" && is_in_value(node) && rows.count() > 1
}

fn is_in_value(node: Node) -> bool {
    node.parent()
        .and_then(Node::parent)
        .is_some_and(|parent| parent.kind() == "value" || is_map(parent))
}
