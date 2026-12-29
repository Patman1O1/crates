//! Compares [`circ_list::CircList`] with [`std::collections::LinkedList`].

mod harness;

use std::{collections::LinkedList, hint::black_box};

use circ_list::CircList;
use harness::{Rng, Suite};

fn main() {
    let mut suite = Suite::new("circ_list", "circ_list::CircList", "std::collections::LinkedList");
    const N: usize = 10_000;

    /// Runs the same body for both types, under the alias `L`.
    macro_rules! case {
        ($name:expr, $ops:expr, $setup:expr, $run:expr $(,)?) => {
            suite.case(
                $name,
                $ops,
                {
                    #[allow(unused)]
                    type L<T> = CircList<T>;
                    ($setup, $run)
                },
                {
                    #[allow(unused)]
                    type L<T> = LinkedList<T>;
                    ($setup, $run)
                },
            )
        };
    }

    let mut rng = Rng(1);
    let random: Vec<u64> = (0..N).map(|_| rng.next()).collect();

    // Pushing and popping
    case!("push_back", N, L::new, |l: &mut L<u64>| {
        for i in 0..N as u64 {
            l.push_back(i);
        }
    });
    case!("push_front", N, L::new, |l: &mut L<u64>| {
        for i in 0..N as u64 {
            l.push_front(i);
        }
    });
    case!("pop_front", N, || (0..N as u64).collect(), |l: &mut L<u64>| {
        while let Some(x) = l.pop_front() {
            black_box(x);
        }
    });
    case!("pop_back", N, || (0..N as u64).collect(), |l: &mut L<u64>| {
        while let Some(x) = l.pop_back() {
            black_box(x);
        }
    });
    case!("queue with 100 values", N, || (0..100).collect(), |l: &mut L<u64>| {
        for i in 0..N as u64 {
            l.push_back(i);
            black_box(l.pop_front());
        }
    });
    case!("stack with 100 values", N, || (0..100).collect(), |l: &mut L<u64>| {
        for i in 0..N as u64 {
            l.push_front(i);
            black_box(l.pop_front());
        }
    });
    case!("push_back String", N, || random.iter().map(u64::to_string).collect(), |v: &mut Vec<
        String,
    >| {
        let mut l = L::new();
        for s in v.drain(..) {
            l.push_back(s);
        }
        l
    });

    // Whole lists
    case!("collect", N, || (), |_| random.iter().copied().collect::<L<u64>>());
    case!("clone", N, || random.iter().copied().collect(), |l: &mut L<u64>| l.clone());
    case!("drop", N, || Some((0..N as u64).collect()), |l: &mut Option<L<u64>>| drop(l.take()));
    case!("sum by reference", N, || (0..N as u64).collect(), |l: &mut L<u64>| {
        l.iter().sum::<u64>()
    });
    case!("add to each", N, || (0..N as u64).collect(), |l: &mut L<u64>| {
        for x in l.iter_mut() {
            *x += 1;
        }
    });
    case!("into_iter", N, || Some((0..N as u64).collect()), |l: &mut Option<L<u64>>| {
        l.take().unwrap().into_iter().fold(0, |a, b| a ^ b)
    });
    case!("contains", N, || (0..N as u64).collect(), |l: &mut L<u64>| l.contains(&u64::MAX));
    case!("compare", N, || ((0..N as u64).collect(), (0..N as u64).collect()), |l: &mut (
        L<u64>,
        L<u64>
    )| {
        l.0 == l.1
    });
    case!("extract_if", N, || random.iter().copied().collect(), |l: &mut L<u64>| {
        l.extract_if(|x| *x % 2 == 0).count()
    });
    case!("split_off and append", N, || (0..N as u64).collect(), |l: &mut L<u64>| {
        let mut other = l.split_off(N / 2);
        l.append(&mut other);
    });
    // Without `rotate_left`, the standard way is to split and append.
    suite.case(
        "rotate by one, 100 values",
        N,
        (
            || (0..100).collect(),
            |l: &mut CircList<u64>| {
                for _ in 0..N {
                    l.rotate_left(1);
                }
            },
        ),
        (
            || (0..100).collect(),
            |l: &mut LinkedList<u64>| {
                for _ in 0..N {
                    let mut rest = l.split_off(1);
                    rest.append(l);
                    *l = rest;
                }
            },
        ),
    );

    suite.finish();
}
