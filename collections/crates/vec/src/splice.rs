// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{iter::FusedIterator, ptr};
use std::alloc::{Allocator, Global};

use crate::{Drain, Fill, Vec};

// ── `struct Splice<'_, I, A>` ───────────────────────────────────────────────
/// An iterator that replaces a range of values, returned by [`Vec::splice`].
///
/// The replacement happens when the `Splice` is dropped.
#[derive(Debug)]
pub struct Splice<'a, I: Iterator + 'a, A: Allocator + 'a = Global> {
    pub(crate) drain: Drain<'a, I::Item, A>,
    pub(crate) replace_with: I,
}

impl<I: Iterator, A: Allocator> Drop for Splice<'_, I, A> {
    fn drop(&mut self) {
        self.drain.drop_rest();

        if self.drain.tail_len == 0 {
            // Nothing follows, so the values can just be appended.
            // SAFETY: the vector outlives the `Drain`, which isn't using it.
            unsafe { self.drain.vec.as_mut() }.extend(self.replace_with.by_ref());
            return;
        }

        // Make the gap that the removed values left large enough for as many
        // as there will be at least, and fill it.
        let (lower, _) = self.replace_with.size_hint();
        self.drain.widen(lower);
        if self.drain.fill(&mut self.replace_with) {
            // Collect the rest to learn how many there are.
            let mut rest: Vec<I::Item> = self.replace_with.by_ref().collect();
            if !rest.is_empty() {
                self.drain.widen(rest.len());
                self.drain.fill(&mut rest.drain(..));
            }
        }
        // Dropping the `Drain` moves the tail into place.
    }
}

impl<T, A: Allocator> Drain<'_, T, A> {
    /// Fills the gap between the vector's end and the tail, and returns
    /// whether it is full.
    #[inline]
    fn fill(&mut self, values: &mut impl Iterator<Item = T>) -> bool {
        // SAFETY: the vector outlives the `Drain`.
        let vec = unsafe { self.vec.as_mut() };
        let gap = self.tail_start - vec.len;
        // SAFETY: the end is in bounds.
        let end = unsafe { vec.as_mut_ptr().add(vec.len) };
        let mut fill = Fill { vec, count: 0 };
        while fill.count < gap {
            let Some(value) = values.next() else { return false };
            // SAFETY: the slot is in the gap.
            unsafe { end.add(fill.count).write(value) };
            fill.count += 1;
        }
        true
    }

    /// Moves the tail back if there isn't a gap of `count` values before it.
    fn widen(&mut self, count: usize) {
        // SAFETY: the vector outlives the `Drain`.
        let vec = unsafe { self.vec.as_mut() };
        let gap = self.tail_start - vec.len;
        if count <= gap {
            return;
        }
        let additional = count - gap;
        let used = self.tail_start + self.tail_len;
        if additional > vec.capacity() - used {
            vec.buf.grow(used, additional);
        }
        let start = self.tail_start + additional;
        // SAFETY: there is room for the tail at its new place.
        unsafe {
            let ptr = vec.as_mut_ptr();
            ptr::copy(ptr.add(self.tail_start), ptr.add(start), self.tail_len);
        }
        self.tail_start = start;
    }
}

// ── Iteration ───────────────────────────────────────────────────────────────
impl<I: Iterator, A: Allocator> Iterator for Splice<'_, I, A> {
    type Item = I::Item;

    #[inline]
    fn next(&mut self) -> Option<I::Item> {
        self.drain.next()
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.drain.size_hint()
    }
}

impl<I: Iterator, A: Allocator> DoubleEndedIterator for Splice<'_, I, A> {
    #[inline]
    fn next_back(&mut self) -> Option<I::Item> {
        self.drain.next_back()
    }
}

impl<I: Iterator, A: Allocator> ExactSizeIterator for Splice<'_, I, A> {}

impl<I: Iterator, A: Allocator> FusedIterator for Splice<'_, I, A> {}
