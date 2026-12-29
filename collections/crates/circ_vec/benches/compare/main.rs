//! Compares [`circ_vec::CircVec`] with [`std::collections::VecDeque`].

mod harness;

use std::{collections::VecDeque, hint::black_box};

use circ_vec::CircVec;
use harness::{Rng, Suite};

fn main() {
    let mut suite = Suite::new("circ_vec", "circ_vec::CircVec", "std::collections::VecDeque");
    const N: usize = 10_000;

    /// Runs the same body for both types, under the alias `V`.
    macro_rules! case {
        ($name:expr, $ops:expr, $setup:expr, $run:expr $(,)?) => {
            suite.case(
                $name,
                $ops,
                {
                    #[allow(unused)]
                    type V<T> = CircVec<T>;
                    ($setup, $run)
                },
                {
                    #[allow(unused)]
                    type V<T> = VecDeque<T>;
                    ($setup, $run)
                },
            )
        };
    }

    /// Builds a deque of `N` values that wraps around in the middle.
    macro_rules! wrapped {
        ($value:expr) => {
            || {
                let mut v = V::with_capacity(16_384);
                for i in N / 2..N {
                    v.push_back($value(i));
                }
                for i in (0..N / 2).rev() {
                    v.push_front($value(i));
                }
                v
            }
        };
    }

    let numbers: Vec<u64> = (0..N as u64).collect();
    let mut rng = Rng(1);
    let random: Vec<u64> = (0..N).map(|_| rng.next()).collect();
    let indices: Vec<usize> = (0..N).map(|_| rng.below(N)).collect();

    // Pushing and popping
    case!("push_back", N, || (), |_| {
        let mut v = V::new();
        for i in 0..N as u64 {
            v.push_back(i);
        }
        v
    });
    case!("push_front", N, || (), |_| {
        let mut v = V::new();
        for i in 0..N as u64 {
            v.push_front(i);
        }
        v
    });
    case!("queue with 100 values", N, || (0..100).collect(), |v: &mut V<u64>| {
        for i in 0..N as u64 {
            v.push_back(i);
            black_box(v.pop_front());
        }
    });
    case!("stack with 100 values", N, || (0..100).collect(), |v: &mut V<u64>| {
        for i in 0..N as u64 {
            v.push_back(i);
            black_box(v.pop_back());
        }
    });
    case!("queue of String", N, || (0..100).map(|i| i.to_string()).collect(), |v: &mut V<
        String,
    >| {
        for _ in 0..N {
            let s = v.pop_front().unwrap();
            v.push_back(s);
        }
    });
    case!("push and pop at both ends", N, || (0..100).collect(), |v: &mut V<u64>| {
        for &x in &random {
            match x % 4 {
                0 => v.push_back(x),
                1 => v.push_front(x),
                2 => drop(black_box(v.pop_back())),
                _ => drop(black_box(v.pop_front())),
            }
        }
    });

    // Many values at once
    case!("collect a range", N, || (), |_| (0..N as u64).collect::<V<u64>>());
    case!("extend by reference", N, V::new, |v: &mut V<u64>| v.extend(&numbers));
    case!("append", N, || ((0..10).collect(), wrapped!(|i| i as u64)()), |v: &mut (
        V<u64>,
        V<u64>
    )| {
        v.0.append(&mut v.1)
    });
    case!("clone", N, wrapped!(|i| i as u64), |v: &mut V<u64>| v.clone());

    // Reading
    case!("sum by reference", N, wrapped!(|i| i as u64), |v: &mut V<u64>| v.iter().sum::<u64>());
    case!("for loop", N, wrapped!(|i| i as u64), |v: &mut V<u64>| {
        let mut sum = 0u64;
        for x in &*v {
            sum = sum.wrapping_mul(3) ^ x;
        }
        sum
    });
    case!("random access", N, wrapped!(|i| i as u64), |v: &mut V<u64>| {
        let mut sum = 0u64;
        for &i in &indices {
            sum = sum.wrapping_add(v[i]);
        }
        sum
    });
    case!("contains", N, wrapped!(|i| i as u64), |v: &mut V<u64>| v.contains(&u64::MAX));
    case!("binary search", 1000, wrapped!(|i| i as u64), |v: &mut V<u64>| {
        let mut sum = 0;
        for i in &indices[..1000] {
            sum += v.binary_search(&(*i as u64)).unwrap();
        }
        sum
    });
    case!("into_iter", N, || Some(wrapped!(|i| i as u64)()), |v: &mut Option<V<u64>>| {
        v.take().unwrap().into_iter().fold(0, |a, b| a ^ b)
    });

    // Rearranging
    case!("insert in the middle", 1000, V::new, |v: &mut V<u64>| {
        for i in 0..1000 {
            v.insert(v.len() / 2, i);
        }
    });
    case!("remove from the middle", 1000, || (0..1000).collect(), |v: &mut V<u64>| {
        while !v.is_empty() {
            black_box(v.remove(v.len() / 2));
        }
    });
    case!("retain half", N, || random.iter().copied().collect(), |v: &mut V<u64>| {
        v.retain(|x| x % 2 == 0)
    });
    case!("drain the middle", N / 2, wrapped!(|i| i as u64), |v: &mut V<u64>| {
        v.drain(N / 4..N / 4 * 3).sum::<u64>()
    });
    case!("rotate by a third", N, wrapped!(|i| i as u64), |v: &mut V<u64>| v.rotate_left(N / 3));
    case!("make_contiguous", N, wrapped!(|i| i as u64), |v: &mut V<u64>| {
        v.make_contiguous();
    });

    suite.finish();
}
