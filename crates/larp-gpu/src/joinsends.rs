//! What goes to the card's two queues, written down in order and given to them as late as the card
//! allows (`LARP_JOIN_SENDS=1`; off by default).
//!
//! What the card pays, on an RX 6650 XT (`what_a_submission_boundary_costs`): 0.017 ms for a call of
//! `ExecuteCommandLists`, more behind heavy work, 0.0006 for a list in one; a signal or a wait that is
//! met already nothing by itself, but each ends a call. The title sends some 45 submissions a frame
//! with its compute work on a queue of its own, cut into 73 at the values the other queue may wait
//! for, each 9 to 13 ms before the card comes to it.
//!
//! So nothing goes when it comes. Each queue has a log of what was put on it: lists, waits for a value
//! of another fence, the queue's own signals. While the card has work enough the log grows
//! ([`far`]); then all of it goes ([`State::send`]), and only what still matters at that moment costs
//! the card anything:
//! - A wait whose value was reached meanwhile is left out. Most waits for the copy queue are: its
//!   copies ran long before. (What the wait was for is seen by what follows: the call it goes in
//!   begins after the value was reached, and a call begins with the caches emptied.)
//! - Everything between two waits that stay is one call, up to [`MOST`] submissions, one signal of the
//!   queue's fence behind it. It ends sooner at a value the other queue's log waits for: calls as long
//!   as they could be, 15 a frame for 51, made the frame 0.6 ms longer, as each queue stood until the
//!   end of a call for a value in the midst of it (`what_a_frame_takes_by_how_it_is_sent`).
//!
//! What keeps this safe:
//! - Order: what goes on a queue directly (tile mappings, a present, a list of someone else's) first
//!   sends all of its log ([`flush`]).
//! - No queue waits for work that never goes: a wait for the other queue's value goes on the queue
//!   behind that queue's log up to the value ([`State::send`]). The logs cannot wait for each other in
//!   a ring: a wait is written only once its value stands in the other log, so what that value needs
//!   of this queue stands ahead of the wait.
//! - The card does not run dry: a thread for each queue wakes when little is left before what is held
//!   and sends it ([`watcher`]).
//! - Nobody on the processor waits for work that never goes: who waits for a value sends for it first
//!   ([`ensure`], [`flush_all`]).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, Once};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::queues::{COMPUTE, GRAPHICS};

/// Signals the card must still have before it for what comes to be held.
const FAR: u64 = 4;
/// Calls it must still have: the one it runs, and one to begin while the next is sent.
const CALLS: usize = 2;
/// Submissions in one call: a value in the midst of a call is seen at the call's end, by whoever waits.
/// (By 2, 3, 4, 6, 8 and 16 a frame like the game's took 25.71, 25.65, 25.59, 25.59, 25.60 and 25.59 ms.)
const MOST: usize = 4;
/// Lists in one call.
const LISTS: usize = 48;

pub(crate) fn on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var("LARP_JOIN_SENDS").as_deref().map(str::trim) == Ok("1"));
    *ON
}

enum Op {
    /// Closed lists, and the value of the queue's fence to be signalled behind them (none: seen with the
    /// next one's).
    Lists(Vec<Option<ID3D12CommandList>>, Option<u64>),
    /// Nothing behind it begins before the fence reaches the value; whose it is, if the other queue's.
    Wait(ID3D12Fence, u64, Option<usize>),
}

#[derive(Default)]
struct Log {
    /// The queue and its fence.
    to: Option<(ID3D12CommandQueue, ID3D12Fence)>,
    ops: VecDeque<Op>,
    /// The last value whose signal is on the queue.
    sent: u64,
    /// The values behind the last calls the card may not have finished, rising.
    calls: VecDeque<u64>,
}

#[derive(Default)]
struct State([Log; 2]);
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for State {}

struct Sends {
    state: Mutex<State>,
    /// Something was held, by queue ([`watcher`]).
    moved: [Condvar; 2],
    watched: [Once; 2],
    /// Submissions in one call at most.
    most: usize,
    /// By `S_`, since the last line.
    stats: [AtomicU64; 5],
}

const S_HELD: usize = 0;
const S_CALLS: usize = 1;
const S_JOINED: usize = 2;
const S_WAITS: usize = 3;
const S_MET: usize = 4;

