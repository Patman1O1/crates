//! Compares [`hash_table::HashTable`] with [`std::collections::HashMap`].
//!
//! Most cases use a hasher that takes next to no time, because what is compared
//! here is the table and not the hash function. Both types always use the same
//! hasher. Cases with "SipHash" use the default one.

mod harness;

use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    hint::black_box,
};

use harness::{Suite, random_keys};
use hash_table::HashTable;

/// A hasher for integers.
#[derive(Default)]
struct Quick(u64);

impl Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, _: &[u8]) {
        unreachable!("only integers are hashed");
    }

    fn write_u64(&mut self, i: u64) {
        let product = u128::from(i ^ self.0) * 0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835;
        self.0 = (product as u64) ^ ((product >> 64) as u64);
    }
}

type QuickState = BuildHasherDefault<Quick>;

fn main() {
    let mut suite = Suite::new("hash_table", "hash_table::HashTable", "std::collections::HashMap");
    const N: usize = 10_000;

    /// Runs the same body for both types. `H` is the type with the quick
    /// hasher, and `D` the one with the default hasher.
    macro_rules! case {
        ($name:expr, $ops:expr, $setup:expr, $run:expr $(,)?) => {
            suite.case(
                $name,
                $ops,
                {
                    #[allow(unused)]
                    type H<K, V> = HashTable<K, V, QuickState>;
                    #[allow(unused)]
                    type D<K, V> = HashTable<K, V>;
                    ($setup, $run)
                },
                {
                    #[allow(unused)]
                    type H<K, V> = HashMap<K, V, QuickState>;
                    #[allow(unused)]
                    type D<K, V> = HashMap<K, V>;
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
                    type H<K, V> = HashTable<K, V, QuickState>;
                    #[allow(unused)]
                    type D<K, V> = HashTable<K, V>;
                    let (map, run) = ($map, $run);
                    (|| (), move |_: &mut ()| run(&map))
                },
                {
                    #[allow(unused)]
                    type H<K, V> = HashMap<K, V, QuickState>;
                    #[allow(unused)]
                    type D<K, V> = HashMap<K, V>;
                    let (map, run) = ($map, $run);
                    (|| (), move |_: &mut ()| run(&map))
                },
            )
        };
    }

    let keys = random_keys(N);
    let missing: Vec<u64> = keys.iter().map(|k| k + (1 << 40)).collect();
    let mut shuffled = keys.clone();
    shuffled.sort_by_key(|k| k.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let strings: Vec<String> = keys.iter().map(|x| format!("key number {x:08}")).collect();
    let pairs = || keys.iter().map(|&k| (k, k));

    for n in [100, N, 1_000_000] {
        let keys = random_keys(n);
        let step = if n == 100 { 1 } else { 7 };
        let count = n.max(N);
        let present: Vec<u64> = (0..count).map(|i| keys[i * step % n]).collect();
        let missing: Vec<u64> = present.iter().map(|k| k + (1 << 40)).collect();
        let pairs = || keys.iter().map(|&k| (k, k));
        look_up!(&format!("get, {n} pairs"), count, pairs().collect(), |h: &H<u64, u64>| {
            for k in &present {
                black_box(h.get(k));
            }
        });
        look_up!(&format!("get, missing, {n} pairs"), count, pairs().collect(), |h: &H<
            u64,
            u64,
        >| {
            for k in &missing {
                black_box(h.get(k));
            }
        });
    }
    look_up!("get, SipHash", N, pairs().collect(), |h: &D<u64, u64>| {
        for k in &shuffled {
            black_box(h.get(k));
        }
    });
    look_up!(
        "get, String, SipHash",
        N,
        strings.iter().map(|k| (k.clone(), 0)).collect(),
        |h: &D<String, u64>| {
            for k in &strings {
                black_box(h.get(k.as_str()));
            }
        }
    );
    case!("get_mut", N, || pairs().collect(), |h: &mut H<u64, u64>| {
        for k in &shuffled {
            *h.get_mut(k).unwrap() += 1;
        }
    });

    case!("insert, growing", N, H::default, |h: &mut H<u64, u64>| {
        for &k in &keys {
            h.insert(k, k);
        }
    });
    case!(
        "insert, reserved",
        N,
        || H::with_capacity_and_hasher(N, QuickState::default()),
        |h: &mut H<u64, u64>| {
            for &k in &keys {
                h.insert(k, k);
            }
        }
    );
    case!("insert, growing, SipHash", N, D::default, |h: &mut D<u64, u64>| {
        for &k in &keys {
            h.insert(k, k);
        }
    });
    case!("insert, existing keys", N, || pairs().collect(), |h: &mut H<u64, u64>| {
        for &k in &shuffled {
            black_box(h.insert(k, 0));
        }
    });
    case!("remove all", N, || pairs().collect(), |h: &mut H<u64, u64>| {
        for k in &shuffled {
            black_box(h.remove(k));
        }
    });
    case!("remove and insert", 2 * N, || pairs().collect(), |h: &mut H<u64, u64>| {
        for (old, &new) in shuffled.iter().zip(&missing) {
            h.remove(old);
            h.insert(new, new);
        }
    });
    case!("entry, counting", N, H::default, |h: &mut H<u64, u64>| {
        for k in &keys {
            *h.entry(k % 1000).or_insert(0) += 1;
        }
    });

    look_up!("iter, for loop", N, pairs().collect(), |h: &H<u64, u64>| {
        let mut sum = 0u64;
        for (k, v) in h {
            sum = sum.wrapping_add(k ^ v);
        }
        sum
    });
    look_up!("values, sum", N, pairs().collect(), |h: &H<u64, u64>| h.values().sum::<u64>());
    case!("into_iter", N, || pairs().collect(), |h: &mut H<u64, u64>| {
        for pair in std::mem::take(h) {
            black_box(pair);
        }
    });
    case!("drain", N, || pairs().collect(), |h: &mut H<u64, u64>| {
        for pair in h.drain() {
            black_box(pair);
        }
    });
    case!("retain half", N, || pairs().collect(), |h: &mut H<u64, u64>| {
        h.retain(|k, _| k % 2 == 0);
    });
    case!("extract_if, half", N, || pairs().collect(), |h: &mut H<u64, u64>| {
        h.extract_if(|k, _| k % 2 == 0).map(|(_, v)| v).sum::<u64>()
    });
    case!("collect", N, || (), |_: &mut ()| pairs().collect::<H<u64, u64>>());
    look_up!("clone", N, pairs().collect(), |h: &H<u64, u64>| h.clone());
    look_up!("clone, String", N, strings.iter().map(|k| (k.clone(), 0)).collect(), |h: &D<
        String,
        u64,
    >| h
        .clone());
    case!("clear, String", N, || strings.iter().map(|k| (k.clone(), 0)).collect(), |h: &mut D<
        String,
        u64,
    >| h
        .clear());
    look_up!("compare", N, (pairs().collect(), pairs().collect()), |p: &(
        H<u64, u64>,
        H<u64, u64>,
    )| p.0 == p.1);

    suite.finish();
}
