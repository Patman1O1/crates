//! A contiguous growable array with the API of [`std::vec::Vec`].
//!
//! [`Vec`] has every stable method and trait implementation of the standard
//! type as of Rust 1.100, including custom allocators, with the same
//! semantics and panics. The differences are:
//!
//! - `try_reserve` returns this crate's own [`TryReserveError`], because the
//!   standard one can't be constructed outside `std`.
//! - A `Vec<&'a T>` must not be dropped after `'a` ends, because the
//!   `#[may_dangle]` attribute that `std` uses to allow that is unstable.
//! - Implementations that `std` puts on *its own* types for its `Vec`, such
//!   as `From<std::string::String>`, are here wherever coherence allows.
//!
//! ```
//! use vec::Vec;
//!
//! let mut v = Vec::from([1, 2, 3]);
//! v.push(4);
//! assert_eq!(v, [1, 2, 3, 4]);
//! assert_eq!(v.iter().sum::<i32>(), 10);
//! ```

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    cmp,
    mem::{self, ManuallyDrop, MaybeUninit},
    ops::{Bound, Range, RangeBounds},
    ptr::{self, NonNull},
    slice,
};
use std::alloc::{Allocator, Global};

use raw::RawBuf;

// ── Modules ─────────────────────────────────────────────────────────────────
mod drain;
mod extract_if;
mod into_iter;
mod raw;
mod splice;
mod traits;

pub use drain::Drain;
pub use extract_if::ExtractIf;
pub use into_iter::IntoIter;
pub use raw::TryReserveError;
pub use splice::Splice;

// ── `vec!` ──────────────────────────────────────────────────────────────────
/// Creates a [`Vec`] from a list of values, or from a value and a length.
///
/// ```
/// assert_eq!(vec::vec![1, 2, 3], [1, 2, 3]);
/// assert_eq!(vec::vec![7; 3], [7, 7, 7]);
/// ```
#[macro_export]
macro_rules! vec {
    () => { $crate::Vec::new() };
    ($value:expr; $len:expr) => { $crate::from_elem($value, $len) };
    ($($value:expr),+ $(,)?) => { $crate::Vec::from([$($value),+]) };
}

#[doc(hidden)]
#[inline]
pub fn from_elem<T: Clone>(value: T, len: usize) -> Vec<T> {
    let mut this = Vec::with_capacity(len);
    this.extend_with(len, value);
    this
}

// ── `struct Vec<T, A>` ──────────────────────────────────────────────────────
/// A contiguous growable array. See the [crate documentation](crate).
pub struct Vec<T, A: Allocator = Global> {
    buf: RawBuf<T, A>,
    len: usize,
}

// ── `Vec<T>` ────────────────────────────────────────────────────────────────
impl<T> Vec<T> {
    /// Creates an empty `Vec` without allocating.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self::new_in(Global)
    }

    /// Creates an empty `Vec` with room for at least `capacity` values.
    #[inline]
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self::with_capacity_in(capacity, Global)
    }

    /// Creates a `Vec` from a pointer, a length and a capacity.
    ///
    /// # Safety
    ///
    /// The same as [`std::vec::Vec::from_raw_parts`].
    #[inline]
    pub const unsafe fn from_raw_parts(ptr: *mut T, length: usize, capacity: usize) -> Self {
        // SAFETY: guaranteed by the caller.
        unsafe { Self::from_raw_parts_in(ptr, length, capacity, Global) }
    }

    /// Creates a `Vec` from a [`NonNull`] pointer, a length and a capacity.
    ///
    /// # Safety
    ///
    /// The same as [`std::vec::Vec::from_parts`].
    #[inline]
    pub const unsafe fn from_parts(ptr: NonNull<T>, length: usize, capacity: usize) -> Self {
        // SAFETY: guaranteed by the caller.
        unsafe { Self::from_parts_in(ptr, length, capacity, Global) }
    }

    /// Creates a `Vec` of `length` values, where the value at `i` is `f(i)`.
    #[inline]
    pub fn from_fn<F: FnMut(usize) -> T>(length: usize, f: F) -> Self {
        (0..length).map(f).collect()
    }

    /// Decomposes the `Vec` into its pointer, length and capacity.
    #[inline]
    #[must_use = "losing the pointer will leak memory"]
    pub const fn into_raw_parts(self) -> (*mut T, usize, usize) {
        let (ptr, len, cap) = self.into_parts();
        (ptr.as_ptr(), len, cap)
    }

    /// Decomposes the `Vec` into its [`NonNull`] pointer, length and capacity.
    #[inline]
    #[must_use = "losing the pointer will leak memory"]
    pub const fn into_parts(self) -> (NonNull<T>, usize, usize) {
        let (ptr, len, cap, Global) = self.into_parts_with_allocator();
        (ptr, len, cap)
    }
}

