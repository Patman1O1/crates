//! The tree itself.
//!
//! All pairs are in the leaves, which are at the same depth and are linked in
//! the order of the keys. An internal node has one more child than it has keys.
//! These are clones, and separate the children: each key is greater than all
//! keys below the child before it, and not greater than any below the child
//! after it. It doesn't have to be the key of a pair, because it can stay when
//! that is removed.
//!
//! The capacity of a node depends on the type of the pairs, and there is no way
//! yet to use such a number as the length of an array. The nodes are therefore
//! laid out by hand:
//!
//! ```text
//! leaf:     [Header][keys: LEAF_CAP × K][values: LEAF_CAP × V]
//! internal: [Header][keys: CAP × K][children: (CAP + 1) × Node]
//! ```
//!
//! No leaf is empty, unless it is the root. If two neighbouring leaves fit into
//! one after a pair was removed, they are merged. Pairs are never moved from
//! one leaf to another otherwise, because this would need another clone of a
//! key, and removing pairs should be possible without that.

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    alloc::Layout,
    borrow::Borrow,
    cmp::Ordering,
    hint::select_unpredictable,
    marker::PhantomData,
    mem::{self, ManuallyDrop},
    ptr::{self, NonNull},
};
use std::alloc::{alloc, dealloc, handle_alloc_error};

// ── `struct Node<K, V>` ─────────────────────────────────────────────────────
struct Header<K, V> {
    /// The parent, or `None` for the root.
    parent: Option<Node<K, V>>,
    /// The leaves before and after this one. Not used for internal nodes.
    previous: Option<Node<K, V>>,
    next: Option<Node<K, V>>,
    /// Which child of its parent this is.
    index: u16,
    /// The number of keys.
    len: u16,
    /// The number of levels below this one. It is zero for a leaf.
    height: u16,
}

/// A pointer to a node.
struct Node<K, V> {
    ptr: NonNull<Header<K, V>>,
    marker: PhantomData<(K, V)>,
}

impl<K, V> Clone for Node<K, V> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, V> Copy for Node<K, V> {}

impl<K, V> PartialEq for Node<K, V> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.ptr == other.ptr
    }
}

/// Rounds an offset up to the alignment of a type.
const fn align_for<T>(offset: usize) -> usize {
    offset.next_multiple_of(align_of::<T>())
}

/// How many entries of a size to put into a node.
const fn capacity(size: usize, cheap: bool) -> usize {
    let fitting = 512 / if size == 0 { 1 } else { size };
    if !cheap {
        // Small nodes are best if they are searched linearly.
        16
    } else if fitting < 8 {
        8
    } else if fitting > 48 {
        48
    } else {
        fitting / 2 * 2
    }
}

const fn max(a: usize, b: usize) -> usize {
    if a > b { a } else { b }
}

impl<K, V> Node<K, V> {
    // ── Layout ──────────────────────────────────────────────────────────────
    /// The most pairs in a leaf.
    const LEAF_CAP: usize = capacity(size_of::<K>() + size_of::<V>(), Self::CHEAP);

    /// The most keys in an internal node.
    const CAP: usize = capacity(size_of::<K>() + size_of::<Self>(), Self::CHEAP);

    /// The fewest pairs in a leaf without trying to merge it.
    const LEAF_MIN: usize = Self::LEAF_CAP / 3;

    /// The fewest keys that an internal node can have left after one was
    /// removed.
    const MIN: usize = Self::CAP / 3;

    const KEYS: usize = align_for::<K>(size_of::<Header<K, V>>());
    const VALUES: usize = align_for::<V>(Self::KEYS + size_of::<K>() * Self::LEAF_CAP);
    const CHILDREN: usize = align_for::<Self>(Self::KEYS + size_of::<K>() * Self::CAP);

    #[inline]
    const fn layout(height: u16) -> Layout {
        let (size, align) = if height == 0 {
            (Self::VALUES + size_of::<V>() * Self::LEAF_CAP, align_of::<V>())
        } else {
            (Self::CHILDREN + size_of::<Self>() * (Self::CAP + 1), align_of::<Self>())
        };
        let align = max(align, max(align_of::<K>(), align_of::<Header<K, V>>()));
        match Layout::from_size_align(size, align) {
            Ok(layout) => layout,
            Err(_) => panic!("the keys and values are too large"),
        }
    }

    /// Allocates a node without keys.
    #[inline]
    fn new(height: u16) -> Self {
        let layout = const { [Self::layout(0), Self::layout(1)] }[usize::from(height > 0)];
        // SAFETY: the layout includes the header, so it has a size.
        unsafe {
            let Some(ptr) = NonNull::new(alloc(layout).cast::<Header<K, V>>()) else {
                handle_alloc_error(layout)
            };
            ptr.write(Header {
                parent: None,
                previous: None,
                next: None,
                index: 0,
                len: 0,
                height,
            });
            Self { ptr, marker: PhantomData }
        }
    }

