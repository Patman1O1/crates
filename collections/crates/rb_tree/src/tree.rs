//! The tree itself.
//!
//! All nodes are in one allocation and refer to each other by index, which
//! takes half as much space as pointers do. Besides its children and its
//! parent, each node knows its neighbours in the order of the keys. This makes
//! iterating as simple as in a linked list, and also gives the place of a new
//! node: next to its neighbours.
//!
//! What a search needs of a node is stored apart from the rest, so that it has
//! to load as little memory as possible.
//!
//! The first node is a sentinel without a key and value. It stands for "no
//! node" wherever there is an index, and it is the neighbour of both the first
//! and the last node. It is its own child, so walking down from it is harmless.
//!
//! When the allocation is full, the nodes are moved to a larger one in the
//! order of their keys, and are linked to a tree of the least possible height.

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    alloc::Layout,
    borrow::Borrow,
    cmp::Ordering,
    hint::select_unpredictable,
    marker::PhantomData,
    mem::{self, ManuallyDrop, MaybeUninit},
    ptr::NonNull,
};
use std::alloc::{alloc, dealloc, handle_alloc_error};

// ── `struct Node<K, V>` ─────────────────────────────────────────────────────
/// The index of a node.
type Index = u32;

/// The index that stands for "no node".
const NIL: Index = 0;

/// One of the two children, or one of the two neighbours.
type Side = usize;

const LEFT: Side = 0;
const RIGHT: Side = 1;

/// What is needed to search for a key.
#[repr(C)]
struct Branch<K> {
    children: [Index; 2],
    key: MaybeUninit<K>,
}

/// How a node is linked to those that aren't its children.
struct Links {
    /// The previous and the next node.
    neighbours: [Index; 2],
    parent: Index,
    red: bool,
}

impl Links {
    const NEW: Self = Self { neighbours: [NIL; 2], parent: NIL, red: false };
}

/// The sentinel of every tree that has no allocation. It is never written to.
static NO_BRANCH: [Index; 2] = [NIL; 2];
static NO_LINKS: Links = Links::NEW;

// ── `struct Pos<K, V>` ──────────────────────────────────────────────────────
/// The position of a pair, or the end.
pub(crate) struct Pos<K, V> {
    index: Index,
    marker: PhantomData<(K, V)>,
}

impl<K, V> Pos<K, V> {
    /// The position after the last pair, which is also the one before the first.
    pub(crate) const END: Self = Self::new(NIL);

    #[inline(always)]
    const fn new(index: Index) -> Self {
        Self { index, marker: PhantomData }
    }

    #[inline(always)]
    pub(crate) fn is_end(self) -> bool {
        self.index == NIL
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
        self.index == other.index
    }
}

/// Where a key that isn't in the tree belongs: before the node at `next`.
pub(crate) struct Slot<K, V> {
    next: Index,
    marker: PhantomData<(K, V)>,
}

// ── `struct Nodes<K, V>` ────────────────────────────────────────────────────
/// Pointers to the nodes of a tree, for walking through it.
pub(crate) struct Nodes<K, V> {
    branches: NonNull<Branch<K>>,
    links: NonNull<Links>,
    values: NonNull<V>,
}

impl<K, V> Clone for Nodes<K, V> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, V> Copy for Nodes<K, V> {}

impl<K, V> Nodes<K, V> {
    // All indices must be those of nodes in the allocation, or `NIL`. No
    // reference to a whole branch is ever made, because the keys can be borrowed
    // while the children are changed.

    #[inline(always)]
    unsafe fn links(self, index: Index) -> *mut Links {
        // SAFETY: guaranteed by the caller.
        unsafe { self.links.add(index as usize).as_ptr() }
    }

    #[inline(always)]
    unsafe fn children(self, index: Index) -> *mut [Index; 2] {
        // SAFETY: guaranteed by the caller. The children come first in a branch.
        unsafe { self.branches.add(index as usize).cast().as_ptr() }
    }

    #[inline(always)]
    unsafe fn child(self, index: Index, side: Side) -> Index {
        // SAFETY: guaranteed by the caller.
        unsafe { (*self.children(index))[side] }
    }

