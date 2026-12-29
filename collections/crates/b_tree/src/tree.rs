//! The tree itself.
//!
//! A node has up to [`CAP`](Node::CAP) pairs. An internal node also has one more
//! child than it has pairs, and the keys below a child are between those of the
//! pairs next to it. All leaves are at the same depth.
//!
//! The capacity depends on the type of the pairs, and there is no way yet to
//! use such a number as the length of an array. The nodes are therefore laid
//! out by hand:
//!
//! ```text
//! [Header][keys: CAP × K][values: CAP × V][children: (CAP + 1) × Node]
//! ```
//!
//! Leaves don't have the last part.
//!
//! Every node other than the root has at least one pair. If there are fewer
//! than [`MIN`](Node::MIN) after one was removed, the node gets some from a
//! sibling or is merged with it.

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
struct Header {
    /// The parent, or `None` for the root.
    parent: Option<NonNull<Header>>,
    /// Which child of its parent this is.
    index: u16,
    /// The number of pairs.
    len: u16,
    /// The number of levels below this one. It is zero for a leaf.
    height: u16,
}

/// A pointer to a node.
struct Node<K, V> {
    ptr: NonNull<Header>,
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

impl<K, V> Node<K, V> {
    // ── Layout ──────────────────────────────────────────────────────────────
    /// The most pairs in a node.
    const CAP: usize = {
        let size = size_of::<K>() + size_of::<V>();
        let fitting = if size == 0 { usize::MAX } else { 512 / size };
        if !Self::CHEAP {
            // Small nodes are best if they are searched linearly.
            16
        } else if fitting < 8 {
            8
        } else if fitting > 48 {
            48
        } else {
            fitting / 2 * 2
        }
    };

    /// The fewest pairs that a node can have left after one was removed.
    const MIN: usize = Self::CAP / 3;

    const KEYS: usize = align_for::<K>(size_of::<Header>());
    const VALUES: usize = align_for::<V>(Self::KEYS + size_of::<K>() * Self::CAP);
    const CHILDREN: usize = align_for::<Self>(Self::VALUES + size_of::<V>() * Self::CAP);

    #[inline]
    const fn layout(height: u16) -> Layout {
        let size = if height == 0 {
            Self::VALUES + size_of::<V>() * Self::CAP
        } else {
            Self::CHILDREN + size_of::<Self>() * (Self::CAP + 1)
        };
        let mut align = align_of::<Header>();
        if align < align_of::<K>() {
            align = align_of::<K>();
        }
        if align < align_of::<V>() {
            align = align_of::<V>();
        }
        match Layout::from_size_align(size, align) {
            Ok(layout) => layout,
            Err(_) => panic!("the keys and values are too large"),
        }
    }

    /// Allocates a node without pairs.
    #[inline]
    fn new(height: u16) -> Self {
        let layout = const { [Self::layout(0), Self::layout(1)] }[usize::from(height > 0)];
        // SAFETY: the layout includes the header, so it has a size.
        unsafe {
            let Some(ptr) = NonNull::new(alloc(layout).cast::<Header>()) else {
                handle_alloc_error(layout)
            };
            ptr.write(Header { parent: None, index: 0, len: 0, height });
            Self { ptr, marker: PhantomData }
        }
    }

    // ── Access ──────────────────────────────────────────────────────────────
    // The node must be allocated for all of these, and indices must be within
    // its capacity. Children only exist in internal nodes.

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
            let ptr = (*self.ptr.as_ptr()).parent?;
            let index = usize::from((*self.ptr.as_ptr()).index);
            Some((Self { ptr, marker: PhantomData }, index))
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
                (*child).parent = Some(self.ptr);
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

