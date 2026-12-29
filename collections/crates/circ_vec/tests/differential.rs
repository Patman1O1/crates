//! Runs the same code on [`circ_vec::CircVec`] and [`std::collections::VecDeque`],
//! and checks that both behave the same: results, contents, panics and drops.

// The point is to call everything, even where there is a simpler way.
#![allow(clippy::perf, clippy::style, clippy::complexity, clippy::reversed_empty_ranges)]

use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

use circ_vec::CircVec;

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
                use CircVec as V;
                let mut $log = Vec::<String>::new();
                $body
                $log
            };
            let theirs = {
                use std::collections::VecDeque as V;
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
        let mut v = V::new();
        for _ in 0..rounds {
            let len = v.len();
            let at = rng.below(len + 2);
            let (a, b) = (rng.below(len + 2), rng.below(len + 2));
            let k = rng.below(5) as u32 + 2;
            let result = match rng.below(36) {
                0..=2 => { v.push_back(new()); String::new() }
                3..=5 => { v.push_front(new()); String::new() }
                6 => format!("{:?}", v.pop_front().map(|t| t.0)),
                7 => format!("{:?}", v.pop_back().map(|t| t.0)),
                8 | 9 => { let x = new(); format!("{:?}", catch(|| v.insert(at, x))) }
                10 | 11 => format!("{:?}", v.remove(at).map(|t| t.0)),
                12 => format!("{:?}", v.swap_remove_front(at).map(|t| t.0)),
                13 => format!("{:?}", v.swap_remove_back(at).map(|t| t.0)),
                14 => { v.truncate(at); String::new() }
                15 => { v.retain_back(at); String::new() }
                16 => { v.retain(|t| t.0 % k != 0); String::new() }
                17 | 18 => format!("{:?}", catch(|| v.drain(a..b).map(|t| t.0).collect::<Vec<_>>()).is_err()),
                19 => format!("{:?}", catch(|| v.drain(..at).next_back().map(|t| t.0)).ok()),
                20 | 21 => format!("{:?}", catch(|| v.rotate_left(at)).is_ok()),
                22 | 23 => format!("{:?}", catch(|| v.rotate_right(at)).is_ok()),
                24 => format!("{:?}", catch(|| {
                    let mut other = v.split_off(at);
                    v.append(&mut other);
                    other.len()
                })),
                25 => { v.extend((0..k * 3).map(|_| new())); String::new() }
                26 => { v.extend((0..k * 3).map(|_| new()).filter(|t| t.0 % 3 != 0)); String::new() }
                27 => { v.resize(at, new()); String::new() }
                28 => { let mut w = v.clone(); w.clone_from(&v); v = w; String::new() }
                29 => { v.shrink_to(at + k as usize); String::new() }
                30 => { v.shrink_to_fit(); String::new() }
                31 => format!("{:?}", v.make_contiguous().iter().map(|t| t.0).collect::<Vec<_>>()),
                32 => format!("{:?}", catch(|| v.range(a..b).map(|t| t.0).collect::<Vec<_>>()).ok()),
                33 => { let w = Vec::from(std::mem::take(&mut v)); v = V::from(w); String::new() }
                34 => format!("{:?}", catch(|| { v.swap(a, b); })),
                _ => { v.reserve(at); String::new() }
            };
            if v.len() > 60 { v.clear(); }
            let forwards: Vec<_> = v.iter().map(|t| t.0).collect();
            let mut backwards: Vec<_> = v.iter_mut().rev().map(|t| t.0).collect();
            backwards.reverse();
            assert_eq!(forwards, backwards);
            assert!((0..v.len()).all(|i| v[i].0 == forwards[i]) && v.get(v.len()).is_none());
            // The order of drops within one call isn't specified.
            drops.borrow_mut().sort();
            log.push(format!("{result} {forwards:?} {:?}", drops.borrow()));
            drops.borrow_mut().clear();
        }
        let mut iter = v.into_iter();
        iter.next();
        iter.next_back();
        iter.nth(3);
        log.push(format!("{} {:?}", iter.len(), drops.borrow()));
        log.push(format!("{} {:?}", iter.clone().fold(0, |a, t| a + t.0), drops.borrow()));
    }
}

differential! {
    fn panics_in_callbacks(log) {
        let drops = Rc::new(RefCell::new(Vec::new()));
        for stop in 0..8 {
            let make = || {
                let mut v = (4..8).map(|i| Tracked(i, drops.clone())).collect::<V<_>>();
                for i in (0..4).rev() { v.push_front(Tracked(i, drops.clone())); }
                v
            };
            let mut v = make();
            let r = catch(|| v.retain(|t| { assert!(t.0 != stop, "stop"); true }));
            log.push(format!("{r:?} {:?} {:?}", v.iter().map(|t| t.0).collect::<Vec<_>>(), drops.borrow()));
            let mut v = make();
            let r = catch(|| v.extend((0..8).map(|i| { assert!(i != stop, "stop"); Tracked(i, drops.clone()) })));
            log.push(format!("{r:?} {:?} {:?}", v.iter().map(|t| t.0).collect::<Vec<_>>(), drops.borrow()));
            let v = make();
            let r = catch(|| v.into_iter().for_each(|t| assert!(t.0 != stop, "stop")));
            log.push(format!("{r:?} {:?}", drops.borrow().len()));
        }
    }
}

