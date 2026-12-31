//! Work on many things at once, on several threads.

use std::sync::atomic::{AtomicUsize, Ordering};

/// How many threads work together at most.
const MOST: usize = 16;

/// Does `f` for each of `all`, on `hands` threads at most, and gives what came of each, in their order. The
/// first ones are started on first.
pub fn each<T: Sync, U: Send>(all: &[T], hands: usize, f: impl Fn(&T) -> U + Sync) -> Vec<U> {
    let has = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let hands = hands.min(has).min(MOST).min(all.len());
    if hands < 2 {
        return all.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let mut out = vec![];
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(one) = all.get(i) else { return out };
            out.push((i, f(one)));
        }
    };
    let mut out: Vec<(usize, U)> = std::thread::scope(|s| {
        let others: Vec<_> = (1..hands).map(|_| s.spawn(work)).collect();
        let mut out = work();
        for o in others {
            out.extend(o.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
        }
        out
    });
    out.sort_unstable_by_key(|o| o.0);
    out.into_iter().map(|o| o.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_done_once_and_in_order() {
        let all: Vec<usize> = (0..1000).collect();
        for hands in [0, 1, 3, 100] {
            let count = AtomicUsize::new(0);
            let out = each(&all, hands, |i| (count.fetch_add(1, Ordering::Relaxed), i * 2).1);
            assert!(out.iter().enumerate().all(|(i, v)| *v == i * 2) && out.len() == 1000);
            assert_eq!(count.into_inner(), 1000);
        }
        assert_eq!(each(&[0; 0], 8, |i| *i), [0; 0]);
    }
}
