//! Looking at a group of control bytes at once.
//!
//! There is one control byte per bucket. A full bucket has seven bits of its
//! value's hash there, and the high bit is only set if a bucket isn't full.

// ── Constants ───────────────────────────────────────────────────────────────
/// The control byte of a bucket that was never used since the last rehash.
pub(crate) const EMPTY: u8 = 0b1111_1111;

/// The control byte of a bucket whose value was removed, but that searches
/// must not stop at.
pub(crate) const DELETED: u8 = 0b1000_0000;

// ── `struct BitMask` ────────────────────────────────────────────────────────
/// The bytes of a group that match something, with the first in the lowest
/// bits. Iterating yields their offsets.
#[derive(Clone, Copy)]
pub(crate) struct BitMask(Bits);

impl BitMask {
    #[inline(always)]
    pub(crate) fn any(self) -> bool {
        self.0 != 0
    }

    /// The offset of the first match.
    #[inline(always)]
    pub(crate) fn first(self) -> Option<usize> {
        if self.any() { Some(self.0.trailing_zeros() as usize / STRIDE) } else { None }
    }

    /// How many bytes at the start don't match.
    #[inline(always)]
    pub(crate) fn leading_misses(self) -> usize {
        self.0.trailing_zeros() as usize / STRIDE
    }

    /// How many bytes at the end don't match.
    #[inline(always)]
    pub(crate) fn trailing_misses(self) -> usize {
        self.0.leading_zeros() as usize / STRIDE
    }
}

impl Iterator for BitMask {
    type Item = usize;

    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        let first = self.first()?;
        self.0 &= self.0 - 1;
        Some(first)
    }
}

pub(crate) use imp::Group;
use imp::{Bits, STRIDE};

// ── `struct Group`, with SSE2 ───────────────────────────────────────────────
#[cfg(all(target_arch = "x86_64", target_feature = "sse2", not(miri)))]
mod imp {
    use core::arch::x86_64::{
        __m128i, _mm_cmpeq_epi8, _mm_load_si128, _mm_loadu_si128, _mm_movemask_epi8, _mm_set1_epi8,
    };

    use super::{BitMask, EMPTY};

    pub(super) type Bits = u16;

    /// The number of bits per byte in a [`BitMask`].
    pub(super) const STRIDE: usize = 1;

    #[derive(Clone, Copy)]
    pub(crate) struct Group(__m128i);

    impl Group {
        pub(crate) const WIDTH: usize = 16;

        /// # Safety
        ///
        /// There must be `WIDTH` control bytes at `ptr`.
        #[inline(always)]
        pub(crate) unsafe fn load(ptr: *const u8) -> Self {
            // SAFETY: guaranteed by the caller.
            Self(unsafe { _mm_loadu_si128(ptr.cast()) })
        }

        /// # Safety
        ///
        /// As for [`load`](Self::load), and `ptr` must be aligned to `WIDTH`.
        #[inline(always)]
        pub(crate) unsafe fn load_aligned(ptr: *const u8) -> Self {
            // SAFETY: guaranteed by the caller.
            Self(unsafe { _mm_load_si128(ptr.cast()) })
        }

        /// The bytes equal to `byte`.
        #[inline(always)]
        pub(crate) fn matches(self, byte: u8) -> BitMask {
            // SAFETY: SSE2 is enabled.
            unsafe {
                let equal = _mm_cmpeq_epi8(self.0, _mm_set1_epi8(byte.cast_signed()));
                BitMask(_mm_movemask_epi8(equal) as u16)
            }
        }

        #[inline(always)]
        pub(crate) fn matches_empty(self) -> BitMask {
            self.matches(EMPTY)
        }

        #[inline(always)]
        pub(crate) fn matches_empty_or_deleted(self) -> BitMask {
            // SAFETY: SSE2 is enabled.
            BitMask(unsafe { _mm_movemask_epi8(self.0) } as u16)
        }

        #[inline(always)]
        pub(crate) fn matches_full(self) -> BitMask {
            BitMask(!self.matches_empty_or_deleted().0)
        }
    }
}

// ── `struct Group`, with plain integers ─────────────────────────────────────
#[cfg(not(all(target_arch = "x86_64", target_feature = "sse2", not(miri))))]
mod imp {
    use super::{BitMask, DELETED};

    pub(super) type Bits = u64;

    /// The number of bits per byte in a [`BitMask`].
    pub(super) const STRIDE: usize = 8;

    /// The control bytes in little-endian order, so that the first is lowest.
    #[derive(Clone, Copy)]
    pub(crate) struct Group(u64);

    const fn repeat(byte: u8) -> u64 {
        u64::from_ne_bytes([byte; 8])
    }

    impl Group {
        pub(crate) const WIDTH: usize = 8;

        /// # Safety
        ///
        /// There must be `WIDTH` control bytes at `ptr`.
        #[inline(always)]
        pub(crate) unsafe fn load(ptr: *const u8) -> Self {
            // SAFETY: guaranteed by the caller.
            Self(u64::from_le(unsafe { ptr.cast::<u64>().read_unaligned() }))
        }

        /// # Safety
        ///
        /// As for [`load`](Self::load), and `ptr` must be aligned to `WIDTH`.
        #[inline(always)]
        pub(crate) unsafe fn load_aligned(ptr: *const u8) -> Self {
            // SAFETY: guaranteed by the caller.
            Self(u64::from_le(unsafe { ptr.cast::<u64>().read() }))
        }

        /// The bytes equal to `byte`. The byte after a match can also be
        /// reported if it only differs in the lowest bit, so callers must
        /// compare the values anyway.
        #[inline(always)]
        pub(crate) fn matches(self, byte: u8) -> BitMask {
            let difference = self.0 ^ repeat(byte);
            let zeros = difference.wrapping_sub(repeat(1)) & !difference;
            BitMask(zeros & repeat(DELETED))
        }

        #[inline(always)]
        pub(crate) fn matches_empty(self) -> BitMask {
            // Only `EMPTY` has both of the highest bits set.
            BitMask(self.0 & (self.0 << 1) & repeat(DELETED))
        }

        #[inline(always)]
        pub(crate) fn matches_empty_or_deleted(self) -> BitMask {
            BitMask(self.0 & repeat(DELETED))
        }

        #[inline(always)]
        pub(crate) fn matches_full(self) -> BitMask {
            BitMask(!self.0 & repeat(DELETED))
        }
    }
}
