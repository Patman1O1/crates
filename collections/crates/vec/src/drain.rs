// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    iter::FusedIterator,
    mem,
    ops::{Range, RangeBounds},
    ptr::{self, NonNull},
    slice,
};
use std::alloc::{Allocator, Global};

use crate::{Vec, check_range};

// ── `struct Drain<'_, T, A>` ────────────────────────────────────────────────
/// An iterator that removes a range of values, returned by [`Vec::drain`].
pub struct Drain<'a, T, A: Allocator = Global> {
    /// The values that haven't been yielded yet.
    iter: slice::Iter<'a, T>,
    /// Where the values after the range start, and how many there are.
    pub(crate) tail_start: usize,
    pub(crate) tail_len: usize,
    /// The vector, whose length ends where the range starts.
    pub(crate) vec: NonNull<Vec<T, A>>,
}

// SAFETY: a `Drain` acts like a `&mut Vec<T, A>`.
unsafe impl<T: Sync, A: Allocator + Sync> Sync for Drain<'_, T, A> {}
// SAFETY: as above.
unsafe impl<T: Send, A: Allocator + Send> Send for Drain<'_, T, A> {}

impl<'a, T, A: Allocator> Drain<'a, T, A> {
    #[inline]
    #[track_caller]
    pub(crate) fn new<R: RangeBounds<usize>>(vec: &'a mut Vec<T, A>, range: R) -> Self {
        let len = vec.len;
        let Range { start, end } = check_range(range, len);
        // SAFETY: the range is in bounds. Shortening the vector first makes
        // leaking the `Drain` safe.
        unsafe {
            vec.len = start;
            let values = slice::from_raw_parts(vec.as_ptr().add(start), end - start);
            Self {
                iter: values.iter(),
                tail_start: end,
                tail_len: len - end,
                vec: NonNull::from(vec),
            }
        }
    }

    /// The values that haven't been yielded yet.
    #[inline]
    #[must_use]
    pub fn as_slice(&self) -> &[T] {
        self.iter.as_slice()
    }

    /// Drops the values that haven't been yielded yet.
    #[inline]
    pub(crate) fn drop_rest(&mut self) {
        let rest = mem::take(&mut self.iter);
        if mem::needs_drop::<T>() && rest.len() > 0 {
            // SAFETY: the values are initialized and were just forgotten. The
            // pointer is derived from the vector's, which allows writes.
            unsafe {
                let start = rest.as_slice().as_ptr();
                let ptr = self.vec.as_ref().buf.ptr();
                let ptr = if size_of::<T>() == 0 {
                    ptr
                } else {
                    ptr.add(start.offset_from_unsigned(ptr))
                };
                ptr::slice_from_raw_parts_mut(ptr, rest.len()).drop_in_place();
            }
        }
    }
}

impl<T, A: Allocator> Drop for Drain<'_, T, A> {
    #[inline]
    fn drop(&mut self) {
        /// Moves the tail back, even if a destructor panics.
        struct MoveTail<'b, 'a, T, A: Allocator>(&'b mut Drain<'a, T, A>);

        impl<T, A: Allocator> Drop for MoveTail<'_, '_, T, A> {
            #[inline]
            fn drop(&mut self) {
                let Drain { tail_start, tail_len, .. } = *self.0;
                if tail_len == 0 {
                    return;
                }
                // SAFETY: the tail is initialized, and everything between
                // `len` and `tail_start` has been moved out.
                unsafe {
                    let vec = self.0.vec.as_mut();
                    if vec.len != tail_start {
                        let ptr = vec.as_mut_ptr();
                        ptr::copy(ptr.add(tail_start), ptr.add(vec.len), tail_len);
                    }
                    vec.len += tail_len;
                }
            }
        }

        MoveTail(self).0.drop_rest();
    }
}

// ── Iteration ───────────────────────────────────────────────────────────────
impl<T, A: Allocator> Iterator for Drain<'_, T, A> {
    type Item = T;

    #[inline]
    fn next(&mut self) -> Option<T> {
        // SAFETY: every value is yielded once and never dropped in place.
        self.iter.next().map(|value| unsafe { ptr::read(value) })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.iter.size_hint()
    }
}

impl<T, A: Allocator> DoubleEndedIterator for Drain<'_, T, A> {
    #[inline]
    fn next_back(&mut self) -> Option<T> {
        // SAFETY: as in `next`.
        self.iter.next_back().map(|value| unsafe { ptr::read(value) })
    }
}

impl<T, A: Allocator> ExactSizeIterator for Drain<'_, T, A> {}

impl<T, A: Allocator> FusedIterator for Drain<'_, T, A> {}

// ── Other traits ────────────────────────────────────────────────────────────
impl<T, A: Allocator> AsRef<[T]> for Drain<'_, T, A> {
    fn as_ref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T: Debug, A: Allocator> Debug for Drain<'_, T, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Drain").field(&self.as_slice()).finish()
    }
}
