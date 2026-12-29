//! A last-in, first-out stack.
//!
//! [`Stack`] keeps its values in one contiguous buffer. The standard library
//! has no type that is only a stack, so this is modelled on its closest
//! counterpart, [`Vec`]: methods and trait implementations that make sense for
//! a stack have the same semantics. Slices and iterators go from the bottom to
//! the top, so that collecting an iterator gives the same stack again. Use
//! `.rev()` for the order in which values are popped.
//!
//! ```
//! use stack::Stack;
//!
//! let mut stack = Stack::new();
//! stack.push(1);
//! stack.push(2);
//! assert_eq!(stack.peek(), Some(&2));
//! assert_eq!(stack.pop(), Some(2));
//! assert_eq!(stack.pop(), Some(1));
//! assert_eq!(stack.pop(), None);
//! ```

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    cmp::{self, Ordering},
    fmt::{self, Debug},
    hash::{Hash, Hasher},
    mem::{self, ManuallyDrop},
    ptr, slice,
};
use std::vec;

use raw::RawBuf;

// ── Modules ─────────────────────────────────────────────────────────────────
mod raw;

pub use raw::TryReserveError;

// ── `struct Stack<T>` ───────────────────────────────────────────────────────
/// A last-in, first-out stack. See the [crate documentation](crate).
pub struct Stack<T> {
    buf: RawBuf<T>,
    len: usize,
}

