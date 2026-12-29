//! Entries, which are places in a map that may or may not have a value.

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    mem,
};

use crate::raw::RawTable;

// ── `enum Entry<'a, K, V>` ──────────────────────────────────────────────────
/// The place for a key in a map, returned by
/// [`HashTable::entry`](crate::HashTable::entry).
pub enum Entry<'a, K: 'a, V: 'a> {
    /// There is a value for the key.
    Occupied(OccupiedEntry<'a, K, V>),
    /// There is no value for the key.
    Vacant(VacantEntry<'a, K, V>),
}

impl<'a, K, V> Entry<'a, K, V> {
    /// Inserts `default` if there is no value, and returns a reference to the
    /// value.
    #[inline]
    pub fn or_insert(self, default: V) -> &'a mut V {
        match self {
            Self::Occupied(entry) => entry.into_mut(),
            Self::Vacant(entry) => entry.insert(default),
        }
    }

    /// Inserts the result of `default` if there is no value, and returns a
    /// reference to the value.
    #[inline]
    pub fn or_insert_with<F: FnOnce() -> V>(self, default: F) -> &'a mut V {
        match self {
            Self::Occupied(entry) => entry.into_mut(),
            Self::Vacant(entry) => entry.insert(default()),
        }
    }

    /// Inserts the result of `default`, which gets the key, if there is no
    /// value, and returns a reference to the value.
    #[inline]
    pub fn or_insert_with_key<F: FnOnce(&K) -> V>(self, default: F) -> &'a mut V {
        match self {
            Self::Occupied(entry) => entry.into_mut(),
            Self::Vacant(entry) => {
                let value = default(entry.key());
                entry.insert(value)
            }
        }
    }

    /// The entry's key.
    #[inline]
    pub fn key(&self) -> &K {
        match self {
            Self::Occupied(entry) => entry.key(),
            Self::Vacant(entry) => entry.key(),
        }
    }

    /// Calls `f` with the value if there is one.
    #[inline]
    #[must_use]
    pub fn and_modify<F: FnOnce(&mut V)>(mut self, f: F) -> Self {
        if let Self::Occupied(entry) = &mut self {
            f(entry.get_mut());
        }
        self
    }

    /// Sets the value, and returns the entry that is now occupied.
    #[inline]
    pub fn insert_entry(self, value: V) -> OccupiedEntry<'a, K, V> {
        match self {
            Self::Occupied(mut entry) => {
                entry.insert(value);
                entry
            }
            Self::Vacant(entry) => entry.insert_entry(value),
        }
    }
}

impl<'a, K, V: Default> Entry<'a, K, V> {
    /// Inserts the default value if there is none, and returns a reference to
    /// the value.
    #[inline]
    pub fn or_default(self) -> &'a mut V {
        self.or_insert_with(V::default)
    }
}

impl<K: Debug, V: Debug> Debug for Entry<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut tuple = f.debug_tuple("Entry");
        match self {
            Self::Occupied(entry) => tuple.field(entry),
            Self::Vacant(entry) => tuple.field(entry),
        };
        tuple.finish()
    }
}

// ── `struct OccupiedEntry<'a, K, V>` ────────────────────────────────────────
/// A place in a map that has a value. It is part of [`Entry`].
pub struct OccupiedEntry<'a, K: 'a, V: 'a> {
    pub(crate) table: &'a mut RawTable<(K, V)>,
    /// The index of a full bucket.
    pub(crate) index: usize,
}

impl<'a, K, V> OccupiedEntry<'a, K, V> {
    #[inline]
    fn pair(&self) -> &(K, V) {
        // SAFETY: the bucket is full.
        unsafe { self.table.bucket(self.index).as_ref() }
    }

    /// The entry's key, as it is in the map.
    #[inline]
    pub fn key(&self) -> &K {
        &self.pair().0
    }

    /// Removes the pair from the map.
    #[inline]
    pub fn remove_entry(self) -> (K, V) {
        // SAFETY: the bucket is full, and the entry isn't used again.
        unsafe { self.table.remove_at(self.index) }
    }

    /// The value.
    #[inline]
    pub fn get(&self) -> &V {
        &self.pair().1
    }

    /// A mutable reference to the value.
    ///
    /// If it should outlive the entry, see [`into_mut`](Self::into_mut).
    #[inline]
    pub fn get_mut(&mut self) -> &mut V {
        // SAFETY: the bucket is full.
        unsafe { &mut self.table.bucket(self.index).as_mut().1 }
    }

    /// Turns the entry into a mutable reference to the value.
    #[inline]
    pub fn into_mut(self) -> &'a mut V {
        // SAFETY: the bucket is full.
        unsafe { &mut self.table.bucket(self.index).as_mut().1 }
    }

    /// Replaces the value, and returns the old one.
    #[inline]
    pub fn insert(&mut self, value: V) -> V {
        mem::replace(self.get_mut(), value)
    }

    /// Removes the pair from the map, and returns the value.
    #[inline]
    pub fn remove(self) -> V {
        self.remove_entry().1
    }
}

impl<K: Debug, V: Debug> Debug for OccupiedEntry<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OccupiedEntry")
            .field("key", self.key())
            .field("value", self.get())
            .finish_non_exhaustive()
    }
}

// ── `struct VacantEntry<'a, K, V>` ──────────────────────────────────────────
/// A place in a map that has no value. It is part of [`Entry`].
pub struct VacantEntry<'a, K: 'a, V: 'a> {
    pub(crate) table: &'a mut RawTable<(K, V)>,
    /// A slot for the hash.
    pub(crate) slot: usize,
    pub(crate) hash: u64,
    pub(crate) key: K,
}

impl<'a, K: 'a, V: 'a> VacantEntry<'a, K, V> {
    /// The key that would be used.
    #[inline]
    pub fn key(&self) -> &K {
        &self.key
    }

    /// Takes the key back.
    #[inline]
    pub fn into_key(self) -> K {
        self.key
    }

    /// Inserts the value, and returns a reference to it.
    #[inline]
    pub fn insert(self, value: V) -> &'a mut V {
        self.insert_entry(value).into_mut()
    }

    /// Inserts the value, and returns the entry that is now occupied.
    #[inline]
    pub fn insert_entry(self, value: V) -> OccupiedEntry<'a, K, V> {
        // SAFETY: the slot was found for this hash, and the table can't have
        // changed since because it is borrowed.
        unsafe { self.table.insert_at(self.slot, self.hash, (self.key, value)) };
        OccupiedEntry { table: self.table, index: self.slot }
    }
}

impl<K: Debug, V> Debug for VacantEntry<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("VacantEntry").field(self.key()).finish()
    }
}
