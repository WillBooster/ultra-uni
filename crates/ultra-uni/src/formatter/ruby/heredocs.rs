//! Heredocs, whose bodies come after the line that names them.

use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// The body of the heredoc that `beginning` starts.
// code-gauge-allow functionCognitiveComplexity -- one pass over the lines of the body
fn body<'a>(beginning: Node<'a>) -> Option<Node<'a>> {
    let line_end = beginning.source()[beginning.end()..]
        .find('\n')
        .map(|at| beginning.end() + at)?;
    let line_start = beginning.source()[..beginning.start()]
        .rfind('\n')
        .map_or(0, |at| at + 1);
    // Those before it on the line come first. A beginning inside a body is on another line.
    let mut before = 0;
    let mut index = beginning.index();
    while index > 0 {
        index -= 1;
        let node = beginning.at_index(index);
        if node.start() < line_start && node.first_child().is_none() {
            break;
        }
        before += usize::from(node.kind() == "heredoc_beginning" && node.start() >= line_start);
    }
    let mut index = beginning.index() + 1;
    let root_end = std::iter::successors(Some(beginning), |node| node.parent())
        .last()?
        .subtree_end();
    while index < root_end {
        let node = beginning.at_index(index);
        if node.kind() == "heredoc_body" {
            if node.start() >= line_end {
                if before == 0 {
                    return Some(node);
                }
                before -= 1;
            }
            index = node.subtree_end();
        } else {
            index += 1;
        }
    }
    None
}

pub fn heredoc<'a>(f: &Formatter<'a>, beginning: Node<'a>) -> Doc {
    let content = body(beginning).map_or(f.break_parent(), |body| {
        f.after_line(body_lines(f, beginning, body))
    });
    f.concat([f.text(beginning.text()), content])
}

fn body_lines<'a>(f: &Formatter<'a>, beginning: Node<'a>, body: Node<'a>) -> Doc {
    let text = body.text();
    let end = body.children().last().map_or(body.end(), Node::start);
    let end = body.start()
        + text[..end - body.start()]
            .trim_end_matches([' ', '\t'])
            .len();
    let terminator = body.source()[end..body.end()].trim_start();
    if !beginning.text().starts_with("<<~") && !beginning.text().starts_with("<<-") {
        return f.docs.source(body.range(), false);
    }
    let last = f.concat([f.hard_line(), f.text(terminator)]);
    let lines = beginning
        .text()
        .starts_with("<<~")
        .then(|| content_lines(body, end))
        .flatten();
    let Some(lines) = lines else {
        // The last line break is that of the terminator.
        let content = body.source()[body.start()..end].strip_suffix('\n');
        let end = body.start() + content.map_or(0, str::len);
        let kept = if end > body.start() {
            f.docs.source(body.start()..end, false)
        } else {
            f.empty()
        };
        return f.concat([kept, last]);
    };
    let mut parts = Vec::new();
    for (start, end) in lines {
        parts.push(f.hard_line());
        if start < end {
            parts.push(f.docs.source(start..end, false));
        }
    }
    f.concat([f.indent(f.concat(parts)), last])
}

/// The lines of the content of `body`, which ends at `end`, without the indentation that `<<~`
/// removes, or `None` if they have to stay where they are.
fn content_lines(body: Node, end: usize) -> Option<Vec<(usize, usize)>> {
    let source = body.source();
    let content = &source[body.start()..end];
    let is_multiline = |child: Node| child.kind() == "interpolation" && child.text().contains('\n');
    if content.contains('\t') || content.contains("\\\n") || body.children().any(is_multiline) {
        return None;
    }
    let mut lines = Vec::new();
    let mut start = body.start() + 1;
    for line in content.get(1..)?.split_inclusive('\n') {
        lines.push((start, start + line.trim_end_matches('\n').len()));
        start += line.len();
    }
    let indentation = |&(start, end): &(usize, usize)| {
        let line = &source[start..end];
        let text = line.trim_start_matches(' ');
        (!text.is_empty()).then_some(line.len() - text.len())
    };
    let shared = lines.iter().filter_map(indentation).min().unwrap_or(0);
    for (start, end) in &mut lines {
        *start = (*start + shared).min(*end);
    }
    Some(lines)
}

/// What the heredoc means: its name and its content without the indentation that `<<~` removes.
pub fn value(beginning: Node) -> String {
    let mut value = beginning.text().to_owned();
    let Some(body) = body(beginning) else {
        return value;
    };
    let end = body.children().last().map_or(body.end(), Node::start);
    let source = body.source();
    let content = &source[body.start()..end];
    let end = body.start() + content.trim_end_matches([' ', '\t']).len();
    let lines = value
        .starts_with("<<~")
        .then(|| content_lines(body, end))
        .flatten();
    match lines {
        Some(lines) => {
            for (start, end) in lines {
                value.push('\n');
                value.push_str(&source[start..end]);
            }
        }
        None => value.push_str(&source[body.start()..end]),
    }
    value
}

/// The bodies of the heredocs that `node` names and whose text comes after `node`.
pub fn bodies_after<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let nodes = (node.index()..node.subtree_end()).map(|index| node.at_index(index));
    let bodies = nodes
        .filter(|node| node.kind() == "heredoc_beginning")
        .filter_map(body)
        .filter(|body| body.start() >= node.end())
        .map(|body| f.after_line(f.docs.source(body.range(), false)));
    f.concat_iter(bodies)
}
