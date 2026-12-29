//! Compares [`queue::Queue`] with [`std::collections::VecDeque`].

mod harness;

use std::{collections::VecDeque, hint::black_box};

use harness::{Rng, Suite};
use queue::Queue;

/// Gives both types the same names for their methods.
trait Pushpop<T>: FromIterator<T> + Extend<T> + Clone {
    fn add(&mut self, value: T);
    fn take(&mut self) -> Option<T>;
    fn top(&self) -> Option<&T>;
    fn sum(&self) -> u64
    where
        T: Into<u64> + Copy;
    fn move_from(&mut self, other: &mut Self);
}

macro_rules! impl_pushpop {
    ($Type:ident, $add:ident, $take:ident, $top:ident) => {
        impl<T: Clone> Pushpop<T> for $Type<T> {
            #[inline]
            fn add(&mut self, value: T) {
                self.$add(value);
            }

            #[inline]
            fn take(&mut self) -> Option<T> {
                self.$take()
            }

            #[inline]
            fn top(&self) -> Option<&T> {
                self.$top()
            }

            #[inline]
            fn sum(&self) -> u64
            where
                T: Into<u64> + Copy,
            {
                self.iter().map(|&x| x.into()).sum()
            }

            #[inline]
            fn move_from(&mut self, other: &mut Self) {
                self.append(other);
            }
        }
    };
}

impl_pushpop! { Queue, push, pop, peek }
impl_pushpop! { VecDeque, push_back, pop_front, front }

/// Adds and removes `count` values, as a separate function like in a program
/// that does something else between bursts.
#[inline(never)]
fn burst(s: &mut impl Pushpop<u64>, count: u64) {
    for i in 0..count {
        s.add(i);
    }
    for _ in 0..count {
        black_box(s.take());
    }
}

const N: usize = 10_000;

fn main() {
    let mut suite = Suite::new("queue", "queue::Queue", "std::collections::VecDeque");

    /// Runs the same body for both types, under the alias `S`.
    macro_rules! case {
        ($name:expr, $ops:expr, $setup:expr, $run:expr $(,)?) => {
            suite.case(
                $name,
                $ops,
                {
                    #[allow(unused)]
                    type S<T> = Queue<T>;
                    ($setup, $run)
                },
                {
                    #[allow(unused)]
                    type S<T> = VecDeque<T>;
                    ($setup, $run)
                },
            )
        };
    }

    let mut rng = Rng(1);
    let random: Vec<u64> = (0..N).map(|_| rng.next()).collect();

    case!("push", N, || (), |_| {
        let mut s = S::<u64>::new();
        for i in 0..N as u64 {
            s.add(i);
        }
        s
    });
    case!("push String", N, || random.iter().map(u64::to_string).collect(), |v: &mut Vec<
        String,
    >| {
        let mut s = S::new();
        for x in v.drain(..) {
            s.add(x);
        }
        s
    });
    case!("pop until empty", N, || S::from_iter(random.iter().copied()), |s: &mut S<u64>| {
        while let Some(x) = s.take() {
            black_box(x);
        }
    });
    for len in [10, 1000] {
        case!(format!("push and pop with {len} values"), N, || (0..len).collect(), |s: &mut S<
            u64,
        >| {
            for i in 0..N as u64 {
                s.add(i);
                black_box(s.take());
            }
        });
    }
    case!("push and pop String", N, || (0..100).map(|i| i.to_string()).collect(), |s: &mut S<
        String,
    >| {
        for _ in 0..N {
            let x = s.take().unwrap();
            s.add(black_box(x));
        }
    });
    let bursts: usize = random.iter().map(|x| (x % 16) as usize).sum();
    case!("bursts of random length", bursts, || (0..100).collect(), |s: &mut S<u64>| {
        for &x in &random {
            burst(s, x % 16);
        }
    });
    case!("peek and pop", N, || S::from_iter(random.iter().copied()), |s: &mut S<u64>| {
        let mut sum = 0u64;
        while let Some(&x) = s.top() {
            sum = sum.wrapping_add(x);
            s.take();
        }
        sum
    });
    case!("collect a range", N, || (), |_| (0..N as u64).collect::<S<u64>>());
    case!("iterate", N, || (0..N as u64).collect(), |s: &mut S<u64>| s.sum());
    case!("append", N, || ((0..10).collect(), (0..N as u64).collect()), |s: &mut (
        S<u64>,
        S<u64>
    )| {
        s.0.move_from(&mut s.1)
    });
    case!("clone", N, || (0..N as u64).collect(), |s: &mut S<u64>| s.clone());

    suite.finish();
}