    #[inline(always)]
    unsafe fn neighbour(self, index: Index, side: Side) -> Index {
        // SAFETY: guaranteed by the caller.
        unsafe { (*self.links(index)).neighbours[side] }
    }

    #[inline(always)]
    unsafe fn parent(self, index: Index) -> Index {
        // SAFETY: guaranteed by the caller.
        unsafe { (*self.links(index)).parent }
    }

    /// # Safety
    ///
    /// The result must not be used after the key was moved away.
    #[inline(always)]
    unsafe fn key<'a>(self, index: Index) -> &'a K {
        // SAFETY: guaranteed by the caller.
        unsafe { (*self.branches.add(index as usize).as_ptr()).key.assume_init_ref() }
    }

    /// Writes a new node, without children. The links must also be written.
    #[inline(always)]
    unsafe fn write(self, index: Index, key: K, value: V) {
        let branch = Branch { children: [NIL; 2], key: MaybeUninit::new(key) };
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.branches.add(index as usize).write(branch);
            self.values.add(index as usize).write(value);
        }
    }

    /// The first position, or the end if there are no pairs.
    #[inline(always)]
    pub(crate) fn first(self) -> Pos<K, V> {
        // SAFETY: there always is a sentinel.
        Pos::new(unsafe { self.neighbour(NIL, RIGHT) })
    }

    /// The last position, or the end if there are no pairs.
    #[inline(always)]
    pub(crate) fn last(self) -> Pos<K, V> {
        // SAFETY: there always is a sentinel.
        Pos::new(unsafe { self.neighbour(NIL, LEFT) })
    }

    /// The position after `pos`.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree.
    #[inline(always)]
    pub(crate) unsafe fn next(self, pos: Pos<K, V>) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller.
        Pos::new(unsafe { self.neighbour(pos.index, RIGHT) })
    }

    /// The position before `pos`.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree.
    #[inline(always)]
    pub(crate) unsafe fn prev(self, pos: Pos<K, V>) -> Pos<K, V> {
        // SAFETY: guaranteed by the caller.
        Pos::new(unsafe { self.neighbour(pos.index, LEFT) })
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
            let key = &raw mut (*self.branches.add(pos.index as usize).as_ptr()).key;
            (NonNull::new_unchecked(key.cast()), self.values.add(pos.index as usize))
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
        len: usize,
        init: B,
        mut f: impl FnMut(B, (NonNull<K>, NonNull<V>)) -> B,
    ) -> B {
        let mut acc = init;
        for _ in 0..len {
            // SAFETY: guaranteed by the caller.
            unsafe {
                let next = self.next(pos);
                acc = f(acc, self.pair(pos));
                pos = next;
            }
        }
        acc
    }
}

// ── `struct Tree<K, V>` ─────────────────────────────────────────────────────
pub(crate) struct Tree<K, V> {
    nodes: Nodes<K, V>,
    root: Index,
    /// The number of pairs.
    len: Index,
    /// The number of nodes that were ever used, with the sentinel.
    used: Index,
    /// The number of nodes in the allocation, with the sentinel. It is zero if
    /// there is no allocation.
    cap: Index,
    /// The first removed node. The others follow as left children.
    free: Index,
    marker: PhantomData<(K, V)>,
}

// SAFETY: the tree owns its pairs.
unsafe impl<K: Send, V: Send> Send for Tree<K, V> {}
// SAFETY: a `&Tree` only gives access to `&K` and `&V`.
unsafe impl<K: Sync, V: Sync> Sync for Tree<K, V> {}

impl<K, V> Tree<K, V> {
    /// Whether comparing keys is likely so fast that an unpredictable branch
    /// would take longer.
    const CHEAP: bool = !mem::needs_drop::<K>() && size_of::<K>() <= 8;

    #[inline]
    pub(crate) const fn new() -> Self {
        let nodes = Nodes {
            branches: NonNull::from_ref(&NO_BRANCH).cast(),
            links: NonNull::from_ref(&NO_LINKS),
            values: NonNull::dangling(),
        };
        Self { nodes, root: NIL, len: 0, used: 0, cap: 0, free: NIL, marker: PhantomData }
    }

