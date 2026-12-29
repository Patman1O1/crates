//! The table itself, which knows about hashes but not about keys.
//!
//! This is a "Swiss table", like the one in the standard library. Buckets are
//! probed a group at a time, by comparing control bytes that hold seven bits of
//! each hash. Only buckets where those match need to be looked at.
//!
//! The control bytes come after the buckets in the same allocation, and the
//! buckets are in reverse order, so that one pointer is enough to find both:
//!
//! ```text
//! [bucket n-1, …, bucket 1, bucket 0][control 0, …, control n-1][copy]
//!                                    ^ ctrl
//! ```
//!
//! The copy repeats the first group, so that a group can start at any index
//! without wrapping around.

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    alloc::Layout,
    error::Error,
    fmt::{self, Display},
    hint::cold_path,
    marker::PhantomData,
    mem::{self, ManuallyDrop},
    ptr::NonNull,
};
use std::alloc::{alloc, dealloc, handle_alloc_error};

use crate::group::{BitMask, DELETED, EMPTY, Group};

// ── `struct TryReserveError` ────────────────────────────────────────────────
/// The error returned by [`HashTable::try_reserve`](crate::HashTable::try_reserve).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TryReserveError {
    kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    CapacityOverflow,
    AllocError { layout: Layout },
}

impl TryReserveError {
    const OVERFLOW: Self = Self { kind: Kind::CapacityOverflow };

    /// Reports the error the way infallible methods do: by panicking on
    /// overflow and by calling the allocation error hook otherwise.
    #[cold]
    #[inline(never)]
    fn handle(self) -> ! {
        match self.kind {
            Kind::CapacityOverflow => panic!("Hash table capacity overflow"),
            Kind::AllocError { layout } => handle_alloc_error(layout),
        }
    }
}

impl Display for TryReserveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("memory allocation failed because ")?;
        f.write_str(match self.kind {
            Kind::CapacityOverflow => "the computed capacity exceeded the collection's maximum",
            Kind::AllocError { .. } => "the memory allocator returned an error",
        })
    }
}

impl Error for TryReserveError {}

// ── `struct RawTable<T>` ────────────────────────────────────────────────────
pub(crate) struct RawTable<T> {
    /// The control bytes, after the buckets.
    ctrl: NonNull<u8>,
    /// The number of buckets minus one. It is zero for a table that has no
    /// allocation, as every other has at least four buckets.
    mask: usize,
    /// How many empty buckets may still be used before the table must grow.
    growth_left: usize,
    len: usize,
    marker: PhantomData<T>,
}

// SAFETY: the table owns its values.
unsafe impl<T: Send> Send for RawTable<T> {}
// SAFETY: a `&RawTable<T>` only gives access to `&T`.
unsafe impl<T: Sync> Sync for RawTable<T> {}