    // ── Access ──────────────────────────────────────────────────────────────
    // The node must be allocated for all of these, and indices must be within
    // its capacity. Values only exist in leaves, and children in internal nodes.

    #[inline]
    unsafe fn free(self) {
        // SAFETY: guaranteed by the caller.
        unsafe { dealloc(self.ptr.as_ptr().cast(), Self::layout((*self.ptr.as_ptr()).height)) };
    }

    #[inline(always)]
    unsafe fn len(self) -> usize {
        // SAFETY: guaranteed by the caller.
        usize::from(unsafe { (*self.ptr.as_ptr()).len })
    }

    #[inline(always)]
    unsafe fn set_len(self, len: usize) {
        // SAFETY: guaranteed by the caller.
        unsafe { (*self.ptr.as_ptr()).len = len as u16 };
    }

    #[inline(always)]
    unsafe fn height(self) -> u16 {
        // SAFETY: guaranteed by the caller.
        unsafe { (*self.ptr.as_ptr()).height }
    }

    #[inline(always)]
    unsafe fn is_leaf(self) -> bool {
        // SAFETY: guaranteed by the caller.
        unsafe { self.height() == 0 }
    }

    /// The parent, and which of its children this is.
    #[inline(always)]
    unsafe fn parent(self) -> Option<(Self, usize)> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let parent = (*self.ptr.as_ptr()).parent?;
            Some((parent, usize::from((*self.ptr.as_ptr()).index)))
        }
    }

    #[inline(always)]
    unsafe fn key(self, index: usize) -> NonNull<K> {
        // SAFETY: guaranteed by the caller.
        unsafe { self.ptr.byte_add(Self::KEYS).cast::<K>().add(index) }
    }

    #[inline(always)]
    unsafe fn value(self, index: usize) -> NonNull<V> {
        // SAFETY: guaranteed by the caller.
        unsafe { self.ptr.byte_add(Self::VALUES).cast::<V>().add(index) }
    }

    #[inline(always)]
    unsafe fn child_ptr(self, index: usize) -> NonNull<Self> {
        // SAFETY: guaranteed by the caller.
        unsafe { self.ptr.byte_add(Self::CHILDREN).cast::<Self>().add(index) }
    }

    #[inline(always)]
    unsafe fn child(self, index: usize) -> Self {
        // SAFETY: guaranteed by the caller.
        unsafe { self.child_ptr(index).read() }
    }

    #[inline(always)]
    unsafe fn read(self, index: usize) -> (K, V) {
        // SAFETY: guaranteed by the caller.
        unsafe { (self.key(index).read(), self.value(index).read()) }
    }

    #[inline(always)]
    unsafe fn write(self, index: usize, (key, value): (K, V)) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.key(index).write(key);
            self.value(index).write(value);
        }
    }

    // ── Moving ──────────────────────────────────────────────────────────────
    /// Moves `len` pairs within a node or to another one.
    #[inline(always)]
    unsafe fn move_pairs(self, from: usize, to: Self, at: usize, len: usize) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.key(from).copy_to(to.key(at), len);
            self.value(from).copy_to(to.value(at), len);
        }
    }

    /// Moves `len` children within a node or to another one.
    #[inline]
    unsafe fn move_children(self, from: usize, to: Self, at: usize, len: usize) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.child_ptr(from).copy_to(to.child_ptr(at), len);
            to.adopt(at, len);
        }
    }

    /// Makes the children from `at` on know their place.
    #[inline]
    unsafe fn adopt(self, at: usize, len: usize) {
        for index in at..at + len {
            // SAFETY: guaranteed by the caller.
            unsafe {
                let child = self.child(index).ptr.as_ptr();
                (*child).parent = Some(self);
                (*child).index = index as u16;
            }
        }
    }

    #[inline]
    unsafe fn set_child(self, index: usize, child: Self) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.child_ptr(index).write(child);
            self.adopt(index, 1);
        }
    }

    /// Inserts a pair into a leaf. There must be room.
    #[inline]
    unsafe fn insert_pair(self, index: usize, pair: (K, V)) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let len = self.len();
            self.move_pairs(index, self, index + 1, len - index);
            self.write(index, pair);
            self.set_len(len + 1);
        }
    }

    /// Moves `len` keys within an internal node or to another one.
    #[inline(always)]
    unsafe fn move_keys(self, from: usize, to: Self, at: usize, len: usize) {
        // SAFETY: guaranteed by the caller.
        unsafe { self.key(from).copy_to(to.key(at), len) };
    }

    /// Inserts a key and the child after it into an internal node. There must
    /// be room.
    #[inline]
    unsafe fn insert_child(self, index: usize, key: K, child: Self) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let len = self.len();
            self.move_keys(index, self, index + 1, len - index);
            self.key(index).write(key);
            self.move_children(index + 1, self, index + 2, len - index);
            self.set_child(index + 1, child);
            self.set_len(len + 1);
        }
    }

    /// The leaf before this one.
    #[inline(always)]
    unsafe fn previous(self) -> Option<Self> {
        // SAFETY: guaranteed by the caller.
        unsafe { (*self.ptr.as_ptr()).previous }
    }

    /// The leaf after this one.
    #[inline(always)]
    unsafe fn next(self) -> Option<Self> {
        // SAFETY: guaranteed by the caller.
        unsafe { (*self.ptr.as_ptr()).next }
    }

    // ── Searching ───────────────────────────────────────────────────────────
    /// Whether comparing keys is likely so fast that an unpredictable branch
    /// would take longer.
    const CHEAP: bool = !mem::needs_drop::<K>() && size_of::<K>() <= 16;

    /// The index of the first key that isn't less than `key`, and whether it is
    /// equal. This is for leaves.
    #[inline(always)]
    unsafe fn search<Q>(self, key: &Q) -> (usize, bool)
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        // SAFETY: guaranteed by the caller. Only keys below `len` are used.
        unsafe {
            let len = self.len();
            if Self::CHEAP {
                let index = self.partition(|k| k.borrow().cmp(key) == Ordering::Less);
                let found =
                    index < len && self.key(index).as_ref().borrow().cmp(key) == Ordering::Equal;
                return (index, found);
            }
            for index in 0..len {
                match key.cmp(self.key(index).as_ref().borrow()) {
                    Ordering::Greater => {}
                    Ordering::Equal => return (index, true),
                    Ordering::Less => return (index, false),
                }
            }
            (len, false)
        }
    }

    /// Which child of an internal node a key belongs to.
    #[inline(always)]
    unsafe fn search_children<Q>(self, key: &Q) -> usize
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        // SAFETY: guaranteed by the caller.
        unsafe { self.partition(|k| k.borrow().cmp(key) != Ordering::Greater) }
    }

    /// The number of keys for which `before` returns `true`. If the order is
    /// consistent, those come first.
    #[inline(always)]
    unsafe fn partition(self, before: impl Fn(&K) -> bool) -> usize {
        // SAFETY: guaranteed by the caller. Only keys below `len` are used.
        unsafe {
            let len = self.len();
            let keys = self.key(0);
            if Self::CHEAP {
                // A binary search without early exit, so that the number of
                // steps only depends on the length.
                let mut base = 0;
                let mut size = len;
                while size > 1 {
                    let half = size / 2;
                    let less = before(keys.add(base + half).as_ref());
                    base = select_unpredictable(less, base + half, base);
                    size -= half;
                }
                if len > 0 {
                    base += usize::from(before(keys.add(base).as_ref()));
                }
                base
            } else {
                // The comparisons of a linear search are easier to predict than
                // those of a binary search, which matters more than how many
                // there are.
                let mut index = 0;
                while index < len && before(keys.add(index).as_ref()) {
                    index += 1;
                }
                index
            }
        }
    }
}

