// ── Aliases ─────────────────────────────────────────────────────────────────
use core::{
    fmt::{self, Debug},
    iter::FusedIterator,
    marker::PhantomData,
    mem::ManuallyDrop,
    ptr::NonNull,
};

use crate::{CircList, Link, Node, free_nodes};

// ── Iterators ───────────────────────────────────────────────────────────────
/// An iterator over references, returned by [`CircList::iter`].
pub struct Iter<'a, T> {
    pub(crate) head: Link<T>,
    pub(crate) tail: Link<T>,
    pub(crate) len: usize,
    pub(crate) marker: PhantomData<&'a Node<T>>,
}

/// An iterator over mutable references, returned by [`CircList::iter_mut`].
pub struct IterMut<'a, T> {
    pub(crate) head: Link<T>,
    pub(crate) tail: Link<T>,
    pub(crate) len: usize,
    pub(crate) marker: PhantomData<&'a mut Node<T>>,
}

/// An iterator that owns its values, returned by [`CircList::into_iter`].
pub struct IntoIter<T> {
    head: Link<T>,
    tail: Link<T>,
    len: usize,
    marker: PhantomData<Box<Node<T>>>,
}

// SAFETY: an `Iter` acts like a `&CircList<T>`.
unsafe impl<T: Sync> Send for Iter<'_, T> {}
// SAFETY: as above.
unsafe impl<T: Sync> Sync for Iter<'_, T> {}
// SAFETY: an `IterMut` acts like a `&mut CircList<T>`.
unsafe impl<T: Send> Send for IterMut<'_, T> {}
// SAFETY: as above.
unsafe impl<T: Sync> Sync for IterMut<'_, T> {}
// SAFETY: an `IntoIter` owns its nodes.
unsafe impl<T: Send> Send for IntoIter<T> {}
// SAFETY: as above.
unsafe impl<T: Sync> Sync for IntoIter<T> {}

// ── Iteration ───────────────────────────────────────────────────────────────
macro_rules! impl_iterator {
    ([$($generics:tt)*] $Iter:ty, $Item:ty, |$node:ident| $value:expr) => {
        impl<$($generics)*> Iterator for $Iter {
            type Item = $Item;

            #[inline]
            fn next(&mut self) -> Option<$Item> {
                if self.len == 0 {
                    return None;
                }
                let $node = self.head;
                self.len -= 1;
                // SAFETY: there was a node left. Every node is visited once.
                unsafe {
                    self.head = (*$node.as_ptr()).next;
                    Some($value)
                }
            }

            #[inline]
            fn size_hint(&self) -> (usize, Option<usize>) {
                (self.len, Some(self.len))
            }

            #[inline]
            fn count(self) -> usize {
                self.len
            }

            #[inline]
            fn last(mut self) -> Option<$Item> {
                self.next_back()
            }
        }

        impl<$($generics)*> DoubleEndedIterator for $Iter {
            #[inline]
            fn next_back(&mut self) -> Option<$Item> {
                if self.len == 0 {
                    return None;
                }
                let $node = self.tail;
                self.len -= 1;
                // SAFETY: there was a node left. Every node is visited once.
                unsafe {
                    self.tail = (*$node.as_ptr()).prev;
                    Some($value)
                }
            }
        }

        impl<$($generics)*> ExactSizeIterator for $Iter {}

        impl<$($generics)*> FusedIterator for $Iter {}

        impl<$($generics)*> Default for $Iter {
            #[inline]
            fn default() -> Self {
                let link = NonNull::dangling();
                Self { head: link, tail: link, len: 0, marker: PhantomData }
            }
        }
    };
}

impl_iterator! { ['a, T] Iter<'a, T>, &'a T, |node| &(*node.as_ptr()).value }
impl_iterator! { ['a, T] IterMut<'a, T>, &'a mut T, |node| &mut (*node.as_ptr()).value }
impl_iterator! { [T] IntoIter<T>, T, |node| Node::free(node) }

impl<T> Clone for Iter<'_, T> {
    #[inline]
    fn clone(&self) -> Self {
        Self { ..*self }
    }
}

impl<T> IntoIter<T> {
    #[inline]
    pub(crate) fn new(list: CircList<T>) -> Self {
        let list = ManuallyDrop::new(list);
        Self { head: list.first(), tail: list.last(), len: list.len, marker: PhantomData }
    }

    /// The remaining values.
    #[inline]
    fn iter(&self) -> Iter<'_, T> {
        Iter { head: self.head, tail: self.tail, len: self.len, marker: PhantomData }
    }
}

impl<T> Drop for IntoIter<T> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: the iterator owns the remaining nodes.
        unsafe { free_nodes(self.head, self.len) };
    }
}

impl<T: Clone> Clone for IntoIter<T> {
    fn clone(&self) -> Self {
        Self::new(self.iter().cloned().collect())
    }
}

// ── `struct ExtractIf<'_, T, F>` ────────────────────────────────────────────
/// An iterator that removes the values a closure selects, returned by
/// [`CircList::extract_if`].
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct ExtractIf<'a, T, F> {
    pub(crate) list: &'a mut CircList<T>,
    /// The node before the next one to visit. At first it is the last one.
    pub(crate) prev: Link<T>,
    /// The next node to visit, and its index.
    pub(crate) node: Link<T>,
    pub(crate) index: usize,
    /// How many nodes are left to visit.
    pub(crate) rest: usize,
    pub(crate) filter: F,
}

impl<T, F: FnMut(&mut T) -> bool> Iterator for ExtractIf<'_, T, F> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        while self.rest > 0 {
            let node = self.node;
            self.rest -= 1;
            // SAFETY: the node is in the list, at `index` and after `prev`. The
            // list is whole whenever this returns or the closure panics.
            unsafe {
                self.node = (*node.as_ptr()).next;
                if (self.filter)(&mut (*node.as_ptr()).value) {
                    self.list.unlink(self.prev, node, self.index);
                    return Some(Node::free(node));
                }
            }
            self.prev = node;
            self.index += 1;
        }
        None
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(self.rest))
    }
}

// ── Formatting ──────────────────────────────────────────────────────────────
/// Formats the remaining values like a list.
struct Values<'a, T>(Iter<'a, T>);

impl<T: Debug> Debug for Values<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.0.clone()).finish()
    }
}

impl<T: Debug> Debug for Iter<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Iter").field(&Values(self.clone())).field(&self.len).finish()
    }
}

impl<T: Debug> Debug for IterMut<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rest = Iter { head: self.head, tail: self.tail, len: self.len, marker: PhantomData };
        f.debug_tuple("IterMut").field(&Values(rest)).field(&self.len).finish()
    }
}

impl<T: Debug> Debug for IntoIter<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("IntoIter").field(&Values(self.iter())).finish()
    }
}

impl<T: Debug, F> Debug for ExtractIf<'_, T, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtractIf").field("remaining", &self.rest).finish_non_exhaustive()
    }
}