/// The control bytes of every table that has no allocation. They are never
/// written to, because such a table has no room for growth.
#[repr(align(16))]
struct NoBuckets(#[expect(dead_code, reason = "only read through a pointer")] [u8; 16]);

static NO_BUCKETS: NoBuckets = NoBuckets([EMPTY; 16]);

/// The seven bits of a hash that go into the control byte.
#[inline(always)]
fn tag(hash: u64) -> u8 {
    (hash >> 57) as u8
}

/// The indices at which to look at groups for a hash. The distance grows by a
/// group each time, which visits every group once if their number is a power of
/// two.
struct Probe {
    index: usize,
    stride: usize,
}

impl Probe {
    #[inline(always)]
    fn advance(&mut self, mask: usize) {
        self.stride += Group::WIDTH;
        self.index = (self.index + self.stride) & mask;
    }
}

impl<T> RawTable<T> {
    // ── Construction ────────────────────────────────────────────────────────
    #[inline]
    pub(crate) const fn new() -> Self {
        let ctrl = NonNull::from_ref(&NO_BUCKETS).cast();
        Self { ctrl, mask: 0, growth_left: 0, len: 0, marker: PhantomData }
    }

    #[inline]
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self::try_with_capacity(capacity).unwrap_or_else(|e| e.handle())
    }

    fn try_with_capacity(capacity: usize) -> Result<Self, TryReserveError> {
        if capacity == 0 {
            return Ok(Self::new());
        }
        Self::with_buckets(buckets_for(capacity).ok_or(TryReserveError::OVERFLOW)?)
    }

    /// Allocates an empty table.
    fn with_buckets(buckets: usize) -> Result<Self, TryReserveError> {
        let (layout, offset) = Self::layout(buckets).ok_or(TryReserveError::OVERFLOW)?;
        // SAFETY: the layout has at least the control bytes, so its size isn't
        // zero, and `offset` is within it.
        let ctrl = unsafe {
            let Some(ptr) = NonNull::new(alloc(layout)) else {
                return Err(TryReserveError { kind: Kind::AllocError { layout } });
            };
            let ctrl = ptr.add(offset);
            ctrl.write_bytes(EMPTY, buckets + Group::WIDTH);
            ctrl
        };
        let mask = buckets - 1;
        Ok(Self { ctrl, mask, growth_left: capacity_of(mask), len: 0, marker: PhantomData })
    }

    /// The layout of an allocation, and the offset of the control bytes.
    #[inline]
    fn layout(buckets: usize) -> Option<(Layout, usize)> {
        let align = if align_of::<T>() > Group::WIDTH { align_of::<T>() } else { Group::WIDTH };
        let offset = size_of::<T>().checked_mul(buckets)?.checked_next_multiple_of(align)?;
        let size = offset.checked_add(buckets + Group::WIDTH)?;
        Some((Layout::from_size_align(size, align).ok()?, offset))
    }

    #[inline]
    fn has_allocation(&self) -> bool {
        self.mask != 0
    }

    /// Frees the allocation, but doesn't drop the values.
    ///
    /// # Safety
    ///
    /// The table must not be used again.
    #[inline]
    unsafe fn free(&mut self) {
        if self.has_allocation() {
            // SAFETY: the layout was valid when the table was allocated.
            unsafe {
                let (layout, offset) = Self::layout(self.mask + 1).unwrap_unchecked();
                dealloc(self.ctrl.as_ptr().sub(offset), layout);
            }
        }
    }

    // ── Access ──────────────────────────────────────────────────────────────
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn capacity(&self) -> usize {
        self.len + self.growth_left
    }

    /// A pointer to the bucket at `index`.
    #[inline(always)]
    pub(crate) fn bucket(&self, index: usize) -> NonNull<T> {
        // SAFETY: the buckets are before the control bytes.
        unsafe { self.ctrl.cast::<T>().sub(index).sub(1) }
    }

    #[inline(always)]
    fn probe(&self, hash: u64) -> Probe {
        Probe { index: hash as usize & self.mask, stride: 0 }
    }

    /// The group that starts at `index`.
    ///
    /// # Safety
    ///
    /// `index` must be at most the mask.
    #[inline(always)]
    unsafe fn group(&self, index: usize) -> Group {
        // SAFETY: a copy of the first group follows the control bytes.
        unsafe { Group::load(self.ctrl.as_ptr().add(index)) }
    }

    /// Sets a control byte, and its copy if it has one.
    ///
    /// # Safety
    ///
    /// The table must have an allocation, and `index` be at most the mask.
    #[inline(always)]
    unsafe fn set_ctrl(&mut self, index: usize, byte: u8) {
        // Without a copy this is `index` itself. If there are fewer buckets than
        // a group has bytes, the ones in between always stay empty.
        let copy = (index.wrapping_sub(Group::WIDTH) & self.mask) + Group::WIDTH;
        // SAFETY: both are within the control bytes.
        unsafe {
            self.ctrl.as_ptr().add(index).write(byte);
            self.ctrl.as_ptr().add(copy).write(byte);
        }
    }

    // ── Searching ───────────────────────────────────────────────────────────
    /// The index of the value with this hash for which `eq` returns `true`.
    #[inline(always)]
    pub(crate) fn find(&self, hash: u64, mut eq: impl FnMut(&T) -> bool) -> Option<usize> {
        let mut probe = self.probe(hash);
        loop {
            // SAFETY: the index is at most the mask. Buckets that match a tag
            // are full.
            unsafe {
                let group = self.group(probe.index);
                for offset in group.matches(tag(hash)) {
                    let index = (probe.index + offset) & self.mask;
                    if eq(self.bucket(index).as_ref()) {
                        return Some(index);
                    }
                    cold_path();
                }
                if group.matches_empty().any() {
                    return None;
                }
            }
            cold_path();
            probe.advance(self.mask);
        }
    }

    /// Like [`find`](Self::find), but if there is no such value, returns the
    /// index at which it can be inserted.
    ///
    /// There must be room for another value.
    #[inline(always)]
    pub(crate) fn find_or_slot(
        &self,
        hash: u64,
        mut eq: impl FnMut(&T) -> bool,
    ) -> Result<usize, usize> {
        let mut probe = self.probe(hash);
        let mut slot = None;
        loop {
            // SAFETY: as in `find`.
            unsafe {
                let group = self.group(probe.index);
                for offset in group.matches(tag(hash)) {
                    let index = (probe.index + offset) & self.mask;
                    if eq(self.bucket(index).as_ref()) {
                        return Ok(index);
                    }
                    cold_path();
                }
                // Take the first bucket that isn't full, but keep looking for
                // the value until there is an empty one.
                if slot.is_none() {
                    slot = group.matches_empty_or_deleted().first();
                    slot = slot.map(|offset| (probe.index + offset) & self.mask);
                }
                if let Some(slot) = slot
                    && group.matches_empty().any()
                {
                    return Err(self.fix_slot(slot));
                }
            }
            cold_path();
            probe.advance(self.mask);
        }
    }

    /// The index at which a value that isn't in the table can be inserted.
    ///
    /// There must be room for another value.
    #[inline]
    fn find_slot(&self, hash: u64) -> usize {
        let mut probe = self.probe(hash);
        loop {
            // SAFETY: the index is at most the mask, and there is a bucket that
            // isn't full.
            unsafe {
                let group = self.group(probe.index);
                if let Some(offset) = group.matches_empty_or_deleted().first() {
                    return self.fix_slot((probe.index + offset) & self.mask);
                }
            }
            cold_path();
            probe.advance(self.mask);
        }
    }

    /// Corrects a slot that was found in the bytes between the control bytes
    /// and their copy, in a table that is smaller than a group.
    ///
    /// # Safety
    ///
    /// `slot` must be at most the mask, and there must be a bucket that isn't
    /// full.
    #[inline(always)]
    unsafe fn fix_slot(&self, slot: usize) -> usize {
        // SAFETY: the slot is within the control bytes, which start with a whole
        // group.
        unsafe {
            if self.ctrl.as_ptr().add(slot).read() & DELETED != 0 {
                return slot;
            }
            cold_path();
            Group::load_aligned(self.ctrl.as_ptr())
                .matches_empty_or_deleted()
                .first()
                .unwrap_unchecked()
        }
    }

    // ── Adding and removing ─────────────────────────────────────────────────
    /// Puts a value into a slot.
    ///
    /// # Safety
    ///
    /// The slot must be for this hash, and come from
    /// [`find_or_slot`](Self::find_or_slot) with no changes since.
    #[inline(always)]
    pub(crate) unsafe fn insert_at(&mut self, slot: usize, hash: u64, value: T) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            // Reusing a deleted bucket doesn't use up an empty one. The lowest
            // bit tells them apart.
            let old = self.ctrl.as_ptr().add(slot).read();
            self.growth_left -= usize::from(old & 1);
            self.set_ctrl(slot, tag(hash));
            self.len += 1;
            self.bucket(slot).write(value);
        }
    }

    /// Takes a value out of the table.
    ///
    /// # Safety
    ///
    /// The bucket at `index` must be full.
    #[inline]
    pub(crate) unsafe fn remove_at(&mut self, index: usize) -> T {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.erase(index);
            self.bucket(index).read()
        }
    }

    /// Marks a bucket as not full.
    ///
    /// # Safety
    ///
    /// The bucket at `index` must be full.
    #[inline]
    unsafe fn erase(&mut self, index: usize) {
        // A search only goes on past a group without empty buckets. If the
        // bucket isn't in a run of full or deleted ones that is as long as a
        // group, then no search went past it, so it can become empty again.
        let before = index.wrapping_sub(Group::WIDTH) & self.mask;
        // SAFETY: both indices are at most the mask.
        unsafe {
            let misses = self.group(before).matches_empty().trailing_misses()
                + self.group(index).matches_empty().leading_misses();
            let byte = if misses >= Group::WIDTH {
                DELETED
            } else {
                self.growth_left += 1;
                EMPTY
            };
            self.set_ctrl(index, byte);
        }
        self.len -= 1;
    }

    /// Forgets every value.
    #[inline]
    fn reset(&mut self) {
        if self.has_allocation() {
            // SAFETY: this is the number of control bytes.
            unsafe { self.ctrl.write_bytes(EMPTY, self.mask + 1 + Group::WIDTH) };
        }
        self.len = 0;
        self.growth_left = capacity_of(self.mask);
    }

    /// Drops every value.
    pub(crate) fn clear(&mut self) {
        /// Forgets the values, even if a destructor panics.
        struct Reset<'a, T>(&'a mut RawTable<T>);

        impl<T> Drop for Reset<'_, T> {
            #[inline]
            fn drop(&mut self) {
                self.0.reset();
            }
        }

        if self.len > 0 {
            // SAFETY: the values are forgotten afterwards.
            unsafe { Reset(self).0.drop_values() };
        } else if self.growth_left < capacity_of(self.mask) {
            // There are only deleted buckets.
            self.reset();
        }
    }

    /// # Safety
    ///
    /// The values must not be used again.
    #[inline]
    unsafe fn drop_values(&mut self) {
        if mem::needs_drop::<T>() {
            // SAFETY: each value is initialized and dropped once.
            self.iter().for_each(|bucket| unsafe { bucket.drop_in_place() });
        }
    }

    // ── Capacity ────────────────────────────────────────────────────────────
    #[inline]
    pub(crate) fn reserve(&mut self, additional: usize, hasher: impl Fn(&T) -> u64) {
        if additional > self.growth_left {
            // Growing a copy means that no pointer to `self` ever escapes into
            // a call that isn't inlined, which lets the compiler keep the
            // fields in registers while values are inserted in a loop.
            // SAFETY: exactly one of the two copies is used afterwards: `self`
            // if growing panics, which leaves the table as it was, or the new
            // one.
            unsafe {
                let mut copy = ManuallyDrop::new(core::ptr::read(self));
                if let Err(e) = copy.grow(additional, hasher) {
                    e.handle();
                }
                core::ptr::write(self, ManuallyDrop::into_inner(copy));
            }
        }
    }

    #[inline]
    pub(crate) fn try_reserve(
        &mut self,
        additional: usize,
        hasher: impl Fn(&T) -> u64,
    ) -> Result<(), TryReserveError> {
        if additional > self.growth_left { self.grow(additional, hasher) } else { Ok(()) }
    }

    #[cold]
    #[inline(never)]
    fn grow(
        &mut self,
        additional: usize,
        hasher: impl Fn(&T) -> u64,
    ) -> Result<(), TryReserveError> {
        let needed = self.len.checked_add(additional).ok_or(TryReserveError::OVERFLOW)?;
        let full = capacity_of(self.mask);
        // If at least half of the capacity is lost to deleted buckets, moving
        // to a table of the same size is enough.
        let capacity = if needed <= full / 2 { full } else { needed.max(full + 1) };
        self.resize(capacity, hasher)
    }

    /// Shrinks the table as much as possible for `capacity` values.
    pub(crate) fn shrink_to(&mut self, capacity: usize, hasher: impl Fn(&T) -> u64) {
        let capacity = capacity.max(self.len);
        if capacity == 0 {
            *self = Self::new();
        } else if buckets_for(capacity).is_some_and(|buckets| buckets <= self.mask)
            && let Err(e) = self.resize(capacity, hasher)
        {
            e.handle();
        }
    }

    /// Moves the values to a new allocation. If this fails or `hasher` panics,
    /// nothing has changed.
    fn resize(
        &mut self,
        capacity: usize,
        hasher: impl Fn(&T) -> u64,
    ) -> Result<(), TryReserveError> {
        /// Frees the new table without dropping any values.
        struct Free<T>(ManuallyDrop<RawTable<T>>);

        impl<T> Drop for Free<T> {
            fn drop(&mut self) {
                // SAFETY: the table isn't used again.
                unsafe { self.0.free() };
            }
        }

        let mut new = Free(ManuallyDrop::new(Self::try_with_capacity(capacity)?));
        // SAFETY: the new table has room for all values, and has no deleted
        // buckets. The values are copied, and only one of the two tables is
        // used afterwards.
        unsafe {
            for bucket in self.iter() {
                let hash = hasher(bucket.as_ref());
                let slot = new.0.find_slot(hash);
                new.0.set_ctrl(slot, tag(hash));
                new.0.bucket(slot).copy_from_nonoverlapping(bucket, 1);
            }
        }
        new.0.len = self.len;
        new.0.growth_left -= self.len;
        // The old table is what gets freed now.
        mem::swap(self, &mut new.0);
        Ok(())
    }

    // ── Iterating ───────────────────────────────────────────────────────────
    /// An iterator over pointers to the values. It must not outlive the
    /// allocation, but values may be removed after they were yielded.
    #[inline]
    pub(crate) fn iter(&self) -> RawIter<T> {
        RawIter {
            // SAFETY: the control bytes start with a whole group.
            full: unsafe { Group::load_aligned(self.ctrl.as_ptr()) }.matches_full(),
            ctrl: self.ctrl,
            base: self.ctrl.cast(),
            len: self.len,
        }
    }

    /// Takes the table apart into an iterator over its values and an empty
    /// table that owns the allocation.
    #[inline]
    pub(crate) fn drain(&mut self) -> (RawIter<T>, Self) {
        let iter = self.iter();
        let mut table = mem::replace(self, Self::new());
        table.len = 0;
        // An honest value would make `clear` skip resetting the table.
        table.growth_left = 0;
        (iter, table)
    }
}

