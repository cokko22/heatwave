//! What the submit path's threads execute, sampled a thousand times a second
//! (`LARP_SUBMIT_PROFILE=<file>`).
//!
//! The places' clocks (`crate::submitzones`) say how long a stage took, not what it did: the slots
//! of a drain were 3 us each of which the driver had 0.16, and two guesses at the rest were wrong
//! (2026-12-23). Here a thread of its own stops a thread that is in a place for some ten
//! microseconds, takes its program counter and the top of its stack, and lets it go on. The file
//! has them raw; the program's symbols are looked up afterwards (`larp.pdb`).
//!
//! The submitting thread was then no longer what a slow frame waited for, so every other busy thread
//! is sampled too, the title's and ours, two hundred times a second: the [`MOST`] that worked
//! longest in the last [`LOOK`]. A record of mark 0xA6 names each (its number, thread and share).
//!
//! While a thread stands stopped nothing is allocated and no lock is taken: it may hold any.
//! The first ten minutes in the world are sampled. Each sample has the milliseconds since the start
//! in its second word, and a record of mark 0xA8 names each present: when, and the microseconds
//! since the one before. (Twenty seconds in sixty missed most of the long frames of a drive.)

use std::cell::Cell;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, CONTEXT_CONTROL_AMD64, GetThreadContext};
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, GetCurrentThreadStackLimits, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT,
    THREAD_SUSPEND_RESUME,
};

/// Threads followed, and the qwords taken from the top of each's stack.
const SLOTS: usize = 16;
const STACK: usize = 768;

/// Busy threads sampled at once, how long a look at who is busy holds, and their place's number.
const MOST: usize = 28;
const LOOK: Duration = Duration::from_secs(4);
const ANY: u8 = 201;

/// Where the title's image lies.
static TITLE: AtomicUsize = AtomicUsize::new(0);

/// The title's image is mapped at `base`.
pub fn title_at(base: usize) {
    // (The program's; its libraries are mapped after it.)
    let _ = TITLE.compare_exchange(0, base, Relaxed, Relaxed);
}

/// A thread of the process: its number, handle and the processor time it had when last looked at.
struct Other {
    id: u32,
    handle: HANDLE,
    had: u64,
    lately: u64,
}
// SAFETY: a thread's handle, usable from any thread.
unsafe impl Send for Other {}

/// Looks at which threads worked since the last look, the busiest first; the first `MOST` that did
/// are named into `out`.
fn look(threads: &mut Vec<Other>, out: &mut Vec<u8>) {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, GetThreadDescription, GetThreadTimes, THREAD_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: plain calls; the handles are closed where their thread is gone.
    unsafe {
        let (me, mine) = (GetCurrentProcessId(), GetCurrentThreadId());
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return;
        }
        let mut alive = std::collections::HashSet::new();
        let mut entry: THREADENTRY32 = std::mem::zeroed();
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snapshot, &mut entry);
        while more != 0 {
            if entry.th32OwnerProcessID == me && entry.th32ThreadID != mine {
                alive.insert(entry.th32ThreadID);
            }
            more = Thread32Next(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        threads.retain(|t| {
            let stays = alive.remove(&t.id);
            if !stays {
                CloseHandle(t.handle);
            }
            stays
        });
        for id in alive {
            let handle = OpenThread(THREAD_GET_CONTEXT | THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION, 0, id);
            if !handle.is_null() {
                threads.push(Other { id, handle, had: u64::MAX, lately: 0 });
            }
        }
        for t in threads.iter_mut() {
            let mut times: [FILETIME; 4] = std::mem::zeroed();
            let [a, b, c, d] = &mut times;
            if GetThreadTimes(t.handle, a, b, c, d) == 0 {
                continue;
            }
            let of = |t: &FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
            let now = of(&times[2]) + of(&times[3]);
            t.lately = now.saturating_sub(t.had);
            t.had = now;
        }
        threads.sort_unstable_by_key(|t| std::cmp::Reverse(t.lately));
        for (i, t) in threads.iter().take(MOST).enumerate() {
            let mut name = std::ptr::null_mut();
            let mut text = Vec::new();
            if GetThreadDescription(t.handle, &mut name) >= 0 && !name.is_null() {
                let len = (0..64).take_while(|&n| *name.add(n) != 0).count();
                text = String::from_utf16_lossy(std::slice::from_raw_parts(name, len)).into_bytes();
                LocalFree(name.cast());
            }
            text.resize(text.len().next_multiple_of(8), 0);
            out.extend_from_slice(&[i as u8, ANY, (text.len() / 8) as u8, 0xA6]);
            out.extend_from_slice(&t.id.to_le_bytes());
            // (100 ns of processor time since the last look.)
            out.extend_from_slice(&t.lately.to_le_bytes());
            out.extend_from_slice(&text);
        }
    }
}