    #[inline]
    pub(crate) const fn len(&self) -> usize {
        self.len as usize
    }

    #[inline(always)]
    pub(crate) fn nodes(&self) -> Nodes<K, V> {
        self.nodes
    }

    // ── Memory ──────────────────────────────────────────────────────────────
    /// The layout of the allocation for `cap` nodes, and the offsets of the
    /// links and the values in it.
    #[inline]
    fn layout(cap: usize) -> Option<(Layout, usize, usize)> {
        let layout = Layout::array::<Branch<K>>(cap).ok()?;
        let (layout, links) = layout.extend(Layout::array::<Links>(cap).ok()?).ok()?;
        let (layout, values) = layout.extend(Layout::array::<V>(cap).ok()?).ok()?;
        Some((layout, links, values))
    }

    /// Allocates an empty tree for `cap` nodes, with the sentinel.
    fn with_nodes(cap: usize) -> Self {
        let layout = Self::layout(cap).zip(Index::try_from(cap).ok());
        let ((layout, links, values), cap) = layout.expect("capacity overflow");
        // SAFETY: nodes always have a size, and there is room for the sentinel.
        unsafe {
            let Some(base) = NonNull::new(alloc(layout)) else { handle_alloc_error(layout) };
            let nodes = Nodes {
                branches: base.cast(),
                links: base.add(links).cast(),
                values: base.add(values).cast(),
            };
            nodes.children(NIL).write([NIL; 2]);
            nodes.links(NIL).write(Links::NEW);
            Self { nodes, root: NIL, len: 0, used: 1, cap, free: NIL, marker: PhantomData }
        }
    }

    /// Frees the memory, but doesn't drop the pairs.
    ///
    /// # Safety
    ///
    /// The tree must not be used again.
    #[inline]
    pub(crate) unsafe fn free(&mut self) {
        if self.cap > 0 {
            // SAFETY: the memory was allocated with this layout.
            unsafe {
                let (layout, ..) = Self::layout(self.cap as usize).unwrap_unchecked();
                dealloc(self.nodes.branches.as_ptr().cast(), layout);
            }
        }
    }

    /// Moves the nodes to a larger allocation, in the order of their keys.
    /// Returns where the node at `index` is now. All nodes must be in use.
    #[cold]
    #[inline(never)]
    fn grow(&mut self, index: Index) -> Index {
        let cap = (self.cap as usize * 2).max(if size_of::<(K, V)>() <= 1024 { 8 } else { 4 });
        // Use all indices that there are before giving up.
        let cap = if self.cap < Index::MAX { cap.min(Index::MAX as usize) } else { cap };
        let mut new = ManuallyDrop::new(Self::with_nodes(cap));
        let (from, to) = (self.nodes, new.nodes);
        let mut moved = NIL;
        // SAFETY: the new allocation has room for all nodes. The pairs are
        // moved, and the old memory is freed without dropping them.
        unsafe {
            let mut old = from.neighbour(NIL, RIGHT);
            for i in 1..=self.len {
                let (i_at, old_at) = (i as usize, old as usize);
                to.branches.add(i_at).copy_from_nonoverlapping(from.branches.add(old_at), 1);
                to.values.add(i_at).copy_from_nonoverlapping(from.values.add(old_at), 1);
                if old == index {
                    moved = i;
                }
                old = from.neighbour(old, RIGHT);
            }
            self.free();
            new.len = self.len;
            new.used = self.len + 1;
            new.link_sorted();
        }
        // The old tree has no allocation any more, so it isn't dropped.
        mem::forget(mem::replace(self, ManuallyDrop::into_inner(new)));
        moved
    }

