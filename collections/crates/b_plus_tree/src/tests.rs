//! Checks the structure of the tree after every change. That the contents are
//! right is checked in `tests/differential.rs`.

use crate::BPlusTree;

fn check<K, V>(map: &BPlusTree<K, V>) {
    map.tree.check();
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % bound
    }
}

#[test]
fn every_size() {
    for n in 0..if cfg!(miri) { 40 } else { 400 } {
        let mut map: BPlusTree<u32, u32> = (0..n).map(|i| (i, i)).collect();
        check(&map);
        let mut right = map.split_off(&(n / 3));
        check(&map);
        check(&right);
        right.retain(|k, _| k % 3 != 0);
        check(&right);
        map.append(&mut right);
        check(&map);
        check(&right);
        assert!(map.keys().is_sorted());
        check(&map.clone());
    }
}

#[test]
fn ascending_and_descending() {
    const N: u32 = if cfg!(miri) { 100 } else { 3000 };
    for ascending in [false, true] {
        let mut map = BPlusTree::new();
        for i in 0..N {
            map.insert(if ascending { i } else { N - i }, ());
            check(&map);
        }
        while !map.is_empty() {
            if ascending {
                map.pop_first()
            } else {
                map.pop_last()
            };
            check(&map);
        }
    }
}

#[test]
fn random_changes() {
    const ROUNDS: usize = if cfg!(miri) { 600 } else { 60_000 };
    let mut rng = Rng(3);
    let mut map = BPlusTree::new();
    for round in 0..ROUNDS {
        let range = [10, 100, 1000, 2][round * 16 / ROUNDS % 4];
        let key = rng.below(range).to_string();
        // Mostly insert at first, and mostly remove at the end.
        if rng.below(ROUNDS) * 2 > round + ROUNDS / 4 {
            map.insert(key, round);
        } else {
            map.remove(&key);
        }
        check(&map);
    }
}

#[test]
fn removing_while_iterating() {
    for n in 0..if cfg!(miri) { 20 } else { 200 } {
        for part in 1..5 {
            let mut map = BPlusTree::new();
            for i in 0..n {
                map.insert(i * 7 % n, i);
            }
            let len = map.len();
            let removed = map.extract_if(n / 5.., |k, _| k % part == 0).count();
            check(&map);
            assert_eq!(map.len() + removed, len);
        }
    }
}
