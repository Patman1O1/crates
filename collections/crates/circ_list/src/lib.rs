//! A circular doubly linked list.
//!
//! [`CircList`] is modelled on its closest counterpart in the standard
//! library, [`std::collections::LinkedList`], and has all of its methods and
//! trait implementations with the same semantics and panics. The last node is
//! linked to the first, so the list can also be rotated: moving a value from
//! one end to the other takes no allocation and changes no links.
//!
//! ```
//! use circ_list::CircList;
//!
//! let mut players = CircList::from(["Ann", "Bob", "Cid"]);
//! players.rotate_left(1);
//! assert_eq!(players, CircList::from(["Bob", "Cid", "Ann"]));
//! players.rotate_right(1);
//! assert_eq!(players.front(), Some(&"Ann"));
//! ```

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{marker::PhantomData, mem, ptr::NonNull};

// ── Modules ─────────────────────────────────────────────────────────────────
mod iter;
mod traits;

pub use iter::{ExtractIf, IntoIter, Iter, IterMut};

// ── `struct Node<T>` ────────────────────────────────────────────────────────
/// A pointer to a node. It may only dangle if the list is empty.
type Link<T> = NonNull<Node<T>>;

struct Node<T> {
    next: Link<T>,
    prev: Link<T>,
    value: T,
}

impl<T> Node<T> {
    /// Allocates a node whose links are still to be set.
    #[inline]
    fn alloc(value: T) -> Link<T> {
        let node = Self { next: NonNull::dangling(), prev: NonNull::dangling(), value };
        Box::into_non_null(Box::new(node))
    }

    /// Frees a node and returns its value.
    ///
    /// # Safety
    ///
    /// The node must have come from [`alloc`](Self::alloc), and must not be
    /// used again.
    #[inline]
    unsafe fn free(node: Link<T>) -> T {
        // SAFETY: guaranteed by the caller.
        unsafe { Box::from_non_null(node) }.value
    }
}

/// Frees `len` nodes, starting with `node`. If a destructor panics, the rest is
/// freed while unwinding.
///
/// # Safety
///
/// The nodes must be linked, and must not be used again.
#[inline]
unsafe fn free_nodes<T>(node: Link<T>, len: usize) {
    struct Rest<T>(Link<T>, usize);

    impl<T> Rest<T> {
        #[inline]
        fn free(&mut self) {
            while self.1 > 0 {
                let node = self.0;
                self.1 -= 1;
                // SAFETY: guaranteed by the caller of `free_nodes`. The next
                // node is read first, and only used if there is one.
                unsafe {
                    self.0 = (*node.as_ptr()).next;
                    drop(Box::from_non_null(node));
                }
            }
        }
    }

    impl<T> Drop for Rest<T> {
        #[inline]
        fn drop(&mut self) {
            self.free();
        }
    }

    Rest(node, len).free();
}

// ── `struct CircList<T>` ────────────────────────────────────────────────────
/// A circular doubly linked list. See the [crate documentation](crate).
pub struct CircList<T> {
    head: Link<T>,
    len: usize,
    marker: PhantomData<Box<Node<T>>>,
}

// SAFETY: the list owns its nodes.
unsafe impl<T: Send> Send for CircList<T> {}
// SAFETY: a `&CircList<T>` only gives access to `&T`.
unsafe impl<T: Sync> Sync for CircList<T> {}

// ── Linking ─────────────────────────────────────────────────────────────────
// None of this creates references to whole nodes, because that would
// invalidate references to their values.
impl<T> CircList<T> {
    /// Links a node between the last and the first, without saying which of
    /// them it is.
    #[inline]
    fn link(&mut self, node: Link<T>) {
        // SAFETY: the node is valid, and so are the others unless the list is
        // empty.
        unsafe {
            if self.len == 0 {
                (*node.as_ptr()).next = node;
                (*node.as_ptr()).prev = node;
                self.head = node;
            } else {
                let tail = (*self.head.as_ptr()).prev;
                (*node.as_ptr()).next = self.head;
                (*node.as_ptr()).prev = tail;
                (*tail.as_ptr()).next = node;
                (*self.head.as_ptr()).prev = node;
            }
        }
        self.len += 1;
    }

    /// Links a node before the first.
    #[inline]
    fn link_front(&mut self, node: Link<T>) {
        self.link(node);
        self.head = node;
    }

    /// Links a node after the last.
    #[inline]
    fn link_back(&mut self, node: Link<T>) {
        self.link(node);
    }

