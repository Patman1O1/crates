//! A singly linked list.
//!
//! [`SList`] is modelled on its closest counterpart in the standard library,
//! [`std::collections::LinkedList`], and has its methods and trait
//! implementations with the same semantics and panics. A node only points to
//! the next one, which saves a pointer per value, but it means that there is
//! no `pop_back`, and that iterators can't be reversed. The list knows its last
//! node, so `push_back` and `append` still take constant time.
//!
//! ```
//! use slist::SList;
//!
//! let mut list = SList::from([2, 3]);
//! list.push_front(1);
//! list.push_back(4);
//! assert_eq!(list, SList::from([1, 2, 3, 4]));
//! assert_eq!(list.pop_front(), Some(1));
//! ```

// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{marker::PhantomData, mem, ptr::NonNull};

// ── Modules ─────────────────────────────────────────────────────────────────
mod iter;
mod traits;

pub use iter::{ExtractIf, IntoIter, Iter, IterMut};

// ── `struct Node<T>` ────────────────────────────────────────────────────────
/// A pointer to a node. The length says how many nodes there are, so the links
/// that lead out of the list are never followed, and may point anywhere.
type Link<T> = NonNull<Node<T>>;

struct Node<T> {
    next: Link<T>,
    value: T,
}

impl<T> Node<T> {
    /// Allocates a node whose links are still to be set.
    #[inline]
    fn alloc(value: T) -> Link<T> {
        let node = Self { next: NonNull::dangling(), value };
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

// ── `struct SList<T>` ───────────────────────────────────────────────────────
/// A singly linked list. See the [crate documentation](crate).
pub struct SList<T> {
    head: Link<T>,
    tail: Link<T>,
    len: usize,
    marker: PhantomData<Box<Node<T>>>,
}

// SAFETY: the list owns its nodes.
unsafe impl<T: Send> Send for SList<T> {}
// SAFETY: a `&SList<T>` only gives access to `&T`.
unsafe impl<T: Sync> Sync for SList<T> {}

// ── Linking ─────────────────────────────────────────────────────────────────
// None of this creates references to whole nodes, because that would
// invalidate references to their values.
impl<T> SList<T> {
    /// Links a node before the first.
    #[inline]
    fn link_front(&mut self, node: Link<T>) {
        // SAFETY: the node is valid.
        unsafe { (*node.as_ptr()).next = self.head };
        if self.len == 0 {
            self.tail = node;
        }
        self.head = node;
        self.len += 1;
    }

    /// Links a node after the last.
    #[inline]
    fn link_back(&mut self, node: Link<T>) {
        if self.len == 0 {
            self.head = node;
        } else {
            // SAFETY: the list isn't empty, so `tail` is valid.
            unsafe { (*self.tail.as_ptr()).next = node };
        }
        self.tail = node;
        self.len += 1;
    }

    /// Unlinks the first node.
    ///
    /// # Safety
    ///
    /// The list must not be empty.
    #[inline]
    unsafe fn unlink_front(&mut self) -> Link<T> {
        let node = self.head;
        // SAFETY: the node is valid. If it was the last, `head` may dangle.
        self.head = unsafe { (*node.as_ptr()).next };
        self.len -= 1;
        node
    }

    /// Unlinks the node at `index`, where `prev` is the one before it, if any.
    ///
    /// # Safety
    ///
    /// The arguments must be as described.
    unsafe fn unlink(&mut self, prev: Link<T>, node: Link<T>, index: usize) {
        // SAFETY: the nodes are valid, and so is `prev` unless `index` is zero.
        unsafe {
            let next = (*node.as_ptr()).next;
            if index == 0 {
                self.head = next;
            } else {
                (*prev.as_ptr()).next = next;
            }
        }
        if index == self.len - 1 {
            self.tail = prev;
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
        self.tail
    }

    /// The node at `index`.
    ///
    /// # Safety
    ///
    /// `index` must be less than the length.
    unsafe fn node(&self, index: usize) -> Link<T> {
        // SAFETY: every link that is followed leads to another node.
        unsafe {
            let mut node = self.first();
            for _ in 0..index {
                node = (*node.as_ptr()).next;
            }
            node
        }
    }
}

// ── `SList<T>` ──────────────────────────────────────────────────────────────
impl<T> SList<T> {
    /// Creates an empty list without allocating.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        let link = NonNull::dangling();
        Self { head: link, tail: link, len: 0, marker: PhantomData }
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
        Iter { head: self.first(), len: self.len, marker: PhantomData }
    }

    /// An iterator over mutable references to the values.
    #[inline]
    pub fn iter_mut(&mut self) -> IterMut<'_, T> {
        IterMut { head: self.first(), len: self.len, marker: PhantomData }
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
                (*self.tail.as_ptr()).next = other.head;
                self.tail = other.tail;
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
            other.head = after;
            other.tail = mem::replace(&mut self.tail, before);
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
}
