// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    iter::FusedIterator,
    marker::PhantomData,
    ops::Range,
    ptr::NonNull,
};

use crate::{CircVec, drop_parts};

// ── `struct Drain<'_, T>` ───────────────────────────────────────────────────
/// An iterator that removes a range of values, returned by [`CircVec::drain`].
pub struct Drain<'a, T> {
    /// The ring, whose length ends where the range started.
    ring: NonNull<CircVec<T>>,
    /// The indices that haven't been yielded yet.
    rest: Range<usize>,
    /// The end of the range, and the original length.
    end: usize,
    old_len: usize,
    marker: PhantomData<&'a T>,
}

// SAFETY: a `Drain` acts like a `&mut CircVec<T>`.
unsafe impl<T: Sync> Sync for Drain<'_, T> {}
// SAFETY: as above.
unsafe impl<T: Send> Send for Drain<'_, T> {}

impl<'a, T> Drain<'a, T> {
    #[inline]
    pub(crate) fn new(ring: &'a mut CircVec<T>, range: Range<usize>) -> Self {
        // Shortening the ring first makes leaking the `Drain` safe.
        let old_len = ring.len;
        ring.len = range.start;
        let end = range.end;
        Self { ring: NonNull::from(ring), rest: range, end, old_len, marker: PhantomData }
    }

    #[inline]
    fn parts(&self) -> (*mut [T], *mut [T]) {
        // SAFETY: the ring outlives the `Drain`.
        unsafe { self.ring.as_ref() }.parts(self.rest.clone())
    }
}

impl<T> Drop for Drain<'_, T> {
    fn drop(&mut self) {
        /// Closes the gap, even if a destructor panics.
        struct CloseGap<'b, 'a, T>(&'b mut Drain<'a, T>);

        impl<T> Drop for CloseGap<'_, '_, T> {
            fn drop(&mut self) {
                // SAFETY: the ring outlives the `Drain`.
                let ring = unsafe { self.0.ring.as_mut() };
                let before = ring.len;
                let after = self.0.old_len - self.0.end;
                let removed = self.0.end - before;
                // SAFETY: the values of the range are gone, and those before
                // and after it are live. Move whichever are fewer.
                unsafe {
                    if before < after {
                        let head = ring.head;
                        ring.head = ring.position(removed);
                        ring.copy(head, ring.head, before);
                    } else {
                        ring.copy(ring.position(self.0.end), ring.position(before), after);
                    }
                }
                ring.len = before + after;
                if ring.len == 0 {
                    ring.head = 0;
                }
            }
        }

        let guard = CloseGap(self);
        // SAFETY: these values weren't yielded.
        unsafe { drop_parts(guard.0.parts()) };
    }
}

// ── Iteration ───────────────────────────────────────────────────────────────
impl<T> Iterator for Drain<'_, T> {
    type Item = T;

    #[inline]
    fn next(&mut self) -> Option<T> {
        // SAFETY: every index of the range is yielded or dropped once.
        self.rest.next().map(|index| unsafe { self.ring.as_ref().slot(index).read() })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.rest.size_hint()
    }

    #[inline]
    fn fold<B, F: FnMut(B, T) -> B>(mut self, mut init: B, mut f: F) -> B {
        // One contiguous part at a time.
        while !self.rest.is_empty() {
            let (part, _) = self.parts();
            for i in 0..part.len() {
                self.rest.start += 1;
                // SAFETY: the value is counted as yielded before it is used.
                init = f(init, unsafe { part.cast::<T>().add(i).read() });
            }
        }
        init
    }
}

impl<T> DoubleEndedIterator for Drain<'_, T> {
    #[inline]
    fn next_back(&mut self) -> Option<T> {
        // SAFETY: as in `next`.
        self.rest.next_back().map(|index| unsafe { self.ring.as_ref().slot(index).read() })
    }
}

impl<T> ExactSizeIterator for Drain<'_, T> {}

impl<T> FusedIterator for Drain<'_, T> {}

impl<T: Debug> Debug for Drain<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (front, back) = self.parts();
        // SAFETY: these values weren't yielded, so they are initialized.
        let (front, back) = unsafe { (&*front, &*back) };
        f.debug_tuple("Drain").field(&front).field(&back).finish()
    }
}
