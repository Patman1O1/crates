// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    iter::FusedIterator,
    ops::{Range, RangeBounds},
    ptr,
};
use std::alloc::{Allocator, Global};

use crate::{Vec, check_range};

// ── `struct ExtractIf<'_, T, F, A>` ─────────────────────────────────────────
/// An iterator that removes the values a closure selects, returned by
/// [`Vec::extract_if`].
///
/// Values that weren't visited when it is dropped stay in the vector.
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct ExtractIf<'a, T, F, A: Allocator = Global> {
    vec: &'a mut Vec<T, A>,
    /// The next value to visit, and the end of the range.
    index: usize,
    end: usize,
    /// How many values were removed so far.
    removed: usize,
    /// The length before anything was removed.
    old_len: usize,
    filter: F,
}

impl<'a, T, F, A: Allocator> ExtractIf<'a, T, F, A> {
    #[track_caller]
    pub(crate) fn new<R: RangeBounds<usize>>(vec: &'a mut Vec<T, A>, filter: F, range: R) -> Self {
        let old_len = vec.len;
        let Range { start, end } = check_range(range, old_len);
        // Leaking the iterator must not expose moved-out values.
        vec.len = 0;
        Self { vec, index: start, end, removed: 0, old_len, filter }
    }
}

impl<T, F: FnMut(&mut T) -> bool, A: Allocator> Iterator for ExtractIf<'_, T, F, A> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        while self.index < self.end {
            // SAFETY: values from `index` on are initialized, and the slot
            // `removed` places before is free if `removed > 0`.
            unsafe {
                let value = self.vec.as_mut_ptr().add(self.index);
                let extract = (self.filter)(&mut *value);
                self.index += 1;
                if extract {
                    self.removed += 1;
                    return Some(value.read());
                }
                if self.removed > 0 {
                    ptr::copy_nonoverlapping(value, value.sub(self.removed), 1);
                }
            }
        }
        None
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(self.end - self.index))
    }
}

impl<T, F: FnMut(&mut T) -> bool, A: Allocator> FusedIterator for ExtractIf<'_, T, F, A> {}

impl<T, F, A: Allocator> Drop for ExtractIf<'_, T, F, A> {
    fn drop(&mut self) {
        // SAFETY: closes the gap, after which `old_len - removed` values are
        // initialized.
        unsafe {
            if self.removed > 0 {
                let value = self.vec.as_mut_ptr().add(self.index);
                ptr::copy(value, value.sub(self.removed), self.old_len - self.index);
            }
            self.vec.len = self.old_len - self.removed;
        }
    }
}

impl<T: Debug, F, A: Allocator> Debug for ExtractIf<'_, T, F, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtractIf")
            .field("remaining", &(self.end - self.index))
            .finish_non_exhaustive()
    }
}
