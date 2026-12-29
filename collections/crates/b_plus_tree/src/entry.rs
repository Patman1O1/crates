//! Entries, which are places in a map that may or may not have a value.

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    mem,
};

use crate::tree::{Pos, Slot, Tree};

// ── `enum Entry<'a, K, V>` ──────────────────────────────────────────────────
/// The place for a key in a map, returned by
/// [`BPlusTree::entry`](crate::BPlusTree::entry).
pub enum Entry<'a, K: 'a, V: 'a> {
    /// There is a value for the key.
    Occupied(OccupiedEntry<'a, K, V>),
    /// There is no value for the key.
    Vacant(VacantEntry<'a, K, V>),
}

impl<'a, K: Ord + Clone, V> Entry<'a, K, V> {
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

impl<'a, K: Ord + Clone, V: Default> Entry<'a, K, V> {
    /// Inserts the default value if there is none, and returns a reference to
    /// the value.
    #[inline]
    pub fn or_default(self) -> &'a mut V {
        self.or_insert_with(V::default)
    }
}

impl<K: Debug + Ord + Clone, V: Debug> Debug for Entry<'_, K, V> {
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
    pub(crate) tree: &'a mut Tree<K, V>,
    /// The position of a pair.
    pub(crate) pos: Pos<K, V>,
}

impl<'a, K: Ord, V> OccupiedEntry<'a, K, V> {
    /// The entry's key, as it is in the map.
    #[inline]
    pub fn key(&self) -> &K {
        // SAFETY: there is a pair at the position.
        unsafe { self.tree.nodes().pair(self.pos).0.as_ref() }
    }

    /// Removes the pair from the map.
    #[inline]
    pub fn remove_entry(self) -> (K, V) {
        // SAFETY: there is a pair at the position, and the entry isn't used
        // again.
        unsafe { self.tree.remove(self.pos).0 }
    }

    /// The value.
    #[inline]
    pub fn get(&self) -> &V {
        // SAFETY: there is a pair at the position.
        unsafe { self.tree.nodes().pair(self.pos).1.as_ref() }
    }

    /// A mutable reference to the value.
    ///
    /// If it should outlive the entry, see [`into_mut`](Self::into_mut).
    #[inline]
    pub fn get_mut(&mut self) -> &mut V {
        // SAFETY: there is a pair at the position.
        unsafe { self.tree.nodes().pair(self.pos).1.as_mut() }
    }

    /// Turns the entry into a mutable reference to the value.
    #[inline]
    pub fn into_mut(self) -> &'a mut V {
        // SAFETY: there is a pair at the position.
        unsafe { self.tree.nodes().pair(self.pos).1.as_mut() }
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

impl<K: Debug + Ord, V: Debug> Debug for OccupiedEntry<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OccupiedEntry").field("key", self.key()).field("value", self.get()).finish()
    }
}

// ── `struct VacantEntry<'a, K, V>` ──────────────────────────────────────────
/// A place in a map that has no value. It is part of [`Entry`].
pub struct VacantEntry<'a, K: 'a, V: 'a> {
    pub(crate) tree: &'a mut Tree<K, V>,
    /// Where the key belongs.
    pub(crate) slot: Slot<K, V>,
    pub(crate) key: K,
}

impl<'a, K: Ord + Clone, V> VacantEntry<'a, K, V> {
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
        // SAFETY: the slot was found for this key, and the tree can't have
        // changed since because it is borrowed.
        let pos = unsafe { self.tree.insert(self.slot, self.key, value) };
        OccupiedEntry { tree: self.tree, pos }
    }
}

impl<K: Debug + Ord + Clone, V> Debug for VacantEntry<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("VacantEntry").field(self.key()).finish()
    }
}
