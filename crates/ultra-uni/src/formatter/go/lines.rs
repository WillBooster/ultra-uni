//! The lines that the source counts as having.
//!
//! The layout takes its line breaks from the source, so changing where a line starts here changes
//! where the output breaks, and the result is laid out as if it had been written that way.

pub struct Lines {
    /// Where the lines start after the changes.
    starts: Vec<u32>,
    /// Where the lines of the text start, which columns count from.
    written: Vec<u32>,
}

impl Lines {
    pub fn new(source: &str) -> Self {
        let breaks = source.match_indices('\n').map(|(at, _)| at as u32 + 1);
        let starts: Vec<u32> = std::iter::once(0).chain(breaks).collect();
        Self {
            written: starts.clone(),
            starts,
        }
    }

    pub fn line(&self, offset: usize) -> i32 {
        self.starts
            .partition_point(|&start| start as usize <= offset) as i32
    }

    /// Counted from 1.
    pub fn column(&self, offset: usize) -> usize {
        let index = self
            .written
            .partition_point(|&start| start as usize <= offset);
        offset + 1 - self.written[index - 1] as usize
    }

    /// Starts a line at each of `offsets`.
    /// Returns whether a line starts that did not start before.
    pub fn break_at(&mut self, offsets: impl IntoIterator<Item = usize>) -> bool {
        let count = self.starts.len();
        self.starts.extend(offsets.into_iter().map(|at| at as u32));
        self.starts.sort_unstable();
        self.starts.dedup();
        self.starts.len() > count
    }

    /// Removes the lines that start in each of `ranges`, which exclude their ends. The ranges are
    /// sorted and do not overlap.
    pub fn join(&mut self, ranges: &[std::ops::Range<usize>]) {
        self.starts.retain(|&start| {
            let start = start as usize;
            let index = ranges.partition_point(|range| range.end <= start);
            ranges.get(index).is_none_or(|range| start < range.start)
        });
    }
}