static SENDS: Sends = Sends::new(MOST);

/// A call being put together.
#[derive(Default)]
struct Call {
    lists: Vec<Option<ID3D12CommandList>>,
    submissions: usize,
    value: Option<u64>,
}

/// Whether the card has so much before it that what comes is held: `calls` it has not finished,
/// `signals` it has not reached.
fn far(calls: usize, signals: u64) -> bool {
    calls >= CALLS && signals >= FAR
}

/// The value at which what is held goes, with `calls` on the queue (the values behind them) and `sent`
/// signalled last: the end of the last call but one, or sooner with few signals left. ([`far`] is false
/// from there on.)
fn wakes_at(calls: &VecDeque<u64>, sent: u64) -> u64 {
    let last_but_one = calls.len().checked_sub(CALLS).map_or(0, |n| calls[n]);
    last_but_one.min((sent + 1).saturating_sub(FAR))
}

impl Log {
    /// The calls the card has not finished and the signals it has not reached.
    fn left(&mut self) -> (usize, u64) {
        let Some((_, fence)) = &self.to else { return (0, 0) };
        // SAFETY: a plain query.
        let done = unsafe { fence.GetCompletedValue() };
        while self.calls.front().is_some_and(|&v| v <= done) {
            self.calls.pop_front();
        }
        (self.calls.len(), self.sent.saturating_sub(done))
    }
}

impl State {
    /// `call` goes to `queue`, with its signal.
    fn call(&mut self, sends: &Sends, queue: usize, call: &mut Call) -> windows::core::Result<()> {
        let Call { lists, submissions, value } = std::mem::take(call);
        let log = &mut self.0[queue];
        let Some((to, fence)) = &log.to else { return Ok(()) };
        // SAFETY: closed lists of flights that have not landed, our queue and its fence.
        unsafe {
            if !lists.is_empty() {
                sends.stats[S_CALLS].fetch_add(1, Relaxed);
                sends.stats[S_JOINED].fetch_add(u64::from(submissions > 1), Relaxed);
                crate::paging::execute_now(to, &lists);
            }
            if let Some(value) = value {
                to.Signal(fence, value)?;
                log.sent = value;
                log.calls.push_back(value);
            }
        }
        Ok(())
    }

    /// Whether the other queue's log waits for a value of `queue`'s above `sent` and up to `value`.
    fn awaited(&self, queue: usize, sent: u64, value: u64) -> bool {
        self.0[crate::queues::other(queue)]
            .ops
            .iter()
            .any(|op| matches!(op, Op::Wait(_, v, Some(of)) if *of == queue && *v > sent && *v <= value))
    }

    /// What `queue`'s log holds goes to it in order, all of it or up to the signal of `until`.
    fn send(&mut self, sends: &Sends, queue: usize, until: Option<u64>) -> windows::core::Result<()> {
        let mut call = Call::default();
        while until.is_none_or(|until| call.value.unwrap_or(self.0[queue].sent) < until) {
            match self.0[queue].ops.pop_front() {
                None => break,
                Some(Op::Lists(lists, value)) => {
                    if call.submissions >= sends.most || !call.lists.is_empty() && call.lists.len() + lists.len() > LISTS {
                        self.call(sends, queue, &mut call)?;
                    }
                    call.lists.extend(lists);
                    call.submissions += usize::from(value.is_some());
                    call.value = value.or(call.value);
                    // The other queue goes on from here: at the end of a longer call it would stand till
                    // then, and this one behind it.
                    if value.is_some_and(|v| self.awaited(queue, self.0[queue].sent, v)) {
                        self.call(sends, queue, &mut call)?;
                    }
                }
                Some(Op::Wait(fence, value, of)) => {
                    // SAFETY: a plain query.
                    let met = || unsafe { fence.GetCompletedValue() } >= value;
                    if met() {
                        sends.stats[S_MET].fetch_add(1, Relaxed);
                        continue;
                    }
                    self.call(sends, queue, &mut call)?;
                    if let Some(other) = of {
                        self.send(sends, other, Some(value))?;
                    }
                    let Some((to, _)) = &self.0[queue].to else { continue };
                    // SAFETY: our queue and a fence whose signal of the value is on its queue.
                    unsafe { to.Wait(&fence, value)? };
                    sends.stats[S_WAITS].fetch_add(1, Relaxed);
                }
            }
        }
        self.call(sends, queue, &mut call)
    }
}

