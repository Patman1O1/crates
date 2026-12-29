//! An ordered map with the API of [`std::collections::BTreeMap`], as a binary
//! search tree.
//!
//! A binary search tree on its own can become as deep as it has nodes, for
//! example if the keys are inserted in order. To prevent this, a new node that is
//! much deeper than it would be in a balanced tree causes a part of the tree to
//! be rebuilt, as in a "scapegoat tree". Nothing is stored for this, and inserting
//! random keys hardly ever triggers it.
//!
//! All nodes are in one allocation, and are linked to their neighbours in the
//! order of the keys, so iterating doesn't have to walk through the tree.
//! Whenever the allocation has to grow, the nodes are sorted, and the tree is
//! rebuilt with the least possible height.
//!
//! [`Bst`] can be used in place of the standard library's map. Its methods,
//! trait implementations and documented behaviour are the same, except as
//! listed below.
//!
//! ```
//! use bst::Bst;
//!
//! let mut stock = Bst::from([("pears", 1), ("apples", 3)]);
//! *stock.entry("pears").or_insert(0) += 4;
//! stock.insert("plums", 2);
//! assert_eq!(stock.range("b"..).next(), Some((&"pears", &5)));
//! assert_eq!(stock.pop_first(), Some(("apples", 3)));
//! ```
//!
//! # Differences from the standard library
//!
//! * There can be at most 2³² - 2 pairs. Inserting more panics.
//! * Memory is only given back when the map is dropped or cleared. After pairs
//!   are removed, it is used for new ones.
//! * A `Bst<K, V>` whose keys or values have a lifetime can't be dropped after
//!   what they borrow from, even if they have no destructor. The attribute that
//!   allows this for `BTreeMap` is unstable.

#![warn(missing_docs)]

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    borrow::Borrow,
    mem,
    ops::{Bound, RangeBounds},
};

// ── Modules ─────────────────────────────────────────────────────────────────
mod entry;
mod iter;
#[cfg(test)]
mod tests;
mod traits;
mod tree;

pub use entry::{Entry, OccupiedEntry, VacantEntry};
pub use iter::{
    ExtractIf, IntoIter, IntoKeys, IntoValues, Iter, IterMut, Keys, Range, RangeMut, Values,
    ValuesMut,
};
use tree::{Builder, Pos, Tree};

// ── `struct Bst<K, V>` ──────────────────────────────────────────────────────
/// An ordered map.
///
/// If a key is changed so that its order relative to the others changes, the
/// map may panic, return wrong results or never return, but not cause undefined
/// behaviour.
///
/// See the [crate documentation](crate) for how it works and how it relates to
/// [`BTreeMap`](std::collections::BTreeMap).
pub struct Bst<K, V> {
    pub(crate) tree: Tree<K, V>,
}