differential! {
    fn zero_sized_values(log) {
        let mut v = V::new();
        for _ in 0..10 { v.push_back(()); v.push_front(()); }
        v.pop_front(); v.pop_back(); v.pop_front();
        v.insert(3, ());
        v.remove(0);
        v.retain(|()| true);
        v.extend([(); 5]);
        v.rotate_left(3); v.rotate_right(4);
        v.make_contiguous();
        log.push(format!("{} {:?}", v.len(), v.capacity()));
        log.push(v.drain(2..4).count().to_string());
        v.resize(25, ());
        log.push(format!("{} {}", v.iter().count(), v.iter_mut().rev().count()));
        let w = v.split_off(5);
        v.extend(w.iter());
        v.append(&mut w.clone());
        let mut iter = v.into_iter();
        log.push(format!("{:?} {:?} {:?}", iter.next(), iter.next_back(), iter.nth(4)));
        log.push(format!("{:?} {}", iter.size_hint(), iter.count()));
        log.push(format!("{}", Vec::from(w).len()));
    }
}

differential! {
    fn traits(log) {
        use std::{collections::HashSet, io::{BufRead, Read, Write}};

        let mut v = V::from([1, 2]);
        v.push_front(3);
        log.push(format!("{v:?} {:?} {:?}", v.iter().max(), V::<i32>::default()));
        log.push(format!("{:?} {:?}", v.cmp(&V::from([3, 1])), v.partial_cmp(&V::from([3, 1, 2, 0]))));
        assert!(v == [3, 1, 2] && v == &[3, 1, 2] && v == &mut [3, 1, 2]);
        assert!(v == vec![3, 1, 2] && v == &[3, 1, 2][..] && v == &mut [3, 1, 2][..]);
        assert!(v != [3, 1] && v != [3, 1, 3] && v == V::from([3, 1, 2]));
        // Equal values must hash alike wherever they wrap around.
        assert!(HashSet::from([v.clone()]).contains(&V::from([3, 1, 2])));
        assert!(HashSet::from([V::from([3, 1, 2])]).contains(&v));

        v[0] = 9;
        for x in &mut v { *x += 1; }
        for x in &v { log.push(x.to_string()); }
        v.extend(&[7, 8]);
        log.push(format!("{v:?} {:?} {}", catch(|| v[5]), v.contains(&8)));
        log.push(format!("{:?} {:?}", v.front(), v.back()));
        *v.front_mut().unwrap() += 1;
        *v.back_mut().unwrap() += 1;
        *v.push_back_mut(5) += 1;
        *v.push_front_mut(5) += 1;
        *v.insert_mut(1, 7) += 1;
        log.push(format!("{:?} {:?}", v.pop_front_if(|x| *x > 100), v.pop_back_if(|x| *x == 6)));
        for x in v.range_mut(1..3) { *x = 0; }
        log.push(format!("{v:?} {:?}", v.iter().nth(4)));
        log.push(format!("{:?} {:?}", v.iter().rfold(0, |a, b| a * 2 + b), v.iter().next_back()));
        log.push(format!("{:?}", v.try_reserve(usize::MAX).unwrap_err().to_string()));
        log.push(format!("{:?}", v.try_reserve_exact(usize::MAX / 8).unwrap_err().to_string()));
        log.push(format!("{:?}", catch(|| v.reserve(usize::MAX)).is_err()));

        for split in 0..10 {
            let mut v = (split..10).map(|i| i * 2).collect::<V<_>>();
            for i in (0..split).rev() { v.push_front(i * 2); }
            for x in 0..21 {
                log.push(format!("{:?} {:?} {:?}", v.binary_search(&x), v.partition_point(|y| *y < x), v.binary_search_by_key(&(x + 1), |y| y + 1)));
            }
        }

        let mut bytes = V::new();
        write!(bytes, "{} {}\n{}", 1, "two", "three").unwrap();
        bytes.rotate_left(4);
        let mut buf = [0; 3];
        log.push(format!("{:?} {buf:?}", bytes.read_exact(&mut buf).is_ok()));
        let mut line = String::new();
        log.push(format!("{:?} {line}", bytes.read_line(&mut line).unwrap()));
        let mut rest = Vec::new();
        log.push(format!("{:?}", bytes.read_to_end(&mut rest).unwrap()));
        log.push(format!("{line} {rest:?} {:?} {}", bytes.read_exact(&mut buf).is_err(), bytes.len()));
    }
}

// ── What only this crate has ────────────────────────────────────────────────
#[test]
fn capacity_is_a_power_of_two() {
    let mut v = CircVec::from_iter(0..5);
    assert_eq!(v.capacity(), 8);
    v.reserve(4);
    assert_eq!(v.capacity(), 16);
    v.reserve_exact(12);
    assert_eq!(v.capacity(), 32);
    v.shrink_to(9);
    assert_eq!(v.capacity(), 16);
    v.shrink_to_fit();
    assert_eq!(v.capacity(), 8);
    let mut v = CircVec::from(Vec::with_capacity(5));
    assert_eq!(v.capacity(), 8);
    v.extend(0..100);
    assert!(v.iter().copied().eq(0..100));
}

#[test]
fn overwriting() {
    let mut v = CircVec::with_capacity(4);
    let old: Vec<_> = (0..6).map(|i| v.push_back_overwrite(i.to_string())).collect();
    assert_eq!(old, [None, None, None, None, Some("0".into()), Some("1".into())]);
    assert_eq!(v, ["2", "3", "4", "5"]);
    assert_eq!(v.push_front_overwrite("6".into()).as_deref(), Some("5"));
    assert_eq!(v, ["6", "2", "3", "4"]);
    assert_eq!(CircVec::new().push_back_overwrite(1), Some(1));
    assert_eq!(CircVec::new().push_front_overwrite(1), Some(1));
}

#[test]
fn leaked_drain_is_safe() {
    let mut v: CircVec<u32> = (0..9).collect();
    std::mem::forget(v.drain(3..5));
    assert_eq!(v, [0, 1, 2]);
}
