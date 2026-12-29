//! A hash map with the API of [`std::collections::HashMap`].
//!
//! [`HashTable`] can be used in place of the standard library's map. Its
//! methods, trait implementations and documented behaviour are the same. As in
//! the standard library, the iteration order is arbitrary, and the default
//! hasher is randomly seeded.
//!
//! ```
//! use hash_table::HashTable;
//!
//! let mut stock = HashTable::from([("apples", 3), ("pears", 1)]);
//! *stock.entry("pears").or_insert(0) += 4;
//! stock.remove("apples");
//! assert_eq!(stock, HashTable::from([("pears", 5)]));
//! ```
//!
//! # Differences from the standard library
//!
//! * [`TryReserveError`] is this crate's own type, because the one in the
//!   standard library can't be constructed outside of it.
//! * A `HashTable<K, V>` whose keys or values have a lifetime can't be dropped
//!   after what they borrow from, even if they have no destructor. The
//!   attribute that allows this for `HashMap` is unstable.

#![warn(missing_docs)]

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    borrow::Borrow,
    hash::{BuildHasher, Hash},
    ptr::NonNull,
};
use std::hash::RandomState;

// ── Modules ─────────────────────────────────────────────────────────────────
mod entry;
mod group;
mod iter;
mod raw;
mod traits;

pub use entry::{Entry, OccupiedEntry, VacantEntry};
pub use iter::{
    Drain, ExtractIf, IntoIter, IntoKeys, IntoValues, Iter, IterMut, Keys, Values, ValuesMut,
};
use raw::RawTable;
pub use raw::TryReserveError;

// ── `struct HashTable<K, V, S>` ─────────────────────────────────────────────
/// A hash map.
///
/// Keys must implement [`Eq`] and [`Hash`], and equal keys must have equal
/// hashes. If a key is changed so that this no longer holds, the map may panic,
/// return wrong results or never return, but not cause undefined behaviour.
///
/// See the [crate documentation](crate) for how it relates to
/// [`HashMap`](std::collections::HashMap).
pub struct HashTable<K, V, S = RandomState> {
    pub(crate) hash_builder: S,
    pub(crate) table: RawTable<(K, V)>,
}

/// A closure that hashes the key of a pair, for moving pairs between tables.
#[inline(always)]
pub(crate) fn pair_hasher<K: Hash, V, S: BuildHasher>(s: &S) -> impl Fn(&(K, V)) -> u64 {
    |pair| s.hash_one(&pair.0)
}

impl<K, V> HashTable<K, V, RandomState> {
    /// Creates an empty map. This doesn't allocate.
    #[inline]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty map with room for at least `capacity` pairs.
    #[inline]
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self::with_capacity_and_hasher(capacity, RandomState::default())
    }
}

impl<K, V, S> HashTable<K, V, S> {
    // ── Construction ────────────────────────────────────────────────────────
    /// Creates an empty map that hashes keys with `hash_builder`.
    #[inline]
    pub const fn with_hasher(hash_builder: S) -> Self {
        Self { hash_builder, table: RawTable::new() }
    }

    /// Creates an empty map with room for at least `capacity` pairs that hashes
    /// keys with `hash_builder`.
    #[inline]
    pub fn with_capacity_and_hasher(capacity: usize, hash_builder: S) -> Self {
        Self { hash_builder, table: RawTable::with_capacity(capacity) }
    }

