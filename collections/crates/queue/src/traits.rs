//! The trait implementations of [`Queue`].

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    cmp::Ordering,
    fmt::{self, Debug},
    hash::{Hash, Hasher},
    mem::ManuallyDrop,
    ptr,
};

use crate::{IntoIter, Iter, IterMut, Queue, drop_parts, raw::RawBuf};

// ── Ownership ───────────────────────────────────────────────────────────────
impl<T> Drop for Queue<T> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: all values are initialized. The field `buf` frees the
        // allocation afterwards, even if this panics.
        unsafe { drop_parts(self.parts(0..self.len)) };
    }
}

impl<T: Clone> Clone for Queue<T> {
    fn clone(&self) -> Self {
        let mut other = Self::with_capacity(self.len);
        other.extend_cloned(self);
        other
    }

    fn clone_from(&mut self, source: &Self) {
        self.clear();
        self.extend_cloned(source);
    }
}

impl<T> Default for Queue<T> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

// ── Comparison, hashing and formatting ──────────────────────────────────────
impl<T: PartialEq> PartialEq for Queue<T> {
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len {
            return false;
        }
        // Compare in up to three pieces that are contiguous in both.
        let (a, b) = (self.as_slices(), other.as_slices());
        let (a, b) = if a.0.len() <= b.0.len() { (a, b) } else { (b, a) };
        let (b_front, b_middle) = b.0.split_at(a.0.len());
        let (a_middle, a_back) = a.1.split_at(b_middle.len());
        a.0 == b_front && a_middle == b_middle && a_back == b.1
    }
}

impl<T: Eq> Eq for Queue<T> {}

impl<T: PartialOrd> PartialOrd for Queue<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        self.iter().partial_cmp(other.iter())
    }
}

impl<T: Ord> Ord for Queue<T> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.iter().cmp(other.iter())
    }
}

impl<T: Hash> Hash for Queue<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_usize(self.len);
        // Hashing slices could depend on where the values wrap around.
        self.iter().for_each(|value| value.hash(state));
    }
}

impl<T: Debug> Debug for Queue<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

// ── Iteration ───────────────────────────────────────────────────────────────
impl<T> IntoIterator for Queue<T> {
    type Item = T;
    type IntoIter = IntoIter<T>;

    #[inline]
    fn into_iter(self) -> IntoIter<T> {
        IntoIter::new(self)
    }
}

impl<'a, T> IntoIterator for &'a Queue<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;

    #[inline]
    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Queue<T> {
    type Item = &'a mut T;
    type IntoIter = IterMut<'a, T>;

    #[inline]
    fn into_iter(self) -> IterMut<'a, T> {
        self.iter_mut()
    }
}

impl<T> FromIterator<T> for Queue<T> {
    #[inline]
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut this = Self::new();
        this.extend_iter(iter.into_iter());
        this
    }
}

impl<T> Extend<T> for Queue<T> {
    #[inline]
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        self.extend_iter(iter.into_iter());
    }
}

impl<'a, T: 'a + Copy> Extend<&'a T> for Queue<T> {
    #[inline]
    fn extend<I: IntoIterator<Item = &'a T>>(&mut self, iter: I) {
        self.extend_iter(iter.into_iter().copied());
    }
}

// ── Conversion ──────────────────────────────────────────────────────────────
/// Takes over the allocation of the [`Vec`], but reallocates it if its
/// capacity isn't a power of two.
impl<T> From<Vec<T>> for Queue<T> {
    #[inline]
    fn from(values: Vec<T>) -> Self {
        let (ptr, len, cap) = values.into_parts();
        // SAFETY: the `Vec` allocated the buffer with the global allocator.
        let mut this = Self { buf: unsafe { RawBuf::from_parts(ptr, cap) }, head: 0, len };
        if size_of::<T>() != 0 && cap != 0 && !cap.is_power_of_two() {
            // Nothing wraps around, so the buffer can simply grow in place.
            if let Err(e) = this.buf.try_grow_exact(0, Self::round(cap)) {
                e.handle();
            }
        }
        this
    }
}

/// Hands over the allocation, with the values first to last.
impl<T> From<Queue<T>> for Vec<T> {
    fn from(values: Queue<T>) -> Self {
        // Close the ring at the start of the buffer.
        let (front, _) = values.parts(0..values.len);
        let front = front.len();
        let values = &mut *ManuallyDrop::new(values);
        let ptr = values.buf.ptr();
        // SAFETY: the values stay in the buffer, which was allocated like
        // that of a `Vec`, and `values` is forgotten.
        unsafe {
            let second = values.len - front;
            if second > 0 {
                ptr::copy(ptr.add(values.head), ptr.add(second), front);
                std::slice::from_raw_parts_mut(ptr, values.len).rotate_left(second);
            } else if values.head != 0 {
                ptr::copy(ptr.add(values.head), ptr, front);
            }
            Self::from_raw_parts(ptr, values.len, values.buf.cap())
        }
    }
}

impl<T, const N: usize> From<[T; N]> for Queue<T> {
    fn from(values: [T; N]) -> Self {
        let values = ManuallyDrop::new(values);
        let mut this = Self::with_capacity(N);
        // SAFETY: the values move into the buffer and are then forgotten.
        unsafe { ptr::copy_nonoverlapping(values.as_ptr(), this.buf.ptr(), N) };
        this.len = N;
        this
    }
}
