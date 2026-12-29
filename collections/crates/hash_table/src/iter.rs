//! Iterators over a map.

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    iter::FusedIterator,
    marker::PhantomData,
    mem,
    ptr::NonNull,
};

use crate::raw::{RawIter, RawTable};

/// Implements the traits of an iterator that maps the items of `inner`.
macro_rules! forward {
    ($name:ident<$($lt:lifetime,)? K, V>, $item:ty, $map:expr) => {
        impl<$($lt,)? K, V> Iterator for $name<$($lt,)? K, V> {
            type Item = $item;

            #[inline]
            fn next(&mut self) -> Option<$item> {
                self.inner.next().map($map)
            }

            #[inline]
            fn size_hint(&self) -> (usize, Option<usize>) {
                self.inner.size_hint()
            }

            #[inline]
            fn count(self) -> usize {
                self.inner.len()
            }

            #[inline]
            fn fold<B, F: FnMut(B, $item) -> B>(self, init: B, mut f: F) -> B {
                self.inner.fold(init, |acc, item| f(acc, $map(item)))
            }
        }

        impl<$($lt,)? K, V> ExactSizeIterator for $name<$($lt,)? K, V> {}
        impl<$($lt,)? K, V> FusedIterator for $name<$($lt,)? K, V> {}
    };
}

// ── `struct Iter<'a, K, V>` ─────────────────────────────────────────────────
/// An iterator over the pairs of a map. See [`HashTable::iter`](crate::HashTable::iter).
pub struct Iter<'a, K: 'a, V: 'a> {
    raw: RawIter<(K, V)>,
    marker: PhantomData<&'a (K, V)>,
}

// SAFETY: this is like a `&'a [(K, V)]`.
unsafe impl<K: Sync, V: Sync> Send for Iter<'_, K, V> {}
// SAFETY: as above.
unsafe impl<K: Sync, V: Sync> Sync for Iter<'_, K, V> {}

impl<'a, K, V> Iter<'a, K, V> {
    #[inline]
    pub(crate) fn new(table: &'a RawTable<(K, V)>) -> Self {
        Self { raw: table.iter(), marker: PhantomData }
    }
}

/// Turns a bucket into what [`Iter`] yields.
///
/// # Safety
///
/// The bucket must be full, and only be read during `'a`.
#[inline(always)]
unsafe fn shared<'a, K, V>(bucket: NonNull<(K, V)>) -> (&'a K, &'a V) {
    // SAFETY: guaranteed by the caller.
    let (k, v) = unsafe { bucket.as_ref() };
    (k, v)
}

impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        // SAFETY: the map is borrowed for `'a`.
        self.raw.next().map(|bucket| unsafe { shared(bucket) })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.raw.size_hint()
    }

    #[inline]
    fn count(self) -> usize {
        self.len()
    }

    #[inline]
    fn fold<B, F: FnMut(B, Self::Item) -> B>(self, init: B, mut f: F) -> B {
        // SAFETY: as in `next`.
        self.raw.fold(init, |acc, bucket| f(acc, unsafe { shared(bucket) }))
    }
}

impl<K, V> ExactSizeIterator for Iter<'_, K, V> {}
impl<K, V> FusedIterator for Iter<'_, K, V> {}

impl<K, V> Clone for Iter<'_, K, V> {
    #[inline]
    fn clone(&self) -> Self {
        Self { raw: self.raw.clone(), marker: PhantomData }
    }
}

impl<K, V> Default for Iter<'_, K, V> {
    #[inline]
    fn default() -> Self {
        Self { raw: RawIter::empty(), marker: PhantomData }
    }
}

impl<K: Debug, V: Debug> Debug for Iter<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.clone()).finish()
    }
}

// ── `struct IterMut<'a, K, V>` ──────────────────────────────────────────────
/// An iterator over the pairs of a map, with mutable values. See
/// [`HashTable::iter_mut`](crate::HashTable::iter_mut).
pub struct IterMut<'a, K: 'a, V: 'a> {
    raw: RawIter<(K, V)>,
    marker: PhantomData<(&'a K, &'a mut V)>,
}