impl Sends {
    const fn new(most: usize) -> Self {
        const LOG: Log = Log { to: None, ops: VecDeque::new(), sent: 0, calls: VecDeque::new() };
        Sends {
            state: Mutex::new(State([LOG; 2])),
            moved: [const { Condvar::new() }; 2],
            watched: [const { Once::new() }; 2],
            most,
            stats: [const { AtomicU64::new(0) }; 5],
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, state: &mut State, queue: usize, until: Option<u64>) {
        if let Err(e) = state.send(self, queue, until) {
            crate::host::fail(format_args!("what waited for a host queue could not be put on it ({e})"));
        }
    }

    /// `op` for `queue` (`to`, whose fence is `fence`), behind everything put on it so far. Lists with a
    /// signal go, with all before them, unless the card is far from them.
    fn put(&'static self, queue: usize, to: &ID3D12CommandQueue, fence: &ID3D12Fence, op: Op) {
        self.watched[queue].call_once(|| {
            let name = format!("larp-joinsends-{queue}");
            if let Err(e) = std::thread::Builder::new().name(name).spawn(move || self.watcher(queue)) {
                crate::host::fail(format_args!("no thread for the submissions held ({e})"));
            }
        });
        let signals = matches!(op, Op::Lists(_, Some(_)));
        let mut state = self.state();
        let log = &mut state.0[queue];
        if log.to.is_none() {
            log.to = Some((to.clone(), fence.clone()));
        }
        log.ops.push_back(op);
        if !signals {
            return;
        }
        let (calls, left) = log.left();
        // (Memory still being paged in is waited for on the queue: that wait must not come late.)
        if far(calls, left) && !crate::paging::any_pending() {
            self.stats[S_HELD].fetch_add(1, Relaxed);
            drop(state);
            self.moved[queue].notify_one();
        } else {
            self.send(&mut state, queue, None);
        }
    }

    /// Sends what is held for `queue` once the card is near it.
    fn watcher(&self, queue: usize) {
        use windows::Win32::System::Threading::{
            CreateEventW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, WaitForSingleObject,
        };
        // SAFETY: a plain event of our own; this thread, which only ever sends and sleeps.
        let event = unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            CreateEventW(None, false, false, None)
        };
        let Ok(event) = event else { crate::host::fail(format_args!("no event for the submissions held")) };
        let mut state = self.state();
        loop {
            let log = &mut state.0[queue];
            // (Lists or a wait with no signal behind them yet go with what brings it.)
            let holds = log.ops.iter().any(|op| matches!(op, Op::Lists(_, Some(_))));
            let Some((_, fence)) = log.to.clone().filter(|_| holds) else {
                state = self.moved[queue].wait(state).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            let (calls, left) = log.left();
            if !far(calls, left) {
                self.send(&mut state, queue, None);
                continue;
            }
            let target = wakes_at(&log.calls, log.sent);
            drop(state);
            // SAFETY: the queue's fence, at a value whose signal is on the queue, and this thread's event.
            unsafe {
                if fence.SetEventOnCompletion(target, event).is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                } else {
                    WaitForSingleObject(event, u32::MAX);
                }
            }
            state = self.state();
        }
    }
}

/// A submission's `lists` for host queue `queue` (`to`), `value` to be signalled on its `fence` behind
/// them (under the submission lock).
pub(crate) fn offer(queue: usize, to: &ID3D12CommandQueue, fence: &ID3D12Fence, lists: &[Option<ID3D12CommandList>], value: u64) {
    SENDS.put(queue, to, fence, Op::Lists(lists.to_vec(), Some(value)));
}

/// `lists` for `queue` with no signal of their own: they go with what follows them. What orders them
/// behind the lists ahead of them must be in them: they may go in one call with those.
pub(crate) fn ahead(queue: usize, to: &ID3D12CommandQueue, fence: &ID3D12Fence, lists: Vec<Option<ID3D12CommandList>>) {
    SENDS.put(queue, to, fence, Op::Lists(lists, None));
}