    /// Inserts a pair, and if this isn't a leaf the child after it. There must
    /// be room.
    #[inline]
    unsafe fn insert(self, index: usize, pair: (K, V), child: Option<Self>) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let len = self.len();
            self.move_pairs(index, self, index + 1, len - index);
            self.write(index, pair);
            if let Some(child) = child {
                self.move_children(index + 1, self, index + 2, len - index);
                self.set_child(index + 1, child);
            }
            self.set_len(len + 1);
        }
    }

    // ── Searching ───────────────────────────────────────────────────────────
    /// Whether comparing keys is likely so fast that an unpredictable branch
    /// would take longer.
    const CHEAP: bool = !mem::needs_drop::<K>() && size_of::<K>() <= 16;

    /// The index of the first key that isn't less than `key`, and whether it is
    /// equal.
    #[inline(always)]
    unsafe fn search<Q>(self, key: &Q) -> (usize, bool)
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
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
                    let less = keys.add(base + half).as_ref().borrow().cmp(key) == Ordering::Less;
                    base = select_unpredictable(less, base + half, base);
                    size -= half;
                }
                if len > 0 {
                    base +=
                        usize::from(keys.add(base).as_ref().borrow().cmp(key) == Ordering::Less);
                }
                (base, base < len && keys.add(base).as_ref().borrow().cmp(key) == Ordering::Equal)
            } else {
                // The comparisons of a linear search are easier to predict than
                // those of a binary search, which matters more than how many
                // there are.
                let mut low = 0;
                while low < len {
                    match key.cmp(keys.add(low).as_ref().borrow()) {
                        Ordering::Greater => low += 1,
                        Ordering::Equal => return (low, true),
                        Ordering::Less => break,
                    }
                }
                (low, false)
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
/// if there is no root yet.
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

// ── `struct Nodes<K, V>` ────────────────────────────────────────────────────
/// A pointer to the root of a tree, for walking through it.
pub(crate) struct Nodes<K, V> {
    root: Option<Node<K, V>>,
}

impl<K, V> Clone for Nodes<K, V> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, V> Copy for Nodes<K, V> {}

impl<K, V> Node<K, V> {
    /// The first leaf below a node.
    #[inline]
    unsafe fn first_leaf(mut self) -> Self {
        // SAFETY: guaranteed by the caller.
        unsafe {
            for _ in 0..self.height() {
                self = self.child(0);
            }
        }
        self
    }

    /// The last leaf below a node.
    #[inline]
    unsafe fn last_leaf(mut self) -> Self {
        // SAFETY: guaranteed by the caller.
        unsafe {
            for _ in 0..self.height() {
                self = self.child(self.len());
            }
        }
        self
    }

    /// The first pair at or after an index of a node, which may be the length.
    #[inline(always)]
    unsafe fn pos_from(self, index: usize) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller.
        unsafe { if index < self.len() { Pos::new(self, index) } else { self.pos_after() } }
    }

    /// The first pair after all of those in and below a node.
    #[inline]
    unsafe fn pos_after(mut self) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            while let Some((parent, index)) = self.parent() {
                if index < parent.len() {
                    return Pos::new(parent, index);
                }
                self = parent;
            }
        }
        Pos::END
    }

    /// The last pair before all of those in and below a node.
    #[inline]
    unsafe fn pos_before(mut self) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            while let Some((parent, index)) = self.parent() {
                if index > 0 {
                    return Pos::new(parent, index - 1);
                }
                self = parent;
            }
        }
        Pos::END
    }
}

impl<K, V> Nodes<K, V> {
    /// The first position, or the end if there are no pairs.
    #[inline]
    pub(crate) fn first(self) -> Pos<K, V> {
        // SAFETY: the root is part of the tree. Only the root can be empty.
        self.root.map_or(Pos::END, |root| unsafe { root.first_leaf().pos_from(0) })
    }

    /// The last position, or the end if there are no pairs.
    #[inline]
    pub(crate) fn last(self) -> Pos<K, V> {
        // SAFETY: as in `first`.
        self.root.map_or(Pos::END, |root| unsafe {
            let leaf = root.last_leaf();
            let len = leaf.len();
            if len > 0 { Pos::new(leaf, len - 1) } else { Pos::END }
        })
    }

    /// The position after `pos`.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree, and not be the end.
    #[inline(always)]
    pub(crate) unsafe fn next(self, pos: Pos<K, V>) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller. An internal node has a child after
        // each pair.
        unsafe {
            let node = pos.node.unwrap_unchecked();
            if node.is_leaf() {
                node.pos_from(pos.index + 1)
            } else {
                Pos::new(node.child(pos.index + 1).first_leaf(), 0)
            }
        }
    }

    /// The position before `pos`.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree.
    #[inline(always)]
    pub(crate) unsafe fn prev(self, pos: Pos<K, V>) -> Pos<K, V> {
        let Some(node) = pos.node else { return self.last() };
        // SAFETY: guaranteed by the caller. An internal node has a child before
        // each pair, and the leaves below it aren't empty.
        unsafe {
            if !node.is_leaf() {
                let leaf = node.child(pos.index).last_leaf();
                Pos::new(leaf, leaf.len() - 1)
            } else if pos.index > 0 {
                Pos::new(node, pos.index - 1)
            } else {
                node.pos_before()
            }
        }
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
                let node = pos.node.unwrap_unchecked();
                if node.is_leaf() {
                    // Do the rest of the leaf at once.
                    let end = node.len().min(pos.index + len);
                    for index in pos.index..end {
                        acc = f(acc, (node.key(index), node.value(index)));
                    }
                    len -= end - pos.index;
                    if len > 0 {
                        pos = node.pos_after();
                    }
                } else {
                    acc = f(acc, self.pair(pos));
                    len -= 1;
                    pos = self.next(pos);
                }
            }
        }
        acc
    }
}

