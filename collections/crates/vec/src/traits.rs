//! The trait implementations of [`Vec`].

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    borrow::{Borrow, BorrowMut},
    cmp::Ordering,
    fmt::{self, Debug},
    hash::{Hash, Hasher},
    mem::{self, ManuallyDrop},
    ops::{Deref, DerefMut, Index, IndexMut},
    ptr,
    slice::{self, SliceIndex},
};
use std::{
    alloc::Allocator,
    borrow::Cow,
    collections::BinaryHeap,
    ffi::CString,
    io::{self, IoSlice, Write},
    rc::Rc,
    string::String,
    sync::Arc,
};

use crate::{IntoIter, Vec};

// ── Ownership ───────────────────────────────────────────────────────────────
impl<T, A: Allocator> Drop for Vec<T, A> {
    #[inline]
    fn drop(&mut self) {
        if mem::needs_drop::<T>() {
            // SAFETY: the first `len` values are initialized. The field `buf`
            // frees the allocation afterwards, even if this panics.
            unsafe { ptr::drop_in_place(self.as_mut_slice()) };
        }
    }
}

impl<T: Clone, A: Allocator + Clone> Clone for Vec<T, A> {
    #[inline]
    fn clone(&self) -> Self {
        let mut other = Self::with_capacity_in(self.len, self.allocator().clone());
        other.extend_from_slice(self);
        other
    }

    fn clone_from(&mut self, source: &Self) {
        // Reuse the values that are there, then their allocation.
        self.truncate(source.len);
        let (init, tail) = source.split_at(self.len);
        self.clone_from_slice(init);
        self.extend_from_slice(tail);
    }
}

impl<T> Default for Vec<T> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

// ── Slices ──────────────────────────────────────────────────────────────────
impl<T, A: Allocator> Deref for Vec<T, A> {
    type Target = [T];

    #[inline]
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T, A: Allocator> DerefMut for Vec<T, A> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        self.as_mut_slice()
    }
}

impl<T, I: SliceIndex<[T]>, A: Allocator> Index<I> for Vec<T, A> {
    type Output = I::Output;

    #[inline]
    #[track_caller]
    fn index(&self, index: I) -> &I::Output {
        &self.as_slice()[index]
    }
}

impl<T, I: SliceIndex<[T]>, A: Allocator> IndexMut<I> for Vec<T, A> {
    #[inline]
    #[track_caller]
    fn index_mut(&mut self, index: I) -> &mut I::Output {
        &mut self.as_mut_slice()[index]
    }
}

impl<T, A: Allocator> AsRef<Vec<T, A>> for Vec<T, A> {
    fn as_ref(&self) -> &Vec<T, A> {
        self
    }
}

impl<T, A: Allocator> AsMut<Vec<T, A>> for Vec<T, A> {
    fn as_mut(&mut self) -> &mut Vec<T, A> {
        self
    }
}

impl<T, A: Allocator> AsRef<[T]> for Vec<T, A> {
    fn as_ref(&self) -> &[T] {
        self
    }
}

impl<T, A: Allocator> AsMut<[T]> for Vec<T, A> {
    fn as_mut(&mut self) -> &mut [T] {
        self
    }
}

impl<T, A: Allocator> Borrow<[T]> for Vec<T, A> {
    fn borrow(&self) -> &[T] {
        self
    }
}

impl<T, A: Allocator> BorrowMut<[T]> for Vec<T, A> {
    fn borrow_mut(&mut self) -> &mut [T] {
        self
    }
}

// ── Comparison, hashing and formatting ──────────────────────────────────────
macro_rules! impl_eq {
    ([$($generics:tt)*] $lhs:ty, $rhs:ty $(where $($bound:tt)*)?) => {
        impl<T: PartialEq<U>, U, $($generics)*> PartialEq<$rhs> for $lhs $(where $($bound)*)? {
            #[inline]
            fn eq(&self, other: &$rhs) -> bool {
                self[..] == other[..]
            }
        }
    };
}

