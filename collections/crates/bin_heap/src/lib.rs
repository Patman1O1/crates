//! A binary max-heap with the API of [`std::collections::BinaryHeap`].
//!
//! [`BinHeap`] has every stable method and trait implementation of the
//! standard type as of Rust 1.100, with the same semantics. Like the standard
//! type it keeps its values in a [`Vec`], where the children of the value at
//! `i` are at `2 * i + 1` and `2 * i + 2`.
//!
//! Only the order of equal values can differ, which is unspecified for both.
//!
//! ```
//! use bin_heap::BinHeap;
//!
//! let mut heap = BinHeap::from([1, 5, 2]);
//! heap.push(4);
//! assert_eq!(heap.pop(), Some(5));
//! assert_eq!(heap.peek(), Some(&4));
//! assert_eq!(heap.into_sorted_vec(), [1, 2, 4]);
//! ```

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    iter::FusedIterator,
    marker::PhantomData,
    mem::{self, ManuallyDrop},
    ops::{Deref, DerefMut},
    ptr, slice,
};
use std::{collections::TryReserveError, vec};

// ── `struct BinHeap<T>` ─────────────────────────────────────────────────────
/// A max-heap. See the [crate documentation](crate).
pub struct BinHeap<T> {
    data: Vec<T>,
}

// ── `BinHeap<T: Ord>` ───────────────────────────────────────────────────────
impl<T: Ord> BinHeap<T> {
    /// The greatest value, mutably. Changing it moves it into place when the
    /// returned guard is dropped.
    #[inline]
    pub fn peek_mut(&mut self) -> Option<PeekMut<'_, T>> {
        if self.is_empty() { None } else { Some(PeekMut { heap: self, hidden: 0 }) }
    }

    /// Adds a value.
    #[inline]
    pub fn push(&mut self, item: T) {
        /// Includes the new value in the length, even if a comparison panics.
        struct SetLen<'a, T>(&'a mut Vec<T>, usize);

        impl<T> Drop for SetLen<'_, T> {
            #[inline]
            fn drop(&mut self) {
                // SAFETY: the hole was filled before.
                unsafe { self.0.set_len(self.1) };
            }
        }

        let pos = self.len();
        self.data.reserve(1);
        let guard = SetLen(&mut self.data, pos + 1);
        // SAFETY: there is room for one more value, whose slot is a hole from
        // the start. It is filled before the guard sets the length.
        unsafe {
            let value = ManuallyDrop::new(item);
            Hole { ptr: guard.0.as_mut_ptr(), value, pos, marker: PhantomData }.sift_up(0);
        }
    }

    /// Removes and returns the greatest value.
    #[inline]
    pub fn pop(&mut self) -> Option<T> {
        let mut item = self.data.pop()?;
        if !self.is_empty() {
            mem::swap(&mut item, &mut self.data[0]);
            // SAFETY: the heap isn't empty.
            unsafe { self.sift_down_to_bottom(0) };
        }
        Some(item)
    }

    /// Returns the values in ascending order.
    #[must_use = "`self` will be dropped if the result is not used"]
    pub fn into_sorted_vec(self) -> Vec<T> {
        // Faster than popping, which jumps around in memory.
        let mut data = self.data;
        data.sort_unstable();
        data
    }

    /// Moves every value of `other` into `self`.
    pub fn append(&mut self, other: &mut Self) {
        if self.len() < other.len() {
            mem::swap(self, other);
        }
        let start = self.data.len();
        self.data.append(&mut other.data);
        self.rebuild_tail(start);
    }

    /// Keeps the values for which `f` returns `true`. They are visited in
    /// arbitrary order.
    pub fn retain<F: FnMut(&T) -> bool>(&mut self, mut f: F) {
        // The values before the first removed one stay a heap.
        let len = self.len();
        let mut guard = RebuildOnDrop { rebuild_from: len, heap: self };
        let mut i = 0;
        let first_removed = &mut guard.rebuild_from;
        guard.heap.data.retain(|value| {
            let keep = f(value);
            if !keep {
                *first_removed = i.min(*first_removed);
            }
            i += 1;
            keep
        });
    }

    // ── Restoring the heap ──────────────────────────────────────────────────
    /// Moves the value at `pos` down to its place among the first `end`.
    ///
    /// # Safety
    ///
    /// `pos < end` must hold, and `end` be at most the length.
    #[inline]
    unsafe fn sift_down_range(&mut self, pos: usize, end: usize) {
        // SAFETY: every index is below `end`.
        unsafe {
            let mut hole = Hole::new(&mut self.data, pos);
            let mut child = 2 * pos + 1;
            while child <= end.saturating_sub(2) {
                child += usize::from(hole.get(child) <= hole.get(child + 1));
                if hole.value() >= hole.get(child) {
                    return;
                }
                hole.move_to(child);
                child = 2 * child + 1;
            }
            if child == end - 1 && hole.value() < hole.get(child) {
                hole.move_to(child);
            }
        }
    }

    /// Moves the value at `pos` all the way down, and then up to its place.
    ///
    /// This is faster than [`sift_down_range`](Self::sift_down_range) for a
    /// value that belongs near the bottom, as after a pop.
    ///
    /// # Safety
    ///
    /// `pos` must be in bounds.
    unsafe fn sift_down_to_bottom(&mut self, start: usize) {
        let end = self.len();
        // SAFETY: every index is below `end`.
        unsafe {
            let mut hole = Hole::new(&mut self.data, start);
            let mut child = 2 * start + 1;
            while child <= end.saturating_sub(2) {
                child += usize::from(hole.get(child) <= hole.get(child + 1));
                hole.move_to(child);
                child = 2 * child + 1;
            }
            if child == end - 1 {
                hole.move_to(child);
            }
            hole.sift_up(start);
        }
    }

    /// Makes the whole a heap.
    fn rebuild(&mut self) {
        let len = self.len();
        for i in (0..len / 2).rev() {
            // SAFETY: `i` is in bounds.
            unsafe { self.sift_down_range(i, len) };
        }
    }

    /// Makes the whole a heap if the values before `start` are one already.
    fn rebuild_tail(&mut self, start: usize) {
        let len = self.len();
        if start == len {
            return;
        }
        // Compare the worst cases: `rebuild` takes about two comparisons per
        // value, and pushing up to `log2(start)` per value of the tail. For
        // large heaps pushing has more cache misses, so count it higher.
        let tail = len - start;
        let rebuild = if start < tail {
            true
        } else if len <= 2048 {
            2 * len < tail * start.ilog2() as usize
        } else {
            2 * len < tail * 11
        };
        if rebuild {
            self.rebuild();
        } else {
            for i in start..len {
                // SAFETY: `i` is in bounds.
                unsafe { Hole::new(&mut self.data, i).sift_up(0) };
            }
        }
    }
}

