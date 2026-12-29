//! Runs the same code on [`bin_heap::BinHeap`] and [`std::collections::BinaryHeap`],
//! and checks that both behave the same: results, contents, panics and drops.

// The point is to call everything, even where there is a simpler way.
#![allow(clippy::perf, clippy::style, clippy::complexity, clippy::reversed_empty_ranges)]

use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

use bin_heap::BinHeap;

// ── Helpers ─────────────────────────────────────────────────────────────────
/// A value that records when it is dropped.
#[derive(Debug)]
struct Tracked(u32, Rc<RefCell<Vec<u32>>>);

impl Clone for Tracked {
    fn clone(&self) -> Self {
        Self(self.0 + 1000, self.1.clone())
    }
}

impl PartialEq for Tracked {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.1.borrow_mut().push(self.0);
    }
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % bound
    }
}

/// Runs `f`, and returns its panic message if it panics.
fn catch<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    std::panic::set_hook(Box::new(|_| {}));
    let result = catch_unwind(AssertUnwindSafe(f));
    let _ = std::panic::take_hook();
    result.map_err(|e| match e.downcast::<String>() {
        Ok(message) => *message,
        Err(e) => e.downcast_ref::<&str>().copied().unwrap_or("?").to_string(),
    })
}

/// Defines a test whose body runs with `V` as either type. The body
/// evaluates to a list of strings that must be equal.
macro_rules! differential {
    ($(#[$attr:meta])* fn $name:ident($log:ident) $body:block) => {
        $(#[$attr])*
        #[test]
        fn $name() {
            let ours = {
                #[allow(unused_imports)]
                use bin_heap::{BinHeap as V, PeekMut};
                let mut $log = Vec::<String>::new();
                $body
                $log
            };
            let theirs = {
                #[allow(unused_imports)]
                use std::collections::{BinaryHeap as V, binary_heap::PeekMut};
                let mut $log = Vec::<String>::new();
                $body
                $log
            };
            assert!(!ours.is_empty());
            for (i, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
                assert_eq!(ours, theirs, "entry {i}");
            }
            assert_eq!(ours.len(), theirs.len());
        }
    };
}

// ── Tests ───────────────────────────────────────────────────────────────────
impl Eq for Tracked {}

impl PartialOrd for Tracked {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Tracked {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        assert!(self.0 != PANIC && other.0 != PANIC, "comparison");
        self.0.cmp(&other.0)
    }
}

/// Comparing a value with this number panics.
const PANIC: u32 = 777;

/// Checks that every value is at most its parent.
fn check<T: Ord>(values: &[T]) {
    assert!((1..values.len()).all(|i| values[i] <= values[(i - 1) / 2]));
}

differential! {
    fn random_operations(log) {
        let rounds = if cfg!(miri) { 120 } else { 40_000 };
        let drops = Rc::new(RefCell::new(Vec::new()));
        let mut rng = Rng(42);
        let mut next = Rng(43);
        let mut new = || Tracked(next.below(50) as u32, drops.clone());
        let mut h = V::new();
        for _ in 0..rounds {
            let k = rng.below(5) as u32 + 2;
            let result = match rng.below(20) {
                0..=6 => { h.push(new()); String::new() }
                7..=9 => format!("{:?}", h.pop().map(|t| t.0)),
                10 => { h.retain(|t| t.0 % k != 0); String::new() }
                11 => { h.extend((0..k).map(|_| new())); String::new() }
                12 => { h.extend((0..k * 9).map(|_| new())); String::new() }
                13 => { let mut other = (0..k * 5).map(|_| new()).collect(); h.append(&mut other); other.len().to_string() }
                14 => { if let Some(mut t) = h.peek_mut() { t.0 = k; } String::new() }
                15 => { if let Some(mut t) = h.peek_mut() { t.0 += k; } String::new() }
                16 => format!("{:?}", h.peek_mut().map(|mut t| { t.0 = 1; PeekMut::pop(t).0 })),
                17 => format!("{:?}", h.peek_mut().map(|t| PeekMut::pop(t).0)),
                18 => { h = h.clone(); String::new() }
                _ => { h = V::from(h.into_sorted_vec()); String::new() }
            };
            check(h.as_slice());
            if h.len() > 100 { h.clear(); }
            let mut values: Vec<_> = h.iter().map(|t| t.0).collect();
            values.sort();
            drops.borrow_mut().sort();
            log.push(format!("{result} {values:?} {:?} {:?}", h.peek().map(|t| t.0), drops.borrow()));
            drops.borrow_mut().clear();
        }
    }
}

differential! {
    fn sizes(log) {
        for n in 0..if cfg!(miri) { 10 } else { 300 } {
            let mut rng = Rng(n);
            let mut h: V<_> = (0..n).map(|_| rng.below(1000)).collect();
            check(h.as_slice());
            log.push(format!("{:?}", h.clone().into_sorted_vec()));
            log.push(format!("{:?}", std::iter::from_fn(|| h.pop()).collect::<Vec<_>>()));
        }
    }
}

differential! {
    fn panicking_comparison(log) {
        // Whatever happens, every value must still be there and be dropped once.
        for n in [1, 2, 7, 30] {
            let drops = Rc::new(RefCell::new(Vec::new()));
            let mut h: V<_> = (0..n).map(|i| Tracked(i, drops.clone())).collect();
            log.push(format!("{:?}", catch(|| h.push(Tracked(PANIC, drops.clone()))).is_err()));
            log.push(format!("{}", h.len()));
            let _ = catch(|| h.pop());
            let _ = catch(|| h.extend((0..n).map(|i| Tracked(i, drops.clone()))));
            drop(h);
            log.push(drops.borrow().len().to_string());
        }
    }
}

differential! {
    fn traits(log) {
        let mut h = V::from([3, 1, 2]);
        h.extend(&[5, 4]);
        log.push(format!("{:?} {:?} {}", h.peek(), h.is_empty(), h.capacity() >= 5));
        log.push(format!("{:?} {:?}", h.peek_mut(), V::<i32>::default()));
        let mut a: Vec<_> = h.clone().into_iter().rev().collect(); a.sort();
        let mut b: Vec<_> = (&h).into_iter().copied().collect(); b.sort();
        let mut c: Vec<_> = Vec::from(h.clone()); c.sort();
        let mut d = h.clone().into_vec(); d.sort();
        log.push(format!("{a:?} {b:?} {c:?} {d:?} {:?}", h.iter().len()));
        h.reserve(100); h.shrink_to(50); log.push(h.capacity().to_string());
        h.shrink_to_fit(); log.push(h.capacity().to_string());
        log.push(format!("{:?} {:?}", h.try_reserve(usize::MAX), h.try_reserve_exact(1)));
        log.push(format!("{} {}", h.drain().count(), h.len()));
        log.push(format!("{:?} {:?}", h.pop(), h.peek_mut().is_none()));
    }
}

#[test]
fn leaked_guard_is_safe() {
    let mut h = BinHeap::from([1, 2, 3]);
    let mut top = h.peek_mut().unwrap();
    *top = 0;
    std::mem::forget(top);
    // The other values are lost, but the order is right.
    assert_eq!(h.into_vec(), [0]);
}