impl_eq! { [A1: Allocator, A2: Allocator] Vec<T, A1>, Vec<U, A2> }
impl_eq! { [A: Allocator] Vec<T, A>, &[U] }
impl_eq! { [A: Allocator] Vec<T, A>, &mut [U] }
impl_eq! { [A: Allocator] &[T], Vec<U, A> }
impl_eq! { [A: Allocator] &mut [T], Vec<U, A> }
impl_eq! { [A: Allocator] Vec<T, A>, [U] }
impl_eq! { [A: Allocator] [T], Vec<U, A> }
impl_eq! { [A: Allocator] Cow<'_, [T]>, Vec<U, A> where T: Clone }
impl_eq! { [A: Allocator] Vec<T, A>, Cow<'_, [U]> where U: Clone }
impl_eq! { [A: Allocator, const N: usize] Vec<T, A>, [U; N] }
impl_eq! { [A: Allocator, const N: usize] Vec<T, A>, &[U; N] }

impl<T: Eq, A: Allocator> Eq for Vec<T, A> {}

impl<T: PartialOrd, A1: Allocator, A2: Allocator> PartialOrd<Vec<T, A2>> for Vec<T, A1> {
    #[inline]
    fn partial_cmp(&self, other: &Vec<T, A2>) -> Option<Ordering> {
        PartialOrd::partial_cmp(&**self, &**other)
    }
}

impl<T: Ord, A: Allocator> Ord for Vec<T, A> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        Ord::cmp(&**self, &**other)
    }
}

impl<T: Hash, A: Allocator> Hash for Vec<T, A> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        Hash::hash(&**self, state);
    }
}

impl<T: Debug, A: Allocator> Debug for Vec<T, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Debug::fmt(&**self, f)
    }
}

// ── Iteration ───────────────────────────────────────────────────────────────
impl<T, A: Allocator> IntoIterator for Vec<T, A> {
    type Item = T;
    type IntoIter = IntoIter<T, A>;

    #[inline]
    fn into_iter(self) -> IntoIter<T, A> {
        IntoIter::new(self)
    }
}

impl<'a, T, A: Allocator> IntoIterator for &'a Vec<T, A> {
    type Item = &'a T;
    type IntoIter = slice::Iter<'a, T>;

    #[inline]
    fn into_iter(self) -> slice::Iter<'a, T> {
        self.iter()
    }
}

impl<'a, T, A: Allocator> IntoIterator for &'a mut Vec<T, A> {
    type Item = &'a mut T;
    type IntoIter = slice::IterMut<'a, T>;

    #[inline]
    fn into_iter(self) -> slice::IterMut<'a, T> {
        self.iter_mut()
    }
}

impl<T> FromIterator<T> for Vec<T> {
    #[inline]
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut this = Self::new();
        this.extend_iter(iter.into_iter());
        this
    }
}

impl<T, A: Allocator> Extend<T> for Vec<T, A> {
    #[inline]
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        self.extend_iter(iter.into_iter());
    }
}

impl<'a, T: Copy + 'a, A: Allocator> Extend<&'a T> for Vec<T, A> {
    #[inline]
    fn extend<I: IntoIterator<Item = &'a T>>(&mut self, iter: I) {
        self.extend_iter(iter.into_iter().copied());
    }
}

// ── Conversion into a `Vec` ─────────────────────────────────────────────────
impl<T: Clone> From<&[T]> for Vec<T> {
    #[inline]
    fn from(values: &[T]) -> Self {
        let mut this = Self::with_capacity(values.len());
        this.extend_from_slice(values);
        this
    }
}

impl<T: Clone> From<&mut [T]> for Vec<T> {
    #[inline]
    fn from(values: &mut [T]) -> Self {
        Self::from(&*values)
    }
}

impl<T: Clone, const N: usize> From<&[T; N]> for Vec<T> {
    #[inline]
    fn from(values: &[T; N]) -> Self {
        Self::from(values.as_slice())
    }
}

impl<T: Clone, const N: usize> From<&mut [T; N]> for Vec<T> {
    #[inline]
    fn from(values: &mut [T; N]) -> Self {
        Self::from(values.as_slice())
    }
}

impl<T, const N: usize> From<[T; N]> for Vec<T> {
    #[inline]
    fn from(values: [T; N]) -> Self {
        let values = ManuallyDrop::new(values);
        let mut this = Self::with_capacity(N);
        // SAFETY: the values move into the vector and are then forgotten.
        unsafe { this.append_raw(values.as_ptr(), N) };
        this
    }
}

impl<T: Clone> From<Cow<'_, [T]>> for Vec<T> {
    fn from(values: Cow<'_, [T]>) -> Self {
        match values {
            Cow::Borrowed(values) => Self::from(values),
            Cow::Owned(values) => Self::from(values),
        }
    }
}

impl<T, A: Allocator> From<Box<[T], A>> for Vec<T, A> {
    #[inline]
    fn from(values: Box<[T], A>) -> Self {
        let len = values.len();
        let (ptr, alloc) = Box::into_raw_with_allocator(values);
        // SAFETY: the box allocated exactly `len` values with `alloc`.
        unsafe { Self::from_raw_parts_in(ptr.cast(), len, len, alloc) }
    }
}