    // ── Searching ───────────────────────────────────────────────────────────
    /// The node with a key, or if there is none, the one that comes after it
    /// and how many nodes were visited.
    #[inline(always)]
    fn search<Q>(&self, key: &Q) -> Result<Index, (Index, usize)>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let nodes = self.nodes;
        let mut at = self.root;
        let mut next = NIL;
        let mut depth = 0;
        if Self::CHEAP {
            // Take a few steps at a time before checking whether to stop, and
            // otherwise only use conditional moves. If this goes past the end
            // of the tree, it stays at the sentinel. That has no key, so the
            // comparison is then with the root's, and its result isn't used.
            const STEPS: usize = 4;
            // SAFETY: the indices are in the tree, and only nodes other than
            // the sentinel are asked for their key.
            unsafe {
                while at != NIL {
                    for _ in 0..STEPS {
                        let real = at != NIL;
                        let node = select_unpredictable(real, at, self.root);
                        // Load both children at once, so that this doesn't have
                        // to wait for the comparison.
                        let children = nodes.children(at).cast::<u64>();
                        let children = children.read_unaligned();
                        let less = nodes.key(node).borrow().cmp(key) == Ordering::Less;
                        next = select_unpredictable(real & !less, at, next);
                        let right = if cfg!(target_endian = "little") { less } else { !less };
                        at = (children >> (u32::from(right) * Index::BITS)) as Index;
                    }
                    depth += STEPS;
                }
                if next != NIL && nodes.key(next).borrow().cmp(key) == Ordering::Equal {
                    return Ok(next);
                }
            }
        } else {
            while at != NIL {
                // SAFETY: the index is that of a node.
                unsafe {
                    match key.cmp(nodes.key(at).borrow()) {
                        Ordering::Less => {
                            next = at;
                            at = nodes.child(at, LEFT);
                        }
                        Ordering::Equal => return Ok(at),
                        Ordering::Greater => at = nodes.child(at, RIGHT),
                    }
                }
                depth += 1;
            }
        }
        Err((next, depth))
    }

    /// The position of a key.
    #[inline]
    pub(crate) fn get<Q>(&self, key: &Q) -> Option<Pos<K, V>>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.search(key).ok().map(Pos::new)
    }

    /// The position of a key, or where to insert it.
    #[inline]
    pub(crate) fn find(&self, key: &K) -> Result<Pos<K, V>, Slot<K, V>>
    where
        K: Ord,
    {
        match self.search(key) {
            Ok(index) => Ok(Pos::new(index)),
            Err((next, _)) => Err(Slot { next, marker: PhantomData }),
        }
    }

    /// The first position whose key isn't less than `key`. With `after`, it
    /// isn't equal to it either.
    #[inline]
    pub(crate) fn bound<Q>(&self, key: &Q, after: bool) -> Pos<K, V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        Pos::new(match self.search(key) {
            // SAFETY: the node is in the tree.
            Ok(index) if after => unsafe { self.nodes.neighbour(index, RIGHT) },
            Ok(index) | Err((index, _)) => index,
        })
    }

    // ── Linking ─────────────────────────────────────────────────────────────
    /// Which child of its parent a node is.
    #[inline(always)]
    unsafe fn side(&self, index: Index, parent: Index) -> Side {
        // SAFETY: guaranteed by the caller.
        usize::from(unsafe { self.nodes.child(parent, RIGHT) } == index)
    }

    /// Makes `child` take the place of `old` below `parent`. If that is `NIL`,
    /// it becomes the root.
    #[inline(always)]
    unsafe fn replace_child(&mut self, parent: Index, old: Index, child: Index) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            if parent == NIL {
                self.root = child;
            } else {
                let side = self.side(old, parent);
                (*self.nodes.children(parent))[side] = child;
            }
        }
    }

    /// Makes `child`, which may be `NIL`, a child of `parent`.
    #[inline(always)]
    unsafe fn set_child(&mut self, parent: Index, side: Side, child: Index) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            (*self.nodes.children(parent))[side] = child;
            if child != NIL {
                (*self.nodes.links(child)).parent = parent;
            }
        }
    }

    /// Links all nodes of a tree whose nodes are in the order of their keys,
    /// without gaps. The previous links don't matter. The tree is as high as
    /// it needs to be, and all levels are full except for maybe the last.
    ///
    /// # Safety
    ///
    /// There must be an allocation, and the first `len` nodes after the sentinel
    /// must be in use.
    unsafe fn link_sorted(&mut self) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            // If the last level isn't full, its nodes are red.
            self.root = self.link_range(1, self.len, NIL, (self.len + 1).ilog2());
            (*self.nodes.links(NIL)).neighbours = [self.len, Index::from(self.len > 0)];
            (*self.nodes.links(self.len)).neighbours[RIGHT] = NIL;
        }
    }

    /// Links `size` nodes from `first` on to a subtree below `parent`, and
    /// returns its root.
    /// The nodes that are `black` levels below the root are red.
    unsafe fn link_range(&mut self, first: Index, size: Index, parent: Index, black: u32) -> Index {
        // SAFETY: guaranteed by the caller.
        unsafe {
            if (size + 1).is_power_of_two() {
                self.link_full(first, size, black);
                if size == 0 {
                    return NIL;
                }
                let root = first + size / 2;
                (*self.nodes.links(root)).parent = parent;
                return root;
            }
            // Without the last level, both sides have this many nodes. The last
            // level is filled from the left, and has room for one more than
            // that on each side.
            let inner = (1 << size.ilog2()) / 2 - 1;
            let last = size - 1 - 2 * inner;
            let left = inner + last.min(inner + 1);
            let right = size - 1 - left;
            let root = first + left;
            let left_child = self.link_range(first, left, root, black - 1);
            let right_child = self.link_range(root + 1, right, root, black - 1);
            *self.nodes.children(root) = [left_child, right_child];
            *self.nodes.links(root) =
                Links { neighbours: [root - 1, root + 1], parent, red: black == 0 };
            root
        }
    }

    /// Links `size` nodes from `first` on to a subtree of which all levels are
    /// full. The parent of the root is not set correctly.
    #[inline]
    unsafe fn link_full(&mut self, first: Index, size: Index, black: u32) {
        let red_leaves = size > 0 && size.ilog2() == black;
        // If the nodes are numbered from one, then those with an odd number are
        // leaves. In general, the number of zeros at the end of the number is
        // the height, and children are half as far away as the parent.
        let offset = first - 1;
        for i in 1..=size {
            let distance = i.isolate_lowest_one();
            let child = distance / 2;
            let is_leaf = distance == 1;
            let index = offset + i;
            let parent = (i ^ distance) | distance << 1;
            // SAFETY: guaranteed by the caller.
            unsafe {
                *self.nodes.children(index) =
                    if is_leaf { [NIL; 2] } else { [index - child, index + child] };
                *self.nodes.links(index) = Links {
                    neighbours: [index - 1, index + 1],
                    parent: offset.wrapping_add(parent),
                    red: is_leaf && red_leaves,
                };
            }
        }
    }

    /// Links all nodes to a tree of the least possible height, only by looking
    /// at which are neighbours.
    fn relink(&mut self) {
        // SAFETY: there are `len` nodes.
        unsafe {
            let mut next = self.nodes.neighbour(NIL, RIGHT);
            // All levels are full except for maybe the last, which is red.
            self.root = self.build(&mut next, self.len, (self.len + 1).ilog2());
            (*self.nodes.links(self.root)).parent = NIL;
        }
    }

    /// Links `size` nodes to a tree, starting with `next`, and returns its
    /// root. Its parent isn't set.
    /// The nodes that are `black` levels below the root are red.
    unsafe fn build(&mut self, next: &mut Index, size: Index, black: u32) -> Index {
        if size == 0 {
            return NIL;
        }
        let (left, right) = (size / 2, size - 1 - size / 2);
        // SAFETY: guaranteed by the caller.
        unsafe {
            if size == 1 {
                let root = *next;
                *next = self.nodes.neighbour(root, RIGHT);
                *self.nodes.children(root) = [NIL; 2];
                (*self.nodes.links(root)).red = black == 0;
                return root;
            }
            let left_child = self.build(next, left, black.wrapping_sub(1));
            let root = *next;
            *next = self.nodes.neighbour(root, RIGHT);
            let right_child = self.build(next, right, black.wrapping_sub(1));
            self.set_child(root, LEFT, left_child);
            self.set_child(root, RIGHT, right_child);
            (*self.nodes.links(root)).red = black == 0;
            root
        }
    }

    /// Moves a node down to `side`, below its other child.
    ///
    /// # Safety
    ///
    /// The node must have a child on the other side.
    #[inline]
    unsafe fn rotate(&mut self, index: Index, side: Side) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let child = self.nodes.child(index, 1 - side);
            let parent = self.nodes.parent(index);
            self.set_child(index, 1 - side, self.nodes.child(child, side));
            self.set_child(child, side, index);
            self.replace_child(parent, index, child);
            (*self.nodes.links(child)).parent = parent;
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
        let mut next = slot.next;
        // SAFETY: the indices are those of nodes in the tree. Neighbours of a
        // new node have no child in between.
        unsafe {
            let index = if self.free != NIL {
                let index = self.free;
                self.free = self.nodes.child(index, LEFT);
                index
            } else {
                if self.used == self.cap || self.cap == 0 {
                    next = self.grow(next);
                }
                self.used += 1;
                self.used - 1
            };
            self.len += 1;

            let nodes = self.nodes;
            let previous = nodes.neighbour(next, LEFT);
            let (parent, side) = if next != NIL && nodes.child(next, LEFT) == NIL {
                (next, LEFT)
            } else {
                (previous, RIGHT)
            };
            let links = Links { neighbours: [previous, next], parent, ..Links::NEW };
            nodes.links(index).write(links);
            nodes.write(index, key, value);
            (*nodes.links(previous)).neighbours[RIGHT] = index;
            (*nodes.links(next)).neighbours[LEFT] = index;
            if parent == NIL {
                self.root = index;
            } else {
                (*nodes.children(parent))[side] = index;
            }
            self.fix_insert(index);
            Pos::new(index)
        }
    }

    /// Whether a node is red. The sentinel isn't.
    #[inline(always)]
    unsafe fn is_red(&self, index: Index) -> bool {
        // SAFETY: guaranteed by the caller.
        unsafe { (*self.nodes.links(index)).red }
    }

    #[inline(always)]
    unsafe fn set_red(&mut self, index: Index, red: bool) {
        // SAFETY: guaranteed by the caller.
        unsafe { (*self.nodes.links(index)).red = red };
    }

    /// Restores the balance after a node was inserted.
    #[inline]
    unsafe fn fix_insert(&mut self, mut index: Index) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            loop {
                let mut parent = self.nodes.parent(index);
                self.set_red(index, parent != NIL);
                if !self.is_red(parent) {
                    return;
                }
                // The root is black, so a red parent isn't the root.
                let grandparent = self.nodes.parent(parent);
                let side = self.side(parent, grandparent);
                let uncle = self.nodes.child(grandparent, 1 - side);
                if !self.is_red(uncle) {
                    if self.nodes.child(parent, side) != index {
                        self.rotate(parent, side);
                        parent = index;
                    }
                    self.set_red(parent, false);
                    self.set_red(grandparent, true);
                    self.rotate(grandparent, 1 - side);
                    return;
                }
                self.set_red(parent, false);
                self.set_red(uncle, false);
                index = grandparent;
            }
        }
    }

    // ── Removing ────────────────────────────────────────────────────────────
    /// Takes a node out of the order and makes it available again. It must
    /// also be unlinked from the tree.
    #[inline]
    unsafe fn release(&mut self, index: Index) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let nodes = self.nodes;
            let [previous, next] = (*nodes.links(index)).neighbours;
            (*nodes.links(previous)).neighbours[RIGHT] = next;
            (*nodes.links(next)).neighbours[LEFT] = previous;
            (*nodes.children(index))[LEFT] = self.free;
        }
        self.free = index;
        self.len -= 1;
    }

    /// Removes the pair at `pos`, and returns it and the position after it.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree, and not be the end.
    #[inline]
    pub(crate) unsafe fn remove(&mut self, pos: Pos<K, V>) -> ((K, V), Pos<K, V>) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let (key, value) = self.nodes.pair(pos);
            let pair = (key.read(), value.read());
            let next = self.nodes.next(pos);
            self.unlink(pos.index);
            self.release(pos.index);
            (pair, next)
        }
    }

    /// Takes a node out of the tree.
    unsafe fn unlink(&mut self, index: Index) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let nodes = self.nodes;
            let [left, right] = *nodes.children(index);
            let parent = nodes.parent(index);
            if left == NIL || right == NIL {
                let child = if left == NIL { right } else { left };
                let side = if parent == NIL { LEFT } else { self.side(index, parent) };
                self.replace_child(parent, index, child);
                if child != NIL {
                    (*nodes.links(child)).parent = parent;
                }
                if !self.is_red(index) {
                    self.fix_remove(child, parent, side);
                }
                return;
            }

            // The next node is in the right subtree and has no left child. Put
            // it in the place of the removed one.
            let next = nodes.neighbour(index, RIGHT);
            let mut hole = (nodes.parent(next), LEFT);
            let was_red = self.is_red(next);
            let child = nodes.child(next, RIGHT);
            if next == right {
                hole = (next, RIGHT);
            } else {
                self.set_child(nodes.parent(next), LEFT, child);
                self.set_child(next, RIGHT, right);
            }
            self.set_child(next, LEFT, left);
            self.replace_child(parent, index, next);
            (*nodes.links(next)).parent = parent;
            self.set_red(next, self.is_red(index));
            if !was_red {
                self.fix_remove(child, hole.0, hole.1);
            }
        }
    }

    /// Restores the balance after a black node was removed above `index`, which
    /// may be `NIL`, and is the child of `parent` on `side`.
    unsafe fn fix_remove(&mut self, mut index: Index, mut parent: Index, mut side: Side) {
        // SAFETY: guaranteed by the caller. A sibling of a subtree that lacks a
        // black node can't be `NIL`.
        unsafe {
            let nodes = self.nodes;
            while parent != NIL && !self.is_red(index) {
                let mut sibling = nodes.child(parent, 1 - side);
                if self.is_red(sibling) {
                    self.set_red(sibling, false);
                    self.set_red(parent, true);
                    self.rotate(parent, side);
                    sibling = nodes.child(parent, 1 - side);
                }
                let near = nodes.child(sibling, side);
                if self.is_red(nodes.child(sibling, 1 - side)) || self.is_red(near) {
                    if !self.is_red(nodes.child(sibling, 1 - side)) {
                        self.set_red(near, false);
                        self.set_red(sibling, true);
                        self.rotate(sibling, 1 - side);
                        sibling = near;
                    }
                    self.set_red(sibling, self.is_red(parent));
                    self.set_red(parent, false);
                    self.set_red(nodes.child(sibling, 1 - side), false);
                    self.rotate(parent, side);
                    return;
                }
                self.set_red(sibling, true);
                index = parent;
                parent = nodes.parent(index);
                side = if parent == NIL { LEFT } else { self.side(index, parent) };
            }
            if index != NIL {
                self.set_red(index, false);
            }
        }
    }

    /// Removes the pairs for which `f` returns `false`.
    pub(crate) fn retain(&mut self, mut f: impl FnMut(&K, &mut V) -> bool) {
        /// Rebuilds the tree at the end, even if something panics.
        struct Guard<'a, K, V> {
            tree: &'a mut Tree<K, V>,
            len: Index,
        }

        impl<K, V> Drop for Guard<'_, K, V> {
            fn drop(&mut self) {
                if self.tree.len != self.len {
                    self.tree.relink();
                }
            }
        }

        // Only take nodes out of the order at first, and then link the others
        // to a new tree all at once. In between nothing else uses the tree.
        let len = self.len;
        let guard = Guard { tree: self, len };
        let nodes = guard.tree.nodes;
        let mut pos = nodes.first();
        while !pos.is_end() {
            // SAFETY: there is a pair at the position. It is only dropped once.
            unsafe {
                let next = nodes.next(pos);
                let (key, mut value) = nodes.pair(pos);
                if !f(key.as_ref(), value.as_mut()) {
                    let pair = (key.read(), value.read());
                    guard.tree.release(pos.index);
                    drop(pair);
                }
                pos = next;
            }
        }
    }

    /// Moves the pairs from `pos` on to a new tree.
    ///
    /// # Safety
    ///
    /// `pos` must be in the tree.
    pub(crate) unsafe fn split_off(&mut self, pos: Pos<K, V>) -> Self {
        // SAFETY: guaranteed by the caller. The pairs are moved once.
        unsafe {
            let mut len = 0;
            let mut at = pos;
            while !at.is_end() {
                len += 1;
                at = self.nodes.next(at);
            }
            let mut new = Builder::with_capacity(len);
            at = pos;
            while !at.is_end() {
                let next = self.nodes.next(at);
                let (key, value) = self.nodes.pair(at);
                new.push(key.read(), value.read());
                self.release(at.index);
                at = next;
            }
            if len > 0 {
                self.relink();
            }
            new.finish()
        }
    }

    /// Checks that everything is linked as it should be.
    #[cfg(test)]
    pub(crate) fn check(&self) {
        // SAFETY: the nodes are in the tree, or this test fails.
        unsafe {
            let mut order = Vec::new();
            let mut at = self.nodes.neighbour(NIL, RIGHT);
            let mut previous = NIL;
            while at != NIL {
                assert_eq!(self.nodes.neighbour(at, LEFT), previous);
                order.push(at);
                previous = at;
                at = self.nodes.neighbour(at, RIGHT);
            }
            assert_eq!(self.nodes.neighbour(NIL, LEFT), previous);
            assert_eq!(order.len(), self.len());
            let mut visited = Vec::new();
            self.check_node(self.root, NIL, 0, &mut visited);
            assert_eq!(visited, order);
            assert!(!self.is_red(self.root));
            let mut free = 0;
            at = self.free;
            while at != NIL {
                free += 1;
                at = self.nodes.child(at, LEFT);
            }
            assert_eq!(self.used, if self.cap == 0 { 0 } else { self.len + free + 1 });
            assert_eq!(self.nodes.child(NIL, LEFT), NIL);
            assert_eq!(self.nodes.child(NIL, RIGHT), NIL);
        }
    }

    /// Checks a subtree, and returns its height, or in a red-black tree the
    /// number of black nodes on each path.
    #[cfg(test)]
    unsafe fn check_node(
        &self,
        index: Index,
        parent: Index,
        depth: usize,
        visited: &mut Vec<Index>,
    ) -> i32 {
        if index == NIL {
            return 0;
        }
        assert!(depth < 80);
        // SAFETY: as in `check`.
        unsafe {
            assert_eq!(self.nodes.parent(index), parent);
            let [left, right] = *self.nodes.children(index);
            let left = self.check_node(left, index, depth + 1, visited);
            visited.push(index);
            let right = self.check_node(right, index, depth + 1, visited);
            assert_eq!(left, right);
            let red = self.is_red(index);
            assert!(!red || !self.is_red(parent));
            left + i32::from(!red)
        }
    }
}

