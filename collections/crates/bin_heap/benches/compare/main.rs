//! Compares [`bin_heap::BinHeap`] with [`std::collections::BinaryHeap`].

mod harness;

use std::{cmp::Reverse, collections::BinaryHeap, hint::black_box};

use bin_heap::BinHeap;
use harness::{Rng, Suite, random_keys};

fn main() {
    let mut suite = Suite::new("bin_heap", "bin_heap::BinHeap", "std::collections::BinaryHeap");
    const N: usize = 10_000;

    /// Runs the same body for both types, under the alias `H`.
    macro_rules! case {
        ($name:expr, $ops:expr, $setup:expr, $run:expr $(,)?) => {
            suite.case(
                $name,
                $ops,
                {
                    #[allow(unused)]
                    type H<T> = BinHeap<T>;
                    ($setup, $run)
                },
                {
                    #[allow(unused)]
                    type H<T> = BinaryHeap<T>;
                    ($setup, $run)
                },
            )
        };
    }

    let random = random_keys(N);
    let ascending: Vec<u64> = (0..N as u64).collect();
    let strings: Vec<String> = random.iter().map(|x| format!("{x:08}")).collect();
    let mut rng = Rng(3);
    let large: Vec<u64> = (0..300_000).map(|_| rng.next()).collect();

    case!("push, random", N, || H::with_capacity(N), |h: &mut H<u64>| {
        for &x in &random {
            h.push(x);
        }
    });
    case!("push, ascending", N, || H::with_capacity(N), |h: &mut H<u64>| {
        for &x in &ascending {
            h.push(x);
        }
    });
    case!("pop all", N, || H::from(random.clone()), |h: &mut H<u64>| {
        while let Some(x) = h.pop() {
            black_box(x);
        }
    });
    case!("pop all, String", N, || H::from(strings.clone()), |h: &mut H<String>| {
        while let Some(x) = h.pop() {
            black_box(&x);
        }
    });
    case!("pop 10000 of 300000", N, || H::from(large.clone()), |h: &mut H<u64>| {
        for _ in 0..N {
            black_box(h.pop());
        }
    });
    case!(
        "push and pop with 1000 values",
        N,
        || random[..1000].iter().copied().collect(),
        |h: &mut H<u64>| {
            for &x in &random {
                h.push(x);
                black_box(h.pop());
            }
        }
    );
    case!(
        "replace the top through peek_mut",
        N,
        || random[..1000].iter().map(|x| Reverse(*x)).collect(),
        |h: &mut H<Reverse<u64>>| {
            for &x in &random {
                let mut top = h.peek_mut().unwrap();
                top.0 += x;
            }
        }
    );
    case!("from Vec", N, || Some(random.clone()), |v: &mut Option<Vec<u64>>| {
        H::from(v.take().unwrap())
    });
    case!("collect", N, || (), |_| random.iter().copied().collect::<H<u64>>());
    case!("into_sorted_vec", N, || Some(H::from(random.clone())), |h: &mut Option<H<u64>>| {
        h.take().unwrap().into_sorted_vec()
    });
    case!(
        "append equal sizes",
        N,
        || (H::from(random[..N / 2].to_vec()), H::from(random[N / 2..].to_vec())),
        |h: &mut (H<u64>, H<u64>)| { h.0.append(&mut h.1) }
    );
    case!("retain half", N, || H::from(random.clone()), |h: &mut H<u64>| h.retain(|x| x % 2 == 0));
    case!("iterate", N, || H::from(random.clone()), |h: &mut H<u64>| h.iter().sum::<u64>());
    case!("clone", N, || H::from(random.clone()), |h: &mut H<u64>| h.clone());

    suite.finish();
}
