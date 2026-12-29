//! Runs the same code on [`avl_tree::AvlTree`] and [`std::collections::BTreeMap`],
//! and checks that both behave the same: results, contents, panics and drops.

// The point is to call everything, even where there is a simpler way.
#![allow(
    clippy::perf,
    clippy::style,
    clippy::complexity,
    clippy::reversed_empty_ranges,
    clippy::mutable_key_type,
    clippy::forget_non_drop
)]

use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

use avl_tree::AvlTree;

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
                use AvlTree as V;
                let mut $log = Vec::<String>::new();
                $body
                $log
            };
            let theirs = {
                use std::collections::BTreeMap as V;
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

/// A key that is equal to others with the same number, whatever the rest is.
/// It records when it is dropped.
#[derive(Clone, Debug)]
struct Key(u32, Tracked);

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for Key {}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

impl std::borrow::Borrow<u32> for Key {
    fn borrow(&self) -> &u32 {
        &self.0
    }
}

/// How often to repeat something.
const fn rounds(n: usize) -> usize {
    if cfg!(miri) { n / 100 } else { n }
}

/// Formats a panic message, which has the name of the type.
fn message<R: std::fmt::Debug>(result: Result<R, String>) -> String {
    format!("{result:?}").replace("in AvlTree", "in BTreeMap").replace("MapMap", "Map")
}

// ── Tests ───────────────────────────────────────────────────────────────────
differential! {
    fn random_operations(log) {
        let drops = Rc::new(RefCell::new(Vec::new()));
        let mut rng = Rng(7);
        let mut map: V<Key, Tracked> = V::new();
        let mut next = 0;
        let mut new = || {
            next += 1;
            Tracked(next, drops.clone())
        };
        for round in 0..rounds(24_000) {
            // Grow and shrink over time.
            let range = [8, 40, 400, 60][round / 500 % 4];
            let k = rng.below(range) as u32;
            let entry = match rng.below(30) {
                0..9 => format!("insert {:?}", map.insert(Key(k, new()), new()).map(|v| v.0)),
                9..13 => format!("remove {:?}", map.remove(&k).map(|v| v.0)),
                13 => format!(
                    "remove_entry {:?}",
                    map.remove_entry(&k).map(|(k, v)| (k.0, k.1.0, v.0))
                ),
                14 => format!("get {:?} {}", map.get(&k).map(|v| v.0), map.contains_key(&k)),
                15 => format!(
                    "get_key_value {:?}",
                    map.get_key_value(&k).map(|(k, v)| (k.1.0, v.0))
                ),
                16 => {
                    if let Some(v) = map.get_mut(&k) {
                        v.0 += 1;
                    }
                    "get_mut".into()
                }
                17 => format!("or_insert {}", map.entry(Key(k, new())).or_insert(new()).0),
                18 => format!(
                    "and_modify {}",
                    map.entry(Key(k, new())).and_modify(|v| v.0 += 5).or_insert_with(&mut new).0
                ),
                19 => {
                    let e = map.entry(Key(k, new())).insert_entry(new());
                    let text = format!("insert_entry {} {}", e.key().1.0, e.get().0);
                    if k % 2 == 0 { format!("{text} {}", e.remove().0) } else { text }
                }
                20 if k < 4 => {
                    map.retain(|k, v| {
                        v.0 += 1;
                        k.0 % 5 != 0
                    });
                    "retain".into()
                }
                21 if k < 6 => {
                    let mut iter =
                        map.extract_if(Key(k * 3, new())..Key(k * 9, new()), |k, _| k.0 % 4 != 1);
                    let size = iter.size_hint();
                    let taken: Vec<_> =
                        iter.by_ref().take(20).map(|(k, v)| (k.0, k.1.0, v.0)).collect();
                    format!("extract_if {size:?} {taken:?} {iter:?}")
                }
                22 if k == 0 => {
                    map.clear();
                    "clear".into()
                }
                23 => match k % 4 {
                    0 => format!("{:?}", map.pop_first().map(|(k, v)| (k.0, k.1.0, v.0))),
                    1 => format!("{:?}", map.pop_last().map(|(k, v)| (k.0, k.1.0, v.0))),
                    2 => format!("{:?}", map.first_entry().map(|e| e.remove().0)),
                    _ => format!("{:?}", map.last_entry().map(|mut e| e.insert(new()).0)),
                },
                24 => format!(
                    "{:?} {:?}",
                    map.first_key_value().map(|(k, v)| (k.0, v.0)),
                    map.last_key_value().map(|(k, v)| (k.0, v.0))
                ),
                25 | 26 => {
                    let end = k + rng.below(range) as u32;
                    let mut range = map.range(k..end);
                    let front: Vec<u32> = range.by_ref().take(7).map(|(k, _)| k.0).collect();
                    let back: Vec<u32> = range.rev().map(|(_, v)| v.0).collect();
                    format!("range {front:?} {back:?}")
                }
                27 => {
                    for (k, v) in map.range_mut(..=k).rev().step_by(2) {
                        v.0 += k.0;
                    }
                    "range_mut".into()
                }
                28 if k < 5 => {
                    let mut other = map.split_off(&(k * range as u32 / 5));
                    let text = format!("split_off {} {}", map.len(), other.len());
                    if k == 0 {
                        map = other;
                    } else if k < 3 {
                        other.insert(Key(k, new()), new());
                        map.append(&mut other);
                        assert!(other.is_empty());
                    }
                    text
                }
                29 if k < 5 => {
                    let count = rng.below(range);
                    let mut other: V<Key, Tracked> =
                        (0..count).map(|_| (Key(rng.below(range) as u32, new()), new())).collect();
                    let text = format!("append {}", other.len());
                    map.append(&mut other);
                    text
                }
                _ => "nothing".into(),
            };
            let mut dropped = std::mem::take(&mut *drops.borrow_mut());
            // The order in which values are dropped isn't specified.
            dropped.sort();
            log.push(format!("{round} {entry} {} {dropped:?}", map.len()));
            if round % 50 == 0 {
                let all: Vec<_> = map.iter().map(|(k, v)| (k.0, k.1.0, v.0)).collect();
                log.push(format!("{all:?}"));
                assert!(map.keys().all(|k| map.get(&k.0).is_some()));
                assert!(map.iter().rev().map(|(k, _)| k.0).eq(all.iter().rev().map(|k| k.0)));
                assert_eq!(map.values().fold(0, |n, _| n + 1), map.len());
                let mut iter = map.iter();
                let mut meeting = Vec::new();
                while let Some((k, _)) = iter.next() {
                    meeting.push(k.0);
                    meeting.extend(iter.next_back().map(|(k, _)| k.0));
                }
                log.push(format!("{meeting:?}"));
            }
        }
        let mut rest = map.into_iter();
        log.push(format!("{} {}", rest.next().is_some(), rest.next_back().is_some()));
        drop(rest);
        let mut dropped = std::mem::take(&mut *drops.borrow_mut());
        dropped.sort();
        log.push(format!("{dropped:?}"));
        assert_eq!(Rc::strong_count(&drops), 1);
    }
}

/// Runs operations on simple keys, which can be searched in another way.
macro_rules! simple_keys {
    ($log:ident, $key:ty, $new:expr) => {{
        let mut rng = Rng(11);
        let mut map: V<$key, u32> = V::new();
        for round in 0..rounds(30_000) {
            let range = [6, 100, 3000, 30][round / 1000 % 4];
            let mut key = || -> $key { $new(rng.below(range)) };
            let (k, other) = (key(), key());
            let entry = match rng.below(12) {
                0..5 => format!("{:?}", map.insert(k, round as u32)),
                5..8 => format!("{:?}", map.remove(&k)),
                8 => format!("{:?} {:?}", map.get(&k), map.get_key_value(&other)),
                9 => format!("{:?}", map.range::<$key, _>(&k..).take(5).collect::<Vec<_>>()),
                10 => {
                    format!("{:?}", map.range::<$key, _>(..=&k).rev().take(5).collect::<Vec<_>>())
                }
                _ => {
                    let bounds = (std::ops::Bound::Excluded(&k), std::ops::Bound::Unbounded);
                    let mut range = map.range::<$key, _>(bounds);
                    format!("{:?} {:?}", range.next(), range.next_back())
                }
            };
            $log.push(format!("{round} {entry} {}", map.len()));
        }
        $log.push(format!("{map:?}"));
    }};
}

differential! {
    fn integer_keys(log) { simple_keys!(log, u64, |n| n as u64) }
}

differential! {
    fn signed_byte_keys(log) { simple_keys!(log, i8, |n| (n % 256) as u8 as i8) }
}

differential! {
    fn tuple_keys(log) { simple_keys!(log, (u8, u16), |n| ((n % 3) as u8, n as u16)) }
}

differential! {
    fn string_keys(log) { simple_keys!(log, String, |n: usize| n.to_string()) }
}

differential! {
    fn large_keys(log) { simple_keys!(log, [usize; 40], |n| [n / 2; 40]) }
}

differential! {
    fn orders_of_insertion(log) {
        const N: u32 = if cfg!(miri) { 300 } else { 5000 };
        let mut up = V::new();
        let mut down = V::new();
        let mut inward = V::new();
        for i in 0..N {
            up.insert(i, i);
            down.insert(N - 1 - i, N - 1 - i);
            let k = if i % 2 == 0 { i / 2 } else { N - 1 - i / 2 };
            inward.insert(k, k);
        }
        assert_eq!(up, down);
        assert_eq!(up, inward);
        log.push(format!("{up:?}"));
        for i in 0..N {
            assert_eq!(up.pop_first(), Some((i, i)));
            assert_eq!(down.pop_last(), Some((N - 1 - i, N - 1 - i)));
            assert_eq!(inward.remove(&(i * 7 % N)).is_some(), i < N);
            assert_eq!(up.len(), down.len());
        }
        log.push(format!("{up:?} {down:?} {inward:?}"));
    }
}

differential! {
    fn traits_and_formatting(log) {
        let one = V::from([(2, "b"), (1, "a"), (2, "c")]);
        log.push(format!("{one:?} {one:#?} {:?} {:?}", one.iter(), one.keys()));
        log.push(format!("{:?} {:?}", one.values(), one.clone().into_iter()));
        log.push(format!("{:?} {:?}", one.clone().into_keys(), one.clone().into_values()));
        log.push(format!("{:?}", one.range(1..2)));
        let mut two = one.clone();
        log.push(format!("{:?}", two.iter_mut()));
        log.push(format!("{:?}", two.values_mut()));
        log.push(format!("{:?}", two.range_mut(2..)));
        log.push(format!("{:?}", two.entry(1)));
        log.push(format!("{:?}", two.entry(7)));
        log.push(format!("{:?}", two.extract_if(.., |_, _| true)));
        log.push(format!("{:?}", two.extract_if(5.., |_, _| true)));
        log.push(format!("{:?} {:?}", one.iter().min(), one.keys().max()));
        log.push(format!("{:?} {:?}", one.iter().last(), one.values().rev().last()));
        log.push(format!("{} {:?} {:?}", two == one, two.cmp(&one), one.partial_cmp(&V::new())));
        *two.get_mut(&1).unwrap() = "z";
        log.push(format!("{} {:?} {}", two == one, two.cmp(&one), two < one));
        log.push(message(catch(|| one[&5])));
        log.push(one[&1].to_string());
        let mut b: V<u32, u32> = V::new();
        b.extend(&V::from([(5, 6), (3, 4)]));
        b.extend([(3, 3)]);
        for (_, v) in &mut b {
            *v += 1;
        }
        b.values_mut().for_each(|v| *v += 1);
        log.push(format!("{}", b.entry(9).or_insert_with_key(|k| k * 2)));
        log.push(format!("{}", b.entry(1).or_default()));
        log.push(format!("{:?}", b.into_iter().rev().collect::<Vec<_>>()));
        fn hash<T: std::hash::Hash>(value: &T) -> u64 {
            use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
            BuildHasherDefault::<DefaultHasher>::default().hash_one(value)
        }
        log.push(format!("{} {}", hash(&one), hash(&V::<u8, u8>::new())));
        fn empty<I: Default + DoubleEndedIterator>() -> String {
            let mut iter = I::default();
            let ends = (iter.next().is_some(), iter.next_back().is_some());
            format!("{ends:?} {}", iter.count())
        }
        log.push(empty::<<V<u8, u8> as IntoIterator>::IntoIter>());
        log.push(empty::<<&V<u8, u8> as IntoIterator>::IntoIter>());
        log.push(empty::<<&mut V<u8, u8> as IntoIterator>::IntoIter>());
        use std::ops::Bound::{Included, Unbounded};
        const EMPTY: V<String, String> = V::new();
        log.push(format!("{:?} {:?}", EMPTY.first_key_value(), EMPTY.get("a")));
        log.push(format!("{:?}", EMPTY.range::<str, _>((Included("a"), Unbounded)).next_back()));
    }
}

differential! {
    fn ranges(log) {
        use std::ops::Bound::{Excluded, Included, Unbounded};
        // `BTreeMap` doesn't panic for any range if it was never used, although
        // it is documented to.
        for n in [1, 2, if cfg!(miri) { 9 } else { 30 }] {
            let mut map: V<i32, i32> = (0..n).map(|i| (i * 2, i)).collect();
            let bounds = |k| [Included(k), Excluded(k), Unbounded];
            for start in [-1, 0, 1, 2, 3, 29, 58, 59].into_iter().flat_map(bounds) {
                for end in [-1, 0, 1, 2, 4, 30, 58, 60].into_iter().flat_map(bounds) {
                    let range = (start, end);
                    let forward = catch(|| map.range(range).map(|(k, _)| *k).collect::<Vec<_>>());
                    let back = catch(|| map.range_mut(range).rev().map(|(k, _)| *k).collect::<Vec<_>>());
                    let extracted = map.clone().extract_if(range, |k, _| k % 4 == 0).count();
                    log.push(format!("{range:?} {} {} {extracted}", message(forward), message(back)));
                }
            }
        }
    }
}

differential! {
    fn zero_sized_and_overaligned(log) {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        #[repr(align(64))]
        struct Aligned(u8);
        let mut unit = V::new();
        log.push(format!("{:?} {:?} {:?}", unit.insert((), ()), unit.insert((), ()), unit.clone()));
        log.push(format!("{:?} {:?}", unit.remove(&()), unit));
        unit.insert((), ());
        unit.retain(|_, _| false);
        log.push(format!("{}", unit.len()));
        let mut aligned: V<Aligned, u8> = (0..50).map(|i| (Aligned(i), i)).collect();
        aligned.retain(|k, _| k.0 % 2 == 0);
        aligned.insert(Aligned(3), 3);
        assert!(aligned.keys().all(|k| (&raw const *k).addr() % 64 == 0));
        let mut values: V<u8, Aligned> = (0..50).map(|i| (i, Aligned(i))).collect();
        values.insert(60, Aligned(3));
        assert!(values.values().all(|k| (&raw const *k).addr() % 64 == 0));
        log.push(format!("{aligned:?} {values:?}"));
    }
}

/// Keys without a consistent order may give any result, but nothing invalid.
#[test]
fn inconsistent_order() {
    use std::{cell::Cell, cmp::Ordering};

    thread_local!(static STATE: Cell<u64> = const { Cell::new(1) });

    /// Whatever it is compared to, the result is random.
    macro_rules! chaotic {
        ($name:ident, $inner:ty) => {
            #[derive(Clone, Debug)]
            #[allow(dead_code)]
            struct $name($inner);

            impl PartialEq for $name {
                fn eq(&self, other: &Self) -> bool {
                    self.cmp(other).is_eq()
                }
            }

            impl Eq for $name {}

            impl PartialOrd for $name {
                fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                    Some(self.cmp(other))
                }
            }

            impl Ord for $name {
                fn cmp(&self, _: &Self) -> Ordering {
                    let mut rng = Rng(STATE.get());
                    let result = rng.below(9).cmp(&4);
                    STATE.set(rng.0);
                    result
                }
            }
        };
    }

    chaotic!(Cheap, u32);
    chaotic!(Expensive, Box<u32>);

    macro_rules! run {
        ($key:ident, $new:expr) => {
            let mut map = AvlTree::new();
            let mut rng = Rng(5);
            for i in 0..rounds(20_000) as u32 {
                match rng.below(12) {
                    0..6 => drop(map.insert($new(i), Box::new(i))),
                    6 | 7 => drop(map.remove(&$new(i))),
                    8 => {
                        let mut range = map.range_mut($new(0)..);
                        let some: Vec<_> = range.by_ref().take(5).collect();
                        let others: Vec<_> = range.rev().take(5).collect();
                        some.into_iter().chain(others).for_each(|(_, v)| **v += 1);
                    }
                    9 => {
                        let _ = catch(|| {
                            let mut range = map.range_mut($new(0)..=$new(1));
                            let mut all = Vec::new();
                            while let Some(front) = range.next() {
                                all.push(front);
                                all.extend(range.next_back());
                            }
                            all.into_iter().for_each(|(_, v)| **v += 1);
                        });
                    }
                    10 => {
                        let _ = map.extract_if($new(0).., |_, _| true).take(3).count();
                    }
                    _ if rng.below(10) == 0 => {
                        let mut other = map.split_off(&$new(0));
                        assert_eq!(other.iter().count(), other.len());
                        map.append(&mut other);
                    }
                    _ => {}
                }
                assert_eq!(map.iter().count(), map.len());
            }
        };
    }
    run!(Cheap, |i| Cheap(i));
    run!(Expensive, |i| Expensive(Box::new(i)));
}