// ── `struct Pos<K, V>` ──────────────────────────────────────────────────────
/// The position of a pair, or the end.
pub(crate) struct Pos<K, V> {
    node: Option<Node<K, V>>,
    index: usize,
}

/// Where a key that isn't in the tree belongs: a position in a leaf, or nowhere
/// if there is no leaf yet.
pub(crate) type Slot<K, V> = Pos<K, V>;

impl<K, V> Pos<K, V> {
    /// The position after the last pair, which is also the one before the first.
    pub(crate) const END: Self = Self { node: None, index: 0 };

    #[inline(always)]
    const fn new(node: Node<K, V>, index: usize) -> Self {
        Self { node: Some(node), index }
    }

    #[inline(always)]
    pub(crate) fn is_end(self) -> bool {
        self.node.is_none()
    }
}

impl<K, V> Clone for Pos<K, V> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, V> Copy for Pos<K, V> {}

impl<K, V> PartialEq for Pos<K, V> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node && self.index == other.index
    }
}

impl<K, V> Node<K, V> {
    /// The first pair at or after an index of a leaf, which may be the length.
    #[inline(always)]
    unsafe fn pos_from(self, index: usize) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller. Leaves aren't empty.
        unsafe {
            if index < self.len() {
                Pos::new(self, index)
            } else {
                Pos { node: self.next(), index: 0 }
            }
        }
    }
}

// ── `struct Nodes<K, V>` ────────────────────────────────────────────────────
/// The first and the last leaf of a tree, for walking through it. If there are
/// no pairs, there are no leaves.
pub(crate) struct Nodes<K, V> {
    ends: Option<(Node<K, V>, Node<K, V>)>,
}

impl<K, V> Clone for Nodes<K, V> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, V> Copy for Nodes<K, V> {}

impl<K, V> Nodes<K, V> {
    /// The first position, or the end if there are no pairs.
    #[inline]
    pub(crate) fn first(self) -> Pos<K, V> {
        self.ends.map_or(Pos::END, |(first, _)| Pos::new(first, 0))
    }