// SAFETY: this is like a `&'a mut [(K, V)]`.
unsafe impl<K: Send, V: Send> Send for IterMut<'_, K, V> {}
// SAFETY: as above.
unsafe impl<K: Sync, V: Sync> Sync for IterMut<'_, K, V> {}

impl<'a, K, V> IterMut<'a, K, V> {
    #[inline]
    pub(crate) fn new(table: &'a mut RawTable<(K, V)>) -> Self {
        Self { raw: table.iter(), marker: PhantomData }
    }

    /// The pairs that weren't yielded yet.
    #[inline]
    fn rest(&self) -> Iter<'_, K, V> {
        Iter { raw: self.raw.clone(), marker: PhantomData }
    }
}

/// Turns a bucket into what [`IterMut`] yields.
///
/// # Safety
///
/// The bucket must be full, and not be accessed otherwise during `'a`.
#[inline(always)]
unsafe fn exclusive<'a, K, V>(mut bucket: NonNull<(K, V)>) -> (&'a K, &'a mut V) {
    // SAFETY: guaranteed by the caller.
    let (k, v) = unsafe { bucket.as_mut() };
    (k, v)
}

impl<'a, K, V> Iterator for IterMut<'a, K, V> {
    type Item = (&'a K, &'a mut V);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        // SAFETY: the map is borrowed for `'a`, and each bucket is yielded once.
        self.raw.next().map(|bucket| unsafe { exclusive(bucket) })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.raw.size_hint()
    }

    #[inline]
    fn count(self) -> usize {
        self.len()
    }

    #[inline]
    fn fold<B, F: FnMut(B, Self::Item) -> B>(self, init: B, mut f: F) -> B {
        // SAFETY: as in `next`.
        self.raw.fold(init, |acc, bucket| f(acc, unsafe { exclusive(bucket) }))
    }
}

impl<K, V> ExactSizeIterator for IterMut<'_, K, V> {}
impl<K, V> FusedIterator for IterMut<'_, K, V> {}

impl<K, V> Default for IterMut<'_, K, V> {
    #[inline]
    fn default() -> Self {
        Self { raw: RawIter::empty(), marker: PhantomData }
    }
}

impl<K: Debug, V: Debug> Debug for IterMut<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.rest()).finish()
    }
}

// ── `struct IntoIter<K, V>` ─────────────────────────────────────────────────
/// An iterator that owns the pairs of a map.
pub struct IntoIter<K, V> {
    raw: RawIter<(K, V)>,
    /// Owns the allocation, but none of the pairs. It is the original table,
    /// except that its length is zero.
    _table: RawTable<(K, V)>,
}

// SAFETY: this owns the pairs.
unsafe impl<K: Send, V: Send> Send for IntoIter<K, V> {}
// SAFETY: a `&IntoIter` only gives access to `&K` and `&V`.
unsafe impl<K: Sync, V: Sync> Sync for IntoIter<K, V> {}

impl<K, V> IntoIter<K, V> {
    #[inline]
    pub(crate) fn new(mut table: RawTable<(K, V)>) -> Self {
        let (raw, _table) = table.drain();
        Self { raw, _table }
    }

    /// The pairs that weren't yielded yet.
    #[inline]
    pub(crate) fn rest(&self) -> Iter<'_, K, V> {
        Iter { raw: self.raw.clone(), marker: PhantomData }
    }
}

impl<K, V> Iterator for IntoIter<K, V> {
    type Item = (K, V);

    #[inline]
    fn next(&mut self) -> Option<(K, V)> {
        // SAFETY: each bucket is full, and only read once.
        self.raw.next().map(|bucket| unsafe { bucket.read() })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.raw.size_hint()
    }

    #[inline]
    fn count(self) -> usize {
        self.len()
    }
}

impl<K, V> ExactSizeIterator for IntoIter<K, V> {}
impl<K, V> FusedIterator for IntoIter<K, V> {}

impl<K, V> Default for IntoIter<K, V> {
    #[inline]
    fn default() -> Self {
        Self::new(RawTable::new())
    }
}

