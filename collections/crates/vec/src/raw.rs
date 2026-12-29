//! The heap buffer: allocation, growth and deallocation, but never elements.

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    alloc::Layout,
    error::Error,
    fmt::{self, Display},
    marker::PhantomData,
    ptr::NonNull,
};
use std::alloc::{Allocator, Global, handle_alloc_error};

// ── `struct TryReserveError` ────────────────────────────────────────────────
/// The error returned by the `try_reserve` methods.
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
    pub(crate) fn handle(self) -> ! {
        match self.kind {
            Kind::CapacityOverflow => panic!("capacity overflow"),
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

// ── `struct RawBuf<T, A>` ───────────────────────────────────────────────────
/// An owned, possibly empty allocation with room for `cap` values of `T`.
///
/// `cap` is `usize::MAX` for zero-sized types, which never allocate.
pub(crate) struct RawBuf<T, A: Allocator = Global> {
    ptr: NonNull<T>,
    cap: usize,
    alloc: A,
    marker: PhantomData<T>,
}

// SAFETY: `RawBuf` owns its allocation exclusively.
unsafe impl<T: Send, A: Allocator + Send> Send for RawBuf<T, A> {}
// SAFETY: `&RawBuf` only hands out a pointer; it is never dereferenced here.
unsafe impl<T: Sync, A: Allocator + Sync> Sync for RawBuf<T, A> {}

impl<T, A: Allocator> RawBuf<T, A> {
    // ── Constants ───────────────────────────────────────────────────────────
    const IS_ZST: bool = size_of::<T>() == 0;

    /// The first capacity to allocate, so that tiny buffers don't regrow.
    const MIN_CAP: usize = match size_of::<T>() {
        1 => 8,
        2..=1024 => 4,
        _ => 1,
    };

    // ── Functions ───────────────────────────────────────────────────────────
    #[inline]
    pub(crate) const fn new_in(alloc: A) -> Self {
        let cap = if Self::IS_ZST { usize::MAX } else { 0 };
        Self { ptr: NonNull::dangling(), cap, alloc, marker: PhantomData }
    }

    #[inline]
    pub(crate) fn with_capacity_in(cap: usize, alloc: A) -> Self {
        let mut this = Self::new_in(alloc);
        if !Self::IS_ZST
            && cap > 0
            && let Err(e) = this.set_capacity(cap)
        {
            e.handle();
        }
        this
    }

    /// # Safety
    ///
    /// `ptr` must have been allocated by `alloc` with room for `cap` values,
    /// or be dangling if `cap` or the size of `T` is zero.
    #[inline]
    pub(crate) const unsafe fn from_parts_in(ptr: NonNull<T>, cap: usize, alloc: A) -> Self {
        let cap = if Self::IS_ZST { usize::MAX } else { cap };
        Self { ptr, cap, alloc, marker: PhantomData }
    }

    // ── Methods ─────────────────────────────────────────────────────────────
    #[inline(always)]
    pub(crate) const fn ptr(&self) -> *mut T {
        self.ptr.as_ptr()
    }

    #[inline(always)]
    pub(crate) const fn non_null(&self) -> NonNull<T> {
        self.ptr
    }

    #[inline(always)]
    pub(crate) const fn cap(&self) -> usize {
        self.cap
    }

    #[inline]
    pub(crate) const fn allocator(&self) -> &A {
        &self.alloc
    }

    /// Moves the allocator out.
    ///
    /// # Safety
    ///
    /// `self` must not be used or dropped afterwards.
    #[inline]
    pub(crate) const unsafe fn take_allocator(&self) -> A {
        // SAFETY: guaranteed by the caller.
        unsafe { (&raw const self.alloc).read() }
    }

    /// Makes room for one more value than the current capacity.
    #[cold]
    #[inline(never)]
    pub(crate) fn grow_one(&mut self) {
        if let Err(e) = self.try_grow(self.cap, 1) {
            e.handle();
        }
    }

    /// Makes room for `len + additional` values, at least doubling.
    #[cold]
    #[inline(never)]
    pub(crate) fn grow(&mut self, len: usize, additional: usize) {
        if let Err(e) = self.try_grow(len, additional) {
            e.handle();
        }
    }

    #[cold]
    pub(crate) fn try_grow(
        &mut self,
        len: usize,
        additional: usize,
    ) -> Result<(), TryReserveError> {
        if Self::IS_ZST {
            return Err(TryReserveError::OVERFLOW);
        }
        let needed = len.checked_add(additional).ok_or(TryReserveError::OVERFLOW)?;
        self.set_capacity(needed.max(self.cap * 2).max(Self::MIN_CAP))
    }

    #[cold]
    pub(crate) fn try_grow_exact(
        &mut self,
        len: usize,
        additional: usize,
    ) -> Result<(), TryReserveError> {
        if Self::IS_ZST {
            return Err(TryReserveError::OVERFLOW);
        }
        self.set_capacity(len.checked_add(additional).ok_or(TryReserveError::OVERFLOW)?)
    }

    /// Shrinks the allocation to exactly `cap` values.
    pub(crate) fn shrink(&mut self, cap: usize) {
        if Self::IS_ZST || cap >= self.cap {
            return;
        }
        if cap == 0 {
            self.free();
            self.ptr = NonNull::dangling();
            self.cap = 0;
        } else if let Err(e) = self.set_capacity(cap) {
            e.handle();
        }
    }

    /// Reallocates to exactly `cap` values, where neither `cap` nor the size
    /// of `T` is zero.
    fn set_capacity(&mut self, cap: usize) -> Result<(), TryReserveError> {
        let new = Layout::array::<T>(cap).map_err(|_| TryReserveError::OVERFLOW)?;
        let result = match self.layout() {
            None => self.alloc.allocate(new),
            // SAFETY: `old` describes the current allocation, and each arm
            // only runs when `new` compares to it as the method requires.
            Some(old) => unsafe {
                if new.size() >= old.size() {
                    self.alloc.grow(self.ptr.cast(), old, new)
                } else {
                    self.alloc.shrink(self.ptr.cast(), old, new)
                }
            },
        };
        match result {
            Ok(ptr) => {
                self.ptr = ptr.cast();
                self.cap = cap;
                Ok(())
            }
            Err(_) => Err(TryReserveError { kind: Kind::AllocError { layout: new } }),
        }
    }

    /// The layout of the current allocation, or `None` if there isn't one.
    #[inline]
    fn layout(&self) -> Option<Layout> {
        if Self::IS_ZST || self.cap == 0 {
            return None;
        }
        // SAFETY: this layout was valid when the buffer was allocated.
        Some(unsafe {
            Layout::from_size_align_unchecked(self.cap * size_of::<T>(), align_of::<T>())
        })
    }

    #[inline]
    fn free(&mut self) {
        if let Some(layout) = self.layout() {
            // SAFETY: `layout` describes the current allocation.
            unsafe { self.alloc.deallocate(self.ptr.cast(), layout) };
        }
    }
}

// ── `Drop for RawBuf<T, A>` ─────────────────────────────────────────────────
impl<T, A: Allocator> Drop for RawBuf<T, A> {
    #[inline]
    fn drop(&mut self) {
        self.free();
    }
}