// ── `Stack<T>` ──────────────────────────────────────────────────────────────
impl<T> Stack<T> {
    // ── Construction ────────────────────────────────────────────────────────
    /// Creates an empty stack without allocating.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self { buf: RawBuf::new(), len: 0 }
    }

    /// Creates an empty stack with room for at least `capacity` values.
    #[inline]
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self { buf: RawBuf::with_capacity(capacity), len: 0 }
    }

    // ── Adding and removing one value ───────────────────────────────────────
    /// Adds a value at the top.
    #[inline]
    pub fn push(&mut self, value: T) {
        let _ = self.push_mut(value);
    }

    /// Adds a value at the top and returns a reference to it.
    #[inline]
    #[must_use = "if you don't need a reference to the value, use `Stack::push` instead"]
    pub fn push_mut(&mut self, value: T) -> &mut T {
        let len = self.len;
        if len == self.buf.cap() {
            self.grow_one();
        }
        // SAFETY: there is room for a value at `len`.
        unsafe {
            let slot = self.buf.ptr().add(len);
            slot.write(value);
            self.len = len + 1;
            &mut *slot
        }
    }

    /// Removes and returns the value at the top.
    #[inline]
    pub fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        // SAFETY: the value at the old top is initialized, and the length was
        // reduced below it. The hint restates an invariant so that a following
        // `push` doesn't have to check the capacity.
        unsafe {
            core::hint::assert_unchecked(self.len < self.buf.cap());
            Some(self.buf.ptr().add(self.len).read())
        }
    }

    /// Removes and returns the value at the top if `predicate` returns `true`.
    #[inline]
    pub fn pop_if(&mut self, predicate: impl FnOnce(&mut T) -> bool) -> Option<T> {
        let top = self.peek_mut()?;
        if predicate(top) { self.pop() } else { None }
    }

    /// Makes room for one more value if the capacity is used up.
    #[inline(always)]
    fn grow_one(&mut self) {
        // Growing a copy means that no pointer to `self` ever escapes into a
        // call that isn't inlined. That lets the compiler keep the fields in
        // registers while values are added in a loop.
        // SAFETY: exactly one of the two copies is used afterwards: `self` if
        // growing panics, which leaves the buffer as it was, or the new one.
        unsafe {
            let mut buf = ManuallyDrop::new(ptr::read(&self.buf));
            buf.grow_one();
            ptr::write(&mut self.buf, ManuallyDrop::into_inner(buf));
        }
    }

    // ── Access ──────────────────────────────────────────────────────────────
    /// The number of values.
    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether there are no values.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The value at the top, which is the next to be removed.
    #[inline]
    pub fn peek(&self) -> Option<&T> {
        self.as_slice().last()
    }

    /// The value at the top, mutably.
    #[inline]
    pub fn peek_mut(&mut self) -> Option<&mut T> {
        self.as_mut_slice().last_mut()
    }

    /// The values as a slice, from the bottom to the top.
    #[inline]
    pub const fn as_slice(&self) -> &[T] {
        // SAFETY: the first `len` values are initialized.
        unsafe { slice::from_raw_parts(self.buf.ptr(), self.len) }
    }

    /// The values as a mutable slice, from the bottom to the top.
    #[inline]
    pub const fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: the first `len` values are initialized.
        unsafe { slice::from_raw_parts_mut(self.buf.ptr(), self.len) }
    }

    /// An iterator over references to the values, from the bottom to the top.
    #[inline]
    pub fn iter(&self) -> slice::Iter<'_, T> {
        self.as_slice().iter()
    }

    /// An iterator over mutable references to the values, from the bottom to
    /// the top.
    #[inline]
    pub fn iter_mut(&mut self) -> slice::IterMut<'_, T> {
        self.as_mut_slice().iter_mut()
    }

    /// Whether any value equals `x`.
    #[inline]
    pub fn contains(&self, x: &T) -> bool
    where
        T: PartialEq,
    {
        self.as_slice().contains(x)
    }

    // ── Capacity ────────────────────────────────────────────────────────────
    /// The number of values that fit without reallocating.
    #[inline]
    pub const fn capacity(&self) -> usize {
        self.buf.cap()
    }

    /// Reserves room for at least `additional` more values.
    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        if additional > self.buf.cap() - self.len {
            self.buf.grow(self.len, additional);
        }
    }

    /// Reserves room for exactly `additional` more values.
    #[inline]
    pub fn reserve_exact(&mut self, additional: usize) {
        if let Err(e) = self.try_reserve_exact(additional) {
            e.handle();
        }
    }

    /// Like [`reserve`](Self::reserve), but returns an error on failure.
    #[inline]
    pub fn try_reserve(&mut self, additional: usize) -> Result<(), TryReserveError> {
        if additional > self.buf.cap() - self.len {
            self.buf.try_grow(self.len, additional)
        } else {
            Ok(())
        }
    }

    /// Like [`reserve_exact`](Self::reserve_exact), but returns an error on
    /// failure.
    #[inline]
    pub fn try_reserve_exact(&mut self, additional: usize) -> Result<(), TryReserveError> {
        if additional > self.buf.cap() - self.len {
            self.buf.try_grow_exact(self.len, additional)
        } else {
            Ok(())
        }
    }

    /// Drops the excess capacity.
    #[inline]
    pub fn shrink_to_fit(&mut self) {
        self.buf.shrink(self.len);
    }

    /// Drops the excess capacity, but keeps room for `min_capacity` values.
    #[inline]
    pub fn shrink_to(&mut self, min_capacity: usize) {
        self.buf.shrink(cmp::max(self.len, min_capacity));
    }

    // ── Many values ─────────────────────────────────────────────────────────
    /// Keeps the `len` values at the bottom and drops the rest.
    #[inline]
    pub fn truncate(&mut self, len: usize) {
        if len > self.len {
            return;
        }
        // SAFETY: the tail is initialized, and the length is reduced first so
        // that a panicking destructor can't cause a double drop.
        unsafe {
            let tail = ptr::slice_from_raw_parts_mut(self.buf.ptr().add(len), self.len - len);
            self.len = len;
            tail.drop_in_place();
        }
    }

    /// Drops every value, but keeps the capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.truncate(0);
    }

    /// Moves every value of `other` to the top of `self`, in the same order.
    #[inline]
    pub fn append(&mut self, other: &mut Self) {
        self.reserve(other.len);
        // SAFETY: there is room for the values, which `other` then forgets.
        unsafe {
            let end = self.buf.ptr().add(self.len);
            ptr::copy_nonoverlapping(other.buf.ptr(), end, other.len);
        }
        self.len += mem::take(&mut other.len);
    }

    /// Keeps the values for which `f` returns `true`, visiting them from the
    /// bottom to the top.
    pub fn retain<F: FnMut(&T) -> bool>(&mut self, f: F) {
        // Both conversions only pass on the allocation.
        let mut values = Restore { stack: self, values: Vec::new() };
        values.values = Vec::from(mem::take(values.stack));
        values.values.retain(f);
    }

    /// Pushes the values of an iterator.
    #[inline]
    fn extend_iter<I: Iterator<Item = T>>(&mut self, iter: I) {
        let (lower, upper) = iter.size_hint();
        self.reserve(lower);
        if upper != Some(lower) {
            // The length isn't known, so check the capacity every time.
            iter.for_each(|value| self.push(value));
            return;
        }
        // SAFETY: there is room for `lower` more values.
        let end = unsafe { self.buf.ptr().add(self.len) };
        let mut fill = Fill { stack: self, count: 0 };
        let count = &mut fill.count;
        // The iterator says it has exactly `lower` values. `take` makes sure of
        // it, and gives the optimizer a loop it can vectorize.
        iter.take(lower).for_each(|value| {
            // SAFETY: this runs at most `lower` times, so there is room.
            unsafe { end.add(*count).write(value) };
            *count += 1;
        });
    }
}