impl<K: Debug, V: Debug> Debug for IntoIter<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.rest()).finish()
    }
}

impl<K, V> Drop for IntoIter<K, V> {
    #[inline]
    fn drop(&mut self) {
        drop_rest(&mut self.raw);
    }
}

/// Drops the pairs that weren't yielded.
#[inline]
fn drop_rest<T>(raw: &mut RawIter<T>) {
    if mem::needs_drop::<T>() {
        // SAFETY: each bucket is full, and not used again.
        raw.for_each(|bucket| unsafe { bucket.drop_in_place() });
    }
}

// ── `struct Drain<'a, K, V>` ────────────────────────────────────────────────
/// An iterator that empties a map. See
/// [`HashTable::drain`](crate::HashTable::drain).
pub struct Drain<'a, K: 'a, V: 'a> {
    raw: RawIter<(K, V)>,
    /// The table that is being drained, with a length of zero.
    table: RawTable<(K, V)>,
    /// Where the table goes afterwards. Until then there is an empty one.
    home: &'a mut RawTable<(K, V)>,
}

// SAFETY: this owns the pairs.
unsafe impl<K: Send, V: Send> Send for Drain<'_, K, V> {}
// SAFETY: a `&Drain` only gives access to `&K` and `&V`.
unsafe impl<K: Sync, V: Sync> Sync for Drain<'_, K, V> {}

impl<'a, K, V> Drain<'a, K, V> {
    #[inline]
    pub(crate) fn new(home: &'a mut RawTable<(K, V)>) -> Self {
        let (raw, table) = home.drain();
        Self { raw, table, home }
    }
}

impl<K, V> Iterator for Drain<'_, K, V> {
    type Item = (K, V);

    #[inline]
    fn next(&mut self) -> Option<(K, V)> {
        // SAFETY: each bucket is full, and only read once.
        self.raw.next().map(|bucket| unsafe { bucket.read() })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.raw.size_hint()
    }
}

impl<K, V> ExactSizeIterator for Drain<'_, K, V> {}
impl<K, V> FusedIterator for Drain<'_, K, V> {}

impl<K: Debug, V: Debug> Debug for Drain<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rest: Iter<'_, K, V> = Iter { raw: self.raw.clone(), marker: PhantomData };
        f.debug_list().entries(rest).finish()
    }
}

impl<K, V> Drop for Drain<'_, K, V> {
    #[inline]
    fn drop(&mut self) {
        drop_rest(&mut self.raw);
        self.table.clear();
        mem::swap(self.home, &mut self.table);
    }
}

// ── `struct ExtractIf<'a, K, V, F>` ─────────────────────────────────────────
/// An iterator that removes some pairs of a map. See
/// [`HashTable::extract_if`](crate::HashTable::extract_if).
#[must_use = "iterators are lazy and do nothing unless consumed; \
    use `retain` to remove and discard elements"]
pub struct ExtractIf<'a, K, V, F> {
    raw: RawIter<(K, V)>,
    table: &'a mut RawTable<(K, V)>,
    pred: F,
}

// SAFETY: this is like a `&'a mut HashTable<K, V>` and a predicate.
unsafe impl<K: Send, V: Send, F: Send> Send for ExtractIf<'_, K, V, F> {}
// SAFETY: a `&ExtractIf` doesn't give access to anything.
unsafe impl<K: Sync, V: Sync, F: Sync> Sync for ExtractIf<'_, K, V, F> {}

impl<'a, K, V, F> ExtractIf<'a, K, V, F> {
    #[inline]
    pub(crate) fn new(table: &'a mut RawTable<(K, V)>, pred: F) -> Self {
        Self { raw: table.iter(), table, pred }
    }
}

impl<K, V, F: FnMut(&K, &mut V) -> bool> Iterator for ExtractIf<'_, K, V, F> {
    type Item = (K, V);

    #[inline]
    fn next(&mut self) -> Option<(K, V)> {
        while let Some(index) = self.raw.next_index(self.table) {
            // SAFETY: the bucket is full, and may be removed because it was
            // already yielded.
            unsafe {
                let (k, v) = self.table.bucket(index).as_mut();
                if (self.pred)(k, v) {
                    return Some(self.table.remove_at(index));
                }
            }
        }
        None
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, self.raw.size_hint().1)
    }
}