impl<K, V> Bst<K, V> {
    // ── Construction and size ───────────────────────────────────────────────
    /// Creates an empty map. This doesn't allocate.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self { tree: Tree::new() }
    }

    /// The number of pairs.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.tree.len()
    }

    /// Whether there are no pairs.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Removes all pairs.
    #[inline]
    pub fn clear(&mut self) {
        drop(mem::take(self));
    }

    /// References to the pair at `pos`, or `None` if that is the end.
    ///
    /// # Safety
    ///
    /// `pos` must be a position in this map.
    #[inline(always)]
    unsafe fn pair_at(&self, pos: Pos<K, V>) -> Option<(&K, &V)> {
        if pos.is_end() {
            return None;
        }
        // SAFETY: guaranteed by the caller.
        unsafe {
            let (k, v) = self.tree.nodes().pair(pos);
            Some((k.as_ref(), v.as_ref()))
        }
    }

    // ── Looking up ──────────────────────────────────────────────────────────
    /// The value for a key.
    #[inline]
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q> + Ord,
        Q: Ord + ?Sized,
    {
        self.get_key_value(key).map(|(_, v)| v)
    }

    /// The pair for a key.
    #[inline]
    pub fn get_key_value<Q>(&self, k: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q> + Ord,
        Q: Ord + ?Sized,
    {
        let pos = self.tree.get(k)?;
        // SAFETY: the position was just found.
        unsafe { self.pair_at(pos) }
    }

    /// Whether there is a value for a key.
    #[inline]
    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q> + Ord,
        Q: Ord + ?Sized,
    {
        self.tree.get(key).is_some()
    }

    /// A mutable reference to the value for a key.
    #[inline]
    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q> + Ord,
        Q: Ord + ?Sized,
    {
        let pos = self.tree.get(key)?;
        // SAFETY: the position was just found.
        Some(unsafe { self.tree.nodes().pair(pos).1.as_mut() })
    }

    // ── First and last ──────────────────────────────────────────────────────
    /// The pair with the least key.
    #[inline]
    pub fn first_key_value(&self) -> Option<(&K, &V)>
    where
        K: Ord,
    {
        // SAFETY: the position is in this map.
        unsafe { self.pair_at(self.tree.nodes().first()) }
    }

    /// The pair with the greatest key.
    #[inline]
    pub fn last_key_value(&self) -> Option<(&K, &V)>
    where
        K: Ord,
    {
        // SAFETY: the position is in this map.
        unsafe { self.pair_at(self.tree.nodes().last()) }
    }

    /// The entry with the least key.
    #[inline]
    pub fn first_entry(&mut self) -> Option<OccupiedEntry<'_, K, V>>
    where
        K: Ord,
    {
        let pos = self.tree.nodes().first();
        if pos.is_end() { None } else { Some(OccupiedEntry { tree: &mut self.tree, pos }) }
    }

    /// The entry with the greatest key.
    #[inline]
    pub fn last_entry(&mut self) -> Option<OccupiedEntry<'_, K, V>>
    where
        K: Ord,
    {
        let pos = self.tree.nodes().last();
        if pos.is_end() { None } else { Some(OccupiedEntry { tree: &mut self.tree, pos }) }
    }

    /// Removes the pair with the least key.
    #[inline]
    pub fn pop_first(&mut self) -> Option<(K, V)>
    where
        K: Ord,
    {
        self.first_entry().map(OccupiedEntry::remove_entry)
    }

    /// Removes the pair with the greatest key.
    #[inline]
    pub fn pop_last(&mut self) -> Option<(K, V)>
    where
        K: Ord,
    {
        self.last_entry().map(OccupiedEntry::remove_entry)
    }

    // ── Inserting ───────────────────────────────────────────────────────────
    /// Inserts a pair. If there already was a value for the key, replaces and
    /// returns it. The key isn't updated in that case.
    #[inline]
    pub fn insert(&mut self, key: K, value: V) -> Option<V>
    where
        K: Ord,
    {
        match self.tree.find(&key) {
            // SAFETY: the position was just found.
            Ok(pos) => Some(mem::replace(unsafe { self.tree.nodes().pair(pos).1.as_mut() }, value)),
            Err(slot) => {
                // SAFETY: the slot was just found.
                unsafe { self.tree.insert(slot, key, value) };
                None
            }
        }
    }

    /// The entry for a key, which can be used to change the map without looking
    /// the key up again.
    #[inline]
    pub fn entry(&mut self, key: K) -> Entry<'_, K, V>
    where
        K: Ord,
    {
        match self.tree.find(&key) {
            Ok(pos) => Entry::Occupied(OccupiedEntry { tree: &mut self.tree, pos }),
            Err(slot) => Entry::Vacant(VacantEntry { tree: &mut self.tree, slot, key }),
        }
    }

    /// Moves all pairs of `other` into this map. For keys that are in both, the
    /// value from `other` is used.
    pub fn append(&mut self, other: &mut Self)
    where
        K: Ord,
    {
        if self.is_empty() {
            mem::swap(self, other);
            return;
        }
        let other = mem::take(other);
        // Looking up a few keys is less work than going through both maps.
        if other.len() < self.len() / 16 {
            self.extend(other);
            return;
        }
        let mut merged = Builder::with_capacity(self.len() + other.len());
        let mut left = mem::take(self).into_iter().peekable();
        for (k, v) in other {
            while let Some(pair) = left.next_if(|pair| pair.0 < k) {
                merged.push(pair.0, pair.1);
            }
            match left.next_if(|pair| pair.0 == k) {
                Some((old, _)) => merged.push(old, v),
                None => merged.push(k, v),
            }
        }
        left.for_each(|(k, v)| merged.push(k, v));
        self.tree = merged.finish();
    }

    // ── Removing ────────────────────────────────────────────────────────────
    /// Removes a key, and returns its value.
    #[inline]
    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q> + Ord,
        Q: Ord + ?Sized,
    {
        self.remove_entry(key).map(|(_, v)| v)
    }

    /// Removes a key, and returns its pair.
    #[inline]
    pub fn remove_entry<Q>(&mut self, key: &Q) -> Option<(K, V)>
    where
        K: Borrow<Q> + Ord,
        Q: Ord + ?Sized,
    {
        let pos = self.tree.get(key)?;
        // SAFETY: the position was just found.
        Some(unsafe { self.tree.remove(pos).0 })
    }

    /// Removes the pairs for which `f` returns `false`. They are visited in
    /// order.
    #[inline]
    pub fn retain<F>(&mut self, f: F)
    where
        K: Ord,
        F: FnMut(&K, &mut V) -> bool,
    {
        self.tree.retain(f);
    }

    /// Splits the map in two. Pairs with keys from `key` on are moved to the
    /// returned map.
    #[must_use = "use `retain` or `extract_if` to discard pairs"]
    pub fn split_off<Q>(&mut self, key: &Q) -> Self
    where
        K: Borrow<Q> + Ord,
        Q: Ord + ?Sized,
    {
        let pos = self.tree.bound(key, false);
        // SAFETY: the position was just found.
        Self { tree: unsafe { self.tree.split_off(pos) } }
    }

    /// An iterator that removes and yields the pairs with a key in `range` for
    /// which `pred` returns `true`. They are visited in order.
    ///
    /// Pairs that it didn't get to stay in the map if it is dropped.
    ///
    /// # Panics
    ///
    /// Never because of the range. One that is empty or that ends before it
    /// starts has no pairs.
    #[inline]
    pub fn extract_if<F, R>(&mut self, range: R, pred: F) -> ExtractIf<'_, K, V, R, F>
    where
        K: Ord,
        R: RangeBounds<K>,
        F: FnMut(&K, &mut V) -> bool,
    {
        let next = self.start(range.start_bound());
        ExtractIf { tree: &mut self.tree, next, range, pred }
    }

    // ── Iterating ───────────────────────────────────────────────────────────
    /// The first position in a range that starts with `bound`.
    #[inline]
    fn start<Q>(&self, bound: Bound<&Q>) -> Pos<K, V>
    where
        K: Borrow<Q> + Ord,
        Q: Ord + ?Sized,
    {
        match bound {
            Bound::Included(key) => self.tree.bound(key, false),
            Bound::Excluded(key) => self.tree.bound(key, true),
            Bound::Unbounded => self.tree.nodes().first(),
        }
    }

    /// The first position of a range, and the first one after it.
    #[inline]
    fn limits<Q, R>(&self, range: &R) -> (Pos<K, V>, Pos<K, V>)
    where
        K: Borrow<Q> + Ord,
        Q: Ord + ?Sized,
        R: RangeBounds<Q>,
    {
        // The bounds may be computed on each call, so only ask once.
        let (start, end) = (range.start_bound(), range.end_bound());
        match (start, end) {
            (Bound::Excluded(s), Bound::Excluded(e)) if s == e => {
                panic!("range start and end are equal and excluded in Bst")
            }
            (Bound::Included(s) | Bound::Excluded(s), Bound::Included(e) | Bound::Excluded(e))
                if s > e =>
            {
                panic!("range start is greater than range end in Bst")
            }
            _ => {}
        }
        let end = match end {
            Bound::Included(key) => self.tree.bound(key, true),
            Bound::Excluded(key) => self.tree.bound(key, false),
            Bound::Unbounded => Pos::END,
        };
        (self.start(start), end)
    }

    /// An iterator over the pairs whose keys are in a range, in order.
    ///
    /// # Panics
    ///
    /// If the range starts after it ends, or if the start and the end are equal
    /// and both excluded.
    #[inline]
    pub fn range<T, R>(&self, range: R) -> Range<'_, K, V>
    where
        T: Ord + ?Sized,
        K: Borrow<T> + Ord,
        R: RangeBounds<T>,
    {
        let (front, back) = self.limits(&range);
        Range::new(self.tree.nodes(), front, back)
    }

    /// An iterator over the pairs whose keys are in a range, in order, with
    /// mutable references to the values.
    ///
    /// # Panics
    ///
    /// If the range starts after it ends, or if the start and the end are equal
    /// and both excluded.
    #[inline]
    pub fn range_mut<T, R>(&mut self, range: R) -> RangeMut<'_, K, V>
    where
        T: Ord + ?Sized,
        K: Borrow<T> + Ord,
        R: RangeBounds<T>,
    {
        let (front, back) = self.limits(&range);
        RangeMut::new(self.tree.nodes(), front, back)
    }

    /// An iterator over the pairs, in order of their keys.
    #[inline]
    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter::new(self.tree.nodes(), self.len())
    }

    /// An iterator over the pairs, in order of their keys, with mutable
    /// references to the values.
    #[inline]
    pub fn iter_mut(&mut self) -> IterMut<'_, K, V> {
        IterMut::new(self.tree.nodes(), self.len())
    }

    /// An iterator over the keys, in order.
    #[inline]
    pub fn keys(&self) -> Keys<'_, K, V> {
        Keys { inner: self.iter() }
    }

    /// An iterator over the values, in order of their keys.
    #[inline]
    pub fn values(&self) -> Values<'_, K, V> {
        Values { inner: self.iter() }
    }

    /// An iterator over mutable references to the values, in order of their
    /// keys.
    #[inline]
    pub fn values_mut(&mut self) -> ValuesMut<'_, K, V> {
        ValuesMut { inner: self.iter_mut() }
    }

    /// Turns the map into an iterator over its keys, in order.
    #[inline]
    pub fn into_keys(self) -> IntoKeys<K, V> {
        IntoKeys { inner: self.into_iter() }
    }

    /// Turns the map into an iterator over its values, in order of their keys.
    #[inline]
    pub fn into_values(self) -> IntoValues<K, V> {
        IntoValues { inner: self.into_iter() }
    }
}
