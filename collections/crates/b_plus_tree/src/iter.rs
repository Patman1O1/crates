//! Iterators over a map.

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    iter::FusedIterator,
    marker::PhantomData,
    mem::{self, ManuallyDrop},
    ops::{Bound, RangeBounds},
    ptr::NonNull,
};

use crate::tree::{Nodes, Pos, Tree};

// ── `struct Cursors<K, V>` ──────────────────────────────────────────────────
/// The ends of a sequence of pairs, for iterators that know their length.
struct Cursors<K, V> {
    nodes: Nodes<K, V>,
    /// The first position. Not used if there are no pairs left.
    front: Pos<K, V>,
    /// The position after the last one.
    back: Pos<K, V>,
    len: usize,
}

type Pair<K, V> = (NonNull<K>, NonNull<V>);

impl<K, V> Cursors<K, V> {
    /// Cursors at the ends of a whole tree with `len` pairs.
    #[inline]
    fn new(nodes: Nodes<K, V>, len: usize) -> Self {
        Self { nodes, front: nodes.first(), back: Pos::END, len }
    }

    #[inline(always)]
    fn next(&mut self) -> Option<Pair<K, V>> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        let pos = self.front;
        // SAFETY: there are pairs left, so there is one at `pos`.
        unsafe {
            self.front = self.nodes.next(pos);
            Some(self.nodes.pair(pos))
        }
    }

    #[inline(always)]
    fn next_back(&mut self) -> Option<Pair<K, V>> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        // SAFETY: there are pairs left, so there is one before `back`.
        unsafe {
            self.back = self.nodes.prev(self.back);
            Some(self.nodes.pair(self.back))
        }
    }

    #[inline(always)]
    fn fold<B>(self, init: B, f: impl FnMut(B, Pair<K, V>) -> B) -> B {
        // SAFETY: there are `len` pairs from `front` on.
        unsafe { self.nodes.fold(self.front, self.len, init, f) }
    }
}

impl<K, V> Clone for Cursors<K, V> {
    #[inline]
    fn clone(&self) -> Self {
        Self { ..*self }
    }
}

impl<K, V> Default for Cursors<K, V> {
    #[inline]
    fn default() -> Self {
        Self::new(Tree::new().nodes(), 0)
    }
}

/// Turns a pair of pointers into shared references.
///
/// # Safety
///
/// They must be valid for `'a`.
#[inline(always)]
unsafe fn shared<'a, K, V>((k, v): Pair<K, V>) -> (&'a K, &'a V) {
    // SAFETY: guaranteed by the caller.
    unsafe { (k.as_ref(), v.as_ref()) }
}

/// Turns a pair of pointers into references, of which the second is mutable.
///
/// # Safety
///
/// They must be valid for `'a`, and the value not be accessed otherwise.
#[inline(always)]
unsafe fn exclusive<'a, K, V>((k, mut v): Pair<K, V>) -> (&'a K, &'a mut V) {
    // SAFETY: guaranteed by the caller.
    unsafe { (k.as_ref(), v.as_mut()) }
}

/// Reads a pair.
///
/// # Safety
///
/// The pointers must be valid, and the pair not be used again.
#[inline(always)]
unsafe fn owned<K, V>((k, v): Pair<K, V>) -> (K, V) {
    // SAFETY: guaranteed by the caller.
    unsafe { (k.read(), v.read()) }
}