impl<T: Clone> RawTable<T> {
    /// Clones the values of another table with the same number of buckets into
    /// this one, which must be empty and have no deleted buckets.
    ///
    /// # Safety
    ///
    /// Both must be as described.
    unsafe fn fill_from(&mut self, source: &Self) {
        // Every value goes to the same index, so nothing has to be hashed.
        let mut iter = source.iter();
        while let Some(index) = iter.next_index(source) {
            // SAFETY: the bucket is full in `source`, and empty here.
            unsafe {
                self.bucket(index).write(source.bucket(index).as_ref().clone());
                // If `clone` panics, the values that were already cloned have
                // to be dropped.
                if mem::needs_drop::<T>() {
                    self.set_ctrl(index, source.ctrl.as_ptr().add(index).read());
                    self.len += 1;
                }
            }
        }
        self.len = source.len;
        // This also copies which buckets are deleted.
        // SAFETY: both tables have this many control bytes.
        unsafe { self.ctrl.copy_from_nonoverlapping(source.ctrl, self.mask + 1 + Group::WIDTH) };
        self.growth_left = source.growth_left;
    }
}

impl<T: Clone> Clone for RawTable<T> {
    fn clone(&self) -> Self {
        if self.len == 0 {
            return Self::new();
        }
        let mut new = Self::with_buckets(self.mask + 1).unwrap_or_else(|e| e.handle());
        // SAFETY: the table is new and has as many buckets.
        unsafe { new.fill_from(self) };
        new
    }