    /// The last position, or the end if there are no pairs.
    #[inline]
    pub(crate) fn last(self) -> Pos<K, V> {
        // SAFETY: the leaf is part of the tree and not empty.
        self.ends.map_or(Pos::END, |(_, last)| Pos::new(last, unsafe { last.len() } - 1))
    }

    /// The position after `pos`.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree, and not be the end.
    #[inline(always)]
    pub(crate) unsafe fn next(self, pos: Pos<K, V>) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller.
        unsafe { pos.node.unwrap_unchecked().pos_from(pos.index + 1) }
    }

    /// The position before `pos`.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree.
    #[inline(always)]
    pub(crate) unsafe fn prev(self, pos: Pos<K, V>) -> Pos<K, V> {
        let Some(node) = pos.node else { return self.last() };
        if pos.index > 0 {
            return Pos::new(node, pos.index - 1);
        }
        // SAFETY: guaranteed by the caller. Leaves aren't empty.
        unsafe { node.previous().map_or(Pos::END, |leaf| Pos::new(leaf, leaf.len() - 1)) }
    }

    /// Pointers to the pair at `pos`.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree, and not be the end.
    #[inline(always)]
    pub(crate) unsafe fn pair(self, pos: Pos<K, V>) -> (NonNull<K>, NonNull<V>) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let node = pos.node.unwrap_unchecked();
            (node.key(pos.index), node.value(pos.index))
        }
    }

    /// Calls `f` with the next `len` pairs, starting at `pos`.
    ///
    /// # Safety
    ///
    /// There must be that many.
    #[inline(always)]
    pub(crate) unsafe fn fold<B>(
        self,
        mut pos: Pos<K, V>,
        mut len: usize,
        init: B,
        mut f: impl FnMut(B, (NonNull<K>, NonNull<V>)) -> B,
    ) -> B {
        let mut acc = init;
        while len > 0 {
            // SAFETY: guaranteed by the caller.
            unsafe {
                let leaf = pos.node.unwrap_unchecked();
                let end = leaf.len().min(pos.index + len);
                for index in pos.index..end {
                    acc = f(acc, (leaf.key(index), leaf.value(index)));
                }
                len -= end - pos.index;
                pos = Pos { node: leaf.next(), index: 0 };
            }
        }
        acc
    }
}

// ── `struct Tree<K, V>` ─────────────────────────────────────────────────────
pub(crate) struct Tree<K, V> {
    root: Option<Node<K, V>>,
    /// The first and the last leaf, if there is a root.
    ends: Option<(Node<K, V>, Node<K, V>)>,
    len: usize,
}

// SAFETY: the tree owns its pairs.
unsafe impl<K: Send, V: Send> Send for Tree<K, V> {}
// SAFETY: a `&Tree` only gives access to `&K` and `&V`.
unsafe impl<K: Sync, V: Sync> Sync for Tree<K, V> {}

impl<K, V> Tree<K, V> {
    #[inline]
    pub(crate) const fn new() -> Self {
        Self { root: None, ends: None, len: 0 }
    }

    /// A tree with a single node.
    #[inline]
    fn with_leaf(leaf: Node<K, V>, len: usize) -> Self {
        Self { root: Some(leaf), ends: Some((leaf, leaf)), len }
    }

    #[inline]
    pub(crate) const fn len(&self) -> usize {
        self.len
    }

    #[inline(always)]
    pub(crate) fn nodes(&self) -> Nodes<K, V> {
        // The root stays when the last pair is removed.
        Nodes { ends: if self.len == 0 { None } else { self.ends } }
    }

    /// Frees the memory, but doesn't drop the pairs.
    ///
    /// # Safety
    ///
    /// The tree must not be used again.
    #[inline]
    pub(crate) unsafe fn free(&mut self) {
        unsafe fn free<K, V>(node: Node<K, V>, height: u16) {
            // SAFETY: guaranteed by the caller. The keys of internal nodes are
            // clones, which don't belong to a pair.
            unsafe {
                if height > 0 {
                    for index in 0..=node.len() {
                        free(node.child(index), height - 1);
                    }
                    if mem::needs_drop::<K>() {
                        ptr::slice_from_raw_parts_mut(node.key(0).as_ptr(), node.len())
                            .drop_in_place();
                    }
                }
                node.free();
            }
        }

        if let Some(root) = self.root {
            // SAFETY: guaranteed by the caller.
            unsafe { free(root, root.height()) };
        }
    }

