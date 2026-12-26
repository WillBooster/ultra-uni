//! Lays out Go.
//!
//! Aim for output that `gofmt` leaves unchanged. A misplaced `//go:build` after the package
//! clause stays there even when `gofmt` would move it up and change which builds select the file.
//!
//! `gofmt` takes the line breaks from the source, and lays out what is between them. The printer
//! here does the same: `statements.rs`, `declarations.rs`, and `expressions.rs` say which spaces are between the
//! tokens, `output.rs` puts the comments between them, and `columns.rs` aligns the lines. Whatever
//! the source leaves open is decided before that by changing where its lines start (`lines.rs`):
//! `blanks.rs` does so for blank lines and short functions, and `width.rs` for long lines. The
//! result is then the layout of code that was written that way, which is stable.

mod blanks;
mod columns;
mod comments;
mod constraints;
mod declarations;
mod docs;
mod expressions;
mod imports;
mod lines;
mod output;
mod statements;
mod tree;
mod verify;
mod width;

use self::{
    comments::Comments,
    lines::Lines,
    output::{File, Output, Printer},
};
use super::Rejection;
use crate::syntax::SyntaxTree;

// Go layout takes 82 MiB for a 349,138-node file and 151 MiB for one with 645,227 nodes.
// Leave room in a 128 MiB Worker for input, output and the caller.
pub const WASM_NODE_LIMIT: usize = 380_000;

/// Lines break from the outside in, one level each time.
const WIDTH_PASSES: usize = 40;

/// Some comments need a second pass to find their place.
const STABLE_PASSES: usize = 5;

/// Runs a check on the tree of a text.
pub type Reparse<'a> =
    &'a dyn Fn(&str, &mut dyn FnMut(&SyntaxTree) -> Result<(), Rejection>) -> Result<(), Rejection>;

pub fn format(tree: &SyntaxTree, reparse: Reparse) -> Result<String, Rejection> {
    if !tree.is_formattable() {
        return Err(Rejection::SyntaxError);
    }
    let mut text = lay_out(tree)?;
    if text == tree.source {
        let Some(sorted) = imports::sort(tree) else {
            return Ok(text);
        };
        text = sorted;
    }
    for _ in 0..STABLE_PASSES {
        let mut next = None;
        reparse(&text, &mut |after| {
            if !after.is_formattable() || !verify::is_same_code(tree, after) {
                return Err(Rejection::CodeChanged);
            }
            if !verify::has_same_comments(tree, after) {
                return Err(Rejection::CommentsChanged);
            }
            next = match imports::sort(after) {
                Some(sorted) => Some(sorted),
                None => Some(lay_out(after)?),
            };
            Ok(())
        })?;
        let next = next.expect("the check ran");
        if next == text {
            return Ok(text);
        }
        text = next;
    }
    Err(Rejection::Unstable)
}

pub fn lay_out(tree: &SyntaxTree) -> Result<String, Rejection> {
    let mut lines = Lines::new(tree.source);
    blanks::normalize(tree, &mut lines);
    for _ in 0..WIDTH_PASSES {
        let (output, used_lines) = print(tree, lines)?;
        lines = used_lines;
        let breaks = width::find_breaks(tree, &lines, &output.text, &output.starts);
        if !lines.break_at(breaks) {
            return Ok(if output.constraints.is_empty() {
                output.text
            } else {
                constraints::move_to_top(&output.text, &output.constraints)
            });
        }
    }
    Err(Rejection::Unstable)
}

fn print(tree: &SyntaxTree, lines: Lines) -> Result<(Output, Lines), Rejection> {
    let file = File {
        source: tree.source,
        comments: Comments::collect(tree, &lines),
        lines,
        sizes: Default::default(),
    };
    let mut printer = Printer::new(&file, false);
    printer.file(tree.root());
    if printer.is_too_deep {
        return Err(Rejection::TooDeep);
    }
    let output = printer.finish().ok_or(Rejection::TooLarge)?;
    Ok((output, file.lines))
}
