//! The trait implementations of [`CircSList`].

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    cmp::Ordering,
    fmt::{self, Debug},
    hash::{Hash, Hasher},
};

use crate::{CircSList, IntoIter, Iter, IterMut, free_nodes};

// ── Ownership ───────────────────────────────────────────────────────────────
impl<T> Drop for CircSList<T> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: the list owns its nodes.
        unsafe { free_nodes(self.first(), self.len) };
    }
}

impl<T: Clone> Clone for CircSList<T> {
    fn clone(&self) -> Self {
        self.iter().cloned().collect()
    }

    /// Reuses the nodes that are there.
    fn clone_from(&mut self, source: &Self) {
        if self.len > source.len {
            drop(self.split_off(source.len));
        }
        let mut source = source.iter();
        for (value, source) in self.iter_mut().zip(&mut source) {
            value.clone_from(source);
        }
        self.extend(source.cloned());
    }
}

impl<T> Default for CircSList<T> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

// ── Comparison, hashing and formatting ──────────────────────────────────────
impl<T: PartialEq> PartialEq for CircSList<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other)
    }
}

impl<T: Eq> Eq for CircSList<T> {}

impl<T: PartialOrd> PartialOrd for CircSList<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        self.iter().partial_cmp(other)
    }
}

impl<T: Ord> Ord for CircSList<T> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.iter().cmp(other)
    }
}

impl<T: Hash> Hash for CircSList<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_usize(self.len);
        for value in self {
            value.hash(state);
        }
    }
}

impl<T: Debug> Debug for CircSList<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self).finish()
    }
}

// ── Iteration and conversion ────────────────────────────────────────────────
impl<T> IntoIterator for CircSList<T> {
    type Item = T;
    type IntoIter = IntoIter<T>;

    #[inline]
    fn into_iter(self) -> IntoIter<T> {
        IntoIter::new(self)
    }
}

impl<'a, T> IntoIterator for &'a CircSList<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;

    #[inline]
    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut CircSList<T> {
    type Item = &'a mut T;
    type IntoIter = IterMut<'a, T>;

    #[inline]
    fn into_iter(self) -> IterMut<'a, T> {
        self.iter_mut()
    }
}

impl<T> FromIterator<T> for CircSList<T> {
    #[inline]
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut list = Self::new();
        list.extend(iter);
        list
    }
}

impl<T> Extend<T> for CircSList<T> {
    #[inline]
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        iter.into_iter().for_each(|value| self.push_back(value));
    }
}

impl<'a, T: 'a + Copy> Extend<&'a T> for CircSList<T> {
    #[inline]
    fn extend<I: IntoIterator<Item = &'a T>>(&mut self, iter: I) {
        self.extend(iter.into_iter().copied());
    }
}

impl<T, const N: usize> From<[T; N]> for CircSList<T> {
    #[inline]
    fn from(values: [T; N]) -> Self {
        Self::from_iter(values)
    }
}
