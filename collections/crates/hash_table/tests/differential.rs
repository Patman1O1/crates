//! Runs the same code on [`hash_table::HashTable`] and [`std::collections::HashMap`],
//! and checks that both behave the same: results, contents, panics and drops.

// The point is to call everything, even where there is a simpler way.
#![allow(
    clippy::mutable_key_type,
    clippy::perf,
    clippy::style,
    clippy::complexity,
    clippy::reversed_empty_ranges
)]

use std::{
    cell::RefCell,
    hash::{BuildHasher, BuildHasherDefault, Hash, Hasher},
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

use hash_table::HashTable;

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
                use HashTable as V;
                let mut $log = Vec::<String>::new();
                $body
                $log
            };
            let theirs = {
                use std::collections::HashMap as V;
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
#[derive(Debug)]
struct Key(u32, Tracked);

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for Key {}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl std::borrow::Borrow<u32> for Key {
    fn borrow(&self) -> &u32 {
        &self.0
    }
}

/// A hasher that keeps `KEPT` bits of a number at `SHIFT`, so that there are
/// many collisions of indices, of tags or of both.
#[derive(Default)]
struct Weak<const KEPT: u64, const SHIFT: u32>(u64);

impl<const KEPT: u64, const SHIFT: u32> Hasher for Weak<KEPT, SHIFT> {
    fn finish(&self) -> u64 {
        (self.0 & KEPT) << SHIFT
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = self.0.wrapping_mul(31) + u64::from(byte);
        }
    }

    fn write_u32(&mut self, i: u32) {
        self.0 = u64::from(i);
    }
}

type Random = std::hash::RandomState;
type Constant = BuildHasherDefault<Weak<0, 0>>;
type Dense = BuildHasherDefault<Weak<0xffff_ffff, 0>>;
type FewIndices = BuildHasherDefault<Weak<3, 0>>;
type TagsOnly = BuildHasherDefault<Weak<0x7f, 57>>;

fn sorted<T: Ord>(iter: impl Iterator<Item = T>) -> Vec<T> {
    let mut items: Vec<T> = iter.collect();
    items.sort();
    items
}

// ── Tests ───────────────────────────────────────────────────────────────────
macro_rules! random_ops {
    ($log:ident, $hasher:ty, $rounds:expr) => {{
        const ROUNDS: usize = if cfg!(miri) { $rounds / 60 } else { $rounds };
        let drops = Rc::new(RefCell::new(Vec::new()));
        let mut rng = Rng(7);
        let mut map: V<Key, Tracked, $hasher> = V::default();
        let mut next = 0;
        let mut new = || {
            next += 1;
            Tracked(next, drops.clone())
        };
        for round in 0..ROUNDS {
            // Grow and shrink over time.
            let range = [8, 40, 300, 60][round / 500 % 4];
            let k = rng.below(range) as u32;
            let entry = match rng.below(24) {
                0..6 => format!("insert {:?}", map.insert(Key(k, new()), new()).map(|v| v.0)),
                6..10 => format!("remove {:?}", map.remove(&k).map(|v| v.0)),
                10 => format!(
                    "remove_entry {:?}",
                    map.remove_entry(&k).map(|(k, v)| (k.0, k.1.0, v.0))
                ),
                11 => format!("get {:?} {}", map.get(&k).map(|v| v.0), map.contains_key(&k)),
                12 => {
                    format!("get_key_value {:?}", map.get_key_value(&k).map(|(k, v)| (k.1.0, v.0)))
                }
                13 => {
                    if let Some(v) = map.get_mut(&k) {
                        v.0 += 1;
                    }
                    "get_mut".into()
                }
                14 => format!("or_insert {}", map.entry(Key(k, new())).or_insert(new()).0),
                15 => format!(
                    "and_modify {}",
                    map.entry(Key(k, new())).and_modify(|v| v.0 += 5).or_insert_with(&mut new).0
                ),
                16 => {
                    let e = map.entry(Key(k, new()));
                    let key = e.key().0;
                    format!("entry {key} {}", e.or_insert(new()).0)
                }
                17 => {
                    let e = map.entry(Key(k, new())).insert_entry(new());
                    let text = format!("insert_entry {} {}", e.key().1.0, e.get().0);
                    if k % 2 == 0 { format!("{text} {}", e.remove().0) } else { text }
                }
                18 if k < 4 => {
                    map.retain(|k, v| {
                        v.0 += 1;
                        k.0 % 3 != 0
                    });
                    "retain".into()
                }
                19 if k < 4 => {
                    let mut iter = map.extract_if(|k, _| k.0 % 4 == 1);
                    let n = iter.size_hint();
                    let taken = iter.by_ref().map(|(k, v)| (k.0, k.1.0, v.0));
                    format!("extract_if {n:?} {:?}", sorted(taken))
                }
                20 if k < 2 => {
                    map.clear();
                    "clear".into()
                }
                21 if k < 2 => {
                    let mut drain = map.drain();
                    let some = drain.next().is_some();
                    format!("drain {some} {}", drain.len())
                }
                22 => {
                    match k % 4 {
                        0 => map.reserve(k as usize),
                        1 => map.shrink_to_fit(),
                        2 => map.shrink_to(k as usize),
                        _ => map.try_reserve(k as usize).unwrap(),
                    }
                    "capacity".into()
                }
                23 => format!(
                    "{:?}",
                    map.get_disjoint_mut([&k, &(k + 1), &1000]).map(|v| v.map(|v| v.0))
                ),
                _ => "nothing".into(),
            };
            assert!(map.capacity() >= map.len());
            let mut dropped = std::mem::take(&mut *drops.borrow_mut());
            dropped.sort();
            $log.push(format!("{round} {entry} {} {dropped:?}", map.len()));
            if round % 50 == 0 {
                $log.push(format!("{:?}", sorted(map.iter().map(|(k, v)| (k.0, k.1.0, v.0)))));
                assert!(map.keys().all(|k| map.get(&k.0).is_some()));
                assert_eq!(map.values().count(), map.len());
                assert_eq!(map.iter().fold(0, |n, _| n + 1), map.len());
            }
        }
        let taken = map.into_iter().take(3).count();
        let mut dropped = std::mem::take(&mut *drops.borrow_mut());
        dropped.sort();
        $log.push(format!("{taken} {dropped:?}"));
    }};
}

