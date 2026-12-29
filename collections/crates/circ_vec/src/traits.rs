//! The trait implementations of [`CircVec`].

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    cmp::Ordering,
    fmt::{self, Debug},
    hash::{Hash, Hasher},
    mem::ManuallyDrop,
    ops::{Index, IndexMut},
    ptr,
};
use std::io::{self, BufRead, IoSlice, Read, Write};

use crate::{CircVec, IntoIter, Iter, IterMut, drop_parts, raw::RawBuf};

// ── Ownership ───────────────────────────────────────────────────────────────
impl<T> Drop for CircVec<T> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: all values are initialized. The field `buf` frees the
        // allocation afterwards, even if this panics.
        unsafe { drop_parts(self.parts(0..self.len)) };
    }
}

impl<T: Clone> Clone for CircVec<T> {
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

impl<T> Default for CircVec<T> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

// ── Indexing ────────────────────────────────────────────────────────────────
impl<T> Index<usize> for CircVec<T> {
    type Output = T;

    #[inline]
    #[track_caller]
    fn index(&self, index: usize) -> &T {
        self.get(index).expect("out of bounds access")
    }
}

impl<T> IndexMut<usize> for CircVec<T> {
    #[inline]
    #[track_caller]
    fn index_mut(&mut self, index: usize) -> &mut T {
        self.get_mut(index).expect("out of bounds access")
    }
}

// ── Comparison, hashing and formatting ──────────────────────────────────────
impl<T: PartialEq> PartialEq for CircVec<T> {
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

impl<T: Eq> Eq for CircVec<T> {}

macro_rules! impl_eq {
    ([$($generics:tt)*] $rhs:ty) => {
        impl<T: PartialEq<U>, U, $($generics)*> PartialEq<$rhs> for CircVec<T> {
            fn eq(&self, other: &$rhs) -> bool {
                if self.len != other.len() {
                    return false;
                }
                let (front, back) = self.as_slices();
                let (other_front, other_back) = other[..].split_at(front.len());
                front == other_front && back == other_back
            }
        }
    };
}

impl_eq! { [] Vec<U> }
impl_eq! { [] &[U] }
impl_eq! { [] &mut [U] }
impl_eq! { [const N: usize] [U; N] }
impl_eq! { [const N: usize] &[U; N] }
impl_eq! { [const N: usize] &mut [U; N] }

impl<T: PartialOrd> PartialOrd for CircVec<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        self.iter().partial_cmp(other.iter())
    }
}

impl<T: Ord> Ord for CircVec<T> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.iter().cmp(other.iter())
    }
}

impl<T: Hash> Hash for CircVec<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_usize(self.len);
        // Hashing slices could depend on where the values wrap around.
        self.iter().for_each(|value| value.hash(state));
    }
}

impl<T: Debug> Debug for CircVec<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

// ── Iteration ───────────────────────────────────────────────────────────────
impl<T> IntoIterator for CircVec<T> {
    type Item = T;
    type IntoIter = IntoIter<T>;

    #[inline]
    fn into_iter(self) -> IntoIter<T> {
        IntoIter::new(self)
    }
}

impl<'a, T> IntoIterator for &'a CircVec<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;

    #[inline]
    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut CircVec<T> {
    type Item = &'a mut T;
    type IntoIter = IterMut<'a, T>;

    #[inline]
    fn into_iter(self) -> IterMut<'a, T> {
        self.iter_mut()
    }
}

impl<T> FromIterator<T> for CircVec<T> {
    #[inline]
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut this = Self::new();
        this.extend_iter(iter.into_iter());
        this
    }
}

impl<T> Extend<T> for CircVec<T> {
    #[inline]
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        self.extend_iter(iter.into_iter());
    }
}

impl<'a, T: 'a + Copy> Extend<&'a T> for CircVec<T> {
    #[inline]
    fn extend<I: IntoIterator<Item = &'a T>>(&mut self, iter: I) {
        self.extend_iter(iter.into_iter().copied());
    }
}

// ── Conversion ──────────────────────────────────────────────────────────────
/// Takes over the allocation of the [`Vec`], but reallocates it if its
/// capacity isn't a power of two.
impl<T> From<Vec<T>> for CircVec<T> {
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

/// Hands over the allocation, after making the values contiguous.
impl<T> From<CircVec<T>> for Vec<T> {
    fn from(mut values: CircVec<T>) -> Self {
        values.make_contiguous();
        let values = ManuallyDrop::new(values);
        let ptr = values.buf.ptr();
        // SAFETY: the values are contiguous and move to the front. The buffer
        // was allocated like that of a `Vec`, and `values` is forgotten.
        unsafe {
            if values.head != 0 {
                ptr::copy(ptr.add(values.head), ptr, values.len);
            }
            Self::from_raw_parts(ptr, values.len, values.buf.cap())
        }
    }
}

impl<T, const N: usize> From<[T; N]> for CircVec<T> {
    fn from(values: [T; N]) -> Self {
        let values = ManuallyDrop::new(values);
        let mut this = Self::with_capacity(N);
        // SAFETY: the values move into the buffer and are then forgotten.
        unsafe { ptr::copy_nonoverlapping(values.as_ptr(), this.buf.ptr(), N) };
        this.len = N;
        this
    }
}

// ── Reading and writing bytes ───────────────────────────────────────────────
/// Removes bytes from the front.
impl Read for CircVec<u8> {
    /// Reads from the first contiguous part only.
    #[inline]
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let (mut front, _) = self.as_slices();
        let count = Read::read(&mut front, buf)?;
        self.consume(count);
        Ok(count)
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> io::Result<()> {
        let (front, back) = self.as_slices();
        if buf.len() > self.len {
            // Everything available is consumed, as for slices.
            let (first, second) = buf.split_at_mut(front.len());
            first.copy_from_slice(front);
            second[..back.len()].copy_from_slice(back);
            self.clear();
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let (first, second) = buf.split_at_mut(front.len().min(buf.len()));
        first.copy_from_slice(&front[..first.len()]);
        second.copy_from_slice(&back[..second.len()]);
        self.consume(buf.len());
        Ok(())
    }

    fn read_to_end(&mut self, buf: &mut Vec<u8>) -> io::Result<usize> {
        let count = self.len;
        buf.try_reserve(count)?;
        let (front, back) = self.as_slices();
        buf.extend_from_slice(front);
        buf.extend_from_slice(back);
        self.clear();
        Ok(count)
    }
}

/// Reads from the first contiguous part.
impl BufRead for CircVec<u8> {
    #[inline]
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        Ok(self.as_slices().0)
    }

    #[inline]
    fn consume(&mut self, amount: usize) {
        self.drain(..amount);
    }
}

/// Appends bytes to the back, growing as needed.
impl Write for CircVec<u8> {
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
        self.reserve(buf.len());
        // SAFETY: bytes can be copied, and there is room for them.
        unsafe { self.append_parts(buf, &[]) };
        Ok(())
    }

    #[inline]
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
