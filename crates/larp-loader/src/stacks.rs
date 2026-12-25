//! Where every thread is: `LARP_STACKS=<seconds>[,<seconds>...]` prints
//! each thread's unwound stack as `module+rva` that many seconds after
//! [`dump_stacks_on_schedule`], to find what a title waits on.

use std::ffi::c_void;

use windows_sys::Wdk::System::Threading::{
    NtQueryInformationThread, ThreadBasicInformation, ThreadQuerySetWin32StartAddress,
};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_FULL_AMD64, GetThreadContext, ReadProcessMemory,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetThreadDescription, OpenThread, ResumeThread,
    SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

use crate::crash::{MAX_FRAMES, locate, unwind_copy};

/// The most of a stack copied for a walk ([`frames_of`]), and the zeros after.
const COPY_BYTES: usize = 512 << 10;
const COPY_SLACK: usize = 64 << 10;

thread_local! {
    /// A walking thread's copy of the stack it walks, made before any suspend.
    static COPY: std::cell::RefCell<Vec<u8>> = std::cell::RefCell::new(vec![0; COPY_BYTES + COPY_SLACK]);
}

/// Reads `LARP_STACKS` and, if set, starts a thread that prints every
/// thread's stack at each listed time (seconds from now).
pub fn dump_stacks_on_schedule() {
    let Ok(list) = std::env::var("LARP_STACKS") else {
        return;
    };
    let mut times: Vec<f64> = list
        .split(',')
        .filter_map(|t| t.trim().parse().ok())
        .collect();
    times.sort_by(f64::total_cmp);
    let start = std::time::Instant::now();
    std::thread::spawn(move || {
        for t in times {
            let at = std::time::Duration::from_secs_f64(t.max(0.0));
            std::thread::sleep(at.saturating_sub(start.elapsed()));
            dump_stacks();
        }
    });
}

/// `THREAD_BASIC_INFORMATION` (ntddk).
#[repr(C)]
struct BasicInfo {
    exit_status: i32,
    teb: *const usize,
    client_id: [usize; 2],
    affinity: usize,
    priority: i32,
    base_priority: i32,
}

/// `GetThreadContext` wants a 16-byte aligned context.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// Prints every other thread's stack to stderr. Each thread is suspended
/// only while its context is read and unwound into a buffer allocated
/// beforehand (it may hold the heap lock).
pub fn dump_stacks() {
    // SAFETY: plain queries and a snapshot of this process's threads.
    let (me, process, snapshot) = unsafe {
        (
            GetCurrentThreadId(),
            GetCurrentProcessId(),
            CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0),
        )
    };
    if snapshot == INVALID_HANDLE_VALUE {
        return;
    }
    let mut ids = Vec::new();
    // SAFETY: zeroed is a valid THREADENTRY32; its size is set before use.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    // SAFETY: `snapshot` is open; `entry` is sized.
    let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == process && entry.th32ThreadID != me {
            ids.push(entry.th32ThreadID);
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
    }
    // SAFETY: we opened it.
    unsafe { CloseHandle(snapshot) };
    eprintln!("larp: stacks of {} threads", ids.len());
    for id in ids {
        // SAFETY: opens a thread of our own process.
        let thread = unsafe {
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                0,
                id,
            )
        };
        if thread.is_null() {
            continue;
        }
        let (frames, (priority, base)) = frames_of(thread);
        eprintln!(
            "  thread {id} \"{}\" start {} priority {priority} (base {base})",
            name_of(thread),
            locate(start_of(thread))
        );
        for (i, pc) in frames.into_iter().enumerate() {
            eprintln!("    #{i:<2} {}", locate(pc as usize));
        }
        // SAFETY: we opened it.
        unsafe { CloseHandle(thread) };
    }
}

