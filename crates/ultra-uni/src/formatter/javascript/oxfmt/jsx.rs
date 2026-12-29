//! Line breaks between adjacent JSX children.

use super::super::jsx::Item;
use crate::formatter::{Doc, Formatter};

pub fn jsx_separator(
    f: &Formatter,
    previous: &Item,
    item: &Item,
    following: &[Item],
    line_breaks: usize,
) -> Doc {
    let is_character = |item: &Item| matches!(item, Item::Word(word) if word.chars().count() == 1);
    let is_closed =
        |item: &Item| matches!(item, Item::Node(it) if it.kind() == "jsx_self_closing_element");
    let soft = match (previous, item) {
        (Item::Word(_), _) if line_breaks > 0 => is_character(previous) && !is_closed(item),
        (_, Item::Word(word)) if line_breaks > 0 => {
            let after = match following {
                [Item::Gap { spaces, .. }, next, ..]
                    if spaces.is_empty() || matches!(next, Item::Word(_)) =>
                {
                    Some(next)
                }
                [Item::Gap { .. }, ..] => None,
                _ => following.first(),
            };
            let starts_text =
                word.chars().all(char::is_alphabetic) && matches!(after, Some(Item::Word(_)));
            is_character(item) && !starts_text && !after.is_some_and(is_closed)
        }
        (Item::Word(_), _) => is_character(previous) || !is_closed(item),
        (_, Item::Word(_)) => is_character(item) || !is_closed(previous),
        _ if line_breaks > 1 => return f.concat([f.hard_line(), f.hard_line()]),
        _ => false,
    };
    if soft { f.soft_line() } else { f.hard_line() }
}
