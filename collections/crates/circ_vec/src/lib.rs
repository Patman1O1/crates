//! A circular vector: a growable ring buffer whose capacity is always a power
//! of two.
//!
//! [`CircVec`] has the API of its closest counterpart in the standard library,
//! [`std::collections::VecDeque`], with the same semantics and panics. It
//! differs in these ways:
//!
//! - The capacity is a power of two, so that positions wrap around with a
//!   single bit mask. Methods that take a capacity round it up, and converting
//!   from a [`Vec`] reallocates if the capacity of the `Vec` doesn't fit.
//! - [`push_back_overwrite`](CircVec::push_back_overwrite) and
//!   [`push_front_overwrite`](CircVec::push_front_overwrite) replace the value
//!   at the other end instead of growing, for keeping the latest values.
//! - `try_reserve` returns this crate's own [`TryReserveError`], because the
//!   standard one can't be constructed outside `std`.
//! - A `CircVec<&'a T>` must not be dropped after `'a` ends, because the
//!   `#[may_dangle]` attribute that `std` uses to allow that is unstable.
//!
//! ```
//! use circ_vec::CircVec;
//!
//! let mut latest = CircVec::with_capacity(4);
//! for i in 0..10 {
//!     latest.push_back_overwrite(i);
//! }
//! assert_eq!(latest, [6, 7, 8, 9]);
//! latest.rotate_left(1);
//! assert_eq!(latest, [7, 8, 9, 6]);
//! ```

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    cmp::{self, Ordering},
    mem::{self, ManuallyDrop},
    ops::{Bound, Range, RangeBounds},
    ptr::{self, NonNull},
    slice,
};

use raw::RawBuf;

// ── Modules ─────────────────────────────────────────────────────────────────
mod drain;
mod iter;
mod raw;
mod traits;

pub use drain::Drain;
pub use iter::{IntoIter, Iter, IterMut};
pub use raw::TryReserveError;

// ── `struct CircVec<T>` ─────────────────────────────────────────────────────
/// A growable ring buffer. See the [crate documentation](crate).
pub struct CircVec<T> {
    buf: RawBuf<T>,
    /// The position of the first value. It is below the capacity, or zero if
    /// the capacity is zero.
    head: usize,
    len: usize,
}

// ── Positions ───────────────────────────────────────────────────────────────
// An *index* counts from the first value, and a *position* from the start of
// the buffer.
impl<T> CircVec<T> {
    const IS_ZST: bool = size_of::<T>() == 0;

    /// Wraps a position that is too large.
    #[inline(always)]
    fn wrap(&self, position: usize) -> usize {
        let mask = if Self::IS_ZST { usize::MAX } else { self.buf.cap().wrapping_sub(1) };
        position & mask
    }

    /// The position `count` places before `position`.
    #[inline(always)]
    fn back_up(&self, position: usize, count: usize) -> usize {
        self.wrap(position.wrapping_sub(count))
    }

    /// The smallest capacity to allocate for `cap` values.
    #[inline]
    fn round(cap: usize) -> usize {
        match cap {
            0 => 0,
            // An overflow here is reported by the allocation that follows.
            _ => cap.checked_next_power_of_two().unwrap_or(usize::MAX),
        }
    }

    /// The position of an index.
    #[inline(always)]
    fn position(&self, index: usize) -> usize {
        self.wrap(self.head.wrapping_add(index))
    }

    /// A pointer to the slot at an index.
    #[inline(always)]
    fn slot(&self, index: usize) -> *mut T {
        // SAFETY: positions are within the buffer.
        unsafe { self.buf.ptr().add(self.position(index)) }
    }

    /// Whether the values don't wrap around.
    #[inline]
    fn is_contiguous(&self) -> bool {
        self.len <= self.buf.cap() - self.head
    }

    /// The one or two parts of the buffer that a range of indices occupies.
    #[inline]
    fn parts(&self, range: Range<usize>) -> (*mut [T], *mut [T]) {
        let count = range.end - range.start;
        if count == 0 {
            let empty = ptr::slice_from_raw_parts_mut(self.buf.ptr(), 0);
            return (empty, empty);
        }
        let start = self.position(range.start);
        let first = cmp::min(count, self.buf.cap() - start);
        // SAFETY: `start` is within the buffer.
        let ptr = unsafe { self.buf.ptr().add(start) };
        (
            ptr::slice_from_raw_parts_mut(ptr, first),
            ptr::slice_from_raw_parts_mut(self.buf.ptr(), count - first),
        )
    }