    fn clone_from(&mut self, source: &Self) {
        self.clear();
        if self.mask != source.mask {
            *self = source.clone();
        } else if source.len > 0 {
            // SAFETY: this table was just cleared and has as many buckets.
            unsafe { self.fill_from(source) };
        }
    }
}

impl<T> Drop for RawTable<T> {
    #[inline]
    fn drop(&mut self) {
        /// Frees the allocation, even if a destructor panics.
        struct Free<'a, T>(&'a mut RawTable<T>);

        impl<T> Drop for Free<'_, T> {
            #[inline]
            fn drop(&mut self) {
                // SAFETY: the table isn't used again.
                unsafe { self.0.free() };
            }
        }

        if self.has_allocation() {
            // SAFETY: the values aren't used again.
            unsafe { Free(self).0.drop_values() };
        }
    }
}

// ── `struct RawIter<T>` ─────────────────────────────────────────────────────
pub(crate) struct RawIter<T> {
    /// The full buckets of the current group that are still to be yielded.
    full: BitMask,
    /// The control bytes of the current group.
    ctrl: NonNull<u8>,
    /// The end of the current group's buckets.
    base: NonNull<T>,
    len: usize,
}

impl<T> RawIter<T> {
    /// An iterator over nothing.
    #[inline]
    pub(crate) fn empty() -> Self {
        RawTable::new().iter()
    }