/// Prints every other thread's stack as it was at one moment, threads with one stack together: all
/// are asked to stop before any is read, so that one waiting in the kernel for another's lock is not
/// found gone on (a stop there takes hold as the thread leaves the kernel). What they are read into
/// is made before, and nothing is allocated or locked while they stand.
pub fn dump_stacks_at_once() {
    /// Of a stack: its top, enough for a walk from any wait of ours.
    const TOP: usize = 24 << 10;
    struct Seen {
        thread: HANDLE,
        id: u32,
        stopped: bool,
        got: usize,
        context: Aligned,
        copy: Vec<u8>,
    }
    // SAFETY: plain queries and a snapshot of this process's threads.
    let (me, process, snapshot) =
        unsafe { (GetCurrentThreadId(), GetCurrentProcessId(), CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)) };
    if snapshot == INVALID_HANDLE_VALUE {
        return;
    }
    let mut seen: Vec<Seen> = Vec::new();
    // SAFETY: zeroed is a valid THREADENTRY32; its size is set before use; the handles are closed below.
    unsafe {
        let mut entry: THREADENTRY32 = std::mem::zeroed();
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snapshot, &mut entry) != 0;
        while more {
            if entry.th32OwnerProcessID == process && entry.th32ThreadID != me {
                let id = entry.th32ThreadID;
                let thread = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, id);
                if !thread.is_null() {
                    let mut context = Aligned(std::mem::zeroed());
                    context.0.ContextFlags = CONTEXT_FULL_AMD64;
                    seen.push(Seen { thread, id, stopped: false, got: 0, context, copy: vec![0; TOP + (8 << 10)] });
                }
            }
            more = Thread32Next(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        // (Every page of the copies is touched before anybody stands.)
        for s in &mut seen {
            s.copy.fill(1);
            s.copy.fill(0);
        }
        for s in &mut seen {
            s.stopped = SuspendThread(s.thread) != u32::MAX;
        }
        for s in seen.iter_mut().filter(|s| s.stopped) {
            if GetThreadContext(s.thread, &mut s.context.0) != 0 {
                // (Through the kernel: past the stack's end it reads short and does not fault.)
                let mut want = TOP;
                while want >= 512 && s.got == 0 {
                    let mut read = 0usize;
                    let from = s.context.0.Rsp as *const c_void;
                    if ReadProcessMemory(GetCurrentProcess(), from, s.copy.as_mut_ptr().cast(), want, &mut read) != 0 {
                        s.got = want;
                    }
                    want /= 2;
                }
            }
        }
        for s in seen.iter().filter(|s| s.stopped) {
            ResumeThread(s.thread);
        }
    }
    let mut alike: Vec<(Vec<u64>, Vec<String>)> = Vec::new();
    let count = seen.len();
    for s in seen {
        let mut frames = Vec::with_capacity(MAX_FRAMES);
        if s.got != 0 {
            unwind_copy(s.context.0, &s.copy, s.got, &mut frames);
        }
        let name = format!("{} \"{}\"", s.id, name_of(s.thread));
        // SAFETY: we opened it.
        unsafe { CloseHandle(s.thread) };
        match alike.iter_mut().find(|a| a.0 == frames) {
            Some(a) => a.1.push(name),
            None => alike.push((frames, vec![name])),
        }
    }
    let mut text = format!("larp: stacks of {count} threads at one moment, {} different\n", alike.len());
    for (frames, names) in alike {
        text.push_str(&format!("  threads {}\n", names.join(", ")));
        for (i, pc) in frames.into_iter().take(24).enumerate() {
            text.push_str(&format!("    #{i:<2} {}\n", locate(pc as usize)));
        }
    }
    eprint!("{text}");
}