// ── `Vec<T, A>` ─────────────────────────────────────────────────────────────
impl<T, A: Allocator> Vec<T, A> {
    // ── Construction ────────────────────────────────────────────────────────
    /// Creates an empty `Vec` that will allocate with `alloc`.
    #[inline]
    #[must_use]
    pub const fn new_in(alloc: A) -> Self {
        Self { buf: RawBuf::new_in(alloc), len: 0 }
    }

    /// Creates an empty `Vec` with room for at least `capacity` values,
    /// allocated with `alloc`.
    #[inline]
    #[must_use]
    pub fn with_capacity_in(capacity: usize, alloc: A) -> Self {
        Self { buf: RawBuf::with_capacity_in(capacity, alloc), len: 0 }
    }

    /// Creates a `Vec` from a pointer, a length, a capacity and an allocator.
    ///
    /// # Safety
    ///
    /// The same as [`std::vec::Vec::from_raw_parts_in`].
    #[inline]
    pub const unsafe fn from_raw_parts_in(
        ptr: *mut T,
        length: usize,
        capacity: usize,
        alloc: A,
    ) -> Self {
        // SAFETY: the caller guarantees that `ptr` came from a `Vec`, whose
        // pointers are never null.
        unsafe { Self::from_parts_in(NonNull::new_unchecked(ptr), length, capacity, alloc) }
    }

    /// Creates a `Vec` from a [`NonNull`] pointer, a length, a capacity and an
    /// allocator.
    ///
    /// # Safety
    ///
    /// The same as [`std::vec::Vec::from_parts_in`].
    #[inline]
    pub const unsafe fn from_parts_in(
        ptr: NonNull<T>,
        length: usize,
        capacity: usize,
        alloc: A,
    ) -> Self {
        // SAFETY: guaranteed by the caller.
        Self { buf: unsafe { RawBuf::from_parts_in(ptr, capacity, alloc) }, len: length }
    }

    /// Decomposes the `Vec` into its pointer, length, capacity and allocator.
    #[inline]
    #[must_use = "losing the pointer will leak memory"]
    pub const fn into_raw_parts_with_allocator(self) -> (*mut T, usize, usize, A) {
        let this = ManuallyDrop::new(self);
        // SAFETY: `ManuallyDrop<Self>` has the layout of `Self`, and `this` is
        // never used or dropped after its allocator is moved out.
        unsafe {
            let this = &*(&raw const this).cast::<Self>();
            (this.buf.ptr(), this.len, this.buf.cap(), this.buf.take_allocator())
        }
    }

    /// Decomposes the `Vec` into its [`NonNull`] pointer, length, capacity and
    /// allocator.
    #[inline]
    #[must_use = "losing the pointer will leak memory"]
    pub const fn into_parts_with_allocator(self) -> (NonNull<T>, usize, usize, A) {
        let this = ManuallyDrop::new(self);
        // SAFETY: `ManuallyDrop<Self>` has the layout of `Self`, and `this` is
        // never used or dropped after its allocator is moved out.
        unsafe {
            let this = &*(&raw const this).cast::<Self>();
            (this.buf.non_null(), this.len, this.buf.cap(), this.buf.take_allocator())
        }
    }

    // ── Access ──────────────────────────────────────────────────────────────
    /// The number of values that fit without reallocating.
    #[inline]
    pub const fn capacity(&self) -> usize {
        self.buf.cap()
    }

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

    /// The allocator.
    #[inline]
    pub const fn allocator(&self) -> &A {
        self.buf.allocator()
    }

