//! Runs the same code on [`circ_list::CircList`] and [`std::collections::LinkedList`],
//! and checks that both behave the same: results, contents, panics and drops.

// The point is to call everything, even where there is a simpler way.
#![allow(clippy::perf, clippy::style, clippy::complexity, clippy::reversed_empty_ranges)]

use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

use circ_list::CircList;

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
                use CircList as V;
                let mut $log = Vec::<String>::new();
                $body
                $log
            };
            let theirs = {
                use std::collections::LinkedList as V;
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
differential! {
    fn random_operations(log) {
        let rounds = if cfg!(miri) { 150 } else { 40_000 };
        let drops = Rc::new(RefCell::new(Vec::new()));
        let mut rng = Rng(42);
        let mut next = 0;
        let mut new = || { next += 1; Tracked(next % 50, drops.clone()) };
        let mut l = V::new();
        for _ in 0..rounds {
            let at = rng.below(l.len() + 2);
            let k = rng.below(5) as u32 + 2;
            let result = match rng.below(17) {
                0 | 1 => { l.push_back(new()); String::new() }
                2 | 3 => { l.push_front(new()); String::new() }
                4 | 5 => format!("{:?}", l.pop_front().map(|t| t.0)),
                6 | 7 => format!("{:?}", l.pop_back().map(|t| t.0)),
                8 => { *l.push_back_mut(new()) = new(); String::new() }
                9 => { *l.push_front_mut(new()) = new(); String::new() }
                10 | 11 => format!("{:?}", catch(|| {
                    let mut other = l.split_off(at);
                    if k == 2 { std::mem::swap(&mut l, &mut other); }
                    l.append(&mut other);
                    other.len()
                })),
                12 => format!("{:?}", l.extract_if(|t| t.0 % k == 0).map(|t| t.0).collect::<Vec<_>>()),
                13 => format!("{:?}", l.extract_if(|t| t.0 % k == 0).next().map(|t| t.0)),
                14 => { l.extend((0..k * 2).map(|_| new())); String::new() }
                15 => { l = l.clone(); String::new() }
                _ => {
                    let mut other: V<_> = (0..at).map(|_| new()).collect();
                    other.clone_from(&l);
                    l = other;
                    String::new()
                }
            };
            if l.len() > 60 { l.clear(); }
            let values: Vec<_> = l.iter().map(|t| t.0).collect();
            assert!(l.iter_mut().map(|t| t.0).eq(values.iter().copied()));
            assert_eq!(l.front_mut().map(|t| t.0), values.first().copied());
            assert_eq!(l.back_mut().map(|t| t.0), values.last().copied());
            assert_eq!(l.front().map(|t| t.0), values.first().copied());
            assert_eq!(l.back().map(|t| t.0), values.last().copied());
            assert_eq!(l.len(), values.len());
            assert!(l.iter().rev().map(|t| t.0).eq(values.iter().rev().copied()));
            assert!(l.iter_mut().rev().map(|t| t.0).eq(values.iter().rev().copied()));
            // The order of drops within one call isn't specified.
            drops.borrow_mut().sort();
            log.push(format!("{result} {values:?} {:?}", drops.borrow()));
            drops.borrow_mut().clear();
        }
        let mut iter = l.into_iter();
        iter.next();
        iter.next_back();
        log.push(format!("{} {:?}", iter.len(), drops.borrow()));
        drop(iter);
        log.push(format!("{:?}", drops.borrow()));
    }
}

differential! {
    fn panics_in_callbacks(log) {
        struct Bomb(u32, Rc<RefCell<Vec<u32>>>);
        impl Drop for Bomb {
            fn drop(&mut self) {
                self.1.borrow_mut().push(self.0);
                assert!(self.0 != 3, "bomb");
            }
        }

        let drops = Rc::new(RefCell::new(Vec::new()));
        for stop in 0..6 {
            let mut l: V<_> = (0..6).map(|i| Tracked(i, drops.clone())).collect();
            let r = catch(|| l.extract_if(|t| { assert!(t.0 != stop, "stop"); t.0 % 2 == 0 }).count());
            log.push(format!("{r:?} {:?} {:?}", l.iter().map(|t| t.0).collect::<Vec<_>>(), drops.borrow()));
        }
        // A panicking destructor doesn't keep the rest from being dropped.
        let l: V<_> = (0..6).map(|i| Bomb(i, drops.clone())).collect();
        log.push(format!("{:?} {:?}", catch(|| drop(l)), drops.borrow()));
        let mut iter = (0..6).map(|i| Bomb(i, drops.clone())).collect::<V<_>>().into_iter();
        iter.next();
        log.push(format!("{:?} {:?}", catch(|| drop(iter)), drops.borrow()));
    }
}

differential! {
    fn traits(log) {
        use std::collections::HashSet;

        let mut l = V::from([3, 1, 2]);
        log.push(format!("{l:?} {l:#?} {:?} {:?}", l.iter().max(), V::<i32>::default()));
        log.push(format!("{:?} {:?}", l.cmp(&V::from([3, 1])), l.partial_cmp(&V::from([3, 1, 2, 0]))));
        assert!(l == l.clone() && l != V::from([3, 1]) && l != V::from([3, 1, 3]));
        assert!(HashSet::from([l.clone()]).contains(&l));
        for x in &mut l { *x += 1; }
        l.extend(&[7, 8]);
        for x in &l { log.push(x.to_string()); }
        log.push(format!("{} {}", l.contains(&8), l.contains(&1)));
        let mut iter = l.iter();
        iter.next();
        log.push(format!("{iter:?} {:?} {:?}", iter.clone().count(), iter.size_hint()));
        log.push(format!("{:?}", l.iter_mut()));
        log.push(format!("{:?}", l.clone().into_iter()));
        log.push(format!("{:?} {:?}", l.iter().last(), l.clone().into_iter().last()));
        let mut iter = l.into_iter();
        iter.next();
        log.push(format!("{:?} {:?}", iter.clone().count(), iter.collect::<Vec<_>>()));
        log.push(format!("{:?} {:?}", V::from([(), ()]), V::<[u64; 9]>::from([[1; 9]])));
    }
}

// ── What only this crate has ────────────────────────────────────────────────
#[test]
fn rotating() {
    for len in 0..6 {
        for n in 0..=len {
            let list: CircList<_> = (0..len).collect();
            let mut model: Vec<_> = (0..len).collect();
            let mut left = list.clone();
            left.rotate_left(n);
            model.rotate_left(n);
            assert!(left.iter().eq(&model));
            left.rotate_right(n);
            assert_eq!(left, list);
        }
        assert!(catch(|| (0..len).collect::<CircList<_>>().rotate_left(len + 1)).is_err());
        assert!(catch(|| (0..len).collect::<CircList<_>>().rotate_right(len + 1)).is_err());
    }
}
