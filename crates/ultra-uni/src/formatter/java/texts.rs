//! String literals and text blocks.

use super::{
    super::{Doc, Formatter},
    calls::object,
};
use crate::syntax::Node;

const PADDING: [char; 3] = [' ', '\t', '\x0c'];

pub fn string<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some(lines) = text_block_lines(node.text()) else {
        return f.literal(node.text());
    };
    let lines = lines.into_iter().map(|line| {
        if line.is_empty() {
            f.hard_line()
        } else {
            f.concat([f.hard_line(), f.literal(line)])
        }
    });
    let lines = lines.collect::<Vec<_>>();
    let block = f.concat([
        // A comment that waits for the end of the line would go into the text.
        f.line_suffix_boundary(),
        f.hanging_indent(f.concat([f.text("\"\"\""), f.concat(lines)])),
    ]);
    // Its line breaks do not make the code around it take more lines.
    f.conditional_group([block])
}

pub fn is_text_block(node: Node) -> bool {
    node.kind() == "string_literal" && is_text(node)
}

fn is_text(node: Node) -> bool {
    node.text().starts_with("\"\"\"")
}

/// Whether the elements of a list need a line each because one of them holds a text block: behind
/// the end of a text, the start of the next element is hard to see.
pub fn separates(elements: &[Node]) -> bool {
    elements.len() > 1 && elements.iter().any(|element| holds_text_block(*element))
}

pub fn holds_text_block(node: Node) -> bool {
    node.text().contains("\"\"\"")
}

/// Whether `node` is a text block or calls on one.
pub fn starts_with_text_block(node: Node) -> bool {
    is_text(node) && {
        let head = std::iter::successors(Some(node), |node| object(*node)).last();
        head.is_some_and(|head| head.kind() == "string_literal")
    }
}

/// The lines of a text block, which decide its value.
pub fn text_block_value(text: &str) -> Option<String> {
    text_block_lines(text).map(|lines| lines.join("\n"))
}

/// The lines of a text block after its first one without the indentation and the trailing
/// whitespace that the compiler removes, or `None` if `text` is something else or the compiler
/// could see whitespace that is not a plain character. The last line has the closing quotes.
fn text_block_lines(text: &str) -> Option<Vec<&str>> {
    let (_, content) = text
        .strip_prefix("\"\"\"")?
        .split_once('\n')
        .filter(|(first, _)| first.trim_matches(PADDING).is_empty())?;
    // Unicode escapes can stand for whitespace, and an embedded expression is code.
    if content.contains("\\u") || content.contains("\\{") {
        return None;
    }
    let lines: Vec<&str> = content.split('\n').collect();
    let mut indentation = usize::MAX;
    for line in &lines {
        let code = line.trim_start_matches(PADDING);
        if code.starts_with(char::is_whitespace) {
            return None;
        }
        if !code.is_empty() {
            indentation = indentation.min(line.len() - code.len());
        }
    }
    let lines = lines.into_iter().map(|line| {
        line.get(indentation..)
            .unwrap_or("")
            .trim_end_matches(PADDING)
    });
    Some(lines.collect())
}

#[cfg(test)]
mod tests {
    use super::text_block_lines;

    #[test]
    fn text_blocks_lose_only_what_the_compiler_removes() {
        let lines = |text| text_block_lines(text);
        assert_eq!(
            lines("\"\"\" \n\t  a \n \n\t    b\\\n\t  \"\"\""),
            Some(vec!["a", "", "  b\\", "\"\"\""])
        );
        assert_eq!(
            lines("\"\"\"\n    a\n  \"\"\""),
            Some(vec!["  a", "\"\"\""])
        );
        assert_eq!(lines("\"\"\"\n  \\u0020a\"\"\""), None);
        assert_eq!(lines("\"\"\"\n  \u{3000}a\"\"\""), None);
        assert_eq!(lines("\"a\""), None);
    }
}
