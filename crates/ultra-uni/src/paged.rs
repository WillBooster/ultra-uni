//! Syntax nodes and document parts can each occupy tens of MiB. Growing a
//! contiguous allocation can require a second copy to coexist with the first.
//! In WebAssembly the extra pages then stay with the instance across files.

use std::ops::{Index, IndexMut};

const PAGE: usize = 2048;

pub struct Paged<T> {
    pages: Vec<Vec<T>>,
    len: usize,
}

impl<T> Default for Paged<T> {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            len: 0,
        }
    }
}

impl<T> Paged<T> {
    pub fn push(&mut self, item: T) {
        if self.len.is_multiple_of(PAGE) {
            let capacity = if self.len == 0 { 16 } else { PAGE };
            self.pages.push(Vec::with_capacity(capacity));
        }
        self.pages.last_mut().expect("a page is open").push(item);
        self.len += 1;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.pages.iter().flatten()
    }

    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.pages.last_mut()?.last_mut()
    }

    pub fn partition_point(&self, before: impl Fn(&T) -> bool) -> usize {
        let index = self
            .pages
            .partition_point(|page| before(page.last().expect("pages are nonempty")));
        self.pages
            .get(index)
            .map_or(self.len, |page| index * PAGE + page.partition_point(before))
    }
}

impl<T> Index<usize> for Paged<T> {
    type Output = T;

    fn index(&self, index: usize) -> &T {
        &self.pages[index / PAGE][index % PAGE]
    }
}

impl<T> IndexMut<usize> for Paged<T> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        &mut self.pages[index / PAGE][index % PAGE]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_first_equal_key_across_pages() {
        let mut keys = Paged::default();
        let expected: Vec<_> = (0..PAGE * 2 + 7).map(|i| i / 3).collect();
        for &key in &expected {
            keys.push(key);
        }
        for &offset in &[0, PAGE - 1, PAGE, PAGE * 2, expected.len() - 1] {
            let key = expected[offset];
            assert_eq!(keys[offset], key);
            assert_eq!(
                keys.partition_point(|&v| v < key),
                expected.partition_point(|&v| v < key)
            );
        }
        assert_eq!(keys.partition_point(|_| true), expected.len());
    }
}
