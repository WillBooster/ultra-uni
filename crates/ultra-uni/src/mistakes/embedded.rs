//! Code inside markup: scripts and style sheets of HTML and Vue, scriptlets of JSP, and the HTML
//! around JSP and PHP code.

use std::collections::HashSet;

use tree_sitter::Node;

use super::{File, Mistake, check_code, unicode};
use crate::formatter::embedded_language;
use crate::js;
use crate::tree::walk;

pub fn check(file: File, mistakes: &mut Vec<Mistake>) {
    match file.language {
        "html" | "vue" => check_elements(file, mistakes),
        "jsp" => {
            check_scriptlets(file, mistakes);
            check_markup(file, "content", mistakes);
        }
        "php" => check_markup(file, "text", mistakes),
        _ => {}
    }
}

fn check_elements(file: File, mistakes: &mut Vec<Mistake>) {
    walk(file.root, |node, _| {
        if !matches!(node.kind(), "script_element" | "style_element") {
            return true;
        }
        if let (Some(open), Some(body)) = (node.named_child(0), node.named_child(1))
            && body.kind() == "raw_text"
            && let Some(language) = embedded_language(file.source, node, open)
        {
            // The rules for text do not fit the code in it.
            mistakes.retain(|mistake| !body.byte_range().contains(&mistake.range.start));
            check_part(file, language, body, mistakes);
        }
        false
    });
}

/// Checks `node`, which holds code of another language.
fn check_part(file: File, language: &str, node: Node, mistakes: &mut Vec<Mistake>) {
    let Some(text) = file.source.get(node.byte_range()) else {
        return;
    };
    let mut found = Vec::new();
    if let Some(tree) = crate::parse::custom_syntax(language, text) {
        found = super::check_custom(language, &tree);
    } else if let Ok((_, Some(tree))) = crate::parse::parse(language, text) {
        found = super::check(language, text, text, Some(&tree));
        if js::supports(language) {
            let disables = js::suppressions(text, tree.root_node());
            found.retain(|mistake| !disables(mistake.rule, mistake.range.start));
        }
    }
    let start = node.start_byte();
    mistakes.extend(found.into_iter().map(|mistake| Mistake {
        range: mistake.range.start + start..mistake.range.end + start,
        ..mistake
    }));
}

/// Checks the HTML comments in the nodes of `kind`, which hold markup.
fn check_markup(file: File, kind: &str, mistakes: &mut Vec<Mistake>) {
    let mut found = Vec::new();
    let mut end = 0;
    for (at, _) in file.code.match_indices("<!--") {
        if at >= end
            && let Some(node) = file.root.descendant_for_byte_range(at, at)
            && node.kind() == kind
        {
            end = node.end_byte();
            check_part(file, "html", node, &mut found);
        }
    }
    found.retain(|mistake| !unicode::RULES.contains(&mistake.rule));
    check_controls(file, kind, mistakes);
    mistakes.append(&mut found);
}

/// Checks the control characters in the markup of a page. The check of the whole file takes a piece
/// of markup for one run of text, so it accepts a pair of controls around tags or scripts.
fn check_controls(file: File, kind: &str, mistakes: &mut Vec<Mistake>) {
    if !file.source.contains(unicode::is_control) {
        return;
    }
    // One document, because a pair can enclose server code, whose output it isolates.
    let mut markup = String::new();
    walk(file.root, |node, _| {
        if node.kind() != kind {
            return true;
        }
        let gap = markup.len()..node.start_byte();
        hide(&mut markup, &file.source[gap]);
        markup.push_str(&file.source[node.byte_range()]);
        false
    });
    let Ok((_, Some(tree))) = crate::parse::parse("html", &markup) else {
        return;
    };
    let line_ends: Vec<usize> = markup.match_indices('\n').map(|(at, _)| at).collect();
    let line = |mistake: &Mistake| line_ends.partition_point(|&end| end < mistake.range.start);
    let is_control = |mistake: &Mistake| mistake.rule == unicode::BIDIRECTIONAL;
    let mut reported: HashSet<usize> = mistakes
        .iter()
        .filter(|it| is_control(it))
        .map(line)
        .collect();
    let mut found = super::check("html", &markup, &markup, Some(&tree));
    found.retain(|mistake| is_control(mistake) && reported.insert(line(mistake)));
    mistakes.append(&mut found);
}

/// Checks the Java code of a page: its statements, joined so that a block can span several
/// scriptlets, and its declarations `<%! … %>`, which are members of the class.
fn check_scriptlets(file: File, mistakes: &mut Vec<Mistake>) {
    let mut statements = String::new();
    let mut declarations = String::new();
    walk(file.root, |node, _| {
        if node.kind() != "directive" {
            return true;
        }
        let Some(body) = node.named_child(0).filter(|it| it.kind() == "code") else {
            return false;
        };
        let text = file.text(body);
        let (code, text, start) = match text.strip_prefix('!') {
            Some(text) => (&mut declarations, text, body.start_byte() + 1),
            None => (&mut statements, text, body.start_byte()),
        };
        // `<%@ page %>` is no Java code.
        if !text.starts_with('@') {
            let gap = code.len()..start;
            hide(code, &file.code[gap]);
            code.push_str(text);
        }
        false
    });
    for code in [statements, declarations] {
        if let Ok((_, Some(tree))) = crate::parse::parse("java", &code) {
            let scriptlets = File {
                language: "java",
                // The markup between two scriptlets can be what a handler outputs.
                source: file.source,
                code: &code,
                root: tree.root_node(),
            };
            check_code(scriptlets, mistakes);
        }
    }
}

/// Appends spaces for every byte of `text` except the line breaks.
fn hide(code: &mut String, text: &str) {
    code.extend(
        text.bytes()
            .map(|byte| if byte == b'\n' { '\n' } else { ' ' }),
    );
}