    // ── Searching ───────────────────────────────────────────────────────────
    /// The position of a key, or if there is none, that in a leaf where it
    /// belongs.
    #[inline(always)]
    fn search<Q>(&self, key: &Q) -> Result<Pos<K, V>, Slot<K, V>>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let Some(mut node) = self.root else { return Err(Pos::END) };
        // SAFETY: the nodes are part of the tree.
        unsafe {
            for _ in 0..node.height() {
                node = node.child(node.search_children(key));
            }
            let (index, found) = node.search(key);
            if found { Ok(Pos::new(node, index)) } else { Err(Pos::new(node, index)) }
        }
    }

    /// The position of a key.
    #[inline]
    pub(crate) fn get<Q>(&self, key: &Q) -> Option<Pos<K, V>>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.search(key).ok()
    }

    /// The position of a key, or where to insert it.
    #[inline]
    pub(crate) fn find(&self, key: &K) -> Result<Pos<K, V>, Slot<K, V>>
    where
        K: Ord,
    {
        self.search(key)
    }

    /// The first position whose key isn't less than `key`. With `after`, it
    /// isn't equal to it either.
    #[inline]
    pub(crate) fn bound<Q>(&self, key: &Q, after: bool) -> Pos<K, V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        // SAFETY: the positions are in the tree.
        unsafe {
            match self.search(key) {
                Ok(pos) if after => self.nodes().next(pos),
                Ok(pos) => pos,
                Err(Pos { node: Some(leaf), index }) => leaf.pos_from(index),
                Err(end) => end,
            }
        }
    }

    // ── Inserting ───────────────────────────────────────────────────────────
    /// Inserts a pair, and returns its position.
    ///
    /// # Safety
    ///
    /// The slot must come from [`find`](Self::find), with no changes since.
    #[inline]
    pub(crate) unsafe fn insert(&mut self, slot: Slot<K, V>, key: K, value: V) -> Pos<K, V>
    where
        K: Clone,
    {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let leaf = slot.node.unwrap_or_else(|| {
                let leaf = Node::new(0);
                *self = Self::with_leaf(leaf, 0);
                leaf
            });
            let pos = if leaf.len() < Node::<K, V>::LEAF_CAP {
                leaf.insert_pair(slot.index, (key, value));
                Pos::new(leaf, slot.index)
            } else {
                self.insert_split(leaf, slot.index, key, value)
            };
            self.len += 1;
            pos
        }
    }

    /// Inserts a pair into a full leaf.
    #[inline(never)]
    unsafe fn insert_split(&mut self, leaf: Node<K, V>, index: usize, key: K, value: V) -> Pos<K, V>
    where
        K: Clone,
    {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let cap = Node::<K, V>::LEAF_CAP;
            // Usually split in the middle. But if this is an end of the tree,
            // the next pairs will likely be inserted there as well, so leave
            // the other leaf as full as it can be.
            let middle = if index == cap && leaf.next().is_none() {
                cap
            } else if index == 0 && leaf.previous().is_none() {
                0
            } else {
                cap / 2
            };
            // This can panic, so do it before anything changes.
            let separator =
                if middle == cap { key.clone() } else { leaf.key(middle).as_ref().clone() };

            let right = Node::new(0);
            leaf.move_pairs(middle, right, 0, cap - middle);
            leaf.set_len(middle);
            right.set_len(cap - middle);
            self.link_after(leaf, right);
            let pos = if index <= middle && middle < cap {
                Pos::new(leaf, index)
            } else {
                Pos::new(right, index - middle)
            };
            pos.node.unwrap_unchecked().insert_pair(pos.index, (key, value));
            self.insert_above(leaf, separator, right);
            pos
        }
    }

    /// Links a new leaf after another one.
    #[inline]
    unsafe fn link_after(&mut self, leaf: Node<K, V>, new: Node<K, V>) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let next = leaf.next();
            (*new.ptr.as_ptr()).previous = Some(leaf);
            (*new.ptr.as_ptr()).next = next;
            (*leaf.ptr.as_ptr()).next = Some(new);
            match next {
                Some(next) => (*next.ptr.as_ptr()).previous = Some(new),
                None => self.ends = self.ends.map(|(first, _)| (first, new)),
            }
        }
    }

    /// Inserts a new node after another one into its parent, with the key that
    /// separates them.
    unsafe fn insert_above(&mut self, mut left: Node<K, V>, mut key: K, mut right: Node<K, V>) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            while let Some((parent, index)) = left.parent() {
                let cap = Node::<K, V>::CAP;
                if parent.len() < cap {
                    parent.insert_child(index, key, right);
                    return;
                }
                // Split the parent, in the middle or at the end as with leaves.
                // The middle key goes up.
                let middle = if index == cap && parent.is_last() {
                    cap - 1
                } else if index < cap / 2 {
                    cap / 2 - 1
                } else {
                    cap / 2
                };
                let new = Node::new(parent.height());
                let moved = cap - middle - 1;
                parent.move_keys(middle + 1, new, 0, moved);
                parent.move_children(middle + 1, new, 0, moved + 1);
                let up = parent.key(middle).read();
                parent.set_len(middle);
                new.set_len(moved);
                if index <= middle {
                    parent.insert_child(index, key, right);
                } else {
                    new.insert_child(index - middle - 1, key, right);
                }
                (left, key, right) = (parent, up, new);
            }
            let root = Node::new(left.height() + 1);
            root.key(0).write(key);
            root.set_child(0, left);
            root.set_child(1, right);
            root.set_len(1);
            self.root = Some(root);
        }
    }

    // ── Removing ────────────────────────────────────────────────────────────
    /// Removes the pair at `pos`, and returns it and the position after it.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree, and not be the end.
    #[inline]
    pub(crate) unsafe fn remove(&mut self, pos: Pos<K, V>) -> ((K, V), Pos<K, V>) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.len -= 1;
            let leaf = pos.node.unwrap_unchecked();
            let pair = leaf.read(pos.index);
            let len = leaf.len() - 1;
            leaf.move_pairs(pos.index + 1, leaf, pos.index, len - pos.index);
            leaf.set_len(len);
            let next = if len < Node::<K, V>::LEAF_MIN {
                self.merge_leaf(leaf, pos.index)
            } else {
                leaf.pos_from(pos.index)
            };
            (pair, next)
        }
    }

    /// Merges a leaf with one next to it if they fit into one, or removes it if
    /// it is empty. Returns the first position from `index` in the leaf on.
    #[inline(never)]
    unsafe fn merge_leaf(&mut self, leaf: Node<K, V>, index: usize) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let Some((parent, place)) = leaf.parent() else {
                // Only the root can be empty.
                return if leaf.len() > 0 { leaf.pos_from(index) } else { Pos::END };
            };
            let len = leaf.len();
            let fits = |sibling: Node<K, V>| len + sibling.len() <= Node::<K, V>::LEAF_CAP;
            let (left, right, pos) = if place > 0 && fits(parent.child(place - 1)) {
                let left = parent.child(place - 1);
                (left, leaf, Pos::new(left, left.len() + index))
            } else if place < parent.len() && fits(parent.child(place + 1)) {
                (leaf, parent.child(place + 1), Pos::new(leaf, index))
            } else {
                // An empty leaf fits into any other, and has a sibling.
                return leaf.pos_from(index);
            };
            let (left_len, right_len) = (left.len(), right.len());
            right.move_pairs(0, left, left_len, right_len);
            left.set_len(left_len + right_len);
            let next = right.next();
            (*left.ptr.as_ptr()).next = next;
            match next {
                Some(next) => (*next.ptr.as_ptr()).previous = Some(left),
                None => self.ends = self.ends.map(|(first, _)| (first, left)),
            }
            let index = usize::from((*left.ptr.as_ptr()).index);
            right.free();
            let separator = parent.key(index).read();
            Self::remove_child(parent, index);
            self.rebalance(parent);
            // This can panic, so do it after everything else.
            drop(separator);
            pos.node.unwrap_unchecked().pos_from(pos.index)
        }
    }

    /// Closes the gap that a key and the child after it left.
    unsafe fn remove_child(node: Node<K, V>, index: usize) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let len = node.len() - 1;
            node.move_keys(index + 1, node, index, len - index);
            node.move_children(index + 2, node, index + 1, len - index);
            node.set_len(len);
        }
    }

    /// Gives an internal node more children, or merges it with a sibling. If
    /// that leaves too few in the parent, this goes on there.
    unsafe fn rebalance(&mut self, mut node: Node<K, V>) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            while node.len() < Node::<K, V>::MIN {
                let Some((parent, place)) = node.parent() else {
                    self.shrink_root();
                    return;
                };
                if !Self::balance(parent, place.saturating_sub(1)) {
                    return;
                }
                node = parent;
            }
        }
    }

    /// Merges the internal nodes at `index` and after it if they fit into one,
    /// and otherwise moves children so that both have about the same number.
    /// Returns whether they were merged.
    unsafe fn balance(parent: Node<K, V>, index: usize) -> bool {
        // SAFETY: guaranteed by the caller. The key between the two nodes is
        // moved through as well.
        unsafe {
            let (left, right) = (parent.child(index), parent.child(index + 1));
            let (left_len, right_len) = (left.len(), right.len());
            let total = left_len + right_len;
            if total < Node::<K, V>::CAP {
                parent.move_keys(index, left, left_len, 1);
                right.move_keys(0, left, left_len + 1, right_len);
                right.move_children(0, left, left_len + 1, right_len + 1);
                left.set_len(total + 1);
                right.free();
                Self::remove_child(parent, index);
                return true;
            }

            let new_left = total / 2;
            if new_left < left_len {
                let moved = left_len - new_left;
                right.move_keys(0, right, moved, right_len);
                parent.move_keys(index, right, moved - 1, 1);
                left.move_keys(new_left + 1, right, 0, moved - 1);
                left.move_keys(new_left, parent, index, 1);
                right.move_children(0, right, moved, right_len + 1);
                left.move_children(new_left + 1, right, 0, moved);
            } else if new_left > left_len {
                let moved = new_left - left_len;
                parent.move_keys(index, left, left_len, 1);
                right.move_keys(0, left, left_len + 1, moved - 1);
                right.move_keys(moved - 1, parent, index, 1);
                right.move_keys(moved, right, 0, right_len - moved);
                right.move_children(0, left, left_len + 1, moved);
                right.move_children(moved, right, 0, right_len + 1 - moved);
            }
            left.set_len(new_left);
            right.set_len(total - new_left);
            false
        }
    }

    /// Removes the root as long as it only has a single child.
    unsafe fn shrink_root(&mut self) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            while let Some(root) = self.root
                && root.len() == 0
                && !root.is_leaf()
            {
                let child = root.child(0);
                (*child.ptr.as_ptr()).parent = None;
                self.root = Some(child);
                root.free();
            }
        }
    }

    /// Makes sure that the first or last internal node on each level has a key.
    unsafe fn fix_border(&mut self, last: bool) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.shrink_root();
            let Some(mut node) = self.root else { return };
            while node.height() > 1 {
                let index = if last { node.len() } else { 0 };
                let child = node.child(index);
                if node.len() == 0 {
                    // Only the root can run out of keys here. Other nodes had
                    // enough of them, and each time that the child is merged
                    // with a sibling, it gets at least two more.
                    self.shrink_root();
                    node = self.root.unwrap_unchecked();
                } else if child.len() < Node::<K, V>::MIN {
                    Self::balance(node, index.saturating_sub(1));
                } else {
                    node = child;
                }
            }
            // A root that is right above the leaves may still have only one.
            self.shrink_root();
        }
    }

    /// Removes the pairs for which `f` returns `false`.
    pub(crate) fn retain(&mut self, mut f: impl FnMut(&K, &mut V) -> bool) {
        let mut pos = self.nodes().first();
        while !pos.is_end() {
            // SAFETY: there is a pair at the position.
            unsafe {
                let (key, mut value) = self.nodes().pair(pos);
                pos = if f(key.as_ref(), value.as_mut()) {
                    self.nodes().next(pos)
                } else {
                    self.remove(pos).1
                };
            }
        }
    }

    /// Moves the pairs from `pos` on to a new tree.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree.
    pub(crate) unsafe fn split_off(&mut self, pos: Pos<K, V>) -> Self {
        let Some(leaf) = pos.node else { return Self::new() };
        if pos == self.nodes().first() {
            return mem::replace(self, Self::new());
        }
        // SAFETY: guaranteed by the caller.
        unsafe {
            // Cut the list of leaves in two.
            let (left_leaf, right_leaf) = if pos.index > 0 {
                let right = Node::new(0);
                let moved = leaf.len() - pos.index;
                leaf.move_pairs(pos.index, right, 0, moved);
                leaf.set_len(pos.index);
                right.set_len(moved);
                self.link_after(leaf, right);
                (leaf, right)
            } else {
                (leaf.previous().unwrap_unchecked(), leaf)
            };
            (*left_leaf.ptr.as_ptr()).next = None;
            (*right_leaf.ptr.as_ptr()).previous = None;
            let (first, last) = self.ends.unwrap_unchecked();
            self.ends = Some((first, left_leaf));

            // Cut the nodes above in two. If the leaf was cut, `new` is the node
            // that comes after `node`. Otherwise `node` is the first one on the
            // right side.
            let mut new = if pos.index > 0 { Some(right_leaf) } else { None };
            let mut node = leaf;
            let mut separator = None;
            while let Some((parent, place)) = node.parent() {
                let len = parent.len();
                if new.is_some() || place > 0 {
                    let right = Node::new(parent.height());
                    parent.move_keys(place, right, 0, len - place);
                    right.set_len(len - place);
                    if let Some(new) = new {
                        parent.move_children(place + 1, right, 1, len - place);
                        right.set_child(0, new);
                        parent.set_len(place);
                    } else {
                        parent.move_children(place, right, 0, len - place + 1);
                        separator = Some(parent.key(place - 1).read());
                        parent.set_len(place - 1);
                    }
                    new = Some(right);
                }
                node = parent;
            }
            let mut other = Self { root: new, ends: Some((right_leaf, last)), len: 0 };
            self.fix_border(true);
            other.fix_border(false);

            // Count the pairs on both sides, until one of them is done.
            let (mut left, mut right) = (Some(left_leaf), Some(right_leaf));
            let (mut left_len, mut right_len) = (0, 0);
            while let (Some(l), Some(r)) = (left, right) {
                left_len += l.len();
                right_len += r.len();
                (left, right) = (l.previous(), r.next());
            }
            if left.is_none() {
                right_len = self.len - left_len;
            }
            other.len = right_len;
            self.len -= right_len;
            // This can panic, so do it after everything else.
            drop(separator);
            other
        }
    }

    /// Checks that everything is linked as it should be.
    #[cfg(test)]
    pub(crate) fn check(&self) {
        fn check<K, V>(node: Node<K, V>, leaves: &mut Vec<Node<K, V>>) {
            // SAFETY: the nodes are in the tree, or this test fails.
            unsafe {
                assert!(node.len() > 0 || node.is_leaf() && node.parent().is_none());
                if node.is_leaf() {
                    assert!(node.len() <= Node::<K, V>::LEAF_CAP);
                    leaves.push(node);
                    return;
                }
                assert!(node.len() <= Node::<K, V>::CAP);
                for i in 0..=node.len() {
                    let child = node.child(i);
                    assert_eq!(child.height() + 1, node.height());
                    assert!(child.parent().is_some_and(|parent| parent == (node, i)));
                    check(child, leaves);
                }
            }
        }

        let Some(root) = self.root else {
            assert!(self.len == 0 && self.ends.is_none());
            return;
        };
        // SAFETY: as above.
        unsafe {
            assert!(root.parent().is_none());
            let mut leaves = Vec::new();
            check(root, &mut leaves);
            assert_eq!(self.len, leaves.iter().map(|leaf| leaf.len()).sum::<usize>());
            assert!(self.ends == Some((leaves[0], leaves[leaves.len() - 1])));
            for i in 0..leaves.len() {
                assert!(leaves[i].next() == leaves.get(i + 1).copied());
                assert!(leaves[i].previous() == i.checked_sub(1).map(|i| leaves[i]));
            }
        }
    }
}