// ── Helpers ─────────────────────────────────────────────────────────────────
/// Counts values written past the top of `stack`, and commits them on drop.
struct Fill<'a, T> {
    stack: &'a mut Stack<T>,
    count: usize,
}

impl<T> Drop for Fill<'_, T> {
    #[inline]
    fn drop(&mut self) {
        self.stack.len += self.count;
    }
}

/// Puts the values back into `stack` on drop.
struct Restore<'a, T> {
    stack: &'a mut Stack<T>,
    values: Vec<T>,
}

impl<T> Drop for Restore<'_, T> {
    fn drop(&mut self) {
        *self.stack = Stack::from(mem::take(&mut self.values));
    }
}

// ── Ownership ───────────────────────────────────────────────────────────────
impl<T> Drop for Stack<T> {
    #[inline]
    fn drop(&mut self) {
        if mem::needs_drop::<T>() {
            // SAFETY: the first `len` values are initialized. The field `buf`
            // frees the allocation afterwards, even if this panics.
            unsafe { ptr::drop_in_place(self.as_mut_slice()) };
        }
    }
}

impl<T: Clone> Clone for Stack<T> {
    #[inline]
    fn clone(&self) -> Self {
        let mut other = Self::with_capacity(self.len);
        other.extend_iter(self.iter().cloned());
        other
    }

    fn clone_from(&mut self, source: &Self) {
        // Reuse the values that are there, then their allocation.
        self.truncate(source.len);
        let (init, tail) = source.as_slice().split_at(self.len);
        self.as_mut_slice().clone_from_slice(init);
        self.extend_iter(tail.iter().cloned());
    }
}

impl<T> Default for Stack<T> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

// ── Comparison, hashing and formatting ──────────────────────────────────────
impl<T: PartialEq> PartialEq for Stack<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<T: Eq> Eq for Stack<T> {}

/// Compares lexicographically, from the bottom to the top.
impl<T: PartialOrd> PartialOrd for Stack<T> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        self.as_slice().partial_cmp(other.as_slice())
    }
}

impl<T: Ord> Ord for Stack<T> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_slice().cmp(other.as_slice())
    }
}

impl<T: Hash> Hash for Stack<T> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}

impl<T: Debug> Debug for Stack<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self).finish()
    }
}

// ── Iteration ───────────────────────────────────────────────────────────────
impl<T> IntoIterator for Stack<T> {
    type Item = T;
    type IntoIter = vec::IntoIter<T>;

    #[inline]
    fn into_iter(self) -> vec::IntoIter<T> {
        Vec::from(self).into_iter()
    }
}

impl<'a, T> IntoIterator for &'a Stack<T> {
    type Item = &'a T;
    type IntoIter = slice::Iter<'a, T>;

    #[inline]
    fn into_iter(self) -> slice::Iter<'a, T> {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Stack<T> {
    type Item = &'a mut T;
    type IntoIter = slice::IterMut<'a, T>;

    #[inline]
    fn into_iter(self) -> slice::IterMut<'a, T> {
        self.iter_mut()
    }
}

impl<T> FromIterator<T> for Stack<T> {
    #[inline]
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut this = Self::new();
        this.extend_iter(iter.into_iter());
        this
    }
}

impl<T> Extend<T> for Stack<T> {
    #[inline]
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        self.extend_iter(iter.into_iter());
    }
}

impl<'a, T: 'a + Copy> Extend<&'a T> for Stack<T> {
    #[inline]
    fn extend<I: IntoIterator<Item = &'a T>>(&mut self, iter: I) {
        self.extend_iter(iter.into_iter().copied());
    }
}

// ── Conversion ──────────────────────────────────────────────────────────────
/// Takes over the allocation. The last value becomes the top.
impl<T> From<Vec<T>> for Stack<T> {
    #[inline]
    fn from(values: Vec<T>) -> Self {
        let (ptr, len, cap) = values.into_parts();
        // SAFETY: the `Vec` allocated the buffer with the global allocator.
        Self { buf: unsafe { RawBuf::from_parts(ptr, cap) }, len }
    }
}

/// Hands over the allocation. The top becomes the last value.
impl<T> From<Stack<T>> for Vec<T> {
    #[inline]
    fn from(stack: Stack<T>) -> Self {
        let stack = ManuallyDrop::new(stack);
        // SAFETY: the buffer was allocated like that of a `Vec`, and `stack`
        // is forgotten.
        unsafe { Self::from_raw_parts(stack.buf.ptr(), stack.len, stack.buf.cap()) }
    }
}

impl<T, const N: usize> From<[T; N]> for Stack<T> {
    #[inline]
    fn from(values: [T; N]) -> Self {
        Self::from(Vec::from(values))
    }
}