    /// Moves `count` values from one position to another, both of which may
    /// wrap around. The two areas may overlap.
    ///
    /// # Safety
    ///
    /// The positions must be within the buffer and `count` at most its
    /// capacity. The source must be initialized.
    unsafe fn copy(&mut self, from: usize, to: usize, mut count: usize) {
        if from == to || count == 0 || Self::IS_ZST {
            return;
        }
        let cap = self.buf.cap();
        let ptr = self.buf.ptr();
        if count <= cap - cmp::max(from, to) {
            // SAFETY: neither area wraps around.
            unsafe { ptr::copy(ptr.add(from), ptr.add(to), count) };
            return;
        }
        let ahead = self.back_up(to, from);
        // SAFETY: each step copies within the buffer, and the order makes
        // sure that nothing is overwritten before it was copied.
        unsafe {
            if ahead >= count {
                // The target isn't inside the source: go forwards.
                let (mut from, mut to) = (from, to);
                loop {
                    let step = count.min(cap - from).min(cap - to);
                    ptr::copy(ptr.add(from), ptr.add(to), step);
                    count -= step;
                    if count == 0 {
                        return;
                    }
                    from = self.wrap(from + step);
                    to = self.wrap(to + step);
                }
            } else {
                // Go backwards, where an end of zero means the buffer's end.
                let (mut from, mut to) = (self.wrap(from + count), self.wrap(to + count));
                loop {
                    from = if from == 0 { cap } else { from };
                    to = if to == 0 { cap } else { to };
                    let step = count.min(from).min(to);
                    from -= step;
                    to -= step;
                    ptr::copy(ptr.add(from), ptr.add(to), step);
                    count -= step;
                    if count == 0 {
                        return;
                    }
                }
            }
        }
    }

    /// Restores the ring after the buffer grew from `old_cap`.
    #[inline]
    fn after_growth(&mut self, old_cap: usize) {
        // Wrapped values must continue at the end of the old buffer, or start
        // before the end of the new one. Move whichever is less.
        if self.len <= old_cap - self.head {
            return;
        }
        let first = old_cap - self.head;
        let second = self.len - first;
        let cap = self.buf.cap();
        let ptr = self.buf.ptr();
        // SAFETY: both targets are in the new part of the buffer.
        unsafe {
            if second < first && second <= cap - old_cap {
                ptr::copy_nonoverlapping(ptr, ptr.add(old_cap), second);
            } else {
                let head = cap - first;
                ptr::copy(ptr.add(self.head), ptr.add(head), first);
                self.head = head;
            }
        }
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
            let mut copy = ManuallyDrop::new(ptr::read(self));
            copy.grow_one_cold();
            ptr::write(self, ManuallyDrop::into_inner(copy));
        }
    }

    #[cold]
    #[inline(never)]
    fn grow_one_cold(&mut self) {
        let old_cap = self.buf.cap();
        self.buf.grow_one();
        self.after_growth(old_cap);
    }
}