differential! {
    fn random_operations(log) { random_ops!(log, Random, 20_000) }
}

differential! {
    fn random_operations_with_equal_hashes(log) { random_ops!(log, Constant, 8_000) }
}

differential! {
    fn random_operations_with_dense_hashes(log) { random_ops!(log, Dense, 20_000) }
}

differential! {
    fn random_operations_with_few_indices(log) { random_ops!(log, FewIndices, 8_000) }
}

differential! {
    fn random_operations_with_only_tags(log) { random_ops!(log, TagsOnly, 8_000) }
}

differential! {
    fn traits_and_formatting(log) {
        let one = V::from([(1, "a")]);
        log.push(format!("{one:?} {one:#?} {:?} {:?}", one.iter(), one.keys()));
        log.push(format!("{:?} {:?}", one.values(), one.clone().into_iter()));
        log.push(format!("{:?} {:?}", one.clone().into_keys(), one.clone().into_values()));
        let mut two = one.clone();
        log.push(format!("{:?}", two.iter_mut()));
        log.push(format!("{:?}", two.values_mut()));
        log.push(format!("{:?}", two.entry(1)));
        log.push(format!("{:?}", two.entry(2)));
        log.push(format!("{:?}", two.extract_if(|_, _| true)));
        log.push(format!("{:?}", two.drain()));
        log.push(format!("{two:?} {} {}", two == one, one == one.clone()));
        log.push(format!("{:?}", catch(|| one[&5])));
        log.push(one[&1].to_string());
        let mut a: V<u32, u32> = (0..100).map(|i| (i % 60, i)).collect();
        let mut b: V<u32, u32> = V::with_capacity(5);
        b.extend(&a);
        b.extend([(3, 3)]);
        log.push(format!("{} {}", a == b, a.len()));
        b.insert(3, a[&3]);
        log.push(format!("{}", a == b));
        b.values_mut().for_each(|v| *v += 1);
        for (_, v) in &mut b {
            *v += 1;
        }
        log.push(format!("{:?}", sorted(b.iter())));
        a.clone_from(&b);
        log.push(format!("{} {:?}", a == b, sorted(a.into_values())));
        log.push(format!("{:?}", sorted(b.into_keys())));
        let entry_key = V::from([(1, 2)]).entry(7).or_insert_with_key(|k| k * 2).to_owned();
        log.push(format!("{entry_key} {}", V::<u8, u8>::new().entry(1).or_default()));
        log.push(format!("{}", V::<u8, u8>::new().entry(1).key()));
        fn empty<I: Default + ExactSizeIterator>() -> usize {
            I::default().count()
        }
        log.push(format!("{}", empty::<<V<u8, u8> as IntoIterator>::IntoIter>()));
        log.push(format!("{}", empty::<<&V<u8, u8> as IntoIterator>::IntoIter>()));
        log.push(format!("{}", empty::<<&mut V<u8, u8> as IntoIterator>::IntoIter>()));
    }
}

