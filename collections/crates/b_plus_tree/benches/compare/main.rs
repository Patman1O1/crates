//! Compares [`b_plus_tree::BPlusTree`] with [`std::collections::BTreeMap`].

mod harness;

use std::{collections::BTreeMap, hint::black_box};

use b_plus_tree::BPlusTree;
use harness::{Rng, Suite, random_keys};

fn main() {
    let mut suite =
        Suite::new("b_plus_tree", "b_plus_tree::BPlusTree", "std::collections::BTreeMap");
    const N: usize = 10_000;

    /// Runs the same body for both types, under the alias `M`.
    macro_rules! case {
        ($name:expr, $ops:expr, $setup:expr, $run:expr $(,)?) => {
            suite.case(
                $name,
                $ops,
                {
                    #[allow(unused)]
                    type M<K, V> = BPlusTree<K, V>;
                    ($setup, $run)
                },
                {
                    #[allow(unused)]
                    type M<K, V> = BTreeMap<K, V>;
                    ($setup, $run)
                },
            )
        };
    }

    /// Like `case`, but builds the map only once, as `run` doesn't change it.
    macro_rules! look_up {
        ($name:expr, $ops:expr, $map:expr, $run:expr $(,)?) => {
            suite.case(
                $name,
                $ops,
                {
                    #[allow(unused)]
                    type M<K, V> = BPlusTree<K, V>;
                    let (map, run) = ($map, $run);
                    (|| (), move |_: &mut ()| run(&map))
                },
                {
                    #[allow(unused)]
                    type M<K, V> = BTreeMap<K, V>;
                    let (map, run) = ($map, $run);
                    (|| (), move |_: &mut ()| run(&map))
                },
            )
        };
    }

    /// Inserts the pairs one by one, which can lead to another structure than
    /// collecting them.
    macro_rules! inserted {
        ($pairs:expr) => {{
            let mut map = M::new();
            for (k, v) in $pairs {
                map.insert(k, v);
            }
            map
        }};
    }

    // ── Looking up ──────────────────────────────────────────────────────────
    let keys = random_keys(N);
    let mut shuffled = keys.clone();
    Rng(9).shuffle(&mut shuffled);
    let absent: Vec<u64> = shuffled.iter().map(|k| k + 1).collect();
    let strings: Vec<String> = keys.iter().map(|x| format!("key number {x:08}")).collect();
    let mut shuffled_strings = strings.clone();
    Rng(9).shuffle(&mut shuffled_strings);
    let pairs = || keys.iter().map(|&k| (k, k));

    for n in [100, N, 1_000_000] {
        let keys = random_keys(n);
        let mut wanted: Vec<u64> = (0..n.max(N)).map(|i| keys[i % n]).collect();
        Rng(9).shuffle(&mut wanted);
        let pairs = || keys.iter().map(|&k| (k, k));
        look_up!(&format!("get, {n} pairs"), wanted.len(), inserted!(pairs()), |m: &M<
            u64,
            u64,
        >| {
            for k in &wanted {
                black_box(m.get(k));
            }
        });
    }
    look_up!("get, absent", N, inserted!(pairs()), |m: &M<u64, u64>| {
        for k in &absent {
            black_box(m.get(k));
        }
    });
    look_up!("get, one after another", N, inserted!(pairs()), |m: &M<u64, u64>| {
        // Each key depends on the previous value, so that look-ups can't
        // overlap.
        let mut last = 0;
        for k in &shuffled {
            last = m.get(&(k + (last & 1 << 60))).copied().unwrap_or(0);
        }
        last
    });
    look_up!("get, String", N, inserted!(strings.iter().map(|k| (k.clone(), 0u64))), |m: &M<
        String,
        u64,
    >| {
        for k in &shuffled_strings {
            black_box(m.get(k.as_str()));
        }
    });

    // ── Inserting ───────────────────────────────────────────────────────────
    for n in [100, N, 300_000] {
        let keys = random_keys(n);
        case!(&format!("insert, random, {n} pairs"), n, M::new, |m: &mut M<u64, u64>| {
            for &k in &keys {
                m.insert(k, k);
            }
        });
    }
    case!("insert, ascending", N, M::new, |m: &mut M<u64, u64>| {
        for k in 0..N as u64 {
            m.insert(k, k);
        }
    });
    case!("insert, descending", N, M::new, |m: &mut M<u64, u64>| {
        for k in (0..N as u64).rev() {
            m.insert(k, k);
        }
    });
    case!("insert, existing keys", N, || inserted!(pairs()), |m: &mut M<u64, u64>| {
        for &k in &shuffled {
            black_box(m.insert(k, 0));
        }
    });
    case!("insert, random, String", N, || (M::new(), strings.clone()), |(m, strings): &mut (
        M<String, u64>,
        Vec<String>
    )| {
        for k in strings.drain(..) {
            m.insert(k, 0);
        }
    });
    case!("entry, counting", N, M::new, |m: &mut M<u64, u64>| {
        for k in &keys {
            *m.entry(k % 1000).or_insert(0) += 1;
        }
    });
    case!("collect, random", N, || (), |_: &mut ()| pairs().collect::<M<u64, u64>>());
    case!("collect, ascending", N, || (), |_: &mut ()| {
        (0..N as u64).map(|k| (k, k)).collect::<M<u64, u64>>()
    });

    // ── Removing ────────────────────────────────────────────────────────────
    case!("remove all, random", N, || inserted!(pairs()), |m: &mut M<u64, u64>| {
        for k in &shuffled {
            black_box(m.remove(k));
        }
    });
    case!("remove and insert", 2 * N, || inserted!(pairs()), |m: &mut M<u64, u64>| {
        for k in &shuffled {
            m.remove(k);
            m.insert(k + 1, 0);
        }
    });
    case!("pop_first until empty", N, || inserted!(pairs()), |m: &mut M<u64, u64>| {
        while let Some(pair) = m.pop_first() {
            black_box(pair);
        }
    });
    case!("pop_last until empty", N, || inserted!(pairs()), |m: &mut M<u64, u64>| {
        while let Some(pair) = m.pop_last() {
            black_box(pair);
        }
    });
    case!("pop_first and insert", N, || inserted!(pairs()), |m: &mut M<u64, u64>| {
        for k in &shuffled {
            let (first, _) = m.pop_first().unwrap();
            m.insert(first + k, 0);
        }
    });
    case!("retain half", N, || inserted!(pairs()), |m: &mut M<u64, u64>| {
        m.retain(|k, _| k % 2 == 0);
    });
    case!("extract_if, half", N, || inserted!(pairs()), |m: &mut M<u64, u64>| {
        m.extract_if(.., |k, _| k % 2 == 0).map(|(_, v)| v).sum::<u64>()
    });

    // ── Iterating ───────────────────────────────────────────────────────────
    look_up!("iter, for loop", N, inserted!(pairs()), |m: &M<u64, u64>| {
        let mut sum = 0u64;
        for (k, v) in m {
            sum = sum.wrapping_add(k ^ v);
        }
        sum
    });
    look_up!("iter, for loop, collected", N, pairs().collect(), |m: &M<u64, u64>| {
        let mut sum = 0u64;
        for (k, v) in m {
            sum = sum.wrapping_add(k ^ v);
        }
        sum
    });
    look_up!("iter, reversed", N, inserted!(pairs()), |m: &M<u64, u64>| {
        let mut sum = 0u64;
        for (k, v) in m.iter().rev() {
            sum = sum.wrapping_add(k ^ v);
        }
        sum
    });
    look_up!("values, sum", N, inserted!(pairs()), |m: &M<u64, u64>| m.values().sum::<u64>());
    case!("into_iter", N, || inserted!(pairs()), |m: &mut M<u64, u64>| {
        for pair in std::mem::take(m) {
            black_box(pair);
        }
    });
    look_up!("range, 1000 of 10 pairs", N, inserted!(pairs()), |m: &M<u64, u64>| {
        for &k in &shuffled[..1000] {
            for pair in m.range(k..).take(10) {
                black_box(pair);
            }
        }
    });

    // ── Everything at once ──────────────────────────────────────────────────
    look_up!("clone", N, inserted!(pairs()), |m: &M<u64, u64>| m.clone());
    case!(
        "clear, String",
        N,
        || inserted!(strings.iter().map(|k| (k.clone(), 0u64))),
        |m: &mut M<String, u64>| m.clear()
    );
    case!(
        "append, overlapping",
        2 * N,
        || (inserted!(pairs()), inserted!(absent.iter().map(|&k| (k, 0)))),
        |(a, b): &mut (M<u64, u64>, M<u64, u64>)| a.append(b)
    );
    case!("split_off, half", N, || inserted!(pairs()), |m: &mut M<u64, u64>| {
        m.split_off(&(N as u64 / 2 * 7919))
    });
    look_up!("compare", N, [inserted!(pairs()), pairs().collect()], |m: &[M<u64, u64>; 2]| {
        m[0] == m[1]
    });

    suite.finish();
}