/// Takes over the allocation.
impl<T, A: Allocator> From<std::vec::Vec<T, A>> for Vec<T, A> {
    #[inline]
    fn from(values: std::vec::Vec<T, A>) -> Self {
        let (ptr, len, cap, alloc) = values.into_raw_parts_with_allocator();
        // SAFETY: both types have the same requirements.
        unsafe { Self::from_raw_parts_in(ptr, len, cap, alloc) }
    }
}

impl<T> From<BinaryHeap<T>> for Vec<T> {
    #[inline]
    fn from(heap: BinaryHeap<T>) -> Self {
        Self::from(heap.into_vec())
    }
}

impl From<&str> for Vec<u8> {
    #[inline]
    fn from(text: &str) -> Self {
        Self::from(text.as_bytes())
    }
}

impl From<String> for Vec<u8> {
    #[inline]
    fn from(text: String) -> Self {
        Self::from(text.into_bytes())
    }
}

impl From<CString> for Vec<u8> {
    #[inline]
    fn from(text: CString) -> Self {
        Self::from(text.into_bytes())
    }
}

// ── Conversion from a `Vec` ─────────────────────────────────────────────────
/// Hands over the allocation.
impl<T, A: Allocator> From<Vec<T, A>> for std::vec::Vec<T, A> {
    #[inline]
    fn from(values: Vec<T, A>) -> Self {
        let (ptr, len, cap, alloc) = values.into_raw_parts_with_allocator();
        // SAFETY: both types have the same requirements.
        unsafe { Self::from_raw_parts_in(ptr, len, cap, alloc) }
    }
}

impl<T, A: Allocator> From<Vec<T, A>> for Box<[T], A> {
    #[inline]
    fn from(values: Vec<T, A>) -> Self {
        values.into_boxed_slice()
    }
}

impl<T> From<Vec<T>> for Rc<[T]> {
    #[inline]
    fn from(values: Vec<T>) -> Self {
        Self::from(std::vec::Vec::from(values))
    }
}

impl<T> From<Vec<T>> for Arc<[T]> {
    #[inline]
    fn from(values: Vec<T>) -> Self {
        Self::from(std::vec::Vec::from(values))
    }
}

impl<T: Ord> From<Vec<T>> for BinaryHeap<T> {
    #[inline]
    fn from(values: Vec<T>) -> Self {
        Self::from(std::vec::Vec::from(values))
    }
}

impl<'a, T: Clone> From<Vec<T>> for Cow<'a, [T]> {
    #[inline]
    fn from(values: Vec<T>) -> Self {
        Cow::Owned(values.into())
    }
}

impl<'a, T: Clone> From<&'a Vec<T>> for Cow<'a, [T]> {
    #[inline]
    fn from(values: &'a Vec<T>) -> Self {
        Cow::Borrowed(values)
    }
}

impl<T, A: Allocator, const N: usize> TryFrom<Vec<T, A>> for [T; N] {
    type Error = Vec<T, A>;

    /// Succeeds if the length is exactly `N`.
    fn try_from(mut values: Vec<T, A>) -> Result<Self, Vec<T, A>> {
        if values.len != N {
            return Err(values);
        }
        // SAFETY: there are `N` values, which move out and are forgotten.
        unsafe {
            values.set_len(0);
            Ok(ptr::read(values.as_ptr().cast()))
        }
    }
}

impl<T, A: Allocator, const N: usize> TryFrom<Vec<T, A>> for Box<[T; N]>
where
    Box<[T]>: From<Vec<T, A>>,
{
    type Error = Vec<T, A>;

    /// Succeeds if the length is exactly `N`.
    fn try_from(values: Vec<T, A>) -> Result<Self, Vec<T, A>> {
        if values.len != N {
            return Err(values);
        }
        let values = Box::<[T]>::from(values);
        // SAFETY: the slice has `N` values, so the layouts match.
        Ok(unsafe { Box::from_raw(Box::into_raw(values).cast()) })
    }
}

// ── `Write for Vec<u8, A>` ──────────────────────────────────────────────────
/// Appends to the vector, growing it as needed.
impl<A: Allocator> Write for Vec<u8, A> {
    #[inline]
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_all(buf)?;
        Ok(buf.len())
    }

    fn write_vectored(&mut self, bufs: &[IoSlice<'_>]) -> io::Result<usize> {
        let len = bufs.iter().map(|buf| buf.len()).sum();
        self.reserve(len);
        for buf in bufs {
            self.write_all(buf)?;
        }
        Ok(len)
    }

    #[inline]
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        // SAFETY: bytes can be copied, and `buf` can't overlap `self`.
        unsafe { self.append_raw(buf.as_ptr(), buf.len()) };
        Ok(())
    }

    #[inline]
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
