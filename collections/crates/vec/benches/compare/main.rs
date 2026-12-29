//! Compares [`vec::Vec`] with [`std::vec::Vec`].

mod harness;

use std::hint::black_box;

use harness::{Rng, Suite};

fn main() {
    let mut suite = Suite::new("vec", "vec::Vec", "std::vec::Vec");
    const N: usize = 10_000;

    /// Runs the same body for both types, under the alias `V`.
    macro_rules! case {
        ($name:expr, $ops:expr, $setup:expr, $run:expr $(,)?) => {
            suite.case(
                $name,
                $ops,
                {
                    #[allow(unused)]
                    use vec::{Vec as V, vec as v};
                    ($setup, $run)
                },
                {
                    #[allow(unused)]
                    use std::{vec as v, vec::Vec as V};
                    ($setup, $run)
                },
            )
        };
    }

    let numbers: Vec<u64> = (0..N as u64).collect();
    let strings: Vec<String> = (0..N).map(|i| format!("value number {i}")).collect();
    let mut rng = Rng(1);
    let random: Vec<u64> = (0..N).map(|_| rng.next()).collect();

    // Growing
    case!("push u64", N, || (), |_| {
        let mut v = V::new();
        for i in 0..N as u64 {
            v.push(i);
        }
        v
    });
    case!("push u64, reserved", N, || V::with_capacity(N), |v: &mut V<u64>| {
        for i in 0..N as u64 {
            v.push(black_box(i));
        }
    });
    case!("push String", N, || strings.clone(), |s: &mut Vec<String>| {
        let mut v = V::new();
        for s in s.drain(..) {
            v.push(s);
        }
        v
    });
    case!("push and pop", N, || V::with_capacity(8), |v: &mut V<u64>| {
        let mut sum = 0;
        for i in 0..N as u64 / 4 {
            v.push(i);
            v.push(black_box(i));
            sum += v.pop().unwrap() + v.pop().unwrap();
        }
        sum
    });
    case!("collect a range", N, || (), |_| (0..N as u64).collect::<V<u64>>());
    case!("collect map", N, || (), |_| { numbers.iter().map(|x| x * 3 + 1).collect::<V<u64>>() });
    case!("collect filter", N, || (), |_| {
        random.iter().copied().filter(|x| x % 4 != 0).collect::<V<u64>>()
    });
    case!("extend_from_slice u64", N, V::new, |v: &mut V<u64>| v.extend_from_slice(&numbers));
    case!("extend_from_slice String", N, V::new, |v: &mut V<String>| {
        v.extend_from_slice(&strings)
    });
    case!("fill with vec![7; n]", N, || (), |_| v![black_box(7u64); N]);
    case!("clone u64", N, || V::from(&numbers[..]), |v: &mut V<u64>| v.clone());

    // Iterating
    case!("sum by reference", N, || V::from(&numbers[..]), |v: &mut V<u64>| {
        v.iter().sum::<u64>()
    });
    case!("sum by index", N, || V::from(&numbers[..]), |v: &mut V<u64>| {
        let mut sum = 0u64;
        #[allow(clippy::needless_range_loop)]
        for i in 0..v.len() {
            sum = sum.wrapping_add(v[i]);
        }
        sum
    });
    case!("into_iter u64", N, || Some(V::from(&numbers[..])), |v: &mut Option<V<u64>>| {
        v.take().unwrap().into_iter().fold(0, |a, b| a ^ b)
    });
    case!("into_iter String", N, || Some(V::from(&strings[..])), |v: &mut Option<V<String>>| {
        v.take().unwrap().into_iter().map(|s| s.len()).sum::<usize>()
    });

    // Inserting and removing in the middle
    case!("insert at the front", 1000, V::new, |v: &mut V<u64>| {
        for i in 0..1000 {
            v.insert(0, i);
        }
    });
    case!("remove from the front", 1000, || V::from(&numbers[..1000]), |v: &mut V<u64>| {
        while !v.is_empty() {
            black_box(v.remove(0));
        }
    });
    case!("swap_remove", N, || V::from(&numbers[..]), |v: &mut V<u64>| {
        while !v.is_empty() {
            black_box(v.swap_remove(v.len() / 2));
        }
    });
    case!("retain half, u64", N, || V::from(&random[..]), |v: &mut V<u64>| {
        v.retain(|x| x % 2 == 0)
    });
    case!("retain half, String", N, || V::from(&strings[..]), |v: &mut V<String>| {
        v.retain(|s| s.as_bytes()[s.len() - 1] % 2 == 0)
    });
    case!("dedup", N, || random.iter().map(|x| x % 2).collect(), |v: &mut V<u64>| v.dedup());
    case!("drain the middle", N / 2, || V::from(&numbers[..]), |v: &mut V<u64>| {
        v.drain(N / 4..N / 4 * 3).sum::<u64>()
    });
    case!("splice", N, || V::from(&numbers[..]), |v: &mut V<u64>| {
        drop(v.splice(N / 4..N / 2, numbers.iter().copied()))
    });
    case!("extract_if", N, || V::from(&random[..]), |v: &mut V<u64>| {
        v.extract_if(.., |x| *x % 2 == 0).count()
    });
    case!("drop String", N, || Some(V::from(&strings[..])), |v: &mut Option<V<String>>| {
        drop(v.take())
    });

    suite.finish();
}
