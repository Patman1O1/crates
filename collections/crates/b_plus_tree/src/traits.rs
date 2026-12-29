//! Trait implementations of [`BPlusTree`].

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    borrow::Borrow,
    cmp::Ordering,
    fmt::{self, Debug},
    hash::{Hash, Hasher},
    ops::Index,
};

use crate::{BPlusTree, IntoIter, Iter, IterMut, tree::Builder};

// ── Copying and creating ────────────────────────────────────────────────────
impl<K: Clone, V: Clone> Clone for BPlusTree<K, V> {
    fn clone(&self) -> Self {
        let mut copy = Builder::with_capacity(self.len());
        self.iter().for_each(|(k, v)| copy.push(k.clone(), v.clone()));
        Self { tree: copy.finish() }
    }
}

impl<K, V> Default for BPlusTree<K, V> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Ord + Clone, V, const N: usize> From<[(K, V); N]> for BPlusTree<K, V> {
    /// If a key occurs more than once, the last pair is used.
    fn from(arr: [(K, V); N]) -> Self {
        Self::from_iter(arr)
    }
}

// ── Comparing, hashing and printing ─────────────────────────────────────────
impl<K: PartialEq, V: PartialEq> PartialEq for BPlusTree<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().zip(other).all(|(a, b)| a == b)
    }
}

impl<K: Eq, V: Eq> Eq for BPlusTree<K, V> {}

impl<K: PartialOrd, V: PartialOrd> PartialOrd for BPlusTree<K, V> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        self.iter().partial_cmp(other.iter())
    }
}

impl<K: Ord, V: Ord> Ord for BPlusTree<K, V> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.iter().cmp(other.iter())
    }
}

impl<K: Hash, V: Hash> Hash for BPlusTree<K, V> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_usize(self.len());
        self.iter().for_each(|pair| pair.hash(state));
    }
}

impl<K: Debug, V: Debug> Debug for BPlusTree<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

// ── Accessing ───────────────────────────────────────────────────────────────
impl<K, Q, V> Index<&Q> for BPlusTree<K, V>
where
    K: Borrow<Q> + Ord,
    Q: Ord + ?Sized,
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
impl<K: Ord + Clone, V> FromIterator<(K, V)> for BPlusTree<K, V> {
    /// If a key occurs more than once, the last pair is used.
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut pairs: Vec<(K, V)> = iter.into_iter().collect();
        if pairs.is_empty() {
            return Self::new();
        }
        // The sort is stable, so equal keys stay in the order that they came.
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        let mut tree = Builder::with_capacity(pairs.len());
        let mut pairs = pairs.into_iter();
        let mut last = pairs.next();
        for pair in pairs {
            if let Some(previous) = last.replace(pair)
                && last.as_ref().is_some_and(|last| previous.0 != last.0)
            {
                tree.push(previous.0, previous.1);
            }
        }
        if let Some((k, v)) = last {
            tree.push(k, v);
        }
        Self { tree: tree.finish() }
    }
}

impl<K: Ord + Clone, V> Extend<(K, V)> for BPlusTree<K, V> {
    #[inline]
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, iter: I) {
        iter.into_iter().for_each(|(k, v)| {
            self.insert(k, v);
        });
    }
}

impl<'a, K: Ord + Copy, V: Copy> Extend<(&'a K, &'a V)> for BPlusTree<K, V> {
    #[inline]
    fn extend<I: IntoIterator<Item = (&'a K, &'a V)>>(&mut self, iter: I) {
        self.extend(iter.into_iter().map(|(k, v)| (*k, *v)));
    }
}

// ── Iterating ───────────────────────────────────────────────────────────────
impl<'a, K, V> IntoIterator for &'a BPlusTree<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V>;

    #[inline]
    fn into_iter(self) -> Iter<'a, K, V> {
        self.iter()
    }
}

impl<'a, K, V> IntoIterator for &'a mut BPlusTree<K, V> {
    type Item = (&'a K, &'a mut V);
    type IntoIter = IterMut<'a, K, V>;

    #[inline]
    fn into_iter(self) -> IterMut<'a, K, V> {
        self.iter_mut()
    }
}

impl<K, V> IntoIterator for BPlusTree<K, V> {
    type Item = (K, V);
    type IntoIter = IntoIter<K, V>;

    #[inline]
    fn into_iter(self) -> IntoIter<K, V> {
        IntoIter::new(self.tree)
    }
}