/// Implements the iterator traits for a type with cursors, of which `$get`
/// turns the pairs into items.
macro_rules! iterator {
    ($name:ident<$($lt:lifetime,)? K, V>, $item:ty, $get:path) => {
        impl<$($lt,)? K, V> Iterator for $name<$($lt,)? K, V> {
            type Item = $item;

            #[inline]
            fn next(&mut self) -> Option<$item> {
                // SAFETY: the pairs are valid, and each is yielded once.
                self.cursors.next().map(|pair| unsafe { $get(pair) })
            }

            #[inline]
            fn size_hint(&self) -> (usize, Option<usize>) {
                (self.cursors.len, Some(self.cursors.len))
            }

            #[inline]
            fn count(self) -> usize {
                self.len()
            }

            #[inline]
            fn last(mut self) -> Option<$item> {
                self.next_back()
            }

            #[inline]
            fn min(mut self) -> Option<$item>
            where
                $item: Ord,
            {
                self.next()
            }

            #[inline]
            fn max(mut self) -> Option<$item>
            where
                $item: Ord,
            {
                self.next_back()
            }

            iterator!(@fold $($lt)? $item, $get);
        }

        impl<$($lt,)? K, V> DoubleEndedIterator for $name<$($lt,)? K, V> {
            #[inline]
            fn next_back(&mut self) -> Option<$item> {
                // SAFETY: as in `next`.
                self.cursors.next_back().map(|pair| unsafe { $get(pair) })
            }
        }

        impl<$($lt,)? K, V> ExactSizeIterator for $name<$($lt,)? K, V> {}
        impl<$($lt,)? K, V> FusedIterator for $name<$($lt,)? K, V> {}
    };
    // An owning iterator has to stay valid if the closure panics, so only the
    // others get this.
    (@fold $lt:lifetime $item:ty, $get:path) => {
        #[inline]
        fn fold<B, F: FnMut(B, $item) -> B>(self, init: B, mut f: F) -> B {
            // SAFETY: as in `next`.
            self.cursors.fold(init, |acc, pair| f(acc, unsafe { $get(pair) }))
        }
    };
    (@fold $item:ty, $get:path) => {};
}

// ── `struct Iter<'a, K, V>` ─────────────────────────────────────────────────
/// An iterator over the pairs of a map. See [`BPlusTree::iter`](crate::BPlusTree::iter).
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct Iter<'a, K: 'a, V: 'a> {
    cursors: Cursors<K, V>,
    marker: PhantomData<&'a (K, V)>,
}

// SAFETY: this is like a `&'a [(K, V)]`.
unsafe impl<K: Sync, V: Sync> Send for Iter<'_, K, V> {}
// SAFETY: as above.
unsafe impl<K: Sync, V: Sync> Sync for Iter<'_, K, V> {}

impl<K, V> Iter<'_, K, V> {
    #[inline]
    pub(crate) fn new(nodes: Nodes<K, V>, len: usize) -> Self {
        Self { cursors: Cursors::new(nodes, len), marker: PhantomData }
    }
}

iterator!(Iter<'a, K, V>, (&'a K, &'a V), shared);

impl<K, V> Clone for Iter<'_, K, V> {
    #[inline]
    fn clone(&self) -> Self {
        Self { cursors: self.cursors.clone(), marker: PhantomData }
    }
}

impl<K, V> Default for Iter<'_, K, V> {
    #[inline]
    fn default() -> Self {
        Self { cursors: Cursors::default(), marker: PhantomData }
    }
}

impl<K: Debug, V: Debug> Debug for Iter<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.clone()).finish()
    }
}

// ── `struct IterMut<'a, K, V>` ──────────────────────────────────────────────
/// An iterator over the pairs of a map, with mutable values. See
/// [`BPlusTree::iter_mut`](crate::BPlusTree::iter_mut).
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct IterMut<'a, K: 'a, V: 'a> {
    cursors: Cursors<K, V>,
    marker: PhantomData<(&'a K, &'a mut V)>,
}

// SAFETY: this is like a `&'a mut [(K, V)]`.
unsafe impl<K: Send, V: Send> Send for IterMut<'_, K, V> {}
// SAFETY: as above.
unsafe impl<K: Sync, V: Sync> Sync for IterMut<'_, K, V> {}

impl<K, V> IterMut<'_, K, V> {
    #[inline]
    pub(crate) fn new(nodes: Nodes<K, V>, len: usize) -> Self {
        Self { cursors: Cursors::new(nodes, len), marker: PhantomData }
    }

    /// The pairs that weren't yielded yet.
    #[inline]
    fn rest(&self) -> Iter<'_, K, V> {
        Iter { cursors: self.cursors.clone(), marker: PhantomData }
    }
}

iterator!(IterMut<'a, K, V>, (&'a K, &'a mut V), exclusive);

impl<K, V> Default for IterMut<'_, K, V> {
    #[inline]
    fn default() -> Self {
        Self { cursors: Cursors::default(), marker: PhantomData }
    }
}

impl<K: Debug, V: Debug> Debug for IterMut<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.rest()).finish()
    }
}

// ── `struct IntoIter<K, V>` ─────────────────────────────────────────────────
/// An iterator that owns the pairs of a map.
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct IntoIter<K, V> {
    cursors: Cursors<K, V>,
    /// Owns the memory. The pairs in it belong to the iterator.
    tree: ManuallyDrop<Tree<K, V>>,
}

