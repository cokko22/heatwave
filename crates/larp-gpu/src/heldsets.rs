//! The host copies the buffer views of a heap read, as one set a list holds by one reference.
//!
//! A frame's pass over those views (`crate::draw`) has its list hold every copy they read, some
//! 6,400. Each hold was a count raised in the copy's own memory, a place in the list's table, a
//! place in the submission's plan and a count lowered at the list's reset: a third of the pass, with
//! next to nothing changed since the frame before. A set that no list holds any more is brought up
//! to date here by what changed since it was last given out.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::host::FastMap;

/// By address.
pub(crate) type Set<T> = FastMap<usize, Arc<T>>;

pub(crate) struct Sets<T> {
    /// What came (with it) and went, in order; `gone` changes before these are in every set.
    log: VecDeque<(usize, Option<Arc<T>>)>,
    gone: u64,
    /// Each with the count of changes it shows.
    sets: Vec<(Arc<Set<T>>, u64)>,
}

impl<T> Default for Sets<T> {
    fn default() -> Self {
        Self { log: VecDeque::new(), gone: 0, sets: Vec::new() }
    }
}

impl<T> Sets<T> {
    /// A set this many changes behind is let go: it keeps copies alive that nothing reads.
    const BEHIND: u64 = 8_192;

    pub(crate) fn add(&mut self, one: &Arc<T>) {
        self.log.push_back((Arc::as_ptr(one) as usize, Some(one.clone())));
    }

    pub(crate) fn remove(&mut self, key: usize) {
        self.log.push_back((key, None));
    }

    /// The set as of now: of those no list holds the one longest behind, so that none stays behind;
    /// a copy of the newest while lists hold all.
    pub(crate) fn take(&mut self) -> Arc<Set<T>> {
        let now = self.gone + self.log.len() as u64;
        let free = self
            .sets
            .iter_mut()
            .enumerate()
            .filter_map(|(n, (set, at))| Arc::get_mut(set).map(|_| (*at, n)))
            .min()
            .map(|(_, n)| n);
        let (mut set, at) = match free {
            Some(n) => self.sets.swap_remove(n),
            None => match self.sets.iter().max_by_key(|s| s.1) {
                Some((newest, at)) => (Arc::new((**newest).clone()), *at),
                None => (Arc::default(), self.gone),
            },
        };
        let own = Arc::get_mut(&mut set).expect("nothing else holds it");
        for (key, one) in self.log.range((at - self.gone) as usize..) {
            match one {
                Some(one) => drop(own.insert(*key, one.clone())),
                None => drop(own.remove(key)),
            }
        }
        self.sets.retain(|s| now - s.1 <= Self::BEHIND);
        self.sets.push((set.clone(), now));
        let shown = self.sets.iter().map(|s| s.1).min().unwrap_or(now);
        self.log.drain(..(shown - self.gone) as usize);
        self.gone = shown;
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever comes and goes and however long lists hold their sets, a set taken shows what is
    /// there, one held does not change, and nothing that went is kept alive for long.
    #[test]
    fn a_set_taken_shows_what_is_there_and_one_held_stays() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut sets = Sets::<u64>::default();
        let mut there: FastMap<usize, Arc<u64>> = FastMap::default();
        let mut lists: VecDeque<(Arc<Set<u64>>, Vec<usize>)> = VecDeque::new();
        let keys = |s: &Set<u64>| {
            let mut k: Vec<usize> = s.keys().copied().collect();
            k.sort_unstable();
            k
        };
        let went = Arc::new(7u64);
        let watched = Arc::downgrade(&went);
        sets.add(&went);
        there.insert(Arc::as_ptr(&went) as usize, went);
        for n in 0..2_000u64 {
            for _ in 0..next(12) {
                let one = Arc::new(next(1 << 40));
                sets.add(&one);
                there.insert(Arc::as_ptr(&one) as usize, one);
            }
            for _ in 0..next(12) {
                if let Some(&key) = there.keys().next() {
                    there.remove(&key);
                    sets.remove(key);
                }
            }
            let set = sets.take();
            let want = keys(&there);
            assert_eq!(keys(&set), want);
            lists.push_back((set, want));
            while lists.len() as u64 > next(6) {
                let (set, want) = lists.pop_front().unwrap();
                assert_eq!(keys(&set), want);
            }
            assert!(sets.sets.len() <= 8, "{} sets at {n}", sets.sets.len());
        }
        for &key in there.keys() {
            sets.remove(key);
        }
        there.clear();
        lists.clear();
        for _ in 0..8 {
            assert!(sets.take().is_empty());
        }
        assert!(sets.log.is_empty() && watched.upgrade().is_none());
    }
}