    // ── Size ────────────────────────────────────────────────────────────────
    /// How many pairs the map can hold without reallocating. This is a lower
    /// bound.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.table.capacity()
    }

    /// The number of pairs.
    #[inline]
    pub fn len(&self) -> usize {
        self.table.len()
    }

    /// Whether there are no pairs.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The map's [`BuildHasher`].
    #[inline]
    pub fn hasher(&self) -> &S {
        &self.hash_builder
    }

    // ── Iterating ───────────────────────────────────────────────────────────
    /// An iterator over the keys.
    #[inline]
    pub fn keys(&self) -> Keys<'_, K, V> {
        Keys { inner: self.iter() }
    }

    /// An iterator over the values.
    #[inline]
    pub fn values(&self) -> Values<'_, K, V> {
        Values { inner: self.iter() }
    }

    /// An iterator over mutable references to the values.
    #[inline]
    pub fn values_mut(&mut self) -> ValuesMut<'_, K, V> {
        ValuesMut { inner: self.iter_mut() }
    }

    /// Turns the map into an iterator over its keys.
    #[inline]
    pub fn into_keys(self) -> IntoKeys<K, V> {
        IntoKeys { inner: self.into_iter() }
    }

    /// Turns the map into an iterator over its values.
    #[inline]
    pub fn into_values(self) -> IntoValues<K, V> {
        IntoValues { inner: self.into_iter() }
    }

    /// An iterator over the pairs.
    #[inline]
    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter::new(&self.table)
    }

    /// An iterator over the pairs, with mutable references to the values.
    #[inline]
    pub fn iter_mut(&mut self) -> IterMut<'_, K, V> {
        IterMut::new(&mut self.table)
    }

    // ── Removing many ───────────────────────────────────────────────────────
    /// Removes all pairs, and returns an iterator over them. The allocation is
    /// kept.
    ///
    /// Pairs that the iterator didn't yield are dropped along with it. If the
    /// iterator is leaked, the map is empty and the remaining pairs are leaked
    /// as well.
    #[inline]
    pub fn drain(&mut self) -> Drain<'_, K, V> {
        Drain::new(&mut self.table)
    }

    /// An iterator that removes and yields the pairs for which `pred` returns
    /// `true`.
    ///
    /// Pairs that it didn't get to stay in the map if it is dropped.
    #[inline]
    pub fn extract_if<F>(&mut self, pred: F) -> ExtractIf<'_, K, V, F>
    where
        F: FnMut(&K, &mut V) -> bool,
    {
        ExtractIf::new(&mut self.table, pred)
    }

    /// Removes the pairs for which `f` returns `false`.
    #[inline]
    pub fn retain<F>(&mut self, mut f: F)
    where
        F: FnMut(&K, &mut V) -> bool,
    {
        let mut iter = self.table.iter();
        while let Some(index) = iter.next_index(&self.table) {
            // SAFETY: the bucket is full, and the iterator allows removing it
            // because it was already yielded.
            unsafe {
                let (k, v) = self.table.bucket(index).as_mut();
                if !f(k, v) {
                    drop(self.table.remove_at(index));
                }
            }
        }
    }

    /// Removes all pairs, but keeps the allocation.
    #[inline]
    pub fn clear(&mut self) {
        self.table.clear();
    }
}

