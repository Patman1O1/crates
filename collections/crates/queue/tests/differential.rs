//! Runs the same operations on [`queue::Queue`] and [`std::collections::VecDeque`], and checks
//! that both behave the same: results, contents and drops.

// The point is to call everything, even where there is a simpler way.
#![allow(clippy::perf, clippy::style, clippy::complexity, clippy::reversed_empty_ranges)]

use std::{
    cell::RefCell,
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

use queue::Queue;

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

// ── Tests ───────────────────────────────────────────────────────────────────
#[test]
fn random_operations() {
    let drops = [(); 2].map(|()| Rc::new(RefCell::new(Vec::new())));
    let mut rng = Rng(42);
    let mut next = 0;
    let mut ours = Queue::new();
    let mut theirs = VecDeque::new();
    for _ in 0..if cfg!(miri) { 300 } else { 40_000 } {
        // One value for each side, which log their drops separately.
        let mut new = || {
            next += 1;
            let [a, b] = &drops;
            (Tracked(next % 50, a.clone()), Tracked(next % 50, b.clone()))
        };
        let k = rng.below(9) as u32 + 2;
        let at = rng.below(ours.len() + 2);
        match rng.below(16) {
            0..=5 => {
                let (a, b) = new();
                ours.push(a);
                theirs.push_back(b);
            }
            6..=8 => assert_eq!(ours.pop().map(|t| t.0), theirs.pop_front().map(|t| t.0)),
            9 => {
                let odd = |t: &mut Tracked| t.0 % 2 == 1;
                assert_eq!(ours.pop_if(odd).map(|t| t.0), theirs.pop_front_if(odd).map(|t| t.0));
            }
            10 => {
                ours.truncate(at);
                theirs.truncate(at);
            }
            11 => {
                ours.retain(|t| t.0 % k != 0);
                theirs.retain(|t| t.0 % k != 0);
            }
            12 => {
                let (a, b): (Vec<_>, Vec<_>) = (0..k).map(|_| new()).unzip();
                // The first iterator doesn't know its length.
                let mut a = a.into_iter();
                ours.extend(std::iter::from_fn(|| a.next()));
                theirs.extend(b);
            }
            13 => {
                let (a, b): (Queue<_>, VecDeque<_>) = (0..k).map(|_| new()).unzip();
                let (mut a, mut b) = (a, b);
                ours.append(&mut a);
                theirs.append(&mut b);
                assert!(a.is_empty());
            }
            14 => {
                ours = ours.clone();
                theirs = theirs.clone();
            }
            _ => {
                ours.shrink_to(at + 3);
                ours = Queue::from(Vec::from(ours));
                ours.reserve(k as usize);
            }
        }
        if ours.len() > 60 {
            ours.clear();
            theirs.clear();
        }
        assert_eq!(ours.len(), theirs.len());
        assert!(ours.capacity() >= ours.len());
        assert!(ours.iter().eq(&theirs) && ours.iter_mut().rev().eq(theirs.iter_mut().rev()));
        assert_eq!(ours.peek(), theirs.front());
        assert_eq!(ours.peek_mut(), theirs.front_mut());
        for drops in &drops {
            // The order of drops within one call isn't specified.
            drops.borrow_mut().sort();
        }
        assert_eq!(drops[0], drops[1]);
        drops[0].borrow_mut().clear();
        drops[1].borrow_mut().clear();
    }
    drop(ours.into_iter().skip(2).next());
    drop(theirs);
    drops[1].borrow_mut().sort();
    drops[0].borrow_mut().sort();
    assert_eq!(drops[0], drops[1]);
}

#[test]
fn panics_in_callbacks() {
    let drops = Rc::new(RefCell::new(Vec::new()));
    for stop in 0..8 {
        drops.borrow_mut().clear();
        let mut s: Queue<_> = (0..8).map(|i| Tracked(i, drops.clone())).collect();
        assert!(
            catch(|| s.retain(|t| {
                assert!(t.0 != stop, "stop");
                t.0 % 2 == 0
            }))
            .is_err()
        );
        assert_eq!(s.len() + drops.borrow().len(), 8);
        let more = (0..8).map(|i| {
            assert!(i != stop, "stop");
            Tracked(i, drops.clone())
        });
        assert!(catch(|| s.extend(more)).is_err());
        drop(s);
        assert_eq!(drops.borrow().len(), 8 + stop as usize);
    }
}

#[test]
fn zero_sized_values() {
    let mut s = Queue::new();
    for _ in 0..10 {
        s.push(());
    }
    s.pop();
    s.extend([(); 5]);
    s.retain(|()| true);
    assert_eq!((s.len(), s.iter().len(), s.clone().into_iter().count()), (14, 14, 14));
    assert_eq!(Vec::from(s).len(), 14);
}

#[test]
fn traits() {
    use std::hash::{DefaultHasher, Hash, Hasher};

    let hash = |s: &dyn Fn(&mut DefaultHasher)| {
        let mut state = DefaultHasher::new();
        s(&mut state);
        state.finish()
    };
    let mut s = Queue::from([1, 2, 3]);
    let v = vec![1, 2, 3];
    assert_eq!(format!("{s:?} {s:#?}"), format!("{v:?} {v:#?}"));
    assert_eq!(hash(&|h| s.hash(h)), hash(&|h| v.hash(h)));
    assert_eq!(s, s.clone());
    assert!(s < Queue::from([1, 3]) && s > Queue::from([1, 2]) && s != Queue::from([1, 2]));
    assert_eq!(s.cmp(&Queue::from([1, 2, 3])), std::cmp::Ordering::Equal);
    assert!(s.contains(&3) && !s.contains(&4) && Queue::<i32>::default().is_empty());
    *s.push_mut(4) += 1;
    s.extend(&[6]);
    for x in &mut s {
        *x *= 2;
    }
    assert!((&s).into_iter().eq(&[2, 4, 6, 10, 12]));
    s.clone_from(&Queue::from([7, 8]));
    s.reserve_exact(10);
    assert!(s.capacity() >= 12);
    s.shrink_to_fit();
    assert_eq!(s.capacity(), 2);
    assert!(s.try_reserve(usize::MAX).is_err() && s.try_reserve_exact(usize::MAX / 8).is_err());
    assert_eq!(s.into_iter().collect::<Vec<_>>(), [7, 8]);
}

#[test]
fn wrapped_values() {
    for split in 0..8 {
        let mut q: Queue<_> = (0..8).collect();
        for i in 8..8 + split {
            assert_eq!(q.pop(), Some(i - 8));
            q.push(i);
        }
        assert_eq!(q.as_slices().0.len(), 8 - split);
        assert_eq!(q, (split..8 + split).collect());
        assert!(q.iter().rev().copied().eq((split..8 + split).rev()));
        assert!(q.clone().into_iter().rev().eq((split..8 + split).rev()));
        assert!(q.clone().into_iter().skip(3).eq(split + 3..8 + split));
        assert_eq!(Vec::from(q), Vec::from_iter(split..8 + split));
    }
    let mut q = Queue::from([1, 2, 3]);
    assert_eq!(q.back(), Some(&3));
    assert_eq!(q.back_mut(), Some(&mut 3));
    assert_eq!(q.drain().rev().collect::<Vec<_>>(), [3, 2, 1]);
    assert!(q.is_empty() && q.back().is_none());
}