    /// Goes to the next full bucket, and returns its offset in the group.
    #[inline(always)]
    fn next_offset(&mut self) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        loop {
            if let Some(offset) = self.full.next() {
                self.len -= 1;
                return Some(offset);
            }
            // SAFETY: there is another value.
            unsafe { self.advance() };
        }
    }

    /// Like [`next`](Self::next), but returns the index of the bucket. This
    /// must be an iterator over `table`.
    #[inline(always)]
    pub(crate) fn next_index(&mut self, table: &RawTable<T>) -> Option<usize> {
        let offset = self.next_offset()?;
        Some(self.ctrl.addr().get() - table.ctrl.addr().get() + offset)
    }

    /// Goes to the next group.
    ///
    /// # Safety
    ///
    /// There must be a value after the current group.
    #[inline(always)]
    unsafe fn advance(&mut self) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.ctrl = self.ctrl.add(Group::WIDTH);
            self.base = self.base.sub(Group::WIDTH);
            self.full = Group::load_aligned(self.ctrl.as_ptr()).matches_full();
        }
    }
}

impl<T> Clone for RawIter<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self { ..*self }
    }
}

impl<T> Iterator for RawIter<T> {
    type Item = NonNull<T>;

    #[inline(always)]
    fn next(&mut self) -> Option<NonNull<T>> {
        let offset = self.next_offset()?;
        // SAFETY: the bucket is in the current group.
        Some(unsafe { self.base.sub(offset).sub(1) })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }

    #[inline(always)]
    fn fold<B, F: FnMut(B, NonNull<T>) -> B>(mut self, mut init: B, mut f: F) -> B {
        // One group at a time, so that the length is checked less often.
        while self.len > 0 {
            for offset in self.full {
                self.len -= 1;
                // SAFETY: the bucket is in the current group.
                init = f(init, unsafe { self.base.sub(offset).sub(1) });
            }
            if self.len == 0 {
                break;
            }
            // SAFETY: there is another value.
            unsafe { self.advance() };
        }
        init
    }
}

// ── Helpers ─────────────────────────────────────────────────────────────────
/// The number of buckets to allocate for `capacity` values.
#[inline]
fn buckets_for(capacity: usize) -> Option<usize> {
    match capacity {
        0..4 => Some(4),
        4..8 => Some(8),
        8..15 => Some(16),
        _ => (capacity.checked_mul(8)? / 7).checked_next_power_of_two(),
    }
}

/// How many values fit into a table with this mask. At least one bucket stays
/// empty, because that is where searches end.
#[inline]
fn capacity_of(mask: usize) -> usize {
    if mask < 8 { mask } else { (mask + 1) / 8 * 7 }
}