// ── `struct Builder<K, V>` ──────────────────────────────────────────────────
/// Makes a tree from pairs that are already in order.
pub(crate) struct Builder<K, V> {
    /// The nodes aren't linked yet.
    tree: ManuallyDrop<Tree<K, V>>,
}

impl<K, V> Builder<K, V> {
    #[inline]
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        let tree = match capacity {
            0 => Tree::new(),
            _ => Tree::with_nodes(capacity.checked_add(1).expect("capacity overflow")),
        };
        Self { tree: ManuallyDrop::new(tree) }
    }

    /// Adds a pair that comes after all others.
    ///
    /// # Panics
    ///
    /// If the capacity is exceeded.
    #[inline]
    pub(crate) fn push(&mut self, key: K, value: V) {
        let tree = &mut self.tree;
        assert!(tree.used < tree.cap);
        // SAFETY: there is room for the node.
        unsafe { tree.nodes.write(tree.used, key, value) };
        tree.used += 1;
        tree.len += 1;
    }

    pub(crate) fn finish(self) -> Tree<K, V> {
        let mut this = ManuallyDrop::new(self);
        // SAFETY: the builder isn't used or dropped afterwards. All nodes were
        // added in order.
        unsafe {
            let mut tree = ManuallyDrop::take(&mut this.tree);
            if tree.cap > 0 {
                tree.link_sorted();
            }
            tree
        }
    }
}

impl<K, V> Drop for Builder<K, V> {
    fn drop(&mut self) {
        // Something panicked. The tree can only be dropped if it is linked.
        drop(Self { tree: mem::replace(&mut self.tree, ManuallyDrop::new(Tree::new())) }.finish());
    }
}