    /// Unlinks the first node.
    ///
    /// # Safety
    ///
    /// The list must not be empty.
    #[inline]
    unsafe fn unlink_front(&mut self) -> Link<T> {
        let node = self.head;
        // SAFETY: the list isn't empty.
        unsafe { self.unlink(node, node, 0) };
        node
    }

    /// Unlinks the last node.
    ///
    /// # Safety
    ///
    /// The list must not be empty.
    #[inline]
    unsafe fn unlink_back(&mut self) -> Link<T> {
        // SAFETY: the list isn't empty. An index other than zero is only wrong
        // if the list becomes empty, where `head` doesn't matter.
        unsafe {
            let node = (*self.head.as_ptr()).prev;
            self.unlink(node, node, usize::MAX);
            node
        }
    }

    /// Unlinks the node at `index`. The one before it isn't needed.
    ///
    /// # Safety
    ///
    /// The arguments must be as described.
    #[inline]
    unsafe fn unlink(&mut self, _prev: Link<T>, node: Link<T>, index: usize) {
        // SAFETY: the links of a node in the list are valid.
        unsafe {
            let Node { next, prev, .. } = *node.as_ptr();
            (*prev.as_ptr()).next = next;
            (*next.as_ptr()).prev = prev;
            if index == 0 {
                self.head = next;
            }
        }
        self.len -= 1;
    }

    /// The first node, which may only be used if the list isn't empty.
    #[inline]
    fn first(&self) -> Link<T> {
        self.head
    }

    /// The last node, which may only be used if the list isn't empty.
    #[inline]
    fn last(&self) -> Link<T> {
        // SAFETY: `head` is valid unless the list is empty.
        if self.len > 0 { unsafe { (*self.head.as_ptr()).prev } } else { self.head }
    }

    /// The node at `index`.
    ///
    /// # Safety
    ///
    /// `index` must be less than the length.
    unsafe fn node(&self, index: usize) -> Link<T> {
        // SAFETY: every link that is followed leads to another node.
        unsafe {
            if index > self.len / 2 {
                let mut node = self.last();
                for _ in index + 1..self.len {
                    node = (*node.as_ptr()).prev;
                }
                return node;
            }
            let mut node = self.first();
            for _ in 0..index {
                node = (*node.as_ptr()).next;
            }
            node
        }
    }
}