/// A panic in a comparison, `clone`, closure or destructor must leave the map
/// in a valid state.
#[test]
fn panics() {
    use std::cell::Cell;

    thread_local!(static FUSE: Cell<i32> = const { Cell::new(-1) });

    fn burn() {
        FUSE.set(FUSE.get() - 1);
        if FUSE.get() == 0 {
            panic!("burnt");
        }
    }

    #[derive(PartialEq, Eq)]
    struct Fused(Box<u32>);

    impl Clone for Fused {
        fn clone(&self) -> Self {
            burn();
            Self(self.0.clone())
        }
    }

    impl Drop for Fused {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                burn();
            }
        }
    }

    impl PartialOrd for Fused {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }

    impl Ord for Fused {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            burn();
            self.0.cmp(&other.0)
        }
    }

    let new = |i| Fused(Box::new(i));
    for fuse in 1..if cfg!(miri) { 14 } else { 400 } {
        for action in 0..9 {
            FUSE.set(-1);
            let mut map: AvlTree<Fused, Fused> = (0..70).map(|i| (new(i * 2), new(i))).collect();
            let mut other: AvlTree<Fused, Fused> = (0..40).map(|i| (new(i * 3), new(i))).collect();
            let key = new(33);
            FUSE.set(fuse);
            let _ = catch(|| match action {
                0 => drop(map.clone()),
                1 => map.clear(),
                2 => map.retain(|k, _| *k.0 % 4 == 0),
                3 => drop(map.extract_if(.., |k, _| *k.0 % 4 == 0).collect::<Vec<_>>()),
                4 => map.append(&mut other),
                5 => drop(map.split_off(&key)),
                6 => (0..30).for_each(|i| drop(map.insert(new(i * 5), new(i)))),
                7 => (0..30).for_each(|i| drop(map.remove(&new(i * 5)))),
                _ => drop(std::mem::take(&mut map).into_iter().nth(5)),
            });
            FUSE.set(-1);
            assert_eq!(map.iter().count(), map.len());
            assert!(map.keys().is_sorted());
            assert!(map.keys().all(|k| map.contains_key(k)));
            map.insert(new(1000), new(1000));
            assert_eq!(*map[&new(1000)].0, 1000);
        }
    }
}

#[test]
fn leaked_iterators() {
    let mut map: AvlTree<u32, u32> = (0..50).map(|i| (i, i)).collect();
    let mut iter = map.extract_if(.., |k, _| k % 2 == 0);
    iter.next();
    std::mem::forget(iter);
    assert_eq!(map.len(), 49);
    assert_eq!(map.iter().count(), 49);
}

#[test]
fn variance_and_auto_traits() {
    fn shorten<'a>(map: AvlTree<&'static str, &'static str>) -> AvlTree<&'a str, &'a str> {
        map
    }
    fn assert_auto<T: Send + Sync + std::panic::UnwindSafe + Unpin>(_: &T) {}
    let map = shorten(AvlTree::from([("a", "b")]));
    assert_auto(&map);
    assert_auto(&map.iter());
    assert_auto(&map.range("a"..));
    assert_auto(&map.into_iter());
}