// ── `BinHeap<T>` ────────────────────────────────────────────────────────────
impl<T> BinHeap<T> {
    /// Creates an empty heap without allocating.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self { data: Vec::new() }
    }

    /// Creates an empty heap with room for at least `capacity` values.
    #[inline]
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self { data: Vec::with_capacity(capacity) }
    }

    /// The greatest value.
    #[inline]
    pub fn peek(&self) -> Option<&T> {
        self.data.first()
    }

    /// The number of values.
    #[inline]
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Whether there are no values.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// An iterator over references to the values, in arbitrary order.
    #[inline]
    pub fn iter(&self) -> Iter<'_, T> {
        Iter { iter: self.data.iter() }
    }

    /// The values as a slice, in arbitrary order.
    #[inline]
    #[must_use]
    pub fn as_slice(&self) -> &[T] {
        self.data.as_slice()
    }

    /// Returns the underlying [`Vec`], in arbitrary order.
    #[inline]
    #[must_use = "`self` will be dropped if the result is not used"]
    pub fn into_vec(self) -> Vec<T> {
        self.data
    }

    /// Removes every value and returns them as an iterator, in arbitrary
    /// order.
    #[inline]
    pub fn drain(&mut self) -> Drain<'_, T> {
        Drain { iter: self.data.drain(..) }
    }

    /// Drops every value, but keeps the capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.data.clear();
    }

    // ── Capacity ────────────────────────────────────────────────────────────
    /// The number of values that fit without reallocating.
    #[inline]
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.data.capacity()
    }

    /// Reserves room for at least `additional` more values.
    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        self.data.reserve(additional);
    }

    /// Reserves room for exactly `additional` more values.
    #[inline]
    pub fn reserve_exact(&mut self, additional: usize) {
        self.data.reserve_exact(additional);
    }

    /// Like [`reserve`](Self::reserve), but returns an error on failure.
    #[inline]
    pub fn try_reserve(&mut self, additional: usize) -> Result<(), TryReserveError> {
        self.data.try_reserve(additional)
    }

    /// Like [`reserve_exact`](Self::reserve_exact), but returns an error on
    /// failure.
    #[inline]
    pub fn try_reserve_exact(&mut self, additional: usize) -> Result<(), TryReserveError> {
        self.data.try_reserve_exact(additional)
    }

    /// Drops the excess capacity.
    #[inline]
    pub fn shrink_to_fit(&mut self) {
        self.data.shrink_to_fit();
    }

    /// Drops the excess capacity, but keeps room for `min_capacity` values.
    #[inline]
    pub fn shrink_to(&mut self, min_capacity: usize) {
        self.data.shrink_to(min_capacity);
    }
}

