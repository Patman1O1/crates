//! A first-in, first-out queue.
//!
//! [`Queue`] is a growable ring buffer. The standard library has no type that
//! is only a queue, so this is modelled on its closest counterpart,
//! [`std::collections::VecDeque`]: methods and trait implementations that make
//! sense for a queue have the same semantics, under the names that
//! [`BinaryHeap`](std::collections::BinaryHeap) uses for them (`push`, `pop`
//! and `peek`).
//!
//! The capacity is always a power of two, so that positions wrap around with
//! a single bit mask.
//!
//! ```
//! use queue::Queue;
//!
//! let mut queue = Queue::new();
//! queue.push("first");
//! queue.push("second");
//! assert_eq!(queue.peek(), Some(&"first"));
//! assert_eq!(queue.pop(), Some("first"));
//! assert_eq!(queue.pop(), Some("second"));
//! assert_eq!(queue.pop(), None);
//! ```

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    cmp,
    mem::{self, ManuallyDrop},
    ops::Range,
    ptr,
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

// ── `struct Queue<T>` ───────────────────────────────────────────────────────
/// A first-in, first-out queue. See the [crate documentation](crate).
pub struct Queue<T> {
    buf: RawBuf<T>,
    /// The position of the first value. It is below the capacity, or zero if
    /// the capacity is zero.
    head: usize,
    len: usize,
}

// ── Positions ───────────────────────────────────────────────────────────────
// An *index* counts from the first value, and a *position* from the start of
// the buffer.
impl<T> Queue<T> {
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

// ── `Queue<T>` ──────────────────────────────────────────────────────────────
impl<T> Queue<T> {
    // ── Construction ────────────────────────────────────────────────────────
    // ── Construction ────────────────────────────────────────────────────────
    /// Creates an empty queue without allocating.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self { buf: RawBuf::new(), head: 0, len: 0 }
    }

    /// Creates an empty queue with room for at least `capacity` values.
    #[inline]
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self { buf: RawBuf::with_capacity(Self::round(capacity)), head: 0, len: 0 }
    }

    // ── Adding and removing one value ───────────────────────────────────────
    // ── Adding and removing one value ───────────────────────────────────────
    /// Appends a value.
    #[inline]
    pub fn push(&mut self, value: T) {
        let _ = self.push_mut(value);
    }

    /// Appends a value and returns a reference to it.
    #[inline]
    #[must_use = "if you don't need a reference to the value, use `push` instead"]
    pub fn push_mut(&mut self, value: T) -> &mut T {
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

    /// Removes and returns the first value.
    #[inline]
    pub fn pop(&mut self) -> Option<T> {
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

    /// Removes and returns the first value if `predicate` returns `true`.
    #[inline]
    pub fn pop_if(&mut self, predicate: impl FnOnce(&mut T) -> bool) -> Option<T> {
        let first = self.peek_mut()?;
        if predicate(first) { self.pop() } else { None }
    }

    // ── Access ──────────────────────────────────────────────────────────────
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

    /// The first value, which is the next to be removed.
    #[inline]
    pub fn peek(&self) -> Option<&T> {
        // SAFETY: the first value is initialized if there is one.
        if self.len > 0 { Some(unsafe { &*self.buf.ptr().add(self.head) }) } else { None }
    }

    /// The first value, mutably.
    #[inline]
    pub fn peek_mut(&mut self) -> Option<&mut T> {
        // SAFETY: the first value is initialized if there is one.
        if self.len > 0 { Some(unsafe { &mut *self.buf.ptr().add(self.head) }) } else { None }
    }

    /// The last value, which was the last to be added.
    #[inline]
    pub fn back(&self) -> Option<&T> {
        // SAFETY: the last value is initialized if there is one.
        if self.len > 0 { Some(unsafe { &*self.slot(self.len - 1) }) } else { None }
    }

    /// The last value, mutably.
    #[inline]
    pub fn back_mut(&mut self) -> Option<&mut T> {
        // SAFETY: the last value is initialized if there is one.
        if self.len > 0 { Some(unsafe { &mut *self.slot(self.len - 1) }) } else { None }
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

    /// Whether any value equals `x`.
    pub fn contains(&self, x: &T) -> bool
    where
        T: PartialEq<T>,
    {
        let (front, back) = self.as_slices();
        front.contains(x) || back.contains(x)
    }

    // ── Capacity ────────────────────────────────────────────────────────────
    /// The number of values that fit without reallocating.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.buf.cap()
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

    // ── Removing many values ────────────────────────────────────────────────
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
            ring: &'a mut Queue<T>,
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

    /// Removes every value and returns them as an iterator, first to last.
    #[inline]
    pub fn drain(&mut self) -> Drain<'_, T> {
        Drain::new(self, 0..self.len)
    }

    // ── Adding many values ──────────────────────────────────────────────────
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

    /// Appends the values of an iterator.
    #[inline]
    fn extend_iter<I: Iterator<Item = T>>(&mut self, mut iter: I) {
        let (lower, upper) = iter.size_hint();
        self.reserve(lower);
        if upper != Some(lower) {
            // The length isn't known, so check the capacity every time.
            iter.for_each(|value| self.push(value));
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

    /// Appends clones of the values of another queue to an empty one.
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