// ── `CircVec<T>` ────────────────────────────────────────────────────────────
impl<T> CircVec<T> {
    // ── Construction ────────────────────────────────────────────────────────
    /// Creates an empty deque without allocating.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self { buf: RawBuf::new(), head: 0, len: 0 }
    }

    /// Creates an empty deque with room for at least `capacity` values.
    #[inline]
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self { buf: RawBuf::with_capacity(Self::round(capacity)), head: 0, len: 0 }
    }

    // ── Access ──────────────────────────────────────────────────────────────
    /// The number of values.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether there are no values.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The number of values that fit without reallocating.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.buf.cap()
    }

    /// The value at `index`.
    #[inline]
    pub fn get(&self, index: usize) -> Option<&T> {
        // SAFETY: the values below `len` are initialized.
        if index < self.len { Some(unsafe { &*self.slot(index) }) } else { None }
    }

    /// The value at `index`, mutably.
    #[inline]
    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        // SAFETY: the values below `len` are initialized.
        if index < self.len { Some(unsafe { &mut *self.slot(index) }) } else { None }
    }

    /// The first value.
    #[inline]
    pub fn front(&self) -> Option<&T> {
        self.get(0)
    }

    /// The first value, mutably.
    #[inline]
    pub fn front_mut(&mut self) -> Option<&mut T> {
        self.get_mut(0)
    }

    /// The last value.
    #[inline]
    pub fn back(&self) -> Option<&T> {
        self.get(self.len.wrapping_sub(1))
    }

    /// The last value, mutably.
    #[inline]
    pub fn back_mut(&mut self) -> Option<&mut T> {
        self.get_mut(self.len.wrapping_sub(1))
    }

    /// Swaps the values at two indices.
    ///
    /// # Panics
    ///
    /// Panics if either index is out of bounds.
    #[inline]
    #[track_caller]
    pub fn swap(&mut self, i: usize, j: usize) {
        assert!(i < self.len());
        assert!(j < self.len());
        // SAFETY: both slots are initialized.
        unsafe { ptr::swap(self.slot(i), self.slot(j)) };
    }

    /// The values as two slices, the second of which follows the first.
    #[inline]
    pub fn as_slices(&self) -> (&[T], &[T]) {
        let (front, back) = self.parts(0..self.len);
        // SAFETY: both parts are initialized.
        unsafe { (&*front, &*back) }
    }

    /// The values as two mutable slices, the second of which follows the
    /// first.
    #[inline]
    pub fn as_mut_slices(&mut self) -> (&mut [T], &mut [T]) {
        let (front, back) = self.parts(0..self.len);
        // SAFETY: both parts are initialized, and they don't overlap.
        unsafe { (&mut *front, &mut *back) }
    }

    /// Rearranges the buffer so that the values are in one slice.
    pub fn make_contiguous(&mut self) -> &mut [T] {
        if Self::IS_ZST {
            self.head = 0;
        }
        if !self.is_contiguous() {
            let cap = self.buf.cap();
            let ptr = self.buf.ptr();
            let head = self.head;
            let first = cap - head;
            let second = self.len - first;
            let free = cap - self.len;
            // SAFETY: the copies stay in the buffer and only overwrite free
            // slots or values that were moved before.
            unsafe {
                if free >= first {
                    // Make room for the first part before the second.
                    ptr::copy(ptr, ptr.add(first), second);
                    ptr::copy_nonoverlapping(ptr.add(head), ptr, first);
                    self.head = 0;
                } else if free >= second {
                    // Make room for the second part after the first.
                    ptr::copy(ptr.add(head), ptr.add(second), first);
                    ptr::copy_nonoverlapping(ptr, ptr.add(self.len), second);
                    self.head = second;
                } else {
                    // Close the gap, and rotate the whole.
                    ptr::copy(ptr.add(head), ptr.add(second), first);
                    self.head = 0;
                    slice::from_raw_parts_mut(ptr, self.len).rotate_left(second);
                }
            }
        }
        // SAFETY: the values are contiguous from `head` on.
        unsafe { slice::from_raw_parts_mut(self.buf.ptr().add(self.head), self.len) }
    }

    /// An iterator over references to the values.
    #[inline]
    pub fn iter(&self) -> Iter<'_, T> {
        let (front, back) = self.as_slices();
        Iter::new(front.iter(), back.iter())
    }

    /// An iterator over mutable references to the values.
    #[inline]
    pub fn iter_mut(&mut self) -> IterMut<'_, T> {
        let (front, back) = self.as_mut_slices();
        IterMut::new(front.iter_mut(), back.iter_mut())
    }

    /// An iterator over references to the values in a range.
    ///
    /// # Panics
    ///
    /// Panics if the range is out of bounds or decreasing.
    #[inline]
    #[track_caller]
    pub fn range<R: RangeBounds<usize>>(&self, range: R) -> Iter<'_, T> {
        let (front, back) = self.parts(check_range(range, self.len));
        // SAFETY: both parts are initialized.
        unsafe { Iter::new((*front).iter(), (*back).iter()) }
    }

    /// An iterator over mutable references to the values in a range.
    ///
    /// # Panics
    ///
    /// Panics if the range is out of bounds or decreasing.
    #[inline]
    #[track_caller]
    pub fn range_mut<R: RangeBounds<usize>>(&mut self, range: R) -> IterMut<'_, T> {
        let (front, back) = self.parts(check_range(range, self.len));
        // SAFETY: both parts are initialized, and they don't overlap.
        unsafe { IterMut::new((*front).iter_mut(), (*back).iter_mut()) }
    }

    /// Whether any value equals `x`.
    pub fn contains(&self, x: &T) -> bool
    where
        T: PartialEq<T>,
    {
        let (front, back) = self.as_slices();
        front.contains(x) || back.contains(x)
    }

    // ── Searching ───────────────────────────────────────────────────────────
    /// Binary searches a sorted deque for a value.
    #[inline]
    pub fn binary_search(&self, x: &T) -> Result<usize, usize>
    where
        T: Ord,
    {
        self.binary_search_by(|e| e.cmp(x))
    }

    /// Binary searches a sorted deque with a comparison function.
    pub fn binary_search_by<'a, F>(&'a self, mut f: F) -> Result<usize, usize>
    where
        F: FnMut(&'a T) -> Ordering,
    {
        let (front, back) = self.as_slices();
        match back.first().map(&mut f) {
            Some(Ordering::Equal) => Ok(front.len()),
            Some(Ordering::Less) => match back.binary_search_by(f) {
                Ok(index) => Ok(index + front.len()),
                Err(index) => Err(index + front.len()),
            },
            _ => front.binary_search_by(f),
        }
    }

    /// Binary searches a deque that is sorted by a key.
    #[inline]
    pub fn binary_search_by_key<'a, B, F>(&'a self, b: &B, mut f: F) -> Result<usize, usize>
    where
        F: FnMut(&'a T) -> B,
        B: Ord,
    {
        self.binary_search_by(|k| f(k).cmp(b))
    }

    /// The index of the first value for which `pred` returns `false`, if the
    /// deque is partitioned by it.
    pub fn partition_point<P: FnMut(&T) -> bool>(&self, mut pred: P) -> usize {
        let (front, back) = self.as_slices();
        if back.first().is_some_and(&mut pred) {
            back.partition_point(pred) + front.len()
        } else {
            front.partition_point(pred)
        }
    }

    // ── Capacity ────────────────────────────────────────────────────────────
    /// Reserves room for at least `additional` more values.
    #[inline]
    #[track_caller]
    pub fn reserve(&mut self, additional: usize) {
        if let Err(e) = self.try_reserve(additional) {
            e.handle();
        }
    }

    /// Reserves room for `additional` more values, without speculating that
    /// even more will follow.
    #[inline]
    #[track_caller]
    pub fn reserve_exact(&mut self, additional: usize) {
        if let Err(e) = self.try_reserve_exact(additional) {
            e.handle();
        }
    }

    /// Like [`reserve`](Self::reserve), but returns an error on failure.
    #[inline]
    pub fn try_reserve(&mut self, additional: usize) -> Result<(), TryReserveError> {
        // Rounding up to a power of two is at least doubling.
        self.try_reserve_exact(additional)
    }

    /// Like [`reserve_exact`](Self::reserve_exact), but returns an error on
    /// failure.
    pub fn try_reserve_exact(&mut self, additional: usize) -> Result<(), TryReserveError> {
        let old_cap = self.buf.cap();
        if additional > old_cap - self.len {
            let needed = self.len.saturating_add(additional);
            self.buf.try_grow_exact(0, Self::round(needed))?;
            self.after_growth(old_cap);
        }
        Ok(())
    }

    /// Drops as much excess capacity as possible.
    #[inline]
    pub fn shrink_to_fit(&mut self) {
        self.shrink_to(0);
    }

    /// Drops excess capacity, but keeps room for `min_capacity` values.
    pub fn shrink_to(&mut self, min_capacity: usize) {
        let cap = self.buf.cap();
        let target = Self::round(cmp::max(min_capacity, self.len));
        if Self::IS_ZST || target >= cap {
            return;
        }
        let ptr = self.buf.ptr();
        // SAFETY: the copies stay within the first `target` slots, which are
        // free where they are written, except for the values that move.
        unsafe {
            if self.len == 0 {
                self.head = 0;
            } else if !self.is_contiguous() {
                // The values wrap. Close the gap up to the new capacity.
                let first = cap - self.head;
                ptr::copy(ptr.add(self.head), ptr.add(target - first), first);
                self.head = target - first;
            } else if self.head >= target {
                ptr::copy_nonoverlapping(ptr.add(self.head), ptr, self.len);
                self.head = 0;
            } else if self.head + self.len > target {
                // The end is cut off. Wrap it around.
                let kept = target - self.head;
                ptr::copy_nonoverlapping(ptr.add(target), ptr, self.len - kept);
            }
        }
        // If shrinking unwinds, leak the values instead of misplacing them.
        let (head, len) = (mem::take(&mut self.head), mem::take(&mut self.len));
        self.buf.shrink(target);
        (self.head, self.len) = (head, len);
    }

    // ── Adding and removing one value ───────────────────────────────────────
    /// Appends a value.
    #[inline]
    pub fn push_back(&mut self, value: T) {
        let _ = self.push_back_mut(value);
    }

    /// Appends a value and returns a reference to it.
    #[inline]
    #[must_use = "if you don't need a reference to the value, use `push_back` instead"]
    pub fn push_back_mut(&mut self, value: T) -> &mut T {
        if self.len == self.buf.cap() {
            self.grow_one();
        }
        // SAFETY: the slot after the last value is free. Writing to it comes
        // last, or the compiler would assume that it can change the length.
        unsafe {
            let slot = self.slot(self.len);
            self.len += 1;
            slot.write(value);
            &mut *slot
        }
    }

    /// Prepends a value.
    #[inline]
    pub fn push_front(&mut self, value: T) {
        let _ = self.push_front_mut(value);
    }

    /// Prepends a value and returns a reference to it.
    #[inline]
    #[must_use = "if you don't need a reference to the value, use `push_front` instead"]
    pub fn push_front_mut(&mut self, value: T) -> &mut T {
        if self.len == self.buf.cap() {
            self.grow_one();
        }
        self.head = self.back_up(self.head, 1);
        self.len += 1;
        // SAFETY: the slot before the first value was free.
        unsafe {
            let slot = self.buf.ptr().add(self.head);
            slot.write(value);
            &mut *slot
        }
    }

    /// Appends a value. If the capacity is used up, this removes and returns
    /// the first value instead of growing.
    ///
    /// If the capacity is zero, `value` itself is returned.
    #[inline]
    pub fn push_back_overwrite(&mut self, value: T) -> Option<T> {
        if self.len < self.buf.cap() {
            self.push_back(value);
            return None;
        }
        if self.buf.cap() == 0 {
            return Some(value);
        }
        // SAFETY: the ring is full, so the slot after the last value is that
        // of the first.
        let old = unsafe { ptr::replace(self.buf.ptr().add(self.head), value) };
        self.head = self.position(1);
        Some(old)
    }

    /// Prepends a value. If the capacity is used up, this removes and returns
    /// the last value instead of growing.
    ///
    /// If the capacity is zero, `value` itself is returned.
    #[inline]
    pub fn push_front_overwrite(&mut self, value: T) -> Option<T> {
        if self.len < self.buf.cap() {
            self.push_front(value);
            return None;
        }
        if self.buf.cap() == 0 {
            return Some(value);
        }
        self.head = self.back_up(self.head, 1);
        // SAFETY: the ring is full, so the slot before the first value is
        // that of the last.
        Some(unsafe { ptr::replace(self.buf.ptr().add(self.head), value) })
    }

    /// Removes and returns the first value.
    #[inline]
    pub fn pop_front(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let old = self.head;
        self.head = self.position(1);
        self.len -= 1;
        // SAFETY: the slot was that of the first value. The hint restates an
        // invariant so that a following push doesn't check the capacity.
        unsafe {
            core::hint::assert_unchecked(self.len < self.buf.cap());
            Some(self.buf.ptr().add(old).read())
        }
    }

    /// Removes and returns the last value.
    #[inline]
    pub fn pop_back(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        // SAFETY: the slot was that of the last value. For the hint see
        // `pop_front`.
        unsafe {
            core::hint::assert_unchecked(self.len < self.buf.cap());
            Some(self.slot(self.len).read())
        }
    }

    /// Removes and returns the first value if `predicate` returns `true`.
    #[inline]
    pub fn pop_front_if(&mut self, predicate: impl FnOnce(&mut T) -> bool) -> Option<T> {
        let first = self.front_mut()?;
        if predicate(first) { self.pop_front() } else { None }
    }

    /// Removes and returns the last value if `predicate` returns `true`.
    #[inline]
    pub fn pop_back_if(&mut self, predicate: impl FnOnce(&mut T) -> bool) -> Option<T> {
        let last = self.back_mut()?;
        if predicate(last) { self.pop_back() } else { None }
    }

    /// Inserts a value at `index`, shifting the values on the shorter side.
    ///
    /// # Panics
    ///
    /// Panics if `index > len`.
    #[inline]
    #[track_caller]
    pub fn insert(&mut self, index: usize, value: T) {
        let _ = self.insert_mut(index, value);
    }

    /// Inserts a value at `index` and returns a reference to it.
    ///
    /// # Panics
    ///
    /// Panics if `index > len`.
    #[track_caller]
    #[must_use = "if you don't need a reference to the value, use `insert` instead"]
    pub fn insert_mut(&mut self, index: usize, value: T) -> &mut T {
        assert!(index <= self.len(), "index out of bounds");
        if self.len == self.buf.cap() {
            self.grow_one();
        }
        let after = self.len - index;
        // SAFETY: there is a free slot on both sides of the values.
        unsafe {
            if after < index {
                self.copy(self.position(index), self.position(index + 1), after);
            } else {
                let head = self.head;
                self.head = self.back_up(head, 1);
                self.copy(head, self.head, index);
            }
            self.len += 1;
            let slot = self.slot(index);
            slot.write(value);
            &mut *slot
        }
    }

    /// Removes and returns the value at `index`, shifting the values on the
    /// shorter side.
    pub fn remove(&mut self, index: usize) -> Option<T> {
        if index >= self.len {
            return None;
        }
        let after = self.len - index - 1;
        // SAFETY: the value moves out, and its slot is filled or cut off.
        unsafe {
            let value = self.slot(index).read();
            if after < index {
                self.copy(self.position(index + 1), self.position(index), after);
            } else {
                let head = self.head;
                self.head = self.position(1);
                self.copy(head, self.head, index);
            }
            self.len -= 1;
            Some(value)
        }
    }

    /// Removes and returns the value at `index`, moving the first value there.
    pub fn swap_remove_front(&mut self, index: usize) -> Option<T> {
        if index >= self.len {
            return None;
        }
        if index != 0 {
            self.swap(index, 0);
        }
        self.pop_front()
    }

    /// Removes and returns the value at `index`, moving the last value there.
    pub fn swap_remove_back(&mut self, index: usize) -> Option<T> {
        let len = self.len;
        if index >= len {
            return None;
        }
        if index != len - 1 {
            self.swap(index, len - 1);
        }
        self.pop_back()
    }

    // ── Removing many values ────────────────────────────────────────────────
    /// Keeps the first `len` values and drops the rest.
    pub fn truncate(&mut self, len: usize) {
        if len < self.len {
            let rest = self.parts(len..self.len);
            self.len = len;
            // SAFETY: these values were just cut off.
            unsafe { drop_parts(rest) };
        }
    }

    /// Keeps the last `len` values and drops the rest.
    pub fn retain_back(&mut self, len: usize) {
        if len < self.len {
            let rest = self.parts(0..self.len - len);
            self.head = self.position(self.len - len);
            self.len = len;
            // SAFETY: these values were just cut off.
            unsafe { drop_parts(rest) };
        }
    }

    /// Drops every value, but keeps the capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.truncate(0);
        self.head = 0;
    }

    /// Keeps the values for which `f` returns `true`.
    #[inline]
    pub fn retain<F: FnMut(&T) -> bool>(&mut self, mut f: F) {
        self.retain_mut(|value| f(value));
    }

    /// Keeps the values for which `f` returns `true`, which may modify them.
    pub fn retain_mut<F: FnMut(&mut T) -> bool>(&mut self, mut f: F) {
        /// Closes the gap if `f` or a destructor panics, and sets the length.
        struct Gap<'a, T> {
            ring: &'a mut CircVec<T>,
            read: usize,
            write: usize,
            len: usize,
        }

        impl<T> Drop for Gap<'_, T> {
            fn drop(&mut self) {
                let rest = self.len - self.read;
                let ring = &mut *self.ring;
                // SAFETY: the values from `read` on are live, and those
                // between `write` and `read` are not.
                unsafe { ring.copy(ring.position(self.read), ring.position(self.write), rest) };
                ring.len = self.write + rest;
            }
        }

        let len = self.len;
        // Nothing moves until the first removal.
        let Some(first) = self.iter_mut().position(|value| !f(value)) else { return };
        let mut gap = Gap { ring: self, read: first + 1, write: first, len };
        gap.ring.len = 0;
        // SAFETY: `write < read <= len` throughout, and every value is read
        // out of its slot at most once.
        unsafe {
            gap.ring.slot(first).drop_in_place();
            if mem::needs_drop::<T>() {
                while gap.read < len {
                    let value = gap.ring.slot(gap.read);
                    if f(&mut *value) {
                        ptr::copy_nonoverlapping(value, gap.ring.slot(gap.write), 1);
                        gap.write += 1;
                        gap.read += 1;
                    } else {
                        gap.read += 1;
                        value.drop_in_place();
                    }
                }
            } else {
                // Without destructors a removed value can simply be
                // overwritten, so the loop needs no unpredictable branch.
                while gap.read < len {
                    let value = gap.ring.slot(gap.read);
                    let keep = f(&mut *value);
                    ptr::copy(value, gap.ring.slot(gap.write), 1);
                    gap.write += usize::from(keep);
                    gap.read += 1;
                }
            }
        }
    }

    /// Removes a range and returns an iterator over the removed values.
    ///
    /// # Panics
    ///
    /// Panics if the range is out of bounds or decreasing.
    #[inline]
    #[track_caller]
    pub fn drain<R: RangeBounds<usize>>(&mut self, range: R) -> Drain<'_, T> {
        let range = check_range(range, self.len);
        Drain::new(self, range)
    }

    /// Splits off the values from `at` on into a new deque.
    ///
    /// # Panics
    ///
    /// Panics if `at > len`.
    #[track_caller]
    #[must_use = "use `.truncate()` if you don't need the other half"]
    pub fn split_off(&mut self, at: usize) -> Self {
        let len = self.len;
        assert!(at <= len, "`at` out of bounds");
        let mut other = Self::with_capacity(len - at);
        let (front, back) = self.parts(at..len);
        // SAFETY: the values move to `other`, which has room for them.
        unsafe {
            self.len = at;
            other.append_parts(front, back);
        }
        other
    }

    /// Moves every value of `other` to the end of `self`.
    pub fn append(&mut self, other: &mut Self) {
        self.reserve(other.len);
        let (front, back) = other.parts(0..other.len);
        // SAFETY: the values move to `self`, which has room for them.
        unsafe {
            other.len = 0;
            other.head = 0;
            self.append_parts(front, back);
        }
    }

    /// Moves values from two slices to the end.
    ///
    /// # Safety
    ///
    /// There must be room for the values, and they must not be used again.
    unsafe fn append_parts(&mut self, front: *const [T], back: *const [T]) {
        for part in [front, back] {
            let first = cmp::min(part.len(), self.buf.cap() - self.position(self.len));
            // SAFETY: guaranteed by the caller.
            unsafe {
                ptr::copy_nonoverlapping(part.cast(), self.slot(self.len), first);
                let rest = part.cast::<T>().add(first);
                ptr::copy_nonoverlapping(rest, self.buf.ptr(), part.len() - first);
            }
            self.len += part.len();
        }
    }

    // ── Rearranging ─────────────────────────────────────────────────────────
    /// Moves the first `n` values to the end.
    ///
    /// # Panics
    ///
    /// Panics if `n > len`.
    #[track_caller]
    pub fn rotate_left(&mut self, n: usize) {
        assert!(n <= self.len());
        let k = self.len - n;
        // SAFETY: `n` and `k` are at most the length.
        unsafe { if n <= k { self.move_front(n) } else { self.move_back(k) } }
    }

    /// Moves the last `n` values to the front.
    ///
    /// # Panics
    ///
    /// Panics if `n > len`.
    #[track_caller]
    pub fn rotate_right(&mut self, n: usize) {
        assert!(n <= self.len());
        let k = self.len - n;
        // SAFETY: `n` and `k` are at most the length.
        unsafe { if n <= k { self.move_back(n) } else { self.move_front(k) } }
    }

    /// # Safety
    ///
    /// `count` must be at most half the length.
    unsafe fn move_front(&mut self, count: usize) {
        // SAFETY: the target is free, or is the source if the ring is full.
        unsafe { self.copy(self.head, self.position(self.len), count) };
        self.head = self.position(count);
    }

    /// # Safety
    ///
    /// `count` must be at most half the length.
    unsafe fn move_back(&mut self, count: usize) {
        self.head = self.back_up(self.head, count);
        // SAFETY: the target is free, or is the source if the ring is full.
        unsafe { self.copy(self.position(self.len), self.head, count) };
    }

    // ── Adding many values ──────────────────────────────────────────────────
    /// Resizes to `new_len`, filling with the results of `generator`.
    pub fn resize_with(&mut self, new_len: usize, mut generator: impl FnMut() -> T) {
        match new_len.checked_sub(self.len) {
            Some(additional) => self.extend_iter((0..additional).map(|_| generator())),
            None => self.truncate(new_len),
        }
    }

    /// Resizes to `new_len`, filling with clones of `value`.
    pub fn resize(&mut self, new_len: usize, value: T)
    where
        T: Clone,
    {
        if new_len > self.len {
            let additional = new_len - self.len;
            self.reserve(additional);
            self.extend_iter((1..additional).map(|_| value.clone()));
            self.push_back(value);
        } else {
            self.truncate(new_len);
        }
    }

    /// Appends the values of an iterator.
    #[inline]
    fn extend_iter<I: Iterator<Item = T>>(&mut self, mut iter: I) {
        let (lower, upper) = iter.size_hint();
        self.reserve(lower);
        if upper != Some(lower) {
            // The length isn't known, so check the capacity every time.
            iter.for_each(|value| self.push_back(value));
        } else if lower > 0 {
            // Fill the free slots up to the end of the buffer, then the rest.
            // `take` makes sure that there are no more than announced.
            let tail = self.position(self.len);
            let first = self.buf.cap() - tail;
            // SAFETY: there is room for `lower` values.
            unsafe {
                if lower <= first {
                    self.fill(tail, iter.take(lower));
                } else {
                    self.fill(tail, iter.by_ref().take(first));
                    self.fill(0, iter.take(lower - first));
                }
            }
        }
    }

    /// Appends clones of the values of another deque to an empty one.
    fn extend_cloned(&mut self, other: &Self)
    where
        T: Clone,
    {
        debug_assert!(self.len == 0 && self.head == 0);
        self.reserve(other.len);
        let (front, back) = other.as_slices();
        // SAFETY: there is room for the clones, and nothing wraps around.
        unsafe {
            self.fill(0, front.iter().cloned());
            self.fill(front.len(), back.iter().cloned());
        }
    }

    /// Writes values to consecutive free slots after the last value.
    ///
    /// # Safety
    ///
    /// The free slots from `start` on must be as many as `iter` may yield.
    /// `start` must be the position after the last value unless `iter` is
    /// empty.
    #[inline]
    unsafe fn fill(&mut self, start: usize, iter: impl Iterator<Item = T>) {
        /// Commits the values that were written, even if `iter` panics.
        struct Commit<'a> {
            len: &'a mut usize,
            count: usize,
        }

        impl Drop for Commit<'_> {
            #[inline]
            fn drop(&mut self) {
                *self.len += self.count;
            }
        }

        // SAFETY: `start` is within the buffer.
        let ptr = unsafe { self.buf.ptr().add(start) };
        let mut commit = Commit { len: &mut self.len, count: 0 };
        let count = &mut commit.count;
        iter.for_each(|value| {
            // SAFETY: guaranteed by the caller.
            unsafe { ptr.add(*count).write(value) };
            *count += 1;
        });
    }
}