// ── `struct Hole<'_, T>` ────────────────────────────────────────────────────
/// A slice with one value taken out, which is put back into the current hole
/// on drop. Moving a hole takes half as many writes as swapping, and nothing
/// is lost if a comparison panics.
struct Hole<'a, T> {
    ptr: *mut T,
    value: ManuallyDrop<T>,
    pos: usize,
    marker: PhantomData<&'a mut [T]>,
}

impl<'a, T> Hole<'a, T> {
    /// # Safety
    ///
    /// `pos` must be in bounds.
    #[inline]
    unsafe fn new(data: &'a mut [T], pos: usize) -> Self {
        debug_assert!(pos < data.len());
        let ptr = data.as_mut_ptr();
        // SAFETY: guaranteed by the caller.
        let value = ManuallyDrop::new(unsafe { ptr.add(pos).read() });
        Self { ptr, value, pos, marker: PhantomData }
    }

    #[inline]
    fn value(&self) -> &T {
        &self.value
    }

    /// # Safety
    ///
    /// `index` must be in bounds and not the hole.
    #[inline]
    unsafe fn get(&self, index: usize) -> &T {
        debug_assert!(index != self.pos);
        // SAFETY: guaranteed by the caller.
        unsafe { &*self.ptr.add(index) }
    }

    /// Fills the hole with the value at `index`, which becomes the hole.
    ///
    /// # Safety
    ///
    /// `index` must be in bounds and not the hole.
    #[inline]
    unsafe fn move_to(&mut self, index: usize) {
        debug_assert!(index != self.pos);
        // SAFETY: guaranteed by the caller.
        unsafe { ptr::copy_nonoverlapping(self.ptr.add(index), self.ptr.add(self.pos), 1) };
        self.pos = index;
    }

    /// Moves the value up to its place, but not above `start`, and puts it
    /// there.
    ///
    /// # Safety
    ///
    /// All values before the hole must be initialized.
    #[inline]
    unsafe fn sift_up(mut self, start: usize)
    where
        T: Ord,
    {
        while self.pos > start {
            let parent = (self.pos - 1) / 2;
            // SAFETY: parents come before their children.
            unsafe {
                if self.value() <= self.get(parent) {
                    break;
                }
                self.move_to(parent);
            }
        }
    }
}

impl<T> Drop for Hole<'_, T> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: the hole is in bounds, and its value was moved out.
        unsafe { ptr::copy_nonoverlapping(&*self.value, self.ptr.add(self.pos), 1) };
    }
}

/// Restores the heap after values at the end were added or removed.
struct RebuildOnDrop<'a, T: Ord> {
    heap: &'a mut BinHeap<T>,
    rebuild_from: usize,
}

impl<T: Ord> Drop for RebuildOnDrop<'_, T> {
    fn drop(&mut self) {
        self.heap.rebuild_tail(self.rebuild_from);
    }
}

// ── `struct PeekMut<'_, T>` ─────────────────────────────────────────────────
/// A guard for the greatest value, returned by [`BinHeap::peek_mut`].
pub struct PeekMut<'a, T: Ord> {
    heap: &'a mut BinHeap<T>,
    /// How many values are hidden after the first, by shortening the vector.
    /// Without this, leaking the guard after changing the value would leave a
    /// heap in the wrong order. It is zero until the value is borrowed mutably.
    hidden: usize,
}

impl<'a, T: Ord> PeekMut<'a, T> {
    /// Removes and returns the value.
    pub fn pop(mut this: PeekMut<'a, T>) -> T {
        // The value may have changed, but `pop` removes the first in any case.
        this.unhide();
        this.heap.pop().expect("a `PeekMut` is only created for a heap that isn't empty")
    }

    #[inline]
    fn unhide(&mut self) {
        if self.hidden > 0 {
            // SAFETY: these values were hidden by `deref_mut`.
            unsafe { self.heap.data.set_len(1 + self.hidden) };
            self.hidden = 0;
        }
    }
}

impl<T: Ord> Drop for PeekMut<'_, T> {
    #[inline]
    fn drop(&mut self) {
        if self.hidden > 0 {
            self.unhide();
            let len = self.heap.len();
            // SAFETY: the heap isn't empty.
            unsafe { self.heap.sift_down_range(0, len) };
        }
    }
}

impl<T: Ord> Deref for PeekMut<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        &self.heap.data[0]
    }
}

