//! The code between `@formatter:off` and `@formatter:on`, which stays as written.

use super::LanguageFormatter;
use crate::syntax::Node;

/// Code that a pair of markers excludes from formatting.
pub(super) struct Region<'t> {
    opening: Node<'t>,
    start: usize,
    end: usize,
}

impl Region<'_> {
    pub fn contains_start(&self, node: Node) -> bool {
        (self.start..self.end).contains(&node.start())
    }

    pub fn touches(&self, node: Node) -> bool {
        self.start < node.end() && node.start() < self.end
    }

    /// Whether the code between two nodes is a part of it.
    pub fn joins(&self, before: Node, after: Node) -> bool {
        self.start < before.end() && after.start() < self.end
    }

    /// Whether a part of `node` with lines of its own, some of which can then have the usual
    /// layout, has all of it.
    pub fn is_in_block(&self, language: &dyn LanguageFormatter, node: Node) -> bool {
        std::iter::successors(self.opening.parent(), |outer| outer.parent())
            .take_while(|outer| outer.index() >= node.index())
            .any(|outer| self.end <= outer.end() && language.has_lines(outer))
    }
}

/// The regions between the markers in `comments`. One without a closing marker has the rest of the
/// file, but not the brackets of the blocks that end there.
pub(super) fn regions<'t>(
    language: &dyn LanguageFormatter,
    comments: &[Node<'t>],
) -> Vec<Region<'t>> {
    let mut regions = Vec::new();
    let mut opening: Option<Node> = None;
    for &comment in comments {
        match (marker(comment.text()), opening) {
            (Some("off"), None) => opening = Some(comment),
            (Some("on"), Some(start)) => {
                regions.push(Region {
                    opening: start,
                    start: start.start(),
                    end: comment.start(),
                });
                opening = None;
            }
            _ => {}
        }
    }
    if let Some(opening) = opening {
        let blocks = std::iter::successors(opening.parent(), |outer| outer.parent());
        let outermost = blocks
            .filter(|block| block.parent().is_some() && language.has_lines(*block))
            .last();
        let start = opening.start();
        let end = outermost.map_or(usize::MAX, |block| block.end() - 1);
        regions.push(Region {
            opening,
            start,
            end,
        });
        if outermost.is_some() {
            regions.push(Region {
                opening,
                start: end + 1,
                end: usize::MAX,
            });
        }
    }
    regions
}

/// `off` or `on` if the comment starts with a marker. Documentation can quote markers.
fn marker(comment: &str) -> Option<&str> {
    let text = comment.trim_start_matches(['/', '*', ' ', '\t']);
    let marker = text.strip_prefix("@formatter:")?;
    let end = marker
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(marker.len());
    (!comment.starts_with("/**")).then_some(&marker[..end])
}
