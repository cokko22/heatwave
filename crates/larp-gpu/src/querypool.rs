//! Host queries handed out in runs from large heaps that stay.
//!
//! A host list that took timestamps, or held an occlusion query, for the first time made a query heap
//! and a read-back buffer of its own there and then, on the thread that records. A sample of the
//! card's time begins when frames come late, so all the lists of such a frame did it at once: up to
//! 70 ms of one frame over the recording threads, in 78 frames of a session, and 121 more for the
//! occlusion queries (2026-12-24). Now a list takes a [`Run`] and gives it back when it is reset; they
//! are cut from heaps made on a thread beside before the first is asked for ([`warm`]).

use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

/// `count` queries of a heap from `first` on, and the bytes of a read-back buffer for them, each
/// `twice` over if the pool was made so. Dropped, it is the next asker's: not while the card may still
/// write it.
pub(crate) struct Run {
    pub heap: ID3D12QueryHeap,
    pub first: u32,
    pub count: u32,
    pub back: ID3D12Resource,
    /// Where its bytes are in `back`, and as the CPU maps them.
    pub offset: u64,
    pub at: *const u64,
    pool: &'static Pool,
}
// SAFETY: free-threaded objects, and a place in a mapping that stands for the run.
unsafe impl Send for Run {}

impl Drop for Run {
    fn drop(&mut self) {
        let run = Run {
            heap: self.heap.clone(),
            back: self.back.clone(),
            first: self.first,
            count: self.count,
            offset: self.offset,
            at: self.at,
            pool: self.pool,
        };
        self.pool.free.lock().unwrap_or_else(|e| e.into_inner()).push(std::mem::ManuallyDrop::new(run));
    }
}

pub(crate) struct Pool {
    kind: D3D12_QUERY_HEAP_TYPE,
    /// How many times a run's bytes are there in its buffer.
    times: u32,
    /// Runs a heap is cut into.
    runs: u32,
    free: Mutex<Vec<std::mem::ManuallyDrop<Run>>>,
}

impl Pool {
    pub(crate) const fn new(kind: D3D12_QUERY_HEAP_TYPE, times: u32, runs: u32) -> Pool {
        Pool { kind, times, runs, free: Mutex::new(Vec::new()) }
    }

    /// A run of `count` queries: always the same count for one pool.
    pub(crate) fn take(&'static self, count: u32) -> Option<Run> {
        let free = || self.free.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let run = match free() {
            Some(run) => run,
            None => {
                self.more(count)?;
                free()?
            }
        };
        debug_assert_eq!(run.count, count);
        Some(std::mem::ManuallyDrop::into_inner(run))
    }

    /// Has at least `runs` free, for a thread that may wait.
    pub(crate) fn warm(&'static self, count: u32, runs: usize) {
        while self.free.lock().unwrap_or_else(|e| e.into_inner()).len() < runs {
            if self.more(count).is_none() {
                return;
            }
        }
    }

    /// One heap more, cut into runs.
    fn more(&'static self, count: u32) -> Option<()> {
        let device = &crate::host::host()?.device;
        let bytes = u64::from(count) * 8 * u64::from(self.times);
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes * u64::from(self.runs),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let readback = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let (mut heap, mut back) = (None::<ID3D12QueryHeap>, None::<ID3D12Resource>);
        let mut at = std::ptr::null_mut();
        // SAFETY: plain object creation; a read-back buffer may stay mapped.
        let made = unsafe {
            device
                .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: self.kind, Count: count * self.runs, NodeMask: 0 }, &mut heap)
                .and_then(|()| {
                    device.CreateCommittedResource(&readback, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back)
                })
                .and_then(|()| back.as_ref().ok_or_else(windows::core::Error::empty)?.Map(0, None, Some(&mut at)))
        };
        if let Err(e) = made {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!(error = %e, kind = self.kind.0, "host queries: no heap for them (said once)"));
            return None;
        }
        let (heap, back) = (heap?, back?);
        crate::hostmem::committed(crate::hostmem::Pool::ReadBack, &readback, &back);
        crate::host::name(&back, || "host query results".into());
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        for i in 0..self.runs {
            let offset = bytes * u64::from(i);
            free.push(std::mem::ManuallyDrop::new(Run {
                heap: heap.clone(),
                first: i * count,
                count,
                back: back.clone(),
                offset,
                // SAFETY: inside the buffer's mapping.
                at: unsafe { at.cast::<u64>().add(offset as usize / 8) },
                pool: self,
            }));
        }
        Some(())
    }
}

/// Makes what the first lists ask for, on a thread that may wait (`crate::slow::warm`).
pub(crate) fn warm() {
    crate::query::warm();
    crate::cardzones::warm();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs lie apart, are taken again once given back, and no heap is made while one is free.
    #[test]
    fn runs_lie_apart_and_are_taken_again() {
        static POOL: Pool = Pool::new(D3D12_QUERY_HEAP_TYPE_TIMESTAMP, 2, 4);
        if crate::host::host().is_none() {
            return;
        }
        let free = || POOL.free.lock().unwrap().len();
        let taken: Vec<Run> = (0..6).map(|_| POOL.take(100).unwrap()).collect();
        assert_eq!(free(), 2);
        let mut places: Vec<_> = taken.iter().map(|r| r.at as usize).collect();
        places.sort_unstable();
        assert!(places.windows(2).all(|p| p[1] - p[0] >= 1600), "{places:?}");
        for r in &taken {
            assert_eq!((r.first % 100, r.offset), (0, u64::from(r.first) * 16));
        }
        drop(taken);
        assert_eq!(free(), 8);
        for _ in 0..20 {
            let _a = POOL.take(100).unwrap();
            let _b = POOL.take(100).unwrap();
        }
        assert_eq!(free(), 8);
        POOL.warm(100, 9);
        assert_eq!(free(), 12);
    }
}
