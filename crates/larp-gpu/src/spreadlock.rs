//! A reader-writer lock for tables every recording thread reads all the time
//! and few calls write.
//!
//! A reader of `std`'s lock writes the lock's one word twice (in and out), so
//! eight recording threads that only read pass its cache line from core to
//! core at every look: the title's binds look at the views some 300,000 times
//! a frame, and in play the frame's length followed the draws while the card
//! stood idle (2026-12-22). Here a thread reads through a place of its own on
//! a line of its own, a lock of `std`'s with nothing in it; a writer takes
//! every place, in order. So what the two exclude is what `std`'s lock does,
//! readers do not meet each other, and a write costs as many locks as there
//! are places.
//!
//! As with `std`'s, a thread that reads must not ask to read again while it
//! holds the first (a writer may stand between the two). There is no poison:
//! the results are always `Ok`, in `std`'s shape so that callers need not
//! differ.

use std::cell::{Cell, UnsafeCell};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{LockResult, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Places to read through. Threads take them in turn as they first read; more
/// threads than places share, which is right as well, only slower.
const PLACES: usize = 16;

/// A place, alone on its line and on the one the processor fetches with it.
#[repr(align(128))]
struct Place(RwLock<()>);

pub(crate) struct SpreadLock<T> {
    places: [Place; PLACES],
    value: UnsafeCell<T>,
}

// SAFETY: as `std`'s lock: the value is reached through the guards alone, by
// one writer holding every place or by readers each holding one.
unsafe impl<T: Send> Send for SpreadLock<T> {}
// SAFETY: as above; readers on several threads share the value (`T: Sync`), and
// a writer on any may take it (`T: Send`).
unsafe impl<T: Send + Sync> Sync for SpreadLock<T> {}

/// The value, read; the thread's place is held until it goes.
pub(crate) struct Read<'a, T> {
    value: &'a T,
    _place: RwLockReadGuard<'a, ()>,
}

/// The value, written; every place is held until it goes.
pub(crate) struct Write<'a, T> {
    value: &'a mut T,
    _places: [RwLockWriteGuard<'a, ()>; PLACES],
}

impl<T> Deref for Read<'_, T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        self.value
    }
}

impl<T> Deref for Write<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value
    }
}

impl<T> DerefMut for Write<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value
    }
}

/// The calling thread's place.
#[inline]
fn mine() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        static MINE: Cell<usize> = const { Cell::new(usize::MAX) };
    }
    // (A thread at its end, its locals gone: any place will do.)
    MINE.try_with(|m| {
        if m.get() == usize::MAX {
            m.set(NEXT.fetch_add(1, Relaxed) % PLACES);
        }
        m.get()
    })
    .unwrap_or(0)
}

impl<T> SpreadLock<T> {
    pub(crate) const fn new(value: T) -> Self {
        SpreadLock { places: [const { Place(RwLock::new(())) }; PLACES], value: UnsafeCell::new(value) }
    }

    #[inline]
    pub(crate) fn read(&self) -> LockResult<Read<'_, T>> {
        let place = self.places[mine()].0.read().unwrap_or_else(|e| e.into_inner());
        // SAFETY: no writer has the value while this place is held: it holds all of them.
        Ok(Read { value: unsafe { &*self.value.get() }, _place: place })
    }

    pub(crate) fn write(&self) -> LockResult<Write<'_, T>> {
        // (In order, so that two writers never each hold what the other waits for.)
        let places = std::array::from_fn(|i| self.places[i].0.write().unwrap_or_else(|e| e.into_inner()));
        // SAFETY: every place is held for writing: no reader and no other writer has the value.
        Ok(Write { value: unsafe { &mut *self.value.get() }, _places: places })
    }
}

impl<T: Default> Default for SpreadLock<T> {
    fn default() -> Self {
        SpreadLock::new(T::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Writers keep two words equal but for a moment under the lock; no reader
    /// sees them apart, and no write is lost. More threads than places.
    #[test]
    fn readers_never_see_a_write_half_done() {
        static PAIR: SpreadLock<(u64, u64)> = SpreadLock::new((0, 0));
        const WRITES: u64 = 2_000;
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    for _ in 0..WRITES {
                        let mut pair = PAIR.write().unwrap();
                        pair.0 += 1;
                        std::hint::spin_loop();
                        pair.1 += 1;
                    }
                });
            }
            for _ in 0..PLACES + 4 {
                s.spawn(|| {
                    let mut last = 0;
                    for _ in 0..5_000 {
                        let pair = PAIR.read().unwrap();
                        assert_eq!(pair.0, pair.1);
                        assert!(pair.0 >= last);
                        last = pair.0;
                    }
                });
            }
        });
        assert_eq!(*PAIR.read().unwrap(), (3 * WRITES, 3 * WRITES));
    }

    /// A panic while the value is held leaves the lock usable.
    #[test]
    fn a_panic_does_not_close_it() {
        let lock = SpreadLock::new(1);
        let fell = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _held = lock.write().unwrap();
            std::panic::resume_unwind(Box::new(()));
        }));
        assert!(fell.is_err());
        *lock.write().unwrap() += 1;
        assert_eq!(*lock.read().unwrap(), 2);
    }

    /// Eight threads looking in a map, and what a write costs.
    #[test]
    #[ignore = "a speed, not a result"]
    fn speed_against_std() {
        const LOOKS: usize = 1_000_000;
        fn eight(look: impl Fn(u64) -> u64 + Sync) -> f64 {
            let start = Instant::now();
            std::thread::scope(|s| {
                for t in 0..8u64 {
                    let look = &look;
                    s.spawn(move || {
                        let mut sum = 0;
                        for i in 0..LOOKS as u64 {
                            sum += look((i * 7 + t) % 1000);
                        }
                        std::hint::black_box(sum);
                    });
                }
            });
            start.elapsed().as_nanos() as f64 / LOOKS as f64
        }
        let map: Vec<u64> = (0..1000).collect();
        let (std, spread) = (RwLock::new(map.clone()), SpreadLock::new(map));
        let before = eight(|k| std.read().unwrap()[k as usize]);
        let after = eight(|k| spread.read().unwrap()[k as usize]);
        let write = |f: &dyn Fn()| {
            let start = Instant::now();
            (0..100_000).for_each(|_| f());
            start.elapsed().as_nanos() as f64 / 100_000.0
        };
        let (w0, w1) = (write(&|| std.write().unwrap()[0] += 1), write(&|| spread.write().unwrap()[0] += 1));
        eprintln!("a look, 8 threads at once: std {before:.0} ns, spread {after:.0} ns; a write alone: std {w0:.0} ns, spread {w1:.0} ns");
    }
}