// ── `CircList<T>` ───────────────────────────────────────────────────────────
impl<T> CircList<T> {
    /// Creates an empty list without allocating.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self { head: NonNull::dangling(), len: 0, marker: PhantomData }
    }

    // ── Access ──────────────────────────────────────────────────────────────
    /// The number of values.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether there are no values.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The first value.
    #[inline]
    #[must_use]
    pub fn front(&self) -> Option<&T> {
        // SAFETY: the list isn't empty.
        if self.len > 0 { Some(unsafe { &(*self.first().as_ptr()).value }) } else { None }
    }

    /// The first value, mutably.
    #[inline]
    #[must_use]
    pub fn front_mut(&mut self) -> Option<&mut T> {
        // SAFETY: the list isn't empty.
        if self.len > 0 { Some(unsafe { &mut (*self.first().as_ptr()).value }) } else { None }
    }

    /// The last value.
    #[inline]
    #[must_use]
    pub fn back(&self) -> Option<&T> {
        // SAFETY: the list isn't empty.
        if self.len > 0 { Some(unsafe { &(*self.last().as_ptr()).value }) } else { None }
    }

    /// The last value, mutably.
    #[inline]
    #[must_use]
    pub fn back_mut(&mut self) -> Option<&mut T> {
        // SAFETY: the list isn't empty.
        if self.len > 0 { Some(unsafe { &mut (*self.last().as_ptr()).value }) } else { None }
    }

    /// Whether any value equals `x`.
    pub fn contains(&self, x: &T) -> bool
    where
        T: PartialEq<T>,
    {
        self.iter().any(|value| value == x)
    }

    /// An iterator over references to the values.
    #[inline]
    pub fn iter(&self) -> Iter<'_, T> {
        Iter { head: self.first(), tail: self.last(), len: self.len, marker: PhantomData }
    }

    /// An iterator over mutable references to the values.
    #[inline]
    pub fn iter_mut(&mut self) -> IterMut<'_, T> {
        IterMut { head: self.first(), tail: self.last(), len: self.len, marker: PhantomData }
    }

    // ── Adding and removing one value ───────────────────────────────────────
    /// Prepends a value.
    #[inline]
    pub fn push_front(&mut self, value: T) {
        self.link_front(Node::alloc(value));
    }

    /// Prepends a value and returns a reference to it.
    #[inline]
    #[must_use = "if you don't need a reference to the value, use `push_front` instead"]
    pub fn push_front_mut(&mut self, value: T) -> &mut T {
        let node = Node::alloc(value);
        self.link_front(node);
        // SAFETY: the node now belongs to the list.
        unsafe { &mut (*node.as_ptr()).value }
    }

    /// Appends a value.
    #[inline]
    pub fn push_back(&mut self, value: T) {
        self.link_back(Node::alloc(value));
    }

    /// Appends a value and returns a reference to it.
    #[inline]
    #[must_use = "if you don't need a reference to the value, use `push_back` instead"]
    pub fn push_back_mut(&mut self, value: T) -> &mut T {
        let node = Node::alloc(value);
        self.link_back(node);
        // SAFETY: the node now belongs to the list.
        unsafe { &mut (*node.as_ptr()).value }
    }

    /// Removes and returns the first value.
    #[inline]
    pub fn pop_front(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        // SAFETY: the list isn't empty, and the node isn't used again.
        Some(unsafe { Node::free(self.unlink_front()) })
    }

    /// Removes and returns the last value.
    #[inline]
    pub fn pop_back(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        // SAFETY: the list isn't empty, and the node isn't used again.
        Some(unsafe { Node::free(self.unlink_back()) })
    }

    // ── Many values ─────────────────────────────────────────────────────────
    /// Drops every value.
    #[inline]
    pub fn clear(&mut self) {
        drop(mem::take(self));
    }

    /// Moves every value of `other` to the end of `self`, in constant time.
    pub fn append(&mut self, other: &mut Self) {
        if self.len == 0 {
            mem::swap(self, other);
        } else if other.len > 0 {
            let other = mem::ManuallyDrop::new(mem::take(other));
            // SAFETY: neither list is empty, so the ends are valid.
            unsafe {
                let (tail, other_tail) = (self.last(), other.last());
                (*tail.as_ptr()).next = other.head;
                (*other.head.as_ptr()).prev = tail;
                (*other_tail.as_ptr()).next = self.head;
                (*self.head.as_ptr()).prev = other_tail;
            }
            self.len += other.len;
        }
    }

    /// Splits off the values from `at` on into a new list.
    ///
    /// # Panics
    ///
    /// Panics if `at > len`.
    pub fn split_off(&mut self, at: usize) -> Self {
        let len = self.len;
        assert!(at <= len, "Cannot split off at a nonexistent index");
        if at == 0 {
            return mem::take(self);
        }
        let mut other = Self::new();
        if at == len {
            return other;
        }
        // SAFETY: there is a node on both sides of the split.
        unsafe {
            let before = self.node(at - 1);
            let after = (*before.as_ptr()).next;
            // Close both rings.
            let tail = self.last();
            (*before.as_ptr()).next = self.head;
            (*self.head.as_ptr()).prev = before;
            (*tail.as_ptr()).next = after;
            (*after.as_ptr()).prev = tail;
            other.head = after;
        }
        other.len = len - at;
        self.len = at;
        other
    }

    /// Returns an iterator that removes and yields the values for which
    /// `filter` returns `true`.
    ///
    /// Values that weren't visited when it is dropped stay in the list.
    pub fn extract_if<F: FnMut(&mut T) -> bool>(&mut self, filter: F) -> ExtractIf<'_, T, F> {
        ExtractIf {
            prev: self.last(),
            node: self.first(),
            index: 0,
            rest: self.len,
            list: self,
            filter,
        }
    }

    // ── Rotating ────────────────────────────────────────────────────────────
    /// Moves the first `n` values to the end, by following the shorter way
    /// around the ring.
    ///
    /// # Panics
    ///
    /// Panics if `n > len`.
    #[inline]
    #[track_caller]
    pub fn rotate_left(&mut self, n: usize) {
        assert!(n <= self.len, "`n` (is {n}) should be <= len (is {})", self.len);
        if n < self.len {
            // SAFETY: `n` is less than the length.
            self.head = unsafe { self.node(n) };
        }
    }

    /// Moves the last `n` values to the front, by following the shorter way
    /// around the ring.
    ///
    /// # Panics
    ///
    /// Panics if `n > len`.
    #[inline]
    #[track_caller]
    pub fn rotate_right(&mut self, n: usize) {
        assert!(n <= self.len, "`n` (is {n}) should be <= len (is {})", self.len);
        self.rotate_left(self.len - n);
    }
}