struct Slot {
    thread: AtomicUsize,
    stack_end: AtomicUsize,
    /// The place it is in, plus one; 0: in none.
    place: AtomicU8,
}

static THREADS: [Slot; SLOTS] =
    [const { Slot { thread: AtomicUsize::new(0), stack_end: AtomicUsize::new(0), place: AtomicU8::new(0) } }; SLOTS];
static NEXT: AtomicUsize = AtomicUsize::new(0);
/// How much is sampled in all.
const MOST_TIME: Duration = Duration::from_secs(600);
/// Presents not in the file yet: the time ([`now_ms`]) and the microseconds since the one before.
static PRESENTS: std::sync::Mutex<Vec<(u32, u32)>> = std::sync::Mutex::new(Vec::new());

fn now_ms() -> u32 {
    (crate::host::now_us() / 1000) as u32
}

/// The title's frame was shown, `us` microseconds after the one before.
pub(crate) fn presented(us: u32) {
    if ON.load(Relaxed) {
        let mut presents = PRESENTS.lock().unwrap_or_else(|e| e.into_inner());
        if presents.len() < 4096 {
            presents.push((now_ms(), us));
        }
    }
}
static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    static MINE: Cell<usize> = const { Cell::new(usize::MAX) };
}

/// This thread is in the place numbered `place` from now on (0: in none).
#[inline]
pub(crate) fn at(place: u8) {
    if ON.load(Relaxed) {
        note(place);
    }
}

#[cold]
fn note(place: u8) {
    MINE.with(|mine| {
        let mut i = mine.get();
        if i == usize::MAX {
            if place == 0 {
                return;
            }
            i = NEXT.fetch_add(1, Relaxed);
            mine.set(i);
            if let Some(slot) = THREADS.get(i) {
                let (mut low, mut high) = (0, 0);
                // SAFETY: plain calls on this thread.
                let thread = unsafe {
                    GetCurrentThreadStackLimits(&mut low, &mut high);
                    OpenThread(THREAD_GET_CONTEXT | THREAD_SUSPEND_RESUME, 0, GetCurrentThreadId())
                };
                slot.stack_end.store(high, Relaxed);
                slot.thread.store(thread as usize, Relaxed);
            }
        }
        if let Some(slot) = THREADS.get(i) {
            slot.place.store(place, Relaxed);
        }
    });
}

/// The end of the committed memory `at` lies in (a stack's pointer: the stack's end); 0: none.
fn committed_to(at: usize) -> usize {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery};
    // SAFETY: plain data, and a query of any address.
    unsafe {
        let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        let asked = VirtualQuery(at as *const _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>());
        if asked == 0 || m.State != MEM_COMMIT || m.Protect != PAGE_READWRITE { 0 } else { m.BaseAddress as usize + m.RegionSize }
    }
}