differential! {
    fn clone_from_with_different_hashers(log) {
        let mut a: V<u32, String> = (0..20).map(|i| (i, i.to_string())).collect();
        let mut b: V<u32, String> = (5..25).map(|i| (i, "b".to_string())).collect();
        for i in 5..20 {
            b.remove(&i);
        }
        a.clone_from(&b);
        log.push(format!("{} {:?}", a == b, sorted(a.iter())));
        for i in 0..100 {
            a.insert(i, "a".to_string());
        }
        b.clone_from(&a);
        log.push(format!("{} {}", a == b, b.contains_key(&50)));
        a.clone_from(&V::new());
        log.push(format!("{}", a.len()));
    }
}

differential! {
    fn duplicate_disjoint_keys(log) {
        let mut map = V::from([(1, 1), (2, 2)]);
        log.push(format!("{:?}", catch(|| map.get_disjoint_mut([&1, &2, &1]).len())));
        log.push(format!("{:?}", catch(|| map.get_disjoint_mut([&3, &3]).len())));
        // SAFETY: the keys are different.
        log.push(format!("{:?}", unsafe { map.get_disjoint_unchecked_mut([&1, &2, &3]) }));
    }
}

differential! {
    fn zero_sized_and_overaligned(log) {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
        assert!(aligned.keys().all(|k| (&raw const *k).addr() % 64 == 0));
        log.push(format!("{:?}", sorted(aligned.values())));
    }
}

differential! {
    fn capacity_errors(log) {
        let mut map: V<u64, u64> = V::new();
        log.push(format!("{}", map.capacity()));
        log.push(map.try_reserve(usize::MAX).unwrap_err().to_string());
        log.push(map.try_reserve(usize::MAX / 32).unwrap_err().to_string());
        log.push(format!("{:?}", catch(|| map.reserve(usize::MAX))));
        log.push(format!("{:?}", catch(|| V::<u64, u64>::with_capacity(usize::MAX).len())));
        for capacity in [1, 3, 4, 7, 8, 14, 15, 28, 29, 1000] {
            let mut map: V<u64, u64> = V::with_capacity(capacity);
            let before = map.capacity();
            assert!(before >= capacity);
            map.extend((0..capacity as u64).map(|i| (i, i)));
            assert_eq!(map.capacity(), before);
            log.push(format!("{}", map.len()));
        }
    }
}

/// A panicking hasher, `clone`, predicate or destructor must leave the map in a
/// valid state.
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

    #[derive(Clone, Default)]
    struct FusedHasher(std::hash::RandomState);

    impl BuildHasher for FusedHasher {
        type Hasher = std::hash::DefaultHasher;

        fn build_hasher(&self) -> Self::Hasher {
            burn();
            self.0.build_hasher()
        }
    }

    for fuse in 1..if cfg!(miri) { 25 } else { 120 } {
        for action in 0..7 {
            FUSE.set(-1);
            let mut map: HashTable<u32, Fused, FusedHasher> =
                (0..28).map(|i| (i, Fused(Box::new(i)))).collect();
            FUSE.set(fuse);
            let _ = catch(|| match action {
                0 => map.reserve(100),
                1 => drop(map.clone()),
                2 => map.clear(),
                3 => map.retain(|k, _| k % 2 == 0),
                4 => drop(map.drain().take(3).collect::<Vec<_>>()),
                5 => drop(map.extract_if(|k, _| k % 2 == 0).collect::<Vec<_>>()),
                _ => drop(std::mem::take(&mut map).into_iter().nth(5)),
            });
            FUSE.set(-1);
            assert_eq!(map.iter().count(), map.len());
            for i in 0..28 {
                if let Some(v) = map.get(&i) {
                    assert_eq!(*v.0, i);
                }
            }
            map.insert(100, Fused(Box::new(100)));
            assert_eq!(*map[&100].0, 100);
        }
    }
}

/// Leaked iterators must not lead to double drops.
#[test]
fn leaked_drain() {
    let mut map: HashTable<u32, u32> = (0..50).map(|i| (i, i)).collect();
    if !cfg!(miri) {
        std::mem::forget(map.drain());
        assert_eq!(map.len(), 0);
        map.insert(1, 1);
        assert_eq!(map[&1], 1);
    }
}