// ── `struct Tree<K, V>` ─────────────────────────────────────────────────────
pub(crate) struct Tree<K, V> {
    root: Option<Node<K, V>>,
    len: usize,
}

// SAFETY: the tree owns its pairs.
unsafe impl<K: Send, V: Send> Send for Tree<K, V> {}
// SAFETY: a `&Tree` only gives access to `&K` and `&V`.
unsafe impl<K: Sync, V: Sync> Sync for Tree<K, V> {}

impl<K, V> Tree<K, V> {
    #[inline]
    pub(crate) const fn new() -> Self {
        Self { root: None, len: 0 }
    }

    #[inline]
    pub(crate) const fn len(&self) -> usize {
        self.len
    }

    #[inline(always)]
    pub(crate) fn nodes(&self) -> Nodes<K, V> {
        Nodes { root: self.root }
    }

    /// Frees the memory, but doesn't drop the pairs.
    ///
    /// # Safety
    ///
    /// The tree must not be used again.
    #[inline]
    pub(crate) unsafe fn free(&mut self) {
        unsafe fn free<K, V>(node: Node<K, V>, height: u16) {
            // SAFETY: guaranteed by the caller.
            unsafe {
                if height > 0 {
                    for index in 0..=node.len() {
                        free(node.child(index), height - 1);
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
            let mut height = node.height();
            loop {
                let (index, found) = node.search(key);
                if found {
                    return Ok(Pos::new(node, index));
                }
                if height == 0 {
                    return Err(Pos::new(node, index));
                }
                height -= 1;
                node = node.child(index);
            }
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
    pub(crate) unsafe fn insert(&mut self, slot: Slot<K, V>, key: K, value: V) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let leaf = match slot.node {
                Some(leaf) => leaf,
                None => *self.root.insert(Node::new(0)),
            };
            self.len += 1;
            if leaf.len() < Node::<K, V>::CAP {
                leaf.insert(slot.index, (key, value), None);
                Pos::new(leaf, slot.index)
            } else {
                self.insert_split(leaf, slot.index, key, value)
            }
        }
    }

    /// Inserts a pair into a full leaf.
    #[inline(never)]
    unsafe fn insert_split(
        &mut self,
        leaf: Node<K, V>,
        index: usize,
        key: K,
        value: V,
    ) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let (pos, mut pair, mut right) = Self::split(leaf, index, (key, value), None);
            let mut left = leaf;
            // Now the middle pair and the right half belong into the parent.
            while let Some((parent, index)) = left.parent() {
                if parent.len() < Node::<K, V>::CAP {
                    parent.insert(index, pair, Some(right));
                    return pos;
                }
                (_, pair, right) = Self::split(parent, index, pair, Some(right));
                left = parent;
            }
            let root = Node::new(left.height() + 1);
            root.write(0, pair);
            root.set_child(0, left);
            root.set_child(1, right);
            root.set_len(1);
            self.root = Some(root);
            pos
        }
    }

    /// Splits a full node to insert a pair, and if it isn't a leaf the child
    /// after it. Returns where that is now, and the pair and the node that now
    /// come after the node.
    #[inline]
    unsafe fn split(
        node: Node<K, V>,
        index: usize,
        pair: (K, V),
        child: Option<Node<K, V>>,
    ) -> (Pos<K, V>, (K, V), Node<K, V>) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let cap = Node::<K, V>::CAP;
            // Usually split in the middle. But if this is an end of the tree,
            // the next pairs will likely be inserted there as well, so leave
            // the other node as full as it can be.
            let middle = if index == cap && node.pos_after().is_end() {
                cap - 1
            } else if index == 0 && node.pos_before().is_end() {
                0
            } else if index < cap / 2 {
                cap / 2 - 1
            } else {
                cap / 2
            };
            let right = Node::new(node.height());
            let moved = cap - middle - 1;
            node.move_pairs(middle + 1, right, 0, moved);
            if child.is_some() {
                node.move_children(middle + 1, right, 0, moved + 1);
            }
            let up = node.read(middle);
            node.set_len(middle);
            right.set_len(moved);
            let pos = if index <= middle {
                Pos::new(node, index)
            } else {
                Pos::new(right, index - middle - 1)
            };
            pos.node.unwrap_unchecked().insert(pos.index, pair, child);
            (pos, up, right)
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
            let node = pos.node.unwrap_unchecked();
            if !node.is_leaf() {
                return self.remove_internal(node, pos.index);
            }
            let pair = node.read(pos.index);
            let len = node.len() - 1;
            node.move_pairs(pos.index + 1, node, pos.index, len - pos.index);
            node.set_len(len);
            let next = if len < Node::<K, V>::MIN { self.rebalance(node, pos.index) } else { pos };
            (pair, next.node.unwrap_unchecked().pos_from(next.index))
        }
    }

    /// Removes a pair from an internal node.
    #[inline(never)]
    unsafe fn remove_internal(&mut self, node: Node<K, V>, index: usize) -> ((K, V), Pos<K, V>) {
        // SAFETY: guaranteed by the caller. The previous pair is in a leaf.
        unsafe {
            let pair = node.read(index);
            let leaf = node.child(index).last_leaf();
            let len = leaf.len() - 1;
            leaf.move_pairs(len, node, index, 1);
            leaf.set_len(len);
            let end = if len < Node::<K, V>::MIN {
                self.rebalance(leaf, len)
            } else {
                Pos::new(leaf, len)
            };
            // The next pair is the one that was moved, wherever it is now.
            let moved = end.node.unwrap_unchecked().pos_from(end.index);
            (pair, self.nodes().next(moved))
        }
    }

    /// Gives a leaf more pairs, or merges it with a sibling. If that leaves too
    /// few pairs in the parent, this goes on there. Returns where the position
    /// at `index` in the leaf is now.
    unsafe fn rebalance(&mut self, leaf: Node<K, V>, index: usize) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let mut pos = Pos::new(leaf, index);
            let mut node = leaf;
            while node.len() < Node::<K, V>::MIN {
                let Some((parent, place)) = node.parent() else {
                    self.shrink_root();
                    break;
                };
                if parent.len() == 0 {
                    // This only happens below a root that is about to go.
                    break;
                }
                let left_len = if place > 0 { parent.child(place - 1).len() } else { 0 };
                let merged = Self::balance(parent, place.saturating_sub(1));
                if node == leaf {
                    if place > 0 {
                        if merged {
                            pos = Pos::new(parent.child(place - 1), left_len + 1 + index);
                        } else {
                            pos.index += left_len - parent.child(place - 1).len();
                        }
                    }
                }
                if !merged {
                    break;
                }
                node = parent;
            }
            pos
        }
    }

    /// Merges the children at `index` and after it if they fit into one, and
    /// otherwise moves pairs so that both have about the same number. Returns
    /// whether they were merged.
    unsafe fn balance(parent: Node<K, V>, index: usize) -> bool {
        // SAFETY: guaranteed by the caller. The pair between the two nodes is
        // moved through as well.
        unsafe {
            let (left, right) = (parent.child(index), parent.child(index + 1));
            let (left_len, right_len) = (left.len(), right.len());
            let is_leaf = left.is_leaf();
            let total = left_len + right_len;
            if total < Node::<K, V>::CAP {
                parent.move_pairs(index, left, left_len, 1);
                right.move_pairs(0, left, left_len + 1, right_len);
                if !is_leaf {
                    right.move_children(0, left, left_len + 1, right_len + 1);
                }
                left.set_len(total + 1);
                right.free();
                let len = parent.len() - 1;
                parent.move_pairs(index + 1, parent, index, len - index);
                parent.move_children(index + 2, parent, index + 1, len - index);
                parent.set_len(len);
                return true;
            }

            let new_left = total / 2;
            if new_left < left_len {
                let moved = left_len - new_left;
                right.move_pairs(0, right, moved, right_len);
                parent.move_pairs(index, right, moved - 1, 1);
                left.move_pairs(new_left + 1, right, 0, moved - 1);
                left.move_pairs(new_left, parent, index, 1);
                if !is_leaf {
                    right.move_children(0, right, moved, right_len + 1);
                    left.move_children(new_left + 1, right, 0, moved);
                }
            } else if new_left > left_len {
                let moved = new_left - left_len;
                parent.move_pairs(index, left, left_len, 1);
                right.move_pairs(0, left, left_len + 1, moved - 1);
                right.move_pairs(moved - 1, parent, index, 1);
                right.move_pairs(moved, right, 0, right_len - moved);
                if !is_leaf {
                    right.move_children(0, left, left_len + 1, moved);
                    right.move_children(moved, right, 0, right_len + 1 - moved);
                }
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

    /// Makes sure that the first or last node on each level isn't empty.
    unsafe fn fix_border(&mut self, last: bool) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.shrink_root();
            let Some(mut node) = self.root else { return };
            while !node.is_leaf() {
                let index = if last { node.len() } else { 0 };
                let child = node.child(index);
                if node.len() == 0 {
                    // Only the root can run out of pairs here. Other nodes had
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
        let Some(node) = pos.node else { return Self::new() };
        // SAFETY: guaranteed by the caller.
        unsafe {
            // Cut each node on the way from the leaf to the root in two. Some
            // of them may have no pairs then.
            let (mut left, mut index) = if node.is_leaf() {
                (node, pos.index)
            } else {
                let leaf = node.child(pos.index).last_leaf();
                (leaf, leaf.len())
            };
            let mut below = None;
            let root = loop {
                let right = Node::new(left.height());
                let moved = left.len() - index;
                left.move_pairs(index, right, 0, moved);
                if let Some(child) = below {
                    left.move_children(index + 1, right, 1, moved);
                    right.set_child(0, child);
                }
                left.set_len(index);
                right.set_len(moved);
                let Some((parent, place)) = left.parent() else { break right };
                below = Some(right);
                (left, index) = (parent, place);
            };
            let mut other = Self { root: Some(root), len: 0 };
            self.fix_border(true);
            other.fix_border(false);

            // Count the pairs of the tree that is likely smaller.
            let height = |tree: &Self| tree.root.map_or(0, |root| root.height());
            if height(self) < height(&other) {
                let len = self.count();
                other.len = self.len - len;
                self.len = len;
            } else {
                other.len = other.count();
                self.len -= other.len;
            }
            other
        }
    }

    /// Counts the pairs.
    unsafe fn count(&self) -> usize {
        unsafe fn count<K, V>(node: Node<K, V>, height: u16) -> usize {
            // SAFETY: guaranteed by the caller.
            unsafe {
                let children = if height == 0 { 0 } else { node.len() + 1 };
                node.len() + (0..children).map(|i| count(node.child(i), height - 1)).sum::<usize>()
            }
        }

        // SAFETY: guaranteed by the caller.
        self.root.map_or(0, |root| unsafe { count(root, root.height()) })
    }

    /// Checks that everything is linked as it should be.
    #[cfg(test)]
    pub(crate) fn check(&self) {
        fn check<K, V>(node: Node<K, V>) -> usize {
            // SAFETY: the nodes are in the tree, or this test fails.
            unsafe {
                let mut len = node.len();
                assert!(len <= Node::<K, V>::CAP);
                assert!(len > 0 || node.parent().is_none());
                if !node.is_leaf() {
                    assert!(len > 0);
                    for i in 0..=node.len() {
                        let child = node.child(i);
                        assert_eq!(child.height() + 1, node.height());
                        assert!(child.parent().is_some_and(|parent| parent == (node, i)));
                        len += check(child);
                    }
                }
                len
            }
        }

        assert!(self.len == 0 || self.root.is_some());
        if let Some(root) = self.root {
            // SAFETY: as above.
            assert!(unsafe { root.parent() }.is_none());
            assert_eq!(check(root), self.len);
        }
    }
}

// ── `struct Builder<K, V>` ──────────────────────────────────────────────────
/// Makes a tree from pairs that are already in order.
pub(crate) struct Builder<K, V> {
    /// The last nodes may have no pairs yet.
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
    pub(crate) fn push(&mut self, key: K, value: V) {
        // SAFETY: the leaf is part of the tree, and there is room for a pair.
        unsafe {
            if let Some(leaf) = self.leaf {
                let len = leaf.len();
                if len < Node::<K, V>::CAP {
                    leaf.write(len, (key, value));
                    leaf.set_len(len + 1);
                } else {
                    self.leaf = Some(self.push_full(leaf, key, value));
                }
            } else {
                let leaf = Node::new(0);
                leaf.write(0, (key, value));
                leaf.set_len(1);
                self.leaf = Some(leaf);
                self.tree.root = Some(leaf);
            }
        }
        self.tree.len += 1;
    }

    /// Adds a pair above a full leaf, and returns the new leaf after it.
    #[inline(never)]
    unsafe fn push_full(&mut self, mut node: Node<K, V>, key: K, value: V) -> Node<K, V> {
        // SAFETY: guaranteed by the caller.
        unsafe {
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
            // Then put empty nodes below it.
            let len = node.len();
            node.write(len, (key, value));
            node.set_len(len + 1);
            let mut index = len + 1;
            while !node.is_leaf() {
                let child = Node::new(node.height() - 1);
                node.set_child(index, child);
                node = child;
                index = 0;
            }
            node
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
