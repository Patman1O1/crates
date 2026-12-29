//! Trait implementations of [`HashTable`].

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    borrow::Borrow,
    fmt::{self, Debug},
    hash::{BuildHasher, Hash},
    ops::Index,
};
use std::hash::RandomState;

use crate::{HashTable, IntoIter, Iter, IterMut, raw::RawTable};

// ── Copying and creating ────────────────────────────────────────────────────
impl<K: Clone, V: Clone, S: Clone> Clone for HashTable<K, V, S> {
    #[inline]
    fn clone(&self) -> Self {
        Self { hash_builder: self.hash_builder.clone(), table: self.table.clone() }
    }

    #[inline]
    fn clone_from(&mut self, source: &Self) {
        // The pairs of `source` go into the same buckets, so the hasher has to
        // be the same. Clone it first, so that if this panics, neither changes.
        let hash_builder = source.hash_builder.clone();
        self.table.clear();
        self.hash_builder = hash_builder;
        self.table.clone_from(&source.table);
    }
}

impl<K, V, S: Default> Default for HashTable<K, V, S> {
    #[inline]
    fn default() -> Self {
        Self::with_hasher(S::default())
    }
}

impl<K, V, const N: usize> From<[(K, V); N]> for HashTable<K, V, RandomState>
where
    K: Eq + Hash,
{
    /// If a key occurs more than once, the last value is used.
    fn from(arr: [(K, V); N]) -> Self {
        Self::from_iter(arr)
    }
}

// ── Comparing and printing ──────────────────────────────────────────────────
impl<K, V, S> PartialEq for HashTable<K, V, S>
where
    K: Eq + Hash,
    V: PartialEq,
    S: BuildHasher,
{
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self.iter().all(|(k, v)| other.get(k).is_some_and(|other| *v == *other))
    }
}

impl<K, V, S> Eq for HashTable<K, V, S>
where
    K: Eq + Hash,
    V: Eq,
    S: BuildHasher,
{
}

impl<K: Debug, V: Debug, S> Debug for HashTable<K, V, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

// ── Accessing ───────────────────────────────────────────────────────────────
impl<K, Q, V, S> Index<&Q> for HashTable<K, V, S>
where
    K: Eq + Hash + Borrow<Q>,
    Q: Eq + Hash + ?Sized,
    S: BuildHasher,
{
    type Output = V;

    /// The value for a key.
    ///
    /// # Panics
    ///
    /// If there is none.
    #[inline]
    fn index(&self, key: &Q) -> &V {
        self.get(key).expect("no entry found for key")
    }
}

// ── Collecting ──────────────────────────────────────────────────────────────
impl<K, V, S> FromIterator<(K, V)> for HashTable<K, V, S>
where
    K: Eq + Hash,
    S: BuildHasher + Default,
{
    /// If a key occurs more than once, the last value is used.
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut map = Self::with_hasher(S::default());
        map.extend(iter);
        map
    }
}

impl<K, V, S> Extend<(K, V)> for HashTable<K, V, S>
where
    K: Eq + Hash,
    S: BuildHasher,
{
    #[inline]
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, iter: I) {
        let iter = iter.into_iter();
        // If there already are pairs, the new ones may well have the same keys.
        // Making room for half of them means growing at most once more.
        let lower = iter.size_hint().0;
        self.reserve(if self.is_empty() { lower } else { lower.div_ceil(2) });
        iter.for_each(|(k, v)| {
            self.insert(k, v);
        });
    }
}

impl<'a, K, V, S> Extend<(&'a K, &'a V)> for HashTable<K, V, S>
where
    K: Eq + Hash + Copy,
    V: Copy,
    S: BuildHasher,
{
    #[inline]
    fn extend<I: IntoIterator<Item = (&'a K, &'a V)>>(&mut self, iter: I) {
        self.extend(iter.into_iter().map(|(k, v)| (*k, *v)));
    }
}

// ── Iterating ───────────────────────────────────────────────────────────────
impl<'a, K, V, S> IntoIterator for &'a HashTable<K, V, S> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V>;

    #[inline]
    fn into_iter(self) -> Iter<'a, K, V> {
        self.iter()
    }
}

impl<'a, K, V, S> IntoIterator for &'a mut HashTable<K, V, S> {
    type Item = (&'a K, &'a mut V);
    type IntoIter = IterMut<'a, K, V>;

    #[inline]
    fn into_iter(self) -> IterMut<'a, K, V> {
        self.iter_mut()
    }
}

impl<K, V, S> IntoIterator for HashTable<K, V, S> {
    type Item = (K, V);
    type IntoIter = IntoIter<K, V>;

    #[inline]
    fn into_iter(self) -> IntoIter<K, V> {
        IntoIter::new(self.table)
    }
}

impl<K, V, S> HashTable<K, V, S> {
    /// Only checks that the types have the variance that they should.
    #[allow(dead_code)]
    fn assert_covariant<'a>(map: HashTable<&'static K, &'static V>) -> HashTable<&'a K, &'a V> {
        map
    }
}

const _: fn() = || {
    fn assert_auto<T: Send + Sync + core::panic::UnwindSafe>() {}
    assert_auto::<HashTable<u8, u8>>();
    assert_auto::<RawTable<u8>>();
};