/// `queue` runs nothing put on it from here on before `awaited` reaches `value`: a value whose signal is
/// on its queue, or in the log of the other host queue (`of`).
pub(crate) fn wait(queue: usize, to: &ID3D12CommandQueue, fence: &ID3D12Fence, awaited: &ID3D12Fence, value: u64, of: Option<usize>) {
    SENDS.put(queue, to, fence, Op::Wait(awaited.clone(), value, of));
}

/// Whether what is put on `queue` now would be held.
pub(crate) fn holding(queue: usize) -> bool {
    on() && {
        let (calls, left) = SENDS.state().0[queue].left();
        far(calls, left)
    }
}

/// What is held for `queue` goes: before anything else is put on it, and before a wait for it.
pub(crate) fn flush(queue: usize) {
    if on() {
        SENDS.send(&mut SENDS.state(), queue, None);
    }
}

/// [`flush`] for both queues.
pub(crate) fn flush_all() {
    flush(GRAPHICS);
    flush(COMPUTE);
}

/// [`flush`] for the queue `to` is, if it is one of the two.
pub(crate) fn flush_for(to: &ID3D12CommandQueue) {
    if on() {
        let mut state = SENDS.state();
        for queue in [GRAPHICS, COMPUTE] {
            if state.0[queue].to.as_ref().is_some_and(|(q, _)| q.as_raw() == to.as_raw()) {
                SENDS.send(&mut state, queue, None);
            }
        }
    }
}

/// Somebody is about to wait for `value` of `queue`'s fence: what is held up to it goes now, the rest
/// stays.
pub(crate) fn ensure(queue: usize, value: u64) {
    if on() {
        SENDS.send(&mut SENDS.state(), queue, Some(value));
    }
}

/// `queue`'s fence was signalled up to `value` past [`offer`] (it was flushed first).
pub(crate) fn signalled(queue: usize, value: u64) {
    if on() {
        let log = &mut SENDS.state().0[queue];
        if value > log.sent {
            log.sent = value;
            log.calls.push_back(value);
        }
    }
}