impl<K, V, F: FnMut(&K, &mut V) -> bool> FusedIterator for ExtractIf<'_, K, V, F> {}

impl<K: Debug, V: Debug, F> Debug for ExtractIf<'_, K, V, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtractIf").finish_non_exhaustive()
    }
}

// ── `struct Keys<'a, K, V>` ─────────────────────────────────────────────────
/// An iterator over the keys of a map. See
/// [`HashTable::keys`](crate::HashTable::keys).
pub struct Keys<'a, K: 'a, V: 'a> {
    pub(crate) inner: Iter<'a, K, V>,
}

forward!(Keys<'a, K, V>, &'a K, |(k, _)| k);

impl<K, V> Clone for Keys<'_, K, V> {
    #[inline]
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone() }
    }
}

impl<K, V> Default for Keys<'_, K, V> {
    #[inline]
    fn default() -> Self {
        Self { inner: Iter::default() }
    }
}

impl<K: Debug, V> Debug for Keys<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.clone()).finish()
    }
}

// ── `struct Values<'a, K, V>` ───────────────────────────────────────────────
/// An iterator over the values of a map. See
/// [`HashTable::values`](crate::HashTable::values).
pub struct Values<'a, K: 'a, V: 'a> {
    pub(crate) inner: Iter<'a, K, V>,
}

forward!(Values<'a, K, V>, &'a V, |(_, v)| v);

impl<K, V> Clone for Values<'_, K, V> {
    #[inline]
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone() }
    }
}

impl<K, V> Default for Values<'_, K, V> {
    #[inline]
    fn default() -> Self {
        Self { inner: Iter::default() }
    }
}

impl<K, V: Debug> Debug for Values<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.clone()).finish()
    }
}

// ── `struct ValuesMut<'a, K, V>` ────────────────────────────────────────────
/// An iterator over mutable references to the values of a map. See
/// [`HashTable::values_mut`](crate::HashTable::values_mut).
pub struct ValuesMut<'a, K: 'a, V: 'a> {
    pub(crate) inner: IterMut<'a, K, V>,
}

forward!(ValuesMut<'a, K, V>, &'a mut V, |(_, v)| v);

impl<K, V> Default for ValuesMut<'_, K, V> {
    #[inline]
    fn default() -> Self {
        Self { inner: IterMut::default() }
    }
}

impl<K, V: Debug> Debug for ValuesMut<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.inner.rest().map(|(_, v)| v)).finish()
    }
}

// ── `struct IntoKeys<K, V>` ─────────────────────────────────────────────────
/// An iterator that owns the keys of a map. See
/// [`HashTable::into_keys`](crate::HashTable::into_keys).
pub struct IntoKeys<K, V> {
    pub(crate) inner: IntoIter<K, V>,
}

forward!(IntoKeys<K, V>, K, |(k, _)| k);

impl<K, V> Default for IntoKeys<K, V> {
    #[inline]
    fn default() -> Self {
        Self { inner: IntoIter::default() }
    }
}

impl<K: Debug, V> Debug for IntoKeys<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.inner.rest().map(|(k, _)| k)).finish()
    }
}

// ── `struct IntoValues<K, V>` ───────────────────────────────────────────────
/// An iterator that owns the values of a map. See
/// [`HashTable::into_values`](crate::HashTable::into_values).
pub struct IntoValues<K, V> {
    pub(crate) inner: IntoIter<K, V>,
}

forward!(IntoValues<K, V>, V, |(_, v)| v);

impl<K, V> Default for IntoValues<K, V> {
    #[inline]
    fn default() -> Self {
        Self { inner: IntoIter::default() }
    }
}

impl<K, V: Debug> Debug for IntoValues<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.inner.rest().map(|(_, v)| v)).finish()
    }
}