    /// A pointer to the first value.
    #[inline]
    pub const fn as_ptr(&self) -> *const T {
        self.buf.ptr()
    }

    /// A mutable pointer to the first value.
    #[inline]
    pub const fn as_mut_ptr(&mut self) -> *mut T {
        self.buf.ptr()
    }

    /// The values as a slice.
    #[inline]
    pub const fn as_slice(&self) -> &[T] {
        // SAFETY: the first `len` values are initialized.
        unsafe { slice::from_raw_parts(self.as_ptr(), self.len) }
    }

    /// The values as a mutable slice.
    #[inline]
    pub const fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: the first `len` values are initialized.
        unsafe { slice::from_raw_parts_mut(self.as_mut_ptr(), self.len) }
    }

    /// The unused capacity, as a slice of uninitialized values.
    #[inline]
    pub const fn spare_capacity_mut(&mut self) -> &mut [MaybeUninit<T>] {
        // SAFETY: the buffer has room for `cap` values.
        unsafe {
            let ptr = self.as_mut_ptr().add(self.len).cast();
            slice::from_raw_parts_mut(ptr, self.capacity() - self.len)
        }
    }

    /// Sets the length without touching any value.
    ///
    /// # Safety
    ///
    /// `new_len` must be at most the capacity, and the first `new_len` values
    /// must be initialized.
    #[inline]
    pub const unsafe fn set_len(&mut self, new_len: usize) {
        debug_assert!(new_len <= self.capacity());
        self.len = new_len;
    }

    /// Gives up ownership and returns the values as a slice that is never
    /// freed.
    #[inline]
    pub fn leak<'a>(self) -> &'a mut [T]
    where
        A: 'a,
    {
        let mut this = ManuallyDrop::new(self);
        // SAFETY: the values are never moved or freed from here on.
        unsafe { slice::from_raw_parts_mut(this.as_mut_ptr(), this.len) }
    }

    /// Converts the `Vec` into a boxed slice, dropping any excess capacity.
    #[inline]
    pub fn into_boxed_slice(mut self) -> Box<[T], A> {
        self.shrink_to_fit();
        let (ptr, len, _, alloc) = self.into_raw_parts_with_allocator();
        // SAFETY: the allocation holds exactly `len` initialized values.
        unsafe { Box::from_raw_in(ptr::slice_from_raw_parts_mut(ptr, len), alloc) }
    }

    // ── Capacity ────────────────────────────────────────────────────────────
    /// Reserves room for at least `additional` more values.
    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        if additional > self.capacity() - self.len {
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
        if additional > self.capacity() - self.len {
            self.buf.try_grow(self.len, additional)
        } else {
            Ok(())
        }
    }

    /// Like [`reserve_exact`](Self::reserve_exact), but returns an error on
    /// failure.
    #[inline]
    pub fn try_reserve_exact(&mut self, additional: usize) -> Result<(), TryReserveError> {
        if additional > self.capacity() - self.len {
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

    // ── Adding and removing one value ───────────────────────────────────────
    /// Appends a value.
    #[inline]
    pub fn push(&mut self, value: T) {
        let _ = self.push_mut(value);
    }

    /// Appends a value and returns a reference to it.
    #[inline]
    #[must_use = "if you don't need a reference to the value, use `Vec::push` instead"]
    pub fn push_mut(&mut self, value: T) -> &mut T {
        let len = self.len;
        if len == self.capacity() {
            self.grow_one();
        }
        // SAFETY: there is room for a value at `len`.
        unsafe {
            let slot = self.as_mut_ptr().add(len);
            slot.write(value);
            self.len = len + 1;
            &mut *slot
        }
    }

    /// Makes room for one more value if the capacity is used up.
    #[inline(always)]
    fn grow_one(&mut self) {
        if size_of::<A>() != 0 {
            return self.buf.grow_one();
        }
        // Growing a copy means that no pointer to `self` ever escapes into a
        // call that isn't inlined. That lets the compiler keep the fields in
        // registers while values are pushed in a loop.
        // SAFETY: exactly one of the two copies is used afterwards: `self` if
        // growing panics, which leaves the buffer as it was, or the new one.
        // The allocator has no state that could have changed.
        unsafe {
            let mut buf = ManuallyDrop::new(ptr::read(&self.buf));
            buf.grow_one();
            ptr::write(&mut self.buf, ManuallyDrop::into_inner(buf));
        }
    }

    /// Removes and returns the last value.
    #[inline]
    pub fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        // SAFETY: the value at the old last index is initialized, and the
        // length was reduced below it. The hint restates an invariant so that
        // a following `push` doesn't have to check the capacity.
        unsafe {
            core::hint::assert_unchecked(self.len < self.capacity());
            Some(self.as_ptr().add(self.len).read())
        }
    }

    /// Removes and returns the last value if `predicate` returns `true`.
    #[inline]
    pub fn pop_if(&mut self, predicate: impl FnOnce(&mut T) -> bool) -> Option<T> {
        let last = self.last_mut()?;
        if predicate(last) { self.pop() } else { None }
    }

    /// Inserts a value at `index`, shifting everything after it.
    ///
    /// # Panics
    ///
    /// Panics if `index > len`.
    #[inline]
    #[track_caller]
    pub fn insert(&mut self, index: usize, element: T) {
        let _ = self.insert_mut(index, element);
    }

    /// Inserts a value at `index` and returns a reference to it.
    ///
    /// # Panics
    ///
    /// Panics if `index > len`.
    #[inline]
    #[track_caller]
    #[must_use = "if you don't need a reference to the value, use `Vec::insert` instead"]
    pub fn insert_mut(&mut self, index: usize, element: T) -> &mut T {
        #[cold]
        #[inline(never)]
        #[track_caller]
        fn fail(index: usize, len: usize) -> ! {
            panic!("insertion index (is {index}) should be <= len (is {len})");
        }

        let len = self.len;
        if index > len {
            fail(index, len);
        }
        if len == self.capacity() {
            self.grow_one();
        }
        // SAFETY: there is room for `len + 1` values and `index <= len`.
        unsafe {
            let slot = self.as_mut_ptr().add(index);
            if index < len {
                ptr::copy(slot, slot.add(1), len - index);
            }
            slot.write(element);
            self.len = len + 1;
            &mut *slot
        }
    }

    /// Removes and returns the value at `index`, shifting everything after it.
    ///
    /// # Panics
    ///
    /// Panics if `index >= len`.
    #[inline]
    #[track_caller]
    pub fn remove(&mut self, index: usize) -> T {
        #[cold]
        #[inline(never)]
        #[track_caller]
        fn fail(index: usize, len: usize) -> ! {
            panic!("removal index (is {index}) should be < len (is {len})");
        }

        let len = self.len;
        if index >= len {
            fail(index, len);
        }
        // SAFETY: `index < len`, and the hole is closed before anything else.
        unsafe {
            let slot = self.as_mut_ptr().add(index);
            let value = slot.read();
            ptr::copy(slot.add(1), slot, len - index - 1);
            self.len = len - 1;
            value
        }
    }

    /// Removes and returns the value at `index`, moving the last value there.
    ///
    /// # Panics
    ///
    /// Panics if `index >= len`.
    #[inline]
    #[track_caller]
    pub fn swap_remove(&mut self, index: usize) -> T {
        #[cold]
        #[inline(never)]
        #[track_caller]
        fn fail(index: usize, len: usize) -> ! {
            panic!("swap_remove index (is {index}) should be < len (is {len})");
        }

        let len = self.len;
        if index >= len {
            fail(index, len);
        }
        // SAFETY: `index < len`, so both slots are initialized.
        unsafe {
            let slot = self.as_mut_ptr().add(index);
            let value = slot.read();
            ptr::copy(self.as_ptr().add(len - 1), slot, 1);
            self.len = len - 1;
            value
        }
    }

    // ── Removing many values ────────────────────────────────────────────────
    /// Keeps the first `len` values and drops the rest.
    #[inline]
    pub fn truncate(&mut self, len: usize) {
        if len > self.len {
            return;
        }
        // SAFETY: the tail is initialized, and the length is reduced first so
        // that a panicking destructor can't cause a double drop.
        unsafe {
            let tail = ptr::slice_from_raw_parts_mut(self.as_mut_ptr().add(len), self.len - len);
            self.len = len;
            tail.drop_in_place();
        }
    }

    /// Drops every value, but keeps the capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.truncate(0);
    }

    /// Keeps the values for which `f` returns `true`.
    #[inline]
    pub fn retain<F: FnMut(&T) -> bool>(&mut self, mut f: F) {
        self.retain_mut(|value| f(value));
    }

    /// Keeps the values for which `f` returns `true`, which may modify them.
    pub fn retain_mut<F: FnMut(&mut T) -> bool>(&mut self, mut f: F) {
        let len = self.len;
        let ptr = self.as_mut_ptr();

        // Nothing moves until the first removal.
        let mut read = 0;
        // SAFETY: `read < len`, and the vector is untouched so far.
        while read < len && f(unsafe { &mut *ptr.add(read) }) {
            read += 1;
        }
        if read == len {
            return;
        }

        // From here on `gap` keeps the vector valid if `f` or a destructor
        // panics: everything before `write` and from `read` on is live.
        let mut gap = Gap { vec: self, read: read + 1, write: read, len };
        gap.vec.len = 0;
        // SAFETY: `write < read <= len` throughout, and every value is read
        // out of its slot at most once.
        unsafe {
            ptr.add(read).drop_in_place();
            if mem::needs_drop::<T>() {
                while gap.read < len {
                    let value = ptr.add(gap.read);
                    if f(&mut *value) {
                        ptr::copy_nonoverlapping(value, ptr.add(gap.write), 1);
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
                    let value = ptr.add(gap.read);
                    let keep = f(&mut *value);
                    ptr::copy(value, ptr.add(gap.write), 1);
                    gap.write += usize::from(keep);
                    gap.read += 1;
                }
            }
        }
    }

    /// Removes all but the first of consecutive values with the same key.
    #[inline]
    pub fn dedup_by_key<F: FnMut(&mut T) -> K, K: PartialEq>(&mut self, mut key: F) {
        self.dedup_by(|a, b| key(a) == key(b));
    }

    /// Removes all but the first of consecutive values for which
    /// `same_bucket(current, previous)` returns `true`.
    pub fn dedup_by<F: FnMut(&mut T, &mut T) -> bool>(&mut self, mut same_bucket: F) {
        let len = self.len;
        let ptr = self.as_mut_ptr();

        let mut read = 1;
        // SAFETY: `read < len`, and the two references are to distinct slots.
        while read < len && !unsafe { same_bucket(&mut *ptr.add(read), &mut *ptr.add(read - 1)) } {
            read += 1;
        }
        if read >= len {
            return;
        }

        // See `retain_mut`. Here `write >= 1`, so there is always a previous
        // value to compare with.
        let mut gap = Gap { vec: self, read: read + 1, write: read, len };
        gap.vec.len = 0;
        // SAFETY: as in `retain_mut`.
        unsafe {
            ptr.add(read).drop_in_place();
            while gap.read < len {
                let value = ptr.add(gap.read);
                if same_bucket(&mut *value, &mut *ptr.add(gap.write - 1)) {
                    gap.read += 1;
                    value.drop_in_place();
                } else {
                    ptr::copy_nonoverlapping(value, ptr.add(gap.write), 1);
                    gap.write += 1;
                    gap.read += 1;
                }
            }
        }
    }

    /// Removes `range` and returns an iterator over the removed values.
    ///
    /// # Panics
    ///
    /// Panics if the range is out of bounds or decreasing.
    #[inline]
    #[track_caller]
    pub fn drain<R: RangeBounds<usize>>(&mut self, range: R) -> Drain<'_, T, A> {
        Drain::new(self, range)
    }

    /// Replaces `range` with the values of `replace_with`, and returns an
    /// iterator over the removed values.
    ///
    /// # Panics
    ///
    /// Panics if the range is out of bounds or decreasing.
    #[inline]
    #[track_caller]
    pub fn splice<R, I>(&mut self, range: R, replace_with: I) -> Splice<'_, I::IntoIter, A>
    where
        R: RangeBounds<usize>,
        I: IntoIterator<Item = T>,
    {
        Splice { drain: self.drain(range), replace_with: replace_with.into_iter() }
    }

    /// Returns an iterator that removes and yields the values in `range` for
    /// which `filter` returns `true`.
    ///
    /// # Panics
    ///
    /// Panics if the range is out of bounds or decreasing.
    #[track_caller]
    pub fn extract_if<F, R>(&mut self, range: R, filter: F) -> ExtractIf<'_, T, F, A>
    where
        F: FnMut(&mut T) -> bool,
        R: RangeBounds<usize>,
    {
        ExtractIf::new(self, filter, range)
    }

    /// Splits off the values from `at` on into a new `Vec`.
    ///
    /// # Panics
    ///
    /// Panics if `at > len`.
    #[track_caller]
    #[must_use = "use `.truncate()` if you don't need the other half"]
    pub fn split_off(&mut self, at: usize) -> Self
    where
        A: Clone,
    {
        assert!(at <= self.len, "`at` split index (is {at}) should be <= len (is {})", self.len);
        let count = self.len - at;
        let mut other = Self::with_capacity_in(count, self.allocator().clone());
        // SAFETY: the tail moves to `other`, which has room for it.
        unsafe {
            self.len = at;
            ptr::copy_nonoverlapping(self.as_ptr().add(at), other.as_mut_ptr(), count);
            other.len = count;
        }
        other
    }

    // ── Adding many values ──────────────────────────────────────────────────
    /// Moves every value of `other` to the end of `self`.
    #[inline]
    pub fn append(&mut self, other: &mut Self) {
        // SAFETY: the values move to `self`, so `other` must forget them.
        unsafe {
            self.append_raw(other.as_ptr(), other.len);
            other.len = 0;
        }
    }

    /// Resizes to `new_len`, filling with the results of calling `f`.
    pub fn resize_with<F: FnMut() -> T>(&mut self, new_len: usize, mut f: F) {
        match new_len.checked_sub(self.len) {
            Some(additional) => self.extend((0..additional).map(|_| f())),
            None => self.truncate(new_len),
        }
    }

    /// Moves `count` values from `source` to the end of `self`.
    ///
    /// # Safety
    ///
    /// `source` must be valid for reading `count` values, not overlap `self`,
    /// and never be used as initialized again.
    #[inline]
    pub(crate) unsafe fn append_raw(&mut self, source: *const T, count: usize) {
        self.reserve(count);
        // SAFETY: there is room for `count` values at the end, and the rest
        // is guaranteed by the caller.
        unsafe { ptr::copy_nonoverlapping(source, self.as_mut_ptr().add(self.len), count) };
        self.len += count;
    }

    /// Appends the values of an iterator.
    #[inline]
    pub(crate) fn extend_iter<I: Iterator<Item = T>>(&mut self, iter: I) {
        let (lower, upper) = iter.size_hint();
        self.reserve(lower);
        if upper != Some(lower) {
            // The length isn't known, so check the capacity every time.
            iter.for_each(|value| self.push(value));
            return;
        }
        // SAFETY: there is room for `lower` more values.
        let end = unsafe { self.as_mut_ptr().add(self.len) };
        let mut fill = Fill { vec: self, count: 0 };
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

// ── `Vec<T: Clone, A>` ──────────────────────────────────────────────────────
impl<T: Clone, A: Allocator> Vec<T, A> {
    /// Resizes to `new_len`, filling with clones of `value`.
    #[inline]
    pub fn resize(&mut self, new_len: usize, value: T) {
        match new_len.checked_sub(self.len) {
            Some(additional) => self.extend_with(additional, value),
            None => self.truncate(new_len),
        }
    }

    /// Appends clones of the values of a slice.
    #[inline]
    pub fn extend_from_slice(&mut self, other: &[T]) {
        self.reserve(other.len());
        // SAFETY: there is room for `other.len()` more values.
        let end = unsafe { self.as_mut_ptr().add(self.len) };
        let mut fill = Fill { vec: self, count: 0 };
        // For plain data this loop compiles to a single `memcpy`.
        for value in other {
            // SAFETY: as above.
            unsafe { end.add(fill.count).write(value.clone()) };
            fill.count += 1;
        }
    }

    /// Appends clones of the values in `src`.
    ///
    /// # Panics
    ///
    /// Panics if the range is out of bounds or decreasing.
    #[track_caller]
    pub fn extend_from_within<R: RangeBounds<usize>>(&mut self, src: R) {
        let Range { start, end } = check_range(src, self.len);
        self.reserve(end - start);
        // SAFETY: `reserve` made room for the clones, so `push` can't
        // reallocate, and the source is never written to. The slice is made
        // from the raw pointer so that writing after it doesn't invalidate it.
        let source = unsafe { slice::from_raw_parts(self.buf.ptr().add(start), end - start) };
        // SAFETY: there is room for the clones.
        let tail = unsafe { self.buf.ptr().add(self.len) };
        let mut fill = Fill { vec: self, count: 0 };
        for value in source {
            // SAFETY: at most `end - start` values are written.
            unsafe { tail.add(fill.count).write(value.clone()) };
            fill.count += 1;
        }
    }

    /// Appends `count` clones of `value`, the last of which is `value` itself.
    #[inline]
    pub(crate) fn extend_with(&mut self, count: usize, value: T) {
        if count == 0 {
            return;
        }
        self.reserve(count);
        // SAFETY: there is room for `count` values.
        unsafe {
            let end = self.as_mut_ptr().add(self.len);
            let mut fill = Fill { vec: self, count: 0 };
            while fill.count < count - 1 {
                end.add(fill.count).write(value.clone());
                fill.count += 1;
            }
            end.add(count - 1).write(value);
            fill.count = count;
        }
    }
}

// ── `Vec<T: PartialEq, A>` ──────────────────────────────────────────────────
impl<T: PartialEq, A: Allocator> Vec<T, A> {
    /// Removes consecutive repeated values.
    #[inline]
    pub fn dedup(&mut self) {
        self.dedup_by(|a, b| a == b);
    }
}

// ── `Vec<[T; N], A>` ────────────────────────────────────────────────────────
impl<T, A: Allocator, const N: usize> Vec<[T; N], A> {
    /// Flattens a `Vec` of arrays without copying.
    ///
    /// # Panics
    ///
    /// Panics if the length overflows, which needs a zero-sized `T`.
    pub fn into_flattened(self) -> Vec<T, A> {
        let (ptr, len, cap, alloc) = self.into_parts_with_allocator();
        let (len, cap) = if size_of::<T>() == 0 {
            (len.checked_mul(N).expect("vec len overflow"), usize::MAX)
        } else {
            // The capacity in bytes fits in `isize`, so this can't overflow.
            (len * N, cap.wrapping_mul(N))
        };
        // SAFETY: `[T; N]` has the layout of `N` consecutive values of `T`.
        unsafe { Vec::from_parts_in(ptr.cast(), len, cap, alloc) }
    }
}

// ── Helpers ─────────────────────────────────────────────────────────────────
/// Counts values written past the end of `vec`, and commits them on drop.
struct Fill<'a, T, A: Allocator> {
    vec: &'a mut Vec<T, A>,
    count: usize,
}

impl<T, A: Allocator> Drop for Fill<'_, T, A> {
    #[inline]
    fn drop(&mut self) {
        self.vec.len += self.count;
    }
}

/// Closes the gap that `retain_mut` and `dedup_by` leave if they are
/// interrupted, and sets the final length.
struct Gap<'a, T, A: Allocator> {
    vec: &'a mut Vec<T, A>,
    read: usize,
    write: usize,
    len: usize,
}

impl<T, A: Allocator> Drop for Gap<'_, T, A> {
    #[inline]
    fn drop(&mut self) {
        let rest = self.len - self.read;
        // SAFETY: the values from `read` on are live, and those between
        // `write` and `read` are not.
        unsafe {
            if rest > 0 {
                let ptr = self.vec.as_mut_ptr();
                ptr::copy(ptr.add(self.read), ptr.add(self.write), rest);
            }
            self.vec.len = self.write + rest;
        }
    }
}

/// Resolves a range against a length, with the panics of slice indexing.
#[inline]
#[track_caller]
pub(crate) fn check_range<R: RangeBounds<usize>>(range: R, len: usize) -> Range<usize> {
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