/// For the frame line.
pub(crate) fn line(frames: f64) -> Option<String> {
    let [held, calls, joined, waits, met] = SENDS.stats.each_ref().map(|s| s.swap(0, Relaxed) as f64 / frames.max(1.0));
    on().then(|| {
        format!(
            "what the card's queues were given, a frame: {calls:.1} calls, {joined:.1} of them of several submissions; {waits:.1} \
             waits, {met:.1} more left out as met by then; {held:.1} submissions held while the card was far"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    #[test]
    fn held_work_goes_before_the_card_runs_dry() {
        // (By what is left on the queue: the calls' last values.)
        for calls in [vec![], vec![9], vec![5, 9], vec![1, 2, 3, 9], vec![6, 7, 8, 9], vec![2, 9]] {
            let calls = VecDeque::from(calls);
            let sent = calls.back().copied().unwrap_or(0);
            let far_at = |done: u64| far(calls.iter().filter(|&&v| v > done).count(), sent - done);
            let wakes = wakes_at(&calls, sent);
            for done in 0..=sent {
                if far_at(done) {
                    assert!(done < wakes, "{calls:?}: held with {done} reached, though woken at {wakes}");
                }
            }
            assert!(!far_at(sent) && !far_at(wakes.min(sent)), "{calls:?}: woken at {wakes} to nothing");
        }
    }

    /// Two queues and a third that copies, each waiting for the others here and there: every list finds
    /// what the lists it is behind left, by its queue's order or by a wait, and every value is reached.
    /// A tenth of the time each is held long, that waits are met late and early.
    #[test]
    #[ignore = "the card"]
    fn work_put_on_the_queues_runs_in_its_order() {
        let host = crate::host::host().expect("a device");
        let device = &host.device;
        let sends: &'static Sends = Box::leak(Box::new(Sends::new(MOST)));
        // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
        unsafe {
            let kinds = [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_COPY];
            let queues = kinds.map(|kind| device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).unwrap());
            let fences = kinds.map(|_| device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE).unwrap());
            let event = CreateEventW(None, false, false, None).unwrap();
            const TIMES: u32 = 1500;
            const LONG: u64 = 16 << 20;
            let (seed, words) = host.shared_buffer(crate::hostmem::Pool::Upload, LONG).unwrap();
            for i in 0..TIMES {
                words.cast::<u32>().add(i as usize).write(i + 1);
            }
            let on_card = host.zeroed_buffer(crate::hostmem::Pool::Copies, 2 * LONG).unwrap();
            // List n of queue q writes its number to the queue's place, having kept what the places of
            // all three queues held: those it is behind must be there.
            let (back, seen) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 1 << 20).unwrap();
            let mut seed_of = 0x9e37_79b9_7f4a_7c15u64;
            let mut next = |n: u64| {
                seed_of ^= seed_of << 13;
                seed_of ^= seed_of >> 7;
                seed_of ^= seed_of << 17;
                seed_of % n
            };
            let mut values = [0u64; 3];
            let mut last = [0u32; 3];
            // What each queue is behind now of every queue: numbers.
            let mut behind = [[0u32; 3]; 3];
            // By queue, what a value of its fence says is done.
            let mut told: [Vec<[u32; 3]>; 3] = [vec![[0; 3]], vec![[0; 3]], vec![[0; 3]]];
            let mut wants = Vec::new();
            let mut kept = Vec::new();
            for i in 0..TIMES {
                let q = [0, 0, 0, 1, 1, 2][next(6) as usize];
                if next(4) == 0 {
                    let of = (q + 1 + next(2) as usize) % 3;
                    let value = values[of].saturating_sub(next(3));
                    if value > 0 {
                        match q {
                            2 => {
                                if of < 2 {
                                    sends.send(&mut sends.state(), of, Some(value));
                                }
                                queues[2].Wait(&fences[of], value).unwrap();
                            }
                            _ => sends.put(q, &queues[q], &fences[q], Op::Wait(fences[of].clone(), value, (of < 2).then_some(of))),
                        }
                        let done = told[of][value as usize];
                        (0..3).for_each(|k| behind[q][k] = behind[q][k].max(done[k]));
                    }
                }
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kinds[q]).unwrap();
                let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, kinds[q], &allocator, None).unwrap();
                let full = || {
                    let b = D3D12_GLOBAL_BARRIER {
                        SyncBefore: D3D12_BARRIER_SYNC_COPY,
                        SyncAfter: D3D12_BARRIER_SYNC_COPY,
                        AccessBefore: D3D12_BARRIER_ACCESS_COPY_DEST,
                        AccessAfter: D3D12_BARRIER_ACCESS_COPY_DEST | D3D12_BARRIER_ACCESS_COPY_SOURCE,
                    };
                    let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &b } };
                    l.cast::<ID3D12GraphicsCommandList7>().unwrap().Barrier(&[group]);
                };
                full();
                // (Places a line of the cache apart: each queue writes its own.)
                for k in 0..3u64 {
                    l.CopyBufferRegion(&back, u64::from(i) * 16 + k * 4, &on_card, k * 4096, 4);
                }
                if next(10) == 0 {
                    l.CopyBufferRegion(&on_card, LONG, &seed, 0, LONG);
                }
                full();
                l.CopyBufferRegion(&on_card, q as u64 * 4096, &seed, u64::from(i) * 4, 4);
                full();
                l.Close().unwrap();
                wants.push((q, last[q], behind[q]));
                last[q] = i + 1;
                behind[q][q] = i + 1;
                let lists = vec![Some(l.cast::<ID3D12CommandList>().unwrap())];
                kept.push((allocator, l));
                if q == 2 {
                    values[2] += 1;
                    queues[2].ExecuteCommandLists(&lists);
                    queues[2].Signal(&fences[2], values[2]).unwrap();
                } else if next(8) == 0 {
                    // Lists of the layer's own: seen with the next signal.
                    sends.put(q, &queues[q], &fences[q], Op::Lists(lists, None));
                    continue;
                } else {
                    values[q] += 1;
                    sends.put(q, &queues[q], &fences[q], Op::Lists(lists, Some(values[q])));
                }
                told[q].push(behind[q]);
                if next(100) == 0 {
                    // A look from the processor, sent for or left to the thread that watches.
                    let of = next(2) as usize;
                    if values[of] > 0 {
                        if next(2) == 0 {
                            sends.send(&mut sends.state(), of, Some(values[of]));
                        }
                        fences[of].SetEventOnCompletion(values[of], event).unwrap();
                        assert_eq!(WaitForSingleObject(event, 5000), WAIT_OBJECT_0, "queue {of}: value {} is never reached", values[of]);
                    }
                }
            }
            for q in 0..2 {
                values[q] += 1;
                sends.put(q, &queues[q], &fences[q], Op::Lists(Vec::new(), Some(values[q])));
            }
            for q in [0, 1, 2] {
                fences[q].SetEventOnCompletion(values[q], event).unwrap();
                assert_eq!(WaitForSingleObject(event, 10_000), WAIT_OBJECT_0, "queue {q} never ends");
            }
            device.GetDeviceRemovedReason().unwrap();
            for (i, (q, before, behind)) in wants.iter().enumerate() {
                let found: [u32; 3] = std::array::from_fn(|k| seen.add(i * 16 + k * 4).cast::<u32>().read_volatile());
                assert_eq!(found[*q], *before, "list {i} of queue {q} ran out of its queue's order");
                for k in 0..3 {
                    assert!(found[k] >= behind[k], "list {i} of queue {q} began before list {} of queue {k} it waits for", behind[k]);
                }
            }
            let [held, calls, joined, waits, met] = sends.stats.each_ref().map(|s| s.load(Relaxed));
            println!("{TIMES} lists: {held} held; {calls} calls, {joined} of several; {waits} waits, {met} left out");
            assert!(held > 100 && joined > 20 && met > 10, "nothing was held or joined");
        }
    }

    /// A frame as the game sends it (2026-12-24, by its counts), 22 ms of work on the graphics queue, over
    /// and over with a frame between the processor and the card: each piece sent as it comes; joined by
    /// threes up to every wait and upload, as before; by the log.
    #[test]
    #[ignore = "a measurement; needs a card with nothing else on it"]
    fn what_a_frame_takes_by_how_it_is_sent() {
        use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
        use windows::core::{PCSTR, s};
        let host = crate::host::host().expect("a device");
        let device = &host.device;
        // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
        unsafe {
            const LOAD: &str = "RWByteAddressBuffer o : register(u0);
[numthreads(64, 1, 1)] void main(uint3 i : SV_DispatchThreadID)
{ float a = i.x; for (uint k = 0; k < 3000; k++) a = mad(a, 1.0001, 0.5); if (a == 1) o.Store(0, 1); }";
            let mut code = None;
            D3DCompile(LOAD.as_ptr().cast(), LOAD.len(), PCSTR::null(), None, None, s!("main"), s!("cs_5_1"), 0, 0, &mut code, None).unwrap();
            let code = code.unwrap();
            let root = crate::host::root_signature_from_params(device, &[crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)]).unwrap();
            let pipeline: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.GetBufferPointer(), BytecodeLength: code.GetBufferSize() },
                    ..Default::default()
                })
                .unwrap();
            let out = host.zeroed_buffer(crate::hostmem::Pool::Copies, 1 << 20).unwrap();
            let (seed, _) = host.shared_buffer(crate::hostmem::Pool::Upload, 1 << 20).unwrap();
            let mut kept = Vec::new();
            // (The same lists again and again: nothing is written that a later one reads.)
            let mut list = |kind, groups: u32| {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
                let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None).unwrap();
                if groups == 0 {
                    l.CopyBufferRegion(&out, 65536, &seed, 65536, 65536);
                } else {
                    l.SetPipelineState(&pipeline);
                    l.SetComputeRootSignature(&root);
                    l.SetComputeRootUnorderedAccessView(0, out.GetGPUVirtualAddress());
                    l.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
                    l.Dispatch(groups, 1, 1);
                }
                l.Close().unwrap();
                kept.push(allocator);
                Some(l.cast::<ID3D12CommandList>().unwrap())
            };
            const FRAMES: usize = 30;
            const AIR: usize = 4;
            // By frame in the air: 45 pieces of four lists, 7 times 4 beside, uploads, copies.
            let frames: Vec<_> = (0..AIR)
                .map(|_| {
                    let mut of = |kind, n: usize, each: usize, groups| -> Vec<Vec<_>> { (0..n).map(|_| (0..each).map(|_| list(kind, groups)).collect()).collect() };
                    (
                        of(D3D12_COMMAND_LIST_TYPE_DIRECT, 45, 4, 3400),
                        of(D3D12_COMMAND_LIST_TYPE_COMPUTE, 28, 1, 2500),
                        of(D3D12_COMMAND_LIST_TYPE_DIRECT, 6, 1, 0),
                        of(D3D12_COMMAND_LIST_TYPE_COPY, 5, 1, 0),
                    )
                })
                .collect();
            let event = CreateEventW(None, false, false, None).unwrap();
            let mut all: Vec<Vec<f64>> = vec![Vec::new(); 3];
            // (One set of queues: with a set for each run the card slowed from run to run.)
            let kinds = [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_COPY];
            let queues = kinds.map(|kind| device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).unwrap());
            for _ in 0..4 {
                for (way, all) in all.iter_mut().enumerate() {
                    let sends: &'static Sends = Box::leak(Box::new(Sends::new(MOST)));
                    let fences = kinds.map(|_| device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE).unwrap());
                    let all_of = |q: usize| sends.send(&mut sends.state(), q, None);
                    let joined = std::cell::Cell::new([0usize; 2]);
                    let put = |q: usize, op: Op| {
                        let submission = matches!(op, Op::Lists(_, Some(_)));
                        if way < 2 && !submission {
                            all_of(q);
                        }
                        sends.put(q, &queues[q], &fences[q], op);
                        let mut n = joined.get();
                        n[q] = (n[q] + 1) % 3;
                        joined.set(n);
                        if way == 0 || way == 1 && (!submission || n[q] == 0) {
                            all_of(q);
                        }
                    };
                    let mut values = [0u64; 3];
                    let mut ends = Vec::new();
                    let mut began = std::time::Instant::now();
                    for frame in 0..FRAMES + 8 {
                        if frame >= 2 {
                            // (The title goes on once the frame before the last is done.)
                            fences[0].SetEventOnCompletion(ends[frame - 2], event).unwrap();
                            assert_eq!(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);
                        }
                        if frame == 8 {
                            began = std::time::Instant::now();
                        }
                        let (pieces, beside, uploads, copies) = &frames[frame % AIR];
                        for (g, piece) in pieces.iter().enumerate() {
                            let turn = g / 6;
                            if g % 6 == 5 && turn < 7 {
                                put(0, Op::Wait(fences[1].clone(), values[1], Some(1)));
                            }
                            if g % 9 == 4 {
                                queues[2].ExecuteCommandLists(&copies[g / 9]);
                                values[2] += 1;
                                queues[2].Signal(&fences[2], values[2]).unwrap();
                                put(0, Op::Wait(fences[2].clone(), values[2], None));
                            }
                            if g % 8 == 3 {
                                put(0, Op::Lists(uploads[g / 8].clone(), None));
                            }
                            values[0] += 1;
                            put(0, Op::Lists(piece.clone(), Some(values[0])));
                            if g % 6 == 1 && turn < 7 {
                                put(1, Op::Wait(fences[0].clone(), values[0], Some(0)));
                                for piece in &beside[turn * 4..][..4] {
                                    values[1] += 1;
                                    put(1, Op::Lists(piece.clone(), Some(values[1])));
                                }
                            }
                            // (What the title's threads take to the next.)
                            let at = std::time::Instant::now();
                            while at.elapsed().as_micros() < 150 {
                                std::hint::spin_loop();
                            }
                        }
                        // The present.
                        all_of(0);
                        ends.push(values[0]);
                    }
                    all_of(1);
                    fences[0].SetEventOnCompletion(values[0], event).unwrap();
                    WaitForSingleObject(event, 5000);
                    all.push(began.elapsed().as_secs_f64() * 1e3 / FRAMES as f64);
                    fences[1].SetEventOnCompletion(values[1], event).unwrap();
                    WaitForSingleObject(event, 5000);
                    if all.len() == 1 {
                        let [_, calls, _, waits, met] = sends.stats.each_ref().map(|s| s.load(Relaxed) as f64 / (FRAMES + 8) as f64);
                        println!("way {way}: a frame {calls:.1} calls, {waits:.1} waits, {met:.1} left out");
                    }
                }
            }
            for (name, all) in ["each as it comes", "by threes, as before", "the log"].iter().zip(&mut all) {
                all.sort_by(f64::total_cmp);
                println!("{name:22} {:.3} ms a frame (least {:.3}, most {:.3})", (all[1] + all[2]) / 2.0, all[0], all[3]);
            }
        }
    }
}
