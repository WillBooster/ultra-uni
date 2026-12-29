//! Verify coverage by the positions of the tokens in the normalized program, so an
//! optional comma or pair of parentheses does not change the count.

use std::ops::Range;

use crate::{
    formatter::{LanguageFormatter, Preserved, verify},
    syntax::{Node, SyntaxTree},
};

const BREAKS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

struct Coverage {
    tokens: Range<usize>,
    empty: bool,
    owner: usize,
    last: usize,
}

pub(super) fn changed_coverage(
    language: &dyn LanguageFormatter,
    before: &SyntaxTree,
    after: &SyntaxTree,
    target: fn(Node) -> Option<bool>,
) -> Vec<Preserved> {
    let mut keep = Vec::new();
    for (original, printed) in
        coverage(language, before, target).zip(coverage(language, after, target))
    {
        if original.tokens != printed.tokens || original.empty != printed.empty {
            let node = enclosing_statement(before.node(original.owner));
            let last = before.node(original.last);
            let body = last.parent().filter(|body| {
                last.kind() == "{"
                    && matches!(
                        body.kind(),
                        "statement_block" | "class_body" | "switch_body" | "interface_body" | "compound_statement" | "declaration_list" | "switch_block"
                    )
                    && body.index() > node.index()
                    // A nested callback on a continuation line has the source's indentation,
                    // while its body would have the indentation of the outer statement.
                    && (body.end() == node.end()
                        || !before.source[node.start()..body.start()].contains('\n'))
                    && (body.code_children().next().is_some()
                        || last.next_sibling().is_some_and(|next| {
                            before.source[last.end()..next.start()].contains('\n')
                        }))
            });
            keep.push(Preserved {
                node: node.index(),
                body: body
                    .or_else(|| body_after_signature(node, last))
                    .map(Node::index),
            });
        }
    }
    keep.sort_unstable();
    keep.dedup_by_key(|part| part.node);
    keep
}

fn body_after_signature<'a>(mut node: Node<'a>, last: Node<'a>) -> Option<Node<'a>> {
    while matches!(
        node.kind(),
        "export_statement"
            | "lexical_declaration"
            | "variable_declaration"
            | "variable_declarator"
            | "field_definition"
    ) {
        node = node.code_children().last()?;
    }
    node.field("parameters")?;
    let body = node.field("body")?;
    (body.kind() == "statement_block" && body.start() >= last.end()).then_some(body)
}

fn coverage<'t>(
    language: &dyn LanguageFormatter,
    tree: &'t SyntaxTree<'t>,
    target: fn(Node) -> Option<bool>,
) -> impl Iterator<Item = Coverage> {
    let mut lines = code_lines(language, tree).peekable();
    let mut current = lines.next();
    let mut breaks = tree.source.match_indices(BREAKS).peekable();
    let mut row = 0;
    tree.nodes()
        .filter(|&node| language.is_comment(node))
        .filter_map(move |comment| {
            let next = target(comment)?;
            while breaks.next_if(|(at, _)| *at < comment.end()).is_some() {
                row += 1;
            }
            let target = row + usize::from(next);
            while current.as_ref().is_some_and(|line| line.0 < row) {
                current = lines.next();
            }
            let code = match &current {
                Some((number, _, _, _)) if *number < target => lines.peek(),
                other => other.as_ref(),
            };
            // A comment can itself be followed by other directives. Preserve both
            // the absence of code on the target line and the next line with code.
            let (tokens, owner, last, empty) = match code {
                Some((number, tokens, owner, last)) if next || *number == target => {
                    (tokens.clone(), *owner, *last, *number != target)
                }
                _ => (0..0, comment.index(), comment.index(), true),
            };
            Some(Coverage {
                tokens,
                owner,
                last,
                empty,
            })
        })
}

fn code_lines<'t>(
    language: &dyn LanguageFormatter,
    tree: &'t SyntaxTree<'t>,
) -> impl Iterator<Item = (usize, Range<usize>, usize, usize)> {
    let mut tokens = positions(language, tree).peekable();
    let mut position = 0;
    tree.source
        .match_indices(BREAKS)
        .map(|(index, _)| index)
        .chain([tree.source.len()])
        .enumerate()
        .filter_map(move |(number, end)| {
            let first = position;
            let (_, mut owner) = tokens.next_if(|(at, _)| *at < end)?;
            let mut last = owner.index();
            position += 1;
            while let Some((_, token)) = tokens.next_if(|(at, _)| *at < end) {
                last = token.index();
                position += 1;
                while owner.subtree_end() <= token.index() {
                    owner = owner.parent()?;
                }
            }
            Some((number, first..position, owner.index(), last))
        })
}

/// The program comparison checks all JSX text at the enclosing element. Its
/// non-whitespace characters can move between lines independently of the tags.
fn positions<'t>(
    language: &dyn LanguageFormatter,
    tree: &'t SyntaxTree<'t>,
) -> impl Iterator<Item = (usize, Node<'t>)> {
    let mut verified = verify::tokens(language, tree).peekable();
    tree.nodes().flat_map(move |node| {
        let code = verified
            .next_if(|next| next.index() == node.index())
            .map(Node::start);
        let text = match node.kind() {
            "jsx_text" | "html_character_reference" => node.text(),
            _ => "",
        };
        let positions = text
            .match_indices(|c: char| !c.is_whitespace())
            .map(move |(index, _)| node.start() + index);
        code.into_iter().chain(positions).map(move |at| (at, node))
    })
}

fn enclosing_statement(mut node: Node) -> Node {
    while let Some(parent) = node.parent() {
        if node.kind() == "jsx_element" {
            return if parent.kind() == "parenthesized_expression" {
                parent
            } else {
                node
            };
        }
        if parent.kind() == "jsx_element"
            && matches!(node.kind(), "jsx_expression" | "jsx_self_closing_element")
        {
            return node;
        }
        if node.is_named()
            && matches!(
                parent.kind(),
                "program"
                    | "document"
                    | "selection_set"
                    | "fields_definition"
                    | "enum_values_definition"
                    | "input_fields_definition"
                    | "statement_block"
                    | "class_body"
                    | "object"
                    | "object_type"
                    | "interface_body"
                    | "switch_case"
                    | "switch_default"
                    | "compound_statement"
                    | "declaration_list"
                    | "switch_block"
                    | "case_statement"
                    | "default_statement"
            )
        {
            break;
        }
        node = parent;
    }
    node
}
