//! A map by address for tables that are looked up all the time and walked by ranges now and then.
//!
//! The texture registry (`crate::texevents`) is asked for one address or slot some ten times for
//! every view slot made, 2,500 slots a frame while the title streams, under one lock that four
//! threads wait for. As trees of tens of thousands of entries each question was a walk of a dozen
//! cold cache lines, and the slots took 2.8 us each where the view itself takes 0.13 (night drive,
//! 2026-12-23): the card stood waiting for the submission. Here a question is one hash look-up;
//! the order is a set beside it, touched only where an address comes or goes.

use std::collections::BTreeSet;
use std::ops::RangeBounds;

use crate::host::FastMap;

pub(crate) struct AddressMap<V> {
    map: FastMap<u64, V>,
    /// The keys of `map`.
    order: BTreeSet<u64>,
}

impl<V> Default for AddressMap<V> {
    fn default() -> Self {
        AddressMap { map: FastMap::default(), order: BTreeSet::new() }
    }
}

impl<V> AddressMap<V> {
    pub(crate) fn get(&self, at: &u64) -> Option<&V> {
        self.map.get(at)
    }

    pub(crate) fn get_mut(&mut self, at: &u64) -> Option<&mut V> {
        self.map.get_mut(at)
    }

    pub(crate) fn contains_key(&self, at: &u64) -> bool {
        self.map.contains_key(at)
    }

    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    pub(crate) fn insert(&mut self, at: u64, value: V) -> Option<V> {
        let old = self.map.insert(at, value);
        if old.is_none() {
            self.order.insert(at);
        }
        old
    }

    pub(crate) fn remove(&mut self, at: &u64) -> Option<V> {
        let old = self.map.remove(at);
        if old.is_some() {
            self.order.remove(at);
        }
        old
    }

    /// The value at `at`, an empty one put there if there is none.
    pub(crate) fn or_default(&mut self, at: u64) -> &mut V
    where
        V: Default,
    {
        let order = &mut self.order;
        self.map.entry(at).or_insert_with(|| {
            order.insert(at);
            V::default()
        })
    }

    /// Those with an address in `range`, by address.
    pub(crate) fn range(&self, range: impl RangeBounds<u64>) -> impl DoubleEndedIterator<Item = (&u64, &V)> {
        self.order.range(range).map(|at| (at, &self.map[at]))
    }
}

#[cfg(test)]
mod tests {
    use super::AddressMap;
    use std::collections::BTreeMap;

    /// The answers of a tree, over a long run of comings and goings.
    #[test]
    fn answers_as_a_tree_does() {
        let (mut a, mut b) = (AddressMap::<u64>::default(), BTreeMap::<u64, u64>::new());
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        for n in 0..40_000u64 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let at = (x >> 20) % 700 * 0x1000;
            match x % 5 {
                0 => assert_eq!(a.insert(at, n), b.insert(at, n)),
                1 => assert_eq!(a.remove(&at), b.remove(&at)),
                2 => {
                    *a.or_default(at) += n;
                    *b.entry(at).or_default() += n;
                }
                3 => {
                    if let Some(v) = a.get_mut(&at) {
                        *v += 1;
                        *b.get_mut(&at).unwrap() += 1;
                    }
                    assert_eq!(a.get(&at), b.get(&at));
                    assert_eq!(a.contains_key(&at), b.contains_key(&at));
                }
                _ => {
                    let end = at + 0x20_000;
                    assert!(a.range(at..end).eq(b.range(at..end)));
                    assert_eq!(a.range(..at).next_back(), b.range(..at).next_back());
                }
            }
            assert_eq!(a.len(), b.len());
        }
        assert!(a.range(..).eq(b.iter()));
    }

    /// What a slot's questions cost with as many textures and slots as a drive has.
    #[test]
    #[ignore = "a measurement"]
    fn a_slots_questions() {
        const N: u64 = 40_000;
        let key = |i: u64| (i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 24) << 12;
        let mut tree: BTreeMap<u64, [u64; 14]> = BTreeMap::new();
        let mut map: AddressMap<[u64; 14]> = AddressMap::default();
        for i in 0..N {
            tree.insert(key(i), [i; 14]);
            map.insert(key(i), [i; 14]);
        }
        let order: Vec<u64> = (0..200_000u64).map(|i| key(i.wrapping_mul(7_919) % N)).collect();
        for _ in 0..3 {
            let began = std::time::Instant::now();
            let a: u64 = order.iter().map(|k| tree.get(k).map_or(0, |v| v[3])).fold(0, u64::wrapping_add);
            let t = began.elapsed().as_nanos() as f64 / order.len() as f64;
            let began = std::time::Instant::now();
            let b: u64 = order.iter().map(|k| map.get(k).map_or(0, |v| v[3])).fold(0, u64::wrapping_add);
            let m = began.elapsed().as_nanos() as f64 / order.len() as f64;
            assert_eq!(a, b);
            println!("a look-up: tree {t:.0} ns, here {m:.0} ns");
        }
    }
}