// SAFETY: this owns the pairs.
unsafe impl<K: Send, V: Send> Send for IntoIter<K, V> {}
// SAFETY: a `&IntoIter` only gives access to `&K` and `&V`.
unsafe impl<K: Sync, V: Sync> Sync for IntoIter<K, V> {}

impl<K, V> IntoIter<K, V> {
    #[inline]
    pub(crate) fn new(tree: Tree<K, V>) -> Self {
        let tree = ManuallyDrop::new(tree);
        Self { cursors: Cursors::new(tree.nodes(), tree.len()), tree }
    }

    /// The pairs that weren't yielded yet.
    #[inline]
    fn rest(&self) -> Iter<'_, K, V> {
        Iter { cursors: self.cursors.clone(), marker: PhantomData }
    }
}

iterator!(IntoIter<K, V>, (K, V), owned);

impl<K, V> Default for IntoIter<K, V> {
    #[inline]
    fn default() -> Self {
        Self::new(Tree::new())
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
        /// Goes on after a destructor panicked, and finally frees the memory.
        struct Guard<'a, K, V>(&'a mut IntoIter<K, V>);

        impl<K, V> Drop for Guard<'_, K, V> {
            #[inline]
            fn drop(&mut self) {
                if mem::needs_drop::<(K, V)>() {
                    self.0.by_ref().for_each(drop);
                }
                // SAFETY: the pairs are gone, and the tree isn't used again.
                unsafe { self.0.tree.free() };
            }
        }

        let guard = Guard(self);
        if mem::needs_drop::<(K, V)>() {
            guard.0.by_ref().for_each(drop);
        }
    }
}

impl<K, V> Drop for Tree<K, V> {
    #[inline]
    fn drop(&mut self) {
        drop(IntoIter::new(mem::replace(self, Self::new())));
    }
}

// ── `struct Keys<'a, K, V>` and similar ─────────────────────────────────────
/// Defines an iterator that yields one half of the pairs of another.
macro_rules! half {
    (
        $(#[$attr:meta])*
        $name:ident<$($lt:lifetime,)? K, V>($inner:ty), $item:ty, $half:tt
        $rest:ident, $debug:ident
    ) => {
        $(#[$attr])*
        #[must_use = "iterators are lazy and do nothing unless consumed"]
        pub struct $name<$($lt,)? K, V> {
            pub(crate) inner: $inner,
        }

        impl<$($lt,)? K, V> Iterator for $name<$($lt,)? K, V> {
            type Item = $item;

            #[inline]
            fn next(&mut self) -> Option<$item> {
                self.inner.next().map(|pair| pair.$half)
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
            fn last(mut self) -> Option<$item> {
                self.next_back()
            }

            #[inline]
            fn fold<B, F: FnMut(B, $item) -> B>(self, init: B, mut f: F) -> B {
                self.inner.fold(init, |acc, pair| f(acc, pair.$half))
            }
        }

        impl<$($lt,)? K, V> DoubleEndedIterator for $name<$($lt,)? K, V> {
            #[inline]
            fn next_back(&mut self) -> Option<$item> {
                self.inner.next_back().map(|pair| pair.$half)
            }
        }

        impl<$($lt,)? K, V> ExactSizeIterator for $name<$($lt,)? K, V> {}
        impl<$($lt,)? K, V> FusedIterator for $name<$($lt,)? K, V> {}

        impl<$($lt,)? K, V> Default for $name<$($lt,)? K, V> {
            #[inline]
            fn default() -> Self {
                Self { inner: Default::default() }
            }
        }

        half!(@debug $debug $name<$($lt,)? K, V>, $half, $rest);
    };
    (@debug K $name:ident<$($lt:lifetime,)? K, V>, $half:tt, $rest:ident) => {
        impl<$($lt,)? K: Debug, V> Debug for $name<$($lt,)? K, V> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_list().entries(self.inner.$rest().map(|pair| pair.$half)).finish()
            }
        }
    };
    (@debug V $name:ident<$($lt:lifetime,)? K, V>, $half:tt, $rest:ident) => {
        impl<$($lt,)? K, V: Debug> Debug for $name<$($lt,)? K, V> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_list().entries(self.inner.$rest().map(|pair| pair.$half)).finish()
            }
        }
    };
}

half! {
    /// An iterator over the keys of a map. See [`BPlusTree::keys`](crate::BPlusTree::keys).
    Keys<'a, K, V>(Iter<'a, K, V>), &'a K, 0 clone, K
}