// ── Helpers ─────────────────────────────────────────────────────────────────
/// Drops the values of two slices, the second even if the first panics.
///
/// # Safety
///
/// The values must be initialized and never be used again.
unsafe fn drop_parts<T>((front, back): (*mut [T], *mut [T])) {
    struct DropPart<T>(*mut [T]);

    impl<T> Drop for DropPart<T> {
        fn drop(&mut self) {
            // SAFETY: guaranteed by the caller of `drop_parts`.
            unsafe { self.0.drop_in_place() };
        }
    }

    if mem::needs_drop::<T>() {
        let _back = DropPart(back);
        // SAFETY: guaranteed by the caller.
        unsafe { front.drop_in_place() };
    }
}

/// Resolves a range against a length, with the panics of slice indexing.
#[inline]
#[track_caller]
fn check_range<R: RangeBounds<usize>>(range: R, len: usize) -> Range<usize> {
    let start = range.start_bound().cloned();
    // Indexing a slice of zero-sized values does exactly the right checks.
    // SAFETY: a slice of `()` needs no memory, so any length is fine.
    let slice = unsafe { slice::from_raw_parts(NonNull::<()>::dangling().as_ptr(), len) };
    let count = slice[(start, range.end_bound().cloned())].len();
    let start = match start {
        Bound::Included(start) => start,
        Bound::Excluded(start) => start + 1,
        Bound::Unbounded => 0,
    };
    start..start + count
}
