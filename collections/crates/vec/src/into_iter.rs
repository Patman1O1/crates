// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    iter::FusedIterator,
    mem::{self, ManuallyDrop},
    ptr::{self, NonNull},
    slice,
};
use std::alloc::{Allocator, Global};

use crate::{Vec, raw::RawBuf};

// ── `struct IntoIter<T, A>` ─────────────────────────────────────────────────
/// An iterator that owns its values, returned by [`Vec::into_iter`].
pub struct IntoIter<T, A: Allocator = Global> {
    /// Frees the allocation, after the remaining values were dropped.
    buf: RawBuf<T, A>,
    /// The first remaining value.
    start: NonNull<T>,
    /// One past the last remaining value. For zero-sized types this is
    /// `start` plus the number of values in *bytes*.
    end: *const T,
}

// SAFETY: an `IntoIter` owns its values, like a `Vec`.
unsafe impl<T: Send, A: Allocator + Send> Send for IntoIter<T, A> {}
// SAFETY: as above.
unsafe impl<T: Sync, A: Allocator + Sync> Sync for IntoIter<T, A> {}

impl<T, A: Allocator> IntoIter<T, A> {
    const IS_ZST: bool = size_of::<T>() == 0;

    #[inline]
    pub(crate) fn new(vec: Vec<T, A>) -> Self {
        let vec = ManuallyDrop::new(vec);
        let start = vec.buf.non_null();
        let end = if Self::IS_ZST {
            start.as_ptr().wrapping_byte_add(vec.len)
        } else {
            // SAFETY: the buffer holds at least `len` values.
            unsafe { start.as_ptr().add(vec.len) }
        };
        // SAFETY: `vec` is never used or dropped again.
        Self { buf: unsafe { ptr::read(&vec.buf) }, start, end }
    }

    #[inline]
    fn remaining(&self) -> usize {
        if Self::IS_ZST {
            self.end.addr().wrapping_sub(self.start.as_ptr().addr())
        } else {
            // SAFETY: both point into the buffer, and `start <= end`.
            unsafe { self.end.offset_from_unsigned(self.start.as_ptr()) }
        }
    }

    /// The remaining values.
    #[inline]
    pub fn as_slice(&self) -> &[T] {
        // SAFETY: the remaining values are initialized.
        unsafe { slice::from_raw_parts(self.start.as_ptr(), self.remaining()) }
    }

    /// The remaining values, mutably.
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: the remaining values are initialized and owned by `self`.
        unsafe { slice::from_raw_parts_mut(self.start.as_ptr(), self.remaining()) }
    }
}

impl<T, A: Allocator> Drop for IntoIter<T, A> {
    #[inline]
    fn drop(&mut self) {
        if mem::needs_drop::<T>() {
            // SAFETY: the remaining values are initialized. The field `buf`
            // is dropped afterwards, even if this panics.
            unsafe { ptr::drop_in_place(self.as_mut_slice()) };
        }
    }
}

// ── Iteration ───────────────────────────────────────────────────────────────
impl<T, A: Allocator> Iterator for IntoIter<T, A> {
    type Item = T;

    #[inline]
    fn next(&mut self) -> Option<T> {
        if self.start.as_ptr().cast_const() == self.end {
            return None;
        }
        // SAFETY: `start` points at an initialized value.
        unsafe {
            let value = self.start;
            if Self::IS_ZST {
                self.end = self.end.wrapping_byte_sub(1);
            } else {
                self.start = value.add(1);
            }
            Some(value.read())
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.remaining();
        (len, Some(len))
    }

    #[inline]
    fn count(self) -> usize {
        self.remaining()
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<T> {
        let skipped = n.min(self.remaining());
        let first = self.start.as_ptr();
        if Self::IS_ZST {
            self.end = self.end.wrapping_byte_sub(skipped);
        } else {
            // SAFETY: at least `skipped` values remain.
            self.start = unsafe { self.start.add(skipped) };
        }
        // SAFETY: these values are initialized and were just forgotten.
        unsafe { ptr::slice_from_raw_parts_mut(first, skipped).drop_in_place() };
        self.next()
    }
}

impl<T, A: Allocator> DoubleEndedIterator for IntoIter<T, A> {
    #[inline]
    fn next_back(&mut self) -> Option<T> {
        if self.start.as_ptr().cast_const() == self.end {
            return None;
        }
        // SAFETY: `end` is one past an initialized value.
        unsafe {
            if Self::IS_ZST {
                self.end = self.end.wrapping_byte_sub(1);
                Some(self.start.read())
            } else {
                self.end = self.end.sub(1);
                Some(self.end.read())
            }
        }
    }
}

impl<T, A: Allocator> ExactSizeIterator for IntoIter<T, A> {}

impl<T, A: Allocator> FusedIterator for IntoIter<T, A> {}

// ── Other traits ────────────────────────────────────────────────────────────
impl<T, A: Allocator> AsRef<[T]> for IntoIter<T, A> {
    fn as_ref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T: Clone, A: Allocator + Clone> Clone for IntoIter<T, A> {
    fn clone(&self) -> Self {
        let mut vec = Vec::with_capacity_in(self.remaining(), self.buf.allocator().clone());
        vec.extend_from_slice(self.as_slice());
        vec.into_iter()
    }
}

impl<T, A: Allocator + Default> Default for IntoIter<T, A> {
    fn default() -> Self {
        Vec::new_in(A::default()).into_iter()
    }
}

impl<T: Debug, A: Allocator> Debug for IntoIter<T, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("IntoIter").field(&self.as_slice()).finish()
    }
}