impl<K, V> Clone for Keys<'_, K, V> {
    #[inline]
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone() }
    }
}

half! {
    /// An iterator over the values of a map. See
    /// [`BPlusTree::values`](crate::BPlusTree::values).
    Values<'a, K, V>(Iter<'a, K, V>), &'a V, 1 clone, V
}

impl<K, V> Clone for Values<'_, K, V> {
    #[inline]
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone() }
    }
}

half! {
    /// An iterator over mutable references to the values of a map. See
    /// [`BPlusTree::values_mut`](crate::BPlusTree::values_mut).
    ValuesMut<'a, K, V>(IterMut<'a, K, V>), &'a mut V, 1 rest, V
}

half! {
    /// An iterator that owns the keys of a map. See
    /// [`BPlusTree::into_keys`](crate::BPlusTree::into_keys).
    IntoKeys<K, V>(IntoIter<K, V>), K, 0 rest, K
}

half! {
    /// An iterator that owns the values of a map. See
    /// [`BPlusTree::into_values`](crate::BPlusTree::into_values).
    IntoValues<K, V>(IntoIter<K, V>), V, 1 rest, V
}

// ── `struct Range<'a, K, V>` and `struct RangeMut<'a, K, V>` ────────────────
/// The ends of a sequence of pairs whose length isn't known.
///
/// If the order of the keys is inconsistent, `front` can be after `back`. The
/// two then never meet, but stop at opposite ends of the tree.
struct Limits<K, V> {
    nodes: Nodes<K, V>,
    /// The first position.
    front: Pos<K, V>,
    /// The position after the last one.
    back: Pos<K, V>,
}

impl<K, V> Limits<K, V> {
    #[inline(always)]
    fn next(&mut self) -> Option<Pair<K, V>> {
        let pos = self.front;
        if pos == self.back || pos.is_end() {
            return None;
        }
        // SAFETY: only the end has no pair.
        unsafe {
            self.front = self.nodes.next(pos);
            Some(self.nodes.pair(pos))
        }
    }

    #[inline(always)]
    fn next_back(&mut self) -> Option<Pair<K, V>> {
        if self.front == self.back {
            return None;
        }
        // SAFETY: the position is in the tree. Only the end has no pair.
        unsafe {
            let pos = self.nodes.prev(self.back);
            if pos.is_end() {
                self.back = self.front;
                return None;
            }
            self.back = pos;
            Some(self.nodes.pair(pos))
        }
    }
}

impl<K, V> Clone for Limits<K, V> {
    #[inline]
    fn clone(&self) -> Self {
        Self { ..*self }
    }
}

impl<K, V> Default for Limits<K, V> {
    #[inline]
    fn default() -> Self {
        Self { nodes: Tree::new().nodes(), front: Pos::END, back: Pos::END }
    }
}

/// Implements the iterator traits for a type with limits.
macro_rules! range {
    ($name:ident, $item:ty, $get:path) => {
        impl<'a, K, V> $name<'a, K, V> {
            #[inline]
            pub(crate) fn new(nodes: Nodes<K, V>, front: Pos<K, V>, back: Pos<K, V>) -> Self {
                Self { limits: Limits { nodes, front, back }, marker: PhantomData }
            }
        }

        impl<'a, K, V> Iterator for $name<'a, K, V> {
            type Item = $item;

            #[inline]
            fn next(&mut self) -> Option<$item> {
                // SAFETY: the pairs are valid, and each is yielded once.
                self.limits.next().map(|pair| unsafe { $get(pair) })
            }

            #[inline]
            fn last(mut self) -> Option<$item> {
                self.next_back()
            }

            #[inline]
            fn min(mut self) -> Option<$item>
            where
                $item: Ord,
            {
                self.next()
            }

            #[inline]
            fn max(mut self) -> Option<$item>
            where
                $item: Ord,
            {
                self.next_back()
            }
        }

        impl<'a, K, V> DoubleEndedIterator for $name<'a, K, V> {
            #[inline]
            fn next_back(&mut self) -> Option<$item> {
                // SAFETY: as in `next`.
                self.limits.next_back().map(|pair| unsafe { $get(pair) })
            }
        }

        impl<K, V> FusedIterator for $name<'_, K, V> {}

        impl<K, V> Default for $name<'_, K, V> {
            #[inline]
            fn default() -> Self {
                Self { limits: Limits::default(), marker: PhantomData }
            }
        }

        impl<K: Debug, V: Debug> Debug for $name<'_, K, V> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let rest: Range<'_, K, V> =
                    Range { limits: self.limits.clone(), marker: PhantomData };
                f.debug_list().entries(rest).finish()
            }
        }
    };
}