impl<K, V> Node<K, V> {
    /// Whether there is no node to the right of this one.
    unsafe fn is_last(mut self) -> bool {
        // SAFETY: guaranteed by the caller.
        unsafe {
            while let Some((parent, index)) = self.parent() {
                if index < parent.len() {
                    return false;
                }
                self = parent;
            }
        }
        true
    }
}

// ── `struct Builder<K, V>` ──────────────────────────────────────────────────
/// Makes a tree from pairs that are already in order.
pub(crate) struct Builder<K, V> {
    /// The last internal nodes may have no keys yet.
    tree: ManuallyDrop<Tree<K, V>>,
    /// The last leaf.
    leaf: Option<Node<K, V>>,
}

impl<K, V> Builder<K, V> {
    #[inline]
    pub(crate) fn with_capacity(_: usize) -> Self {
        Self { tree: ManuallyDrop::new(Tree::new()), leaf: None }
    }

    /// Adds a pair that comes after all others.
    #[inline]
    pub(crate) fn push(&mut self, key: K, value: V)
    where
        K: Clone,
    {
        // SAFETY: the leaf is part of the tree, and there is room for a pair.
        unsafe {
            match self.leaf {
                Some(leaf) if leaf.len() < Node::<K, V>::LEAF_CAP => {
                    let len = leaf.len();
                    leaf.write(len, (key, value));
                    leaf.set_len(len + 1);
                }
                _ => self.push_leaf(key, value),
            }
        }
        self.tree.len += 1;
    }