/// The thread's frames and its current and base scheduling priority (0-31).
fn frames_of(thread: HANDLE) -> (Vec<u64>, (i32, i32)) {
    let mut frames = Vec::with_capacity(MAX_FRAMES);
    // The copy's buffer is made now, before the suspend below (a suspended
    // thread may hold the heap's lock).
    COPY.with(|_| ());
    let mut info: BasicInfo = BasicInfo {
        exit_status: 0,
        teb: std::ptr::null(),
        client_id: [0; 2],
        affinity: 0,
        priority: 0,
        base_priority: 0,
    };
    // SAFETY: writes `info`, whose layout and size are the system's.
    let status = unsafe {
        NtQueryInformationThread(
            thread,
            ThreadBasicInformation,
            (&raw mut info).cast(),
            size_of::<BasicInfo>() as u32,
            std::ptr::null_mut(),
        )
    };
    if status != 0 || info.teb.is_null() {
        return (frames, (0, 0));
    }
    // SAFETY: the TEB of a live thread of this process: its NT_TIB holds
    // the stack base at +8 and the stack limit at +0x10.
    let (high, low) = unsafe { (info.teb.add(1).read(), info.teb.add(2).read()) };
    // SAFETY: zeroed is a valid CONTEXT.
    let mut context = Aligned(unsafe { std::mem::zeroed() });
    context.0.ContextFlags = CONTEXT_FULL_AMD64;
    // The stack is copied while the thread is suspended and unwound after
    // the resume, in the copy (`unwind_copy`): unwinding the live stack can
    // read pages the thread never committed and fault. The read goes through
    // the kernel, which fails where memory is missing instead of faulting;
    // the buffer was made before the suspend.
    COPY.with(|copy| {
        let mut copy = copy.borrow_mut();
        let mut got = None;
        // SAFETY: suspends, reads and resumes a thread that is not this one;
        // nothing between suspend and resume allocates or takes a lock the
        // thread could hold.
        unsafe {
            if SuspendThread(thread) == u32::MAX {
                return;
            }
            if GetThreadContext(thread, &mut context.0) != 0 {
                let rsp = context.0.Rsp as usize;
                let want = high.saturating_sub(rsp).min(COPY_BYTES);
                let mut read = 0usize;
                let ok = rsp >= low
                    && want > 0
                    && ReadProcessMemory(
                        GetCurrentProcess(),
                        rsp as *const c_void,
                        copy.as_mut_ptr().cast(),
                        want,
                        &mut read,
                    ) != 0;
                got = Some(if ok { want } else { read });
            }
            ResumeThread(thread);
        }
        if let Some(len) = got {
            copy[len..].fill(0);
            unwind_copy(context.0, &copy, len, &mut frames);
        }
    });
    (frames, (info.priority, info.base_priority))
}

fn start_of(thread: HANDLE) -> usize {
    let mut start = 0usize;
    // SAFETY: writes one pointer-sized start address.
    unsafe {
        NtQueryInformationThread(
            thread,
            ThreadQuerySetWin32StartAddress,
            (&raw mut start).cast(),
            size_of::<usize>() as u32,
            std::ptr::null_mut(),
        )
    };
    start
}

#[cfg(test)]
mod tests {
    /// All stop, are read and go on, over and over, while others allocate and lock.
    #[test]
    fn threads_stopped_at_one_moment_go_on() {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
        static END: AtomicBool = AtomicBool::new(false);
        static WORK: AtomicU64 = AtomicU64::new(0);
        let threads: Vec<_> = (0..12)
            .map(|i| {
                std::thread::spawn(move || {
                    while !END.load(Relaxed) {
                        let v = vec![i as u8; 1 + (WORK.fetch_add(1, Relaxed) as usize * 37) % 300_000];
                        std::hint::black_box(&v);
                    }
                })
            })
            .collect();
        for _ in 0..40 {
            let before = WORK.load(Relaxed);
            super::dump_stacks_at_once();
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert!(WORK.load(Relaxed) > before, "they go on");
        }
        END.store(true, Relaxed);
        threads.into_iter().for_each(|t| t.join().unwrap());
    }
}

fn name_of(thread: HANDLE) -> String {
    let mut name = std::ptr::null_mut();
    // SAFETY: the system allocates the string; we free it with LocalFree.
    unsafe {
        if GetThreadDescription(thread, &mut name) < 0 || name.is_null() {
            return String::new();
        }
        let len = (0..).take_while(|&i| *name.add(i) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(name, len));
        LocalFree(name.cast::<c_void>());
        text
    }
}