/// An iterator over some pairs of a map. See [`BPlusTree::range`](crate::BPlusTree::range).
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct Range<'a, K: 'a, V: 'a> {
    limits: Limits<K, V>,
    marker: PhantomData<&'a (K, V)>,
}

// SAFETY: this is like a `&'a [(K, V)]`.
unsafe impl<K: Sync, V: Sync> Send for Range<'_, K, V> {}
// SAFETY: as above.
unsafe impl<K: Sync, V: Sync> Sync for Range<'_, K, V> {}

range!(Range, (&'a K, &'a V), shared);

impl<K, V> Clone for Range<'_, K, V> {
    #[inline]
    fn clone(&self) -> Self {
        Self { limits: self.limits.clone(), marker: PhantomData }
    }
}

/// An iterator over some pairs of a map, with mutable values. See
/// [`BPlusTree::range_mut`](crate::BPlusTree::range_mut).
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct RangeMut<'a, K: 'a, V: 'a> {
    limits: Limits<K, V>,
    marker: PhantomData<(&'a K, &'a mut V)>,
}

// SAFETY: this is like a `&'a mut [(K, V)]`.
unsafe impl<K: Send, V: Send> Send for RangeMut<'_, K, V> {}
// SAFETY: as above.
unsafe impl<K: Sync, V: Sync> Sync for RangeMut<'_, K, V> {}

range!(RangeMut, (&'a K, &'a mut V), exclusive);

// ── `struct ExtractIf<'a, K, V, R, F>` ──────────────────────────────────────
/// An iterator that removes some pairs of a map. See
/// [`BPlusTree::extract_if`](crate::BPlusTree::extract_if).
#[must_use = "iterators are lazy and do nothing unless consumed; \
    use `retain` or `extract_if().for_each(drop)` to remove and discard elements"]
pub struct ExtractIf<'a, K, V, R, F> {
    pub(crate) tree: &'a mut Tree<K, V>,
    pub(crate) next: Pos<K, V>,
    pub(crate) range: R,
    pub(crate) pred: F,
}

// SAFETY: this is like a `&'a mut BPlusTree<K, V>`, a range and a predicate.
unsafe impl<K: Send, V: Send, R: Send, F: Send> Send for ExtractIf<'_, K, V, R, F> {}
// SAFETY: as above.
unsafe impl<K: Sync, V: Sync, R: Sync, F: Sync> Sync for ExtractIf<'_, K, V, R, F> {}

impl<K, V, R, F> Iterator for ExtractIf<'_, K, V, R, F>
where
    K: PartialOrd,
    R: RangeBounds<K>,
    F: FnMut(&K, &mut V) -> bool,
{
    type Item = (K, V);

    fn next(&mut self) -> Option<(K, V)> {
        // This also ends the iterator if something panics.
        let mut pos = mem::replace(&mut self.next, Pos::END);
        while !pos.is_end() {
            // SAFETY: there is a pair at the position.
            let (k, v) = unsafe { exclusive(self.tree.nodes().pair(pos)) };
            let in_range = match self.range.end_bound() {
                Bound::Included(end) => k <= end,
                Bound::Excluded(end) => k < end,
                Bound::Unbounded => true,
            };
            if !in_range {
                return None;
            }
            if (self.pred)(k, v) {
                // SAFETY: as above, and the references aren't used again.
                let (pair, next) = unsafe { self.tree.remove(pos) };
                self.next = next;
                return Some(pair);
            }
            // SAFETY: as above.
            pos = unsafe { self.tree.nodes().next(pos) };
        }
        None
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(self.tree.len()))
    }
}

impl<K, V, R, F> FusedIterator for ExtractIf<'_, K, V, R, F>
where
    K: PartialOrd,
    R: RangeBounds<K>,
    F: FnMut(&K, &mut V) -> bool,
{
}

impl<K: Debug, V: Debug, R, F> Debug for ExtractIf<'_, K, V, R, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let peek = if self.next.is_end() {
            None
        } else {
            // SAFETY: there is a pair at the position.
            Some(unsafe { shared(self.tree.nodes().pair(self.next)) })
        };
        f.debug_struct("ExtractIf").field("peek", &peek).finish_non_exhaustive()
    }
}