    /// Adds a new leaf with a pair.
    #[inline(never)]
    unsafe fn push_leaf(&mut self, key: K, value: V)
    where
        K: Clone,
    {
        // SAFETY: guaranteed by the caller.
        unsafe {
            // This can panic, so do it before anything changes.
            let separator = self.leaf.is_some().then(|| key.clone());
            let new = Node::new(0);
            new.write(0, (key, value));
            new.set_len(1);
            let Some((mut node, separator)) = self.leaf.replace(new).zip(separator) else {
                self.tree = ManuallyDrop::new(Tree::with_leaf(new, 0));
                return;
            };
            self.tree.link_after(node, new);

            // Find a node with room, or add a new root.
            let mut node = loop {
                match node.parent() {
                    Some((parent, _)) if parent.len() < Node::<K, V>::CAP => break parent,
                    Some((parent, _)) => node = parent,
                    None => {
                        let root = Node::new(node.height() + 1);
                        root.set_child(0, node);
                        self.tree.root = Some(root);
                        break root;
                    }
                }
            };
            // Then put internal nodes without keys below it.
            let len = node.len();
            node.key(len).write(separator);
            node.set_len(len + 1);
            let mut index = len + 1;
            while node.height() > 1 {
                let child = Node::new(node.height() - 1);
                node.set_child(index, child);
                node = child;
                index = 0;
            }
            node.set_child(index, new);
        }
    }

    pub(crate) fn finish(self) -> Tree<K, V> {
        let mut this = ManuallyDrop::new(self);
        // SAFETY: the builder isn't used or dropped afterwards.
        unsafe {
            let mut tree = ManuallyDrop::take(&mut this.tree);
            tree.fix_border(true);
            tree
        }
    }
}

impl<K, V> Drop for Builder<K, V> {
    fn drop(&mut self) {
        // Something panicked. The tree can only be dropped if it is complete.
        // SAFETY: the tree isn't used afterwards.
        let tree = unsafe { ptr::read(&self.tree) };
        drop(Self { tree, leaf: None }.finish());
    }
}
