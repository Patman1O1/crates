//! Runs the same code on [`vec::Vec`] and [`std::vec::Vec`], and checks that
//! both behave the same: results, contents, panics and drops.

#![allow(clippy::op_ref, clippy::write_literal, clippy::reversed_empty_ranges)]

use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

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

/// Defines a test whose body runs with `V` and `v!` as either type. The body
/// evaluates to a list of strings that must be equal.
macro_rules! differential {
    ($(#[$attr:meta])* fn $name:ident($log:ident) $body:block) => {
        $(#[$attr])*
        #[test]
        fn $name() {
            let ours = {
                #[allow(unused_imports)]
                use vec::{Vec as V, vec as v};
                let mut $log = Vec::<String>::new();
                $body
                $log
            };
            let theirs = {
                #[allow(unused_imports)]
                use std::{vec as v, vec::Vec as V};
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
        let rounds = if cfg!(miri) { 80 } else { 20_000 };
        let drops = Rc::new(RefCell::new(Vec::new()));
        let mut rng = Rng(42);
        let mut next = 0;
        let mut new = || { next += 1; Tracked(next % 50, drops.clone()) };
        let mut v = V::new();
        for _ in 0..rounds {
            let len = v.len();
            let at = rng.below(len + 2);
            let (a, b) = (rng.below(len + 2), rng.below(len + 2));
            let k = rng.below(5) as u32 + 2;
            // Some of these are out of bounds, and must panic alike.
            let result = match rng.below(26) {
                0..=4 => { v.push(new()); String::new() }
                5 => format!("{:?}", v.pop().map(|t| t.0)),
                6 => { let x = new(); format!("{:?}", catch(|| v.insert(at, x))) }
                7 => format!("{:?}", catch(|| v.remove(at).0)),
                8 => format!("{:?}", catch(|| v.swap_remove(at).0)),
                9 => { v.truncate(at); String::new() }
                10 => { v.retain(|t| t.0 % k != 0); String::new() }
                11 => { v.dedup_by_key(|t| t.0 / k); String::new() }
                12 => { v.dedup(); String::new() }
                13 => format!("{:?}", catch(|| v.drain(a..b).map(|t| t.0).collect::<Vec<_>>())),
                14 => format!("{:?}", catch(|| v.drain(..at).next_back().map(|t| t.0))),
                15 => {
                    let values: Vec<_> = (0..k).map(|_| new()).collect();
                    format!("{:?}", catch(|| {
                        v.splice(a..b, values).map(|t| t.0).collect::<Vec<_>>()
                    }))
                }
                16 => {
                    // An iterator that doesn't know its length.
                    let mut values: Vec<_> = (0..k).map(|_| new()).collect();
                    let values = std::iter::from_fn(move || values.pop());
                    format!("{:?}", catch(|| v.splice(a..b, values).count()))
                }
                17 => format!("{:?}", catch(|| {
                    v.extract_if(a..b, |t| t.0 % k == 0).map(|t| t.0).collect::<Vec<_>>()
                })),
                18 => format!("{:?}", v.extract_if(.., |t| t.0 % k == 0).next().map(|t| t.0)),
                19 => format!("{:?}", catch(|| {
                    let mut other = v.split_off(at);
                    v.append(&mut other);
                    other.len()
                })),
                20 => { v.extend((0..k).map(|_| new())); String::new() }
                21 => { v.extend((0..k).map(|_| new()).filter(|t| t.0 % 3 != 0)); String::new() }
                22 => { v.resize(at, new()); String::new() }
                23 => format!("{:?}", catch(|| v.extend_from_within(a..b))),
                24 => { let mut w = v.clone(); w.clone_from(&v); v = w; String::new() }
                _ => format!("{:?}", v.pop_if(|t| t.0 % 2 == 0).map(|t| t.0)),
            };
            if v.len() > 60 { v.clear(); }
            log.push(format!("{result} {:?} {:?}", v.iter().map(|t| t.0).collect::<Vec<_>>(), drops.borrow()));
            drops.borrow_mut().clear();
        }
        let mut iter = v.into_iter();
        iter.next();
        iter.next_back();
        iter.nth(3);
        log.push(format!("{} {:?}", iter.len(), drops.borrow()));
        let copy = iter.clone();
        drop(iter);
        log.push(format!("{:?} {:?}", drops.borrow(), copy.as_slice().len()));
    }
}

differential! {
    fn panics_in_callbacks(log) {
        let drops = Rc::new(RefCell::new(Vec::new()));
        for stop in 0..8 {
            let make = || (0..8).map(|i| Tracked(i, drops.clone())).collect::<V<_>>();
            let mut v = make();
            let r = catch(|| v.retain(|t| { assert!(t.0 != stop, "stop"); t.0 % 2 == 0 }));
            log.push(format!("{r:?} {:?} {:?}", v.iter().map(|t| t.0).collect::<Vec<_>>(), drops.borrow()));
            let mut v = make();
            let r = catch(|| v.dedup_by(|a, _| { assert!(a.0 != stop, "stop"); a.0 % 3 != 0 }));
            log.push(format!("{r:?} {:?} {:?}", v.iter().map(|t| t.0).collect::<Vec<_>>(), drops.borrow()));
            let mut v = make();
            let r = catch(|| v.extend((0..8).map(|i| { assert!(i != stop, "stop"); Tracked(i, drops.clone()) })));
            log.push(format!("{r:?} {:?} {:?}", v.iter().map(|t| t.0).collect::<Vec<_>>(), drops.borrow()));
            let mut v = make();
            let r = catch(|| v.extract_if(.., |t| { assert!(t.0 != stop, "stop"); t.0 % 2 == 0 }).count());
            log.push(format!("{r:?} {:?} {:?}", v.iter().map(|t| t.0).collect::<Vec<_>>(), drops.borrow()));
            let mut v = make();
            let r = catch(|| v.resize_with(16, { let mut i = 0; let d = drops.clone(); move || { i += 1; assert!(i != stop, "stop"); Tracked(i, d.clone()) } }));
            log.push(format!("{r:?} {:?} {:?}", v.iter().map(|t| t.0).collect::<Vec<_>>(), drops.borrow()));
        }
    }
}

differential! {
    fn zero_sized_values(log) {
        let mut v = V::new();
        for _ in 0..10 { v.push(()); }
        v.insert(3, ());
        v.remove(0);
        v.swap_remove(1);
        v.retain(|()| true);
        v.extend([(); 5]);
        log.push(format!("{} {:?}", v.len(), v.capacity()));
        log.push(v.drain(2..4).count().to_string());
        log.push(format!("{:?}", v.extract_if(.., |_| true).take(3).count()));
        v.resize(20, ());
        let mut iter = v.into_iter();
        log.push(format!("{:?} {:?} {:?}", iter.next(), iter.next_back(), iter.nth(4)));
        log.push(format!("{:?} {}", iter.size_hint(), iter.count()));
        log.push(format!("{:?}", v![[(); 3]; 4].into_flattened().len()));
        log.push(format!("{:?}", v![[0u8; 0]; 4].into_flattened().len()));
    }
}

differential! {
    fn capacities(log) {
        let mut v = V::<u64>::new();
        let mut seen = Vec::new();
        for i in 0..100 { v.push(i); seen.push(v.capacity()); }
        log.push(format!("{seen:?}"));
        v.shrink_to(150); log.push(v.capacity().to_string());
        v.shrink_to(110); log.push(v.capacity().to_string());
        v.shrink_to_fit(); log.push(v.capacity().to_string());
        v.reserve(1); log.push(v.capacity().to_string());
        v.reserve_exact(120); log.push(v.capacity().to_string());
        log.push(format!("{}", v.try_reserve(usize::MAX).unwrap_err()));
        log.push(format!("{}", v.try_reserve_exact(usize::MAX / 16).unwrap_err()));
        log.push(format!("{:?}", catch(|| v.reserve(usize::MAX))));
        log.push(format!("{:?}", v.spare_capacity_mut().len()));
        v.clear(); v.shrink_to_fit(); log.push(v.capacity().to_string());
        log.push(format!("{} {}", V::<u8>::from_iter([1]).capacity() > 0, V::<[u8; 2000]>::new().capacity()));
        log.push(format!("{:?}", v.into_boxed_slice()));
    }
}

differential! {
    fn traits(log) {
        use std::{borrow::Cow, collections::{BinaryHeap, HashSet}, io::Write, rc::Rc, sync::Arc};

        let v = v![3, 1, 2];
        log.push(format!("{v:?} {:?} {:?}", v.iter().max(), V::<i32>::default()));
        log.push(format!("{:?} {:?}", v.cmp(&v![3, 1]), v.partial_cmp(&v![3, 1, 2, 0])));
        assert!(v == [3, 1, 2] && v == &[3, 1, 2] && v == [3, 1, 2][..] && v == &[3, 1, 2][..]);
        assert!(v == &mut [3, 1, 2][..] && &[3, 1, 2][..] == v && [3, 1, 2][..] == v);
        assert!(v == Cow::Borrowed(&[3, 1, 2][..]) && Cow::Borrowed(&[3, 1, 2][..]) == v);
        assert!(v != v![3, 1] && v == v.clone());
        assert_eq!(v[1..], [1, 2]);
        assert_eq!(HashSet::from([v.clone()]).get(&[3, 1, 2][..]), Some(&v));

        let mut w = v.clone();
        w[0] = 9;
        w.sort();
        for x in &mut w { *x += 1; }
        for x in &w { log.push(x.to_string()); }
        w.extend(&[7, 8]);
        log.push(format!("{w:?} {:?}", catch(|| v[3])));

        log.push(format!("{:?}", <[i32; 3]>::try_from(v.clone())));
        log.push(format!("{:?}", <[i32; 2]>::try_from(v.clone())));
        log.push(format!("{:?}", <Box<[i32; 3]>>::try_from(v.clone())));
        log.push(format!("{:?}", <Box<[i32; 4]>>::try_from(v.clone())));
        log.push(format!("{:?}", Rc::<[i32]>::from(v.clone())));
        log.push(format!("{:?}", Arc::<[i32]>::from(v.clone())));
        log.push(format!("{:?}", Cow::from(v.clone())));
        log.push(format!("{:?}", Cow::from(&v)));
        log.push(format!("{:?}", V::from(Cow::Borrowed(&[1, 2][..]))));
        log.push(format!("{:?}", V::from(BinaryHeap::from(v.clone())).len()));
        log.push(format!("{:?}", V::from(vec![1, 2].into_boxed_slice())));
        log.push(format!("{:?} {:?}", V::from("ab"), V::from(String::from("cd"))));
        log.push(format!("{:?}", V::from(c"ef".to_owned())));
        log.push(format!("{:?} {:?}", V::from(&mut [1, 2]), V::from(&mut [1, 2][..])));
        log.push(format!("{:?}", V::from_fn(4, |i| i * i)));

        let mut bytes = V::new();
        write!(bytes, "{} {}", 1, "two").unwrap();
        bytes.flush().unwrap();
        log.push(format!("{bytes:?}"));

        let mut w = v.clone();
        *w.push_mut(5) += 1;
        *w.insert_mut(1, 7) += 1;
        log.push(format!("{w:?}"));
        log.push(format!("{:?}", w.drain(1..)));
        log.push(format!("{:?}", v.clone().into_iter()));
        let leaked = v.leak();
        log.push(format!("{leaked:?}"));
        // SAFETY: `leaked` has exactly the capacity of the vector it was.
        drop(unsafe { V::from_raw_parts(leaked.as_mut_ptr(), 3, 3) });
    }
}

// ── What only this crate has ────────────────────────────────────────────────
#[test]
fn conversion_keeps_the_allocation() {
    let theirs = vec![1, 2, 3];
    let ptr = theirs.as_ptr();
    let ours = vec::Vec::from(theirs);
    assert_eq!(ours.as_ptr(), ptr);
    let theirs = std::vec::Vec::from(ours);
    assert_eq!(theirs.as_ptr(), ptr);
}

#[test]
fn custom_allocator() {
    use std::alloc::System;

    let mut v = vec::Vec::with_capacity_in(2, System);
    v.extend(0..100);
    assert_eq!(v.drain(10..).count(), 90);
    let w = v.split_off(5);
    let (ptr, len, cap, alloc) = w.into_raw_parts_with_allocator();
    // SAFETY: the parts were just taken apart.
    let w = unsafe { vec::Vec::from_raw_parts_in(ptr, len, cap, alloc) };
    let boxed: Box<[i32], System> = w.into_boxed_slice();
    assert_eq!(vec::Vec::from(boxed), [5, 6, 7, 8, 9]);
}

#[test]
fn leaked_iterators_are_safe() {
    let mut v: vec::Vec<u32> = (0..9).collect();
    std::mem::forget(v.drain(3..5));
    assert_eq!(v, [0, 1, 2]);
    std::mem::forget(v.extract_if(.., |_| true));
    assert!(v.is_empty());
}