impl<K, V, S> HashTable<K, V, S>
where
    K: Eq + Hash,
    S: BuildHasher,
{
    // ── Capacity ────────────────────────────────────────────────────────────
    /// Makes room for at least `additional` more pairs.
    ///
    /// # Panics
    ///
    /// If the new allocation size overflows [`usize`].
    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        self.table.reserve(additional, pair_hasher(&self.hash_builder));
    }

    /// Makes room for at least `additional` more pairs, or returns an error if
    /// that isn't possible.
    ///
    /// # Errors
    ///
    /// If the new allocation size overflows, or the allocator fails.
    #[inline]
    pub fn try_reserve(&mut self, additional: usize) -> Result<(), TryReserveError> {
        self.table.try_reserve(additional, pair_hasher(&self.hash_builder))
    }

    /// Reduces the capacity as much as possible.
    #[inline]
    pub fn shrink_to_fit(&mut self) {
        self.shrink_to(0);
    }

    /// Reduces the capacity to a lower limit. Does nothing if it is already
    /// below that.
    #[inline]
    pub fn shrink_to(&mut self, min_capacity: usize) {
        self.table.shrink_to(min_capacity, pair_hasher(&self.hash_builder));
    }

    // ── Looking up ──────────────────────────────────────────────────────────
    #[inline]
    fn find<Q>(&self, k: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        // There is no point in hashing if the map is empty.
        if self.is_empty() {
            return None;
        }
        let hash = self.hash_builder.hash_one(k);
        self.table.find(hash, |pair| k == pair.0.borrow())
    }

    /// The value for a key.
    #[inline]
    pub fn get<Q>(&self, k: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get_key_value(k).map(|(_, v)| v)
    }

    /// The pair for a key.
    #[inline]
    pub fn get_key_value<Q>(&self, k: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let index = self.find(k)?;
        // SAFETY: the bucket is full.
        let (k, v) = unsafe { self.table.bucket(index).as_ref() };
        Some((k, v))
    }

    /// Whether there is a value for a key.
    #[inline]
    pub fn contains_key<Q>(&self, k: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.find(k).is_some()
    }

    /// A mutable reference to the value for a key.
    #[inline]
    pub fn get_mut<Q>(&mut self, k: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let index = self.find(k)?;
        // SAFETY: the bucket is full.
        Some(unsafe { &mut self.table.bucket(index).as_mut().1 })
    }

    #[inline]
    fn get_disjoint_ptrs<Q, const N: usize>(&mut self, ks: [&Q; N]) -> [Option<NonNull<(K, V)>>; N]
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        ks.map(|k| self.find(k).map(|index| self.table.bucket(index)))
    }

    /// Mutable references to the values for several keys at once.
    ///
    /// # Panics
    ///
    /// If two keys are equal and in the map. Checking this takes a time that is
    /// quadratic in the number of keys.
    #[inline]
    pub fn get_disjoint_mut<Q, const N: usize>(&mut self, ks: [&Q; N]) -> [Option<&'_ mut V>; N]
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let indices = ks.map(|k| self.find(k));
        for (i, index) in indices.iter().enumerate() {
            if index.is_some() && indices[..i].contains(index) {
                panic!("duplicate keys found");
            }
        }
        // SAFETY: the buckets are full and different.
        indices.map(|index| index.map(|i| unsafe { &mut self.table.bucket(i).as_mut().1 }))
    }

    /// Mutable references to the values for several keys at once, without
    /// checking that the keys are different.
    ///
    /// # Safety
    ///
    /// No two keys may be equal, even if the resulting references aren't used.
    #[inline]
    pub unsafe fn get_disjoint_unchecked_mut<Q, const N: usize>(
        &mut self,
        ks: [&Q; N],
    ) -> [Option<&'_ mut V>; N]
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        // SAFETY: the buckets are full. The caller guarantees that they are
        // different.
        self.get_disjoint_ptrs(ks).map(|ptr| ptr.map(|mut p| unsafe { &mut p.as_mut().1 }))
    }

    // ── Inserting ───────────────────────────────────────────────────────────
    /// The entry for a key, which can be used to change the map without looking
    /// the key up again.
    #[inline]
    pub fn entry(&mut self, key: K) -> Entry<'_, K, V> {
        let hash = self.hash_builder.hash_one(&key);
        // A vacant entry doesn't know how to hash, so make room now.
        self.table.reserve(1, pair_hasher(&self.hash_builder));
        match self.table.find_or_slot(hash, |pair| key == pair.0) {
            Ok(index) => Entry::Occupied(OccupiedEntry { table: &mut self.table, index }),
            Err(slot) => Entry::Vacant(VacantEntry { table: &mut self.table, slot, hash, key }),
        }
    }

    /// Inserts a pair. If there already was a value for the key, replaces and
    /// returns it. The key isn't updated in that case.
    #[inline]
    pub fn insert(&mut self, k: K, v: V) -> Option<V> {
        let hash = self.hash_builder.hash_one(&k);
        self.table.reserve(1, pair_hasher(&self.hash_builder));
        match self.table.find_or_slot(hash, |pair| k == pair.0) {
            Ok(index) => {
                // SAFETY: the bucket is full.
                let old = unsafe { &mut self.table.bucket(index).as_mut().1 };
                Some(core::mem::replace(old, v))
            }
            Err(slot) => {
                // SAFETY: the slot was just found for this hash.
                unsafe { self.table.insert_at(slot, hash, (k, v)) };
                None
            }
        }
    }

    // ── Removing ────────────────────────────────────────────────────────────
    /// Removes a key, and returns its value.
    #[inline]
    pub fn remove<Q>(&mut self, k: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.remove_entry(k).map(|(_, v)| v)
    }

    /// Removes a key, and returns its pair.
    #[inline]
    pub fn remove_entry<Q>(&mut self, k: &Q) -> Option<(K, V)>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let index = self.find(k)?;
        // SAFETY: the bucket is full.
        Some(unsafe { self.table.remove_at(index) })
    }
}