impl<T: Ord> DerefMut for PeekMut<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        let len = self.heap.len();
        if len > 1 {
            self.hidden = len - 1;
            // SAFETY: the values are only hidden, and restored on drop.
            unsafe { self.heap.data.set_len(1) };
        }
        &mut self.heap.data[0]
    }
}

impl<T: Ord + Debug> Debug for PeekMut<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PeekMut").field(&self.heap.data[0]).finish()
    }
}

// ── Iterators ───────────────────────────────────────────────────────────────
/// An iterator over references, returned by [`BinHeap::iter`].
pub struct Iter<'a, T> {
    iter: slice::Iter<'a, T>,
}

impl<T> Clone for Iter<'_, T> {
    #[inline]
    fn clone(&self) -> Self {
        Self { iter: self.iter.clone() }
    }
}

impl<T> Default for Iter<'_, T> {
    #[inline]
    fn default() -> Self {
        Self { iter: Default::default() }
    }
}

impl<T: Debug> Debug for Iter<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Iter").field(&self.iter.as_slice()).finish()
    }
}

/// An iterator that owns its values, returned by [`BinHeap::into_iter`].
#[derive(Clone)]
pub struct IntoIter<T> {
    iter: vec::IntoIter<T>,
}

impl<T> Default for IntoIter<T> {
    #[inline]
    fn default() -> Self {
        Self { iter: Default::default() }
    }
}

impl<T: Debug> Debug for IntoIter<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("IntoIter").field(&self.iter.as_slice()).finish()
    }
}

/// An iterator that empties the heap, returned by [`BinHeap::drain`].
#[derive(Debug)]
pub struct Drain<'a, T> {
    iter: vec::Drain<'a, T>,
}

macro_rules! impl_iterator {
    ([$($generics:tt)*] $Iter:ty, $Item:ty) => {
        impl<$($generics)*> Iterator for $Iter {
            type Item = $Item;

            #[inline]
            fn next(&mut self) -> Option<$Item> {
                self.iter.next()
            }

            #[inline]
            fn size_hint(&self) -> (usize, Option<usize>) {
                self.iter.size_hint()
            }

            #[inline]
            fn fold<B, F: FnMut(B, $Item) -> B>(self, init: B, f: F) -> B {
                self.iter.fold(init, f)
            }
        }

        impl<$($generics)*> DoubleEndedIterator for $Iter {
            #[inline]
            fn next_back(&mut self) -> Option<$Item> {
                self.iter.next_back()
            }
        }

        impl<$($generics)*> ExactSizeIterator for $Iter {}

        impl<$($generics)*> FusedIterator for $Iter {}
    };
}

impl_iterator! { ['a, T] Iter<'a, T>, &'a T }
impl_iterator! { [T] IntoIter<T>, T }
impl_iterator! { [T] Drain<'_, T>, T }

impl<T> IntoIterator for BinHeap<T> {
    type Item = T;
    type IntoIter = IntoIter<T>;

    /// Yields the values in arbitrary order.
    #[inline]
    fn into_iter(self) -> IntoIter<T> {
        IntoIter { iter: self.data.into_iter() }
    }
}

impl<'a, T> IntoIterator for &'a BinHeap<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;

    #[inline]
    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

// ── Other traits ────────────────────────────────────────────────────────────
impl<T: Clone> Clone for BinHeap<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self { data: self.data.clone() }
    }

    #[inline]
    fn clone_from(&mut self, source: &Self) {
        self.data.clone_from(&source.data);
    }
}

impl<T> Default for BinHeap<T> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Debug> Debug for BinHeap<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<T: Ord> FromIterator<T> for BinHeap<T> {
    #[inline]
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self::from(iter.into_iter().collect::<Vec<_>>())
    }
}

impl<T: Ord> Extend<T> for BinHeap<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        let guard = RebuildOnDrop { rebuild_from: self.len(), heap: self };
        guard.heap.data.extend(iter);
    }
}

impl<'a, T: 'a + Ord + Copy> Extend<&'a T> for BinHeap<T> {
    #[inline]
    fn extend<I: IntoIterator<Item = &'a T>>(&mut self, iter: I) {
        self.extend(iter.into_iter().copied());
    }
}

/// Orders the values in place, in linear time.
impl<T: Ord> From<Vec<T>> for BinHeap<T> {
    #[inline]
    fn from(data: Vec<T>) -> Self {
        let mut heap = Self { data };
        heap.rebuild();
        heap
    }
}

impl<T: Ord, const N: usize> From<[T; N]> for BinHeap<T> {
    #[inline]
    fn from(values: [T; N]) -> Self {
        Self::from(Vec::from(values))
    }
}

impl<T> From<BinHeap<T>> for Vec<T> {
    #[inline]
    fn from(heap: BinHeap<T>) -> Self {
        heap.data
    }
}
