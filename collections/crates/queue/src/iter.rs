// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    iter::FusedIterator,
    mem, slice,
};

use crate::Queue;

// ── `struct Iter<'_, T>` ────────────────────────────────────────────────────
/// An iterator over references, returned by [`Queue::iter`].
pub struct Iter<'a, T> {
    front: slice::Iter<'a, T>,
    back: slice::Iter<'a, T>,
}

impl<'a, T> Iter<'a, T> {
    #[inline]
    pub(crate) fn new(front: slice::Iter<'a, T>, back: slice::Iter<'a, T>) -> Self {
        Self { front, back }
    }
}

impl<T> Clone for Iter<'_, T> {
    #[inline]
    fn clone(&self) -> Self {
        Self { front: self.front.clone(), back: self.back.clone() }
    }
}

impl<T> Default for Iter<'_, T> {
    #[inline]
    fn default() -> Self {
        Self { front: Default::default(), back: Default::default() }
    }
}

impl<T: Debug> Debug for Iter<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Iter").field(&self.front.as_slice()).field(&self.back.as_slice()).finish()
    }
}

// ── `struct IterMut<'_, T>` ─────────────────────────────────────────────────
/// An iterator over mutable references, returned by [`Queue::iter_mut`].
pub struct IterMut<'a, T> {
    front: slice::IterMut<'a, T>,
    back: slice::IterMut<'a, T>,
}

impl<'a, T> IterMut<'a, T> {
    #[inline]
    pub(crate) fn new(front: slice::IterMut<'a, T>, back: slice::IterMut<'a, T>) -> Self {
        Self { front, back }
    }
}

impl<T> Default for IterMut<'_, T> {
    #[inline]
    fn default() -> Self {
        Self { front: Default::default(), back: Default::default() }
    }
}

impl<T: Debug> Debug for IterMut<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("IterMut").field(&self.front.as_slice()).field(&self.back.as_slice()).finish()
    }
}

// ── Iteration by reference ──────────────────────────────────────────────────
macro_rules! impl_iterator {
    ($Iter:ident, $Item:ty) => {
        impl<'a, T> Iterator for $Iter<'a, T> {
            type Item = $Item;

            #[inline]
            fn next(&mut self) -> Option<$Item> {
                match self.front.next() {
                    Some(value) => Some(value),
                    None => {
                        // Swapping keeps this path from being taken again
                        // until the second slice is used up, too.
                        mem::swap(&mut self.front, &mut self.back);
                        self.front.next()
                    }
                }
            }

            #[inline]
            fn size_hint(&self) -> (usize, Option<usize>) {
                let len = self.front.len() + self.back.len();
                (len, Some(len))
            }

            #[inline]
            fn nth(&mut self, n: usize) -> Option<$Item> {
                let front = self.front.len();
                if n < front {
                    return self.front.nth(n);
                }
                self.front = mem::take(&mut self.back);
                self.front.nth(n - front)
            }

            #[inline]
            fn last(mut self) -> Option<$Item> {
                self.next_back()
            }

            #[inline]
            fn fold<B, F: FnMut(B, $Item) -> B>(self, init: B, mut f: F) -> B {
                let init = self.front.fold(init, &mut f);
                self.back.fold(init, f)
            }
        }

        impl<'a, T> DoubleEndedIterator for $Iter<'a, T> {
            #[inline]
            fn next_back(&mut self) -> Option<$Item> {
                match self.back.next_back() {
                    Some(value) => Some(value),
                    None => {
                        mem::swap(&mut self.front, &mut self.back);
                        self.back.next_back()
                    }
                }
            }

            #[inline]
            fn rfold<B, F: FnMut(B, $Item) -> B>(self, init: B, mut f: F) -> B {
                let init = self.back.rfold(init, &mut f);
                self.front.rfold(init, f)
            }
        }

        impl<T> ExactSizeIterator for $Iter<'_, T> {}

        impl<T> FusedIterator for $Iter<'_, T> {}
    };
}

impl_iterator! { Iter, &'a T }
impl_iterator! { IterMut, &'a mut T }

// ── `struct IntoIter<T>` ────────────────────────────────────────────────────
/// An iterator that owns its values, returned by [`Queue::into_iter`].
#[derive(Clone)]
pub struct IntoIter<T> {
    inner: Queue<T>,
}

impl<T> IntoIter<T> {
    #[inline]
    pub(crate) fn new(inner: Queue<T>) -> Self {
        Self { inner }
    }
}

impl<T: Debug> Debug for IntoIter<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("IntoIter").field(&self.inner).finish()
    }
}

impl<T> Iterator for IntoIter<T> {
    type Item = T;

    #[inline]
    fn next(&mut self) -> Option<T> {
        self.inner.pop()
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.inner.len, Some(self.inner.len))
    }

    #[inline]
    fn count(self) -> usize {
        self.inner.len
    }

    #[inline]
    fn last(mut self) -> Option<T> {
        self.next_back()
    }

    fn fold<B, F: FnMut(B, T) -> B>(mut self, mut init: B, mut f: F) -> B {
        /// Forgets the values that `f` took, even if it panics.
        struct Consume<'a, T> {
            ring: &'a mut Queue<T>,
            count: usize,
        }

        impl<T> Drop for Consume<'_, T> {
            #[inline]
            fn drop(&mut self) {
                self.ring.head = self.ring.position(self.count);
                self.ring.len -= self.count;
            }
        }

        // One contiguous part at a time.
        while self.inner.len > 0 {
            let (part, _) = self.inner.parts(0..self.inner.len);
            let mut consume = Consume { ring: &mut self.inner, count: 0 };
            while consume.count < part.len() {
                // SAFETY: the value is counted as consumed before it is used.
                let value = unsafe { part.cast::<T>().add(consume.count).read() };
                consume.count += 1;
                init = f(init, value);
            }
        }
        init
    }
}

impl<T> DoubleEndedIterator for IntoIter<T> {
    #[inline]
    fn next_back(&mut self) -> Option<T> {
        if self.inner.len == 0 {
            return None;
        }
        self.inner.len -= 1;
        // SAFETY: the slot was that of the last value.
        Some(unsafe { self.inner.slot(self.inner.len).read() })
    }
}

impl<T> ExactSizeIterator for IntoIter<T> {}

impl<T> FusedIterator for IntoIter<T> {}