#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// Starts the sampler if it was asked for.
pub(crate) fn start() {
    let Some(path) = std::env::var_os("LARP_SUBMIT_PROFILE").filter(|p| !p.is_empty()) else { return };
    let mut file = match std::fs::File::create(&path) {
        Ok(file) => file,
        Err(e) => {
            tracing::warn!(error = %e, "submit profile: no file");
            return;
        }
    };
    // SAFETY: the program's own module.
    let base = unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) } as usize;
    let ours = at as *const () as usize;
    tracing::info!(path = ?path, "submit profile: the first ten minutes in the world (LARP_SUBMIT_PROFILE)");
    ON.store(true, Relaxed);
    let _ = std::thread::Builder::new().name("larp-submit-profile".into()).spawn(move || {
        let _ = file.write_all(&[base as u64, ours as u64].map(u64::to_le_bytes).concat());
        // (The title's place, in a record of its own.)
        let _ = file.write_all(&[&[0u8, ANY, 0, 0xA7, 0, 0, 0, 0][..], &(TITLE.load(Relaxed) as u64).to_le_bytes()].concat());
        let mut others: Vec<Other> = Vec::new();
        let mut looked: Option<Instant> = None;
        let mut round = 0u32;
        let mut out: Vec<u8> = Vec::with_capacity(1 << 20);
        // SAFETY: plain data.
        let mut context: Aligned = unsafe { std::mem::zeroed() };
        let mut stack = [0u64; STACK];
        let (mut last, mut sampled) = (Instant::now(), Duration::ZERO);
        loop {
            std::thread::sleep(Duration::from_millis(1));
            if !crate::frame::in_world() || sampled >= MOST_TIME {
                std::thread::sleep(Duration::from_millis(50));
                last = Instant::now();
                continue;
            }
            sampled += last.elapsed();
            last = Instant::now();
            for (ms, us) in PRESENTS.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
                out.extend_from_slice(&[0, ANY, 0, 0xA8]);
                out.extend_from_slice(&ms.to_le_bytes());
                out.extend_from_slice(&u64::from(us).to_le_bytes());
            }
            let ms = now_ms();
            if looked.is_none_or(|at| at.elapsed() >= LOOK) {
                look(&mut others, &mut out);
                looked = Some(Instant::now());
            }
            round = round.wrapping_add(1);
            let title = TITLE.load(Relaxed);
            let placed = THREADS.iter().enumerate().filter_map(|(i, slot)| {
                let (thread, place) = (slot.thread.load(Relaxed) as HANDLE, slot.place.load(Relaxed));
                (place != 0 && !thread.is_null()).then(|| (i, thread, place, slot.stack_end.load(Relaxed)))
            });
            // (Those that worked under a hundredth of the time say nothing.)
            let any = others
                .iter()
                .take(if round % 5 == 0 { MOST } else { 0 })
                .filter(|t| t.lately > LOOK.as_micros() as u64 / 10)
                .enumerate()
                .map(|(i, t)| (i, t.handle, ANY, 0));
            for (i, thread, place, stack_end) in placed.chain(any) {
                let mut taken = 0;
                // SAFETY: a live thread's handle; what is read of its stack lies between its stack
                // pointer and its end, which stands while it is stopped. Nothing here allocates or
                // locks before it goes on.
                let good = unsafe {
                    if SuspendThread(thread) == u32::MAX {
                        continue;
                    }
                    context.0.ContextFlags = CONTEXT_CONTROL_AMD64;
                    let good = GetThreadContext(thread, &mut context.0) != 0;
                    if good {
                        let top = context.0.Rsp as usize & !7;
                        let end = if stack_end != 0 { stack_end } else { committed_to(top) };
                        if top != 0 && top < end {
                            taken = ((end - top) / 8).min(STACK);
                            std::ptr::copy_nonoverlapping(top as *const u64, stack.as_mut_ptr(), taken);
                        }
                    }
                    ResumeThread(thread);
                    good
                };
                if !good {
                    continue;
                }
                // Only what can be a place in the program: the rest is numbers.
                let inside = |v: u64, base: usize| base != 0 && v > base as u64 && v < (base + (256 << 20)) as u64;
                let calls = stack[..taken].iter().filter(|&&v| inside(v, base) || place == ANY && inside(v, title));
                let head = out.len();
                out.extend_from_slice(&[0; 8]);
                out.extend_from_slice(&context.0.Rip.to_le_bytes());
                let mut n = 0u16;
                for v in calls.take(48) {
                    out.extend_from_slice(&v.to_le_bytes());
                    n += 1;
                }
                out[head..head + 4].copy_from_slice(&[i as u8, place, n as u8, 0xA5]);
                out[head + 4..head + 8].copy_from_slice(&ms.to_le_bytes());
            }
            if out.len() > 1 << 19 {
                if file.write_all(&out).is_err() {
                    return;
                }
                out.clear();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_thread_in_no_place_takes_no_slot() {
        super::note(0);
        assert_eq!(super::MINE.with(std::cell::Cell::get), usize::MAX);
        super::note(3);
        let i = super::MINE.with(std::cell::Cell::get);
        assert_eq!(super::THREADS[i].place.load(super::Relaxed), 3);
        super::note(0);
        assert_eq!(super::THREADS[i].place.load(super::Relaxed), 0);
    }
}
